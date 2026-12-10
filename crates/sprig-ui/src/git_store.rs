//! The git state of a window (G-1, G-2, G-3, W-6, TDD §9.4).
//!
//! The app sets the [`Git`] global when it has found a git it can use;
//! tests set it to `FakeGitBackend`. With no global, git features are off
//! and the store does nothing.
//!
//! [`GitStore`] (one per window) keeps the last status of each repository
//! of the window: the repository of the workspace, the nested repositories
//! and submodules below it, and the repository of each open file outside
//! the workspace. Each status runs on the background executor. One status
//! job per repository runs at a time; a trigger while it runs makes one
//! more job when it ends, so a burst of events runs at most two jobs.
//!
//! The badges of the file tree and the folder dots are computed on the
//! background executor when a status arrives, not on each render. A status
//! that is equal to the last one changes nothing and draws nothing (P-8).
//!
//! A watch event in a folder that the ignore rules of its repository
//! ignore (for example `target/` during a build) starts no status (#132):
//! git does not list ignored files, so the status cannot change. The rules
//! of each repository of the workspace are read on the background
//! executor, and read again when a `.gitignore` file or `info/exclude`
//! changes. Until they are read, no event is skipped.
//!
//! A status runs with `GIT_OPTIONAL_LOCKS=0`, so it does not write the
//! index (F-11, TDD §10.3). Writes (M4, #146) go through
//! [`GitStore::write`]: the writes of one repository run one after the
//! other, in the order the window asked for them, and each one ends with a
//! new status.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use futures_channel::{mpsc, oneshot};
use gpui::{App, AppContext as _, Context, EventEmitter, Global, SharedString, Task};
use sprig_git::{
    BranchStatus, Change, CliGitBackend, EntryKind, FindOptions, GitBackend, GitError, Head,
    RepoId, RepoInfo, RepoOperation, RepoStatus, find_git,
};
use sprig_theme::GitColor;
use sprig_workspace::{
    FsEvent, GIT_DIR_NAME, GIT_INFO_EXCLUDE, RepoIgnore, find_repo_roots, is_gitignore,
};

use crate::{
    git_remote::{RemoteKind, RemoteOps, RemoteProgress},
    settings::SettingsStore,
    strings,
};

/// The git backend of the app. Not set: git features are off.
#[derive(Clone)]
pub struct Git(pub Arc<dyn GitBackend>);

impl Global for Git {}

impl Git {
    /// The backend, if the app has one.
    pub fn get(cx: &App) -> Option<Arc<dyn GitBackend>> {
        cx.try_global::<Self>().map(|git| git.0.clone())
    }
}

/// Files in a git folder whose change can change the status: the index,
/// `HEAD` and the packed refs (TDD §8.2). Each file in `refs/` counts too
/// ([`GIT_REFS_DIR`]).
const GIT_STATUS_FILES: &[&str] = &["index", "HEAD", "packed-refs"];

/// The folder of the refs in a git folder: a new commit, a branch switch
/// or a fetch changes a file in it (ahead and behind).
const GIT_REFS_DIR: &str = "refs";

/// Hex digits of the commit id of a detached `HEAD`: git's default
/// abbreviation (`core.abbrev`) in a small repository.
pub const GIT_SHORT_OID_LEN: usize = 7;

/// The badge of a file in the tree (issue #123 Q1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Badge {
    /// Changed content or file type.
    Modified,
    /// New in the index.
    Added,
    /// Deleted.
    Deleted,
    /// Renamed or copied.
    Renamed,
    /// Not tracked.
    Untracked,
    /// Merge conflict.
    Conflict,
}

impl Badge {
    /// The badge of a status entry: a conflict first, then the change in
    /// the work tree, then the change in the index (issue #123 Q2: what
    /// the user sees in the file now). `None` for an ignored entry.
    pub fn of(kind: &EntryKind) -> Option<Self> {
        let sides = |index: Change, worktree: Change| {
            Self::of_change(worktree).or_else(|| Self::of_change(index))
        };
        match kind {
            EntryKind::Unmerged { .. } => Some(Self::Conflict),
            EntryKind::Ordinary {
                index, worktree, ..
            }
            | EntryKind::Renamed {
                index, worktree, ..
            } => sides(*index, *worktree),
            EntryKind::Untracked => Some(Self::Untracked),
            EntryKind::Ignored => None,
        }
    }

    /// The badge of one side (index or work tree) of an entry. `None` for
    /// no change.
    pub fn of_change(change: Change) -> Option<Self> {
        match change {
            Change::Unmodified => None,
            Change::Modified | Change::TypeChanged => Some(Self::Modified),
            Change::Added => Some(Self::Added),
            Change::Deleted => Some(Self::Deleted),
            Change::Renamed | Change::Copied => Some(Self::Renamed),
        }
    }

    /// The letter at the right of the tree row.
    pub fn letter(self) -> &'static str {
        match self {
            Self::Modified => strings::GIT_BADGE_MODIFIED,
            Self::Added => strings::GIT_BADGE_ADDED,
            Self::Deleted => strings::GIT_BADGE_DELETED,
            Self::Renamed => strings::GIT_BADGE_RENAMED,
            Self::Untracked => strings::GIT_BADGE_UNTRACKED,
            Self::Conflict => strings::GIT_BADGE_CONFLICT,
        }
    }

    /// The theme color of the letter and of the file name.
    pub fn color(self) -> GitColor {
        match self {
            Self::Modified => GitColor::Modified,
            Self::Added => GitColor::Added,
            Self::Deleted => GitColor::Deleted,
            Self::Renamed => GitColor::Renamed,
            Self::Untracked => GitColor::Untracked,
            Self::Conflict => GitColor::Conflict,
        }
    }
}

/// The badges and folder dots of one repository, by full path.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RepoMarks {
    files: HashMap<PathBuf, Badge>,
    folders: HashSet<PathBuf>,
}

impl RepoMarks {
    /// The marks of `status` of the repository at `root`. Folders from the
    /// parent of each changed file up to `stop` (not `stop` itself) get a
    /// dot. A changed submodule is a folder: a dot, no badge. Entries at
    /// one of `nested` (the roots of nested repositories, which have their
    /// own status) are left out.
    pub fn new(root: &Path, status: &RepoStatus, stop: &Path, nested: &[PathBuf]) -> Self {
        let mut marks = Self::default();
        for entry in &status.entries {
            let Some(badge) = Badge::of(&entry.kind) else {
                continue;
            };
            let path = root.join(&entry.path);
            if nested.contains(&path) {
                continue;
            }
            let submodule = match &entry.kind {
                EntryKind::Ordinary { submodule, .. }
                | EntryKind::Renamed { submodule, .. }
                | EntryKind::Unmerged { submodule, .. } => submodule.is_some(),
                EntryKind::Untracked | EntryKind::Ignored => false,
            };
            let first_folder = if submodule {
                Some(path.as_path())
            } else {
                // The first entry of a path wins: git lists the tracked
                // entries before the untracked ones.
                marks.files.entry(path.clone()).or_insert(badge);
                path.parent()
            };
            let mut folder = first_folder;
            while let Some(current) = folder.filter(|f| *f != stop && f.starts_with(stop)) {
                // The folders above have their dot already.
                if !marks.folders.insert(current.to_path_buf()) {
                    break;
                }
                folder = current.parent();
            }
        }
        marks
    }

    /// The badge of the file at `path`.
    pub fn badge(&self, path: &Path) -> Option<Badge> {
        self.files.get(path).copied()
    }

    /// Whether a file below `folder` has changes.
    pub fn has_dot(&self, folder: &Path) -> bool {
        self.folders.contains(folder)
    }
}

/// A group of the Git panel (G-2, #124): the kind of change that a row
/// shows. The order of the variants is the order in the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GitGroup {
    /// Files with a merge conflict.
    Conflicts,
    /// Changes in the index, against `HEAD`.
    Staged,
    /// Changes in the work tree, against the index.
    Changes,
    /// Files that git does not track.
    Untracked,
}

impl GitGroup {
    /// All groups, in the order of the panel.
    pub const ALL: [GitGroup; 4] = [
        GitGroup::Conflicts,
        GitGroup::Staged,
        GitGroup::Changes,
        GitGroup::Untracked,
    ];

    /// The title of the group in the panel.
    pub fn title(self) -> &'static str {
        match self {
            Self::Conflicts => strings::GIT_GROUP_CONFLICTS,
            Self::Staged => strings::GIT_GROUP_STAGED,
            Self::Changes => strings::GIT_GROUP_CHANGES,
            Self::Untracked => strings::GIT_GROUP_UNTRACKED,
        }
    }
}

/// A file row of the Git panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelEntry {
    /// The path, relative to the repository root.
    pub path: PathBuf,
    /// The file name.
    pub name: SharedString,
    /// The folder path, relative to the repository root (empty at the
    /// root).
    pub folder: SharedString,
    /// The badge of the change of this group.
    pub badge: Badge,
    /// The old path of a staged rename: unstage needs both paths (G-12).
    pub from: Option<PathBuf>,
}

impl PanelEntry {
    fn new(path: &Path, badge: Badge) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
        let folder = path
            .parent()
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            path: path.to_path_buf(),
            name: name.into_owned().into(),
            folder: folder.into(),
            badge,
            from: None,
        }
    }

    /// The paths to give git for this row, relative to the root: the old
    /// path of a staged rename too.
    pub fn git_paths(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.path.as_path()).chain(self.from.as_deref())
    }
}

/// The changed files of one repository, in the groups of the Git panel
/// (#124). Made on the background executor with the marks, so the panel
/// only lists indexes on the UI thread (P-7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoGroups {
    /// The groups that have files, in [`GitGroup::ALL`] order. In each
    /// group the files are in the order of the status (path order).
    pub groups: Vec<(GitGroup, Vec<PanelEntry>)>,
    /// For each path (relative to the root), its rows: the index of the
    /// group in `groups` and of the file in that group. Made with the
    /// groups, so the Git menu finds a file's rows on each frame (#156
    /// smoke 10.8).
    index: HashMap<PathBuf, Vec<(usize, usize)>>,
}

impl RepoGroups {
    /// The groups of `status` of the repository at `root`. A file with
    /// changes in the index and in the work tree is in both groups (as in
    /// `git status`). Entries at one of `nested` (the roots of nested
    /// repositories, which have their own section) are left out.
    pub fn new(root: &Path, status: &RepoStatus, nested: &[PathBuf]) -> Self {
        let mut by_group: BTreeMap<GitGroup, Vec<PanelEntry>> = BTreeMap::new();
        for entry in &status.entries {
            if nested.contains(&root.join(&entry.path)) {
                continue;
            }
            let mut add = |group: GitGroup, badge: Badge| {
                let mut row = PanelEntry::new(&entry.path, badge);
                if let (
                    GitGroup::Staged,
                    EntryKind::Renamed {
                        index: Change::Renamed,
                        from,
                        ..
                    },
                ) = (group, &entry.kind)
                {
                    row.from = Some(from.clone());
                }
                by_group.entry(group).or_default().push(row);
            };
            match &entry.kind {
                EntryKind::Unmerged { .. } => add(GitGroup::Conflicts, Badge::Conflict),
                EntryKind::Ordinary {
                    index, worktree, ..
                }
                | EntryKind::Renamed {
                    index, worktree, ..
                } => {
                    if let Some(badge) = Badge::of_change(*index) {
                        add(GitGroup::Staged, badge);
                    }
                    if let Some(badge) = Badge::of_change(*worktree) {
                        add(GitGroup::Changes, badge);
                    }
                }
                EntryKind::Untracked => add(GitGroup::Untracked, Badge::Untracked),
                EntryKind::Ignored => {}
            }
        }
        let groups: Vec<(GitGroup, Vec<PanelEntry>)> = by_group.into_iter().collect();
        let mut index: HashMap<PathBuf, Vec<(usize, usize)>> = HashMap::new();
        for (group_ix, (_, files)) in groups.iter().enumerate() {
            for (file_ix, file) in files.iter().enumerate() {
                index
                    .entry(file.path.clone())
                    .or_default()
                    .push((group_ix, file_ix));
            }
        }
        Self { groups, index }
    }

    /// Whether no group has a file.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The files of `group` (none if the group has no files).
    pub fn files(&self, group: GitGroup) -> &[PanelEntry] {
        self.groups
            .iter()
            .find(|(g, _)| *g == group)
            .map_or(&[], |(_, files)| files.as_slice())
    }

    /// The groups that have the file at `path` (relative to the root),
    /// with its row in each, in group order. A map lookup: cheap enough
    /// for each frame.
    pub fn rows_of<'a>(
        &'a self,
        path: &Path,
    ) -> impl Iterator<Item = (GitGroup, &'a PanelEntry)> + 'a {
        self.index
            .get(path)
            .into_iter()
            .flatten()
            .filter_map(|&(group_ix, file_ix)| {
                let (group, files) = self.groups.get(group_ix)?;
                Some((*group, files.get(file_ix)?))
            })
    }
}

/// A repository as the Git panel shows it.
#[derive(Clone, Debug)]
pub struct PanelRepo {
    /// The repository.
    pub id: RepoId,
    /// The branch name, or the short commit id of a detached `HEAD`.
    /// `None` until the first status arrives.
    pub branch: Option<SharedString>,
    /// The changed files. `None` until the first status arrives, and
    /// after a status that failed.
    pub groups: Option<Arc<RepoGroups>>,
    /// The last status failed: there is no status to wait for.
    pub failed: bool,
    /// `HEAD` is a commit: there is a commit to amend (#149). `false`
    /// before the first commit and until the first status arrives.
    pub has_head: bool,
    /// The files (relative to the root) with a write that the window
    /// asked for, until the status after it shows them (#148 OQ-1): the
    /// panel dims their rows.
    pub pending: Arc<HashSet<PathBuf>>,
    /// A merge or rebase in progress (#151 OQ-2): the panel shows a bar
    /// with Abort.
    pub operation: Option<RepoOperation>,
    /// The fetch, pull or push that runs (#151): the section title shows a
    /// spinner in place of its buttons.
    pub remote: Option<RemoteProgress>,
}

/// Why git features are off: the app found no usable git (TDD §10.2). The
/// Git panel shows it (#121 Q3). Not set while the app looks for git, or
/// when it found one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitOff(pub SharedString);

impl Global for GitOff {}

/// Events of the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStoreEvent {
    /// The set of repositories changed: the window watches their git
    /// folders ([`GitStore::outside_git_dirs`]).
    ReposChanged,
    /// The index, `HEAD` or a ref of the repository may have changed (a
    /// watch event in its git folder, a rescan, or window focus). The
    /// status can stay equal (a file that stays `MM` after `git add -p`),
    /// so the gutter reads its base again on this event (G-4, #138).
    BaseChanged(RepoId),
}

/// The files of a write, which show as pending until a status that
/// started after the write ended (#148 OQ-1).
struct PendingWrite {
    /// The number of the write ([`GitStore::write_files`]).
    write: u64,
    /// The files, relative to the repository root.
    paths: Vec<PathBuf>,
    /// Set when the write ends: the first status job with this number or
    /// a higher one ends the pending state.
    until_job: Option<usize>,
}

/// A new status of a repository, made on the background executor.
struct StatusUpdate {
    status: Arc<RepoStatus>,
    marks: Arc<RepoMarks>,
    groups: Arc<RepoGroups>,
    nested: Arc<Vec<PathBuf>>,
}

/// A repository of the window.
struct Repo {
    info: RepoInfo,
    /// The repository of the workspace folder, or one below it.
    in_workspace: bool,
    /// The repository of an open file outside the workspace.
    outside: bool,
    status: Option<Arc<RepoStatus>>,
    /// The last status job failed (for example a corrupt index): the
    /// repository has no status, but its state is known.
    failed: bool,
    marks: Arc<RepoMarks>,
    /// The changed files in the groups of the Git panel.
    groups: Arc<RepoGroups>,
    /// The nested repository roots that `marks` left out.
    nested: Arc<Vec<PathBuf>>,
    job: Option<Task<()>>,
    /// A trigger came while the job ran: run once more when it ends.
    dirty: bool,
    /// The ignore rules of the work tree (#132). `None` while they are
    /// read: then no event is skipped.
    ignore: Option<Arc<RepoIgnore>>,
    /// Reads `ignore`. A new read drops (stops) the old one.
    ignore_task: Option<Task<()>>,
    /// The number of the running status job ([`GitStore::jobs_started`]
    /// when it started).
    job_number: usize,
}

/// The writes of one repository that the window asked for and that have
/// not ended. Kept apart from [`Repo`]: a write that the user asked for
/// runs to its end also when its repository leaves the window meanwhile
/// (#154 review).
struct WriteLine {
    /// The last write asked for. The next write waits for it, so the
    /// writes run in the order they were asked for.
    tail: Task<()>,
    /// Writes asked for that have not ended.
    pending: usize,
}

impl Repo {
    fn new(info: RepoInfo) -> Self {
        Self {
            info,
            in_workspace: false,
            outside: false,
            status: None,
            failed: false,
            marks: Arc::default(),
            groups: Arc::default(),
            nested: Arc::default(),
            job: None,
            dirty: false,
            ignore: None,
            ignore_task: None,
            job_number: 0,
        }
    }

    /// Whether the ignore rules ignore `path` (a folder if `is_dir`). No
    /// rules yet: not ignored.
    fn ignores(&self, path: &Path, is_dir: bool) -> bool {
        self.ignore
            .as_ref()
            .is_some_and(|ignore| ignore.is_ignored(path, is_dir))
    }
}

/// The git state of one window (TDD §9.4).
pub struct GitStore {
    workspace_root: Option<PathBuf>,
    repos: BTreeMap<RepoId, Repo>,
    /// The folder of each open file outside the workspace, with the
    /// repository that holds it (`None`: no repository, or not known yet).
    outside_folders: HashMap<PathBuf, Option<RepoId>>,
    discover_task: Option<Task<()>>,
    outside_task: Option<Task<()>>,
    /// The number of the last outside discovery. Only the last one clears
    /// `outside_task`: that field holds the last task (#135).
    outside_generation: u64,
    /// Status jobs started, for tests (P-8: none when nothing changes).
    jobs_started: usize,
    /// The writes that have not ended, by repository. A line goes when its
    /// last write ends.
    writes: HashMap<RepoId, WriteLine>,
    /// The files of writes whose new status has not come yet, by
    /// repository.
    pending: HashMap<RepoId, Vec<PendingWrite>>,
    /// The number of the last write of [`GitStore::write_files`].
    last_write: u64,
    /// The fetch, pull or push that runs, by repository (#151).
    remote: RemoteOps,
    _git: gpui::Subscription,
}

impl EventEmitter<GitStoreEvent> for GitStore {}

impl GitStore {
    /// A store with no workspace and no repositories. When the app sets or
    /// changes the [`Git`] global, the store finds its repositories again.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let git = cx.observe_global::<Git>(|this, cx| this.backend_changed(cx));
        Self {
            workspace_root: None,
            repos: BTreeMap::new(),
            outside_folders: HashMap::new(),
            discover_task: None,
            outside_task: None,
            outside_generation: 0,
            jobs_started: 0,
            writes: HashMap::new(),
            pending: HashMap::new(),
            last_write: 0,
            remote: RemoteOps::default(),
            _git: git,
        }
    }

    /// The workspace folder (canonical) of the window: find its
    /// repositories.
    pub fn set_workspace(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.workspace_root = Some(root);
        self.discover_workspace(false, cx);
    }

    /// The open files outside the workspace: track their repositories.
    pub fn set_outside_files(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let folders: HashSet<PathBuf> = files
            .iter()
            .filter_map(|file| file.parent().map(Path::to_path_buf))
            .collect();
        self.set_outside_folders(folders, cx);
    }

    fn set_outside_folders(&mut self, folders: HashSet<PathBuf>, cx: &mut Context<Self>) {
        let old_len = self.outside_folders.len();
        self.outside_folders
            .retain(|folder, _| folders.contains(folder));
        let new: Vec<PathBuf> = folders
            .into_iter()
            .filter(|folder| !self.outside_folders.contains_key(folder))
            .collect();
        if new.is_empty() {
            if self.outside_folders.len() != old_len {
                self.update_outside_repos(cx);
            }
            return;
        }
        for folder in &new {
            self.outside_folders.insert(folder.clone(), None);
        }
        self.discover_outside(new, cx);
    }

    /// Run the status of every repository again (window focus).
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<RepoId> = self.repos.keys().cloned().collect();
        for id in ids {
            cx.emit(GitStoreEvent::BaseChanged(id.clone()));
            self.refresh(&id, cx);
        }
    }

    /// Run the status of the repository of `path` again (a save).
    pub fn refresh_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(id) = self.repo_of(path).map(|repo| repo.info.id.clone()) {
            self.refresh(&id, cx);
        }
    }

    /// Run the write `op` on the repository `id` (stage, commit, …) on the
    /// background executor, after the writes that the window asked for
    /// before it. When it ends, the status of the repository (and of its
    /// submodule parents) runs again, and [`GitStoreEvent::BaseChanged`]
    /// tells the gutter that the index or `HEAD` can be new (TDD §9.4).
    /// Each write ends with the info log line `git write done ms=… ui_us=…
    /// ok=…`, the P-7 check for writes in the app (#153).
    ///
    /// `None` when git is off or `id` is not a repository of the window. A
    /// write runs to its end also when its repository leaves the window
    /// meanwhile; the task gives [`GitError::Cancelled`] only when the
    /// window (the store) closes before the write ran.
    pub fn write<T: Send + 'static>(
        &mut self,
        id: &RepoId,
        op: impl FnOnce(&dyn GitBackend) -> Result<T, GitError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<T, GitError>>> {
        self.queue_write(id, None, op, cx)
    }

    /// [`GitStore::write`] for a write that changes the files `paths`
    /// (relative to the root of `id`): stage, unstage, discard (#148). The
    /// files are pending ([`PanelRepo::pending`]) from now until the first
    /// status that starts after the write ends (OQ-1).
    pub fn write_files<T: Send + 'static>(
        &mut self,
        id: &RepoId,
        paths: Vec<PathBuf>,
        op: impl FnOnce(&dyn GitBackend) -> Result<T, GitError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<T, GitError>>> {
        if Git::get(cx).is_none() || !self.repos.contains_key(id) {
            return None;
        }
        self.last_write += 1;
        let write = self.last_write;
        self.pending
            .entry(id.clone())
            .or_default()
            .push(PendingWrite {
                write,
                paths,
                until_job: None,
            });
        cx.notify();
        self.queue_write(id, Some(write), op, cx)
    }

    fn queue_write<T: Send + 'static>(
        &mut self,
        id: &RepoId,
        write: Option<u64>,
        op: impl FnOnce(&dyn GitBackend) -> Result<T, GitError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<T, GitError>>> {
        let backend = Git::get(cx)?;
        if !self.repos.contains_key(id) {
            return None;
        }
        let parents = self.submodule_parents(id);
        let (sender, receiver) = oneshot::channel();
        let line = self.writes.remove(id);
        let pending = line.as_ref().map_or(0, |line| line.pending) + 1;
        let previous = line.map(|line| line.tail);
        let tail = cx.spawn({
            let id = id.clone();
            async move |this, cx| {
                if let Some(previous) = previous {
                    previous.await;
                }
                let (result, background) = cx
                    .background_spawn(async move {
                        let started = Instant::now();
                        let result = op(backend.as_ref());
                        (result, started.elapsed())
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let started = Instant::now();
                    this.write_done(&id, write, parents, cx);
                    // P-7 for writes (#153, TDD §9.4): `ms` is git on the
                    // background executor, `ui_us` the update on the UI
                    // thread. The status after the write logs its own line.
                    let ms = background.as_millis();
                    let ui_us = started.elapsed().as_micros();
                    let ok = result.is_ok();
                    tracing::info!(ms, ui_us, ok, "git write done");
                });
                // The caller can have dropped its task: no one waits.
                let _ = sender.send(result);
            }
        });
        self.writes.insert(id.clone(), WriteLine { tail, pending });
        Some(cx.background_spawn(async move { receiver.await.unwrap_or(Err(GitError::Cancelled)) }))
    }

    /// Run the fetch, pull or push `kind` on the repository `id` (G-17,
    /// #151), in its write queue as [`GitStore::write`] does: when it ends,
    /// the status runs again (ahead and behind). Its progress
    /// ([`GitStore::remote_progress`]) changes as git writes its lines, on
    /// the UI thread; [`GitStore::cancel_remote`] stops it.
    ///
    /// `None` when git is off, `id` is not a repository of the window, or a
    /// remote command of `id` runs already (one at a time).
    pub fn start_remote(
        &mut self,
        id: &RepoId,
        kind: RemoteKind,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<(), GitError>>> {
        if Git::get(cx).is_none() || !self.repos.contains_key(id) {
            return None;
        }
        let cancel = self.remote.start(id, kind)?;
        let (sender, receiver) = mpsc::unbounded::<sprig_git::GitProgress>();
        let op = {
            let repo = id.clone();
            move |git: &dyn GitBackend| {
                // The receiver is gone only when the window is.
                kind.run(
                    git,
                    &repo,
                    &mut |line| {
                        let _ = sender.unbounded_send(line);
                    },
                    &cancel,
                )
            }
        };
        let Some(write) = self.write(id, op, cx) else {
            self.remote.end(id);
            return None;
        };
        cx.notify();
        let (done, result) = oneshot::channel();
        let id = id.clone();
        // Detached: it holds the store weakly, and it ends when the
        // command does (the sender goes with the op).
        cx.spawn(async move |this, cx| {
            let mut receiver = receiver;
            while let Ok(line) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.remote.progress(&id, &line) {
                        cx.notify();
                    }
                });
            }
            let ended = write.await;
            let _ = this.update(cx, |this, cx| {
                this.remote.end(&id);
                cx.notify();
            });
            let _ = done.send(ended);
        })
        .detach();
        Some(cx.background_spawn(async move { result.await.unwrap_or(Err(GitError::Cancelled)) }))
    }

    /// The fetch, pull or push of `id` that runs, if any (#151).
    pub fn remote_progress(&self, id: &RepoId) -> Option<RemoteProgress> {
        self.remote.get(id)
    }

    /// Stop the fetch, pull or push of `id` (#151). git stops soon; its
    /// task then gives [`GitError::Cancelled`], unless it had ended.
    pub fn cancel_remote(&mut self, id: &RepoId, cx: &mut Context<Self>) {
        if self.remote.cancel(id) {
            cx.notify();
        }
    }

    /// The merge or rebase in progress of `id`, from its last status.
    pub fn operation(&self, id: &RepoId) -> Option<RepoOperation> {
        self.repos.get(id)?.status.as_ref()?.operation
    }

    /// Whether writes of `id` were asked for and have not ended.
    pub fn is_writing(&self, id: &RepoId) -> bool {
        self.writes.contains_key(id)
    }

    /// The pending files of `id` ([`GitStore::write_files`]).
    pub fn pending_files(&self, id: &RepoId) -> HashSet<PathBuf> {
        self.pending
            .get(id)
            .into_iter()
            .flatten()
            .flat_map(|write| write.paths.iter().cloned())
            .collect()
    }

    /// Whether a write that is pending has the file at `path` (relative to
    /// the root of `id`). Allocates nothing: the Git menu asks on each
    /// frame.
    pub fn is_pending(&self, id: &RepoId, path: &Path) -> bool {
        self.pending.get(id).is_some_and(|writes| {
            writes
                .iter()
                .any(|write| write.paths.iter().any(|p| p == path))
        })
    }

    /// The changed files of `id` in the groups of the Git panel. `None`
    /// until its first status, and after a status that failed.
    pub fn groups(&self, id: &RepoId) -> Option<Arc<RepoGroups>> {
        let repo = self.repos.get(id)?;
        repo.status.as_ref().map(|_| repo.groups.clone())
    }

    /// The repository of the file at `path` (a full path), and the path
    /// relative to its root.
    pub fn repo_path(&self, path: &Path) -> Option<(RepoId, PathBuf)> {
        let repo = self.repo_of(path)?;
        let relative = path.strip_prefix(repo.info.id.root()).ok()?;
        Some((repo.info.id.clone(), relative.to_path_buf()))
    }

    /// A write of `id` ended (also with an error: git can have changed
    /// something before it failed). The parents that have `id` as a
    /// submodule were found when the write was asked for, so they refresh
    /// also when `id` left the window meanwhile (#154 review).
    fn write_done(
        &mut self,
        id: &RepoId,
        write: Option<u64>,
        parents: Vec<RepoId>,
        cx: &mut Context<Self>,
    ) {
        // The status that shows the result starts after now: the next job
        // number or a higher one.
        let next_job = self.jobs_started + 1;
        if let Some(pending) = write
            .zip(self.pending.get_mut(id))
            .and_then(|(write, list)| list.iter_mut().find(|p| p.write == write))
        {
            pending.until_job = Some(next_job);
        }
        if let Some(line) = self.writes.get_mut(id) {
            line.pending -= 1;
            if line.pending == 0
                && let Some(line) = self.writes.remove(id)
            {
                // The tail is this write's own task, which is ending: detach
                // it (a drop would cancel it), so the map holds only lines
                // with writes.
                line.tail.detach();
            }
        }
        let mut ids = parents;
        ids.insert(0, id.clone());
        // `refresh` skips a repository that is not in the window.
        for id in ids {
            cx.emit(GitStoreEvent::BaseChanged(id.clone()));
            self.refresh(&id, cx);
        }
        cx.notify();
    }

    /// A batch of the watcher: run the status of each repository that it
    /// can change, and find the repositories again if a `.git` came or
    /// went (TDD §8.2).
    pub fn apply_batch(&mut self, batch: &[FsEvent], cx: &mut Context<Self>) {
        let mut refresh: HashSet<RepoId> = HashSet::new();
        // Repositories whose index, `HEAD` or refs may have changed.
        let mut bases: HashSet<RepoId> = HashSet::new();
        // Repositories whose ignore rules may have changed (#132).
        let mut rules: HashSet<RepoId> = HashSet::new();
        let mut rediscover = false;
        for event in batch {
            if let FsEvent::Rescan(folder) = event {
                // A folder that the rules ignore as a whole changes no
                // status (#132).
                let ids: Vec<RepoId> = self
                    .repos
                    .values()
                    .filter(|repo| {
                        let root = repo.info.id.root();
                        root.starts_with(folder)
                            || (folder.starts_with(root) && !repo.ignores(folder, true))
                    })
                    .map(|repo| repo.info.id.clone())
                    .collect();
                // The rescan can hide a change of a `.gitignore` file.
                rules.extend(ids.iter().cloned());
                bases.extend(ids.iter().cloned());
                refresh.extend(ids);
                rediscover |= self.in_workspace(folder);
                continue;
            }
            for path in event.paths() {
                if let Some(id) = self.git_dir_change(path) {
                    bases.insert(id.clone());
                    refresh.insert(id);
                    continue;
                }
                if let Some(id) = self.exclude_change(path) {
                    rules.insert(id.clone());
                    refresh.insert(id);
                    continue;
                }
                let is_git_item = path.file_name().is_some_and(|name| name == GIT_DIR_NAME);
                if is_git_item && !matches!(event, FsEvent::Modified(_)) {
                    rediscover |= self.in_workspace(path);
                }
                // A folder that holds a repository was removed or moved:
                // the watcher can report only that folder, not its `.git`
                // (#135).
                if self.holds_repo(event, path) {
                    rediscover |= self.in_workspace(path);
                }
                if path.iter().any(|name| name == GIT_DIR_NAME) {
                    // Other files of a git folder (`index.lock`, logs).
                    continue;
                }
                // An event in an ignored folder changes no status (#132).
                // The watcher does not say whether a path is a folder, so
                // a rule for folders only (`target/`) matches the paths
                // below the folder, not the folder itself.
                let Some(repo) = self.repo_of(path) else {
                    continue;
                };
                // git reads the `.gitignore` of each folder that is not
                // ignored, also when a rule matches its name: check its
                // folder, not the file (review of #132).
                let gitignore = is_gitignore(path);
                let ignored = match path.parent() {
                    Some(folder) if gitignore => repo.ignores(folder, true),
                    _ => repo.ignores(path, false),
                };
                if ignored {
                    continue;
                }
                let id = repo.info.id.clone();
                if gitignore {
                    rules.insert(id.clone());
                }
                refresh.insert(id);
            }
        }
        if rediscover {
            self.discover_workspace(true, cx);
        }
        for id in rules {
            self.load_ignore(&id, cx);
        }
        // A change in a submodule changes the status of its parents too.
        let parents: Vec<RepoId> = refresh
            .iter()
            .flat_map(|id| self.submodule_parents(id))
            .collect();
        refresh.extend(parents);
        for id in bases {
            cx.emit(GitStoreEvent::BaseChanged(id));
        }
        for id in refresh {
            self.refresh(&id, cx);
        }
    }

    /// Whether `event` removed or moved away the folder at `path` (its old
    /// path), and a repository root is at or below it.
    fn holds_repo(&self, event: &FsEvent, path: &Path) -> bool {
        let gone = match event {
            FsEvent::Removed(_) => true,
            FsEvent::Renamed { from, .. } => from == path,
            _ => false,
        };
        gone && self.repos.keys().any(|id| id.root().starts_with(path))
    }

    /// The repositories of the window, by root.
    pub fn repos(&self) -> Vec<RepoId> {
        self.repos.keys().cloned().collect()
    }

    /// The repositories for the Git panel: the ones of the workspace
    /// first, then the ones of open files outside it; each part by root.
    pub fn panel_repos(&self) -> Vec<PanelRepo> {
        let mut repos: Vec<&Repo> = self.repos.values().collect();
        repos.sort_by_key(|repo| !repo.in_workspace);
        repos
            .into_iter()
            .map(|repo| PanelRepo {
                id: repo.info.id.clone(),
                branch: repo
                    .status
                    .as_ref()
                    .map(|status| branch_name_text(&status.branch).into()),
                groups: repo.status.as_ref().map(|_| repo.groups.clone()),
                failed: repo.failed,
                has_head: repo
                    .status
                    .as_ref()
                    .is_some_and(|status| status.branch.oid.is_some()),
                pending: Arc::new(self.pending_files(&repo.info.id)),
                operation: repo.status.as_ref().and_then(|status| status.operation),
                remote: self.remote.get(&repo.info.id),
            })
            .collect()
    }

    /// Whether the store looks for the repositories of the workspace now.
    pub fn is_discovering(&self) -> bool {
        self.discover_task.is_some()
    }

    /// The git folders of the repositories that are not below the
    /// workspace folder: the window watches them, so that a commit or a
    /// branch switch refreshes (for example a workspace that is a folder
    /// inside a repository).
    pub fn outside_git_dirs(&self) -> HashSet<PathBuf> {
        self.repos
            .values()
            .map(|repo| &repo.info.git_dir)
            .filter(|dir| !self.in_workspace(dir))
            .cloned()
            .collect()
    }

    /// How many status jobs started (tests).
    pub fn jobs_started(&self) -> usize {
        self.jobs_started
    }

    /// Whether a status job or a discovery runs now (tests).
    pub fn is_busy(&self) -> bool {
        self.discover_task.is_some()
            || self.outside_task.is_some()
            || self
                .repos
                .values()
                .any(|repo| repo.job.is_some() || repo.ignore_task.is_some())
    }

    /// The badge of the file at `path` (a full path).
    pub fn badge(&self, path: &Path) -> Option<Badge> {
        self.repos.values().find_map(|repo| repo.marks.badge(path))
    }

    /// Whether a file below the folder at `path` has changes.
    pub fn has_dot(&self, path: &Path) -> bool {
        self.repos.values().any(|repo| repo.marks.has_dot(path))
    }

    /// The branch of the repository of `path`, or of the workspace
    /// repository if `path` is `None` (an untitled document, no tab). A
    /// file in no repository has no branch: the workspace branch would say
    /// that it is in that repository (#135).
    pub fn branch(&self, path: Option<&Path>) -> Option<&BranchStatus> {
        self.branch_repo(path).map(|(_, branch)| branch)
    }

    /// [`GitStore::branch`] with the repository: the target of the branch
    /// picker (#150).
    pub fn branch_repo(&self, path: Option<&Path>) -> Option<(&RepoId, &BranchStatus)> {
        let repo = match path {
            Some(path) => self.repo_of(path),
            None => self.workspace_repo(),
        }?;
        repo.status
            .as_ref()
            .map(|status| (&repo.info.id, &status.branch))
    }

    /// The repository of the file at `path` and its last status, for the
    /// gutter marks (G-4). `None` when no repository holds the file, or
    /// when its status is not known yet (or failed). A new status of the
    /// repository is a new `Arc`; an equal status keeps the old one (P-8).
    pub fn file_status(&self, path: &Path) -> Option<(RepoId, Arc<RepoStatus>)> {
        let repo = self.repo_of(path)?;
        Some((repo.info.id.clone(), repo.status.clone()?))
    }

    /// The repository that holds the workspace folder.
    fn workspace_repo(&self) -> Option<&Repo> {
        self.repo_of(self.workspace_root.as_deref()?)
    }

    /// The repository of `path`. A file outside the workspace is found by
    /// the folder that its tab has: that path can have a symlink, and git
    /// gives the real path of the root (#135). Else the repository with the
    /// deepest root that holds `path`.
    fn repo_of(&self, path: &Path) -> Option<&Repo> {
        let outside = path
            .parent()
            .and_then(|folder| self.outside_folders.get(folder))
            .and_then(|id| self.repos.get(id.as_ref()?));
        outside.or_else(|| self.deepest_repo_of(path))
    }

    /// The repository with the deepest root that holds `path`.
    fn deepest_repo_of(&self, path: &Path) -> Option<&Repo> {
        self.repos
            .values()
            .filter(|repo| path.starts_with(repo.info.id.root()))
            .max_by_key(|repo| repo.info.id.root().components().count())
    }

    /// The repositories that have `id` as a submodule, also through a
    /// submodule in a submodule. git keeps the git folder of a submodule in
    /// the git folder of its parent (`.git/modules/<name>`), and the status
    /// of the parent lists a changed submodule (#135).
    fn submodule_parents(&self, id: &RepoId) -> Vec<RepoId> {
        let Some(repo) = self.repos.get(id) else {
            return Vec::new();
        };
        self.repos
            .values()
            .filter(|parent| {
                parent.info.id != *id
                    && id.root().starts_with(parent.info.id.root())
                    && repo.info.git_dir.starts_with(&parent.info.git_dir)
            })
            .map(|parent| parent.info.id.clone())
            .collect()
    }

    fn in_workspace(&self, path: &Path) -> bool {
        self.workspace_root
            .as_deref()
            .is_some_and(|root| path.starts_with(root))
    }

    /// The repository whose status a change of `path` in its git folder
    /// can change: the index, `HEAD`, the packed refs or a ref.
    fn git_dir_change(&self, path: &Path) -> Option<RepoId> {
        self.repos
            .values()
            .filter_map(|repo| Some((repo, path.strip_prefix(&repo.info.git_dir).ok()?)))
            // A submodule's git folder is inside the git folder of its
            // parent: the deepest git folder is the one.
            .max_by_key(|(repo, _)| repo.info.git_dir.components().count())
            .filter(|(_, relative)| {
                let mut names = relative.iter();
                match names.next() {
                    Some(first) if first == GIT_REFS_DIR => true,
                    Some(first) => {
                        names.next().is_none() && GIT_STATUS_FILES.iter().any(|f| first == *f)
                    }
                    None => false,
                }
            })
            .map(|(repo, _)| repo.info.id.clone())
    }

    /// The repository whose `info/exclude` file is at `path` (#132).
    fn exclude_change(&self, path: &Path) -> Option<RepoId> {
        self.repos
            .values()
            .find(|repo| {
                path.strip_prefix(&repo.info.git_dir).is_ok_and(|relative| {
                    relative.iter().eq(GIT_INFO_EXCLUDE.iter().map(OsStr::new))
                })
            })
            .map(|repo| repo.info.id.clone())
    }

    /// Read the ignore rules of the repository `id` (one of the workspace:
    /// only those get work tree events) on the background executor. Until
    /// they are read, no event is skipped.
    fn load_ignore(&mut self, id: &RepoId, cx: &mut Context<Self>) {
        let Some(repo) = self.repos.get_mut(id).filter(|repo| repo.in_workspace) else {
            return;
        };
        repo.ignore = None;
        let root = id.root().to_path_buf();
        let git_dir = repo.info.git_dir.clone();
        let loaded = cx.background_spawn(async move { RepoIgnore::load(&root, &git_dir) });
        let id = id.clone();
        repo.ignore_task = Some(cx.spawn(async move |this, cx| {
            let loaded = loaded.await;
            let _ = this.update(cx, |this, _| {
                if let Some(repo) = this.repos.get_mut(&id) {
                    repo.ignore = Some(Arc::new(loaded));
                    repo.ignore_task = None;
                }
            });
        }));
    }

    fn backend_changed(&mut self, cx: &mut Context<Self>) {
        // Another git, or none: all repositories are found again. A
        // discovery that runs now used the old git; with no git, nothing
        // replaces it, so stop it here (#135).
        self.discover_task = None;
        for repo in self.repos.values_mut() {
            repo.job = None;
            repo.dirty = false;
        }
        self.repos.clear();
        self.pending.clear();
        let folders: HashSet<PathBuf> = self.outside_folders.drain().map(|(f, _)| f).collect();
        self.outside_task = None;
        cx.emit(GitStoreEvent::ReposChanged);
        cx.notify();
        self.discover_workspace(false, cx);
        self.set_outside_folders(folders, cx);
    }

    /// Find the repository of the workspace and the ones below it, on the
    /// background executor. `again`: forget the cached results first.
    fn discover_workspace(&mut self, again: bool, cx: &mut Context<Self>) {
        let (Some(backend), Some(root)) = (Git::get(cx), self.workspace_root.clone()) else {
            return;
        };
        let found = cx.background_spawn(async move {
            if again {
                backend.clear_discovered();
            }
            let mut found: Vec<RepoInfo> = Vec::new();
            let folders = std::iter::once(root.clone()).chain(find_repo_roots(&root));
            for folder in folders {
                match backend.discover(&folder) {
                    Ok(Some(info)) if !found.iter().any(|f| f.id == info.id) => found.push(info),
                    Ok(_) => {}
                    Err(err) => log_error(&folder, &err),
                }
            }
            found
        });
        self.discover_task = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.discover_task = None;
                this.set_workspace_repos(found, cx);
                // The Git panel shows "No git repository" only when the
                // search ends, also when it found nothing (#137 review).
                cx.notify();
            });
        }));
    }

    fn set_workspace_repos(&mut self, found: Vec<RepoInfo>, cx: &mut Context<Self>) {
        let ids: HashSet<&RepoId> = found.iter().map(|info| &info.id).collect();
        for repo in self.repos.values_mut() {
            repo.in_workspace = ids.contains(&repo.info.id);
        }
        let mut new = Vec::new();
        for info in found {
            let id = info.id.clone();
            let repo = self.repos.entry(id.clone()).or_insert_with(|| {
                new.push(id);
                Repo::new(info)
            });
            repo.in_workspace = true;
        }
        self.repos_changed(new, cx);
        let unread: Vec<RepoId> = self
            .repos
            .values()
            .filter(|repo| repo.in_workspace && repo.ignore.is_none() && repo.ignore_task.is_none())
            .map(|repo| repo.info.id.clone())
            .collect();
        for id in unread {
            self.load_ignore(&id, cx);
        }
    }

    /// Find the repositories of the outside folders `folders`.
    fn discover_outside(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(backend) = Git::get(cx) else {
            return;
        };
        let found = cx.background_spawn(async move {
            folders
                .into_iter()
                .map(|folder| {
                    let info = backend
                        .discover(&folder)
                        .inspect_err(|err| log_error(&folder, err))
                        .ok()
                        .flatten();
                    (folder, info)
                })
                .collect::<Vec<_>>()
        });
        let previous = self.outside_task.take();
        self.outside_generation += 1;
        let generation = self.outside_generation;
        self.outside_task = Some(cx.spawn(async move |this, cx| {
            // Discoveries end in order.
            if let Some(previous) = previous {
                previous.await;
            }
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                // An earlier discovery must not drop a later one, which
                // awaits it (#135).
                if this.outside_generation == generation {
                    this.outside_task = None;
                }
                for (folder, info) in found {
                    // The tab may have closed meanwhile.
                    let Some(slot) = this.outside_folders.get_mut(&folder) else {
                        continue;
                    };
                    if let Some(info) = info {
                        *slot = Some(info.id.clone());
                        this.repos
                            .entry(info.id.clone())
                            .or_insert_with(|| Repo::new(info));
                    }
                }
                this.update_outside_repos(cx);
            });
        }));
    }

    /// Mark the repositories of the outside folders, and drop the ones that
    /// no open file and no workspace needs.
    fn update_outside_repos(&mut self, cx: &mut Context<Self>) {
        let needed: HashSet<&RepoId> = self.outside_folders.values().flatten().collect();
        let mut new = Vec::new();
        for repo in self.repos.values_mut() {
            let outside = needed.contains(&repo.info.id);
            if outside && !repo.outside && !repo.in_workspace && repo.status.is_none() {
                new.push(repo.info.id.clone());
            }
            repo.outside = outside;
        }
        self.repos_changed(new, cx);
    }

    /// Drop the repositories that nothing needs, and run the status of the
    /// `new` ones.
    fn repos_changed(&mut self, new: Vec<RepoId>, cx: &mut Context<Self>) {
        let before = self.repos.len();
        self.repos
            .retain(|_, repo| repo.in_workspace || repo.outside);
        let repos = &self.repos;
        self.pending.retain(|id, _| repos.contains_key(id));
        if self.repos.len() != before || !new.is_empty() {
            cx.emit(GitStoreEvent::ReposChanged);
            cx.notify();
        }
        for id in new {
            self.refresh(&id, cx);
        }
    }

    /// Run the status of `id`, or once more after the running job.
    fn refresh(&mut self, id: &RepoId, cx: &mut Context<Self>) {
        let Some(backend) = Git::get(cx) else {
            return;
        };
        let stop = match &self.workspace_root {
            Some(root) if id.root().starts_with(root) => root.clone(),
            _ => id.root().to_path_buf(),
        };
        let nested: Vec<PathBuf> = self
            .repos
            .keys()
            .filter(|other| *other != id && other.root().starts_with(id.root()))
            .map(|other| other.root().to_path_buf())
            .collect();
        let Some(repo) = self.repos.get_mut(id) else {
            return;
        };
        if repo.job.is_some() {
            repo.dirty = true;
            return;
        }
        self.jobs_started += 1;
        repo.job_number = self.jobs_started;
        // The smoke check of #132 counts these lines (`SPRIG_LOG`).
        tracing::debug!(root = %id.root().display(), "git status");
        let id = id.clone();
        let previous = repo.status.clone().zip(Some(repo.nested.clone()));
        let status = cx.background_spawn({
            let id = id.clone();
            async move {
                let started = Instant::now();
                let result = (|| {
                    let status = backend.status(&id)?;
                    // P-7, P-8: the compare (as long as the status list) and the
                    // marks run here, not on the UI thread.
                    if previous
                        .as_ref()
                        .is_some_and(|(old, old_nested)| **old == status && **old_nested == nested)
                    {
                        return Ok(None);
                    }
                    let marks = RepoMarks::new(id.root(), &status, &stop, &nested);
                    let groups = RepoGroups::new(id.root(), &status, &nested);
                    Ok::<_, GitError>(Some(StatusUpdate {
                        status: Arc::new(status),
                        marks: Arc::new(marks),
                        groups: Arc::new(groups),
                        nested: Arc::new(nested),
                    }))
                })();
                (result, started.elapsed())
            }
        });
        repo.job = Some(cx.spawn(async move |this, cx| {
            let (result, background) = status.await;
            let _ = this.update(cx, |this, cx| this.status_done(&id, result, background, cx));
        }));
    }

    /// A status job ended after `background` (git, the compare and the
    /// marks). The log line `git status done ms=` is the P-7 check in the
    /// app (TDD §9.4): `ms` is the background time, `ui_us` the time of
    /// this update on the UI thread.
    fn status_done(
        &mut self,
        id: &RepoId,
        result: Result<Option<StatusUpdate>, GitError>,
        background: Duration,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        let ok = result.is_ok();
        let entries = match &result {
            Ok(Some(update)) => Some(update.status.entries.len()),
            _ => None,
        };
        self.apply_status(id, result, cx);
        self.end_pending(id, cx);
        if ok {
            let ms = background.as_millis();
            let ui_us = started.elapsed().as_micros();
            // `entries` is empty when the status did not change (P-8).
            tracing::info!(ms, ui_us, entries, "git status done");
        }
        if let Some(repo) = self.repos.get_mut(id)
            && std::mem::take(&mut repo.dirty)
        {
            self.refresh(id, cx);
        }
    }

    /// A status job of `id` ended (also when it failed, or gave an equal
    /// status): the writes that ended before it started are not pending
    /// any more.
    fn end_pending(&mut self, id: &RepoId, cx: &mut Context<Self>) {
        let Some(job) = self.repos.get(id).map(|repo| repo.job_number) else {
            return;
        };
        let Some(list) = self.pending.get_mut(id) else {
            return;
        };
        let before = list.len();
        list.retain(|write| write.until_job.is_none_or(|until| until > job));
        if list.len() != before {
            if list.is_empty() {
                self.pending.remove(id);
            }
            cx.notify();
        }
    }

    fn apply_status(
        &mut self,
        id: &RepoId,
        result: Result<Option<StatusUpdate>, GitError>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repos.get_mut(id) else {
            return;
        };
        repo.job = None;
        match result {
            // P-8: an equal status draws nothing.
            Ok(None) => {}
            Ok(Some(update)) => {
                repo.failed = false;
                repo.status = Some(update.status);
                repo.marks = update.marks;
                repo.groups = update.groups;
                repo.nested = update.nested;
                cx.notify();
            }
            Err(err) => {
                log_error(id.root(), &err);
                let was_failed = std::mem::replace(&mut repo.failed, true);
                if repo.status.take().is_some() || !was_failed {
                    repo.marks = Arc::default();
                    repo.groups = Arc::default();
                    cx.notify();
                }
            }
        }
    }
}

/// Find git on the background executor (the login shell can take up to
/// 2 s, TDD §10.2) and set the [`Git`] global; find it again when the
/// `git.path` setting changes. With no usable git, git features are off
/// and the log has the reason (the Git panel shows it, #121 Q3).
pub fn init_system_git(cx: &mut App) {
    let setting = SettingsStore::global(cx).settings().git.path.clone();
    find_system_git(setting.clone(), cx);
    let mut last = setting;
    cx.observe_global::<SettingsStore>(move |cx| {
        let setting = SettingsStore::global(cx).settings().git.path.clone();
        if setting != last {
            last = setting.clone();
            find_system_git(setting, cx);
        }
    })
    .detach();
}

fn find_system_git(setting: Option<PathBuf>, cx: &mut App) {
    let found = cx.background_spawn(async move { find_git(&FindOptions::new(setting)) });
    cx.spawn(async move |cx| {
        let found = found.await;
        cx.update(|cx| match found {
            Ok(exe) => {
                tracing::info!(path = %exe.path.display(), version = %exe.version, "git");
                if cx.has_global::<GitOff>() {
                    cx.remove_global::<GitOff>();
                }
                cx.set_global(Git(Arc::new(CliGitBackend::new(exe))));
            }
            Err(reason) => {
                tracing::warn!("git features are off: {reason}");
                cx.set_global(GitOff(reason.to_string().into()));
                if cx.has_global::<Git>() {
                    cx.remove_global::<Git>();
                }
            }
        });
    })
    .detach();
}

fn log_error(path: &Path, err: &GitError) {
    tracing::warn!(path = %path.display(), "git: {err}");
}

/// The branch as the status bar shows it (G-3): the branch name, then
/// commits ahead and behind the upstream (only the ones that are not 0).
/// A detached `HEAD` shows its short commit id.
pub fn branch_status_text(branch: &BranchStatus) -> String {
    let mut text = branch_name_text(branch);
    let ahead_behind = branch
        .upstream
        .as_ref()
        .and_then(|upstream| upstream.ahead_behind);
    if let Some(counts) = ahead_behind {
        if counts.ahead > 0 {
            text.push(' ');
            text.push_str(&strings::git_ahead(counts.ahead));
        }
        if counts.behind > 0 {
            text.push(' ');
            text.push_str(&strings::git_behind(counts.behind));
        }
    }
    text
}

/// The branch name, or the short commit id of a detached `HEAD`.
pub fn branch_name_text(branch: &BranchStatus) -> String {
    match &branch.head {
        Head::Branch(name) => name.clone(),
        Head::Detached => branch.oid.as_deref().map_or_else(
            || strings::GIT_DETACHED.to_owned(),
            |oid| oid.chars().take(GIT_SHORT_OID_LEN).collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use sprig_git::{AheadBehind, Conflict, StatusEntry, SubmoduleState, Upstream};

    use super::*;

    fn entry(path: &str, kind: EntryKind) -> StatusEntry {
        StatusEntry {
            path: PathBuf::from(path),
            kind,
        }
    }

    fn ordinary(index: Change, worktree: Change) -> EntryKind {
        EntryKind::Ordinary {
            index,
            worktree,
            submodule: None,
        }
    }

    #[test]
    fn badge_puts_conflict_then_work_tree_then_index() {
        let conflict = EntryKind::Unmerged {
            conflict: Conflict::BothModified,
            submodule: None,
        };
        assert_eq!(Badge::of(&conflict), Some(Badge::Conflict));
        assert_eq!(
            Badge::of(&ordinary(Change::Added, Change::Modified)),
            Some(Badge::Modified)
        );
        assert_eq!(
            Badge::of(&ordinary(Change::Added, Change::Unmodified)),
            Some(Badge::Added)
        );
        assert_eq!(
            Badge::of(&ordinary(Change::Unmodified, Change::Deleted)),
            Some(Badge::Deleted)
        );
        assert_eq!(
            Badge::of(&ordinary(Change::TypeChanged, Change::Unmodified)),
            Some(Badge::Modified)
        );
        let renamed = EntryKind::Renamed {
            index: Change::Renamed,
            worktree: Change::Unmodified,
            from: PathBuf::from("old.md"),
            score: 100,
            submodule: None,
        };
        assert_eq!(Badge::of(&renamed), Some(Badge::Renamed));
        assert_eq!(Badge::of(&EntryKind::Untracked), Some(Badge::Untracked));
        assert_eq!(Badge::of(&EntryKind::Ignored), None);
    }

    #[test]
    fn marks_give_badges_and_dots_up_to_the_stop_folder() {
        let workspace = Path::new("/w");
        let root = Path::new("/w/repo");
        let status = RepoStatus {
            entries: vec![
                entry("docs/a/new.md", EntryKind::Untracked),
                entry("docs/b.md", ordinary(Change::Unmodified, Change::Modified)),
                entry("top.md", ordinary(Change::Added, Change::Unmodified)),
                entry(
                    "sub",
                    EntryKind::Ordinary {
                        index: Change::Unmodified,
                        worktree: Change::Modified,
                        submodule: Some(SubmoduleState {
                            commit_changed: true,
                            tracked_changes: false,
                            untracked_changes: false,
                        }),
                    },
                ),
                entry("nested", EntryKind::Untracked),
            ],
            ..RepoStatus::default()
        };
        let nested = [PathBuf::from("/w/repo/nested")];
        let marks = RepoMarks::new(root, &status, workspace, &nested);
        assert_eq!(
            marks.badge(Path::new("/w/repo/docs/a/new.md")),
            Some(Badge::Untracked)
        );
        assert_eq!(
            marks.badge(Path::new("/w/repo/docs/b.md")),
            Some(Badge::Modified)
        );
        assert_eq!(marks.badge(Path::new("/w/repo/top.md")), Some(Badge::Added));
        // A submodule is a folder: a dot, no badge.
        assert_eq!(marks.badge(Path::new("/w/repo/sub")), None);
        assert!(marks.has_dot(Path::new("/w/repo/sub")));
        // A nested repository has its own status.
        assert_eq!(marks.badge(Path::new("/w/repo/nested")), None);
        let mut folders: Vec<_> = marks.folders.iter().cloned().collect();
        folders.sort();
        assert_eq!(
            folders,
            ["/w/repo", "/w/repo/docs", "/w/repo/docs/a", "/w/repo/sub"].map(PathBuf::from)
        );
    }

    #[test]
    fn branch_texts() {
        let mut branch = BranchStatus {
            oid: Some("0123456789abcdef".into()),
            head: Head::Branch("main".into()),
            upstream: None,
        };
        assert_eq!(branch_status_text(&branch), "main");
        branch.upstream = Some(Upstream {
            name: "origin/main".into(),
            ahead_behind: Some(AheadBehind {
                ahead: 2,
                behind: 0,
            }),
        });
        assert_eq!(branch_status_text(&branch), "main ↑2");
        branch.upstream.as_mut().unwrap().ahead_behind = Some(AheadBehind {
            ahead: 1,
            behind: 3,
        });
        assert_eq!(branch_status_text(&branch), "main ↑1 ↓3");
        assert_eq!(branch_name_text(&branch), "main");
        branch.head = Head::Detached;
        assert_eq!(branch_status_text(&branch), "0123456 ↑1 ↓3");
        assert_eq!(branch_name_text(&branch), "0123456");
    }
}
