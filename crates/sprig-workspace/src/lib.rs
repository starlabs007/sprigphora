//! Workspace model for Sprigphora.
//!
//! Holds the workspace model, the file tree model, the file index and the
//! file watcher behind a `Watcher` trait (TDD §8). This crate has no gpui
//! dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]
