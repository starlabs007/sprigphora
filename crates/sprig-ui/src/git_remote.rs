//! Fetch, pull and push in the UI (G-17, G-18, #151, TDD §9.4).
//!
//! [`RemoteKind`] is the command; [`RemoteProgress`] is what the status bar
//! and the Git panel section title show while it runs. [`RemoteOps`] keeps
//! the running command of each repository with its [`CancelHandle`]: one
//! remote command per repository at a time (#151). The
//! [`GitStore`](crate::GitStore) starts the command in the write queue of
//! the repository ([`GitStore::start_remote`](crate::GitStore::start_remote))
//! and feeds git's progress lines to [`RemoteOps::progress`] on the UI
//! thread. Nothing here runs on a timer: the state changes only when git
//! writes a line or the command ends (P-8, TDD §11.3).

use std::collections::HashMap;

use sprig_git::{CancelHandle, GitBackend, GitError, GitProgress, RepoId};

use crate::strings;

/// A remote command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RemoteKind {
    /// `git fetch`.
    Fetch,
    /// `git pull`.
    Pull,
    /// `git push`.
    Push,
}

impl RemoteKind {
    /// All of them, in the order of the menus and buttons.
    pub const ALL: [Self; 3] = [Self::Fetch, Self::Pull, Self::Push];

    /// The menu item and button label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fetch => strings::MENU_FETCH,
            Self::Pull => strings::MENU_PULL,
            Self::Push => strings::MENU_PUSH,
        }
    }

    /// The status bar text while the command runs ("Pulling…").
    pub fn running(self) -> &'static str {
        match self {
            Self::Fetch => strings::GIT_FETCHING,
            Self::Pull => strings::GIT_PULLING,
            Self::Push => strings::GIT_PUSHING,
        }
    }

    /// The title of the error alert.
    pub fn failed(self) -> &'static str {
        match self {
            Self::Fetch => strings::GIT_FETCH_FAILED,
            Self::Pull => strings::GIT_PULL_FAILED,
            Self::Push => strings::GIT_PUSH_FAILED,
        }
    }

    /// Run the command on `repo` (on the background executor).
    pub(crate) fn run(
        self,
        git: &dyn GitBackend,
        repo: &RepoId,
        progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle,
    ) -> Result<(), GitError> {
        match self {
            Self::Fetch => git.fetch(repo, progress, cancel),
            Self::Pull => git.pull(repo, progress, cancel),
            Self::Push => git.push(repo, progress, cancel),
        }
    }
}

/// The state of a running remote command, as the UI shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteProgress {
    /// The command.
    pub kind: RemoteKind,
    /// The percent of git's current phase ("Receiving objects: 45%").
    /// `None` before the first phase with a percent, and in a phase with
    /// no total ("Enumerating objects: 5").
    pub percent: Option<u8>,
    /// The user asked to stop it: git gets `SIGTERM` and stops soon.
    pub cancelling: bool,
}

impl RemoteProgress {
    /// A command that has just started.
    pub fn new(kind: RemoteKind) -> Self {
        Self {
            kind,
            percent: None,
            cancelling: false,
        }
    }

    /// The status bar text: "Pulling… 45%", or "Stopping…" after a cancel.
    pub fn text(&self) -> String {
        if self.cancelling {
            return strings::GIT_CANCELLING.to_owned();
        }
        strings::git_remote_progress(self.kind.running(), self.percent)
    }

    /// Take a progress line of git. `true` when the text changed: git
    /// writes a line for each percent, and other lines change nothing.
    pub fn apply(&mut self, line: &GitProgress) -> bool {
        let GitProgress::Phase { percent, .. } = line else {
            return false;
        };
        let changed = self.percent != *percent;
        self.percent = *percent;
        changed && !self.cancelling
    }
}

/// A remote command that runs.
struct RemoteOp {
    progress: RemoteProgress,
    cancel: CancelHandle,
}

/// The running remote command of each repository of a window: at most one
/// per repository.
#[derive(Default)]
pub(crate) struct RemoteOps {
    ops: HashMap<RepoId, RemoteOp>,
}

impl RemoteOps {
    /// The state of the command of `repo`, if one runs.
    pub(crate) fn get(&self, repo: &RepoId) -> Option<RemoteProgress> {
        self.ops.get(repo).map(|op| op.progress)
    }

    /// Mark a `kind` command of `repo` as running, and give the handle that
    /// stops it. `None` when a command of `repo` runs already.
    pub(crate) fn start(&mut self, repo: &RepoId, kind: RemoteKind) -> Option<CancelHandle> {
        if self.ops.contains_key(repo) {
            return None;
        }
        let cancel = CancelHandle::new();
        self.ops.insert(
            repo.clone(),
            RemoteOp {
                progress: RemoteProgress::new(kind),
                cancel: cancel.clone(),
            },
        );
        Some(cancel)
    }

    /// A progress line of the command of `repo`. `true` when what the UI
    /// shows changed.
    pub(crate) fn progress(&mut self, repo: &RepoId, line: &GitProgress) -> bool {
        self.ops
            .get_mut(repo)
            .is_some_and(|op| op.progress.apply(line))
    }

    /// Stop the command of `repo`. `true` when one runs and was not
    /// stopped before.
    pub(crate) fn cancel(&mut self, repo: &RepoId) -> bool {
        let Some(op) = self.ops.get_mut(repo).filter(|op| !op.progress.cancelling) else {
            return false;
        };
        op.progress.cancelling = true;
        op.cancel.cancel();
        true
    }

    /// The command of `repo` ended.
    pub(crate) fn end(&mut self, repo: &RepoId) {
        self.ops.remove(repo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(percent: Option<u8>) -> GitProgress {
        GitProgress::Phase {
            name: "Receiving objects".into(),
            remote: false,
            percent,
            done: false,
        }
    }

    #[test]
    fn progress_shows_the_percent_of_the_current_phase() {
        let mut progress = RemoteProgress::new(RemoteKind::Pull);
        assert_eq!(progress.text(), "Pulling\u{2026}");
        assert!(progress.apply(&phase(Some(45))));
        assert_eq!(progress.text(), "Pulling\u{2026} 45%");
        // The same percent, and a text line: nothing to draw.
        assert!(!progress.apply(&phase(Some(45))));
        assert!(!progress.apply(&GitProgress::Text("From /tmp/origin".into())));
        // A phase with no total.
        assert!(progress.apply(&phase(None)));
        assert_eq!(progress.text(), "Pulling\u{2026}");
    }

    #[test]
    fn one_command_per_repository_and_cancel_once() {
        let repo = RepoId::new("/w");
        let mut ops = RemoteOps::default();
        let cancel = ops.start(&repo, RemoteKind::Fetch).unwrap();
        assert!(ops.start(&repo, RemoteKind::Push).is_none());
        assert!(
            ops.start(&RepoId::new("/other"), RemoteKind::Push)
                .is_some()
        );

        assert!(ops.progress(&repo, &phase(Some(10))));
        assert!(ops.cancel(&repo));
        assert!(cancel.is_cancelled());
        assert!(!ops.cancel(&repo));
        let progress = ops.get(&repo).unwrap();
        assert!(progress.cancelling);
        assert_eq!(progress.text(), strings::GIT_CANCELLING);
        // After a cancel the percent does not show.
        assert!(!ops.progress(&repo, &phase(Some(20))));

        ops.end(&repo);
        assert_eq!(ops.get(&repo), None);
        assert!(ops.start(&repo, RemoteKind::Pull).is_some());
    }
}
