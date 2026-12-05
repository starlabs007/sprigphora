//! JSON with comments and trailing commas → plain JSON.
//!
//! Comments and trailing commas become spaces, byte for byte, and line
//! breaks stay. So each byte of the result is at the same line and column
//! as in the source, and parse errors point to the right place in the
//! user's file.

const SPACE: u8 = b' ';

/// A block comment with no `*/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnclosedComment {
    /// Byte index of its `/*`.
    pub start: usize,
}

/// Replace `//` and `/* */` comments and trailing commas with spaces. Text
/// in strings does not change. A block comment with no end is an error: it
/// would hide the rest of the file, and the JSON parser cannot always see
/// that.
pub fn to_json(text: &str) -> Result<String, UnclosedComment> {
    let mut bytes = strip_comments(text.as_bytes())?;
    strip_trailing_commas(&mut bytes);
    // Only whole comments (all their bytes) and commas were replaced, so the
    // result is still valid UTF-8.
    Ok(String::from_utf8(bytes).expect("comment removal keeps UTF-8"))
}

fn strip_comments(src: &[u8]) -> Result<Vec<u8>, UnclosedComment> {
    let mut out = src.to_vec();
    let mut i = 0;
    while i < src.len() {
        match src[i] {
            b'"' => i = skip_string(src, i),
            b'/' if src.get(i + 1) == Some(&b'/') => {
                while i < src.len() && src[i] != b'\n' {
                    blank(&mut out, i);
                    i += 1;
                }
            }
            b'/' if src.get(i + 1) == Some(&b'*') => {
                let start = i;
                blank(&mut out, i);
                blank(&mut out, i + 1);
                i += 2;
                while i < src.len() && !src[i..].starts_with(b"*/") {
                    blank(&mut out, i);
                    i += 1;
                }
                if i == src.len() {
                    return Err(UnclosedComment { start });
                }
                blank(&mut out, i);
                blank(&mut out, i + 1);
                i += 2;
            }
            _ => i += 1,
        }
    }
    Ok(out)
}

/// Make the byte at `i` a space, but keep line breaks (lines must not move).
fn blank(out: &mut [u8], i: usize) {
    if !matches!(out[i], b'\n' | b'\r') {
        out[i] = SPACE;
    }
}

/// The index after the string that starts at `start` (a `"`).
fn skip_string(src: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < src.len() {
        match src[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    src.len()
}

/// Replace each comma that only white space separates from a `}` or `]`,
/// when a value is before it. Runs after [`strip_comments`], so comments are
/// white space here. A comma with no value before it (`[,]`, `"k": ,}`)
/// stays, so the parser reports it at its place.
fn strip_trailing_commas(bytes: &mut [u8]) {
    // The last byte that is not white space, outside strings.
    let mut prev = None;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b'"' => {
                i = skip_string(bytes, i);
                prev = Some(b'"');
                continue;
            }
            b',' => {
                let next = bytes[i + 1..]
                    .iter()
                    .find(|b| !b.is_ascii_whitespace())
                    .copied();
                let after_value = !matches!(prev, None | Some(b'{' | b'[' | b':' | b','));
                if after_value && matches!(next, Some(b'}' | b']')) {
                    bytes[i] = SPACE;
                    i += 1;
                    continue;
                }
            }
            _ => {}
        }
        if !byte.is_ascii_whitespace() {
            prev = Some(byte);
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::UnclosedComment;

    /// The result for a text with no open comment.
    fn to_json(text: &str) -> String {
        super::to_json(text).unwrap()
    }

    #[test]
    fn line_comments_become_spaces() {
        assert_eq!(
            to_json("{ // a\n\"k\": 1 // b\n}"),
            "{     \n\"k\": 1     \n}"
        );
    }

    #[test]
    fn block_comments_keep_lines() {
        assert_eq!(to_json("/* a\nb */{}"), "    \n    {}");
    }

    #[test]
    fn open_block_comment_is_an_error() {
        for (text, start) in [("{} /* open", 3), ("/*\n{}", 0), ("/*/", 0)] {
            assert_eq!(super::to_json(text), Err(UnclosedComment { start }));
        }
    }

    #[test]
    fn strings_do_not_change() {
        let text = r#"{"a": "// no", "b": "/* no */", "c": "\" // still", "d": ",}"}"#;
        assert_eq!(to_json(text), text);
    }

    #[test]
    fn trailing_commas_become_spaces() {
        assert_eq!(to_json("{\"a\": [1, 2,],\n}"), "{\"a\": [1, 2 ] \n}");
        assert_eq!(to_json("[1, // x\n]"), "[1      \n]");
        assert_eq!(to_json("{\"a\": \"s\",}"), "{\"a\": \"s\" }");
    }

    #[test]
    fn other_commas_stay() {
        assert_eq!(to_json("[1, 2]"), "[1, 2]");
        // Not trailing: the parser reports the error.
        assert_eq!(to_json("[1,, 2]"), "[1,, 2]");
        // No value before the comma: the parser reports it.
        assert_eq!(to_json("[,]"), "[,]");
        assert_eq!(to_json("{\"k\": ,}"), "{\"k\": ,}");
        assert_eq!(to_json("[1,,]"), "[1,,]");
    }

    #[test]
    fn non_ascii_in_comments_keeps_utf8() {
        assert_eq!(to_json("// é\n{}"), "     \n{}");
    }
}
