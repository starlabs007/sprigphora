//! gpui views of Sprigphora.
//!
//! This crate and `sprigphora` are the only crates that use gpui and
//! gpui-component (TDD §3). The core logic lives in the `sprig-*` crates
//! without gpui.

pub mod actions;
pub mod layout;
pub mod settings;
pub mod strings;
mod workspace_view;

pub use settings::{SettingsProblem, SettingsStore};
pub use workspace_view::{SidebarPanel, WorkspaceView, workspace_name};
