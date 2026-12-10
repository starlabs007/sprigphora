//! Stage, unstage and discard (G-12, G-14, #148, TDD §9.4).
//!
//! A [`FileAction`] is what the Git panel (a row button, a group button,
//! Space, ⌘⌫) or the Git menu asks for: one kind of write on some files of
//! one repository. The workspace view asks the user first for a discard or
//! a move to the Trash ([`FileAction::confirm`]), runs the action in the
//! write queue of its [`GitStore`](crate::GitStore), and shows an alert
//! with git's text when it fails ([`ActionError`]).
//!
//! An untracked file has nothing to discard to: it goes to the Trash
//! (#148 OQ-4), through the [`Trash`] global. The app sets the macOS Trash;
//! tests set a fake.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{App, Global};
use sprig_git::{GitBackend, GitError, Refusal, RepoId};

use crate::{
    git_store::{GitGroup, PanelEntry},
    strings,
};

/// An alert that lists files shows at most this many; a last line counts
/// the others (#148 OQ-3).
pub const CONFIRM_MAX_LISTED_FILES: usize = 10;

/// Moves a file or folder (a full path) to the Trash. The error is the
/// text for the user.
pub type TrashFn = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

/// The Trash of the app (#148 OQ-4). Not set: a move to the Trash fails
/// with [`strings::GIT_NO_TRASH`].
#[derive(Clone)]
pub struct Trash(pub Arc<TrashFn>);

impl Global for Trash {}

/// What a [`FileAction`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileActionKind {
    /// Stage the files (a conflicted file is then resolved).
    Stage,
    /// Unstage the files.
    Unstage,
    /// Give the files the index version back: their work tree changes are
    /// lost.
    Discard,
    /// Move the untracked files to the Trash.
    Trash,
}

impl FileActionKind {
    /// The action of the row button (or of Space and ⌘⌫) of a file in
    /// `group`: stage or unstage (`discard` false), or discard.
    pub fn of_row(group: GitGroup, discard: bool) -> Option<Self> {
        Some(match (group, discard) {
            (GitGroup::Staged, false) => Self::Unstage,
            (GitGroup::Staged | GitGroup::Conflicts, true) => return None,
            (GitGroup::Conflicts | GitGroup::Changes | GitGroup::Untracked, false) => Self::Stage,
            (GitGroup::Changes, true) => Self::Discard,
            (GitGroup::Untracked, true) => Self::Trash,
        })
    }

    /// The title of the error alert.
    fn failed(self) -> &'static str {
        match self {
            Self::Stage => strings::GIT_STAGE_FAILED,
            Self::Unstage => strings::GIT_UNSTAGE_FAILED,
            Self::Discard => strings::GIT_DISCARD_FAILED,
            Self::Trash => strings::GIT_TRASH_FAILED,
        }
    }
}

/// A write on some files of one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileAction {
    /// What to do.
    pub kind: FileActionKind,
    /// The repository.
    pub repo: RepoId,
    /// The rows of the files.
    pub files: Vec<PanelEntry>,
}

/// The texts of a confirm alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// The question.
    pub message: String,
    /// The files (more than one), then what the user must know.
    pub detail: String,
    /// The button that runs the action.
    pub button: &'static str,
}

impl FileAction {
    /// The paths to give git, relative to the root: also the old path of
    /// a staged rename.
    pub fn git_paths(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .flat_map(PanelEntry::git_paths)
            .map(Path::to_path_buf)
            .collect()
    }

    /// The paths of the rows, relative to the root: they show as pending
    /// until the next status.
    fn row_paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|file| file.path.clone()).collect()
    }

    /// The confirm alert, for an action that loses data (G-14): a discard,
    /// or a move to the Trash. `None` for stage and unstage.
    pub fn confirm(&self) -> Option<Confirm> {
        let (one, many, last, button) = match self.kind {
            FileActionKind::Stage | FileActionKind::Unstage => return None,
            FileActionKind::Discard => (
                strings::git_discard_file as fn(&str) -> String,
                strings::git_discard_files as fn(usize) -> String,
                strings::GIT_DISCARD_DETAIL,
                strings::GIT_DISCARD,
            ),
            FileActionKind::Trash => (
                strings::git_trash_file as fn(&str) -> String,
                strings::git_trash_files as fn(usize) -> String,
                strings::GIT_TRASH_FILES_DETAIL,
                strings::GIT_MOVE_TO_TRASH,
            ),
        };
        Some(match self.files.as_slice() {
            [file] => Confirm {
                message: one(&file.name),
                detail: match self.kind {
                    FileActionKind::Trash => strings::GIT_TRASH_DETAIL.to_owned(),
                    _ => last.to_owned(),
                },
                button,
            },
            files => {
                let mut lines: Vec<String> = files
                    .iter()
                    .take(CONFIRM_MAX_LISTED_FILES)
                    .map(|file| file.path.display().to_string())
                    .collect();
                if let Some(more) = files.len().checked_sub(CONFIRM_MAX_LISTED_FILES)
                    && more > 0
                {
                    lines.push(strings::git_more_files(more));
                }
                lines.push(String::new());
                lines.push(last.to_owned());
                Confirm {
                    message: many(files.len()),
                    detail: lines.join("\n"),
                    button,
                }
            }
        })
    }

    /// The write, for [`GitStore::write_files`](crate::GitStore::write_files):
    /// the paths that show as pending, and the work to run on the
    /// background executor.
    pub fn into_write(self, cx: &App) -> (RepoId, Vec<PathBuf>, WriteOp) {
        let paths = self.git_paths();
        let rows = self.row_paths();
        let repo = self.repo.clone();
        let op: WriteOp = match self.kind {
            FileActionKind::Stage => Box::new(move |git| git.stage(&repo, &paths).map(Ok)),
            FileActionKind::Unstage => Box::new(move |git| git.unstage(&repo, &paths).map(Ok)),
            FileActionKind::Discard => Box::new(move |git| git.discard(&repo, &paths).map(Ok)),
            FileActionKind::Trash => {
                let trash = cx.try_global::<Trash>().map(|trash| trash.0.clone());
                Box::new(move |_| {
                    let Some(trash) = trash else {
                        return Ok(Err(strings::GIT_NO_TRASH.to_owned()));
                    };
                    // One at a time: the files before a failure are in the
                    // Trash, and the status shows it.
                    Ok(paths
                        .iter()
                        .try_for_each(|path| trash(&repo.root().join(path))))
                })
            }
        };
        (self.repo, rows, op)
    }
}

/// The work of a [`FileAction`] on the background executor. The inner
/// error is a failed move to the Trash.
pub type WriteOp =
    Box<dyn FnOnce(&dyn GitBackend) -> Result<Result<(), String>, GitError> + Send + 'static>;

/// Why a [`FileAction`] failed.
#[derive(Debug)]
pub enum ActionError {
    /// git failed.
    Git(GitError),
    /// The move to the Trash failed, with the reason.
    Trash(String),
}

impl ActionError {
    /// The result of a [`WriteOp`] as one error.
    pub fn from_result(result: Result<Result<(), String>, GitError>) -> Result<(), Self> {
        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(reason)) => Err(Self::Trash(reason)),
            Err(err) => Err(Self::Git(err)),
        }
    }

    /// Whether the user must see this error. A write that stopped because
    /// its window closed has no one to tell.
    pub fn shows(&self) -> bool {
        !matches!(self, Self::Git(GitError::Cancelled))
    }

    /// The error alert of `kind`: its title, and its detail (a hint for a
    /// known reason, then git's text).
    pub fn alert(&self, kind: FileActionKind) -> (&'static str, String) {
        let detail = match self {
            Self::Trash(reason) => reason.clone(),
            Self::Git(err) => error_detail(err),
        };
        (kind.failed(), detail)
    }
}

/// The detail of an error alert of a git write: a hint for a known reason,
/// then git's text.
pub fn error_detail(err: &GitError) -> String {
    match err {
        GitError::Refused {
            reason, message, ..
        } => match hint(*reason) {
            Some(hint) => format!("{hint}\n\n{message}"),
            None => message.clone(),
        },
        GitError::Failed { stderr, .. } => stderr.clone(),
        err => err.to_string(),
    }
}

/// The hint for a known reason of a refused write: stage, unstage,
/// discard, commit (#149), branches (#150), fetch, pull and push (#151). A
/// branch that is not merged has its own alert (Delete Anyway).
fn hint(reason: Refusal) -> Option<&'static str> {
    match reason {
        Refusal::AuthFailed => Some(strings::GIT_HINT_AUTH_FAILED),
        Refusal::HostKeyUnknown => Some(strings::GIT_HINT_HOST_KEY_UNKNOWN),
        Refusal::RemoteNotFound => Some(strings::GIT_HINT_REMOTE_NOT_FOUND),
        Refusal::PushRejected => Some(strings::GIT_HINT_PUSH_REJECTED),
        Refusal::Conflicts => Some(strings::GIT_HINT_CONFLICTS),
        Refusal::Diverged => Some(strings::GIT_HINT_DIVERGED),
        Refusal::NoUpstream => Some(strings::GIT_HINT_NO_UPSTREAM),
        Refusal::NoPushRemote => Some(strings::GIT_HINT_NO_PUSH_REMOTE),
        Refusal::LocalChanges => Some(strings::GIT_HINT_LOCAL_CHANGES),
        Refusal::BranchExists => Some(strings::GIT_HINT_BRANCH_EXISTS),
        Refusal::InvalidName => Some(strings::GIT_HINT_INVALID_NAME),
        Refusal::Locked => Some(strings::GIT_HINT_LOCKED),
        Refusal::NoIdentity => Some(strings::GIT_HINT_NO_IDENTITY),
        Refusal::HookFailed => Some(strings::GIT_HINT_HOOK_FAILED),
        Refusal::NothingToCommit => Some(strings::GIT_HINT_NOTHING_TO_COMMIT),
        Refusal::NothingToAmend => Some(strings::GIT_HINT_NOTHING_TO_AMEND),
        Refusal::EmptyMessage => Some(strings::GIT_HINT_EMPTY_MESSAGE),
        Refusal::NotMerged => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str) -> PanelEntry {
        let path = PathBuf::from(path);
        PanelEntry {
            name: path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
                .into(),
            folder: String::new().into(),
            path,
            badge: crate::Badge::Modified,
            from: None,
        }
    }

    fn action(kind: FileActionKind, files: Vec<PanelEntry>) -> FileAction {
        FileAction {
            kind,
            repo: RepoId::new("/w"),
            files,
        }
    }

    #[test]
    fn each_group_has_its_row_actions() {
        use FileActionKind::*;
        let cases = [
            (GitGroup::Conflicts, Some(Stage), None),
            (GitGroup::Staged, Some(Unstage), None),
            (GitGroup::Changes, Some(Stage), Some(Discard)),
            (GitGroup::Untracked, Some(Stage), Some(Trash)),
        ];
        for (group, toggle, discard) in cases {
            assert_eq!(FileActionKind::of_row(group, false), toggle, "{group:?}");
            assert_eq!(FileActionKind::of_row(group, true), discard, "{group:?}");
        }
    }

    #[test]
    fn a_staged_rename_gives_both_paths() {
        let mut renamed = row("new.md");
        renamed.from = Some(PathBuf::from("old.md"));
        let action = action(FileActionKind::Unstage, vec![renamed, row("b.md")]);
        assert_eq!(
            action.git_paths(),
            ["new.md", "old.md", "b.md"].map(PathBuf::from)
        );
        assert_eq!(action.row_paths(), ["new.md", "b.md"].map(PathBuf::from));
    }

    #[test]
    fn only_discard_and_trash_ask_first() {
        let one = |kind| action(kind, vec![row("docs/a.md")]).confirm();
        assert_eq!(one(FileActionKind::Stage), None);
        assert_eq!(one(FileActionKind::Unstage), None);
        assert_eq!(
            one(FileActionKind::Discard),
            Some(Confirm {
                message: "Discard changes to \u{201C}a.md\u{201D}?".into(),
                detail: strings::GIT_DISCARD_DETAIL.into(),
                button: strings::GIT_DISCARD,
            })
        );
        assert_eq!(
            one(FileActionKind::Trash),
            Some(Confirm {
                message: "Move \u{201C}a.md\u{201D} to the Trash?".into(),
                detail: strings::GIT_TRASH_DETAIL.into(),
                button: strings::GIT_MOVE_TO_TRASH,
            })
        );
    }

    #[test]
    fn a_confirm_for_many_files_lists_some_and_counts_the_rest() {
        let files: Vec<PanelEntry> = (0..CONFIRM_MAX_LISTED_FILES + 2)
            .map(|ix| row(&format!("d/{ix}.md")))
            .collect();
        let confirm = action(FileActionKind::Discard, files).confirm().unwrap();
        assert_eq!(confirm.message, "Discard changes to 12 files?");
        let lines: Vec<&str> = confirm.detail.lines().collect();
        assert_eq!(lines[0], "d/0.md");
        assert_eq!(lines[CONFIRM_MAX_LISTED_FILES - 1], "d/9.md");
        assert_eq!(lines[CONFIRM_MAX_LISTED_FILES], "and 2 more files");
        assert_eq!(lines.last(), Some(&strings::GIT_DISCARD_DETAIL));

        let two = action(FileActionKind::Trash, vec![row("a.md"), row("b.md")]);
        let confirm = two.confirm().unwrap();
        assert_eq!(confirm.message, "Move 2 files to the Trash?");
        assert_eq!(
            confirm.detail,
            format!("a.md\nb.md\n\n{}", strings::GIT_TRASH_FILES_DETAIL)
        );
    }

    #[test]
    fn error_alerts_give_the_hint_and_gits_text() {
        let locked = ActionError::Git(GitError::Refused {
            command: "add",
            reason: Refusal::Locked,
            message: "fatal: Unable to create '.git/index.lock': File exists.".into(),
        });
        let (title, detail) = locked.alert(FileActionKind::Stage);
        assert_eq!(title, strings::GIT_STAGE_FAILED);
        assert_eq!(
            detail,
            format!(
                "{}\n\nfatal: Unable to create '.git/index.lock': File exists.",
                strings::GIT_HINT_LOCKED
            )
        );
        let failed = ActionError::Git(GitError::Failed {
            command: "restore",
            status: "exit status: 1".into(),
            stderr: "error: pathspec did not match".into(),
        });
        assert_eq!(
            failed.alert(FileActionKind::Discard),
            (
                strings::GIT_DISCARD_FAILED,
                "error: pathspec did not match".into()
            )
        );
        let trash = ActionError::Trash("no permission".into());
        assert_eq!(
            trash.alert(FileActionKind::Trash),
            (strings::GIT_TRASH_FAILED, "no permission".into())
        );
        assert!(!ActionError::Git(GitError::Cancelled).shows());
        assert!(trash.shows());
    }
}
