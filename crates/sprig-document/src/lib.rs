//! Documents of Sprigphora: text, load and save (TDD §5).
//!
//! - [`decode`] and [`encode`]: bytes to text and back. The text has `"\n"`
//!   line endings only (C-7); [`ByteFormat`] records the BOM and the line
//!   endings, so that `encode(decode(b)) == b` for every file that opens
//!   editable (F-11). A file that is not UTF-8 is decoded from the encoding
//!   that `chardetng` detects and opens read-only (F-10).
//! - [`Document`]: the latest text snapshot (C-1), its version and dirty
//!   state, and the [`SaveJob`] of a save.
//! - [`write_atomic`] and [`check_disk`]: the atomic write and the check for
//!   changes by other apps (TDD §5.4).
//!
//! This crate writes a file only in a save that the user starts. It has no
//! gpui dependency (TDD §2, rule 4).
//!
//! ```
//! use sprig_document::{LineEnding, decode};
//!
//! let doc = decode(b"# Hi\r\n\r\ntext\r\n");
//! assert_eq!(doc.text, "# Hi\n\ntext\n");
//! assert_eq!(doc.format.line_ending, LineEnding::CrLf);
//! assert_eq!(doc.read_only(), None);
//! ```

#![forbid(unsafe_code)]

mod disk;
mod document;
pub mod find;
mod format;

pub use disk::{DiskChange, DiskCheck, DiskState, check_disk, disk_change, hash, write_atomic};
pub use document::{Document, LoadError, SaveJob, SaveOutcome, Saved, load};
pub use format::{
    BINARY_CHECK_BYTES, BOM, ByteFormat, Decoded, LineEnding, ReadOnlyReason, decode, encode,
    is_binary, normalize_line_endings,
};
/// The rope type of the document text (the same as the editor's, C-1).
pub use ropey::Rope;
