//! The values that the backend gives: repositories, status and blob
//! revisions (TDD §10.1).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// A repository: the top folder of its work tree, as `git rev-parse
/// --show-toplevel` gives it (symbolic links resolved). Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId(Arc<Path>);

impl RepoId {
    /// The repository with its work tree at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(Arc::from(root.into()))
    }

    /// The top folder of the work tree.
    pub fn root(&self) -> &Path {
        &self.0
    }
}

/// A repository that [`discover`](crate::GitBackend::discover) found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RepoInfo {
    /// The repository (its work tree root).
    pub id: RepoId,
    /// The git folder: `<root>/.git`, or for a submodule or a linked work
    /// tree the folder that `.git` points to.
    pub git_dir: PathBuf,
}

/// The state of a repository: the branch and the changed files (G-2, G-3).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RepoStatus {
    /// The branch, its upstream and the commit of `HEAD`.
    pub branch: BranchStatus,
    /// The changed, unmerged and untracked files, in the order that git
    /// gives them: tracked entries in path order, then untracked ones in
    /// path order.
    pub entries: Vec<StatusEntry>,
    /// A merge or rebase that waits for the user, for example after a pull
    /// stopped with conflicts (#151 OQ-2). `None` when there is none.
    pub operation: Option<RepoOperation>,
}

/// A merge or rebase in progress: git waits for the user to resolve the
/// conflicts and go on, or to abort it (#151).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepoOperation {
    /// A merge (`MERGE_HEAD` in the git folder).
    Merge,
    /// A rebase (`rebase-merge/` or `rebase-apply/` in the git folder).
    Rebase,
}

/// The `# branch.*` lines of the status.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BranchStatus {
    /// The commit of `HEAD` (full hex id). `None` before the first commit.
    pub oid: Option<String>,
    /// The branch, or detached.
    pub head: Head,
    /// The upstream branch. `None` if the branch has none.
    pub upstream: Option<Upstream>,
}

/// What `HEAD` points to.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Head {
    /// A branch, by its short name (`main`). Also before the first commit.
    Branch(String),
    /// `HEAD` is a commit, not a branch.
    #[default]
    Detached,
}

/// The upstream of the branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    /// The short name, for example `origin/main`.
    pub name: String,
    /// Commits ahead and behind. `None` when the upstream branch is gone.
    pub ahead_behind: Option<AheadBehind>,
}

/// Commits on the branch that the upstream does not have, and the other
/// way round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AheadBehind {
    /// Commits only on the branch.
    pub ahead: u32,
    /// Commits only on the upstream.
    pub behind: u32,
}

/// One file in the status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    /// The path, relative to the repository root.
    pub path: PathBuf,
    /// What changed.
    pub kind: EntryKind,
}

/// The kind of a status entry: the line types of `porcelain=v2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A tracked file with changes (line type `1`).
    Ordinary {
        /// The change in the index (staged), against `HEAD`.
        index: Change,
        /// The change in the work tree (not staged), against the index.
        worktree: Change,
        /// Set when the entry is a submodule.
        submodule: Option<SubmoduleState>,
    },
    /// A renamed or copied file (line type `2`). One side is
    /// [`Change::Renamed`] or [`Change::Copied`]: the index for a staged
    /// rename, else the work tree (a rename of a file added with
    /// `git add -N`).
    Renamed {
        /// The change in the index, against `HEAD`.
        index: Change,
        /// The change in the work tree, against the index.
        worktree: Change,
        /// The path before the rename or copy, relative to the root.
        from: PathBuf,
        /// How similar the two files are, in percent.
        score: u8,
        /// Set when the entry is a submodule.
        submodule: Option<SubmoduleState>,
    },
    /// A file with a merge conflict (line type `u`).
    Unmerged {
        /// Which sides changed the file.
        conflict: Conflict,
        /// Set when the entry is a submodule.
        submodule: Option<SubmoduleState>,
    },
    /// A file that git does not track (line type `?`).
    Untracked,
    /// An ignored file (line type `!`). Only with `--ignored`, which the
    /// backend does not ask for in v1.0.
    Ignored,
}

/// The change of one side (index or work tree) of an entry: a letter of
/// the `XY` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// No change (`.`).
    Unmodified,
    /// Changed content (`M`).
    Modified,
    /// Changed file type, for example a file that is now a link (`T`).
    TypeChanged,
    /// New (`A`).
    Added,
    /// Deleted (`D`).
    Deleted,
    /// Renamed (`R`).
    Renamed,
    /// Copied (`C`).
    Copied,
}

/// The two sides of a merge conflict: the `XY` field of a `u` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// Deleted by both (`DD`).
    BothDeleted,
    /// Added by us (`AU`).
    AddedByUs,
    /// Deleted by them (`UD`).
    DeletedByThem,
    /// Added by them (`UA`).
    AddedByThem,
    /// Deleted by us (`DU`).
    DeletedByUs,
    /// Added by both (`AA`).
    BothAdded,
    /// Changed by both (`UU`).
    BothModified,
}

/// The state of a submodule entry: the `S<c><m><u>` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmoduleState {
    /// The submodule is at another commit.
    pub commit_changed: bool,
    /// The submodule has changes to tracked files.
    pub tracked_changes: bool,
    /// The submodule has untracked files.
    pub untracked_changes: bool,
}

/// Which version of a file [`blob`](crate::GitBackend::blob) reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlobRev {
    /// The file in the `HEAD` commit (`HEAD:path`).
    Head,
    /// The file in the index, stage 0 (`:path`).
    Index,
}

/// A branch that [`branches`](crate::GitBackend::branches) lists (G-16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// The short name: `main` for a local branch, `origin/main` for a
    /// remote-tracking branch.
    pub name: String,
    /// Local or remote-tracking.
    pub kind: BranchKind,
    /// The commit (full hex id).
    pub oid: String,
    /// The short name of the upstream of a local branch (`origin/main`).
    pub upstream: Option<String>,
    /// The committer date of the commit, in seconds since 1970 (UTC).
    pub date: i64,
    /// `HEAD` is this branch.
    pub current: bool,
}

/// Where a branch is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BranchKind {
    /// A branch in `refs/heads`.
    Local,
    /// A remote-tracking branch in `refs/remotes`.
    Remote,
}

/// A line of the progress of a remote command (`fetch`, `pull`, `push`):
/// git writes it to stderr with `--progress` (TDD §10.3, issue #147).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitProgress {
    /// A phase with its count, for example "Receiving objects:  45%
    /// (450/1000)". git sends a new one each time the count goes up.
    Phase {
        /// The phase as git names it, for example `Receiving objects`.
        name: String,
        /// The other side of the connection does this phase (the line
        /// starts with "remote: ").
        remote: bool,
        /// How far the phase is, 0 to 100. `None` when git knows no total
        /// ("Enumerating objects: 5").
        percent: Option<u8>,
        /// The phase is complete (", done.").
        done: bool,
    },
    /// Another line, as git wrote it: for example "From <url>", a ref that
    /// changed, a hint or an error.
    Text(String),
}
