//! Commit and amend in the Git panel (issue #149, G-15, TDD §9.4): the
//! commit box, its message, when Commit is off and why, amend, an error,
//! the target repository, the drafts in the session, and the Git menu
//! items. The fake git backend changes only its own status: no commit
//! changes the work tree (F-11). One test commits with the real git and
//! reads the message bytes back.

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use gpui::{Action, Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    BranchStatus, Change, CliGitBackend, Conflict, EntryKind, FindOptions, GitError, Head, Refusal,
    RepoId, RepoStatus, StatusEntry, find_git,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher, WriteCall};
use sprig_ui::{
    CommitBlock, CommitBox, CommitDraft, FileWatcher, Git, GitPanel, MenuChecks, SidebarPanel,
    WorkspaceView,
    actions::{AmendLastCommit, Commit, ShowGitPanel},
    commit_box::{COMMIT_SUMMARY_SOFT_LIMIT, COMMIT_SUMMARY_WARN_LIMIT},
    strings,
};
use sprig_workspace::{FsEvent, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders, open_workspace_window},
    session,
};

/// The files of the workspace. `nested/` is a repository of its own.
const FILES: [(&str, &str); 5] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("a.md", "A\n"),
    ("b.md", "B\n"),
    ("nested/.git/HEAD", "ref: refs/heads/topic\n"),
    ("nested/notes.md", "Notes\n"),
];

/// The id of the `HEAD` commit of the fake statuses.
const HEAD_OID: &str = "0123456789abcdef0123456789abcdef01234567";

/// The message of the last commit of the root repository, as git gives it.
const LAST_MESSAGE: &str = "Old summary\n\nOld body\n";

fn entry(path: &str, kind: EntryKind) -> StatusEntry {
    StatusEntry {
        path: PathBuf::from(path),
        kind,
    }
}

fn ordinary(index: Change, worktree: Change) -> EntryKind {
    EntryKind::Ordinary {
        index,
        worktree,
        submodule: None,
    }
}

fn status(branch: &str, head: bool, entries: Vec<StatusEntry>) -> RepoStatus {
    RepoStatus {
        branch: BranchStatus {
            oid: head.then(|| HEAD_OID.into()),
            head: Head::Branch(branch.into()),
            upstream: None,
        },
        entries,
        operation: None,
    }
}

/// `a.md` staged, `b.md` changed in the work tree.
fn staged_status() -> RepoStatus {
    status(
        "main",
        true,
        vec![
            entry("a.md", ordinary(Change::Modified, Change::Unmodified)),
            entry("b.md", ordinary(Change::Unmodified, Change::Modified)),
        ],
    )
}

/// Only a change in the work tree: nothing staged.
fn unstaged_status() -> RepoStatus {
    status(
        "main",
        true,
        vec![entry(
            "b.md",
            ordinary(Change::Unmodified, Change::Modified),
        )],
    )
}

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
    nested: RepoId,
    /// The write calls that [`Flow::take_commits`] gave already.
    seen_writes: Cell<usize>,
}

fn start_app(
    git: &Arc<FakeGitBackend>,
    watcher: &FakeWatcher,
    session: Option<PathBuf>,
    cx: &mut TestAppContext,
) {
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session,
    };
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(git.clone()));
    });
}

/// A workspace window on [`FILES`]: the root repository has `root`, the
/// nested one (`topic`) has a staged file. The Git panel shows.
fn open_with(root_status: RepoStatus, cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, root_status);
    git.set_last_commit_message(&repo, Some(LAST_MESSAGE));
    let nested = git.add_repo(root.join("nested"));
    git.set_status(
        &nested,
        status(
            "topic",
            true,
            vec![entry(
                "notes.md",
                ordinary(Change::Modified, Change::Unmodified),
            )],
        ),
    );
    let watcher = FakeWatcher::new();
    start_app(&git, &watcher, None, cx);
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        root,
        watcher,
        git,
        repo,
        nested,
        seen_writes: Cell::new(0),
    };
    flow.draw(cx);
    cx.dispatch_action(flow.handle, ShowGitPanel);
    flow.draw(cx);
    flow
}

fn open(cx: &mut TestAppContext) -> Flow {
    open_with(staged_status(), cx)
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn panel(&self, cx: &TestAppContext) -> Entity<GitPanel> {
        cx.read(|cx| self.view.read(cx).git_panel().clone())
    }

    fn commit_box(&self, cx: &TestAppContext) -> Entity<CommitBox> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).commit_box().clone())
    }

    fn fields(&self, cx: &TestAppContext) -> CommitDraft {
        let commit_box = self.commit_box(cx);
        cx.read(|cx| commit_box.read(cx).fields(cx))
    }

    fn block(&self, cx: &TestAppContext) -> Option<CommitBlock> {
        let commit_box = self.commit_box(cx);
        cx.read(|cx| commit_box.read(cx).commit_block(cx))
    }

    /// The drafts of the session.
    fn drafts(&self, cx: &TestAppContext) -> Vec<sprig_workspace::CommitDraftSession> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).session(cx)).drafts
    }

    fn is_amend(&self, cx: &TestAppContext) -> bool {
        let commit_box = self.commit_box(cx);
        cx.read(|cx| commit_box.read(cx).is_amend())
    }

    /// The repository that the box commits to.
    fn target(&self, cx: &TestAppContext) -> Option<RepoId> {
        let commit_box = self.commit_box(cx);
        cx.read(|cx| commit_box.read(cx).target().map(|t| t.repo.clone()))
    }

    /// Focus the summary field (a click on the checkbox takes the focus).
    fn focus_summary(&self, cx: &mut TestAppContext) {
        let commit_box = self.commit_box(cx);
        commit_box.update_in(&mut self.visual(cx), |commit_box, window, cx| {
            commit_box.focus_summary(window, cx);
        });
        self.draw(cx);
    }

    /// Focus the summary field and type `text` at the cursor.
    fn type_summary(&self, text: &str, cx: &mut TestAppContext) {
        self.focus_summary(cx);
        cx.simulate_input(self.handle, text);
        self.draw(cx);
    }

    /// Type `text` where the focus is.
    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        cx.simulate_input(self.handle, text);
        self.draw(cx);
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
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

    fn available(&self, action: &dyn Action, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.is_action_available(action, cx))
                .unwrap()
        })
    }

    /// The commits since the last call: message and amend.
    fn take_commits(&self) -> Vec<(String, bool)> {
        let calls = self.git.write_calls();
        let new = calls[self.seen_writes.get()..].to_vec();
        self.seen_writes.set(calls.len());
        new.into_iter()
            .filter_map(|call| match call {
                WriteCall::Commit {
                    repo,
                    message,
                    amend,
                } => {
                    assert_eq!(repo, self.repo, "commits go to the root repository");
                    Some((message, amend))
                }
                _ => None,
            })
            .collect()
    }

    /// A new status of the root repository, as git reports it after a
    /// change of the index.
    fn set_status(&self, status: RepoStatus, cx: &mut TestAppContext) {
        self.git.set_status(&self.repo, status);
        self.watcher
            .send(vec![FsEvent::Modified(self.root.join(".git/index"))]);
        self.draw(cx);
    }

    /// Select the first row of the panel whose text starts with `text`.
    fn select(&self, text: &str, cx: &mut TestAppContext) {
        self.select_only(text, cx);
        self.draw(cx);
    }

    /// [`Flow::select`] with no draw: no background work runs.
    fn select_only(&self, text: &str, cx: &mut TestAppContext) {
        let panel = self.panel(cx);
        let ix = cx.read(|cx| {
            let panel = panel.read(cx);
            (0..panel.rows().len())
                .find(|ix| panel.row_text(*ix).is_some_and(|row| row.starts_with(text)))
                .unwrap_or_else(|| panic!("no row {text:?}"))
        });
        panel.update(cx, |panel, cx| panel.select(ix, cx));
    }
}

fn draft(summary: &str, description: &str) -> CommitDraft {
    CommitDraft {
        summary: summary.into(),
        description: description.into(),
    }
}

#[gpui::test]
fn commit_with_a_summary_only_and_with_a_description(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert!(flow.shows("commit-box", cx));
    assert_eq!(flow.target(cx), Some(flow.repo.clone()));
    flow.type_summary("Fix ü", cx);
    flow.click("commit-button", cx);
    assert_eq!(flow.take_commits(), [("Fix ü".to_owned(), false)]);
    // Success: the fields clear and the draft is gone.
    assert_eq!(flow.fields(cx), CommitDraft::default());
    assert!(flow.drafts(cx).is_empty());

    // ⏎ in the summary moves to the description; ⌘⏎ there commits.
    flow.set_status(staged_status(), cx);
    flow.type_summary("Sum", cx);
    flow.keys("enter", cx);
    flow.type_text("Line 1\n# not a comment\n\nLast", cx);
    assert_eq!(
        flow.fields(cx),
        draft("Sum", "Line 1\n# not a comment\n\nLast")
    );
    flow.keys("cmd-enter", cx);
    assert_eq!(
        flow.take_commits(),
        [("Sum\n\nLine 1\n# not a comment\n\nLast".to_owned(), false)]
    );

    // ⌘⏎ in the summary commits too.
    flow.set_status(staged_status(), cx);
    flow.type_summary("Third", cx);
    flow.keys("cmd-enter", cx);
    assert_eq!(flow.take_commits(), [("Third".to_owned(), false)]);
}

#[gpui::test]
fn commit_is_off_with_an_empty_summary_nothing_staged_or_conflicts(cx: &mut TestAppContext) {
    let flow = open_with(unstaged_status(), cx);
    let tooltip = |flow: &Flow, cx: &TestAppContext| flow.block(cx).and_then(CommitBlock::tooltip);
    assert_eq!(flow.block(cx), Some(CommitBlock::NoSummary));
    assert_eq!(tooltip(&flow, cx), Some(strings::GIT_COMMIT_NO_SUMMARY));
    flow.type_summary("Fix", cx);
    assert_eq!(flow.block(cx), Some(CommitBlock::NothingStaged));
    assert_eq!(tooltip(&flow, cx), Some(strings::GIT_COMMIT_NOTHING_STAGED));
    // The button and ⌘⏎ do nothing.
    flow.click("commit-button", cx);
    flow.keys("cmd-enter", cx);
    assert!(flow.take_commits().is_empty());

    // A summary of spaces is empty.
    flow.set_status(staged_status(), cx);
    assert_eq!(flow.block(cx), None);
    let commit_box = flow.commit_box(cx);
    commit_box.update_in(&mut flow.visual(cx), |commit_box, window, cx| {
        commit_box.summary_input().update(cx, |input, cx| {
            input.set_value("   ", window, cx);
        });
    });
    assert_eq!(flow.block(cx), Some(CommitBlock::NoSummary));

    // Merge conflicts: git would refuse.
    let mut conflicts = staged_status();
    conflicts.entries.push(entry(
        "c.md",
        EntryKind::Unmerged {
            conflict: Conflict::BothModified,
            submodule: None,
        },
    ));
    flow.set_status(conflicts, cx);
    flow.type_summary("Merge", cx);
    assert_eq!(flow.block(cx), Some(CommitBlock::Conflicts));
    assert_eq!(tooltip(&flow, cx), Some(strings::GIT_COMMIT_CONFLICTS));
    flow.keys("cmd-enter", cx);
    assert!(flow.take_commits().is_empty());
}

#[gpui::test]
fn amend_loads_the_last_message_and_unchecking_restores_the_draft(cx: &mut TestAppContext) {
    let flow = open_with(unstaged_status(), cx);
    flow.type_summary("Draft", cx);
    flow.click("commit-amend", cx);
    assert!(flow.is_amend(cx));
    assert_eq!(flow.fields(cx), draft("Old summary", "Old body"));
    // An edit of the amend message is not the draft.
    flow.type_summary("edited ", cx);
    assert_eq!(flow.drafts(cx)[0].summary, "Draft");
    flow.click("commit-amend", cx);
    assert!(!flow.is_amend(cx));
    assert_eq!(flow.fields(cx), draft("Draft", ""));

    // With nothing staged, amend changes only the message.
    flow.click("commit-amend", cx);
    assert_eq!(flow.block(cx), None, "amend needs nothing staged");
    flow.focus_summary(cx);
    flow.keys("cmd-enter", cx);
    assert_eq!(
        flow.take_commits(),
        [("Old summary\n\nOld body".to_owned(), true)]
    );
    // Success: amend goes off, the fields clear, and the draft of the
    // repository ends (#149 review, recommendation 4).
    assert!(!flow.is_amend(cx));
    assert_eq!(flow.fields(cx), CommitDraft::default());
}

#[gpui::test]
fn amend_is_off_before_the_first_commit(cx: &mut TestAppContext) {
    let flow = open_with(
        status(
            "main",
            false,
            vec![entry("a.md", ordinary(Change::Added, Change::Unmodified))],
        ),
        cx,
    );
    let commit_box = flow.commit_box(cx);
    assert!(!cx.read(|cx| commit_box.read(cx).can_toggle_amend()));
    assert!(!flow.available(&AmendLastCommit, cx));
    flow.click("commit-amend", cx);
    assert!(!flow.is_amend(cx));
    // The first commit works.
    flow.type_summary("First", cx);
    flow.keys("cmd-enter", cx);
    assert_eq!(flow.take_commits(), [("First".to_owned(), false)]);
    // Now there is a commit to amend.
    assert!(flow.available(&AmendLastCommit, cx));
}

#[gpui::test]
fn an_error_keeps_the_message_in_the_fields(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.type_summary("Hooked", cx);
    flow.keys("enter", cx);
    flow.type_text("Body", cx);
    flow.git.fail_next_write(GitError::Refused {
        command: "commit",
        reason: Refusal::HookFailed,
        message: "lint: trailing space in a.md".into(),
    });
    flow.keys("cmd-enter", cx);
    let (title, detail) = flow.prompt(cx).expect("an alert shows");
    assert_eq!(title, strings::GIT_COMMIT_FAILED);
    assert_eq!(
        detail,
        format!(
            "{}\n\nlint: trailing space in a.md",
            strings::GIT_HINT_HOOK_FAILED
        )
    );
    cx.simulate_prompt_answer(strings::OK);
    flow.draw(cx);
    assert_eq!(flow.fields(cx), draft("Hooked", "Body"));
    assert_eq!(flow.block(cx), None, "the user can try again");
    let drafts = flow.drafts(cx);
    assert_eq!(drafts.len(), 1);

    // An amend error has its own title, and amend stays on.
    flow.click("commit-amend", cx);
    flow.git.fail_next_write(GitError::Refused {
        command: "commit",
        reason: Refusal::NoIdentity,
        message: "Author identity unknown".into(),
    });
    flow.focus_summary(cx);
    flow.keys("cmd-enter", cx);
    let (title, detail) = flow.prompt(cx).expect("an alert shows");
    assert_eq!(title, strings::GIT_AMEND_FAILED);
    assert!(
        detail.starts_with(strings::GIT_HINT_NO_IDENTITY),
        "{detail}"
    );
    cx.simulate_prompt_answer(strings::OK);
    flow.draw(cx);
    assert!(flow.is_amend(cx));
    assert_eq!(flow.fields(cx), draft("Old summary", "Old body"));
}

#[gpui::test]
fn the_box_is_read_only_while_the_commit_runs(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.type_summary("Slow hook", cx);
    let commit_box = flow.commit_box(cx);
    // No draw in between: the background write has not run yet.
    let started = commit_box.update_in(&mut flow.visual(cx), |commit_box, window, cx| {
        commit_box.commit(window, cx)
    });
    assert!(started);
    assert!(cx.read(|cx| commit_box.read(cx).is_committing()));
    assert_eq!(flow.block(cx), Some(CommitBlock::Busy));
    assert!(!cx.read(|cx| commit_box.read(cx).can_toggle_amend()));
    assert!(!flow.available(&Commit, cx));
    flow.draw(cx);
    assert!(!cx.read(|cx| commit_box.read(cx).is_committing()));
    assert_eq!(flow.take_commits(), [("Slow hook".to_owned(), false)]);
}

/// The summary wraps and grows as the description does, and stays one
/// line of text (#159 review).
#[gpui::test]
fn the_summary_wraps_and_stays_one_line(cx: &mut TestAppContext) {
    let flow = open(cx);
    let height = |flow: &Flow, cx: &TestAppContext| {
        flow.visual(cx)
            .debug_bounds("commit-summary")
            .expect("the summary shows")
            .size
            .height
    };
    flow.type_summary("Short", cx);
    let one_line = height(&flow, cx);
    flow.type_text(&" and long".repeat(COMMIT_SUMMARY_SOFT_LIMIT / 4), cx);
    assert!(height(&flow, cx) > one_line, "a long summary wraps");

    // ⇧⏎ adds a space, not a line, and the focus stays in the summary.
    let commit_box = flow.commit_box(cx);
    commit_box.update_in(&mut flow.visual(cx), |commit_box, window, cx| {
        commit_box.summary_input().update(cx, |input, cx| {
            input.set_value("Fix", window, cx);
            input.set_selected_range(3..3, cx);
        });
    });
    flow.draw(cx);
    flow.keys("shift-enter", cx);
    flow.type_text("bug", cx);
    // Line breaks in typed text (`simulate_input` sends one character at a
    // time; the unit test `line_breaks_in_the_summary_become_spaces_and_the_cursor_follows`
    // has a paste with `\r\n`).
    flow.type_text("\nin the\nbox", cx);
    assert_eq!(flow.fields(cx), draft("Fix bug in the box", ""));
    assert_eq!(height(&flow, cx), one_line);
    flow.keys("cmd-enter", cx);
    assert_eq!(
        flow.take_commits(),
        [("Fix bug in the box".to_owned(), false)]
    );
}

#[gpui::test]
fn the_counter_shows_over_the_soft_limit(cx: &mut TestAppContext) {
    let flow = open(cx);
    let counter = |flow: &Flow, cx: &TestAppContext| {
        let commit_box = flow.commit_box(cx);
        cx.read(|cx| commit_box.read(cx).counter(cx))
    };
    flow.type_summary(&"ü".repeat(COMMIT_SUMMARY_SOFT_LIMIT), cx);
    assert_eq!(counter(&flow, cx), None);
    assert!(!flow.shows("commit-counter", cx));
    flow.type_text("x", cx);
    assert_eq!(
        counter(&flow, cx),
        Some((COMMIT_SUMMARY_SOFT_LIMIT + 1, false))
    );
    assert!(flow.shows("commit-counter", cx));
    let more = COMMIT_SUMMARY_WARN_LIMIT - COMMIT_SUMMARY_SOFT_LIMIT;
    flow.type_text(&"x".repeat(more), cx);
    assert_eq!(
        counter(&flow, cx),
        Some((COMMIT_SUMMARY_WARN_LIMIT + 1, true))
    );
    // No hard limit: the commit works.
    flow.keys("cmd-enter", cx);
    assert_eq!(flow.take_commits().len(), 1);
}

#[gpui::test]
fn the_target_follows_the_selection_and_each_repository_has_its_draft(cx: &mut TestAppContext) {
    let flow = open(cx);
    // No selection: the first repository.
    assert_eq!(flow.target(cx), Some(flow.repo.clone()));
    flow.type_summary("Root draft", cx);
    flow.select("nested", cx);
    assert_eq!(flow.target(cx), Some(flow.nested.clone()));
    assert_eq!(flow.fields(cx), CommitDraft::default());
    flow.type_summary("Nested draft", cx);
    // A row of the root repository: its draft comes back.
    flow.select("M a.md", cx);
    assert_eq!(flow.target(cx), Some(flow.repo.clone()));
    assert_eq!(flow.fields(cx), draft("Root draft", ""));
    let drafts = flow.drafts(cx);
    let summaries: Vec<(PathBuf, String)> =
        drafts.into_iter().map(|d| (d.repo, d.summary)).collect();
    assert_eq!(
        summaries,
        [
            (flow.root.clone(), "Root draft".to_owned()),
            (flow.root.join("nested"), "Nested draft".to_owned()),
        ]
    );
    // Amend goes off when the target changes, and the draft comes back
    // when it is the target again.
    flow.click("commit-amend", cx);
    assert!(flow.is_amend(cx));
    flow.select("nested", cx);
    assert!(!flow.is_amend(cx));
    assert_eq!(flow.fields(cx), draft("Nested draft", ""));
    flow.select("M a.md", cx);
    assert_eq!(flow.fields(cx), draft("Root draft", ""));

    // The title names the target.
    let commit_box = flow.commit_box(cx);
    let target = cx.read(|cx| commit_box.read(cx).target().cloned()).unwrap();
    assert_eq!(
        strings::git_commit_to(&target.name, target.branch.as_deref()),
        format!(
            "Commit to {} (main)",
            flow.root.file_name().unwrap().to_string_lossy()
        )
    );
}

/// A selection that leaves the repository of a running commit and comes
/// back leaves no other target behind (#159 review).
#[gpui::test]
fn a_selection_that_comes_back_during_a_commit_keeps_the_target(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.select("nested", cx);
    flow.type_summary("Nested draft", cx);
    flow.select("M a.md", cx);
    flow.type_summary("Root commit", cx);
    let commit_box = flow.commit_box(cx);
    // No draw until the end: the commit runs only then.
    let started = commit_box.update_in(&mut flow.visual(cx), |commit_box, window, cx| {
        commit_box.commit(window, cx)
    });
    assert!(started);
    flow.select_only("nested", cx);
    assert!(cx.read(|cx| commit_box.read(cx).has_pending_target()));
    flow.select_only("M a.md", cx);
    // Back on the shown target: nothing is pending. A pending "nested"
    // would show at the end of the commit, until the next status.
    assert!(!cx.read(|cx| commit_box.read(cx).has_pending_target()));
    flow.draw(cx);
    assert_eq!(flow.take_commits(), [("Root commit".to_owned(), false)]);
    assert_eq!(flow.target(cx), Some(flow.repo.clone()));
    assert_eq!(flow.fields(cx), CommitDraft::default());
}

/// Git ▸ Amend Last Commit decides on or off for the target that the user
/// sees, also when the box has not taken it yet (#159 review).
#[gpui::test]
fn the_amend_menu_item_acts_on_a_new_target_that_is_not_drawn_yet(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.git
        .set_last_commit_message(&flow.nested, Some("Nested old\n"));
    flow.click("commit-amend", cx);
    assert!(flow.is_amend(cx));
    // The Files panel shows: the box does not draw, so it does not take the
    // new target of the selection.
    flow.view.update(cx, |view, cx| {
        view.show_sidebar_panel(SidebarPanel::Files, cx);
    });
    flow.draw(cx);
    flow.select("nested", cx);
    cx.dispatch_action(flow.handle, AmendLastCommit);
    flow.draw(cx);
    assert_eq!(flow.target(cx), Some(flow.nested.clone()));
    assert!(
        flow.is_amend(cx),
        "one use turns amend on for the new target"
    );
    assert_eq!(flow.fields(cx), draft("Nested old", ""));
}

#[gpui::test]
fn the_git_menu_commits_or_focuses_the_box_and_toggles_amend(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.view.update(cx, |view, cx| {
        view.show_sidebar_panel(SidebarPanel::Files, cx);
    });
    flow.draw(cx);
    assert!(flow.available(&Commit, cx));
    // Nothing to commit with (no summary): the box shows with the focus.
    cx.dispatch_action(flow.handle, Commit);
    flow.draw(cx);
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).sidebar_panel()),
        SidebarPanel::Git
    );
    let commit_box = flow.commit_box(cx);
    let summary_focused = |flow: &Flow, cx: &mut TestAppContext| {
        let summary = cx.read(|cx| commit_box.read(cx).summary_input().clone());
        cx.update(|cx| {
            flow.handle
                .update(cx, |_, window, cx| {
                    gpui::Focusable::focus_handle(summary.read(cx), cx).is_focused(window)
                })
                .unwrap()
        })
    };
    assert!(summary_focused(&flow, cx));
    assert!(flow.take_commits().is_empty());
    flow.type_text("From the menu", cx);
    cx.dispatch_action(flow.handle, Commit);
    flow.draw(cx);
    assert_eq!(flow.take_commits(), [("From the menu".to_owned(), false)]);

    // Amend Last Commit: on with a checkmark, then off. The menu bar shows
    // the checks of the active window.
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    flow.view.update(cx, |view, cx| {
        view.show_sidebar_panel(SidebarPanel::Files, cx);
    });
    cx.dispatch_action(flow.handle, AmendLastCommit);
    flow.draw(cx);
    assert!(flow.is_amend(cx));
    assert!(cx.read(|cx| cx.global::<MenuChecks>().amend));
    assert!(summary_focused(&flow, cx));
    // The last commit is the one that the menu made.
    assert_eq!(flow.fields(cx), draft("From the menu", ""));
    cx.dispatch_action(flow.handle, AmendLastCommit);
    flow.draw(cx);
    assert!(!flow.is_amend(cx));
    assert!(!cx.read(|cx| cx.global::<MenuChecks>().amend));
}

#[gpui::test]
fn the_draft_is_restored_after_a_quit_and_start(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(root.join("a.md"), "A\n").unwrap();
    let root = fs::canonicalize(root).unwrap();
    let session_file = dir.path().join("support").join("session.json");
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, staged_status());
    git.set_last_commit_message(&repo, Some(LAST_MESSAGE));
    let watcher = FakeWatcher::new();
    start_app(&git, &watcher, Some(session_file.clone()), cx);
    cx.update(|cx| {
        session::restore(cx);
        open_folders(vec![root.clone()], cx);
    });
    draw_all(cx);
    let (handle, view) = cx.read(live_workspaces)[0].clone();
    cx.dispatch_action(handle, ShowGitPanel);
    draw_all(cx);
    let commit_box = cx.read(|cx| view.read(cx).git_panel().read(cx).commit_box().clone());
    commit_box.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |commit_box, window, cx| commit_box.focus_summary(window, cx),
    );
    draw_all(cx);
    cx.simulate_input(handle, "Kept ü");
    cx.simulate_keystrokes(handle, "enter");
    cx.simulate_input(handle, "# body\nline");
    draw_all(cx);
    // Amend is not kept: the draft is.
    commit_box.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |commit_box, window, cx| commit_box.set_amend(true, window, cx),
    );
    draw_all(cx);
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].git.drafts.len(), 1);
    assert_eq!(saved.windows[0].git.drafts[0].repo, root);

    let mut cx = cx.new_app();
    start_app(&git, &watcher, Some(session_file), &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    let commit_box = cx.read(|cx| view.read(cx).git_panel().read(cx).commit_box().clone());
    assert_eq!(
        cx.read(|cx| commit_box.read(cx).fields(cx)),
        draft("Kept ü", "# body\nline")
    );
    assert!(!cx.read(|cx| commit_box.read(cx).is_amend()));
}

fn draw_all(cx: &mut TestAppContext) {
    cx.run_until_parked();
    for handle in cx.windows() {
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }
    cx.run_until_parked();
}

/// Run git in `dir` with `args`; panic with its stderr on a failure.
fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

/// The box with the real git: a message with unicode, `#` lines and a
/// blank line in the description is in the repository as typed (git adds
/// only the line break at the end). Then amend reads it back.
#[gpui::test]
fn the_message_bytes_in_the_repository_equal_what_was_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let hooks = root.join("no-hooks");
    fs::create_dir_all(&hooks).unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    // The user's own config must not change the test: identity, no
    // signing, no hooks.
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", hooks.to_str().unwrap()),
    ] {
        git(&work, &["config", key, value]);
    }
    fs::write(work.join("a.md"), "A\n").unwrap();
    git(&work, &["add", "a.md"]);

    let git_path = find_git(&FindOptions::new(None)).expect("git is installed");
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: None,
                default_settings: None,
                session: None,
            },
            cx,
        );
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(Arc::new(CliGitBackend::new(git_path))));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![work.clone()], cx));
    draw_all(cx);
    cx.dispatch_action(handle, ShowGitPanel);
    draw_all(cx);
    let commit_box = cx.read(|cx| view.read(cx).git_panel().read(cx).commit_box().clone());
    assert_eq!(
        cx.read(|cx| commit_box.read(cx).commit_block(cx)),
        Some(CommitBlock::NoSummary),
        "the status shows the staged file"
    );
    commit_box.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |commit_box, window, cx| commit_box.focus_summary(window, cx),
    );
    draw_all(cx);
    let summary = "Zusammenfassung: Grüße 🌱";
    let description = "# kept: not a comment with -F\nLine two\n\n  indented line";
    cx.simulate_input(handle, summary);
    cx.simulate_keystrokes(handle, "enter");
    cx.simulate_input(handle, description);
    draw_all(cx);
    cx.simulate_keystrokes(handle, "cmd-enter");
    draw_all(cx);
    assert!(
        VisualTestContext::from_window(handle, cx)
            .pending_prompt()
            .is_none(),
        "no error alert"
    );
    let stored = git(&work, &["log", "-1", "--format=%B"]);
    let typed = format!("{summary}\n\n{description}\n");
    // `--format=%B` adds a line break after the message.
    assert_eq!(stored, format!("{typed}\n").into_bytes());
    assert_eq!(
        cx.read(|cx| commit_box.read(cx).fields(cx)),
        CommitDraft::default()
    );

    // Amend reads the same message back into the fields.
    commit_box.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |commit_box, window, cx| commit_box.set_amend(true, window, cx),
    );
    draw_all(cx);
    assert_eq!(
        cx.read(|cx| commit_box.read(cx).fields(cx)),
        draft(summary, description)
    );
}
