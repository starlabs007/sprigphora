//! A fake [`GitBackend`] (TDD §10.1): repositories, status and blobs in
//! memory, for UI tests.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use sprig_git::{BlobRev, BranchStatus, GitBackend, GitError, Head, RepoId, RepoInfo, RepoStatus};

/// The git folder of a fake repository, below its root.
const GIT_DIR: &str = ".git";

/// The branch of a new fake repository: a repository on a branch, as after
/// `git init` with the usual default branch name.
pub const FAKE_BRANCH: &str = "main";

/// The subcommand names in the errors of the fake.
const STATUS_COMMAND: &str = "status";
const BLOB_COMMAND: &str = "cat-file";

/// The exit status text of the fake errors: the status of a fatal git
/// error.
const FATAL_EXIT_STATUS: &str = "exit status: 128";

#[derive(Default)]
struct FakeRepo {
    status: RepoStatus,
    /// The git folder, if it is not `<root>/.git` (a submodule).
    git_dir: Option<PathBuf>,
    blobs: HashMap<(BlobRev, PathBuf), Vec<u8>>,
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
                },
                blobs: HashMap::new(),
                git_dir: None,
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
}
