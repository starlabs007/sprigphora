//! [`CliGitBackend`]: the git CLI behind [`GitBackend`] (TDD §10).

use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard},
};

use crate::{
    BlobRev, Branch, BranchKind, CancelHandle, GitBackend, GitError, GitExe, GitProgress,
    NOT_ABSOLUTE, Refusal, RepoId, RepoInfo, RepoStatus,
    blob::{Answer, CatFile, object_name},
    branches::{BRANCHES, parse_branches},
    command::{
        ADD, BRANCH, CAT_FILE, COMMIT, CONFIG, FETCH, FOR_EACH_REF, LOG, MERGE, PULL, PUSH, REBASE,
        REMOTE, RESET, RESTORE, REV_PARSE, STATUS, SWITCH, SYMBOLIC_REF, read_command, refused,
        run, run_optional, run_remote, run_write, with_env, write_command,
    },
    queue::WriteQueue,
    remote::{
        BRANCH_REF_PREFIX, CONFIG_GET, CONFIG_MISSING, FETCH_ARGS, HEAD_REF, PULL_ARGS, PUSH_ARGS,
        PUSH_DEFAULT_KEY, PUSH_HEAD, REMOTES, SET_UPSTREAM, push_remote, push_remote_key,
        upstream_key,
    },
    status::{operation, parse_status},
    write::{
        ABORT_MERGE, ABORT_REBASE, AMEND, COMMIT_ARGS, CREATE_BRANCH, DELETE_BRANCH, DISCARD,
        FORCE_DELETE_BRANCH, HAS_HEAD, LAST_MESSAGE, STAGE, SWITCH_LOCAL, SWITCH_REMOTE, UNSTAGE,
        check_branch_name, pathspec_input, with_paths_on_stdin,
    },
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
/// process each). The writes of one repository run one at a time, in the
/// order they came (TDD §10.3).
pub struct CliGitBackend {
    git: GitExe,
    /// Discovery results by folder (TDD §10.4).
    discovered: Mutex<HashMap<PathBuf, Option<RepoInfo>>>,
    blob_readers: Mutex<HashMap<RepoId, BlobReaderSlot>>,
    writes: WriteQueue,
    /// Extra environment of each command (not of `cat-file`).
    env: Vec<(OsString, OsString)>,
}

impl CliGitBackend {
    /// A backend that runs `git` (from [`find_git`](crate::find_git)).
    pub fn new(git: GitExe) -> Self {
        Self {
            git,
            discovered: Mutex::default(),
            blob_readers: Mutex::default(),
            writes: WriteQueue::default(),
            env: Vec::new(),
        }
    }

    /// Set the variable `name` for each command (not for the `cat-file`
    /// blob reader). Tests use it for a home folder with no user config
    /// and a fixed author; the app sets nothing.
    pub fn with_env(mut self, name: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    /// The git that this backend runs.
    pub fn git(&self) -> &GitExe {
        &self.git
    }

    /// Stop the `cat-file` process of `repo`, for example when its window
    /// closes. A later blob starts a new one.
    pub fn forget(&self, repo: &RepoId) {
        lock(&self.blob_readers).remove(repo);
    }

    /// A read command in `dir` with the extra environment.
    fn read<I, S>(&self, dir: &Path, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        with_env(read_command(&self.git.path, dir, args), &self.env)
    }

    /// Run a write command in `repo` through its queue, with `input` on
    /// stdin.
    fn write(
        &self,
        repo: &RepoId,
        name: &'static str,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<(), GitError> {
        let command = with_env(write_command(&self.git.path, repo.root(), args), &self.env);
        self.writes
            .run(repo, || run_write(name, command, input))
            .map(drop)
    }

    /// Run the write `args` (a command that reads paths from stdin) for
    /// `paths`. No paths: nothing runs (an empty list would mean all files
    /// to some commands).
    fn write_paths(
        &self,
        repo: &RepoId,
        name: &'static str,
        args: &[&'static str],
        paths: &[PathBuf],
    ) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let input = pathspec_input(paths)?;
        self.write(repo, name, &with_paths_on_stdin(args), Some(&input))
    }

    /// Run the remote command `args` in `repo` through its queue (a pull
    /// changes the index and the work tree; a fetch or a push changes refs).
    /// `args` is made in the queue, when the command's turn comes.
    fn remote(
        &self,
        repo: &RepoId,
        name: &'static str,
        args: impl FnOnce() -> Result<Vec<String>, GitError>,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        self.writes.run(repo, || {
            if cancel.is_cancelled() {
                return Err(GitError::Cancelled);
            }
            let command = with_env(
                write_command(&self.git.path, repo.root(), args()?),
                &self.env,
            );
            run_remote(name, command, progress, cancel).map(drop)
        })
    }

    /// The config value `key` of `repo`; `None` when it is not set.
    fn config(&self, repo: &RepoId, key: &str) -> Result<Option<String>, GitError> {
        let args = CONFIG_GET.iter().copied().chain([key]);
        Ok(
            run_optional(CONFIG, self.read(repo.root(), args), CONFIG_MISSING)?
                .map(|value| String::from_utf8_lossy(&value).trim_end().to_owned()),
        )
    }

    /// The arguments of a push: with `-u <remote> HEAD` when the current
    /// branch has no upstream (#147 OQ-2). Detached `HEAD`: a plain push,
    /// and git says why it cannot.
    fn push_args(&self, repo: &RepoId) -> Result<Vec<String>, GitError> {
        let mut args = owned(PUSH_ARGS);
        let head = run_optional(
            SYMBOLIC_REF,
            self.read(repo.root(), HEAD_REF),
            CONFIG_MISSING,
        )?
        .map(|head| String::from_utf8_lossy(&head).trim_end().to_owned());
        let Some(branch) = head
            .as_deref()
            .and_then(|head| head.strip_prefix(BRANCH_REF_PREFIX))
        else {
            return Ok(args);
        };
        if self.config(repo, &upstream_key(branch))?.is_some() {
            return Ok(args);
        }
        let remotes = String::from_utf8_lossy(&run(REMOTE, self.read(repo.root(), REMOTES))?)
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let remote = push_remote(
            self.config(repo, &push_remote_key(branch))?,
            self.config(repo, PUSH_DEFAULT_KEY)?,
            &remotes,
        )
        .map_err(|message| refused(PUSH, Refusal::NoPushRemote, &message, ""))?;
        args.extend([SET_UPSTREAM.to_owned(), remote, PUSH_HEAD.to_owned()]);
        Ok(args)
    }

    fn discover_folder(&self, folder: &Path) -> Result<Option<RepoInfo>, GitError> {
        let name = REV_PARSE;
        let stdout = match run(name, self.read(folder, DISCOVER_ARGS)) {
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
        let stdout = run(name, self.read(repo.root(), INDEX_PATH_ARGS))?;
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
        let stdout = run(STATUS, self.read(repo.root(), STATUS_ARGS))?;
        let mut status = parse_status(&stdout)?;
        // The git folder comes from the discovery cache: no command after
        // the first status (P-7). A linked work tree has its own folder,
        // with its own merge or rebase. A failed lookup does not fail the
        // status: the files and the branch matter more than the bar
        // (#161 review).
        status.operation = match self.discover(repo.root()) {
            Ok(found) => found.and_then(|info| operation(&info.git_dir)),
            Err(err) => {
                tracing::debug!(repo = %repo.root().display(), %err, "git folder lookup failed");
                None
            }
        };
        Ok(status)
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

    fn clear_discovered(&self) {
        lock(&self.discovered).clear();
    }

    fn stage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        self.write_paths(repo, ADD, STAGE, paths)
    }

    fn unstage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        self.write_paths(repo, RESET, UNSTAGE, paths)
    }

    fn discard(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError> {
        self.write_paths(repo, RESTORE, DISCARD, paths)
    }

    fn commit(&self, repo: &RepoId, message: &str, amend: bool) -> Result<(), GitError> {
        let mut args = COMMIT_ARGS.to_vec();
        if amend {
            args.push(AMEND);
        }
        self.write(repo, COMMIT, &args, Some(message.as_bytes()))
    }

    fn last_commit_message(&self, repo: &RepoId) -> Result<Option<String>, GitError> {
        match run(REV_PARSE, self.read(repo.root(), HAS_HEAD)) {
            Ok(_) => {}
            // `-q --verify` fails with no output when there is no commit.
            Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => return Ok(None),
            Err(err) => return Err(err),
        }
        let stdout = run(LOG, self.read(repo.root(), LAST_MESSAGE))?;
        Ok(Some(String::from_utf8_lossy(&stdout).into_owned()))
    }

    fn branches(&self, repo: &RepoId) -> Result<Vec<Branch>, GitError> {
        parse_branches(&run(FOR_EACH_REF, self.read(repo.root(), BRANCHES))?)
    }

    fn create_branch(&self, repo: &RepoId, name: &str) -> Result<(), GitError> {
        check_branch_name(SWITCH, name)?;
        self.write(repo, SWITCH, &[CREATE_BRANCH, &[name]].concat(), None)
    }

    fn switch_branch(&self, repo: &RepoId, name: &str, kind: BranchKind) -> Result<(), GitError> {
        check_branch_name(SWITCH, name)?;
        let args = match kind {
            BranchKind::Local => SWITCH_LOCAL,
            BranchKind::Remote => SWITCH_REMOTE,
        };
        self.write(repo, SWITCH, &[args, &[name]].concat(), None)
    }

    fn delete_branch(&self, repo: &RepoId, name: &str, force: bool) -> Result<(), GitError> {
        check_branch_name(BRANCH, name)?;
        let args = if force {
            FORCE_DELETE_BRANCH
        } else {
            DELETE_BRANCH
        };
        self.write(repo, BRANCH, &[args, &[name]].concat(), None)
    }

    fn fetch(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        self.remote(repo, FETCH, || Ok(owned(FETCH_ARGS)), progress, cancel)
    }

    fn pull(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        self.remote(repo, PULL, || Ok(owned(PULL_ARGS)), progress, cancel)
    }

    fn push(
        &self,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        self.remote(repo, PUSH, || self.push_args(repo), progress, cancel)
    }

    fn abort_merge(&self, repo: &RepoId) -> Result<(), GitError> {
        self.write(repo, MERGE, ABORT_MERGE, None)
    }

    fn abort_rebase(&self, repo: &RepoId) -> Result<(), GitError> {
        self.write(repo, REBASE, ABORT_REBASE, None)
    }
}

/// `args` as owned strings.
fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// A path from raw bytes.
fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

/// Lock `mutex`; a panic in another thread does not make the data bad
/// (maps of results and processes, queue tickets).
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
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
