//! Markdown model for Sprigphora.
//!
//! Parses Markdown with pulldown-cmark into a block model with source ranges
//! (TDD §6). This crate has no gpui dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]
