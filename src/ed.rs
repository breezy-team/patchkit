//! Parsing of ed-style patches

/// A patch in the ed format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdPatch {
    /// The hunks in the patch.
    pub hunks: Vec<EdHunk>,
}

impl crate::ContentPatch for EdPatch {
    fn apply_exact(&self, orig: &[u8]) -> Result<Vec<u8>, crate::ApplyError> {
        let lines = splitlines(orig).collect::<Vec<_>>();
        let result = self.apply(&lines).map_err(crate::ApplyError::Conflict)?;
        Ok(result)
    }
}

impl EdPatch {
    /// Apply the patch to the data.
    pub fn apply(&self, data: &[&[u8]]) -> Result<Vec<u8>, String> {
        let mut data = data.to_vec();
        // Number of lines added by earlier hunks minus the number removed.
        // Hunk line numbers refer to the original file, so they have to be
        // shifted by this offset before indexing into the patched data.
        let mut offset: isize = 0;
        for hunk in &self.hunks {
            match hunk {
                EdHunk::Add(start, _, added) => {
                    // In a normal-diff "NaM" hunk the text is appended after
                    // old line N, so the insertion index is N plus the offset.
                    let at = start
                        .checked_add_signed(offset)
                        .filter(|at| *at <= data.len())
                        .ok_or_else(|| format!("line {} does not exist", start))?;
                    data.insert(at, added);
                    offset += 1;
                }
                EdHunk::Remove(start, _, expected) => {
                    let index = hunk_line_index(*start, offset, data.len())?;
                    check_expected_line(*start, data[index], expected)?;
                    data.remove(index);
                    offset -= 1;
                }
                EdHunk::Change(start, _, expected, added) => {
                    let index = hunk_line_index(*start, offset, data.len())?;
                    check_expected_line(*start, data[index], expected)?;
                    data[index] = added.as_slice();
                }
            }
        }
        Ok(data.concat())
    }
}

/// Index into the patched data for a hunk line number from the original file.
fn hunk_line_index(start: usize, offset: isize, len: usize) -> Result<usize, String> {
    start
        .checked_sub(1)
        .and_then(|index| index.checked_add_signed(offset))
        .filter(|index| *index < len)
        .ok_or_else(|| format!("line {} does not exist", start))
}

fn check_expected_line(start: usize, existing: &[u8], expected: &[u8]) -> Result<(), String> {
    if existing != expected {
        return Err(format!(
            "line {} does not match expected: {:?} != {:?}",
            start,
            String::from_utf8_lossy(existing).to_string(),
            String::from_utf8_lossy(expected).to_string(),
        ));
    }
    Ok(())
}

/// A hunk in an ed patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EdHunk {
    /// Add lines.
    Add(usize, usize, Vec<u8>),

    /// Remove lines.
    Remove(usize, usize, Vec<u8>),

    /// Change lines
    Change(usize, usize, Vec<u8>, Vec<u8>),
}

/// Parse a hunk header.
pub fn parse_hunk_header(line: &[u8]) -> Option<(char, usize, usize)> {
    let cap = lazy_regex::BytesRegex::new("(\\d+)([adc])(\\d+)\n")
        .unwrap()
        .captures(line)?;

    let start = std::str::from_utf8(cap.get(1).unwrap().as_bytes())
        .ok()?
        .parse()
        .ok()?;
    let cmd = std::str::from_utf8(cap.get(2).unwrap().as_bytes())
        .ok()?
        .chars()
        .next()?;
    let end = std::str::from_utf8(cap.get(3).unwrap().as_bytes())
        .ok()?
        .parse()
        .ok()?;
    Some((cmd, start, end))
}

#[cfg(test)]
mod parse_hunk_header_tests {
    use super::*;

    #[test]
    fn test_parse_hunk_header() {
        assert_eq!(parse_hunk_header(b"5a10\n"), Some(('a', 5, 10)));
        assert_eq!(parse_hunk_header(b"5d10\n"), Some(('d', 5, 10)));
        assert_eq!(parse_hunk_header(b"5c10\n"), Some(('c', 5, 10)));
        assert_eq!(parse_hunk_header(b"5a\n"), None);
        assert_eq!(parse_hunk_header(b"a10\n"), None);
        assert_eq!(parse_hunk_header(b"5\n"), None);
        assert_eq!(parse_hunk_header(b"a\n"), None);
        assert_eq!(parse_hunk_header(b"\n"), None);
    }
}

/// Parse a line in a hunk.
pub fn parse_hunk_line<'a>(prefix: &[u8], line: &'a [u8]) -> Option<&'a [u8]> {
    if line.starts_with(prefix) {
        Some(&line[prefix.len()..])
    } else {
        None
    }
}

/// Split lines but preserve trailing newlines
pub fn splitlines(data: &[u8]) -> impl Iterator<Item = &'_ [u8]> {
    let mut start = 0;
    let mut end = 0;
    std::iter::from_fn(move || loop {
        if end == data.len() {
            if start == end {
                return None;
            }
            let line = &data[start..end];
            start = end;
            return Some(line);
        }
        let c = data[end];
        end += 1;
        if c == b'\n' {
            let line = &data[start..end];
            start = end;
            return Some(line);
        }
    })
}

impl EdPatch {
    /// Parse a patch in the ed format.
    pub fn parse_patch(patch: &[u8]) -> Result<EdPatch, Vec<u8>> {
        let mut hunks = Vec::new();
        let mut lines = splitlines(patch);
        while let Some(line) = lines.next() {
            if line.is_empty() {
                continue;
            }

            let (cmd, start, end) = match parse_hunk_header(line) {
                Some((cmd, start, end)) => (cmd, start, end),
                None => return Err(line.to_vec()),
            };

            let hunk = match cmd {
                'a' => {
                    let line = lines.next().ok_or_else(|| line.to_vec())?;
                    let data = parse_hunk_line(b"> ", line).ok_or_else(|| line.to_vec())?;
                    EdHunk::Add(start, end, data.to_vec())
                }
                'd' => {
                    let line = lines.next().ok_or_else(|| line.to_vec())?;
                    let data = parse_hunk_line(b"< ", line).ok_or_else(|| line.to_vec())?;
                    EdHunk::Remove(start, end, data.to_vec())
                }
                'c' => {
                    let line = lines.next().ok_or_else(|| line.to_vec())?;
                    let data = parse_hunk_line(b"< ", line).ok_or_else(|| line.to_vec())?;
                    if let Some(line) = lines.next() {
                        if line != b"---\n" {
                            return Err(line.to_vec());
                        }
                    } else {
                        return Err(line.to_vec());
                    }
                    let line = lines.next().ok_or_else(|| line.to_vec())?;
                    let data2 = parse_hunk_line(b"> ", line).ok_or_else(|| line.to_vec())?;
                    EdHunk::Change(start, end, data.to_vec(), data2.to_vec())
                }
                _ => return Err(line.to_vec()),
            };
            hunks.push(hunk)
        }
        Ok(EdPatch { hunks })
    }
}

#[cfg(test)]
mod apply_patch_tests {
    use super::*;

    #[test]
    fn test_apply_add() {
        let patch = EdPatch {
            hunks: vec![EdHunk::Add(0, 1, b"hello\n".to_vec())],
        };
        let data = &[&b"world\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap(), b"hello\nworld\n".to_vec());
    }

    #[test]
    fn test_apply_normal_diff_add_after_line() {
        let patch = EdPatch::parse_patch(b"1a2\n> b\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap(), b"a\nb\n".to_vec());
    }

    #[test]
    fn test_apply_normal_diff_add_at_top() {
        let patch = EdPatch::parse_patch(b"0a1\n> top\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap(), b"top\na\n".to_vec());
    }

    #[test]
    fn test_apply_normal_diff_remove_last_line() {
        let patch = EdPatch::parse_patch(b"1d0\n< a\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap(), b"".to_vec());
    }

    #[test]
    fn test_apply_normal_diff_change_with_different_line() {
        let patch = EdPatch::parse_patch(b"1c2\n< a\n---\n> x\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap(), b"x\n".to_vec());
    }

    #[test]
    fn test_apply_multi_hunk_add_offset() {
        let patch = EdPatch::parse_patch(b"0a1\n> top\n2a4\n> bottom\n").unwrap();
        let data = &[&b"a\n"[..], &b"b\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"top\na\nb\nbottom\n".to_vec());
    }

    #[test]
    fn test_apply_multi_hunk_remove_offset() {
        let patch = EdPatch::parse_patch(b"1d0\n< a\n3d1\n< c\n").unwrap();
        let data = &[&b"a\n"[..], &b"b\n"[..], &b"c\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"b\n".to_vec());
    }

    #[test]
    fn test_apply_multi_hunk_add_then_change() {
        let patch = EdPatch::parse_patch(b"0a1\n> top\n2c3\n< b\n---\n> x\n").unwrap();
        let data = &[&b"a\n"[..], &b"b\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"top\na\nx\n".to_vec());
    }

    #[test]
    fn test_apply_remove_then_add() {
        let patch = EdPatch::parse_patch(b"1d0\n< a\n2a3\n> x\n").unwrap();
        let data = &[&b"a\n"[..], &b"b\n"[..], &b"c\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"b\nx\nc\n".to_vec());
    }

    #[test]
    fn test_apply_zero_line_remove_is_an_error() {
        let patch = EdPatch::parse_patch(b"0d1\n< a\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap_err(), "line 0 does not exist");
    }

    #[test]
    fn test_apply_zero_line_change_is_an_error() {
        let patch = EdPatch::parse_patch(b"0c1\n< a\n---\n> x\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap_err(), "line 0 does not exist");
    }

    #[test]
    fn test_apply_add_past_end_is_an_error() {
        let patch = EdPatch::parse_patch(b"2a3\n> x\n").unwrap();
        let data = &[&b"a\n"[..]][..];
        assert_eq!(patch.apply(data).unwrap_err(), "line 2 does not exist");
    }

    #[test]
    fn test_apply_remove() {
        let patch = EdPatch {
            hunks: vec![EdHunk::Remove(2, 2, b"world\n".to_vec())],
        };
        let data = &[&b"hello\n"[..], &b"world\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"hello\n".to_vec());
    }

    #[test]
    fn test_apply_change() {
        let patch = EdPatch {
            hunks: vec![EdHunk::Change(
                2,
                2,
                b"world\n".to_vec(),
                b"hello\n".to_vec(),
            )],
        };
        let data = &[&b"hello\n"[..], &b"world\n"[..]];
        assert_eq!(patch.apply(data).unwrap(), b"hello\nhello\n".to_vec());
    }
}

#[cfg(test)]
mod parse_patch_tests {
    use super::*;

    #[test]
    fn test_parse_patch() {
        let patch = b"5a10
> hello
5d10
< hello
5c10
< hello
---
> hello
";
        let patch = EdPatch::parse_patch(patch).unwrap();
        assert_eq!(
            patch,
            EdPatch {
                hunks: vec![
                    EdHunk::Add(5, 10, b"hello\n".to_vec()),
                    EdHunk::Remove(5, 10, b"hello\n".to_vec()),
                    EdHunk::Change(5, 10, b"hello\n".to_vec(), b"hello\n".to_vec()),
                ]
            }
        );
    }
}
