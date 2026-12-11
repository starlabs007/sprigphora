//! Workspace model for Sprigphora.
//!
//! Holds the workspace model, the file tree model, the file index and the
//! file watcher behind a `Watcher` trait (TDD §8). This crate has no gpui
//! dependency (TDD §2, rule 4).
//!
//! M0 (issue #24) has the workspace, the lazy file tree with its update API
//! and the file walk for the tree filter. M1-09 (issue #54) adds the
//! watcher; M1-10 (issue #55) the file index for Quick Open and the
//! visibility classes; M1-11 (issue #56) the session file; M1-23 (issue #88)
//! the file tree state in it. M3-09 (issue #132) the ignore rules of a
//! repository for the git store.

#![forbid(unsafe_code)]

mod index;
mod notify_watcher;
mod repo_ignore;
mod session;
mod sort;
mod tabs;
mod tree;
mod tree_update;
mod visibility;
mod walk;
mod watch;
mod workspace;

pub use index::{FileIndex, IGNORE_FILE_NAMES, changed_targets};
pub use notify_watcher::NotifyWatcher;
pub use repo_ignore::{GIT_INFO_EXCLUDE, GITIGNORE_FILE_NAME, RepoIgnore, is_gitignore};
pub use session::{
    ClosedWorkspaces, CommitDraftSession, DiffSession, EditorSession, FrameState, GitRowSession,
    GitSession, MAX_RECENT_FILES, MAX_RECENT_WORKSPACES, MAX_RESTORED_FOLDERS, MAX_VIEW_STATES,
    PreviewTop, RecentLists, SESSION_VERSION, SearchSession, Session, SessionDiffLayout,
    SessionError, SessionGitGroup, SessionMode, SessionPanel, SessionSplit, TabSession,
    TreeSession, ViewStates, WindowFrame, WindowSession, is_tree_path, load_session, parse_session,
    read_session, session_text, write_session_text,
};
pub use sort::{compare_entries, natural_cmp};
pub use tabs::{
    ClosedTabs, DiffSide, DiffTarget, MAX_CLOSED_TABS, MAX_TAB_NUMBER, Tab, TabId, WorkspaceState,
    same_file, tab_bar_details, tab_details,
};
pub use tree::{
    Entry, FileTree, Node, NodeId, NodeKind, RestoredFolder, Row, kind_of, read_folder,
    read_restored_folders,
};
pub use tree_update::{TreeChange, resolve_tree_changes};
pub use visibility::{
    APPLE_DOUBLE_PREFIX, GIT_DIR_NAME, IgnoredFiles, NEVER_SHOWN_NAMES, is_never_shown,
    is_never_shown_path,
};
pub use walk::{filter_files, find_repo_roots, walk_files};
pub use watch::{
    BatchSink, Batcher, DEBOUNCE_WINDOW, FsEvent, MAX_BATCH_PATHS, Recursion, WatchHandle, Watcher,
    in_git_dir,
};
pub use workspace::Workspace;
