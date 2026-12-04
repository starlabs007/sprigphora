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
mod line_index;
mod model;
mod slug;

pub use build::parse;
pub use line_index::LineIndex;
pub use model::*;
pub use slug::Slugger;

use pulldown_cmark::Options;

/// The parser options from TDD §6.1.
pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
}
