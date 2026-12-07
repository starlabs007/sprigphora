//! Bytes to text and back (TDD §5.3 steps 2 to 5, §5.4 step 3).
//!
//! [`decode`] and [`encode`] are exact inverses for every file that opens
//! editable (F-11): `encode(decode(b)) == b`.

use std::borrow::Cow;

use encoding_rs::Encoding;

/// The UTF-8 byte order mark.
pub const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The line endings of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// `"\n"` only (or no line break at all).
    #[default]
    Lf,
    /// `"\r\n"` only.
    CrLf,
    /// Old Mac `"\r"`, or a mix of endings. The file opens read-only (C-5).
    Mixed,
}

impl LineEnding {
    /// The bytes of one line break. `Mixed` files are read-only and never
    /// encoded; they get `"\n"`.
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::CrLf => "\r\n",
            LineEnding::Lf | LineEnding::Mixed => "\n",
        }
    }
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

impl Default for ByteFormat {
    /// The format of a new file: UTF-8 with no BOM, `"\n"` line endings.
    fn default() -> Self {
        Self {
            bom: false,
            line_ending: LineEnding::Lf,
            final_newline: false,
        }
    }
}

/// How many bytes at the start of a file [`is_binary`] looks at. The same
/// as git (`FIRST_FEW_BYTES`), so a file that git shows as binary does not
/// open here either.
pub const BINARY_CHECK_BYTES: usize = 8000;

/// Whether `bytes` are not text (F-3): a NUL byte in the first
/// [`BINARY_CHECK_BYTES`], as git checks. A UTF-16 file has NUL bytes, so a
/// UTF-16 BOM makes it text (F-10).
pub fn is_binary(bytes: &[u8]) -> bool {
    if matches!(Encoding::for_bom(bytes), Some((encoding, _)) if encoding != encoding_rs::UTF_8) {
        return false;
    }
    bytes[..bytes.len().min(BINARY_CHECK_BYTES)].contains(&0)
}

/// Why a document opens read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// The file has old Mac or mixed line endings (C-5).
    MixedLineEndings,
    /// The file is not UTF-8 (F-10). The text was decoded from this
    /// encoding (its WHATWG name, for example `windows-1252`).
    Encoding(&'static str),
    /// The file has no write permission (for example Default Settings,
    /// K-1): a save would fail.
    NoWritePermission,
}

/// Decoded file text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// The text, with every line ending as `"\n"`. Never has `"\r"`.
    pub text: String,
    /// How the bytes were stored.
    pub format: ByteFormat,
    /// The encoding of a file that is not UTF-8 (F-10), else `None`.
    pub encoding: Option<&'static Encoding>,
}

impl Decoded {
    /// Why this text must not be edited, if it must not.
    pub fn read_only(&self) -> Option<ReadOnlyReason> {
        if let Some(encoding) = self.encoding {
            return Some(ReadOnlyReason::Encoding(encoding.name()));
        }
        (self.format.line_ending == LineEnding::Mixed).then_some(ReadOnlyReason::MixedLineEndings)
    }
}

/// Decode file bytes (TDD §5.3 steps 2 to 5).
///
/// Bytes that are not UTF-8 are decoded from the encoding that `chardetng`
/// detects (or a UTF-16 BOM gives), and [`Decoded::read_only`] says why the
/// text must not be edited (F-10). Mixed and old Mac endings give text with
/// `"\n"` too, so the preview can show it, but such text is read-only as
/// well: a save could not give back the same bytes (C-5).
pub fn decode(bytes: &[u8]) -> Decoded {
    let (bom, body) = match bytes.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let (text, encoding) = match std::str::from_utf8(body) {
        Ok(text) => (Cow::Borrowed(text), None),
        Err(_) => {
            let (text, encoding) = decode_legacy(body);
            (Cow::Owned(text), Some(encoding))
        }
    };
    let line_ending = line_ending(text.as_bytes());
    let final_newline = text.ends_with('\n') || text.ends_with('\r');
    let text = match line_ending {
        LineEnding::Lf => text.into_owned(),
        LineEnding::CrLf => text.replace("\r\n", "\n"),
        LineEnding::Mixed => normalize_line_endings(&text).into_owned(),
    };
    Decoded {
        text,
        format: ByteFormat {
            bom: bom && encoding.is_none(),
            line_ending,
            final_newline,
        },
        encoding,
    }
}

/// Decode bytes that are not UTF-8: a UTF-16 BOM gives the encoding, else
/// `chardetng` guesses it.
fn decode_legacy(bytes: &[u8]) -> (String, &'static Encoding) {
    let (encoding, body) = match Encoding::for_bom(bytes) {
        Some((encoding, bom_len)) if encoding != encoding_rs::UTF_8 => {
            (encoding, &bytes[bom_len..])
        }
        _ => {
            let mut detector = chardetng::EncodingDetector::new();
            detector.feed(bytes, true);
            // No top-level domain hint; the bytes are not UTF-8.
            (detector.guess(None, false), bytes)
        }
    };
    let (text, _) = encoding.decode_without_bom_handling(body);
    (text.into_owned(), encoding)
}

/// Encode `text` the way the file was stored (TDD §5.4 step 3): `"\n"` →
/// `"\r\n"` for `CrLf`, then the BOM if the file had one. This is the only
/// transform, and it is the exact inverse of [`decode`] (F-11).
///
/// Safety net: a `"\r"` in the text (which the Paste guard should stop)
/// becomes the file's line ending, so a save never writes a mixed file.
///
/// ```
/// use sprig_document::{ByteFormat, LineEnding, decode, encode};
///
/// let bytes = b"\xEF\xBB\xBF# Hi\r\n\r\ntext";
/// let decoded = decode(bytes);
/// assert_eq!(encode(&decoded.text, decoded.format), bytes);
/// ```
pub fn encode(text: &str, format: ByteFormat) -> Vec<u8> {
    let text = normalize_line_endings(text);
    let ending = format.line_ending.as_str();
    let mut bytes = Vec::with_capacity(BOM.len() + text.len() + text.len() / 32);
    if format.bom {
        bytes.extend_from_slice(BOM);
    }
    if ending == "\n" {
        bytes.extend_from_slice(text.as_bytes());
    } else {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                bytes.extend_from_slice(ending.as_bytes());
            }
            bytes.extend_from_slice(line.as_bytes());
        }
    }
    bytes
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
pub fn normalize_line_endings(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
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
        decode(bytes).format
    }

    #[test]
    fn a_nul_byte_near_the_start_is_binary() {
        assert!(is_binary(b"GIF89a\0\0"));
        assert!(!is_binary(b"fn main() {}\n"));
        assert!(!is_binary(b""));
        // UTF-16 text has NUL bytes, but its BOM makes it text.
        assert!(!is_binary(b"\xFF\xFEa\0b\0"));
        assert!(!is_binary(b"\xFE\xFF\0a\0b"));
        // Only the first bytes count, as in git.
        let mut late = vec![b'a'; BINARY_CHECK_BYTES];
        late.push(0);
        assert!(!is_binary(&late));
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
            let decoded = decode(bytes);
            assert_eq!(decoded.format.line_ending, ending, "{bytes:?}");
            assert_eq!(decoded.text, text, "{bytes:?}");
            assert!(!decoded.text.contains('\r'));
        }
    }

    #[test]
    fn bom_and_final_newline_are_recorded() {
        let decoded = decode(b"\xEF\xBB\xBF# BOM\r\nx\r\n");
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
        assert_eq!(decode(b"a\n").read_only(), None);
        assert_eq!(decode(b"a\r\n").read_only(), None);
        assert_eq!(
            decode(b"a\r\nb\n").read_only(),
            Some(ReadOnlyReason::MixedLineEndings)
        );
    }

    #[test]
    fn non_utf8_is_decoded_read_only() {
        // "café" in Latin-1: WHATWG maps it to windows-1252.
        let decoded = decode(b"caf\xE9 cr\xE8me br\xFBl\xE9e\r\n");
        assert_eq!(decoded.text, "café crème brûlée\n");
        assert_eq!(decoded.format.line_ending, LineEnding::CrLf);
        assert_eq!(
            decoded.read_only(),
            Some(ReadOnlyReason::Encoding("windows-1252"))
        );
        // A UTF-8 BOM does not make bad bytes good.
        let decoded = decode(b"\xEF\xBB\xBF\xFF");
        assert!(decoded.encoding.is_some());
        assert!(!decoded.format.bom);
    }

    #[test]
    fn utf16_with_bom_is_decoded() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "# Hi\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode(&bytes);
        assert_eq!(decoded.text, "# Hi\n");
        assert_eq!(
            decoded.read_only(),
            Some(ReadOnlyReason::Encoding("UTF-16LE"))
        );
    }

    #[test]
    fn unicode_is_kept() {
        let text = "unicode \u{1F600} e\u{301}\r\n\u{4E2D}\u{6587}\r\n";
        let decoded = decode(text.as_bytes());
        assert_eq!(decoded.text, text.replace("\r\n", "\n"));
    }

    #[test]
    fn encode_restores_the_byte_form() {
        let crlf = ByteFormat {
            bom: true,
            line_ending: LineEnding::CrLf,
            final_newline: false,
        };
        assert_eq!(encode("a\n\nb", crlf), b"\xEF\xBB\xBFa\r\n\r\nb");
        assert_eq!(encode("a\nb\n", ByteFormat::default()), b"a\nb\n");
        assert_eq!(encode("", crlf), BOM);
    }

    #[test]
    fn encode_maps_a_stray_cr_to_the_file_ending() {
        let crlf = ByteFormat {
            line_ending: LineEnding::CrLf,
            ..ByteFormat::default()
        };
        assert_eq!(encode("a\r\nb\rc\n", crlf), b"a\r\nb\r\nc\r\n");
        assert_eq!(encode("a\r\nb\rc", ByteFormat::default()), b"a\nb\nc");
    }
}
