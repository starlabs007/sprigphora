//! The file tree in the sidebar (W-4, issue #24).
//!
//! A virtual list (`uniform_list`, TDD §11.3) of the visible rows of the
//! workspace [`FileTree`]. Folders load when the user expands them, on the
//! background executor. The filter walks all files of the workspace in the
//! background and shows the files whose name matches, as a flat list.
//!
//! We do not use the gpui-component `Tree`: it needs all items up front (no
//! lazy load), shows a folder with no children as a file, clears the
//! selection when the items change, and clones the rows on each expand.
//!
//! The watcher (W-7, M1-09) gives its batches to [`FileTreeView::apply_batch`]:
//! the disk is read on the background executor, and only loaded folders
//! change. Expansion and selection stay (they are kept by node id).
//!
//! The session keeps the expanded folders, the selection and the top row
//! (#88, TDD §12.3). [`FileTreeView::restore`] reads the saved folders in
//! one task on the background executor and adds them to the tree on the UI
//! thread, parents first.
//!
//! Git badges and folder dots (G-2, #123) come from the [`GitStore`] of the
//! window: the tree only looks them up for the rows that it draws.
//!
//! The tree never writes to disk (F-11).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use sprig_workspace::{
    FsEvent, IgnoredFiles, MAX_RESTORED_FOLDERS, NodeId, RestoredFolder, Row, TreeChange,
    TreeSession, Workspace, filter_files, read_folder, read_restored_folders, resolve_tree_changes,
    walk_files,
};

use crate::{
    actions::{CollapseSelected, ExpandSelected, OpenSelected, SelectNext, SelectPrevious},
    git_store::{Badge, GitStore},
    layout, strings,
    theme::{ThemeStore, hsla},
};
use sprig_theme::Theme;

/// Key context of the file tree, for its key bindings (K-4).
pub const KEY_CONTEXT: &str = "FileTree";

/// Events of the file tree.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FileTreeEvent {
    /// The user opened a file (⏎ or click). The full path.
    OpenFile(PathBuf),
}

/// The state of the filter while it has text.
struct Filter {
    query: String,
    /// Matching files, relative to the root. Empty until the walk is done.
    results: Vec<PathBuf>,
    selected: Option<usize>,
    /// The results are from an earlier query: the user cannot select them.
    stale: bool,
    /// A match for this query runs now.
    matching: bool,
}

/// A restore of the tree state that reads its folders now (#88).
struct Restore {
    /// The state to restore. The session keeps it while the read runs.
    session: TreeSession,
    /// The full paths of the folders that the restore reads.
    paths: HashSet<PathBuf>,
    /// Folders of `paths` that a watch event changed during the read:
    /// read again when the restore is applied.
    stale: HashSet<PathBuf>,
    _task: Task<()>,
}

/// The file tree view of one workspace.
pub struct FileTreeView {
    workspace: Entity<Workspace>,
    expanded: HashSet<NodeId>,
    /// Folders that load now.
    loading: HashSet<NodeId>,
    rows: Vec<Row>,
    selected: Option<NodeId>,
    /// Row index of the selection, to select a near row when the selected
    /// node goes away.
    selected_ix: usize,
    scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
    filter_input: Entity<InputState>,
    filter: Option<Filter>,
    /// All files of the workspace, from the last walk. Each new filter
    /// matches this list at once and walks again in the background, so
    /// that it sees new files (no watcher in M0).
    files: Option<Arc<Vec<PathBuf>>>,
    walk_task: Option<Task<()>>,
    match_task: Option<Task<()>>,
    /// Watch batches that wait for the one that is applied now. Batches
    /// apply in order.
    pending_batches: VecDeque<Vec<FsEvent>>,
    batch_task: Option<Task<()>>,
    /// Folders whose running read can miss a watch event: read again
    /// when it ends.
    stale_reads: HashSet<NodeId>,
    restore: Option<Restore>,
    /// The git state of the window: badges and folder dots.
    git: Option<Entity<GitStore>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FileTreeEvent> for FileTreeView {}

impl FileTreeView {
    /// Whether a part of the tree has the focus: the filter field or the
    /// list. The list check reads the last frame.
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.filter_input.focus_handle(cx).is_focused(window)
            || self.focus_handle.contains_focused(window, cx)
    }
}

impl Focusable for FileTreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FileTreeView {
    /// Make the tree of `workspace` and start to load its root folder.
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(strings::FILTER_PLACEHOLDER));
        let subscriptions = vec![
            cx.observe(&workspace, |this, _, cx| this.rebuild_rows(cx)),
            cx.subscribe_in(&filter_input, window, Self::on_filter_event),
        ];
        let mut this = Self {
            workspace,
            expanded: HashSet::new(),
            loading: HashSet::new(),
            rows: Vec::new(),
            selected: None,
            selected_ix: 0,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            filter_input,
            filter: None,
            files: None,
            walk_task: None,
            match_task: None,
            pending_batches: VecDeque::new(),
            batch_task: None,
            stale_reads: HashSet::new(),
            restore: None,
            git: None,
            _subscriptions: subscriptions,
        };
        let root = this.workspace.read(cx).tree().root();
        this.expand(root, cx);
        this
    }

    /// Show the badges and folder dots of `git`, and draw again when they
    /// change.
    pub fn set_git_store(&mut self, git: Entity<GitStore>, cx: &mut Context<Self>) {
        self._subscriptions
            .push(cx.observe(&git, |_, _, cx| cx.notify()));
        self.git = Some(git);
        cx.notify();
    }

    /// The git badge of the file at `path` (a full path), as the tree
    /// shows it.
    pub fn badge(&self, path: &Path, cx: &App) -> Option<Badge> {
        self.git.as_ref()?.read(cx).badge(path)
    }

    /// Whether the folder at `path` (a full path) shows a git dot.
    pub fn has_dot(&self, path: &Path, cx: &App) -> bool {
        self.git
            .as_ref()
            .is_some_and(|git| git.read(cx).has_dot(path))
    }

    /// The workspace of this tree.
    pub fn workspace(&self) -> &Entity<Workspace> {
        &self.workspace
    }

    /// The visible rows, in order.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The selected node.
    pub fn selected(&self) -> Option<NodeId> {
        self.selected
    }

    /// Whether a folder is expanded.
    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }

    /// The filter results (paths relative to the root), or `None` when the
    /// filter is empty and the tree shows.
    pub fn filter_results(&self) -> Option<&[PathBuf]> {
        self.filter.as_ref().map(|f| f.results.as_slice())
    }

    /// The selected filter result.
    pub fn selected_filter_result(&self) -> Option<&Path> {
        let filter = self.filter.as_ref()?;
        Some(filter.results.get(filter.selected?)?.as_path())
    }

    /// The text field of the filter.
    pub fn filter_input(&self) -> &Entity<InputState> {
        &self.filter_input
    }

    /// Move the keyboard focus to the list.
    pub fn focus_list(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Expand a folder. It loads in the background if it is not loaded yet.
    pub fn expand(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let tree = self.workspace.read(cx).tree();
        let Some(node) = tree.node(id).filter(|n| n.is_folder()) else {
            return;
        };
        let needs_load = node.children().is_none() && !self.loading.contains(&id);
        let path = tree.path(id);
        self.expanded.insert(id);
        if needs_load && let Some(path) = path {
            self.load(id, path, cx);
        }
        self.rebuild_rows(cx);
    }

    /// Select the row of `id` and scroll it into view, if it shows.
    pub fn select(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(ix) = self.row_of(Some(id)) {
            self.select_row(ix, cx);
        }
    }

    /// Collapse a folder.
    pub fn collapse(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.expanded.remove(&id) {
            self.rebuild_rows(cx);
        }
    }

    /// The state of the tree for the session (#88): the expanded folders,
    /// the selected row and the top row. While a restore reads its folders,
    /// the state that it restores. The filter is not kept (#88 Q2): while
    /// it shows, the top row is not known.
    pub fn session(&self, cx: &App) -> TreeSession {
        if let Some(restore) = &self.restore {
            return restore.session.clone();
        }
        let tree = self.workspace.read(cx).tree();
        let top = self
            .filter
            .is_none()
            .then(|| self.rows.get(self.top_row_ix()))
            .flatten()
            .and_then(|row| tree.relative_path(row.id));
        TreeSession {
            expanded: tree.expanded_paths(|id| self.expanded.contains(&id), MAX_RESTORED_FOLDERS),
            selected: self.selected.and_then(|id| tree.relative_path(id)),
            top,
        }
    }

    /// The index of the row at the top of the list.
    fn top_row_ix(&self) -> usize {
        let state = self.scroll.0.borrow();
        if let Some(deferred) = &state.deferred_scroll_to_item
            && matches!(deferred.strategy, ScrollStrategy::Top)
        {
            return deferred.item_index;
        }
        // Each row has this height (`render_row`).
        let scrolled = -state.base_handle.offset().y.as_f32();
        (scrolled.max(0.) / layout::TREE_ROW_HEIGHT).floor() as usize
    }

    /// Restore the state of the session (#88): one task on the background
    /// executor reads the saved folders, parents first; then the UI thread
    /// adds them to the tree, and selects and scrolls. Folders that are
    /// gone, became files, cannot be read or are never shown are skipped.
    pub fn restore(&mut self, session: TreeSession, cx: &mut Context<Self>) {
        let session = session.checked();
        if session == TreeSession::default() {
            return;
        }
        let root = self.workspace.read(cx).root().to_path_buf();
        let paths = std::iter::once(root.clone())
            .chain(
                session
                    .expanded
                    .iter()
                    .flat_map(|path| path.ancestors().map(|p| root.join(p))),
            )
            .collect();
        let read = cx.background_spawn({
            let expanded = session.expanded.clone();
            async move { read_restored_folders(&root, &expanded) }
        });
        let task = cx.spawn(async move |this, cx| {
            let folders = read.await;
            let _ = this.update(cx, |this, cx| this.finish_restore(folders, cx));
        });
        self.restore = Some(Restore {
            session,
            paths,
            stale: HashSet::new(),
            _task: task,
        });
    }

    /// Whether a restore reads its folders now.
    pub fn is_restoring(&self) -> bool {
        self.restore.is_some()
    }

    fn finish_restore(&mut self, folders: Vec<RestoredFolder>, cx: &mut Context<Self>) {
        let Some(restore) = self.restore.take() else {
            return;
        };
        let expanded = self.workspace.update(cx, |ws, cx| {
            let expanded = ws.tree_mut().apply_restored(folders);
            cx.notify();
            expanded
        });
        self.expanded.extend(expanded);
        // A watch event came during the read: read those folders again.
        for path in restore.stale {
            let tree = self.workspace.read(cx).tree();
            if let Some(id) = tree
                .find(&path)
                .filter(|&id| tree.node(id).is_some_and(|n| n.children().is_some()))
            {
                self.read(id, path, true, cx).detach();
            }
        }
        self.rebuild_rows(cx);
        let TreeSession { selected, top, .. } = restore.session;
        // A selection that the user made meanwhile stays.
        if self.selected.is_none()
            && let Some(ix) = selected.and_then(|path| self.nearest_row(&path, cx))
        {
            self.selected = self.rows.get(ix).map(|row| row.id);
            self.selected_ix = ix;
        }
        if let Some(ix) = top.and_then(|path| self.nearest_row(&path, cx)) {
            // Strict: a row that shows already must still go to the top.
            self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
        }
        cx.notify();
    }

    /// The row of `path` (relative to the root), or else of its nearest
    /// parent that shows as a row.
    fn nearest_row(&self, path: &Path, cx: &App) -> Option<usize> {
        let tree = self.workspace.read(cx).tree();
        let mut id = tree.nearest(path)?;
        loop {
            if let Some(ix) = self.row_of(Some(id)) {
                return Some(ix);
            }
            id = tree.node(id)?.parent().filter(|&p| p != tree.root())?;
        }
    }

    /// Apply a batch of the watcher (W-7). The disk is read on the
    /// background executor; the UI thread only changes the loaded part of
    /// the tree (#54). Rescanned folders load again in the background.
    pub fn apply_batch(&mut self, batch: Vec<FsEvent>, cx: &mut Context<Self>) {
        self.pending_batches.push_back(batch);
        if self.batch_task.is_none() {
            self.next_batch(cx);
        }
    }

    /// Whether watch batches wait or are applied now.
    pub fn is_applying_batches(&self) -> bool {
        self.batch_task.is_some()
    }

    /// Whether a read of the folder `id` runs now (an expand or a rescan).
    pub fn is_reading(&self, id: NodeId) -> bool {
        self.loading.contains(&id)
    }

    /// Apply the next waiting batch. The batch after it waits until the
    /// rescans of this one are read: an older listing must not replace a
    /// newer change (#84 review).
    fn next_batch(&mut self, cx: &mut Context<Self>) {
        let Some(batch) = self.pending_batches.pop_front() else {
            self.batch_task = None;
            return;
        };
        let tree = self.workspace.read(cx).tree();
        // A folder that is read now counts as loaded: its read can have
        // started before these changes, so it is read again after (an
        // expand while a file is created).
        let reading: HashMap<PathBuf, NodeId> = self
            .loading
            .iter()
            .filter_map(|&id| Some((tree.path(id)?, id)))
            .collect();
        let mut loaded = tree.loaded_folders();
        loaded.extend(reading.keys().cloned());
        // The folders of a restore count as loaded too (#88).
        if let Some(restore) = &self.restore {
            loaded.extend(restore.paths.iter().cloned());
        }
        let root = tree.root_path().to_path_buf();
        let resolve =
            cx.background_spawn(async move { resolve_tree_changes(&batch, &root, &loaded) });
        self.batch_task = Some(cx.spawn(async move |this, cx| {
            let changes = resolve.await;
            let reads = this
                .update(cx, |this, cx| this.apply_changes(&changes, &reading, cx))
                .unwrap_or_default();
            for read in reads {
                read.await;
            }
            let _ = this.update(cx, |this, cx| this.next_batch(cx));
        }));
    }

    /// Apply resolved changes to the tree. Returns the reads of the
    /// rescanned folders.
    fn apply_changes(
        &mut self,
        changes: &[TreeChange],
        reading: &HashMap<PathBuf, NodeId>,
        cx: &mut Context<Self>,
    ) -> Vec<Task<()>> {
        for change in changes {
            let paths: &[&Path] = match change {
                TreeChange::Exists { path, .. } | TreeChange::Gone(path) => {
                    &[path.parent().unwrap_or(path)]
                }
                TreeChange::Renamed { from, to, .. } => {
                    &[from.parent().unwrap_or(from), to.parent().unwrap_or(to)]
                }
                TreeChange::Rescan(path) => &[path.as_path()],
            };
            for path in paths {
                if let Some(&id) = reading.get(*path) {
                    self.stale_reads.insert(id);
                }
                if let Some(restore) = self.restore.as_mut()
                    && restore.paths.contains(*path)
                {
                    restore.stale.insert(path.to_path_buf());
                }
            }
        }
        let rescans = self.workspace.update(cx, |ws, cx| {
            let tree = ws.tree_mut();
            let rescans: Vec<NodeId> = changes
                .iter()
                .flat_map(|change| tree.apply_change(change))
                .collect();
            if !changes.is_empty() {
                cx.notify();
            }
            rescans
                .into_iter()
                .filter_map(|id| Some((id, tree.path(id)?)))
                .collect::<Vec<_>>()
        });
        rescans
            .into_iter()
            .map(|(id, path)| self.read(id, path, true, cx))
            .collect()
    }

    fn load(&mut self, id: NodeId, path: PathBuf, cx: &mut Context<Self>) {
        self.read(id, path, false, cx).detach();
    }

    /// Read a folder in the background and set its children. A `rescan`
    /// (W-7) that fails changes nothing: the folder may be gone, and its
    /// parent's events remove it.
    fn read(
        &mut self,
        id: NodeId,
        path: PathBuf,
        rescan: bool,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        self.loading.insert(id);
        let read = cx.background_spawn({
            let path = path.clone();
            async move { read_folder(&path) }
        });
        cx.spawn(async move |this, cx| {
            let entries = read.await;
            let _ = this.update(cx, |this, cx| {
                this.loading.remove(&id);
                // A failed read is not read again: the folder's own events
                // (or its next expand) take care of it.
                let stale = this.stale_reads.remove(&id);
                let entries = match entries {
                    Ok(entries) => entries,
                    Err(err) if rescan => {
                        tracing::debug!(path = %path.display(), "cannot read the folder again: {err}");
                        return;
                    }
                    Err(err) => {
                        // For example no read permission. The folder stays
                        // not loaded and closes, so the next expand reads
                        // it again.
                        tracing::warn!(path = %path.display(), "cannot read the folder: {err}");
                        this.collapse(id, cx);
                        return;
                    }
                };
                let path = this.workspace.update(cx, |ws, cx| {
                    let tree = ws.tree_mut();
                    tree.set_children(id, entries);
                    cx.notify();
                    tree.path(id)
                });
                // A watch event came during the read: read it again.
                if stale && let Some(path) = path
                {
                    this.read(id, path, true, cx).detach();
                }
            });
        })
    }

    /// Compute the visible rows again (after a load, an update or an
    /// expand). Expansion and selection stay, by node id.
    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let tree = self.workspace.read(cx).tree();
        self.expanded.retain(|&id| tree.node(id).is_some());
        let root = tree.root();
        self.rows = tree.visible_rows(|id| id == root || self.expanded.contains(&id));
        if self.selected.is_some() {
            match self.row_of(self.selected) {
                Some(ix) => self.selected_ix = ix,
                None => {
                    // The selected node went away or is hidden now.
                    let ix = self.selected_ix.min(self.rows.len().saturating_sub(1));
                    self.selected = self.rows.get(ix).map(|row| row.id);
                    self.selected_ix = ix;
                }
            }
        }
        cx.notify();
    }

    fn row_of(&self, id: Option<NodeId>) -> Option<usize> {
        let id = id?;
        self.rows.iter().position(|row| row.id == id)
    }

    fn select_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(ix) {
            self.selected = Some(row.id);
            self.selected_ix = ix;
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn select_filter_result(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(filter) = self.filter.as_mut()
            && !filter.stale
            && ix < filter.results.len()
        {
            filter.selected = Some(ix);
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(filter) = &self.filter {
            let ix = filter.selected.map_or(0, |ix| ix + 1);
            self.select_filter_result(ix, cx);
            return;
        }
        let ix = self.row_of(self.selected).map_or(0, |ix| ix + 1);
        self.select_row(ix, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(filter) = &self.filter {
            let ix = filter.selected.map_or(0, |ix| ix.saturating_sub(1));
            self.select_filter_result(ix, cx);
            return;
        }
        let ix = self
            .row_of(self.selected)
            .map_or(0, |ix| ix.saturating_sub(1));
        self.select_row(ix, cx);
    }

    /// → : expand the selected folder; on an expanded folder, go to its
    /// first child.
    fn expand_selected(&mut self, _: &ExpandSelected, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.filter(|_| self.filter.is_none()) else {
            return;
        };
        if !self.expanded.contains(&id) {
            self.expand(id, cx);
            return;
        }
        let first_child = self
            .workspace
            .read(cx)
            .tree()
            .node(id)
            .and_then(|n| n.children()?.first().copied());
        if let Some(ix) = self.row_of(first_child) {
            self.select_row(ix, cx);
        }
    }

    /// ← : collapse the selected folder; else go to the parent folder.
    fn collapse_selected(&mut self, _: &CollapseSelected, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.filter(|_| self.filter.is_none()) else {
            return;
        };
        if self.expanded.contains(&id) {
            self.collapse(id, cx);
            return;
        }
        let parent = self
            .workspace
            .read(cx)
            .tree()
            .node(id)
            .and_then(|n| n.parent());
        if let Some(ix) = self.row_of(parent) {
            self.select_row(ix, cx);
        }
    }

    /// ⏎ : open the selected file, or expand or collapse the selected folder.
    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_filter_result() {
            let path = self.workspace.read(cx).root().join(path);
            cx.emit(FileTreeEvent::OpenFile(path));
            return;
        }
        if let Some(id) = self.selected.filter(|_| self.filter.is_none()) {
            self.activate(id, cx);
        }
    }

    /// Open a file, or expand or collapse a folder.
    fn activate(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let tree = self.workspace.read(cx).tree();
        let Some(node) = tree.node(id) else { return };
        if node.is_folder() {
            if self.expanded.contains(&id) {
                self.collapse(id, cx);
            } else {
                self.expand(id, cx);
            }
        } else if let Some(path) = tree.path(id) {
            cx.emit(FileTreeEvent::OpenFile(path));
        }
    }

    fn click_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_list(window, cx);
        if self.filter.is_some() {
            self.select_filter_result(ix, cx);
            self.open_selected(&OpenSelected, window, cx);
        } else if let Some(row) = self.rows.get(ix).copied() {
            self.select_row(ix, cx);
            self.activate(row.id, cx);
        }
    }

    fn on_filter_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let query = input.read(cx).value().trim().to_string();
                self.set_query(query, cx);
            }
            // ⏎ in the filter: go to the results, so that ↑ ↓ ⏎ work there.
            InputEvent::PressEnter { .. } => {
                self.focus_list(window, cx);
                if self.filter.as_ref().is_some_and(|f| f.selected.is_none()) {
                    self.select_filter_result(0, cx);
                }
            }
            _ => {}
        }
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if query.is_empty() {
            // A running walk goes on: its list is kept for the next filter.
            self.filter = None;
            self.match_task = None;
            cx.notify();
            return;
        }
        if self.filter.as_ref().is_some_and(|f| f.query == query) {
            return;
        }
        let new_filter = self.filter.is_none();
        let results = self.filter.take().map(|f| f.results).unwrap_or_default();
        self.filter = Some(Filter {
            query,
            results,
            selected: None,
            stale: true,
            matching: false,
        });
        if new_filter && self.walk_task.is_none() {
            self.start_walk(cx);
        }
        // Without a list, the walk starts the match when it is done.
        self.start_match(cx);
        cx.notify();
    }

    fn start_walk(&mut self, cx: &mut Context<Self>) {
        let root = self.workspace.read(cx).root().to_path_buf();
        let walk = cx.background_spawn(async move { walk_files(&root, IgnoredFiles::Include) });
        self.walk_task = Some(cx.spawn(async move |this, cx| {
            let files = walk.await;
            let _ = this.update(cx, |this, cx| {
                this.walk_task = None;
                this.files = Some(Arc::new(files));
                this.start_match(cx);
                cx.notify();
            });
        }));
    }

    /// Match the current query on the background executor. A new query
    /// drops the old task.
    fn start_match(&mut self, cx: &mut Context<Self>) {
        let (Some(files), Some(filter)) = (self.files.clone(), self.filter.as_mut()) else {
            return;
        };
        filter.matching = true;
        let query = filter.query.clone();
        let matched = cx.background_spawn({
            let query = query.clone();
            async move { filter_files(&files, &query) }
        });
        self.match_task = Some(cx.spawn(async move |this, cx| {
            let results = matched.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(filter) = this.filter.as_mut().filter(|f| f.query == query) {
                    filter.matching = false;
                    filter.stale = false;
                    let last = results.len().checked_sub(1);
                    if let Some(old) = filter.selected {
                        // The same query again, after a new walk: keep the
                        // selected file and the scroll position. If the file
                        // went away, select the row at its place.
                        let kept = filter
                            .results
                            .get(old)
                            .and_then(|path| results.iter().position(|r| r == path));
                        filter.selected = kept.or_else(|| last.map(|last| old.min(last)));
                    } else {
                        filter.selected = last.map(|_| 0);
                        this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    filter.results = results;
                    cx.notify();
                }
            });
        }));
    }

    /// The text that shows in place of the filter results when there are
    /// none: "Searching…" while the walk or the match runs, else "No
    /// matching files".
    pub fn filter_status(&self) -> Option<&'static str> {
        let filter = self.filter.as_ref().filter(|f| f.results.is_empty())?;
        let searching = filter.matching || self.walk_task.is_some() && self.files.is_none();
        Some(if searching {
            strings::FILTER_SEARCHING
        } else {
            strings::FILTER_NO_MATCHES
        })
    }

    fn render_tree_rows(
        &mut self,
        range: Range<usize>,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let theme = cx.theme();
        let tree = self.workspace.read(cx).tree();
        let git = self.git.as_ref().map(|git| git.read(cx));
        let colors = ThemeStore::global(cx).theme();
        range
            .filter_map(|ix| {
                let row = self.rows.get(ix)?;
                let node = tree.node(row.id)?;
                let mark = git
                    .zip(tree.path(row.id))
                    .and_then(|(git, path)| git_mark(git, colors, &path, node.is_folder()));
                let expanded = self.expanded.contains(&row.id);
                let (chevron, icon) = match (node.is_folder(), expanded) {
                    (true, true) => (Some(IconName::ChevronDown), IconName::FolderOpen),
                    (true, false) => (Some(IconName::ChevronRight), IconName::FolderClosed),
                    (false, _) => (None, IconName::File),
                };
                let chevron = div()
                    .w(px(layout::TREE_ICON_SIZE))
                    .children(chevron.map(|c| Icon::new(c).xsmall()));
                let indent = row.depth as f32 * layout::TREE_INDENT;
                let selected = self.selected == Some(row.id);
                Some(
                    self.render_row(ix, selected, cx)
                        .pl(px(layout::BAR_PADDING_X + indent))
                        .child(chevron)
                        .child(Icon::new(icon).small().text_color(theme.muted_foreground))
                        .child(
                            div()
                                .truncate()
                                .when_some(mark.and_then(GitMark::name_color), |name, color| {
                                    name.text_color(color)
                                })
                                .child(SharedString::from(node.name_lossy().into_owned())),
                        )
                        .children(mark.map(GitMark::render))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_filter_rows(
        &mut self,
        range: Range<usize>,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let Some(filter) = &self.filter else {
            return Vec::new();
        };
        let muted = cx.theme().muted_foreground;
        let root = self.workspace.read(cx).tree().root_path();
        let git = self.git.as_ref().map(|git| git.read(cx));
        let colors = ThemeStore::global(cx).theme();
        range
            .filter_map(|ix| {
                let path = filter.results.get(ix)?;
                let mark = git.and_then(|git| git_mark(git, colors, &root.join(path), false));
                let name = path.file_name()?.to_string_lossy().into_owned();
                let folder = path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Some(
                    self.render_row(ix, filter.selected == Some(ix), cx)
                        .pl(px(layout::BAR_PADDING_X))
                        .child(Icon::new(IconName::File).small().text_color(muted))
                        .child(
                            div()
                                .flex_none()
                                .when_some(mark.and_then(GitMark::name_color), |name, color| {
                                    name.text_color(color)
                                })
                                .child(name),
                        )
                        .child(div().truncate().text_color(muted).child(folder))
                        .children(mark.map(GitMark::render))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_row(
        &self,
        ix: usize,
        selected: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        h_flex()
            .id(ix)
            // Full width: the git mark is at the right edge (#123 Q1).
            .w_full()
            .h(px(layout::TREE_ROW_HEIGHT))
            .pr(px(layout::BAR_PADDING_X))
            .gap(px(layout::BAR_GAP))
            .map(|row| {
                // The selected row has the active color; other rows show the
                // hover color under the mouse.
                let (active, hover) = (theme.list_active, theme.list_hover);
                if selected {
                    row.bg(active)
                } else {
                    row.hover(move |style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.click_row(ix, window, cx)))
    }
}

impl Render for FileTreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = match &self.filter {
            Some(filter) => uniform_list(
                "file-filter-results",
                filter.results.len(),
                cx.processor(|this, range, _, cx| this.render_filter_rows(range, cx)),
            ),
            None => uniform_list(
                "file-tree-rows",
                self.rows.len(),
                cx.processor(|this, range, _, cx| this.render_tree_rows(range, cx)),
            ),
        };
        v_flex()
            .id("file-tree")
            .key_context(KEY_CONTEXT)
            .size_full()
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::expand_selected))
            .on_action(cx.listener(Self::collapse_selected))
            .on_action(cx.listener(Self::open_selected))
            .child(
                div()
                    .p(px(layout::BAR_PADDING_X))
                    .child(Input::new(&self.filter_input).small().cleanable(true)),
            )
            .child(
                div()
                    .id("file-tree-list")
                    .track_focus(&self.focus_handle)
                    .flex_1()
                    .min_h_0()
                    // The top row is part of the session (#88).
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .map(|area| match self.filter_status() {
                        Some(status) => area.child(
                            div()
                                .id("file-filter-status")
                                .px(px(layout::BAR_PADDING_X))
                                .text_color(cx.theme().muted_foreground)
                                .child(status),
                        ),
                        None => area.child(list.track_scroll(&self.scroll).size_full()),
                    }),
            )
    }
}

/// The git mark of a tree row: a badge letter for a file, a dot for a
/// folder with changes below it (issue #123 Q1).
#[derive(Clone, Copy)]
enum GitMark {
    Badge(Badge, gpui::Hsla),
    Dot(gpui::Hsla),
}

fn git_mark(git: &GitStore, theme: &Theme, path: &Path, folder: bool) -> Option<GitMark> {
    if folder {
        // The folder dot has the color of a changed file, not of a kind:
        // the files below can have many kinds.
        return git
            .has_dot(path)
            .then(|| GitMark::Dot(hsla(theme.git(Badge::Modified.color()))));
    }
    let badge = git.badge(path)?;
    Some(GitMark::Badge(badge, hsla(theme.git(badge.color()))))
}

impl GitMark {
    /// The color of the file name: the badge color.
    fn name_color(self) -> Option<gpui::Hsla> {
        match self {
            Self::Badge(_, color) => Some(color),
            Self::Dot(_) => None,
        }
    }

    fn render(self) -> gpui::AnyElement {
        // A column of one width at the right edge, with the mark centered
        // in it: letters and dots line up.
        let column = div()
            .ml_auto()
            .flex_none()
            .w(px(layout::GIT_BADGE_WIDTH))
            .flex()
            .justify_center();
        match self {
            Self::Badge(badge, color) => column
                .id(SharedString::new_static(badge.letter()))
                .debug_selector(|| "git-badge".into())
                .text_color(color)
                .child(badge.letter())
                .into_any_element(),
            Self::Dot(color) => column
                .child(
                    div()
                        .id("git-dot")
                        .debug_selector(|| "git-dot".into())
                        .size(px(layout::TREE_GIT_DOT_SIZE))
                        .rounded_full()
                        .bg(color),
                )
                .into_any_element(),
        }
    }
}
