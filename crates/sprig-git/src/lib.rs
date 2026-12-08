//! Git for Sprigphora (TDD §10): the [`GitBackend`] trait, the git CLI
//! backend ([`CliGitBackend`]) and the `porcelain=v2` status parser.
//!
//! M3 has the read methods only (issue #121 Q2); M4 adds the write
//! methods and the write queue. The methods are sync: each one blocks
//! until git answers, so the caller runs them on the gpui background
//! executor (issue #121 Q1).
//!
//! This crate has no gpui dependency (TDD §2, rule 4).

#![forbid(unsafe_code)]

mod blob;
mod cli;
mod command;
mod find;
mod status;
mod types;

use std::{io, path::Path};

pub use cli::CliGitBackend;
pub use command::REPO_LOCAL_ENV;
pub use find::{
    FindOptions, GitExe, GitUnavailable, GitVersion, LOGIN_SHELL_TIMEOUT, MIN_GIT_VERSION,
    ProbeError, find_git,
};
pub use status::parse_status;
pub use types::{
    AheadBehind, BlobRev, BranchStatus, Change, Conflict, EntryKind, Head, RepoId, RepoInfo,
    RepoStatus, StatusEntry, SubmoduleState, Upstream,
};

/// The reason of [`GitError::Path`] for a relative path given to
/// [`GitBackend::discover`].
pub const NOT_ABSOLUTE: &str = "not an absolute path";

/// Reads the state of git repositories (TDD §10.1).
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
