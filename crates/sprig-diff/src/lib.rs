//! Line diff, word diff, gutter marks and diff rows (TDD §9.5, §9.6,
//! issue #122).
//!
//! - [`LineDiff`]: the line diff of two texts as [`Hunk`]s, with the
//!   histogram algorithm of `imara-diff`.
//! - [`LineDiff::gutter_marks`]: `Added`, `Modified` and `Deleted` line
//!   ranges for the editor gutter (G-4).
//! - [`LineDiff::side_by_side`] and [`LineDiff::inline`]: the rows of the
//!   diff view (G-7, G-8).
//! - [`diff_words`] and [`WordDiffs`]: changed byte ranges inside changed
//!   line pairs.
//! - [`Lines`]: line access and line-to-byte conversion for a text.
//!
//! Lines are zero-based and ranges are half-open. A line includes its line
//! ending in the compare, as in git: `"a\r\n"` and `"a\n"` are different
//! lines, and so are `"a"` and `"a\n"` (no final newline). Callers that
//! diff a file against the editor text decode both with
//! `sprig_document::decode`, which makes all line endings `"\n"`.
//!
//! The work is synchronous and pure: callers run it on the background
//! executor. This crate has no gpui dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]

mod line_diff;
mod lines;
mod rows;
mod words;

#[cfg(test)]
mod tests;

pub use line_diff::{GutterMark, Hunk, LineDiff, MarkKind};
pub use lines::Lines;
pub use rows::{InlineRow, SideRow};
pub use words::{WORD_DIFF_MAX_LINE_CHARS, WORD_DIFF_MAX_WORK, WordDiff, WordDiffs, diff_words};
