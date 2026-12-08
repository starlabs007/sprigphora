//! A fake [`GitBackend`] (TDD §10.1): repositories, status and blobs in
//! memory, for UI tests.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use sprig_git::{BlobRev, GitBackend, GitError, RepoId, RepoInfo, RepoStatus};

/// The git folder of a fake repository, below its root.
const GIT_DIR: &str = ".git";

#[derive(Default)]
struct FakeRepo {
    status: RepoStatus,
    blobs: HashMap<(BlobRev, PathBuf), Vec<u8>>,
}

#[derive(Default)]
struct State {
    repos: HashMap<RepoId, FakeRepo>,
    status_calls: usize,
    blob_calls: usize,
    /// When set, the next status call fails with this text.
    fail_next_status: Option<String>,
}

/// A backend with repositories that tests add by hand. No process runs and
/// no file is read.
#[derive(Default)]
pub struct FakeGitBackend {
    state: Mutex<State>,
}

impl FakeGitBackend {
    /// A backend with no repositories.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a repository with its work tree at `root`: clean status, no
    /// blobs.
    pub fn add_repo(&self, root: impl Into<PathBuf>) -> RepoId {
        let id = RepoId::new(root);
        self.lock().repos.entry(id.clone()).or_default();
        id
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
    /// the nearest `.git`.
    fn discover(&self, path: &Path) -> Result<Option<RepoInfo>, GitError> {
        let state = self.lock();
        let found = state
            .repos
            .keys()
            .filter(|id| path.starts_with(id.root()))
            .max_by_key(|id| id.root().components().count());
        Ok(found.map(|id| RepoInfo {
            id: id.clone(),
            git_dir: id.root().join(GIT_DIR),
        }))
    }

    fn status(&self, repo: &RepoId) -> Result<RepoStatus, GitError> {
        let mut state = self.lock();
        state.status_calls += 1;
        if let Some(stderr) = state.fail_next_status.take() {
            return Err(GitError::Failed {
                command: "status",
                status: "exit status: 128".into(),
                stderr,
            });
        }
        state
            .repos
            .get(repo)
            .map(|fake| fake.status.clone())
            .ok_or_else(|| GitError::Failed {
                command: "status",
                status: "exit status: 128".into(),
                stderr: format!("fatal: not a git repository: {}", repo.root().display()),
            })
    }

    fn blob(&self, repo: &RepoId, rev: BlobRev, path: &Path) -> Result<Option<Vec<u8>>, GitError> {
        let mut state = self.lock();
        state.blob_calls += 1;
        Ok(state
            .repos
            .get(repo)
            .and_then(|fake| fake.blobs.get(&(rev, path.to_path_buf())))
            .cloned())
    }
}

#[cfg(test)]
mod tests {
    use sprig_git::{BranchStatus, EntryKind, Head, StatusEntry};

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
        let blob = |rev| git.blob(&repo, rev, Path::new("a.md")).unwrap();
        assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"head"[..]));
        assert_eq!(blob(BlobRev::Index).as_deref(), Some(&b"index"[..]));
        git.set_blob(&repo, BlobRev::Index, "a.md", None);
        assert_eq!(blob(BlobRev::Index), None);
        assert_eq!((git.status_calls(), git.blob_calls()), (1, 3));

        git.fail_next_status("fatal: index file corrupt");
        assert!(git.status(&repo).is_err());
        assert!(git.status(&repo).is_ok());
    }
}
