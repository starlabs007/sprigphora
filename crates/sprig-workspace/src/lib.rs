//! Workspace model for Sprigphora.
//!
//! Holds the workspace model, the file tree model, the file index and the
//! file watcher behind a `Watcher` trait (TDD §8). This crate has no gpui
//! dependency (TDD §2, rule 4).
//!
//! M0 (issue #24) has the workspace, the lazy file tree with its update API
//! and the file walk for the tree filter. M1-09 (issue #54) adds the
//! watcher. The file index comes with Quick Open (M1-10).

#![forbid(unsafe_code)]

mod notify_watcher;
mod sort;
mod tabs;
mod tree;
mod tree_update;
mod walk;
mod watch;
mod workspace;

pub use notify_watcher::NotifyWatcher;
pub use sort::{compare_entries, natural_cmp};
pub use tabs::{
    ClosedTabs, MAX_CLOSED_TABS, MAX_TAB_NUMBER, Tab, TabId, WorkspaceState, same_file, tab_details,
};
pub use tree::{
    Entry, FileTree, GIT_DIR_NAME, Node, NodeId, NodeKind, Row, is_hidden_name, kind_of,
    read_folder,
};
pub use tree_update::{TreeChange, resolve_tree_changes};
pub use walk::{filter_files, walk_files};
pub use watch::{
    BatchSink, Batcher, DEBOUNCE_WINDOW, FsEvent, MAX_BATCH_PATHS, Recursion, WatchHandle, Watcher,
    in_git_dir,
};
pub use workspace::Workspace;
