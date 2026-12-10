//! Fetch, pull and push in the UI (issue #151, G-17, G-18, TDD §9.4): the
//! Git menu, the Git panel section title and the status bar sync item run
//! them; progress shows while one runs and a click stops it; one remote
//! command per repository at a time; each error kind shows its hint and
//! git's text; a pull that stops with conflicts shows the merge or rebase
//! bar, whose Abort asks first. The fake git backend sends scripted
//! progress and changes only its own state.

use std::{cell::Cell, fs, path::PathBuf, sync::Arc, time::Duration};

use gpui::{
    Action, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext,
    VisualTestContext,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    AheadBehind, BranchStatus, Conflict, EntryKind, GitError, GitProgress, Head, Refusal, RepoId,
    RepoOperation, RepoStatus, StatusEntry, Upstream,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher, WriteCall};
use sprig_ui::{
    Git, GitPanel, RemoteKind, WorkspaceView,
    actions::{AbortMerge, Fetch, Pull, Push, ShowGitPanel},
    strings,
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// The files of the workspace.
const FILES: [(&str, &str); 2] = [(".git/HEAD", "ref: refs/heads/main\n"), ("a.md", "A\n")];

/// The id of the `HEAD` commit of the fake status.
const HEAD_OID: &str = "0123456789abcdef0123456789abcdef01234567";

/// Time with nothing to do, after which an idle window has run all its
/// tasks and timers (P-8).
const IDLE: Duration = Duration::from_secs(10);

/// `main`, tracking `origin/main`, `ahead` commits ahead and `behind`
/// behind; `operation` in progress, with a conflict in `a.md` then.
fn status(ahead: u32, behind: u32, operation: Option<RepoOperation>) -> RepoStatus {
    let entries = match operation {
        Some(_) => vec![StatusEntry {
            path: PathBuf::from("a.md"),
            kind: EntryKind::Unmerged {
                conflict: Conflict::BothModified,
                submodule: None,
            },
        }],
        None => Vec::new(),
    };
    RepoStatus {
        branch: BranchStatus {
            oid: Some(HEAD_OID.into()),
            head: Head::Branch("main".into()),
            upstream: Some(Upstream {
                name: "origin/main".into(),
                ahead_behind: Some(AheadBehind { ahead, behind }),
            }),
        },
        entries,
        operation,
    }
}

/// A progress line of git with `percent`.
fn phase(percent: u8) -> GitProgress {
    GitProgress::Phase {
        name: "Receiving objects".into(),
        remote: false,
        percent: Some(percent),
        done: false,
    }
}

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
    /// The write calls that [`Flow::take_writes`] gave already.
    seen_writes: Cell<usize>,
}

/// A workspace window on [`FILES`], one commit ahead and two behind, with
/// the Git panel showing and its section title selected.
fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, status(1, 2, None));
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: None,
                default_settings: None,
                session: None,
            },
            cx,
        );
        cx.set_global(sprig_ui::FileWatcher(Arc::new(FakeWatcher::new())));
        cx.set_global(Git(git.clone()));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        git,
        repo,
        seen_writes: Cell::new(0),
    };
    flow.draw(cx);
    cx.dispatch_action(flow.handle, ShowGitPanel);
    flow.draw(cx);
    let panel = flow.panel(cx);
    panel.update(cx, |panel, cx| panel.select(0, cx));
    flow.draw(cx);
    flow
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.render(cx);
        cx.run_until_parked();
    }

    /// Draw a frame, but run no task: a command that was started waits.
    fn render(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn panel(&self, cx: &TestAppContext) -> Entity<GitPanel> {
        cx.read(|cx| self.view.read(cx).git_panel().clone())
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    /// Click `selector`, and run no task: the command that runs waits.
    /// (`simulate_click` runs the tasks between the mouse down and up.)
    fn click_only(&self, selector: &'static str, cx: &mut TestAppContext) {
        let position = self
            .visual(cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"))
            .center();
        let down = MouseDownEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
        };
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    window.dispatch_event(PlatformInput::MouseDown(down), cx);
                    window.dispatch_event(PlatformInput::MouseUp(up), cx);
                })
                .unwrap()
        });
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let bounds = self
            .visual(cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        self.visual(cx)
            .simulate_click(bounds.center(), Modifiers::none());
        self.draw(cx);
    }

    fn prompt(&self, cx: &TestAppContext) -> Option<(String, String)> {
        self.visual(cx).pending_prompt()
    }

    fn answer(&self, button: &str, cx: &mut TestAppContext) {
        cx.simulate_prompt_answer(button);
        self.draw(cx);
    }

    fn available(&self, action: &dyn Action, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.is_action_available(action, cx))
                .unwrap()
        })
    }

    /// Start `kind` as the Git menu does, and run no task.
    fn start(&self, kind: RemoteKind, cx: &mut TestAppContext) {
        let repo = self.repo.clone();
        self.view
            .update_in(&mut self.visual(cx), |view, window, cx| {
                view.run_remote(repo, kind, window, cx);
            });
    }

    /// The write calls since the last call.
    fn take_writes(&self) -> Vec<WriteCall> {
        let calls = self.git.write_calls();
        let new = calls[self.seen_writes.get()..].to_vec();
        self.seen_writes.set(calls.len());
        new
    }

    /// Run the status again, as window focus does.
    fn refresh(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.view.update(cx, |view, cx| {
                view.git().update(cx, |git, cx| git.refresh_all(cx))
            })
        });
        self.draw(cx);
    }

    fn status_remote(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).status_remote(cx))
    }

    fn status_branch(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).status_branch(cx))
    }

    fn call(&self, kind: RemoteKind) -> WriteCall {
        let repo = self.repo.clone();
        match kind {
            RemoteKind::Fetch => WriteCall::Fetch { repo },
            RemoteKind::Pull => WriteCall::Pull { repo },
            RemoteKind::Push => WriteCall::Push { repo },
        }
    }
}

#[gpui::test]
fn the_menu_and_the_panel_run_fetch_pull_and_push(cx: &mut TestAppContext) {
    let flow = open(cx);
    for (action, kind) in [
        (&Fetch as &dyn Action, RemoteKind::Fetch),
        (&Pull, RemoteKind::Pull),
        (&Push, RemoteKind::Push),
    ] {
        assert!(flow.available(action, cx), "Git ▸ {}", kind.label());
        cx.update(|cx| {
            flow.handle
                .update(cx, |_, window, cx| {
                    window.dispatch_action(action.boxed_clone(), cx)
                })
                .unwrap()
        });
        flow.draw(cx);
        assert_eq!(flow.take_writes(), [flow.call(kind)]);
    }
    for (selector, kind) in [
        ("git-fetch", RemoteKind::Fetch),
        ("git-pull", RemoteKind::Pull),
        ("git-push", RemoteKind::Push),
    ] {
        flow.click(selector, cx);
        assert_eq!(flow.take_writes(), [flow.call(kind)], "{selector}");
    }
    assert!(flow.prompt(cx).is_none());
}

#[gpui::test]
fn a_pull_ends_with_a_new_status(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑1 ↓2"));
    flow.git
        .set_remote_script(&flow.repo, vec![phase(100)], Some(status(1, 0, None)));
    cx.dispatch_action(flow.handle, Pull);
    flow.draw(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑1"));
    assert_eq!(flow.status_remote(cx), None);
}

#[gpui::test]
fn the_status_bar_menu_runs_the_commands(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert!(flow.shows("git-sync", cx));
    flow.click("git-sync", cx);
    // The menu shows Fetch first: ↓ selects it and ⏎ runs it.
    cx.simulate_keystrokes(flow.handle, "down enter");
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.call(RemoteKind::Fetch)]);
}

#[gpui::test]
fn progress_shows_while_the_command_runs(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_remote_script(&flow.repo, vec![phase(10), phase(45)], None);
    flow.start(RemoteKind::Pull, cx);
    flow.render(cx);
    assert_eq!(flow.status_remote(cx).as_deref(), Some("Pulling\u{2026}"));
    assert!(flow.shows("git-remote-spinner", cx), "the section title");
    assert!(
        !flow.shows("git-pull", cx),
        "the spinner replaces the buttons"
    );
    // Step until git's lines arrive: the percent shows before the end.
    let mut seen = None;
    while seen.is_none() && cx.executor().tick() {
        seen = flow.status_remote(cx).filter(|text| text.ends_with('%'));
    }
    assert_eq!(seen.as_deref(), Some("Pulling\u{2026} 45%"));
    flow.draw(cx);
    assert_eq!(flow.status_remote(cx), None);
    assert!(!flow.shows("git-remote-spinner", cx));
    assert!(flow.shows("git-pull", cx));
    assert_eq!(flow.take_writes(), [flow.call(RemoteKind::Pull)]);
}

#[gpui::test]
fn a_click_on_the_status_bar_item_cancels_with_no_alert(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.start(RemoteKind::Fetch, cx);
    flow.render(cx);
    assert_eq!(flow.status_remote(cx).as_deref(), Some("Fetching\u{2026}"));
    flow.click_only("git-sync", cx);
    flow.render(cx);
    assert_eq!(
        flow.status_remote(cx).as_deref(),
        Some(strings::GIT_CANCELLING)
    );
    flow.draw(cx);
    // The command stopped before it started: git ran nothing.
    assert!(flow.take_writes().is_empty());
    assert!(flow.prompt(cx).is_none(), "a cancel shows no alert");
    assert_eq!(flow.status_remote(cx), None);
    // The commands are on again.
    assert!(flow.available(&Fetch, cx));
}

#[gpui::test]
fn the_section_title_spinner_cancels_too(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.start(RemoteKind::Push, cx);
    flow.render(cx);
    flow.click_only("git-remote-spinner", cx);
    flow.draw(cx);
    assert!(flow.take_writes().is_empty());
    assert!(flow.prompt(cx).is_none());
}

#[gpui::test]
fn one_remote_command_per_repository_at_a_time(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.start(RemoteKind::Fetch, cx);
    flow.render(cx);
    for action in [&Fetch as &dyn Action, &Pull, &Push] {
        assert!(!flow.available(action, cx), "{action:?} is off");
    }
    // The panel and a second start do nothing.
    flow.panel(cx)
        .update(cx, |panel, cx| panel.run_remote(0, RemoteKind::Push, cx));
    flow.start(RemoteKind::Pull, cx);
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.call(RemoteKind::Fetch)]);
    assert!(flow.available(&Pull, cx));
}

#[gpui::test]
fn each_error_kind_shows_its_hint_and_gits_text(cx: &mut TestAppContext) {
    let flow = open(cx);
    let cases = [
        (
            RemoteKind::Fetch,
            Refusal::AuthFailed,
            strings::GIT_HINT_AUTH_FAILED,
        ),
        (
            RemoteKind::Fetch,
            Refusal::HostKeyUnknown,
            strings::GIT_HINT_HOST_KEY_UNKNOWN,
        ),
        (
            RemoteKind::Pull,
            Refusal::RemoteNotFound,
            strings::GIT_HINT_REMOTE_NOT_FOUND,
        ),
        (
            RemoteKind::Push,
            Refusal::PushRejected,
            strings::GIT_HINT_PUSH_REJECTED,
        ),
        (
            RemoteKind::Pull,
            Refusal::Diverged,
            strings::GIT_HINT_DIVERGED,
        ),
        (
            RemoteKind::Pull,
            Refusal::NoUpstream,
            strings::GIT_HINT_NO_UPSTREAM,
        ),
        (
            RemoteKind::Push,
            Refusal::NoPushRemote,
            strings::GIT_HINT_NO_PUSH_REMOTE,
        ),
        (
            RemoteKind::Pull,
            Refusal::LocalChanges,
            strings::GIT_HINT_LOCAL_CHANGES,
        ),
        (RemoteKind::Fetch, Refusal::Locked, strings::GIT_HINT_LOCKED),
    ];
    for (kind, reason, hint) in cases {
        let message = format!("fatal: git says {reason:?}");
        flow.git.fail_next_write(GitError::Refused {
            command: "fetch",
            reason,
            message: message.clone(),
        });
        flow.start(kind, cx);
        flow.draw(cx);
        let (title, detail) = flow.prompt(cx).expect("an error alert");
        assert_eq!(title, kind.failed(), "{reason:?}");
        assert_eq!(detail, format!("{hint}\n\n{message}"), "{reason:?}");
        flow.answer(strings::OK, cx);
    }
    // An error with no known reason: git's text only.
    flow.git.fail_next_write(GitError::Failed {
        command: "push",
        status: "exit status: 1".into(),
        stderr: "error: something else".into(),
    });
    flow.start(RemoteKind::Push, cx);
    flow.draw(cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::GIT_PUSH_FAILED.to_owned(),
            "error: something else".to_owned()
        ))
    );
    flow.answer(strings::OK, cx);
}

#[gpui::test]
fn a_pull_with_conflicts_shows_the_bar_and_abort_asks_first(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert!(!flow.shows("git-operation-bar", cx));
    assert!(!flow.available(&AbortMerge, cx));
    // git stops the pull with conflicts and leaves the merge.
    flow.git.fail_next_write(GitError::Refused {
        command: "pull",
        reason: Refusal::Conflicts,
        message: "CONFLICT (content): Merge conflict in a.md".into(),
    });
    flow.git
        .set_status(&flow.repo, status(1, 2, Some(RepoOperation::Merge)));
    cx.dispatch_action(flow.handle, Pull);
    flow.draw(cx);
    let (title, detail) = flow.prompt(cx).expect("an error alert");
    assert_eq!(title, strings::GIT_PULL_FAILED);
    assert!(detail.starts_with(strings::GIT_HINT_CONFLICTS), "{detail}");
    flow.answer(strings::OK, cx);
    assert!(flow.shows("git-operation-bar", cx));
    assert!(flow.available(&AbortMerge, cx));
    flow.take_writes();

    // Cancel does nothing.
    flow.click("git-abort", cx);
    assert_eq!(
        flow.prompt(cx).map(|(title, _)| title).as_deref(),
        Some(strings::GIT_ABORT_MERGE_CONFIRM)
    );
    flow.answer(strings::CANCEL, cx);
    assert!(flow.take_writes().is_empty());
    assert!(flow.shows("git-operation-bar", cx));

    flow.click("git-abort", cx);
    flow.answer(strings::GIT_ABORT_MERGE, cx);
    assert_eq!(
        flow.take_writes(),
        [WriteCall::AbortMerge {
            repo: flow.repo.clone()
        }]
    );
    assert!(!flow.shows("git-operation-bar", cx));
    assert!(!flow.available(&AbortMerge, cx));
}

#[gpui::test]
fn a_rebase_in_progress_aborts_with_rebase_abort(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_status(&flow.repo, status(0, 0, Some(RepoOperation::Rebase)));
    cx.update(|cx| {
        flow.view.update(cx, |view, cx| {
            view.git().update(cx, |git, cx| git.refresh_all(cx))
        })
    });
    flow.draw(cx);
    assert!(flow.shows("git-operation-bar", cx));
    cx.dispatch_action(flow.handle, AbortMerge);
    flow.draw(cx);
    let (title, detail) = flow.prompt(cx).expect("the confirm alert");
    assert_eq!(title, strings::GIT_ABORT_REBASE_CONFIRM);
    assert_eq!(detail, strings::GIT_ABORT_REBASE_DETAIL);
    flow.answer(strings::GIT_ABORT_REBASE, cx);
    assert_eq!(
        flow.take_writes(),
        [WriteCall::AbortRebase {
            repo: flow.repo.clone()
        }]
    );
    assert!(!flow.shows("git-operation-bar", cx));
}

#[gpui::test]
fn abort_does_nothing_when_the_merge_ended_while_the_alert_showed(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_status(&flow.repo, status(0, 0, Some(RepoOperation::Merge)));
    flow.refresh(cx);
    flow.click("git-abort", cx);
    assert!(flow.prompt(cx).is_some());
    // The user ends the merge in Terminal; the status shows it.
    flow.git.set_status(&flow.repo, status(0, 0, None));
    flow.refresh(cx);
    flow.answer(strings::GIT_ABORT_MERGE, cx);
    assert!(flow.take_writes().is_empty(), "no git merge --abort");
    assert!(flow.prompt(cx).is_none(), "no error alert");
    assert!(!flow.shows("git-operation-bar", cx));
}

#[gpui::test]
fn a_failed_abort_shows_gits_text(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_status(&flow.repo, status(0, 0, Some(RepoOperation::Merge)));
    cx.update(|cx| {
        flow.view.update(cx, |view, cx| {
            view.git().update(cx, |git, cx| git.refresh_all(cx))
        })
    });
    flow.draw(cx);
    flow.git.fail_next_write(GitError::Failed {
        command: "merge",
        status: "exit status: 128".into(),
        stderr: "fatal: cannot abort".into(),
    });
    flow.click("git-abort", cx);
    flow.answer(strings::GIT_ABORT_MERGE, cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::GIT_ABORT_MERGE_FAILED.to_owned(),
            "fatal: cannot abort".to_owned()
        ))
    );
}

#[gpui::test]
fn the_window_is_idle_after_a_command_ends(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_remote_script(&flow.repo, vec![phase(50), phase(100)], None);
    cx.dispatch_action(flow.handle, Push);
    flow.draw(cx);
    assert!(!flow.shows("git-remote-spinner", cx));
    // P-8: no task and no timer is left. A status job would be counted.
    let store = cx.read(|cx| flow.view.read(cx).git().clone());
    let jobs = cx.read(|cx| store.read(cx).jobs_started());
    cx.executor().advance_clock(IDLE);
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| store.read(cx).jobs_started()), jobs);
    assert!(!cx.read(|cx| store.read(cx).is_busy()));
    assert!(!cx.read(|cx| store.read(cx).is_writing(&flow.repo)));
}
