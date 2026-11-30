//! Detect potential ordering dependencies in a series of unified patches.

use std::ops::Range;

use crate::unified::{Hunk, HunkLine, UnifiedPatch};

/// The relationship between two changed regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlapKind {
    /// The changes share lines or use the same insertion/deletion point.
    Overlapping,
    /// The changes touch at a boundary.
    Adjacent,
}

/// A pair of changes to the same file in different patches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesOverlap {
    /// Normalized file path as bytes.
    pub path: Vec<u8>,
    /// Zero-based index of the earlier patch in the series.
    pub earlier_patch: usize,
    /// Zero-based index of the later patch in the series.
    pub later_patch: usize,
    /// Changed region in the earlier patch's output, as a zero-based half-open range.
    pub earlier_lines: Range<usize>,
    /// Changed region in the later patch's input, as a zero-based half-open range.
    pub later_lines: Range<usize>,
    /// How the two regions touch.
    pub kind: OverlapKind,
}

/// Find overlapping and adjacent changes in an ordered series.
///
/// Pass each patch as a slice of its file diffs. Use `strip_components = 1`
/// for Git-style `a/` and `b/` paths, or `0` to compare paths as given.
/// Context lines are excluded. Empty ranges represent positions between lines.
///
/// This compares the earlier patch's output coordinates with the later patch's
/// input coordinates as recorded in the diffs. Intervening patches may shift
/// those coordinates or rename files, so the results are potential dependencies.
pub fn find_overlaps(series: &[&[UnifiedPatch]], strip_components: usize) -> Vec<SeriesOverlap> {
    let mut earlier_changes: std::collections::HashMap<&[u8], Vec<_>> =
        std::collections::HashMap::new();
    let mut overlaps = Vec::new();

    for (patch_index, files) in series.iter().enumerate() {
        for file in *files {
            let Some(path) = file_path(&file.orig_name, &file.mod_name, strip_components) else {
                continue;
            };
            if let Some(previous) = earlier_changes.get(path) {
                for input in file
                    .hunks
                    .iter()
                    .flat_map(|hunk| changed_ranges(hunk, false))
                {
                    for (earlier_patch, output) in previous {
                        if let Some(kind) = relationship(output, &input) {
                            overlaps.push(SeriesOverlap {
                                path: path.to_vec(),
                                earlier_patch: *earlier_patch,
                                later_patch: patch_index,
                                earlier_lines: output.clone(),
                                later_lines: input.clone(),
                                kind,
                            });
                        }
                    }
                }
            }
        }

        for file in *files {
            if let Some(path) = file_path(&file.mod_name, &file.orig_name, strip_components) {
                earlier_changes.entry(path).or_default().extend(
                    file.hunks
                        .iter()
                        .flat_map(|hunk| changed_ranges(hunk, true))
                        .map(|range| (patch_index, range)),
                );
            }
        }
    }

    overlaps
}

fn file_path<'a>(path: &'a [u8], fallback: &'a [u8], strip: usize) -> Option<&'a [u8]> {
    let path = if path == b"/dev/null" { fallback } else { path };
    if path == b"/dev/null" {
        return None;
    }
    path.splitn(strip.saturating_add(1), |byte| *byte == b'/')
        .nth(strip)
        .filter(|path| !path.is_empty())
}

fn changed_ranges(hunk: &Hunk, output: bool) -> Vec<Range<usize>> {
    let (start, count) = if output {
        (hunk.mod_pos, hunk.mod_range)
    } else {
        (hunk.orig_pos, hunk.orig_range)
    };
    let mut position = start.saturating_sub(usize::from(count != 0));
    let mut change_start = None;
    let mut ranges = Vec::new();

    for line in hunk.lines() {
        match line {
            HunkLine::ContextLine(_) => {
                if let Some(start) = change_start.take() {
                    ranges.push(start..position);
                }
                position = position.saturating_add(1);
            }
            HunkLine::InsertLine(_) | HunkLine::RemoveLine(_) => {
                change_start.get_or_insert(position);
                if matches!(line, HunkLine::InsertLine(_)) == output {
                    position = position.saturating_add(1);
                }
            }
        }
    }
    if let Some(start) = change_start {
        ranges.push(start..position);
    }

    ranges
}

fn relationship(a: &Range<usize>, b: &Range<usize>) -> Option<OverlapKind> {
    if a == b || (a.start < b.end && b.start < a.end) {
        Some(OverlapKind::Overlapping)
    } else if a.end == b.start || b.end == a.start {
        Some(OverlapKind::Adjacent)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unified::splitlines;

    fn parse(diff: &[u8]) -> UnifiedPatch {
        UnifiedPatch::parse_patch(splitlines(diff)).unwrap()
    }

    #[test]
    fn compares_changed_lines_across_patches() {
        let first = parse(b"--- a/f\n+++ b/f\n@@ -1,3 +1,4 @@\n a\n-b\n+B\n+C\n d\n");
        let overlap = parse(b"--- a/f\n+++ b/f\n@@ -3 +3 @@\n-C\n+c\n");
        let adjacent = parse(b"--- a/f\n+++ b/f\n@@ -4 +4 @@\n-d\n+D\n");
        let distant = parse(b"--- a/f\n+++ b/f\n@@ -5 +5 @@\n-e\n+E\n");
        let other = parse(b"--- a/g\n+++ b/g\n@@ -3 +3 @@\n-C\n+c\n");

        let matches = find_overlaps(&[&[first], &[overlap, adjacent, distant, other]], 1);
        assert_eq!(
            matches,
            vec![
                SeriesOverlap {
                    path: b"f".to_vec(),
                    earlier_patch: 0,
                    later_patch: 1,
                    earlier_lines: 1..3,
                    later_lines: 2..3,
                    kind: OverlapKind::Overlapping,
                },
                SeriesOverlap {
                    path: b"f".to_vec(),
                    earlier_patch: 0,
                    later_patch: 1,
                    earlier_lines: 1..3,
                    later_lines: 3..4,
                    kind: OverlapKind::Adjacent,
                },
            ]
        );
    }

    #[test]
    fn detects_a_deletion_and_insertion_at_the_same_boundary() {
        let deletion = parse(b"--- f\n+++ f\n@@ -3 +2,0 @@\n-c\n");
        let insertion = parse(b"--- f\n+++ f\n@@ -2,0 +3 @@\n+C\n");
        let matches = find_overlaps(&[&[deletion], &[insertion]], 0);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].kind, OverlapKind::Overlapping);
        assert_eq!(matches[0].earlier_lines, 2..2);
        assert_eq!(matches[0].later_lines, 2..2);
    }
}
