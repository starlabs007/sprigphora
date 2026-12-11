//! gpui views of Sprigphora.
//!
//! This crate and `sprigphora` are the only crates that use gpui and
//! gpui-component (TDD §3). The core logic lives in the `sprig-*` crates
//! without gpui.

pub mod actions;
pub mod assets;
pub mod branch_picker;
pub mod code;
pub mod code_highlighter;
#[cfg(test)]
mod code_samples;
pub mod commit_box;
pub mod diff_view;
pub mod document_view;
pub mod editor_commands;
pub mod file_kind;
pub mod file_tree;
pub mod find_bar;
pub mod frame_rate;
pub mod git_actions;
pub mod git_gutter;
pub mod git_panel;
pub mod git_remote;
pub mod git_store;
pub mod highlighter;
pub mod hunk_popover;
pub mod idle;
pub mod images;
pub mod layout;
pub mod preview;
pub mod quick_open;
pub mod recent;
pub mod search_panel;
mod session;
pub mod settings;
pub mod strings;
pub mod theme;
pub mod tooltips;
pub mod watch;
mod workspace_view;
pub mod zoom;

pub use assets::SprigAssets;
pub use branch_picker::{BranchPicker, BranchPickerEvent, BranchRow, BranchRowKind};
pub use commit_box::{CommitBlock, CommitBox, CommitBoxEvent, CommitDraft, CommitTarget};
pub use diff_view::{DiffContent, DiffModel, DiffView, DiffViewEvent};
pub use document_view::{
    DiskNotice, DocumentEvent, DocumentView, MatchTarget, SplitLayout, ViewMode, ViewState,
};
pub use file_tree::{FileTreeEvent, FileTreeView};
pub use find_bar::{FindBar, FindBarEvent, FindMemory, FindOption};
pub use git_actions::{FileAction, FileActionKind, Trash};
pub use git_panel::{GitMessage, GitPanel, GitPanelEvent, GitRow};
pub use git_remote::{RemoteKind, RemoteProgress};
pub use git_store::{Badge, Git, GitGroup, GitOff, GitStore, GitStoreEvent, PanelEntry};
pub use preview::{PreviewEvent, PreviewView};
pub use quick_open::{FileIndexModel, QuickOpenEvent, QuickOpenView};
pub use recent::RecentItems;
pub use search_panel::{ResultRow, SearchPanel, SearchPanelEvent, SearchStatus};
pub use settings::{SettingsProblem, SettingsStore};
pub use sprig_markdown::commands::MAX_HEADING_LEVEL;
pub use sprig_workspace::{MAX_CLOSED_TABS, MAX_TAB_NUMBER, TabId};
pub use theme::ThemeStore;
pub use watch::FileWatcher;
pub use workspace_view::{
    GuardResult, LastActiveWorkspace, MenuChecks, SidebarPanel, StatusValues, WorkspaceView,
    external_drop_window, workspace_name,
};
pub use zoom::Zoom;
