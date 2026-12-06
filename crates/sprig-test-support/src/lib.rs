//! Test support for Sprigphora.
//!
//! Fixtures, fakes (watcher, git backend) and helpers for tests. Each issue
//! adds the fixtures and fakes that it needs. This crate has no gpui
//! dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]

pub mod golden;
pub mod watcher;

pub use watcher::FakeWatcher;
