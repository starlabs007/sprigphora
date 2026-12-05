//! Document text and file load for Sprigphora (TDD §5).
//!
//! M0 (issue #26) has the read-only load of TDD §5.3: read the bytes,
//! remove a UTF-8 BOM, decode UTF-8, detect the line endings and normalize
//! them to `"\n"` (C-7, from spike S-02). The `Document` with its snapshots,
//! the save (§5.4), `chardetng` for other encodings (F-10) and the F-11
//! round-trip corpus come in M1.
//!
//! This crate never writes a file in M0. It has no gpui dependency (TDD §2,
//! rule 4).
//!
//! ```
//! use sprig_document::{LineEnding, decode};
//!
//! let doc = decode(b"# Hi\r\n\r\ntext\r\n").unwrap();
//! assert_eq!(doc.text, "# Hi\n\ntext\n");
//! assert_eq!(doc.format.line_ending, LineEnding::CrLf);
//! assert_eq!(doc.read_only(), None);
//! ```

#![forbid(unsafe_code)]

use std::{io, path::Path};

/// The UTF-8 byte order mark.
pub const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The line endings of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    /// `"\n"` only (or no line break at all).
    Lf,
    /// `"\r\n"` only.
    CrLf,
    /// Old Mac `"\r"`, or a mix of endings. The file opens read-only (C-5).
    Mixed,
}

/// How the text was stored on disk, so that a save can write it back the
/// same way (TDD §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteFormat {
    /// The file starts with a UTF-8 BOM.
    pub bom: bool,
    /// The line endings.
    pub line_ending: LineEnding,
    /// The file ends with a line break. Only recorded, never changed.
    pub final_newline: bool,
}

/// Why a document opens read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// The file has old Mac or mixed line endings (C-5).
    MixedLineEndings,
}

/// Decoded file text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// The text, with every line ending as `"\n"`. Never has `"\r"`.
    pub text: String,
    /// How the bytes were stored.
    pub format: ByteFormat,
}

impl Decoded {
    /// Why this text must not be edited, if it must not.
    pub fn read_only(&self) -> Option<ReadOnlyReason> {
        (self.format.line_ending == LineEnding::Mixed).then_some(ReadOnlyReason::MixedLineEndings)
    }
}

/// A file that cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The file cannot be read.
    #[error("cannot read the file: {0}")]
    Io(#[from] io::Error),
    /// The file is not UTF-8. M0 does not show it (F-10: M1 decodes other
    /// encodings read-only).
    #[error("the file is not UTF-8")]
    NotUtf8,
}

/// Decode file bytes (TDD §5.3 steps 2 to 5).
///
/// Mixed and old Mac endings give text with `"\n"` too, so the preview can
/// show it, but [`Decoded::read_only`] says that it must not be edited:
/// a save could not give back the same bytes (C-5).
pub fn decode(bytes: &[u8]) -> Result<Decoded, LoadError> {
    let (bom, body) = match bytes.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let text = std::str::from_utf8(body).map_err(|_| LoadError::NotUtf8)?;
    let line_ending = line_ending(text.as_bytes());
    let final_newline = text.ends_with('\n') || text.ends_with('\r');
    let text = match line_ending {
        LineEnding::Lf => text.to_owned(),
        LineEnding::CrLf => text.replace("\r\n", "\n"),
        LineEnding::Mixed => normalize_line_endings(text).into_owned(),
    };
    Ok(Decoded {
        text,
        format: ByteFormat {
            bom,
            line_ending,
            final_newline,
        },
    })
}

/// Change every `"\r\n"` and bare `"\r"` in `text` to `"\n"`.
///
/// The Paste guard of the editor (C-7, TDD §7.1) uses it, so that no
/// `"\r"` gets into the editor text. Text with no `"\r"` is not copied.
///
/// ```
/// use sprig_document::normalize_line_endings;
///
/// assert_eq!(normalize_line_endings("a\r\nb\rc\n"), "a\nb\nc\n");
/// ```
pub fn normalize_line_endings(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

/// Read and decode the file at `path` (TDD §5.3). Call it on the
/// background executor: it blocks on file I/O. It only reads.
pub fn load(path: &Path) -> Result<Decoded, LoadError> {
    decode(&std::fs::read(path)?)
}

fn line_ending(bytes: &[u8]) -> LineEnding {
    let (mut lf, mut crlf) = (0usize, 0usize);
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' if i > 0 && bytes[i - 1] == b'\r' => crlf += 1,
            b'\n' => lf += 1,
            b'\r' if bytes.get(i + 1) != Some(&b'\n') => return LineEnding::Mixed,
            _ => {}
        }
    }
    match (lf, crlf) {
        (_, 0) => LineEnding::Lf,
        (0, _) => LineEnding::CrLf,
        _ => LineEnding::Mixed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(bytes: &[u8]) -> ByteFormat {
        decode(bytes).unwrap().format
    }

    #[test]
    fn line_endings_are_detected_and_normalized() {
        for (bytes, ending, text) in [
            (&b""[..], LineEnding::Lf, ""),
            (b"a", LineEnding::Lf, "a"),
            (b"# T\n\nline\n", LineEnding::Lf, "# T\n\nline\n"),
            (b"# T\r\n\r\nline\r\n", LineEnding::CrLf, "# T\n\nline\n"),
            (b"# T\r\n\r\nline", LineEnding::CrLf, "# T\n\nline"),
            (b"a\r\nb\n", LineEnding::Mixed, "a\nb\n"),
            (b"a\rb", LineEnding::Mixed, "a\nb"),
            (b"\r", LineEnding::Mixed, "\n"),
        ] {
            let decoded = decode(bytes).unwrap();
            assert_eq!(decoded.format.line_ending, ending, "{bytes:?}");
            assert_eq!(decoded.text, text, "{bytes:?}");
            assert!(!decoded.text.contains('\r'));
        }
    }

    #[test]
    fn bom_and_final_newline_are_recorded() {
        let decoded = decode(b"\xEF\xBB\xBF# BOM\r\nx\r\n").unwrap();
        assert_eq!(decoded.text, "# BOM\nx\n");
        assert_eq!(
            decoded.format,
            ByteFormat {
                bom: true,
                line_ending: LineEnding::CrLf,
                final_newline: true
            }
        );
        assert!(!format(b"x").final_newline);
        assert!(format(b"x\r").final_newline);
        assert!(format(BOM).bom);
    }

    #[test]
    fn mixed_endings_are_read_only() {
        assert_eq!(decode(b"a\n").unwrap().read_only(), None);
        assert_eq!(decode(b"a\r\n").unwrap().read_only(), None);
        assert_eq!(
            decode(b"a\r\nb\n").unwrap().read_only(),
            Some(ReadOnlyReason::MixedLineEndings)
        );
    }

    #[test]
    fn non_utf8_is_an_error() {
        // "é" in Latin-1.
        assert!(matches!(decode(b"caf\xE9"), Err(LoadError::NotUtf8)));
        // A BOM does not make bad bytes good.
        assert!(matches!(
            decode(b"\xEF\xBB\xBF\xFF"),
            Err(LoadError::NotUtf8)
        ));
    }

    #[test]
    fn unicode_is_kept() {
        let text = "unicode \u{1F600} e\u{301}\r\n\u{4E2D}\u{6587}\r\n";
        let decoded = decode(text.as_bytes()).unwrap();
        assert_eq!(decoded.text, text.replace("\r\n", "\n"));
    }

    #[test]
    fn load_reads_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, b"a\r\n").unwrap();
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(load(&path).unwrap().text, "a\n");
        assert_eq!(std::fs::read(&path).unwrap(), b"a\r\n");
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        assert!(matches!(
            load(&dir.path().join("missing.md")),
            Err(LoadError::Io(_))
        ));
    }
}
