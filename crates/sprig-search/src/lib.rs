//! Search for Sprigphora (TDD §10).
//!
//! M1-10 (issue #55) has the Quick Open matcher ([`match_paths`]).
//! Workspace search (M2) comes later. This crate has no gpui dependency
//! (TDD §2, rule 4).

#![forbid(unsafe_code)]

mod quick_open;

pub use quick_open::{MAX_RESULTS, MatchTier, PathMatch, file_name_start, match_paths};
