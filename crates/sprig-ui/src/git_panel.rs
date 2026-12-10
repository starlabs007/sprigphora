//! The Git panel of the left sidebar (G-2, M3-04, issue #124, TDD §9.4).
//!
//! [`GitPanel`] lists the changed files of each repository of the window
//! (the [`GitStore`]): one section per repository (its name and branch),
//! with the groups Merge Conflicts, Staged Changes, Changes and Untracked
//! (empty groups are hidden). A row has the file name, its folder path
//! (dim) and the badge letter.
//!
//! - A click or ⏎ on a file row opens the diff of the file in that group
//!   ([`GitPanelEvent::OpenDiff`]); a deleted file too, its old text shows
//!   as removed. The row button opens the file
//!   ([`GitPanelEvent::OpenFile`]); a deleted file has no file to open.
//! - ↑ ↓ move the selection, ← → collapse and expand a section, as in the
//!   Search panel.
//! - With more than [`GIT_PANEL_EXPANDED_REPOS`] repositories, the
//!   sections start collapsed (#124 Q3).
//! - A new status updates the list in place: the selected row stays
//!   selected while it is in the list.
//! - The session keeps the row at the top of the list (#124).
//! - Stage, unstage and discard (#148, G-12, G-14): row buttons and group
//!   buttons (on hover and on the selected row), Space and ⌘⌫, and the Git
//!   menu items for the selected row while the list has focus. The panel
//!   asks the workspace view to run them ([`GitPanelEvent::Action`]),
//!   which asks the user first for a discard. A row with a write that its
//!   status does not show yet is dimmed (OQ-1).
//! - The commit box at the top (#149, [`CommitBox`]) commits to the
//!   repository of the selected row, else to the first repository.
//! - Fetch, pull and push (#151, G-17): buttons in each section title (on
//!   hover and on the selected row) ask the workspace view to run them
//!   ([`GitPanelEvent::Remote`]). While one runs, the title shows a
//!   spinner in place of the buttons; a click on it stops the command.
//! - A merge or rebase in progress (#151 OQ-2) shows a bar above the list,
//!   with its state, a hint to finish in Terminal and an Abort button
//!   ([`GitPanelEvent::Abort`]; the workspace view asks first).

use std::{collections::HashSet, ops::Range, path::PathBuf};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, UniformListScrollHandle, Window,
    div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::assets::IconName;
use sprig_git::{RepoId, RepoOperation};
use sprig_workspace::{GitRowSession, GitSession, SessionGitGroup};

use crate::{
    actions::{
        CollapseSelected, DiscardChanges, ExpandSelected, OpenSelected, OpenSettings, SelectNext,
        SelectPrevious, StageFile, ToggleStaged, UnstageFile,
    },
    assets::icons,
    commit_box::{CommitBox, CommitBoxEvent, CommitTarget},
    document_view::loading_spinner,
    git_actions::{FileAction, FileActionKind},
    git_remote::RemoteKind,
    git_store::{Badge, Git, GitGroup, GitOff, GitStore, PanelEntry, PanelRepo, RepoGroups},
    layout, strings,
    theme::{ThemeStore, hsla},
};

/// The key context of the list: ↑ ↓ ← → ⏎.
pub const KEY_CONTEXT: &str = "GitPanel";

/// With more repositories than this, each section starts collapsed
/// (#124 Q3).
pub const GIT_PANEL_EXPANDED_REPOS: usize = 5;

/// The opacity of a row with a write that the status does not show yet
/// (#148 OQ-1).
pub const GIT_PENDING_ROW_OPACITY: f32 = 0.5;

/// What the panel asks the workspace view to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GitPanelEvent {
    /// Open the diff of a file in its group (a click or ⏎ on a file row,
    /// #124 Q1). The workspace view opens a diff tab (M3-06), or the file
    /// for a conflict.
    OpenDiff {
        /// The full path of the file.
        path: PathBuf,
        /// The group of the row: which sides the diff compares.
        group: GitGroup,
    },
    /// Open the file (the row button).
    OpenFile(PathBuf),
    /// Stage, unstage or discard files (#148). The workspace view asks the
    /// user first for a discard.
    Action(FileAction),
    /// The top row or a commit draft changed: the session must be saved.
    SessionChanged,
    /// Fetch, pull or push the repository (a button of its section title,
    /// #151).
    Remote {
        /// The repository.
        repo: RepoId,
        /// The command.
        kind: RemoteKind,
    },
    /// Abort the merge or rebase of the repository (the Abort button of
    /// its bar, #151 OQ-2). The workspace view asks the user first.
    Abort {
        /// The repository.
        repo: RepoId,
        /// What to abort.
        operation: RepoOperation,
    },
}

/// A row of the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GitRow {
    /// The section title of the repository at this index.
    Repo(usize),
    /// A group title: the repository index, then the group index in it.
    Group(usize, usize),
    /// A file: the repository index, the group index, the file index.
    File(usize, usize, usize),
    /// "No changes" under the title of a repository with no changes.
    NoChanges(usize),
}

/// The row of an action button, by what it shows: the click finds the
/// same row again also when the rows changed after the last frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonTarget(RowKey);

/// A row by what it shows, not by its index: it finds the same row again
/// after an update.
#[derive(Clone, PartialEq, Eq, Debug)]
struct RowKey {
    repo: RepoId,
    group: Option<GitGroup>,
    path: Option<PathBuf>,
    no_changes: bool,
}

/// The message that shows in place of the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GitMessage {
    /// The app looks for git (start-up).
    Looking,
    /// Git features are off, with the reason (#121 Q3).
    Off(SharedString),
    /// The window has no repository.
    NoRepository,
}

/// The Git panel of a workspace window.
pub struct GitPanel {
    git: Entity<GitStore>,
    repos: Vec<PanelRepo>,
    rows: Vec<GitRow>,
    selected: Option<usize>,
    /// The sections that are collapsed.
    collapsed: HashSet<RepoId>,
    /// The repositories that the panel has seen: a new one gets its
    /// collapsed state once. Kept when a repository goes, so that it comes
    /// back with its state (a new git backend finds all again).
    known: HashSet<RepoId>,
    /// The sections that the user collapsed or expanded: the
    /// [`GIT_PANEL_EXPANDED_REPOS`] rule leaves them as they are.
    user_set: HashSet<RepoId>,
    /// The top row of a restored session, until its row is in the list.
    pending_top: Option<GitRowSession>,
    list_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    commit_box: Entity<CommitBox>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GitPanelEvent> for GitPanel {}

impl Focusable for GitPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.list_focus.clone()
    }
}

impl GitPanel {
    /// A panel on the git state `git` of its window.
    pub fn new(git: Entity<GitStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let commit_box = cx.new(|cx| CommitBox::new(git.clone(), window, cx));
        let subscriptions = vec![
            // The drafts are part of the session (#149 OQ-4).
            cx.subscribe(&commit_box, |_, _, event, cx| match event {
                CommitBoxEvent::DraftChanged => cx.emit(GitPanelEvent::SessionChanged),
            }),
            cx.observe(&git, |this, _, cx| this.update_rows(cx)),
            // The message follows the search for git (TDD §10.2).
            cx.observe_global::<Git>(|_, cx| cx.notify()),
            cx.observe_global::<GitOff>(|_, cx| cx.notify()),
        ];
        let mut this = Self {
            git,
            repos: Vec::new(),
            rows: Vec::new(),
            selected: None,
            collapsed: HashSet::new(),
            known: HashSet::new(),
            user_set: HashSet::new(),
            pending_top: None,
            list_focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            commit_box,
            _subscriptions: subscriptions,
        };
        this.update_rows(cx);
        this
    }

    /// Whether the list has the focus. Reads the last frame.
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.list_focus.contains_focused(window, cx)
    }

    /// Focus the list, and select its first row if none is selected.
    pub fn focus_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() && !self.rows.is_empty() {
            self.selected = Some(0);
            self.update_commit_target(cx);
        }
        if let Some(ix) = self.selected {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    /// The commit box (#149).
    pub fn commit_box(&self) -> &Entity<CommitBox> {
        &self.commit_box
    }

    /// The repository that the commit box commits to: the repository of
    /// the selected row, else the first one (#149 review).
    pub fn commit_target(&self) -> Option<CommitTarget> {
        let repo_ix = match self.selected.and_then(|ix| self.rows.get(ix)) {
            Some(
                GitRow::Repo(repo)
                | GitRow::Group(repo, _)
                | GitRow::File(repo, ..)
                | GitRow::NoChanges(repo),
            ) => *repo,
            None => 0,
        };
        let repo = self.repos.get(repo_ix)?;
        let groups = repo.groups.as_deref();
        let count = |group| groups.map_or(0, |groups: &RepoGroups| groups.files(group).len());
        Some(CommitTarget {
            repo: repo.id.clone(),
            name: repo_name(&repo.id).into(),
            branch: repo.branch.clone(),
            staged: count(GitGroup::Staged),
            conflicts: count(GitGroup::Conflicts) > 0,
            has_head: repo.has_head,
        })
    }

    /// Give the commit box its target after a change of the rows or of
    /// the selection.
    fn update_commit_target(&self, cx: &mut Context<Self>) {
        let target = self.commit_target();
        self.commit_box
            .update(cx, |commit_box, cx| commit_box.set_target(target, cx));
    }

    /// Whether a restored top row waits for its status.
    pub fn is_restoring(&self) -> bool {
        self.pending_top.is_some()
    }

    /// The rows of the list.
    pub fn rows(&self) -> &[GitRow] {
        &self.rows
    }

    /// The selected row.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The repositories of the list, in its order.
    pub fn repos(&self) -> &[PanelRepo] {
        &self.repos
    }

    /// The text of a row, for tests: the repository name and branch, the
    /// group title and count, `badge name folder` for a file.
    pub fn row_text(&self, ix: usize) -> Option<String> {
        Some(match *self.rows.get(ix)? {
            GitRow::Repo(repo) => {
                let repo = self.repos.get(repo)?;
                match &repo.branch {
                    Some(branch) => format!("{} {branch}", repo_name(&repo.id)),
                    None => repo_name(&repo.id),
                }
            }
            GitRow::Group(repo, group) => {
                let (group, files) = self.group(repo, group)?;
                format!("{} {}", group.title(), files.len())
            }
            GitRow::File(..) => {
                let (_, entry) = self.file(*self.rows.get(ix)?)?;
                format!("{} {} {}", entry.badge.letter(), entry.name, entry.folder)
                    .trim_end()
                    .to_owned()
            }
            GitRow::NoChanges(_) => strings::GIT_NO_CHANGES.to_owned(),
        })
    }

    /// The message that shows in place of the list, if any.
    pub fn message(&self, cx: &App) -> Option<GitMessage> {
        if Git::get(cx).is_none() {
            return Some(match cx.try_global::<GitOff>() {
                Some(off) => GitMessage::Off(off.0.clone()),
                None => GitMessage::Looking,
            });
        }
        (self.repos.is_empty() && !self.git.read(cx).is_discovering())
            .then_some(GitMessage::NoRepository)
    }

    /// Collapse or expand the section of the repository at `repo`.
    pub fn set_collapsed(&mut self, repo: usize, collapsed: bool, cx: &mut Context<Self>) {
        let Some(id) = self.repos.get(repo).map(|r| r.id.clone()) else {
            return;
        };
        self.user_set.insert(id.clone());
        let changed = if collapsed {
            self.collapsed.insert(id)
        } else {
            self.collapsed.remove(&id)
        };
        if changed {
            let key = self.selected.and_then(|ix| self.row_key(ix));
            self.make_rows();
            // The selection stays on its row; a file of a collapsed section
            // gives its place to the section title.
            self.selected = key
                .and_then(|key| self.find_row(&key))
                .or_else(|| self.rows.iter().position(|row| *row == GitRow::Repo(repo)))
                .or(self.selected);
            self.update_commit_target(cx);
            cx.notify();
        }
    }

    /// The state of the panel for the session: the top row and the commit
    /// drafts.
    pub fn session(&self, cx: &App) -> GitSession {
        let drafts = self.commit_box.read(cx).session_drafts();
        if let Some(top) = &self.pending_top {
            return GitSession {
                top: Some(top.clone()),
                drafts,
            };
        }
        let top = match self.top_row_ix() {
            0 => None,
            ix => self.row_key(ix).map(|key| GitRowSession {
                repo: key.repo.root().to_path_buf(),
                group: key.group.map(Into::into),
                path: key.path,
            }),
        };
        GitSession { top, drafts }
    }

    /// Restore the top row and the commit drafts of a session. The rows
    /// come with the status, so the list scrolls when that row is in it.
    pub fn restore(&mut self, session: GitSession, cx: &mut Context<Self>) {
        self.pending_top = session.top.filter(|top| top.repo.is_absolute());
        self.commit_box.update(cx, |commit_box, cx| {
            commit_box.restore_drafts(session.drafts, cx);
        });
        self.scroll_to_pending(cx);
    }

    /// The store changed: take its repositories and make the rows again.
    /// The selected row stays selected while it is in the list.
    fn update_rows(&mut self, cx: &mut Context<Self>) {
        let key = self.selected.and_then(|ix| self.row_key(ix));
        let repos = self.git.read(cx).panel_repos();
        let many = repos.len() > GIT_PANEL_EXPANDED_REPOS;
        // More than the limit now, and not before: every section collapses
        // that the user did not set (#137 review). A new section collapses
        // while there are more than the limit.
        let crossed = many && self.repos.len() <= GIT_PANEL_EXPANDED_REPOS;
        for repo in &repos {
            let new = self.known.insert(repo.id.clone());
            if many && (new || crossed) && !self.user_set.contains(&repo.id) {
                self.collapsed.insert(repo.id.clone());
            }
        }
        self.repos = repos;
        self.make_rows();
        self.selected = match key {
            Some(key) => self
                .find_row(&key)
                // The row is gone: the selection keeps its place.
                .or_else(|| {
                    self.selected
                        .map(|ix| ix.min(self.rows.len().saturating_sub(1)))
                })
                .filter(|_| !self.rows.is_empty()),
            None => None,
        };
        self.scroll_to_pending(cx);
        self.update_commit_target(cx);
        cx.notify();
    }

    fn make_rows(&mut self) {
        let mut rows = Vec::new();
        for (repo_ix, repo) in self.repos.iter().enumerate() {
            rows.push(GitRow::Repo(repo_ix));
            if self.collapsed.contains(&repo.id) {
                continue;
            }
            let Some(groups) = &repo.groups else {
                continue;
            };
            if groups.is_empty() {
                rows.push(GitRow::NoChanges(repo_ix));
            }
            for (group_ix, (_, files)) in groups.groups.iter().enumerate() {
                rows.push(GitRow::Group(repo_ix, group_ix));
                rows.extend((0..files.len()).map(|file| GitRow::File(repo_ix, group_ix, file)));
            }
        }
        self.rows = rows;
    }

    /// Scroll a restored top row to the top once it is in the list. When
    /// every repository has its status and the row is not there, the
    /// restore ends.
    fn scroll_to_pending(&mut self, cx: &mut Context<Self>) {
        let Some(top) = &self.pending_top else {
            return;
        };
        let key = RowKey {
            repo: RepoId::new(top.repo.clone()),
            group: top.group.map(Into::into),
            path: top.path.clone(),
            no_changes: false,
        };
        if let Some(ix) = self.find_row(&key) {
            // Strict: a row that shows already must still go to the top.
            self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
            self.pending_top = None;
            cx.notify();
            return;
        }
        // While git is off the place is kept: it is the user's place when
        // git comes back.
        let all_known = !self.git.read(cx).is_discovering()
            && self
                .repos
                .iter()
                .all(|repo| repo.groups.is_some() || repo.failed);
        if all_known && Git::get(cx).is_some() {
            self.pending_top = None;
        }
    }

    fn group(&self, repo: usize, group: usize) -> Option<(GitGroup, &[PanelEntry])> {
        let groups: &RepoGroups = self.repos.get(repo)?.groups.as_deref()?;
        let (group, files) = groups.groups.get(group)?;
        Some((*group, files))
    }

    fn file(&self, row: GitRow) -> Option<(GitGroup, &PanelEntry)> {
        let GitRow::File(repo, group, file) = row else {
            return None;
        };
        let (group, files) = self.group(repo, group)?;
        Some((group, files.get(file)?))
    }

    fn row_key(&self, ix: usize) -> Option<RowKey> {
        let row = *self.rows.get(ix)?;
        let repo_ix = match row {
            GitRow::Repo(repo)
            | GitRow::Group(repo, _)
            | GitRow::File(repo, ..)
            | GitRow::NoChanges(repo) => repo,
        };
        let repo = self.repos.get(repo_ix)?.id.clone();
        Some(match row {
            GitRow::Repo(_) => RowKey {
                repo,
                group: None,
                path: None,
                no_changes: false,
            },
            GitRow::Group(repo_ix, group) => RowKey {
                repo,
                group: Some(self.group(repo_ix, group)?.0),
                path: None,
                no_changes: false,
            },
            GitRow::File(..) => {
                let (group, entry) = self.file(row)?;
                RowKey {
                    repo,
                    group: Some(group),
                    path: Some(entry.path.clone()),
                    no_changes: false,
                }
            }
            GitRow::NoChanges(_) => RowKey {
                repo,
                group: None,
                path: None,
                no_changes: true,
            },
        })
    }

    /// The index of the row of `key`. Compares in place: a status can
    /// have many thousand rows, and this runs on the UI thread (P-7).
    fn find_row(&self, key: &RowKey) -> Option<usize> {
        let repo = self.repos.iter().position(|repo| repo.id == key.repo)?;
        let group = match key.group {
            Some(group) => Some(
                self.repos[repo]
                    .groups
                    .as_deref()?
                    .groups
                    .iter()
                    .position(|(g, _)| *g == group)?,
            ),
            None => None,
        };
        let wanted = match (group, &key.path) {
            _ if key.no_changes => GitRow::NoChanges(repo),
            (None, _) => GitRow::Repo(repo),
            (Some(group), None) => GitRow::Group(repo, group),
            (Some(group), Some(path)) => {
                let (_, files) = self.group(repo, group)?;
                GitRow::File(repo, group, files.iter().position(|f| f.path == *path)?)
            }
        };
        self.rows.iter().position(|row| *row == wanted)
    }

    /// The index of the row at the top of the list.
    fn top_row_ix(&self) -> usize {
        let state = self.scroll.0.borrow();
        if let Some(deferred) = &state.deferred_scroll_to_item
            && matches!(deferred.strategy, ScrollStrategy::Top)
        {
            return deferred.item_index;
        }
        // Each row has this height (`render_rows`).
        let scrolled = -state.base_handle.offset().y.as_f32();
        (scrolled.max(0.) / layout::GIT_ROW_HEIGHT).floor() as usize
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    /// Move the selection by `step` rows. It stops at the first and the
    /// last row.
    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let ix = self
            .selected
            .map_or(0, |ix| ix.saturating_add_signed(step).min(last));
        self.select(ix, cx);
    }

    /// Select the row at `ix`.
    pub fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        self.update_commit_target(cx);
        cx.notify();
    }

    /// ←: collapse the selected section; in a section, go to its title.
    fn collapse_selected(&mut self, _: &CollapseSelected, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected.and_then(|ix| self.rows.get(ix).copied()) {
            Some(GitRow::Repo(repo)) => self.set_collapsed(repo, true, cx),
            Some(GitRow::Group(repo, _) | GitRow::File(repo, ..) | GitRow::NoChanges(repo)) => {
                if let Some(ix) = self.rows.iter().position(|r| *r == GitRow::Repo(repo)) {
                    self.select(ix, cx);
                }
            }
            None => {}
        }
    }

    /// →: expand the selected section.
    fn expand_selected(&mut self, _: &ExpandSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(GitRow::Repo(repo)) = self.selected.and_then(|ix| self.rows.get(ix).copied()) {
            self.set_collapsed(repo, false, cx);
        }
    }

    /// ⏎: open the diff of a file; collapse or expand a section.
    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.activate(ix, cx);
        }
    }

    /// A click or ⏎ on the row at `ix`.
    pub fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        match self.rows.get(ix).copied() {
            Some(GitRow::Repo(repo)) => {
                let collapsed = self
                    .repos
                    .get(repo)
                    .is_some_and(|r| self.collapsed.contains(&r.id));
                self.set_collapsed(repo, !collapsed, cx);
            }
            Some(row @ GitRow::File(repo, ..)) => {
                let Some(((group, entry), repo)) = self.file(row).zip(self.repos.get(repo)) else {
                    return;
                };
                // A deleted file too: its diff shows the old text.
                cx.emit(GitPanelEvent::OpenDiff {
                    path: repo.id.root().join(&entry.path),
                    group,
                });
            }
            Some(GitRow::Group(..) | GitRow::NoChanges(_)) | None => {}
        }
    }

    /// The row button: open the file of the row at `ix`.
    pub fn open_file(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row @ GitRow::File(repo, ..)) = self.rows.get(ix).copied() else {
            return;
        };
        if let Some(((_, entry), repo)) = self.file(row).zip(self.repos.get(repo))
            && entry.badge != Badge::Deleted
        {
            cx.emit(GitPanelEvent::OpenFile(repo.id.root().join(&entry.path)));
        }
    }

    /// The action of the file row at `ix`: the discard (`discard`), else
    /// stage or unstage. `None` for a row that is not a file, a group with
    /// no such action, and a file with a pending write.
    pub fn row_action(&self, ix: usize, discard: bool) -> Option<FileAction> {
        let row @ GitRow::File(repo, ..) = *self.rows.get(ix)? else {
            return None;
        };
        let ((group, entry), repo) = self.file(row).zip(self.repos.get(repo))?;
        if repo.pending.contains(&entry.path) {
            return None;
        }
        Some(FileAction {
            kind: FileActionKind::of_row(group, discard)?,
            repo: repo.id.clone(),
            files: vec![entry.clone()],
        })
    }

    /// The action of a group button of the group row at `ix`: Stage All or
    /// Discard All (`discard`) in Changes and Untracked, Unstage All in
    /// Staged Changes (#148 OQ-3). Merge Conflicts has none. Pending files
    /// are left out.
    pub fn group_action(&self, ix: usize, discard: bool) -> Option<FileAction> {
        let GitRow::Group(repo_ix, group_ix) = *self.rows.get(ix)? else {
            return None;
        };
        let (group, files) = self.group(repo_ix, group_ix)?;
        if group == GitGroup::Conflicts {
            return None;
        }
        let repo = self.repos.get(repo_ix)?;
        let files: Vec<PanelEntry> = files
            .iter()
            .filter(|file| !repo.pending.contains(&file.path))
            .cloned()
            .collect();
        if files.is_empty() {
            return None;
        }
        Some(FileAction {
            kind: FileActionKind::of_row(group, discard)?,
            repo: repo.id.clone(),
            files,
        })
    }

    /// Run the action of the file row at `ix` (a row button).
    pub fn run_row_action(&mut self, ix: usize, discard: bool, cx: &mut Context<Self>) {
        if let Some(action) = self.row_action(ix, discard) {
            cx.emit(GitPanelEvent::Action(action));
        }
    }

    /// Run the action of the group row at `ix` (a group button).
    pub fn run_group_action(&mut self, ix: usize, discard: bool, cx: &mut Context<Self>) {
        if let Some(action) = self.group_action(ix, discard) {
            cx.emit(GitPanelEvent::Action(action));
        }
    }

    /// The action of the selected row for a Git menu item: a file row of a
    /// group where `kind` is its action.
    fn selected_action(&self, kind: FileActionKind) -> Option<FileAction> {
        let ix = self.selected?;
        [false, true]
            .into_iter()
            .filter_map(|discard| self.row_action(ix, discard))
            .find(|action| {
                action.kind == kind
                    || (kind == FileActionKind::Discard && action.kind == FileActionKind::Trash)
            })
    }

    /// Space: stage the selected file, or unstage it in Staged Changes.
    fn toggle_staged(&mut self, _: &ToggleStaged, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.run_row_action(ix, false, cx);
        }
    }

    /// Git ▸ Stage File for the selected row.
    fn stage_file(&mut self, _: &StageFile, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.selected_action(FileActionKind::Stage) {
            cx.emit(GitPanelEvent::Action(action));
        }
    }

    /// Git ▸ Unstage File for the selected row.
    fn unstage_file(&mut self, _: &UnstageFile, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.selected_action(FileActionKind::Unstage) {
            cx.emit(GitPanelEvent::Action(action));
        }
    }

    /// ⌘⌫ and Git ▸ Discard Changes… for the selected row: a changed file,
    /// or an untracked file (to the Trash).
    fn discard_changes(&mut self, _: &DiscardChanges, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.selected_action(FileActionKind::Discard) {
            cx.emit(GitPanelEvent::Action(action));
        }
    }

    /// The action buttons of the file row or group row at `ix` in `group`
    /// (`all`: a group row): discard (or move to the Trash), then stage or
    /// unstage. They show on hover and on the selected row, as the Open
    /// File button. A group row of Merge Conflicts has none.
    fn action_buttons(
        &self,
        ix: usize,
        group: GitGroup,
        all: bool,
        selected: bool,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        if all && group == GitGroup::Conflicts {
            return Vec::new();
        }
        [true, false]
            .into_iter()
            .filter_map(|discard| {
                let kind = FileActionKind::of_row(group, discard)?;
                let button = RowButton::of(kind, group, all);
                Some(self.row_button(ix, button, discard, all, selected, cx))
            })
            .collect()
    }

    /// The row at `ix`, for a button that acts on it later
    /// ([`GitPanel::press_button`]).
    pub fn button_target(&self, ix: usize) -> Option<ButtonTarget> {
        Some(ButtonTarget(self.row_key(ix)?))
    }

    /// A click on an action button of the row `target`: its discard
    /// (`discard`), else stage or unstage; for a group row, of all its
    /// files. The row is found again by its key: a status can change the
    /// rows after the last frame, and then the index of the frame is
    /// another row (#156 review). A row that is gone does nothing.
    pub fn press_button(&mut self, target: &ButtonTarget, discard: bool, cx: &mut Context<Self>) {
        let Some(ix) = self.find_row(&target.0) else {
            return;
        };
        if target.0.path.is_some() {
            self.run_row_action(ix, discard, cx);
        } else {
            self.run_group_action(ix, discard, cx);
        }
    }

    /// Fetch, pull or push the repository of the section at `repo` (a
    /// button of its title, #151). Nothing while one of its commands runs.
    pub fn run_remote(&mut self, repo: usize, kind: RemoteKind, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get(repo).filter(|repo| repo.remote.is_none()) else {
            return;
        };
        cx.emit(GitPanelEvent::Remote {
            repo: repo.id.clone(),
            kind,
        });
    }

    /// Stop the fetch, pull or push of the section at `repo` (a click on
    /// the spinner of its title).
    pub fn cancel_remote(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(id) = self.repos.get(repo).map(|repo| repo.id.clone()) else {
            return;
        };
        self.git.update(cx, |git, cx| git.cancel_remote(&id, cx));
    }

    /// The Abort button of the bar of the repository at `repo` (#151 OQ-2).
    pub fn abort(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some((id, operation)) = self
            .repos
            .get(repo)
            .and_then(|repo| Some((repo.id.clone(), repo.operation?)))
        else {
            return;
        };
        cx.emit(GitPanelEvent::Abort {
            repo: id,
            operation,
        });
    }

    /// The fetch, pull and push buttons of the section title at `ix` (of
    /// the repository at `repo`), or the spinner of the command that runs.
    /// The buttons show on hover and on the selected row, as the row
    /// buttons; their debug selectors are set only on the selected row.
    fn remote_buttons(
        &self,
        ix: usize,
        repo: usize,
        selected: bool,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let Some(panel_repo) = self.repos.get(repo) else {
            return Vec::new();
        };
        if let Some(progress) = panel_repo.remote {
            let text = progress.text();
            return vec![
                div()
                    .id(("git-remote-spinner", ix))
                    .debug_selector(|| "git-remote-spinner".into())
                    .flex_none()
                    .cursor_pointer()
                    .child(loading_spinner().xsmall())
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(format!(
                            "{text} {}",
                            strings::GIT_SYNC_CANCEL_TOOLTIP
                        ))
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel_remote(repo, cx);
                    }))
                    .into_any_element(),
            ];
        }
        RemoteKind::ALL
            .into_iter()
            .map(|kind| {
                let (selector, icon) = match kind {
                    RemoteKind::Fetch => ("git-fetch", icons::GIT_FETCH),
                    RemoteKind::Pull => ("git-pull", icons::GIT_PULL),
                    RemoteKind::Push => ("git-push", icons::GIT_PUSH),
                };
                let label = kind.label();
                div()
                    .flex_none()
                    .when(selected, |this| {
                        this.debug_selector(move || selector.into())
                    })
                    .when(!selected, |this| {
                        this.invisible()
                            .group_hover(GIT_REPO_ROW_GROUP, |style| style.visible())
                    })
                    .child(
                        Button::new((selector, ix))
                            .ghost()
                            .xsmall()
                            .icon(icon)
                            .tooltip(label)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.run_remote(repo, kind, cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// The bars of the repositories with a merge or rebase in progress
    /// (#151 OQ-2): the state and the repository, the hint, and Abort.
    fn render_operation_bars(&self, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let theme = cx.theme();
        self.repos
            .iter()
            .enumerate()
            .filter_map(|(ix, repo)| {
                let state = match repo.operation? {
                    RepoOperation::Merge => strings::GIT_MERGE_IN_PROGRESS,
                    RepoOperation::Rebase => strings::GIT_REBASE_IN_PROGRESS,
                };
                Some(
                    v_flex()
                        .id(("git-operation-bar", ix))
                        .debug_selector(|| "git-operation-bar".into())
                        .w_full()
                        .flex_none()
                        .gap(px(layout::BAR_GAP))
                        .px(px(layout::BAR_PADDING_X))
                        .py(px(layout::FIND_BAR_PADDING_Y))
                        .bg(theme.tab_bar)
                        .border_b_1()
                        .border_color(theme.border)
                        .text_xs()
                        .child(
                            h_flex()
                                .gap(px(layout::BAR_GAP))
                                // A warning, as the disk bar (F-5).
                                .child(div().text_color(theme.warning).child(state))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(theme.muted_foreground)
                                        .child(repo_name(&repo.id)),
                                ),
                        )
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(strings::GIT_OPERATION_HINT),
                        )
                        .child(
                            div().child(
                                Button::new(("git-abort", ix))
                                    .debug_selector(|| "git-abort".into())
                                    .small()
                                    .label(strings::GIT_ABORT)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.abort(ix, cx);
                                    })),
                            ),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// One button of [`GitPanel::action_buttons`]. Its debug selector is
    /// set only on the selected row (tests click it). The click acts on the
    /// row that the button showed ([`GitPanel::press_button`]).
    fn row_button(
        &self,
        ix: usize,
        button: RowButton,
        discard: bool,
        all: bool,
        selected: bool,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let RowButton {
            selector,
            icon,
            label,
        } = button;
        let target = self.button_target(ix);
        let hover_group = if all {
            GIT_GROUP_ROW_GROUP
        } else {
            GIT_ROW_GROUP
        };
        div()
            .flex_none()
            .when(selected, |this| {
                this.debug_selector(move || selector.into())
            })
            .when(!selected, |this| {
                this.invisible()
                    .group_hover(hover_group, |style| style.visible())
            })
            .child(
                Button::new((selector, ix))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .tooltip(label)
                    // VoiceOver reads the label: the button shows only an
                    // icon (#148).
                    .accessibility_label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(target) = &target {
                            this.press_button(target, discard, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let theme = cx.theme();
        let colors = ThemeStore::global(cx).theme();
        let (muted, active, hover) = (theme.muted_foreground, theme.list_active, theme.list_hover);
        range
            .filter_map(|ix| {
                let row = *self.rows.get(ix)?;
                let selected = self.selected == Some(ix);
                let content = match row {
                    GitRow::Repo(repo) => {
                        let repo = self.repos.get(repo)?;
                        let chevron = if self.collapsed.contains(&repo.id) {
                            icons::COLLAPSED
                        } else {
                            icons::EXPANDED
                        };
                        let repo_ix = match row {
                            GitRow::Repo(repo_ix) => repo_ix,
                            _ => return None,
                        };
                        h_flex()
                            .group(SharedString::from(GIT_REPO_ROW_GROUP))
                            .gap(px(layout::BAR_GAP))
                            .child(Icon::new(chevron).xsmall().text_color(muted))
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(repo_name(&repo.id)),
                            )
                            .when_some(repo.branch.clone(), |this, branch| {
                                this.child(Icon::new(icons::GIT_BRANCH).xsmall().text_color(muted))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(branch),
                                    )
                            })
                            // The buttons go to the right edge.
                            .child(div().flex_1())
                            .children(self.remote_buttons(ix, repo_ix, selected, cx))
                    }
                    GitRow::Group(repo, group) => {
                        let (group, files) = self.group(repo, group)?;
                        h_flex()
                            .group(SharedString::from(GIT_GROUP_ROW_GROUP))
                            .pl(px(layout::GIT_GROUP_INDENT))
                            .gap(px(layout::BAR_GAP))
                            .text_xs()
                            .text_color(muted)
                            .child(div().flex_1().child(group.title()))
                            .children(self.action_buttons(ix, group, true, selected, cx))
                            // In the badge column, so the count lines up
                            // with the letters below.
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(layout::GIT_BADGE_WIDTH))
                                    .flex()
                                    .justify_center()
                                    .child(files.len().to_string()),
                            )
                    }
                    GitRow::File(repo, ..) => {
                        let (group, entry) = self.file(row)?;
                        let pending = self
                            .repos
                            .get(repo)
                            .is_some_and(|repo| repo.pending.contains(&entry.path));
                        let color = hsla(colors.git(entry.badge.color()));
                        h_flex()
                            .group(SharedString::from(GIT_ROW_GROUP))
                            // A write that the status does not show yet
                            // (#148 OQ-1).
                            .when(pending, |row| {
                                row.opacity(GIT_PENDING_ROW_OPACITY)
                                    .debug_selector(|| "git-pending-row".into())
                            })
                            .pl(px(layout::GIT_FILE_INDENT))
                            .gap(px(layout::BAR_GAP))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(color)
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(entry.folder.clone()),
                            )
                            .when(entry.badge != Badge::Deleted, |this| {
                                this.child(
                                    div()
                                        .flex_none()
                                        .when(selected, |button| {
                                            button.debug_selector(|| "git-open-file".into())
                                        })
                                        .when(!selected, |button| {
                                            button
                                                .invisible()
                                                .group_hover(GIT_ROW_GROUP, |style| style.visible())
                                        })
                                        .child(
                                            Button::new(("git-open-file", ix))
                                                .ghost()
                                                .xsmall()
                                                .icon(icons::GIT_OPEN_FILE)
                                                .tooltip(strings::GIT_OPEN_FILE)
                                                .accessibility_label(strings::GIT_OPEN_FILE)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.open_file(ix, cx);
                                                })),
                                        ),
                                )
                            })
                            .when(!pending, |this| {
                                this.children(self.action_buttons(ix, group, false, selected, cx))
                            })
                            .child(
                                div()
                                    .flex_none()
                                    // A column of one width, the letter
                                    // centered: letters line up.
                                    .w(px(layout::GIT_BADGE_WIDTH))
                                    .flex()
                                    .justify_center()
                                    .debug_selector(|| "git-panel-badge".into())
                                    .text_color(color)
                                    .child(entry.badge.letter()),
                            )
                    }
                    GitRow::NoChanges(_) => h_flex()
                        .pl(px(layout::GIT_GROUP_INDENT))
                        .text_xs()
                        .text_color(muted)
                        .child(strings::GIT_NO_CHANGES),
                };
                Some(
                    div()
                        .id(ix)
                        // Full width: the badge is at the right edge.
                        .w_full()
                        .h(px(layout::GIT_ROW_HEIGHT))
                        .px(px(layout::BAR_PADDING_X))
                        .flex()
                        .items_center()
                        .map(|this| {
                            if selected {
                                this.bg(active)
                            } else {
                                this.hover(move |style| style.bg(hover))
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.list_focus, cx);
                            this.select(ix, cx);
                            this.activate(ix, cx);
                        }))
                        .child(content.w_full())
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_message(&self, message: GitMessage, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (title, detail) = match message {
            GitMessage::Looking => (strings::GIT_LOOKING, None),
            GitMessage::Off(reason) => (strings::GIT_OFF, Some(reason)),
            GitMessage::NoRepository => (strings::GIT_NO_REPOSITORY, None),
        };
        let off = detail.is_some();
        v_flex()
            .id("git-message")
            .debug_selector(|| "git-message".into())
            .p(px(layout::GIT_MESSAGE_PADDING))
            .gap(px(layout::BAR_GAP))
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(title)
            .children(detail)
            .when(off, |this| {
                this.child(
                    div().child(
                        Button::new("git-open-settings")
                            .small()
                            .label(strings::GIT_OPEN_SETTINGS)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(OpenSettings), cx);
                            }),
                    ),
                )
            })
    }
}

/// An action button of a row: its debug selector (and id), icon and
/// label (tooltip and VoiceOver).
struct RowButton {
    selector: &'static str,
    icon: IconName,
    label: &'static str,
}

impl RowButton {
    /// The button of `kind` on a row of `group` (`all`: the group row).
    fn of(kind: FileActionKind, group: GitGroup, all: bool) -> Self {
        let (selector, icon, label) = match (kind, all) {
            (FileActionKind::Stage, false) if group == GitGroup::Conflicts => {
                ("git-stage", icons::GIT_STAGE, strings::GIT_MARK_RESOLVED)
            }
            (FileActionKind::Stage, false) => ("git-stage", icons::GIT_STAGE, strings::GIT_STAGE),
            (FileActionKind::Stage, true) => {
                ("git-stage-all", icons::GIT_STAGE, strings::GIT_STAGE_ALL)
            }
            (FileActionKind::Unstage, false) => {
                ("git-unstage", icons::GIT_UNSTAGE, strings::GIT_UNSTAGE)
            }
            (FileActionKind::Unstage, true) => (
                "git-unstage-all",
                icons::GIT_UNSTAGE,
                strings::GIT_UNSTAGE_ALL,
            ),
            (FileActionKind::Discard, false) => {
                ("git-discard", icons::GIT_DISCARD, strings::GIT_DISCARD)
            }
            (FileActionKind::Discard, true) => (
                "git-discard-all",
                icons::GIT_DISCARD,
                strings::GIT_DISCARD_ALL,
            ),
            (FileActionKind::Trash, false) => {
                ("git-discard", icons::GIT_TRASH, strings::GIT_MOVE_TO_TRASH)
            }
            (FileActionKind::Trash, true) => {
                ("git-discard-all", icons::GIT_TRASH, strings::GIT_TRASH_ALL)
            }
        };
        Self {
            selector,
            icon,
            label,
        }
    }
}

/// The hover group of a file row: its buttons show on hover.
const GIT_ROW_GROUP: &str = "git-row";

/// The hover group of a group title row.
const GIT_GROUP_ROW_GROUP: &str = "git-group-row";

/// The hover group of a section title row: its fetch, pull and push
/// buttons show on hover (#151).
const GIT_REPO_ROW_GROUP: &str = "git-repo-row";

/// The name of a repository: the name of its root folder.
fn repo_name(id: &RepoId) -> String {
    id.root()
        .file_name()
        .map_or_else(
            || id.root().to_string_lossy(),
            |name| name.to_string_lossy(),
        )
        .into_owned()
}

impl From<GitGroup> for SessionGitGroup {
    fn from(group: GitGroup) -> Self {
        match group {
            GitGroup::Conflicts => SessionGitGroup::Conflicts,
            GitGroup::Staged => SessionGitGroup::Staged,
            GitGroup::Changes => SessionGitGroup::Changes,
            GitGroup::Untracked => SessionGitGroup::Untracked,
        }
    }
}

impl From<SessionGitGroup> for GitGroup {
    fn from(group: SessionGitGroup) -> Self {
        match group {
            SessionGitGroup::Conflicts => GitGroup::Conflicts,
            SessionGitGroup::Staged => GitGroup::Staged,
            SessionGitGroup::Changes => GitGroup::Changes,
            SessionGitGroup::Untracked => GitGroup::Untracked,
        }
    }
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let message = self.message(cx);
        v_flex()
            .id("git-panel")
            .debug_selector(|| "git-panel".into())
            .size_full()
            .when_some(message.clone(), |this, message| {
                this.child(self.render_message(message, cx))
            })
            // The commit box (#149) shows with a repository.
            .when(message.is_none() && !self.repos.is_empty(), |this| {
                this.child(self.commit_box.clone())
                    .children(self.render_operation_bars(cx))
            })
            .child(
                div()
                    .id("git-list")
                    .debug_selector(|| "git-list".into())
                    .key_context(KEY_CONTEXT)
                    .track_focus(&self.list_focus)
                    .aria_label(strings::GIT_LIST_LABEL)
                    .on_action(cx.listener(Self::select_next))
                    .on_action(cx.listener(Self::select_previous))
                    .on_action(cx.listener(Self::collapse_selected))
                    .on_action(cx.listener(Self::expand_selected))
                    .on_action(cx.listener(Self::open_selected))
                    .on_action(cx.listener(Self::toggle_staged))
                    // The Git menu acts on the selected row while the list
                    // has focus; else on the active tab (workspace view).
                    .when(
                        self.selected_action(FileActionKind::Stage).is_some(),
                        |this| this.on_action(cx.listener(Self::stage_file)),
                    )
                    .when(
                        self.selected_action(FileActionKind::Unstage).is_some(),
                        |this| this.on_action(cx.listener(Self::unstage_file)),
                    )
                    .when(
                        self.selected_action(FileActionKind::Discard).is_some(),
                        |this| this.on_action(cx.listener(Self::discard_changes)),
                    )
                    .flex_1()
                    .min_h_0()
                    // The top row is part of the session.
                    .on_scroll(cx.listener(|_, _, _, cx| cx.emit(GitPanelEvent::SessionChanged)))
                    .when(!self.rows.is_empty(), |this| {
                        this.child(
                            uniform_list(
                                "git-rows",
                                self.rows.len(),
                                cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                            )
                            .track_scroll(&self.scroll)
                            .size_full(),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sprig_git::{Change, EntryKind, RepoStatus, StatusEntry};

    use super::*;

    #[test]
    fn groups_split_staged_and_work_tree_changes() {
        let entry = |path: &str, kind| StatusEntry {
            path: PathBuf::from(path),
            kind,
        };
        let ordinary = |index, worktree| EntryKind::Ordinary {
            index,
            worktree,
            submodule: None,
        };
        let status = RepoStatus {
            entries: vec![
                entry("a.md", ordinary(Change::Added, Change::Modified)),
                entry(
                    "b.md",
                    EntryKind::Unmerged {
                        conflict: sprig_git::Conflict::BothModified,
                        submodule: None,
                    },
                ),
                entry("docs/c.md", ordinary(Change::Unmodified, Change::Deleted)),
                entry("nested", EntryKind::Untracked),
                entry("new.md", EntryKind::Untracked),
            ],
            ..RepoStatus::default()
        };
        let root = Path::new("/w");
        let groups = RepoGroups::new(root, &status, &[PathBuf::from("/w/nested")]);
        type Row = (String, Badge, String);
        let summary: Vec<(GitGroup, Vec<Row>)> = groups
            .groups
            .iter()
            .map(|(group, files)| {
                let files = files
                    .iter()
                    .map(|f| (f.name.to_string(), f.badge, f.folder.to_string()))
                    .collect();
                (*group, files)
            })
            .collect();
        let file = |name: &str, badge, folder: &str| (name.to_owned(), badge, folder.to_owned());
        assert_eq!(
            summary,
            vec![
                (GitGroup::Conflicts, vec![file("b.md", Badge::Conflict, "")]),
                (GitGroup::Staged, vec![file("a.md", Badge::Added, "")]),
                (
                    GitGroup::Changes,
                    vec![
                        file("a.md", Badge::Modified, ""),
                        file("c.md", Badge::Deleted, "docs"),
                    ]
                ),
                (
                    GitGroup::Untracked,
                    vec![file("new.md", Badge::Untracked, "")]
                ),
            ]
        );
        assert!(RepoGroups::new(root, &RepoStatus::default(), &[]).is_empty());
    }

    #[test]
    fn session_groups_convert_both_ways() {
        for group in GitGroup::ALL {
            assert_eq!(GitGroup::from(SessionGitGroup::from(group)), group);
        }
    }

    #[test]
    fn a_repo_is_named_by_its_folder() {
        assert_eq!(repo_name(&RepoId::new("/w/notes")), "notes");
        assert_eq!(repo_name(&RepoId::new("/")), "/");
    }
}
