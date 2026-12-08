//! Search for Sprigphora (TDD §8.4).
//!
//! - The Quick Open matcher ([`match_paths`], M1-10, issue #55).
//! - Workspace search ([`search`], M2-01, issue #105).
//!
//! This crate has no gpui dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]

mod quick_open;
mod workspace_search;

pub use quick_open::{MAX_RESULTS, MatchTier, PathMatch, file_name_start, match_paths};
pub use workspace_search::{
    FileMatches, LineMatch, MAX_PREVIEW_LINE_CHARS, MAX_SEARCH_FILE_BYTES, MAX_SEARCH_MATCHES,
    MAX_SEARCH_THREADS, PREVIEW_CHARS_BEFORE_MATCH, SearchError, SearchEvent, SearchHandle,
    SearchQuery, SearchRequest, SearchSummary, SkipReason, search,
};
