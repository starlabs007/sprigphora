//! Recent workspaces and files (F-7) as a gpui global. File ▸ Open Recent,
//! the empty Quick Open list (#55 Q2) and the session file read it.

use std::path::{Path, PathBuf};

use gpui::{App, Global};
use sprig_workspace::RecentLists;

/// The recent workspaces and files of the app. The menus and the session
/// file observe this global.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RecentItems(RecentLists);

impl Global for RecentItems {}

impl RecentItems {
    /// Set the lists (from the session file at start).
    pub fn init(lists: RecentLists, cx: &mut App) {
        cx.set_global(Self(lists));
    }

    /// The lists, the most recent first.
    pub fn lists(cx: &App) -> &RecentLists {
        static EMPTY: RecentLists = RecentLists {
            workspaces: Vec::new(),
            files: Vec::new(),
        };
        cx.try_global::<Self>().map_or(&EMPTY, |items| &items.0)
    }

    /// The user opened the workspace folder `path`. macOS gets it too
    /// (Dock menu, Apple menu ▸ Recent Items; #56 Q2).
    pub fn add_workspace(path: &Path, cx: &mut App) {
        cx.add_recent_document(path);
        Self::change(cx, |lists| lists.add_workspace(path.to_path_buf()));
    }

    /// The user opened or saved the file `path`. macOS gets it too.
    pub fn add_file(path: &Path, cx: &mut App) {
        cx.add_recent_document(path);
        Self::change(cx, |lists| lists.add_file(path.to_path_buf()));
    }

    /// `path` cannot open: remove it from the lists.
    pub fn remove(path: &Path, cx: &mut App) {
        Self::change(cx, |lists| lists.remove(path));
    }

    /// Forget all recent items (File ▸ Open Recent ▸ Clear Menu).
    pub fn clear(cx: &mut App) {
        Self::change(cx, |lists| {
            let changed = !lists.is_empty();
            *lists = RecentLists::default();
            changed
        });
    }

    /// The recent files in the folder `root`, relative to it, the most
    /// recent first.
    pub fn files_in(root: &Path, cx: &App) -> Vec<PathBuf> {
        Self::lists(cx)
            .files
            .iter()
            .filter_map(|path| path.strip_prefix(root).ok())
            .map(Path::to_path_buf)
            .collect()
    }

    /// Run `f` on the lists. Only a change (`f` returns `true`) notifies
    /// the observers.
    fn change(cx: &mut App, f: impl FnOnce(&mut RecentLists) -> bool) {
        let mut items = cx.try_global::<Self>().cloned().unwrap_or_default();
        if f(&mut items.0) {
            cx.set_global(items);
        }
    }
}
