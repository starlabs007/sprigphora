//! Markdown model for Sprigphora.
//!
//! Parses Markdown with pulldown-cmark into a block model with source ranges
//! (TDD §6). This crate has no gpui dependency (TDD §2, rule 4).
//!
//! ```
//! let doc = sprig_markdown::parse("# Hi\n\nSee www.example.com\n", 1);
//! assert_eq!(doc.headings[0].slug, "hi");
//! ```

#![forbid(unsafe_code)]

pub mod autolink;
mod build;
pub mod commands;
mod line_index;
mod model;
mod slug;

pub use build::parse;
pub use line_index::LineIndex;
pub use model::*;
pub use slug::Slugger;

use pulldown_cmark::Options;

/// The parser options from TDD §6.1, for the text after the front matter.
///
/// No metadata block options: pulldown-cmark finds a metadata block on any
/// line, but front matter is only at the start of the file (M-10, #73).
/// [`parse`] finds the front matter with [`front_matter_options`].
pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
}

/// [`options`] plus YAML (`---`) and TOML (`+++`) metadata blocks: for the
/// start of the file only.
pub fn front_matter_options() -> Options {
    options()
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
}
