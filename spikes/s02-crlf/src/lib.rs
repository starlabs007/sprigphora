//! S-02 spike: line endings in gpui-component `EditorState`.
//!
//! `codec` is the candidate load/save transform for TDD §5.3/§5.4 (path B:
//! normalize to "\n" on load, restore "\r\n" on save). The editor tests are
//! in `tests/editor.rs`.

pub mod codec {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum LineEnding {
        Lf,
        CrLf,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ByteFormat {
        pub bom: bool,
        pub line_ending: LineEnding,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum DecodeError {
        NotUtf8,
        /// Mixed endings or a bare "\r": open read-only (C-5).
        MixedOrCr,
    }

    const BOM: &[u8] = b"\xEF\xBB\xBF";

    pub fn decode(bytes: &[u8]) -> Result<(String, ByteFormat), DecodeError> {
        let (bom, body) = match bytes.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, bytes),
        };
        let text = std::str::from_utf8(body).map_err(|_| DecodeError::NotUtf8)?;
        let b = text.as_bytes();
        let (mut lf, mut crlf) = (0usize, 0usize);
        for (i, &c) in b.iter().enumerate() {
            match c {
                b'\n' if i > 0 && b[i - 1] == b'\r' => crlf += 1,
                b'\n' => lf += 1,
                b'\r' if b.get(i + 1) != Some(&b'\n') => return Err(DecodeError::MixedOrCr),
                _ => {}
            }
        }
        let line_ending = match (lf, crlf) {
            (_, 0) => LineEnding::Lf,
            (0, _) => LineEnding::CrLf,
            _ => return Err(DecodeError::MixedOrCr),
        };
        let text = match line_ending {
            LineEnding::Lf => text.to_owned(),
            LineEnding::CrLf => text.replace("\r\n", "\n"),
        };
        Ok((text, ByteFormat { bom, line_ending }))
    }

    pub fn encode(text: &str, format: ByteFormat) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() + 3);
        if format.bom {
            out.extend_from_slice(BOM);
        }
        match format.line_ending {
            LineEnding::Lf => out.extend_from_slice(text.as_bytes()),
            LineEnding::CrLf => out.extend_from_slice(text.replace('\n', "\r\n").as_bytes()),
        }
        out
    }

    /// What the editor must do to text that enters the buffer (paste, drop,
    /// IME) in path B, so a "\r" never reaches the rope.
    pub fn normalize_insert(s: &str) -> std::borrow::Cow<'_, str> {
        if s.contains('\r') {
            std::borrow::Cow::Owned(s.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            std::borrow::Cow::Borrowed(s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::codec::*;

    const FIXTURES: &[&[u8]] = &[
        b"",
        b"a",
        b"# T\n\nline two\n",
        b"# T\n\nline two",
        b"# T\r\n\r\nline two\r\n",
        b"# T\r\n\r\nline two",
        b"\r\n",
        b"\r\n\r\n",
        b"\n\n",
        b"\xEF\xBB\xBF# BOM\r\nx\r\n",
        b"\xEF\xBB\xBF",
        "unicode \u{1F600} e\u{301}\r\n\u{4E2D}\u{6587}\r\n".as_bytes(),
    ];

    #[test]
    fn round_trip_fixtures() {
        for &bytes in FIXTURES {
            let (text, fmt) = decode(bytes).unwrap();
            assert!(!text.contains('\r'), "{bytes:?}");
            assert_eq!(encode(&text, fmt), bytes, "{bytes:?}");
        }
    }

    #[test]
    fn rejects_mixed_and_cr() {
        for bytes in [&b"a\r\nb\n"[..], b"a\rb", b"a\r", b"\r"] {
            assert_eq!(decode(bytes), Err(DecodeError::MixedOrCr), "{bytes:?}");
        }
    }

    /// Small exhaustive check: every string of length <= 6 over an alphabet
    /// with "\r" and "\n" that decodes must round-trip exactly.
    #[test]
    fn round_trip_exhaustive_small() {
        let alpha = [b'a', b'\r', b'\n', b' '];
        let mut n = 0;
        for len in 0..=6u32 {
            for mut k in 0..4usize.pow(len) {
                let mut s = Vec::new();
                for _ in 0..len {
                    s.push(alpha[k % 4]);
                    k /= 4;
                }
                if let Ok((text, fmt)) = decode(&s) {
                    assert_eq!(encode(&text, fmt), s, "{s:?}");
                    n += 1;
                }
            }
        }
        assert!(n > 1000);
    }

    #[test]
    fn edited_crlf_text_saves_as_pure_crlf() {
        let (mut text, fmt) = decode(b"a\r\nb\r\n").unwrap();
        text.insert_str(1, "\nnew"); // what Enter does in the editor
        text.push_str(&normalize_insert("pasted\r\nline\r\n"));
        let out = encode(&text, fmt);
        assert_eq!(out, b"a\r\nnew\r\nb\r\npasted\r\nline\r\n");
        assert_eq!(decode(&out).unwrap().1.line_ending, LineEnding::CrLf);
    }
}
