//! Tabs of a workspace (T-1, T-2, TDD §8.1): the open tabs, the active tab
//! and the stack of closed tabs. No views: those of each tab live in the UI
//! crate, which finds them by [`TabId`].

use std::{
    collections::{HashMap, VecDeque},
    fs,
    os::unix::fs::MetadataExt as _,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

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

/// A version of a file that a diff tab shows (G-10).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DiffSide {
    /// The file in the `HEAD` commit.
    Head,
    /// The file in the index (staged).
    Index,
    /// The file in the working tree: the buffer text if a tab has the file
    /// open with unsaved changes, else the file on disk.
    WorkingTree,
    /// The file on disk, also when a tab has unsaved changes (F-5).
    Disk,
}

/// The two versions that a diff tab compares (G-10, TDD §9.5). The first
/// side is the old one (left, `-`), the second the new one (right, `+`).
/// The session file keeps it (snake case, for example
/// `"index_to_working_tree"`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffTarget {
    /// Unstaged changes: the index against the working tree.
    IndexToWorkingTree,
    /// Staged changes: `HEAD` against the index.
    HeadToIndex,
    /// All changes since the last commit: `HEAD` against the working tree.
    HeadToWorkingTree,
    /// Compare in the disk-change bar (F-5): the file on disk against the
    /// text of its tab. Needs no repository.
    DiskToWorkingTree,
}

impl DiffTarget {
    /// The old side (left, `-`).
    pub fn old_side(self) -> DiffSide {
        match self {
            DiffTarget::IndexToWorkingTree => DiffSide::Index,
            DiffTarget::HeadToIndex | DiffTarget::HeadToWorkingTree => DiffSide::Head,
            DiffTarget::DiskToWorkingTree => DiffSide::Disk,
        }
    }

    /// The new side (right, `+`).
    pub fn new_side(self) -> DiffSide {
        match self {
            DiffTarget::HeadToIndex => DiffSide::Index,
            DiffTarget::IndexToWorkingTree
            | DiffTarget::HeadToWorkingTree
            | DiffTarget::DiskToWorkingTree => DiffSide::WorkingTree,
        }
    }

    /// Whether a side is a git version (`HEAD` or the index): then the
    /// file must be in a repository.
    pub fn uses_git(self) -> bool {
        [self.old_side(), self.new_side()]
            .iter()
            .any(|side| matches!(side, DiffSide::Head | DiffSide::Index))
    }

    /// Whether the session keeps a tab of this target. A Compare tab shows
    /// unsaved text, which the session does not keep.
    pub fn in_session(self) -> bool {
        self != DiffTarget::DiskToWorkingTree
    }
}

/// One open tab.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tab {
    /// The id of the tab.
    pub id: TabId,
    /// The file of the tab. `None` for an untitled document (⌘N).
    pub path: Option<PathBuf>,
    /// `Some` for a diff tab (G-7, G-8): the versions of [`path`](Self::path)
    /// that it compares. A diff tab is read-only and has no document.
    pub diff: Option<DiffTarget>,
}

impl Tab {
    /// The file of a document tab: `None` for a diff tab and for an
    /// untitled document.
    pub fn document_path(&self) -> Option<&Path> {
        self.path.as_deref().filter(|_| self.diff.is_none())
    }
}

/// Tab state of a workspace (TDD §8.1). v1.1 (W-2, W-3) puts a list of
/// workspaces in a window; this state stays per workspace.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct WorkspaceState {
    tabs: Vec<Tab>,
    active: Option<usize>,
    next_id: u64,
    /// The ids of all tabs, most recently used first (⌃Tab, T-2, POL-05).
    /// Outside a tab switch, the first one is the active tab.
    recent: Vec<TabId>,
    /// A ⌃Tab tab switch runs (⌃ is held). Its steps do not change
    /// [`recent`](Self::recent); the switch end does
    /// ([`end_tab_switch`](Self::end_tab_switch)).
    switching: bool,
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

    /// The file of the active tab, if it is a document tab with a file.
    pub fn active_file(&self) -> Option<&Path> {
        self.active_tab()?.document_path()
    }

    /// The index of the tab with `id`.
    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// The document tab that shows the file at `path`, if one does. Diff
    /// tabs do not count.
    pub fn find_path(&self, path: &Path) -> Option<&Tab> {
        let shows = |same: fn(&Path, &Path) -> bool| {
            self.tabs
                .iter()
                .find(|tab| tab.document_path().is_some_and(|p| same(p, path)))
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

    /// The diff tab of the file at `path` with `target`, if one is open.
    pub fn find_diff(&self, path: &Path, target: DiffTarget) -> Option<&Tab> {
        let shows = |same: fn(&Path, &Path) -> bool| {
            self.tabs.iter().find(|tab| {
                tab.diff == Some(target) && tab.path.as_deref().is_some_and(|p| same(p, path))
            })
        };
        shows(|a, b| a == b).or_else(|| shows(same_file))
    }

    /// Open the diff of the file at `path` with `target`. If a tab shows
    /// it already, that tab becomes active; else a new tab opens after the
    /// active tab. Returns the tab and whether it is new.
    pub fn open_diff(&mut self, path: PathBuf, target: DiffTarget) -> (TabId, bool) {
        if let Some(id) = self.find_diff(&path, target).map(|tab| tab.id) {
            self.activate(id);
            return (id, false);
        }
        (self.insert_tab(Some(path), Some(target)), true)
    }

    /// Open a new document tab after the active tab and make it active.
    /// `None` for an untitled document.
    pub fn insert(&mut self, path: Option<PathBuf>) -> TabId {
        self.insert_tab(path, None)
    }

    fn insert_tab(&mut self, path: Option<PathBuf>, diff: Option<DiffTarget>) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        let ix = self.active.map_or(self.tabs.len(), |active| active + 1);
        self.tabs.insert(ix, Tab { id, path, diff });
        self.set_active(Some(ix));
        id
    }

    /// Make the tab at `ix` active, and the most recently used one. A
    /// running ⌃Tab switch ends first, so that its tab keeps its place.
    fn set_active(&mut self, ix: Option<usize>) {
        self.end_tab_switch();
        self.active = ix;
        if let Some(id) = ix.map(|ix| self.tabs[ix].id) {
            self.recent.retain(|recent| *recent != id);
            self.recent.insert(0, id);
        }
    }

    /// Make the tab with `id` active. Returns false if there is no such tab.
    pub fn activate(&mut self, id: TabId) -> bool {
        let ix = self.index_of(id);
        if ix.is_some() {
            self.set_active(ix);
        }
        ix.is_some()
    }

    /// Close the tab with `id` and return it. If it was active, the tab on
    /// its right becomes active; if there is none, the tab on its left
    /// (#47 Q2, as in Safari).
    pub fn close(&mut self, id: TabId) -> Option<Tab> {
        let ix = self.index_of(id)?;
        self.end_tab_switch();
        let tab = self.tabs.remove(ix);
        self.recent.retain(|recent| *recent != id);
        let active = match self.active {
            _ if self.tabs.is_empty() => None,
            Some(active) if active > ix => Some(active - 1),
            Some(active) if active == ix => Some(ix.min(self.tabs.len() - 1)),
            active => active,
        };
        self.set_active(active);
        Some(tab)
    }

    /// Activate the next tab (⌘⇧]). After the last tab comes the first.
    pub fn activate_next(&mut self) {
        if let Some(active) = self.active {
            self.set_active(Some((active + 1) % self.tabs.len()));
        }
    }

    /// Activate the previous tab (⌘⇧[). Before the first tab comes the
    /// last.
    pub fn activate_previous(&mut self) {
        if let Some(active) = self.active {
            let count = self.tabs.len();
            self.set_active(Some((active + count - 1) % count));
        }
    }

    /// The tab ids, most recently used first. During a ⌃Tab tab switch,
    /// the order from before the switch.
    pub fn recent_tabs(&self) -> &[TabId] {
        &self.recent
    }

    /// One step of a ⌃Tab (`forward` true) or ⌃⇧Tab tab switch (POL-05,
    /// #180). The first ⌃Tab step goes to the last used tab; each later
    /// ⌃Tab step goes to the next tab on the right. ⌃⇧Tab steps go to the
    /// tab on the left. Both wrap around. The steps do not change the
    /// recent-tab order; the switch end does, so that after it the tab
    /// that the switch started from is the last used one. Nothing happens
    /// with fewer than two tabs.
    pub fn switch_tab(&mut self, forward: bool) {
        let count = self.tabs.len();
        let Some(active) = self.active.filter(|_| count >= 2) else {
            return;
        };
        let target = match (self.switching, forward) {
            // `recent` has one id per tab; `get` only guards against a bug.
            (false, true) => self.recent.get(1).and_then(|id| self.index_of(*id)),
            (_, true) => Some((active + 1) % count),
            (_, false) => Some((active + count - 1) % count),
        };
        if target.is_some() {
            self.switching = true;
            self.active = target;
        }
    }

    /// A ⌃Tab or ⌃⇧Tab tap: one [`switch_tab`](Self::switch_tab) step
    /// that ends at once. So ⌃Tab taps swap the last two tabs, and a ⌃⇧Tab
    /// tap goes to the tab on the left. A switch that is still open (its
    /// ⌃ release was missed, for example while a dialog had the focus)
    /// ends first, so that the tap starts from the most recent tab.
    pub fn tap_switch_tab(&mut self, forward: bool) {
        self.end_tab_switch();
        self.switch_tab(forward);
        self.end_tab_switch();
    }

    /// Whether a ⌃Tab tab switch runs (⌃ is still held).
    pub fn in_tab_switch(&self) -> bool {
        self.switching
    }

    /// End a ⌃Tab tab switch (⌃ up, or the window is no longer active):
    /// the tab that it shows becomes the most recently used one. Nothing
    /// happens if no switch runs.
    pub fn end_tab_switch(&mut self) {
        if std::mem::take(&mut self.switching)
            && let Some(id) = self.active_tab().map(|tab| tab.id)
        {
            self.recent.retain(|recent| *recent != id);
            self.recent.insert(0, id);
        }
    }

    /// Start the recent-tab order again: the active tab first, then the
    /// other tabs in bar order. For session restore, which does not keep
    /// the order (#180 OQ-4).
    pub fn reset_recent(&mut self) {
        self.switching = false;
        let active = self.active_tab().map(|tab| tab.id);
        self.recent = active
            .into_iter()
            .chain(
                self.tabs
                    .iter()
                    .map(|tab| tab.id)
                    .filter(|id| Some(*id) != active),
            )
            .collect();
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
            self.set_active(ix);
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

    /// The newest closed tab for which `matches` is true, removed from the
    /// stack (POL-07: its file opens again in another way than ⌘⇧T).
    pub fn take_newest(&mut self, matches: impl Fn(&T) -> bool) -> Option<T> {
        let ix = self.stack.iter().rposition(matches)?;
        self.stack.remove(ix)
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

/// [`tab_details`] for the tab bar. Document tabs and the diff tabs of each
/// target have other titles ("a.md staged"): only tabs of one kind
/// and target can show the same title, so each such group tells its names
/// apart. Two diff tabs of one file with other targets get no detail.
pub fn tab_bar_details(tabs: &[Tab]) -> Vec<Option<String>> {
    let mut kinds: Vec<Option<DiffTarget>> = Vec::new();
    for tab in tabs {
        if !kinds.contains(&tab.diff) {
            kinds.push(tab.diff);
        }
    }
    let mut details = vec![None; tabs.len()];
    for kind in kinds {
        let paths: Vec<Option<&Path>> = tabs
            .iter()
            .map(|t| t.path.as_deref().filter(|_| t.diff == kind))
            .collect();
        for (detail, found) in details.iter_mut().zip(tab_details(&paths)) {
            if found.is_some() {
                *detail = found;
            }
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

    fn recent(state: &WorkspaceState) -> Vec<&str> {
        state
            .recent_tabs()
            .iter()
            .map(|id| {
                let ix = state.index_of(*id).unwrap();
                state.tabs()[ix].path.as_deref().unwrap().to_str().unwrap()
            })
            .collect()
    }

    #[test]
    fn ctrl_tab_taps_swap_the_last_two_tabs() {
        let mut state = state(&["a", "b", "c"]);
        assert_eq!(recent(&state), ["c", "b", "a"]);
        state.tap_switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("b")));
        assert!(!state.in_tab_switch());
        assert_eq!(recent(&state), ["b", "c", "a"]);
        state.tap_switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("c")));
        assert_eq!(recent(&state), ["c", "b", "a"]);
    }

    #[test]
    fn a_held_switch_goes_to_the_last_used_tab_then_right() {
        let mut state = state(&["a", "b", "c", "d"]);
        state.activate_number(2);
        assert_eq!(recent(&state), ["b", "d", "c", "a"]);
        // First step: the last used tab. Then the next tab on the right,
        // with wrap.
        for expected in ["d", "a", "b", "c"] {
            state.switch_tab(true);
            assert_eq!(state.active_file(), Some(Path::new(expected)));
        }
        // The order changes only when the switch ends.
        assert!(state.in_tab_switch());
        assert_eq!(recent(&state), ["b", "d", "c", "a"]);
        state.end_tab_switch();
        assert!(!state.in_tab_switch());
        assert_eq!(recent(&state), ["c", "b", "d", "a"]);
        // A tap goes back to the tab the switch started from.
        state.tap_switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("b")));
    }

    #[test]
    fn ctrl_shift_tab_goes_left() {
        let mut state = state(&["a", "b", "c", "d"]);
        state.activate_number(2);
        // Held: left, with wrap.
        state.switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("a")));
        state.switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("d")));
        state.end_tab_switch();
        assert_eq!(recent(&state), ["d", "b", "c", "a"]);
        // A tap: the tab on the left.
        state.tap_switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("c")));
        assert_eq!(recent(&state), ["c", "d", "b", "a"]);
        // After ⌃Tab in the same switch, ⌃⇧Tab goes left too.
        state.switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("d")));
        state.switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("c")));
        state.end_tab_switch();
        assert_eq!(recent(&state), ["c", "d", "b", "a"]);
    }

    #[test]
    fn a_tap_after_a_missed_release_starts_from_the_most_recent_tab() {
        let mut state = state(&["a", "b", "c", "d"]);
        // A held switch to a whose ⌃ release was missed: it stays open.
        for _ in 0..3 {
            state.switch_tab(true);
        }
        assert_eq!(state.active_file(), Some(Path::new("a")));
        assert!(state.in_tab_switch());
        // The tap ends it (a is now the most recent tab), then goes to the
        // last used tab: d. Without the end it would go right, to b.
        state.tap_switch_tab(true);
        assert!(!state.in_tab_switch());
        assert_eq!(state.active_file(), Some(Path::new("d")));
        assert_eq!(recent(&state), ["d", "a", "c", "b"]);
    }

    #[test]
    fn a_switch_with_two_tabs_goes_back_and_forth() {
        let mut state = state(&["a", "b"]);
        // Held: the last used tab, then right (wrap), then left (wrap).
        state.switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("a")));
        state.switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("b")));
        state.switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("a")));
        state.end_tab_switch();
        assert_eq!(recent(&state), ["a", "b"]);
        // Taps swap the two tabs; a ⌃⇧Tab tap goes left (wrap).
        state.tap_switch_tab(true);
        assert_eq!(state.active_file(), Some(Path::new("b")));
        state.tap_switch_tab(false);
        assert_eq!(state.active_file(), Some(Path::new("a")));
        assert_eq!(recent(&state), ["a", "b"]);
    }

    #[test]
    fn a_tab_switch_needs_two_tabs() {
        let mut state = state(&["a"]);
        state.switch_tab(true);
        assert!(!state.in_tab_switch());
        assert_eq!(state.active_file(), Some(Path::new("a")));
        let mut empty = WorkspaceState::default();
        empty.switch_tab(true);
        empty.tap_switch_tab(false);
        assert_eq!(empty.active_index(), None);
    }

    #[test]
    fn each_activation_updates_the_recent_order() {
        let mut state = state(&["a", "b", "c", "d"]);
        state.activate_number(1);
        assert_eq!(recent(&state), ["a", "d", "c", "b"]);
        state.activate_next();
        assert_eq!(recent(&state), ["b", "a", "d", "c"]);
        state.activate_previous();
        let c = state.tabs()[2].id;
        state.activate(c);
        assert_eq!(recent(&state), ["c", "a", "b", "d"]);
        // Another activation during a switch ends the switch first.
        state.switch_tab(true);
        state.activate_number(MAX_TAB_NUMBER);
        assert!(!state.in_tab_switch());
        assert_eq!(recent(&state), ["d", "a", "c", "b"]);
    }

    #[test]
    fn closed_tabs_leave_the_recent_order() {
        let mut state = state(&["a", "b", "c"]);
        let a = state.tabs()[0].id;
        state.close(a);
        assert_eq!(recent(&state), ["c", "b"]);
        // Closing the active tab: the tab that becomes active is first.
        state.activate_number(1);
        let b = state.tabs()[0].id;
        state.close(b);
        assert_eq!(recent(&state), ["c"]);
        // Closing during a switch ends it first.
        let mut state = state_with_switch();
        let c = state.tabs()[2].id;
        state.close(c);
        assert!(!state.in_tab_switch());
        assert_eq!(state.active_file(), Some(Path::new("b")));
        assert_eq!(recent(&state), ["b", "a"]);
    }

    fn state_with_switch() -> WorkspaceState {
        let mut state = state(&["a", "b", "c"]);
        state.switch_tab(true);
        state
    }

    #[test]
    fn reset_recent_puts_the_active_tab_first_then_bar_order() {
        let mut state = state(&["a", "b", "c"]);
        state.activate_number(2);
        state.reset_recent();
        assert_eq!(recent(&state), ["b", "a", "c"]);
    }

    #[test]
    fn diff_tabs_are_apart_from_document_tabs() {
        let mut state = state(&["a"]);
        let a = state.tabs()[0].id;
        let (diff, new) = state.open_diff("a".into(), DiffTarget::IndexToWorkingTree);
        assert!(new);
        assert_ne!(diff, a);
        // A diff tab has no document: the active file is `None`, and
        // opening the file goes to its document tab.
        assert_eq!(state.active_file(), None);
        assert_eq!(state.open_file("a".into()), (a, false));
        // The same target goes to the open diff tab; another target opens
        // a new tab.
        assert_eq!(
            state.open_diff("a".into(), DiffTarget::IndexToWorkingTree),
            (diff, false)
        );
        let (staged, new) = state.open_diff("a".into(), DiffTarget::HeadToIndex);
        assert!(new);
        assert_ne!(staged, diff);
        assert_eq!(state.tabs().len(), 3);
        // With no document tab of the file, a new one opens.
        state.close(a);
        assert!(state.open_file("a".into()).1);
    }

    #[test]
    fn tab_bar_details_compare_only_tabs_with_the_same_title() {
        let mut state = state(&["docs/a.md", "notes/a.md"]);
        state.open_diff("docs/a.md".into(), DiffTarget::IndexToWorkingTree);
        state.open_diff("docs/a.md".into(), DiffTarget::HeadToIndex);
        let details = tab_bar_details(state.tabs());
        // The two documents have the same name; the two diff tabs have
        // other targets, so other titles: no detail.
        assert_eq!(
            details,
            [Some("docs".into()), Some("notes".into()), None, None]
        );
        // Two diff tabs with one target and the same name: a detail.
        state.open_diff("notes/a.md".into(), DiffTarget::HeadToIndex);
        let details = tab_bar_details(state.tabs());
        assert_eq!(details[2], None);
        assert_eq!(details[3], Some("docs".into()));
        assert_eq!(details[4], Some("notes".into()));
    }

    #[test]
    fn diff_targets_have_old_and_new_sides() {
        use DiffSide::*;
        let sides = |t: DiffTarget| (t.old_side(), t.new_side());
        assert_eq!(sides(DiffTarget::IndexToWorkingTree), (Index, WorkingTree));
        assert_eq!(sides(DiffTarget::HeadToIndex), (Head, Index));
        assert_eq!(sides(DiffTarget::HeadToWorkingTree), (Head, WorkingTree));
        assert_eq!(sides(DiffTarget::DiskToWorkingTree), (Disk, WorkingTree));
        assert!(DiffTarget::HeadToIndex.uses_git());
        assert!(!DiffTarget::DiskToWorkingTree.uses_git());
        assert!(!DiffTarget::DiskToWorkingTree.in_session());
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
    fn take_newest_removes_only_the_newest_match() {
        let mut closed = ClosedTabs::default();
        for entry in [("a", 1), ("b", 2), ("a", 3), ("c", 4)] {
            closed.push(entry);
        }
        assert_eq!(closed.take_newest(|(path, _)| *path == "a"), Some(("a", 3)));
        assert_eq!(closed.take_newest(|(path, _)| *path == "x"), None);
        let rest: Vec<_> = std::iter::from_fn(|| closed.pop()).collect();
        assert_eq!(rest, [("c", 4), ("b", 2), ("a", 1)]);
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
