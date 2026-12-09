//! Git for Sprigphora (TDD §10): the [`GitBackend`] trait, the git CLI
//! backend ([`CliGitBackend`]) and the `porcelain=v2` status parser.
//!
//! The read methods came in M3 (issue #121); M4 adds the local write
//! methods and the per-repository write queue (issue #146). The methods
//! are sync: each one blocks until git answers, so the caller runs them on
//! the gpui background executor (issue #121 Q1).
//!
//! This crate has no gpui dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]

mod blob;
mod branches;
mod cli;
mod command;
mod find;
mod queue;
mod status;
mod types;
mod write;

use std::{
    io,
    path::{Path, PathBuf},
};

pub use cli::CliGitBackend;
pub use command::REPO_LOCAL_ENV;
pub use find::{
    FindOptions, GitExe, GitUnavailable, GitVersion, LOGIN_SHELL_TIMEOUT, MIN_GIT_VERSION,
    ProbeError, find_git,
};
pub use status::parse_status;
pub use types::{
    AheadBehind, BlobRev, Branch, BranchKind, BranchStatus, Change, Conflict, EntryKind, Head,
    RepoId, RepoInfo, RepoStatus, StatusEntry, SubmoduleState, Upstream,
};

/// The reason of [`GitError::Path`] for a relative path given to
/// [`GitBackend::discover`].
pub const NOT_ABSOLUTE: &str = "not an absolute path";

/// Reads and changes git repositories (TDD §10.1).
///
/// Implementations: [`CliGitBackend`] (the git CLI) and `FakeGitBackend`
/// in `sprig-test-support` (state in memory, for UI tests).
pub trait GitBackend: Send + Sync {
    /// The repository that holds `path` (an absolute folder or file path;
    /// a relative one is [`GitError::Path`]). `None` if no repository
    /// holds it. Nested repositories and submodules are
    /// repositories of their own (G-1).
    fn discover(&self, path: &Path) -> Result<Option<RepoInfo>, GitError>;

    /// The branch and the changed files of `repo` (G-2, G-3).
    fn status(&self, repo: &RepoId) -> Result<RepoStatus, GitError>;

    /// The bytes of the file at `path` (relative to the root of `repo`) in
    /// `HEAD` or in the index. `None` if that version has no such file. A
    /// file over `max_bytes` is [`GitError::TooLarge`]: the caller sets the
    /// limit (for example from the large-file settings).
    fn blob(
        &self,
        repo: &RepoId,
        rev: BlobRev,
        path: &Path,
        max_bytes: u64,
    ) -> Result<Option<Vec<u8>>, GitError>;

    /// Forget all cached [`discover`](Self::discover) results, for example
    /// after a `.git` folder was made or deleted. The next `discover` asks
    /// again. Backends with no cache do nothing.
    fn clear_discovered(&self) {}

    /// Stage `paths` (relative to the root of `repo`): changed, deleted,
    /// untracked and conflicted files (a staged conflict is resolved)
    /// (G-12). No paths: nothing runs.
    fn stage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;

    /// Unstage `paths`: the index gets the `HEAD` version back (no `HEAD`:
    /// the files leave the index). The work tree does not change. For a
    /// staged rename, give both paths (G-12).
    fn unstage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;

    /// Discard the work tree changes of the tracked files `paths`: they
    /// get the index version back. The index does not change. Untracked
    /// files are not for this method: the UI moves them to the Trash
    /// (G-14). The caller asks the user first.
    fn discard(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;

    /// Commit the staged changes with `message`, as the user typed it. With
    /// `amend`, replace the last commit (with nothing staged: only its
    /// message). git runs the hooks and signs as the user's config says
    /// (G-15).
    fn commit(&self, repo: &RepoId, message: &str, amend: bool) -> Result<(), GitError>;

    /// The message of the `HEAD` commit, for amend. `None` before the first
    /// commit.
    fn last_commit_message(&self, repo: &RepoId) -> Result<Option<String>, GitError>;

    /// The local branches, then the remote-tracking branches, each newest
    /// commit first (G-16). No symbolic refs (`origin/HEAD`).
    fn branches(&self, repo: &RepoId) -> Result<Vec<Branch>, GitError>;

    /// Make the local branch `name` at `HEAD` and switch to it (G-16).
    fn create_branch(&self, repo: &RepoId, name: &str) -> Result<(), GitError>;

    /// Switch to the branch `name`. A [`BranchKind::Remote`] name
    /// (`origin/x`) makes a local branch that tracks it, as `git switch
    /// --track` does (G-16).
    fn switch_branch(&self, repo: &RepoId, name: &str, kind: BranchKind) -> Result<(), GitError>;

    /// Delete the local branch `name`. Without `force`, git refuses a
    /// branch that is not merged ([`Refusal::NotMerged`]); the UI asks the
    /// user, then calls again with `force` (G-16).
    fn delete_branch(&self, repo: &RepoId, name: &str, force: bool) -> Result<(), GitError>;
}

/// Why git refused a write: the cases that the UI explains with a hint
/// (issue #146 OQ-2). git's own text is in [`GitError::Refused`] too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A lock file exists (`index.lock`, a ref lock): another git command
    /// runs, or one stopped and left it.
    Locked,
    /// Nothing is staged.
    NothingToCommit,
    /// Amend before the first commit.
    NothingToAmend,
    /// The commit message is empty.
    EmptyMessage,
    /// git has no user name or email.
    NoIdentity,
    /// A `pre-commit` or `commit-msg` hook stopped the commit (its output
    /// is the message).
    HookFailed,
    /// Local changes (or untracked files) would be overwritten by the
    /// switch.
    LocalChanges,
    /// The branch to delete is not merged.
    NotMerged,
    /// A branch with that name exists.
    BranchExists,
    /// The name is not a valid branch name.
    InvalidName,
}

/// A git command failed.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// git did not start, or reading its output failed.
    #[error("git {command}: {source}")]
    Io {
        /// The git subcommand, for example `status`.
        command: &'static str,
        /// The cause.
        source: io::Error,
    },
    /// git ended with an error.
    #[error("git {command} failed ({status}): {stderr}")]
    Failed {
        /// The git subcommand, for example `status`.
        command: &'static str,
        /// The exit status, as text.
        status: String,
        /// What git wrote to stderr, trimmed.
        stderr: String,
    },
    /// The output of git is not in the expected form.
    #[error("git {command}: unexpected output: {reason}")]
    Parse {
        /// The git subcommand, for example `status`.
        command: &'static str,
        /// What is wrong.
        reason: String,
    },
    /// The file is larger than the limit of the caller.
    #[error("{} is {size} bytes, over the limit of {max_bytes}", path.display())]
    TooLarge {
        /// The path, relative to the repository root.
        path: std::path::PathBuf,
        /// The size of the file in bytes.
        size: u64,
        /// The limit.
        max_bytes: u64,
    },
    /// git refused a write for a known reason.
    #[error("git {command}: {message}")]
    Refused {
        /// The git subcommand, for example `commit`.
        command: &'static str,
        /// The reason.
        reason: Refusal,
        /// What git wrote (stderr, then stdout), trimmed.
        message: String,
    },
    /// The command was stopped before it ended, for example because the
    /// window that asked for it closed.
    #[error("the git command was stopped")]
    Cancelled,
    /// The path cannot be given to git, for example a path with a line
    /// break for `cat-file --batch`, or a path outside the repository.
    #[error("git cannot use the path {path:?}: {reason}")]
    Path {
        /// The path.
        path: std::path::PathBuf,
        /// Why not.
        reason: &'static str,
    },
}
