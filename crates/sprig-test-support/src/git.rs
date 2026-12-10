//! A fake [`GitBackend`] (TDD §10.1): repositories, status, blobs and
//! branches in memory, for UI tests. The write methods change the status
//! as git would in the usual cases, and record each call. The remote
//! methods send scripted progress and set a scripted status.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use sprig_git::{
    BlobRev, Branch, BranchKind, BranchStatus, CancelHandle, Change, EntryKind, GitBackend,
    GitError, GitProgress, Head, Refusal, RepoId, RepoInfo, RepoOperation, RepoStatus, StatusEntry,
};

/// The git folder of a fake repository, below its root.
const GIT_DIR: &str = ".git";

/// The branch of a new fake repository: a repository on a branch, as after
/// `git init` with the usual default branch name.
pub const FAKE_BRANCH: &str = "main";

/// The subcommand names in the errors of the fake.
const STATUS_COMMAND: &str = "status";
const BLOB_COMMAND: &str = "cat-file";
const COMMIT_COMMAND: &str = "commit";
const SWITCH_COMMAND: &str = "switch";
const BRANCH_COMMAND: &str = "branch";
const MERGE_COMMAND: &str = "merge";
const REBASE_COMMAND: &str = "rebase";

/// The exit status text of a git error that is not fatal.
const ERROR_EXIT_STATUS: &str = "exit status: 1";

/// A write call that the fake got, in [`FakeGitBackend::write_calls`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteCall {
    /// [`GitBackend::stage`].
    Stage {
        /// The repository.
        repo: RepoId,
        /// The paths.
        paths: Vec<PathBuf>,
    },
    /// [`GitBackend::unstage`].
    Unstage {
        /// The repository.
        repo: RepoId,
        /// The paths.
        paths: Vec<PathBuf>,
    },
    /// [`GitBackend::discard`].
    Discard {
        /// The repository.
        repo: RepoId,
        /// The paths.
        paths: Vec<PathBuf>,
    },
    /// [`GitBackend::commit`].
    Commit {
        /// The repository.
        repo: RepoId,
        /// The message.
        message: String,
        /// Amend the last commit.
        amend: bool,
    },
    /// [`GitBackend::create_branch`].
    CreateBranch {
        /// The repository.
        repo: RepoId,
        /// The branch name.
        name: String,
    },
    /// [`GitBackend::switch_branch`].
    SwitchBranch {
        /// The repository.
        repo: RepoId,
        /// The branch name.
        name: String,
        /// Local or remote-tracking.
        kind: BranchKind,
    },
    /// [`GitBackend::delete_branch`].
    DeleteBranch {
        /// The repository.
        repo: RepoId,
        /// The branch name.
        name: String,
        /// Delete also when not merged.
        force: bool,
    },
    /// [`GitBackend::fetch`].
    Fetch {
        /// The repository.
        repo: RepoId,
    },
    /// [`GitBackend::pull`].
    Pull {
        /// The repository.
        repo: RepoId,
    },
    /// [`GitBackend::push`].
    Push {
        /// The repository.
        repo: RepoId,
    },
    /// [`GitBackend::abort_merge`].
    AbortMerge {
        /// The repository.
        repo: RepoId,
    },
    /// [`GitBackend::abort_rebase`].
    AbortRebase {
        /// The repository.
        repo: RepoId,
    },
}

/// The exit status text of the fake errors: the status of a fatal git
/// error.
const FATAL_EXIT_STATUS: &str = "exit status: 128";

#[derive(Default)]
struct FakeRepo {
    status: RepoStatus,
    /// The git folder, if it is not `<root>/.git` (a submodule).
    git_dir: Option<PathBuf>,
    blobs: HashMap<(BlobRev, PathBuf), Vec<u8>>,
    /// The branches; [`GitBackend::create_branch`] and
    /// [`GitBackend::switch_branch`] add local ones.
    branches: Vec<Branch>,
    /// The message of the last commit.
    last_message: Option<String>,
    /// Commits made by [`GitBackend::commit`], for new commit ids.
    commits: u64,
    /// The progress that each remote call sends.
    remote_progress: Vec<GitProgress>,
    /// The status after the next remote call that does not fail.
    status_after_remote: Option<RepoStatus>,
}

#[derive(Default)]
struct State {
    repos: HashMap<RepoId, FakeRepo>,
    status_calls: usize,
    blob_calls: usize,
    /// When set, the next status call fails with this text.
    fail_next_status: Option<String>,
    /// When set, the next blob call fails with this text.
    fail_next_blob: Option<String>,
    /// The write calls, in order.
    writes: Vec<WriteCall>,
    /// When set, the next write call fails with this error (after it is
    /// recorded).
    fail_next_write: Option<GitError>,
}

/// A backend with repositories that tests add by hand. No process runs and
/// no file is read: [`discover`](GitBackend::discover) only resolves the
/// symlinks of its path, as git does.
#[derive(Default)]
pub struct FakeGitBackend {
    state: Mutex<State>,
}

impl FakeGitBackend {
    /// A backend with no repositories.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a repository with its work tree at `root`: on branch
    /// [`FAKE_BRANCH`] with no commit and no changes, no blobs.
    pub fn add_repo(&self, root: impl Into<PathBuf>) -> RepoId {
        let id = RepoId::new(root);
        self.lock()
            .repos
            .entry(id.clone())
            .or_insert_with(|| FakeRepo {
                status: RepoStatus {
                    branch: BranchStatus {
                        head: Head::Branch(FAKE_BRANCH.into()),
                        ..BranchStatus::default()
                    },
                    entries: Vec::new(),
                    operation: None,
                },
                ..FakeRepo::default()
            });
        id
    }

    /// Set the git folder of the repository `id`, for example
    /// `<parent>/.git/modules/<name>` for a submodule.
    pub fn set_git_dir(&self, id: &RepoId, git_dir: impl Into<PathBuf>) {
        let git_dir = git_dir.into();
        self.repo(id, |fake| fake.git_dir = Some(git_dir));
    }

    /// Remove a repository (for example after its `.git` was deleted).
    pub fn remove_repo(&self, repo: &RepoId) {
        self.lock().repos.remove(repo);
    }

    /// Set the status that [`GitBackend::status`] gives for `repo`.
    pub fn set_status(&self, repo: &RepoId, status: RepoStatus) {
        self.repo(repo, |fake| fake.status = status);
    }

    /// Set the bytes of `path` in `rev`. `None` removes the file from that
    /// revision.
    pub fn set_blob(
        &self,
        repo: &RepoId,
        rev: BlobRev,
        path: impl Into<PathBuf>,
        bytes: Option<&[u8]>,
    ) {
        let key = (rev, path.into());
        self.repo(repo, |fake| match bytes {
            Some(bytes) => {
                fake.blobs.insert(key, bytes.to_vec());
            }
            None => {
                fake.blobs.remove(&key);
            }
        });
    }

    /// Make the next [`GitBackend::status`] call fail with `stderr`.
    pub fn fail_next_status(&self, stderr: impl Into<String>) {
        self.lock().fail_next_status = Some(stderr.into());
    }

    /// Make the next [`GitBackend::blob`] call fail with `stderr`.
    pub fn fail_next_blob(&self, stderr: impl Into<String>) {
        self.lock().fail_next_blob = Some(stderr.into());
    }

    /// Make the next write call (stage, unstage, discard, commit, a
    /// branch change, or a remote call) fail with `error`. The call is
    /// still recorded.
    pub fn fail_next_write(&self, error: GitError) {
        self.lock().fail_next_write = Some(error);
    }

    /// Set the branches that [`GitBackend::branches`] gives for `repo`.
    pub fn set_branches(&self, repo: &RepoId, branches: Vec<Branch>) {
        self.repo(repo, |fake| fake.branches = branches);
    }

    /// Set the message that [`GitBackend::last_commit_message`] gives.
    pub fn set_last_commit_message(&self, repo: &RepoId, message: Option<&str>) {
        self.repo(repo, |fake| fake.last_message = message.map(str::to_owned));
    }

    /// Script the remote calls ([`GitBackend::fetch`], `pull`, `push`) of
    /// `repo`: each one sends `progress`, one line at a time; the next one
    /// that does not fail sets `status_after` (when given) as the status,
    /// as a pull that brings new commits does. A cancel before the call
    /// gives [`GitError::Cancelled`] and records no call (no command
    /// starts); a cancel from the progress callback gives it before the
    /// next line, but not after the last line (the command has ended).
    /// [`fail_next_write`](Self::fail_next_write) fails a remote call too,
    /// after its progress.
    pub fn set_remote_script(
        &self,
        repo: &RepoId,
        progress: Vec<GitProgress>,
        status_after: Option<RepoStatus>,
    ) {
        self.repo(repo, |fake| {
            fake.remote_progress = progress;
            fake.status_after_remote = status_after;
        });
    }

    /// The write calls so far, in order.
    pub fn write_calls(&self) -> Vec<WriteCall> {
        self.lock().writes.clone()
    }

    /// How many times [`GitBackend::status`] was called.
    pub fn status_calls(&self) -> usize {
        self.lock().status_calls
    }

    /// How many times [`GitBackend::blob`] was called.
    pub fn blob_calls(&self) -> usize {
        self.lock().blob_calls
    }

    fn repo(&self, repo: &RepoId, change: impl FnOnce(&mut FakeRepo)) {
        let mut state = self.lock();
        let fake = state
            .repos
            .get_mut(repo)
            .unwrap_or_else(|| panic!("no fake repository at {}", repo.root().display()));
        change(fake);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// Record `call`; fail if a test asked for it; else run `change` on the
    /// repository of the call.
    fn write(
        &self,
        call: WriteCall,
        change: impl FnOnce(&mut FakeRepo) -> Result<(), GitError>,
    ) -> Result<(), GitError> {
        let mut state = self.lock();
        let repo = match &call {
            WriteCall::Stage { repo, .. }
            | WriteCall::Unstage { repo, .. }
            | WriteCall::Discard { repo, .. }
            | WriteCall::Commit { repo, .. }
            | WriteCall::CreateBranch { repo, .. }
            | WriteCall::SwitchBranch { repo, .. }
            | WriteCall::DeleteBranch { repo, .. }
            | WriteCall::Fetch { repo }
            | WriteCall::Pull { repo }
            | WriteCall::Push { repo }
            | WriteCall::AbortMerge { repo }
            | WriteCall::AbortRebase { repo } => repo.clone(),
        };
        state.writes.push(call);
        if let Some(error) = state.fail_next_write.take() {
            return Err(error);
        }
        let fake = state
            .repos
            .get_mut(&repo)
            .unwrap_or_else(|| panic!("no fake repository at {}", repo.root().display()));
        change(fake)
    }
}

impl FakeGitBackend {
    /// A remote call: record it, send the scripted progress (with no lock
    /// held: the callback may call the fake), then fail or set the
    /// scripted status.
    fn remote(
        &self,
        call: WriteCall,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        let lines = {
            let mut state = self.lock();
            // As the real backend: a cancelled call starts no command.
            if cancel.is_cancelled() {
                return Err(GitError::Cancelled);
            }
            state.writes.push(call);
            state
                .repos
                .get(repo)
                .unwrap_or_else(|| panic!("no fake repository at {}", repo.root().display()))
                .remote_progress
                .clone()
        };
        // A cancel between two lines stops the call; after the last line
        // the command has ended, as git that ends before the signal.
        for (index, line) in lines.into_iter().enumerate() {
            if index > 0 && cancel.is_cancelled() {
                return Err(GitError::Cancelled);
            }
            progress(line);
        }
        let mut state = self.lock();
        if let Some(error) = state.fail_next_write.take() {
            return Err(error);
        }
        let fake = state
            .repos
            .get_mut(repo)
            .unwrap_or_else(|| panic!("no fake repository at {}", repo.root().display()));
        if let Some(status) = fake.status_after_remote.take() {
            fake.status = status;
        }
        Ok(())
    }
}

impl FakeGitBackend {
    /// [`GitBackend::abort_merge`] and `abort_rebase`: the operation of
    /// the status ends and its conflicts go, as when git gives the state
    /// before it back. With no such operation, git's error.
    fn abort(&self, call: WriteCall, operation: RepoOperation) -> Result<(), GitError> {
        self.write(call, |fake| {
            if fake.status.operation != Some(operation) {
                return Err(match operation {
                    RepoOperation::Merge => failed(
                        MERGE_COMMAND,
                        "fatal: There is no merge to abort (MERGE_HEAD missing).".into(),
                    ),
                    RepoOperation::Rebase => {
                        failed(REBASE_COMMAND, "fatal: No rebase in progress?".into())
                    }
                });
            }
            fake.status.operation = None;
            fake.status
                .entries
                .retain(|entry| !matches!(entry.kind, EntryKind::Unmerged { .. }));
            Ok(())
        })
    }
}

/// A refusal of the fake, with a short text.
fn refused(command: &'static str, reason: Refusal, message: &str) -> GitError {
    GitError::Refused {
        command,
        reason,
        message: message.to_owned(),
    }
}

/// A failure of the fake that is not a known refusal.
fn failed(command: &'static str, stderr: String) -> GitError {
    GitError::Failed {
        command,
        status: ERROR_EXIT_STATUS.into(),
        stderr,
    }
}

/// Whether the entry is one of `paths` (a rename: by either path).
fn named(entry: &StatusEntry, paths: &[PathBuf]) -> bool {
    paths.iter().any(|path| {
        *path == entry.path
            || matches!(&entry.kind, EntryKind::Renamed { from, .. } if from == path)
    })
}

/// Put the entries in git's order: tracked ones by path, then untracked
/// ones by path.
fn sort_entries(entries: &mut [StatusEntry]) {
    entries.sort_by(|a, b| {
        let untracked = |entry: &StatusEntry| matches!(entry.kind, EntryKind::Untracked);
        (untracked(a), &a.path).cmp(&(untracked(b), &b.path))
    });
}

fn ordinary(path: PathBuf, index: Change, worktree: Change) -> StatusEntry {
    StatusEntry {
        path,
        kind: EntryKind::Ordinary {
            index,
            worktree,
            submodule: None,
        },
    }
}

/// The entry after `git add`; `None` when it leaves the status (a staged
/// new file that was deleted again).
fn staged(entry: StatusEntry) -> Option<StatusEntry> {
    let path = entry.path;
    Some(match entry.kind {
        EntryKind::Untracked => ordinary(path, Change::Added, Change::Unmodified),
        EntryKind::Unmerged { .. } => ordinary(path, Change::Modified, Change::Unmodified),
        EntryKind::Ordinary {
            index, worktree, ..
        } => match (index, worktree) {
            (_, Change::Unmodified) => ordinary(path, index, worktree),
            (Change::Added, Change::Deleted) => return None,
            (Change::Added, _) => ordinary(path, Change::Added, Change::Unmodified),
            (Change::Unmodified, _) => ordinary(path, worktree, Change::Unmodified),
            (_, Change::Deleted) => ordinary(path, Change::Deleted, Change::Unmodified),
            _ => ordinary(path, index, Change::Unmodified),
        },
        EntryKind::Renamed {
            index,
            from,
            score,
            submodule,
            ..
        } => StatusEntry {
            path,
            kind: EntryKind::Renamed {
                index: if index == Change::Unmodified {
                    Change::Renamed
                } else {
                    index
                },
                worktree: Change::Unmodified,
                from,
                score,
                submodule,
            },
        },
        EntryKind::Ignored => StatusEntry {
            path,
            kind: EntryKind::Ignored,
        },
    })
}

/// The entries after `git reset -- <paths>` of `entry`.
fn unstaged(entry: StatusEntry) -> Vec<StatusEntry> {
    let path = entry.path;
    match entry.kind {
        EntryKind::Ordinary {
            index: Change::Added,
            worktree: Change::Deleted,
            ..
        } => Vec::new(),
        EntryKind::Ordinary {
            index: Change::Added,
            ..
        } => vec![StatusEntry {
            path,
            kind: EntryKind::Untracked,
        }],
        EntryKind::Ordinary {
            index, worktree, ..
        } if index != Change::Unmodified => {
            let worktree = if worktree == Change::Unmodified {
                index
            } else {
                worktree
            };
            vec![ordinary(path, Change::Unmodified, worktree)]
        }
        EntryKind::Renamed { from, .. } => vec![
            ordinary(from, Change::Unmodified, Change::Deleted),
            StatusEntry {
                path,
                kind: EntryKind::Untracked,
            },
        ],
        kind => vec![StatusEntry { path, kind }],
    }
}

/// The entry after `git restore --worktree`; `None` when it leaves the
/// status.
fn discarded(entry: StatusEntry) -> Option<StatusEntry> {
    match entry.kind {
        EntryKind::Ordinary {
            index: Change::Unmodified,
            ..
        } => None,
        EntryKind::Ordinary { index, .. } => Some(ordinary(entry.path, index, Change::Unmodified)),
        _ => Some(entry),
    }
}

/// Whether the entry has a staged change.
fn is_staged(entry: &StatusEntry) -> bool {
    match &entry.kind {
        EntryKind::Ordinary { index, .. } | EntryKind::Renamed { index, .. } => {
            *index != Change::Unmodified
        }
        _ => false,
    }
}

/// The entry after a commit of its staged change; `None` when it leaves
/// the status.
fn committed(entry: StatusEntry) -> Option<StatusEntry> {
    if !is_staged(&entry) {
        return Some(entry);
    }
    match entry.kind {
        EntryKind::Ordinary { worktree, .. } | EntryKind::Renamed { worktree, .. }
            if worktree != Change::Unmodified =>
        {
            Some(ordinary(entry.path, Change::Unmodified, worktree))
        }
        _ => None,
    }
}

impl FakeRepo {
    /// Change the entries named by `paths` with `change`.
    fn change_entries(
        &mut self,
        paths: &[PathBuf],
        change: impl Fn(StatusEntry) -> Vec<StatusEntry>,
    ) {
        let entries = std::mem::take(&mut self.status.entries);
        self.status.entries = entries
            .into_iter()
            .flat_map(|entry| {
                if named(&entry, paths) {
                    change(entry)
                } else {
                    vec![entry]
                }
            })
            .collect();
        sort_entries(&mut self.status.entries);
    }

    /// Make `name` the current local branch.
    fn set_current(&mut self, name: &str) {
        for branch in &mut self.branches {
            branch.current = branch.kind == BranchKind::Local && branch.name == name;
        }
        self.status.branch.head = Head::Branch(name.to_owned());
        if let Some(branch) = self.branches.iter().find(|branch| branch.current) {
            self.status.branch.oid = Some(branch.oid.clone());
        }
    }

    fn has_local(&self, name: &str) -> bool {
        self.branches
            .iter()
            .any(|branch| branch.kind == BranchKind::Local && branch.name == name)
    }
}

/// The fake's check of a branch name: empty or like an option.
fn check_name(command: &'static str, name: &str) -> Result<(), GitError> {
    if name.is_empty() || name.starts_with('-') {
        return Err(refused(
            command,
            Refusal::InvalidName,
            &format!("'{name}' is not a valid branch name"),
        ));
    }
    Ok(())
}

impl GitBackend for FakeGitBackend {
    /// The repository with the deepest root that holds `path`, as git finds
    /// the nearest `.git`. A relative path is an error, as in the real
    /// backend.
    fn discover(&self, path: &Path) -> Result<Option<RepoInfo>, GitError> {
        if !path.is_absolute() {
            return Err(GitError::Path {
                path: path.to_path_buf(),
                reason: sprig_git::NOT_ABSOLUTE,
            });
        }
        // git gives the real path of a folder that is reached by a symlink.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let state = self.lock();
        let found = state
            .repos
            .iter()
            .filter(|(id, _)| path.starts_with(id.root()))
            .max_by_key(|(id, _)| id.root().components().count());
        Ok(found.map(|(id, fake)| RepoInfo {
            id: id.clone(),
            git_dir: fake
                .git_dir
                .clone()
                .unwrap_or_else(|| id.root().join(GIT_DIR)),
        }))
    }

    fn status(&self, repo: &RepoId) -> Result<RepoStatus, GitError> {
        let mut state = self.lock();
        state.status_calls += 1;
        if let Some(stderr) = state.fail_next_status.take() {
            return Err(GitError::Failed {
                command: STATUS_COMMAND,
                status: FATAL_EXIT_STATUS.into(),
                stderr,
            });
        }
        state
            .repos
            .get(repo)
            .map(|fake| fake.status.clone())
            .ok_or_else(|| GitError::Failed {
                command: STATUS_COMMAND,
                status: FATAL_EXIT_STATUS.into(),
                stderr: format!("fatal: not a git repository: {}", repo.root().display()),
            })
    }

    fn blob(
        &self,
        repo: &RepoId,
        rev: BlobRev,
        path: &Path,
        max_bytes: u64,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let mut state = self.lock();
        state.blob_calls += 1;
        if let Some(stderr) = state.fail_next_blob.take() {
            return Err(GitError::Failed {
                command: BLOB_COMMAND,
                status: FATAL_EXIT_STATUS.into(),
                stderr,
            });
        }
        let Some(bytes) = state
            .repos
            .get(repo)
            .and_then(|fake| fake.blobs.get(&(rev, path.to_path_buf())))
        else {
            return Ok(None);
        };
        let size = bytes.len() as u64;
        if size > max_bytes {
            return Err(GitError::TooLarge {
                path: path.to_path_buf(),
                size,
                max_bytes,
            });
        }
        Ok(Some(bytes.clone()))
    }

    fn stage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        let call = WriteCall::Stage {
            repo: repo.clone(),
            paths: paths.to_vec(),
        };
        self.write(call, |fake| {
            fake.change_entries(paths, |entry| staged(entry).into_iter().collect());
            Ok(())
        })
    }

    fn unstage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        let call = WriteCall::Unstage {
            repo: repo.clone(),
            paths: paths.to_vec(),
        };
        self.write(call, |fake| {
            fake.change_entries(paths, unstaged);
            Ok(())
        })
    }

    fn discard(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        let call = WriteCall::Discard {
            repo: repo.clone(),
            paths: paths.to_vec(),
        };
        self.write(call, |fake| {
            fake.change_entries(paths, |entry| discarded(entry).into_iter().collect());
            Ok(())
        })
    }

    fn commit(&self, repo: &RepoId, message: &str, amend: bool) -> Result<(), GitError> {
        let call = WriteCall::Commit {
            repo: repo.clone(),
            message: message.to_owned(),
            amend,
        };
        self.write(call, |fake| {
            if amend && fake.status.branch.oid.is_none() {
                return Err(refused(
                    COMMIT_COMMAND,
                    Refusal::NothingToAmend,
                    "You have nothing to amend.",
                ));
            }
            if !amend && !fake.status.entries.iter().any(is_staged) {
                return Err(refused(
                    COMMIT_COMMAND,
                    Refusal::NothingToCommit,
                    "nothing to commit",
                ));
            }
            if message.trim().is_empty() {
                return Err(refused(
                    COMMIT_COMMAND,
                    Refusal::EmptyMessage,
                    "Aborting commit due to empty commit message.",
                ));
            }
            let entries = std::mem::take(&mut fake.status.entries);
            fake.status.entries = entries.into_iter().filter_map(committed).collect();
            fake.commits += 1;
            let oid = format!("{:040x}", fake.commits);
            fake.status.branch.oid = Some(oid.clone());
            for branch in fake.branches.iter_mut().filter(|branch| branch.current) {
                branch.oid = oid.clone();
            }
            fake.last_message = Some(message.to_owned());
            Ok(())
        })
    }

    fn last_commit_message(&self, repo: &RepoId) -> Result<Option<String>, GitError> {
        Ok(self
            .lock()
            .repos
            .get(repo)
            .and_then(|fake| fake.last_message.clone()))
    }

    fn branches(&self, repo: &RepoId) -> Result<Vec<Branch>, GitError> {
        Ok(self
            .lock()
            .repos
            .get(repo)
            .map(|fake| fake.branches.clone())
            .unwrap_or_default())
    }

    fn create_branch(&self, repo: &RepoId, name: &str) -> Result<(), GitError> {
        let call = WriteCall::CreateBranch {
            repo: repo.clone(),
            name: name.to_owned(),
        };
        self.write(call, |fake| {
            check_name(SWITCH_COMMAND, name)?;
            if fake.has_local(name) {
                return Err(refused(
                    SWITCH_COMMAND,
                    Refusal::BranchExists,
                    &format!("a branch named '{name}' already exists"),
                ));
            }
            fake.branches.push(Branch {
                name: name.to_owned(),
                kind: BranchKind::Local,
                oid: fake.status.branch.oid.clone().unwrap_or_default(),
                upstream: None,
                date: 0,
                current: false,
            });
            fake.set_current(name);
            Ok(())
        })
    }

    /// A remote name (`origin/x`) makes the local branch after the first
    /// `/` (`x`), as git does for a remote with no `/` in its name.
    fn switch_branch(&self, repo: &RepoId, name: &str, kind: BranchKind) -> Result<(), GitError> {
        let call = WriteCall::SwitchBranch {
            repo: repo.clone(),
            name: name.to_owned(),
            kind,
        };
        self.write(call, |fake| {
            check_name(SWITCH_COMMAND, name)?;
            let local = match kind {
                BranchKind::Local => name,
                BranchKind::Remote => name.split_once('/').map_or(name, |(_, local)| local),
            };
            let found = fake
                .branches
                .iter()
                .find(|branch| branch.kind == kind && branch.name == name)
                .cloned()
                .ok_or_else(|| failed(SWITCH_COMMAND, format!("invalid reference: {name}")))?;
            if kind == BranchKind::Remote {
                if fake.has_local(local) {
                    return Err(refused(
                        SWITCH_COMMAND,
                        Refusal::BranchExists,
                        &format!("a branch named '{local}' already exists"),
                    ));
                }
                fake.branches.push(Branch {
                    name: local.to_owned(),
                    kind: BranchKind::Local,
                    upstream: Some(name.to_owned()),
                    current: false,
                    ..found
                });
            }
            fake.set_current(local);
            Ok(())
        })
    }

    /// The fake has no merge state: a branch that is not current is
    /// deleted also with no `force`. Tests use
    /// [`FakeGitBackend::fail_next_write`] for [`Refusal::NotMerged`].
    fn delete_branch(&self, repo: &RepoId, name: &str, force: bool) -> Result<(), GitError> {
        let call = WriteCall::DeleteBranch {
            repo: repo.clone(),
            name: name.to_owned(),
            force,
        };
        self.write(call, |fake| {
            check_name(BRANCH_COMMAND, name)?;
            let found = fake
                .branches
                .iter()
                .position(|branch| branch.kind == BranchKind::Local && branch.name == name)
                .ok_or_else(|| failed(BRANCH_COMMAND, format!("branch '{name}' not found.")))?;
            if fake.branches[found].current {
                return Err(failed(
                    BRANCH_COMMAND,
                    format!("Cannot delete branch '{name}' checked out"),
                ));
            }
            fake.branches.remove(found);
            Ok(())
        })
    }

    fn fetch(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        let call = WriteCall::Fetch { repo: repo.clone() };
        self.remote(call, repo, progress, cancel)
    }

    fn pull(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        let call = WriteCall::Pull { repo: repo.clone() };
        self.remote(call, repo, progress, cancel)
    }

    fn push(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        let call = WriteCall::Push { repo: repo.clone() };
        self.remote(call, repo, progress, cancel)
    }

    fn abort_merge(&self, repo: &RepoId) -> Result<(), GitError> {
        let call = WriteCall::AbortMerge { repo: repo.clone() };
        self.abort(call, RepoOperation::Merge)
    }

    fn abort_rebase(&self, repo: &RepoId) -> Result<(), GitError> {
        let call = WriteCall::AbortRebase { repo: repo.clone() };
        self.abort(call, RepoOperation::Rebase)
    }
}

#[cfg(test)]
mod tests {
    use sprig_git::{EntryKind, StatusEntry};

    /// No size limit for blob reads.
    const NO_LIMIT: u64 = u64::MAX;

    use super::*;

    #[test]
    fn discover_finds_the_nearest_repo() {
        let git = FakeGitBackend::new();
        let outer = git.add_repo("/w");
        let inner = git.add_repo("/w/vendor/lib");
        let found = |path: &str| git.discover(Path::new(path)).unwrap().map(|info| info.id);
        assert_eq!(found("/w/a.md"), Some(outer.clone()));
        assert_eq!(found("/w/vendor/lib/x/y.md"), Some(inner.clone()));
        assert_eq!(found("/w/vendor/library.md"), Some(outer));
        assert_eq!(found("/elsewhere"), None);
        assert!(git.discover(Path::new("w/a.md")).is_err());
        git.remove_repo(&inner);
        assert_eq!(
            found("/w/vendor/lib/x/y.md").unwrap().root(),
            Path::new("/w")
        );
    }

    #[test]
    fn status_and_blobs_are_what_the_test_set() {
        let git = FakeGitBackend::new();
        let repo = git.add_repo("/w");
        let new = git.status(&repo).unwrap();
        assert_eq!(new.branch.head, Head::Branch(FAKE_BRANCH.into()));
        assert_eq!((new.branch.oid, new.entries.len()), (None, 0));
        let status = RepoStatus {
            branch: BranchStatus {
                oid: None,
                head: Head::Branch("main".into()),
                upstream: None,
            },
            entries: vec![StatusEntry {
                path: "new.md".into(),
                kind: EntryKind::Untracked,
            }],
            operation: None,
        };
        git.set_status(&repo, status.clone());
        assert_eq!(git.status(&repo).unwrap(), status);

        git.set_blob(&repo, BlobRev::Head, "a.md", Some(b"head"));
        git.set_blob(&repo, BlobRev::Index, "a.md", Some(b"index"));
        let blob = |rev| git.blob(&repo, rev, Path::new("a.md"), NO_LIMIT).unwrap();
        assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"head"[..]));
        assert_eq!(blob(BlobRev::Index).as_deref(), Some(&b"index"[..]));
        git.set_blob(&repo, BlobRev::Index, "a.md", None);
        assert_eq!(blob(BlobRev::Index), None);
        assert!(matches!(
            git.blob(&repo, BlobRev::Head, Path::new("a.md"), 3),
            Err(GitError::TooLarge { size: 4, .. })
        ));
        assert_eq!((git.status_calls(), git.blob_calls()), (2, 4));

        git.fail_next_status("fatal: index file corrupt");
        assert!(git.status(&repo).is_err());
        assert!(git.status(&repo).is_ok());
    }

    fn entry(path: &str, kind: EntryKind) -> StatusEntry {
        StatusEntry {
            path: path.into(),
            kind,
        }
    }

    fn changed(index: Change, worktree: Change) -> EntryKind {
        EntryKind::Ordinary {
            index,
            worktree,
            submodule: None,
        }
    }

    fn paths(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn writes_change_the_status_as_git_does_and_are_recorded() {
        let git = FakeGitBackend::new();
        let repo = git.add_repo("/w");
        let mut status = git.status(&repo).unwrap();
        status.entries = vec![
            entry("a.md", changed(Change::Unmodified, Change::Modified)),
            entry("b.md", changed(Change::Unmodified, Change::Deleted)),
            entry("new.md", EntryKind::Untracked),
        ];
        git.set_status(&repo, status);

        git.stage(&repo, &paths(&["a.md", "b.md", "new.md"]))
            .unwrap();
        assert_eq!(
            git.status(&repo).unwrap().entries,
            [
                entry("a.md", changed(Change::Modified, Change::Unmodified)),
                entry("b.md", changed(Change::Deleted, Change::Unmodified)),
                entry("new.md", changed(Change::Added, Change::Unmodified)),
            ]
        );
        git.unstage(&repo, &paths(&["new.md", "b.md"])).unwrap();
        assert_eq!(
            git.status(&repo).unwrap().entries,
            [
                entry("a.md", changed(Change::Modified, Change::Unmodified)),
                entry("b.md", changed(Change::Unmodified, Change::Deleted)),
                entry("new.md", EntryKind::Untracked),
            ]
        );
        git.discard(&repo, &paths(&["b.md"])).unwrap();
        git.commit(&repo, "Summary\n", false).unwrap();
        let after = git.status(&repo).unwrap();
        assert_eq!(after.entries, [entry("new.md", EntryKind::Untracked)]);
        assert!(after.branch.oid.is_some());
        assert_eq!(
            git.last_commit_message(&repo).unwrap().as_deref(),
            Some("Summary\n")
        );
        assert!(matches!(
            git.commit(&repo, "again", false),
            Err(GitError::Refused {
                reason: Refusal::NothingToCommit,
                ..
            })
        ));
        assert_eq!(git.write_calls().len(), 5);
        assert_eq!(
            git.write_calls()[0],
            WriteCall::Stage {
                repo: repo.clone(),
                paths: paths(&["a.md", "b.md", "new.md"]),
            }
        );
    }

    #[test]
    fn branch_writes_change_the_list_and_the_head() {
        let git = FakeGitBackend::new();
        let repo = git.add_repo("/w");
        let main = Branch {
            name: FAKE_BRANCH.into(),
            kind: BranchKind::Local,
            oid: "1".into(),
            upstream: None,
            date: 1,
            current: true,
        };
        let remote = Branch {
            name: "origin/feature".into(),
            kind: BranchKind::Remote,
            oid: "2".into(),
            current: false,
            ..main.clone()
        };
        git.set_branches(&repo, vec![main, remote]);

        git.create_branch(&repo, "topic").unwrap();
        assert_eq!(
            git.status(&repo).unwrap().branch.head,
            Head::Branch("topic".into())
        );
        git.switch_branch(&repo, "origin/feature", BranchKind::Remote)
            .unwrap();
        let feature = git
            .branches(&repo)
            .unwrap()
            .into_iter()
            .find(|branch| branch.name == "feature")
            .unwrap();
        assert!(feature.current);
        assert_eq!(feature.upstream.as_deref(), Some("origin/feature"));
        assert_eq!(git.status(&repo).unwrap().branch.oid.as_deref(), Some("2"));

        git.delete_branch(&repo, "topic", false).unwrap();
        assert!(git.delete_branch(&repo, "feature", false).is_err());
        git.fail_next_write(GitError::Refused {
            command: BRANCH_COMMAND,
            reason: Refusal::NotMerged,
            message: "not fully merged".into(),
        });
        assert!(matches!(
            git.delete_branch(&repo, FAKE_BRANCH, false),
            Err(GitError::Refused {
                reason: Refusal::NotMerged,
                ..
            })
        ));
        assert!(matches!(
            git.create_branch(&repo, "-x"),
            Err(GitError::Refused {
                reason: Refusal::InvalidName,
                ..
            })
        ));
        assert_eq!(git.write_calls().len(), 6);
    }

    #[test]
    fn remote_calls_send_the_script_and_can_be_cancelled() {
        let git = FakeGitBackend::new();
        let repo = git.add_repo("/w");
        let phase = |percent| GitProgress::Phase {
            name: "Receiving objects".into(),
            remote: false,
            percent: Some(percent),
            done: false,
        };
        let pulled = RepoStatus {
            branch: BranchStatus {
                oid: Some("2".into()),
                ..git.status(&repo).unwrap().branch
            },
            entries: Vec::new(),
            operation: None,
        };
        git.set_remote_script(&repo, vec![phase(50), phase(100)], Some(pulled.clone()));

        let mut lines = Vec::new();
        git.pull(&repo, &mut |line| lines.push(line), &CancelHandle::new())
            .unwrap();
        assert_eq!(lines, [phase(50), phase(100)]);
        assert_eq!(git.status(&repo).unwrap(), pulled);

        // A cancel from the progress callback stops the call.
        let cancel = CancelHandle::new();
        let mut seen = 0;
        let result = git.fetch(
            &repo,
            &mut |_| {
                seen += 1;
                cancel.cancel();
            },
            &cancel,
        );
        assert!(matches!(result, Err(GitError::Cancelled)));
        assert_eq!(seen, 1);
        // A cancel before the call: no progress, no call.
        let result = git.push(&repo, &mut |_| panic!("no progress"), &cancel);
        assert!(matches!(result, Err(GitError::Cancelled)));
        // A cancel after the last line: the command has ended.
        let late = CancelHandle::new();
        let mut seen = 0;
        git.fetch(
            &repo,
            &mut |_| {
                seen += 1;
                if seen == 2 {
                    late.cancel();
                }
            },
            &late,
        )
        .unwrap();

        git.fail_next_write(GitError::Refused {
            command: "push",
            reason: Refusal::PushRejected,
            message: "rejected".into(),
        });
        let result = git.push(&repo, &mut |_| {}, &CancelHandle::new());
        assert!(matches!(
            result,
            Err(GitError::Refused {
                reason: Refusal::PushRejected,
                ..
            })
        ));
        assert_eq!(
            git.write_calls()[..],
            [
                WriteCall::Pull { repo: repo.clone() },
                WriteCall::Fetch { repo: repo.clone() },
                WriteCall::Fetch { repo: repo.clone() },
                WriteCall::Push { repo },
            ]
        );
    }
}
