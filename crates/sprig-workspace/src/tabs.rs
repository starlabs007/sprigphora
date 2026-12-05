//! Tabs of a workspace (T-1, T-2, TDD §8.1): the open tabs, the active tab
//! and the stack of closed tabs. No views: those of each tab live in the UI
//! crate, which finds them by [`TabId`].

use std::{
    collections::{HashMap, VecDeque},
    fs,
    os::unix::fs::MetadataExt as _,
    path::{Component, Path, PathBuf},
};

/// How many closed tabs ⌘⇧T can reopen, per window (#47 Q4).
pub const MAX_CLOSED_TABS: usize = 10;

/// The highest tab number that ⌘1–⌘9 go to. The last number goes to the
/// last tab, as in Safari, Chrome and VS Code (#47 Q1).
pub const MAX_TAB_NUMBER: usize = 9;

/// Whether two paths lead to one file: the same path, or the same file on
/// disk (other letter case on a case-insensitive volume, or a symlink).
/// Reads file metadata.
pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::metadata(a), fs::metadata(b)),
            (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino()
        )
}

/// Id of a tab, unique in one [`WorkspaceState`]. It stays the same when
/// the tab moves or its file gets a new path (Save As).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TabId(u64);

/// One open tab.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tab {
    /// The id of the tab.
    pub id: TabId,
    /// The file of the tab. `None` for an untitled document (⌘N).
    pub path: Option<PathBuf>,
}

/// Tab state of a workspace (TDD §8.1). v1.1 (W-2, W-3) puts a list of
/// workspaces in a window; this state stays per workspace.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct WorkspaceState {
    tabs: Vec<Tab>,
    active: Option<usize>,
    next_id: u64,
}

impl WorkspaceState {
    /// The open tabs, in bar order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// The index of the active tab, if a tab is open.
    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    /// The active tab, if a tab is open.
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active?)
    }

    /// The file of the active tab, if it has one.
    pub fn active_file(&self) -> Option<&Path> {
        self.active_tab()?.path.as_deref()
    }

    /// The index of the tab with `id`.
    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// The tab that shows the file at `path`, if one does.
    pub fn find_path(&self, path: &Path) -> Option<&Tab> {
        let shows = |same: fn(&Path, &Path) -> bool| {
            self.tabs
                .iter()
                .find(|tab| tab.path.as_deref().is_some_and(|p| same(p, path)))
        };
        // The same path first: two tabs can show one file (see Save As).
        shows(|a, b| a == b).or_else(|| shows(same_file))
    }

    /// Open the file at `path`. If a tab shows it already, that tab becomes
    /// active; else a new tab opens after the active tab. Returns the tab
    /// and whether it is new.
    pub fn open_file(&mut self, path: PathBuf) -> (TabId, bool) {
        if let Some(id) = self.find_path(&path).map(|tab| tab.id) {
            self.activate(id);
            return (id, false);
        }
        (self.insert(Some(path)), true)
    }

    /// Open a new tab after the active tab and make it active. `None` for
    /// an untitled document.
    pub fn insert(&mut self, path: Option<PathBuf>) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        let ix = self.active.map_or(self.tabs.len(), |active| active + 1);
        self.tabs.insert(ix, Tab { id, path });
        self.active = Some(ix);
        id
    }

    /// Make the tab with `id` active. Returns false if there is no such tab.
    pub fn activate(&mut self, id: TabId) -> bool {
        let ix = self.index_of(id);
        if ix.is_some() {
            self.active = ix;
        }
        ix.is_some()
    }

    /// Close the tab with `id` and return it. If it was active, the tab on
    /// its right becomes active; if there is none, the tab on its left
    /// (#47 Q2, as in Safari).
    pub fn close(&mut self, id: TabId) -> Option<Tab> {
        let ix = self.index_of(id)?;
        let tab = self.tabs.remove(ix);
        self.active = match self.active {
            _ if self.tabs.is_empty() => None,
            Some(active) if active > ix => Some(active - 1),
            Some(active) if active == ix => Some(ix.min(self.tabs.len() - 1)),
            active => active,
        };
        Some(tab)
    }

    /// Activate the next tab (⌃Tab, ⌘⇧]). After the last tab comes the
    /// first.
    pub fn activate_next(&mut self) {
        if let Some(active) = self.active {
            self.active = Some((active + 1) % self.tabs.len());
        }
    }

    /// Activate the previous tab (⌃⇧Tab, ⌘⇧[). Before the first tab comes
    /// the last.
    pub fn activate_previous(&mut self) {
        if let Some(active) = self.active {
            let count = self.tabs.len();
            self.active = Some((active + count - 1) % count);
        }
    }

    /// Activate tab `number` (⌘1–⌘9), counted from 1. [`MAX_TAB_NUMBER`]
    /// goes to the last tab. Nothing happens if there is no such tab.
    pub fn activate_number(&mut self, number: usize) {
        let ix = match number {
            0 => return,
            MAX_TAB_NUMBER.. => self.tabs.len().checked_sub(1),
            n => Some(n - 1).filter(|ix| *ix < self.tabs.len()),
        };
        if ix.is_some() {
            self.active = ix;
        }
    }

    /// The document of the tab with `id` is now at `path` (Save As). Tabs
    /// do not move.
    pub fn set_path(&mut self, id: TabId, path: PathBuf) {
        if let Some(ix) = self.index_of(id) {
            self.tabs[ix].path = Some(path);
        }
    }
}

/// The tabs that the user closed, for ⌘⇧T (T-1). The last one closed comes
/// back first. Holds at most [`MAX_CLOSED_TABS`]; the oldest drops out.
#[derive(Clone, Debug)]
pub struct ClosedTabs<T> {
    stack: VecDeque<T>,
}

impl<T> Default for ClosedTabs<T> {
    fn default() -> Self {
        Self {
            stack: VecDeque::new(),
        }
    }
}

impl<T> ClosedTabs<T> {
    /// Record a closed tab.
    pub fn push(&mut self, tab: T) {
        if self.stack.len() == MAX_CLOSED_TABS {
            self.stack.pop_front();
        }
        self.stack.push_back(tab);
    }

    /// The last closed tab, removed from the stack.
    pub fn pop(&mut self) -> Option<T> {
        self.stack.pop_back()
    }

    /// The number of closed tabs on the stack.
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

/// For tabs that show the same file name, the part of the folder path that
/// tells them apart (T-1): the fewest last folder names that are not the
/// same for any two of them, for example `docs` and `notes/docs`. `None`
/// for a file name that only one tab shows, and for untitled tabs.
pub fn tab_details(paths: &[Option<&Path>]) -> Vec<Option<String>> {
    let mut by_name: HashMap<&std::ffi::OsStr, Vec<usize>> = HashMap::new();
    for (ix, path) in paths.iter().enumerate() {
        if let Some(name) = path.and_then(Path::file_name) {
            by_name.entry(name).or_default().push(ix);
        }
    }
    let mut details = vec![None; paths.len()];
    for group in by_name.values().filter(|group| group.len() > 1) {
        let folders: Vec<Vec<String>> = group
            .iter()
            .map(|&ix| folder_names(paths[ix].and_then(Path::parent)))
            .collect();
        let deepest = folders.iter().map(Vec::len).max().unwrap_or(0);
        // The fewest folder names that make all details different. If two
        // tabs show the same path (see Save As), all names show.
        let count = (1..=deepest)
            .find(|&count| {
                let mut seen: Vec<&[String]> = folders.iter().map(|f| last(f, count)).collect();
                seen.sort();
                seen.windows(2).all(|pair| pair[0] != pair[1])
            })
            .unwrap_or(deepest);
        for (&ix, folders) in group.iter().zip(&folders) {
            details[ix] = Some(last(folders, count).join("/"));
        }
    }
    details
}

/// The folder names of `dir`, from the top.
fn folder_names(dir: Option<&Path>) -> Vec<String> {
    dir.map(|dir| {
        dir.components()
            .filter_map(|c| match c {
                Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The last `count` items of `items` (all of them if there are fewer).
fn last(items: &[String], count: usize) -> &[String] {
    &items[items.len().saturating_sub(count)..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(state: &WorkspaceState) -> Vec<&str> {
        state
            .tabs()
            .iter()
            .map(|tab| tab.path.as_deref().map_or("-", |p| p.to_str().unwrap()))
            .collect()
    }

    fn state(files: &[&str]) -> WorkspaceState {
        let mut state = WorkspaceState::default();
        for file in files {
            state.open_file(file.into());
        }
        state
    }

    #[test]
    fn open_file_activates_without_duplicates() {
        let mut state = state(&["a", "b"]);
        let (id, new) = state.open_file("a".into());
        assert!(!new);
        assert_eq!(state.active_tab().unwrap().id, id);
        assert_eq!(paths(&state), ["a", "b"]);
    }

    #[test]
    fn new_tabs_open_after_the_active_tab() {
        let mut state = state(&["a", "b", "c"]);
        state.activate_number(1);
        state.open_file("d".into());
        state.insert(None);
        assert_eq!(paths(&state), ["a", "d", "-", "b", "c"]);
        assert_eq!(state.active_index(), Some(2));
    }

    #[test]
    fn close_activates_the_right_tab_then_the_left() {
        let mut state = state(&["a", "b", "c"]);
        let id = |state: &WorkspaceState, ix: usize| state.tabs()[ix].id;
        state.activate_number(2);
        state.close(id(&state, 1));
        assert_eq!(state.active_file(), Some(Path::new("c")));
        state.close(id(&state, 1));
        assert_eq!(state.active_file(), Some(Path::new("a")));
        // A tab left of the active one: the active tab stays.
        let mut state = WorkspaceState::default();
        state.open_file("a".into());
        state.open_file("b".into());
        state.close(id(&state, 0));
        assert_eq!(state.active_file(), Some(Path::new("b")));
        state.close(id(&state, 0));
        assert_eq!(state.active_index(), None);
    }

    #[test]
    fn next_previous_and_numbers() {
        let mut state = state(&["a", "b", "c"]);
        state.activate_next();
        assert_eq!(state.active_file(), Some(Path::new("a")));
        state.activate_previous();
        assert_eq!(state.active_file(), Some(Path::new("c")));
        state.activate_number(2);
        assert_eq!(state.active_file(), Some(Path::new("b")));
        // No fifth tab: nothing happens. 9 is the last tab.
        state.activate_number(5);
        assert_eq!(state.active_file(), Some(Path::new("b")));
        state.activate_number(MAX_TAB_NUMBER);
        assert_eq!(state.active_file(), Some(Path::new("c")));
        // No tabs: nothing happens.
        let mut empty = WorkspaceState::default();
        empty.activate_next();
        empty.activate_previous();
        empty.activate_number(MAX_TAB_NUMBER);
        assert_eq!(empty.active_index(), None);
    }

    #[test]
    fn set_path_keeps_the_place() {
        let mut state = state(&["a", "b"]);
        let id = state.tabs()[0].id;
        state.set_path(id, "c".into());
        assert_eq!(paths(&state), ["c", "b"]);
    }

    #[test]
    fn closed_tabs_keep_the_last_ten() {
        let mut closed = ClosedTabs::default();
        for n in 0..MAX_CLOSED_TABS + 2 {
            closed.push(n);
        }
        assert_eq!(closed.len(), MAX_CLOSED_TABS);
        assert_eq!(closed.pop(), Some(MAX_CLOSED_TABS + 1));
        let rest: Vec<_> = std::iter::from_fn(|| closed.pop()).collect();
        assert_eq!(rest.last(), Some(&2));
    }

    #[test]
    fn details_tell_same_names_apart() {
        let list = [
            Some(Path::new("/w/docs/README.md")),
            Some(Path::new("/w/README.md")),
            Some(Path::new("/w/a/notes.md")),
            Some(Path::new("/w/x/docs/README.md")),
            None,
        ];
        let details = tab_details(&list);
        assert_eq!(
            details,
            [
                Some("w/docs".into()),
                Some("w".into()),
                None,
                Some("x/docs".into()),
                None
            ]
        );
    }
}
