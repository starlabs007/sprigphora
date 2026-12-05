//! Markdown source highlighting (M-7, TDD §7.2, decision C-2 from spike
//! S-01). No gpui: `sprig-ui` puts this into the editor.
//!
//! Two passes:
//!
//! 1. [`BlockParser`]: on each edit, an incremental parse of the
//!    tree-sitter-md **block** grammar. The result is a [`BlockTree`]: the
//!    tree and the text it was made from. It is `Send`, so the parse can run
//!    on a background thread, with an optional time budget.
//! 2. [`Highlighter::tokens`]: for the range that the editor paints, our
//!    block query, and the **inline** grammar on each `inline` and
//!    `pipe_table_cell` node in the range. The inline results are cached by
//!    content, with positions relative to the node, so an edit elsewhere
//!    keeps them.
//!
//! The result is [`TokenRun`]s: ranges with the [`MdToken`]s on them, in
//! priority order. [`resolve`] merges the token styles of a theme, field by
//! field: strong text in a heading keeps the heading color and gets the
//! strong weight.
//!
//! Code in fences and front matter (YAML, TOML) is not colored here: the
//! UI colors it with the gpui-component highlighter for its language (M-8,
//! M-10). [`embedded`] finds it.
//!
//! The highlighter only reads the text. It never changes it (F-11).

#![forbid(unsafe_code)]

use std::time::Duration;

mod highlight;
mod parse;
mod runs;

pub use highlight::{Embedded, Highlighter, MAX_CACHE_ENTRIES, TOML, YAML, embedded};
pub use parse::{BlockParser, BlockTree};
pub use runs::{TokenRun, merge_style, resolve};
pub use sprig_theme::{MdToken, TokenStyle};
/// Types of an edit for [`BlockTree::edit`]. The editor gives its edits in
/// this form.
pub use tree_sitter::{InputEdit, Point};

/// Most time that the UI thread parses after an edit (TDD §7.2, M-9). Over
/// it, the editor keeps the old styles and the parse goes on in the
/// background.
///
/// The goal is under 2 ms on the UI thread (#49). The parse checks the
/// time only between its steps, and a stop costs time too: with 2 ms here
/// the measured p95 was 2.2 ms. So 1.5 ms.
pub const UI_PARSE_BUDGET: Duration = Duration::from_micros(1500);

/// Prefix of the capture names in our queries: `md.` + an [`MdToken`] key.
pub const CAPTURE_PREFIX: &str = "md.";

/// The block query (tree-sitter-md block grammar).
pub const BLOCK_QUERY: &str = include_str!("../queries/block.scm");

/// The inline query (tree-sitter-md inline grammar).
pub const INLINE_QUERY: &str = include_str!("../queries/inline.scm");

/// The token of a capture name, for example `md.heading.1.text`.
pub fn token_of_capture(name: &str) -> Option<MdToken> {
    name.strip_prefix(CAPTURE_PREFIX)
        .and_then(MdToken::from_key)
}
