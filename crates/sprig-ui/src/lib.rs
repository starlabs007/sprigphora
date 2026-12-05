//! gpui views of Sprigphora.
//!
//! This crate and `sprigphora` are the only crates that use gpui and
//! gpui-component (TDD §3). The core logic lives in the `sprig-*` crates
//! without gpui.

pub mod actions;
pub mod file_tree;
pub mod layout;
pub mod strings;
mod workspace_view;

pub use file_tree::{FileTreeEvent, FileTreeView};
pub use workspace_view::{SidebarPanel, WorkspaceView, workspace_name};
