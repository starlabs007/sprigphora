//! Workspace model for Sprigphora.
//!
//! Holds the workspace model, the file tree model, the file index and the
//! file watcher behind a `Watcher` trait (TDD §8). This crate has no gpui
//! dependency (TDD §2, rule 4).
//!
//! M0 (issue #24) has the workspace, the lazy file tree with its update API
//! and the file walk for the tree filter. The watcher and the file index
//! come in M1.

#![forbid(unsafe_code)]

mod sort;
mod tabs;
mod tree;
mod walk;
mod workspace;

pub use sort::{compare_entries, natural_cmp};
pub use tabs::{
    ClosedTabs, MAX_CLOSED_TABS, MAX_TAB_NUMBER, Tab, TabId, WorkspaceState, same_file, tab_details,
};
pub use tree::{
    Entry, FileTree, GIT_DIR_NAME, Node, NodeId, NodeKind, Row, is_hidden_name, kind_of,
    read_folder,
};
pub use walk::{filter_files, walk_files};
pub use workspace::Workspace;
