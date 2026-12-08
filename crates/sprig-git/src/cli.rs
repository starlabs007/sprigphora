//! [`CliGitBackend`]: the git CLI behind [`GitBackend`] (TDD §10).

use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use crate::{
    BlobRev, GitBackend, GitError, GitExe, NOT_ABSOLUTE, RepoId, RepoInfo, RepoStatus,
    blob::{Answer, CatFile, object_name},
    command::{CAT_FILE, REV_PARSE, STATUS, read_command, run},
    status::parse_status,
};

/// The discovery command (TDD §10.4): the work tree root, then the git
/// folder, one per line.
const DISCOVER_ARGS: &[&str] = &[REV_PARSE, "--show-toplevel", "--absolute-git-dir"];

/// The status command (TDD §10.3). `--untracked-files=all` lists each file
/// in an untracked folder, so the tree can mark each one.
const STATUS_ARGS: &[&str] = &[
    STATUS,
    "--porcelain=v2",
    "--branch",
    "-z",
    "--untracked-files=all",
];

/// Parts of the `rev-parse` error (with `LC_ALL=C`) when the folder is in
/// no work tree: outside all repositories, or in a `.git` folder or a bare
/// repository. Other errors (for example an unsafe owner) are errors.
const NOT_IN_WORK_TREE: &[&str] = &["not a git repository", "must be run in a work tree"];

/// How often [`CliGitBackend::blob`] starts `cat-file`: once, and once
/// more if the running process stopped.
const CAT_FILE_ATTEMPTS: usize = 2;

/// The command that gives the index file of a repository, relative to the
/// root or absolute (submodules and linked work trees have it in their git
/// folder).
const INDEX_PATH_ARGS: &[&str] = &[REV_PARSE, "--git-path", "index"];

/// The blob reader of one repository.
#[derive(Default)]
struct BlobReader {
    /// The index file; looked up at the first blob.
    index_file: Option<PathBuf>,
    /// The `cat-file --batch` process; `None` until the first blob, after
    /// it stopped, or after the index changed.
    process: Option<CatFile>,
}

type BlobReaderSlot = Arc<Mutex<BlobReader>>;

/// The git CLI backend. Reads can run at the same time from many threads;
/// the blob reads of one repository wait for each other (one `cat-file`
/// process each).
pub struct CliGitBackend {
    git: GitExe,
    /// Discovery results by folder (TDD §10.4).
    discovered: Mutex<HashMap<PathBuf, Option<RepoInfo>>>,
    blob_readers: Mutex<HashMap<RepoId, BlobReaderSlot>>,
}

impl CliGitBackend {
    /// A backend that runs `git` (from [`find_git`](crate::find_git)).
    pub fn new(git: GitExe) -> Self {
        Self {
            git,
            discovered: Mutex::default(),
            blob_readers: Mutex::default(),
        }
    }

    /// The git that this backend runs.
    pub fn git(&self) -> &GitExe {
        &self.git
    }

    /// Forget all discovery results, for example after a `.git` folder was
    /// made or deleted. The next [`discover`](GitBackend::discover) asks
    /// git again.
    pub fn clear_discovered(&self) {
        lock(&self.discovered).clear();
    }

    /// Stop the `cat-file` process of `repo`, for example when its window
    /// closes. A later blob starts a new one.
    pub fn forget(&self, repo: &RepoId) {
        lock(&self.blob_readers).remove(repo);
    }

    fn discover_folder(&self, folder: &Path) -> Result<Option<RepoInfo>, GitError> {
        let name = REV_PARSE;
        let stdout = match run(name, read_command(&self.git.path, folder, DISCOVER_ARGS)) {
            Ok(stdout) => stdout,
            Err(GitError::Failed { stderr, .. })
                if NOT_IN_WORK_TREE.iter().any(|part| stderr.contains(part)) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        let mut lines = stdout
            .strip_suffix(b"\n")
            .unwrap_or(&stdout)
            .split(|&byte| byte == b'\n');
        match (lines.next(), lines.next(), lines.next()) {
            (Some(root), Some(git_dir), None) if !root.is_empty() && !git_dir.is_empty() => {
                Ok(Some(RepoInfo {
                    id: RepoId::new(path(root)),
                    git_dir: path(git_dir),
                }))
            }
            _ => Err(GitError::Parse {
                command: name,
                reason: format!("expected 2 lines: {:?}", String::from_utf8_lossy(&stdout)),
            }),
        }
    }

    fn blob_reader(&self, repo: &RepoId) -> BlobReaderSlot {
        lock(&self.blob_readers)
            .entry(repo.clone())
            .or_default()
            .clone()
    }

    fn index_file(&self, repo: &RepoId) -> Result<PathBuf, GitError> {
        let name = REV_PARSE;
        let stdout = run(
            name,
            read_command(&self.git.path, repo.root(), INDEX_PATH_ARGS),
        )?;
        let line = stdout.strip_suffix(b"\n").unwrap_or(&stdout);
        if line.is_empty() {
            return Err(GitError::Parse {
                command: name,
                reason: "no index path".into(),
            });
        }
        Ok(repo.root().join(path(line)))
    }
}

impl GitBackend for CliGitBackend {
    fn discover(&self, path: &Path) -> Result<Option<RepoInfo>, GitError> {
        // A relative path would be read against the folder of the app.
        if !path.is_absolute() {
            return Err(GitError::Path {
                path: path.to_path_buf(),
                reason: NOT_ABSOLUTE,
            });
        }
        // A file (or a path that is gone): ask about its folder.
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        if let Some(found) = lock(&self.discovered).get(folder) {
            return Ok(found.clone());
        }
        let found = self.discover_folder(folder)?;
        lock(&self.discovered).insert(folder.to_path_buf(), found.clone());
        Ok(found)
    }

    fn status(&self, repo: &RepoId) -> Result<RepoStatus, GitError> {
        let stdout = run(
            STATUS,
            read_command(&self.git.path, repo.root(), STATUS_ARGS),
        )?;
        parse_status(&stdout)
    }

    fn blob(
        &self,
        repo: &RepoId,
        rev: BlobRev,
        path: &Path,
        max_bytes: u64,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let name = object_name(rev, path)?;
        let slot = self.blob_reader(repo);
        let mut reader = lock(&slot);
        let index_file = match &reader.index_file {
            Some(index_file) => index_file.clone(),
            None => reader.index_file.insert(self.index_file(repo)?).clone(),
        };
        if rev == BlobRev::Index
            && reader
                .process
                .as_ref()
                .is_some_and(|process| !process.index_is_current(&index_file))
        {
            reader.process = None;
        }
        let mut last_error = None;
        for _ in 0..CAT_FILE_ATTEMPTS {
            let process = match &mut reader.process {
                Some(process) => process,
                empty => empty.insert(
                    CatFile::start(&self.git.path, repo.root(), &index_file).map_err(|source| {
                        GitError::Io {
                            command: CAT_FILE,
                            source,
                        }
                    })?,
                ),
            };
            match process.read(&name, max_bytes) {
                Ok(Answer::Content(content)) => return Ok(Some(content)),
                Ok(Answer::NotAFile) => return Ok(None),
                Ok(Answer::TooLarge(size)) => {
                    return Err(GitError::TooLarge {
                        path: path.to_path_buf(),
                        size,
                        max_bytes,
                    });
                }
                Err(err) => {
                    tracing::info!(repo = %repo.root().display(), %err, "cat-file stopped: restart");
                    reader.process = None;
                    last_error = Some(err);
                }
            }
        }
        Err(GitError::Io {
            command: CAT_FILE,
            source: last_error.expect("at least one attempt"),
        })
    }
}

/// A path from raw bytes.
fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

/// Lock `mutex`; a panic in another thread does not make the data bad
/// (maps of results and processes).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::REPO_LOCAL_ENV;

    /// No size limit for blob reads.
    const NO_LIMIT: u64 = u64::MAX;

    /// A repository with `a.md` committed, made by the git on `PATH`.
    fn repo_with_a_file() -> (tempfile::TempDir, RepoId) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.md"), "a").unwrap();
        for args in [
            &["init", "-q"][..],
            &["add", "a.md"],
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-q",
                "-m",
                "one",
            ],
        ] {
            let mut command = Command::new("git");
            for name in REPO_LOCAL_ENV {
                command.env_remove(name);
            }
            let status = command.arg("-C").arg(&root).args(args).status().unwrap();
            assert!(status.success(), "git {args:?}");
        }
        (dir, RepoId::new(root))
    }

    #[test]
    fn blob_restarts_cat_file_after_it_stopped() {
        let (_dir, repo) = repo_with_a_file();
        let git = CliGitBackend::new(GitExe::probe(Path::new("git")).unwrap());
        let read = || {
            git.blob(&repo, BlobRev::Head, Path::new("a.md"), NO_LIMIT)
                .unwrap()
        };
        assert_eq!(read().as_deref(), Some(&b"a"[..]));

        let slot = git.blob_reader(&repo);
        lock(&slot).process.as_mut().unwrap().kill();
        assert_eq!(read().as_deref(), Some(&b"a"[..]));
        assert!(lock(&slot).process.is_some());
    }
}
