//! Whitespace and encoding checks for unified diff hunks.

use crate::unified::{HunkLine, UnifiedPatch};

/// A problem found in a hunk line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineIssue {
    /// A context or added line ends in spaces or tabs.
    TrailingWhitespace,
    /// The leading indentation of a context or added line uses both spaces and tabs.
    MixedIndentation,
    /// The line contains invalid UTF-8.
    InvalidUtf8,
    /// The line ends in CRLF and the patch also contains LF hunk lines, or vice versa.
    MixedLineEndings,
}

/// A diagnostic located by zero-based indices in a parsed patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDiagnostic {
    /// Index in the patch's hunk list.
    pub hunk_index: usize,
    /// Index in the hunk's line list.
    pub line_index: usize,
    /// Problem found on the line.
    pub issue: LineIssue,
}

/// Analyze hunk payloads, returning diagnostics in patch order.
///
/// Indentation and trailing whitespace checks cover context and added lines.
/// Encoding and line-ending checks also cover removed lines. If both CRLF and
/// LF occur, every terminated line gets a line-ending diagnostic. Unterminated
/// lines do not contribute to the line-ending check.
pub fn analyze_patch(patch: &UnifiedPatch) -> Vec<LineDiagnostic> {
    let mut has_crlf = false;
    let mut has_lf = false;
    for line in patch.hunks.iter().flat_map(|hunk| hunk.lines()) {
        let bytes = line.contents();
        if bytes.ends_with(b"\r\n") {
            has_crlf = true;
        } else if bytes.ends_with(b"\n") {
            has_lf = true;
        }
    }

    let mut diagnostics = Vec::new();
    for (hunk_index, hunk) in patch.hunks.iter().enumerate() {
        for (line_index, line) in hunk.lines().iter().enumerate() {
            let mut report = |issue| {
                diagnostics.push(LineDiagnostic {
                    hunk_index,
                    line_index,
                    issue,
                });
            };
            let bytes = line.contents();
            if !matches!(line, HunkLine::RemoveLine(_)) {
                let text = bytes
                    .strip_suffix(b"\r\n")
                    .or_else(|| bytes.strip_suffix(b"\n"))
                    .unwrap_or(bytes);
                if text.last().is_some_and(is_horizontal_whitespace) {
                    report(LineIssue::TrailingWhitespace);
                }
                let indent = &text[..text
                    .iter()
                    .position(|byte| !is_horizontal_whitespace(byte))
                    .unwrap_or(text.len())];
                if indent.contains(&b' ') && indent.contains(&b'\t') {
                    report(LineIssue::MixedIndentation);
                }
            }
            if std::str::from_utf8(bytes).is_err() {
                report(LineIssue::InvalidUtf8);
            }
            if has_crlf && has_lf && bytes.ends_with(b"\n") {
                report(LineIssue::MixedLineEndings);
            }
        }
    }
    diagnostics
}

fn is_horizontal_whitespace(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unified::splitlines;

    #[test]
    fn analyzes_byte_payloads_and_locates_each_problem() {
        let diff = b"--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n context\r\n- \told \n+ \tnew\xff \n";
        let patch = UnifiedPatch::parse_patch(splitlines(diff)).unwrap();
        let diagnostics = analyze_patch(&patch);
        assert_eq!(
            diagnostics
                .iter()
                .map(|d| (d.hunk_index, d.line_index, d.issue))
                .collect::<Vec<_>>(),
            vec![
                (0, 0, LineIssue::MixedLineEndings),
                (0, 1, LineIssue::MixedLineEndings),
                (0, 2, LineIssue::TrailingWhitespace),
                (0, 2, LineIssue::MixedIndentation),
                (0, 2, LineIssue::InvalidUtf8),
                (0, 2, LineIssue::MixedLineEndings),
            ],
        );
    }
}
