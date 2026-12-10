//! Stage, unstage and discard (issue #148, G-12, G-14, TDD §9.4): the row
//! and group buttons of the Git panel, Space and ⌘⌫, the Git menu items,
//! the discard confirm, the move of an untracked file to the Trash, the
//! error alert, the dimmed row, and the tabs of files moved to the Trash.
//! The fake git backend changes only its own status: no git write changes
//! the work tree (F-11). The fake Trash removes the file and records its
//! path, as a move to the Trash would.

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use gpui::{Action, Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    BranchStatus, Change, Conflict, EntryKind, GitError, Head, Refusal, RepoId, RepoStatus,
    StatusEntry,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher, WriteCall};
use sprig_ui::{
    DocumentView, FileWatcher, Git, GitPanel, Trash, ViewMode, WorkspaceView,
    actions::{DiscardChanges, ShowGitPanel, StageFile, UnstageFile},
    git_actions::CONFIRM_MAX_LISTED_FILES,
    strings,
};
use sprig_workspace::{DiffTarget, FsEvent};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// The files of the workspace.
const FILES: [(&str, &str); 7] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("both.md", "Both\n"),
    ("docs/guide.md", "Guide\n"),
    ("docs/new2.md", "New 2\n"),
    ("merge.md", "<<<<<<<\n"),
    ("moved.md", "Moved\n"),
    ("new.md", "New\n"),
];

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
    /// The paths that the fake Trash got.
    trashed: Arc<Mutex<Vec<PathBuf>>>,
    /// The write calls that [`Flow::take_writes`] gave already.
    seen_writes: Cell<usize>,
}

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

/// A conflict, a staged change, a change in both, a staged rename, a work
/// tree change and two untracked files.
fn root_status() -> RepoStatus {
    RepoStatus {
        branch: BranchStatus {
            oid: Some("0123456789abcdef0123456789abcdef01234567".into()),
            head: Head::Branch("main".into()),
            upstream: None,
        },
        entries: vec![
            entry("both.md", ordinary(Change::Modified, Change::Modified)),
            entry(
                "docs/guide.md",
                ordinary(Change::Unmodified, Change::Modified),
            ),
            entry("docs/new2.md", EntryKind::Untracked),
            entry(
                "merge.md",
                EntryKind::Unmerged {
                    conflict: Conflict::BothModified,
                    submodule: None,
                },
            ),
            entry(
                "moved.md",
                EntryKind::Renamed {
                    index: Change::Renamed,
                    worktree: Change::Unmodified,
                    from: PathBuf::from("old.md"),
                    score: 100,
                    submodule: None,
                },
            ),
            entry("staged.md", ordinary(Change::Modified, Change::Unmodified)),
            entry("new.md", EntryKind::Untracked),
        ],
        operation: None,
    }
}

/// A workspace window on [`FILES`] with [`root_status`], the fake git
/// backend and a fake Trash.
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
    git.set_status(&repo, root_status());
    let watcher = FakeWatcher::new();
    let trashed = Arc::new(Mutex::new(Vec::new()));
    let sink = trashed.clone();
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
        cx.set_global(Git(git.clone()));
        cx.set_global(Trash(Arc::new(move |path: &Path| {
            fs::remove_file(path).map_err(|err| err.to_string())?;
            sink.lock().unwrap().push(path.to_path_buf());
            Ok(())
        })));
    });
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
        trashed,
        seen_writes: Cell::new(0),
    };
    flow.draw(cx);
    flow.show(cx);
    flow
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.render(cx);
        cx.run_until_parked();
    }

    /// Draw a frame, with no background work in between.
    fn render(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }

    fn panel(&self, cx: &TestAppContext) -> Entity<GitPanel> {
        cx.read(|cx| self.view.read(cx).git_panel().clone())
    }

    fn rows(&self, cx: &TestAppContext) -> Vec<String> {
        let panel = self.panel(cx);
        cx.read(|cx| {
            let panel = panel.read(cx);
            (0..panel.rows().len())
                .filter_map(|ix| panel.row_text(ix))
                .collect()
        })
    }

    /// The index of the first row `text`, or of the last one (`last`):
    /// a file in Staged Changes and in Changes has two rows.
    fn row(&self, text: &str, last: bool, cx: &TestAppContext) -> usize {
        let rows = self.rows(cx);
        let found = if last {
            rows.iter().rposition(|row| row == text)
        } else {
            rows.iter().position(|row| row == text)
        };
        found.unwrap_or_else(|| panic!("no row {text:?} in {rows:?}"))
    }

    /// Focus the list and select the row `text`.
    fn select(&self, text: &str, last: bool, cx: &mut TestAppContext) {
        self.show(cx);
        let ix = self.row(text, last, cx);
        let panel = self.panel(cx);
        panel.update(cx, |panel, cx| panel.select(ix, cx));
        self.draw(cx);
    }

    fn show(&self, cx: &mut TestAppContext) {
        cx.dispatch_action(self.handle, ShowGitPanel);
        self.draw(cx);
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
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

    /// The text and detail of the alert that shows.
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

    /// The write calls since the last call of this method.
    fn take_writes(&self) -> Vec<WriteCall> {
        let calls = self.git.write_calls();
        let new = calls[self.seen_writes.get()..].to_vec();
        self.seen_writes.set(calls.len());
        new
    }

    fn stage(&self, paths: &[&str]) -> WriteCall {
        WriteCall::Stage {
            repo: self.repo.clone(),
            paths: paths.iter().map(PathBuf::from).collect(),
        }
    }

    fn unstage(&self, paths: &[&str]) -> WriteCall {
        WriteCall::Unstage {
            repo: self.repo.clone(),
            paths: paths.iter().map(PathBuf::from).collect(),
        }
    }

    fn discard(&self, paths: &[&str]) -> WriteCall {
        WriteCall::Discard {
            repo: self.repo.clone(),
            paths: paths.iter().map(PathBuf::from).collect(),
        }
    }

    fn open_file(&self, path: &str, cx: &mut TestAppContext) -> Entity<DocumentView> {
        let path = self.root.join(path);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn open_diff(&self, path: &str, target: DiffTarget, cx: &mut TestAppContext) {
        let path = self.root.join(path);
        self.view.update(cx, |view, cx| {
            view.open_diff(path, target, cx);
        });
        self.draw(cx);
    }

    /// The document tabs by path relative to the root, and the diff tabs
    /// by path and target.
    fn tabs(&self, cx: &TestAppContext) -> (Vec<PathBuf>, Vec<(PathBuf, DiffTarget)>) {
        cx.read(|cx| {
            let view = self.view.read(cx);
            let relative = |path: &Path| path.strip_prefix(&self.root).unwrap().to_path_buf();
            let documents = view
                .tab_documents(cx)
                .iter()
                .filter_map(|d| d.read(cx).path().map(relative))
                .collect();
            let diffs = view
                .tab_diffs(cx)
                .iter()
                .map(|d| (relative(d.read(cx).path()), d.read(cx).target()))
                .collect();
            (documents, diffs)
        })
    }

    fn list_focused(&self, cx: &mut TestAppContext) -> bool {
        let panel = self.panel(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    panel.read(cx).contains_focus(window, cx)
                })
                .unwrap()
        })
    }

    fn files_on_disk(&self) -> Vec<(String, Vec<u8>)> {
        FILES
            .iter()
            .map(|(name, _)| (name.to_string(), fs::read(self.root.join(name)).unwrap()))
            .collect()
    }
}

#[gpui::test]
fn row_buttons_stage_unstage_and_resolve(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = flow.files_on_disk();

    // Changes: Stage. The row moves to Staged Changes with the status.
    flow.select("M guide.md docs", false, cx);
    flow.click("git-stage", cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["docs/guide.md"])]);
    assert_eq!(
        flow.rows(cx)
            .iter()
            .filter(|r| *r == "M guide.md docs")
            .count(),
        1
    );
    assert!(flow.row("M guide.md docs", false, cx) < flow.row("Changes 1", false, cx));

    // Staged Changes: Unstage. A staged rename gives both paths.
    flow.select("R moved.md", false, cx);
    assert!(
        !flow.shows("git-discard", cx),
        "no discard in Staged Changes"
    );
    flow.click("git-unstage", cx);
    assert_eq!(flow.take_writes(), [flow.unstage(&["moved.md", "old.md"])]);

    // Merge Conflicts: Stage marks the file resolved. No discard.
    flow.select("! merge.md", false, cx);
    assert!(!flow.shows("git-discard", cx));
    flow.click("git-stage", cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["merge.md"])]);

    // Untracked: Stage.
    flow.select("U new.md", false, cx);
    flow.click("git-stage", cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["new.md"])]);

    // F-11: stage and unstage change no file in the work tree.
    assert_eq!(flow.files_on_disk(), before);
    assert!(flow.trashed.lock().unwrap().is_empty());
}

#[gpui::test]
fn space_stages_or_unstages_and_cmd_backspace_discards(cx: &mut TestAppContext) {
    let flow = open(cx);
    // The file in both groups: Space on its Changes row stages it, on its
    // Staged Changes row unstages it.
    flow.select("M both.md", true, cx);
    flow.keys("space", cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["both.md"])]);
    flow.select("M both.md", false, cx);
    flow.keys("space", cx);
    assert_eq!(flow.take_writes(), [flow.unstage(&["both.md"])]);

    // ⌘⌫ asks first; Cancel does nothing.
    flow.select("M guide.md docs", false, cx);
    flow.keys("cmd-backspace", cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::git_discard_file("guide.md"),
            strings::GIT_DISCARD_DETAIL.to_owned()
        ))
    );
    flow.answer(strings::CANCEL, cx);
    assert!(flow.take_writes().is_empty());
    // Discard Changes discards.
    flow.keys("cmd-backspace", cx);
    flow.answer(strings::GIT_DISCARD, cx);
    assert_eq!(flow.take_writes(), [flow.discard(&["docs/guide.md"])]);

    // ⌘⌫ on a staged row does nothing: there is nothing to discard.
    flow.select("M staged.md", false, cx);
    flow.keys("cmd-backspace", cx);
    assert_eq!(flow.prompt(cx), None);
    assert!(flow.take_writes().is_empty());
}

#[gpui::test]
fn an_untracked_file_goes_to_the_trash(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.select("U new.md", false, cx);
    flow.click("git-discard", cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::git_trash_file("new.md"),
            strings::GIT_TRASH_DETAIL.to_owned()
        ))
    );
    flow.answer(strings::CANCEL, cx);
    assert!(flow.trashed.lock().unwrap().is_empty());

    flow.click("git-discard", cx);
    flow.answer(strings::GIT_MOVE_TO_TRASH, cx);
    assert_eq!(*flow.trashed.lock().unwrap(), [flow.root.join("new.md")]);
    // No git command: git does not track the file.
    assert!(flow.take_writes().is_empty());
}

#[gpui::test]
fn group_buttons_act_on_all_files_of_the_group(cx: &mut TestAppContext) {
    let flow = open(cx);
    // Merge Conflicts has no group buttons.
    flow.select("Merge Conflicts 1", false, cx);
    assert!(!flow.shows("git-stage-all", cx));
    assert!(!flow.shows("git-discard-all", cx));

    flow.select("Untracked 2", false, cx);
    flow.click("git-discard-all", cx);
    let (message, detail) = flow.prompt(cx).expect("Move All to Trash asks first");
    assert_eq!(message, strings::git_trash_files(2));
    assert_eq!(
        detail,
        format!(
            "docs/new2.md\nnew.md\n\n{}",
            strings::GIT_TRASH_FILES_DETAIL
        )
    );
    flow.answer(strings::GIT_MOVE_TO_TRASH, cx);
    assert_eq!(
        *flow.trashed.lock().unwrap(),
        [flow.root.join("docs/new2.md"), flow.root.join("new.md")]
    );

    flow.select("Changes 2", false, cx);
    flow.click("git-discard-all", cx);
    let (message, detail) = flow.prompt(cx).expect("Discard All asks first");
    assert_eq!(message, strings::git_discard_files(2));
    assert!(detail.starts_with("both.md\ndocs/guide.md\n"), "{detail}");
    flow.answer(strings::CANCEL, cx);
    assert!(flow.take_writes().is_empty());

    flow.click("git-stage-all", cx);
    assert_eq!(
        flow.take_writes(),
        [flow.stage(&["both.md", "docs/guide.md"])]
    );

    flow.select("Staged Changes 4", false, cx);
    flow.click("git-unstage-all", cx);
    assert_eq!(
        flow.take_writes(),
        [flow.unstage(&[
            "both.md",
            "docs/guide.md",
            "moved.md",
            "old.md",
            "staged.md"
        ])]
    );
}

#[gpui::test]
fn discard_all_lists_some_files_and_counts_the_rest(cx: &mut TestAppContext) {
    let flow = open(cx);
    let count = CONFIRM_MAX_LISTED_FILES + 3;
    let mut status = root_status();
    status.entries = (0..count)
        .map(|ix| {
            entry(
                &format!("f{ix:02}.md"),
                ordinary(Change::Unmodified, Change::Modified),
            )
        })
        .collect();
    flow.git.set_status(&flow.repo, status);
    flow.watcher
        .send(vec![FsEvent::Modified(flow.root.join(".git/index"))]);
    flow.draw(cx);
    flow.select(&format!("Changes {count}"), false, cx);
    flow.click("git-discard-all", cx);
    let (message, detail) = flow.prompt(cx).expect("Discard All asks first");
    assert_eq!(message, strings::git_discard_files(count));
    let lines: Vec<&str> = detail.lines().collect();
    assert_eq!(lines.len(), CONFIRM_MAX_LISTED_FILES + 3);
    assert_eq!(lines[CONFIRM_MAX_LISTED_FILES], strings::git_more_files(3));
    flow.answer(strings::GIT_DISCARD, cx);
    let writes = flow.take_writes();
    let [WriteCall::Discard { paths, .. }] = writes.as_slice() else {
        panic!("one discard");
    };
    assert_eq!(paths.len(), count);
}

#[gpui::test]
fn menu_items_act_on_the_selected_row_or_the_active_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    // The list has focus: the items follow the selected row.
    flow.select("M staged.md", false, cx);
    assert!(!flow.available(&StageFile, cx));
    assert!(flow.available(&UnstageFile, cx));
    assert!(!flow.available(&DiscardChanges, cx));
    cx.dispatch_action(flow.handle, UnstageFile);
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.unstage(&["staged.md"])]);
    flow.select("U new.md", false, cx);
    assert!(flow.available(&StageFile, cx));
    assert!(flow.available(&DiscardChanges, cx), "to the Trash");
    // staged.md is in Changes now.
    flow.select("Changes 3", false, cx);
    assert!(!flow.available(&StageFile, cx), "a group row: no file");

    // A tab has focus: the items follow its file.
    let document = flow.open_file("docs/guide.md", cx);
    flow.keys("cmd-e", cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).mode()),
        ViewMode::SplitVertical
    );
    // Only the items that the file's rows have are enabled (#156 smoke
    // 10.8): docs/guide.md is in Changes.
    let items = |cx: &mut TestAppContext| {
        [
            flow.available(&StageFile, cx),
            flow.available(&UnstageFile, cx),
            flow.available(&DiscardChanges, cx),
        ]
    };
    assert_eq!(items(cx), [true, false, true]);
    cx.dispatch_action(flow.handle, StageFile);
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["docs/guide.md"])]);
    // The status shows it staged now: Unstage only.
    assert_eq!(items(cx), [false, true, false]);
    cx.dispatch_action(flow.handle, DiscardChanges);
    flow.draw(cx);
    assert_eq!(flow.prompt(cx), None);
    cx.dispatch_action(flow.handle, UnstageFile);
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.unstage(&["docs/guide.md"])]);
    assert_eq!(items(cx), [true, false, true]);
    cx.dispatch_action(flow.handle, DiscardChanges);
    flow.draw(cx);
    assert!(flow.prompt(cx).is_some(), "Discard Changes… asks first");
    flow.answer(strings::GIT_DISCARD, cx);
    assert_eq!(flow.take_writes(), [flow.discard(&["docs/guide.md"])]);
    // The file has no change now: the items are disabled.
    assert_eq!(items(cx), [false, false, false]);

    // A file in Staged Changes and in Changes: all three.
    flow.open_file("both.md", cx);
    assert_eq!(items(cx), [true, true, true]);
    // A staged rename (Staged Changes only), a conflict (Stage marks it
    // resolved), untracked (to the Trash).
    flow.open_file("moved.md", cx);
    assert_eq!(items(cx), [false, true, false]);
    flow.open_file("merge.md", cx);
    assert_eq!(items(cx), [true, false, false]);
    flow.open_file("new.md", cx);
    assert_eq!(items(cx), [true, false, true]);
}

#[gpui::test]
fn discard_does_not_change_an_open_buffer(cx: &mut TestAppContext) {
    let flow = open(cx);
    let document = flow.open_file("docs/guide.md", cx);
    flow.keys("cmd-e", cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).mode()),
        ViewMode::SplitVertical
    );
    flow.visual(cx).simulate_input("Typed ");
    flow.draw(cx);
    let text = |cx: &TestAppContext| {
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor shows");
            editor.read(cx).text().to_string()
        })
    };
    let typed = text(cx);
    assert!(cx.read(|cx| document.read(cx).is_dirty()));

    cx.dispatch_action(flow.handle, DiscardChanges);
    flow.draw(cx);
    flow.answer(strings::GIT_DISCARD, cx);
    assert_eq!(flow.take_writes(), [flow.discard(&["docs/guide.md"])]);
    // F-11: the app does not touch the buffer (the watcher reports what
    // git wrote; with the fake, nothing).
    assert_eq!(text(cx), typed);
    assert!(cx.read(|cx| document.read(cx).is_dirty()));
}

#[gpui::test]
fn a_failed_write_shows_gits_text(cx: &mut TestAppContext) {
    let flow = open(cx);
    let lock = "fatal: Unable to create '.git/index.lock': File exists.";
    flow.git.fail_next_write(GitError::Refused {
        command: "add",
        reason: Refusal::Locked,
        message: lock.into(),
    });
    flow.select("M guide.md docs", false, cx);
    flow.keys("space", cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::GIT_STAGE_FAILED.to_owned(),
            format!("{}\n\n{lock}", strings::GIT_HINT_LOCKED)
        ))
    );
    flow.answer(strings::OK, cx);
    // The status ran again: the row stays where it was, not dimmed.
    assert!(!flow.shows("git-pending-row", cx));
    assert!(flow.row("M guide.md docs", false, cx) > flow.row("Changes 2", false, cx));
}

#[gpui::test]
fn a_row_is_dimmed_until_the_status_shows_the_write(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.select("M guide.md docs", false, cx);
    let panel = flow.panel(cx);
    let ix = flow.row("M guide.md docs", false, cx);
    panel.update(cx, |panel, cx| panel.run_row_action(ix, false, cx));
    // The write and its status have not run yet.
    flow.render(cx);
    assert!(flow.shows("git-pending-row", cx));
    assert!(!flow.shows("git-stage", cx), "no buttons on a pending row");
    // Space does nothing more while the row is pending.
    cx.simulate_keystrokes(flow.handle, "space");
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["docs/guide.md"])]);
    // The status after the write: the row is in Staged Changes, not
    // dimmed.
    assert!(!flow.shows("git-pending-row", cx));
    assert!(flow.row("M guide.md docs", false, cx) < flow.row("Changes 1", false, cx));
}

#[gpui::test]
fn a_button_acts_on_its_row_after_the_rows_move(cx: &mut TestAppContext) {
    let flow = open(cx);
    let panel = flow.panel(cx);
    let ix = flow.row("M guide.md docs", false, cx);
    // The Stage button of the guide.md row in the last frame. (A test
    // click cannot hit an old frame: the test window draws first.)
    let target = cx
        .read(|cx| panel.read(cx).button_target(ix))
        .expect("a row");
    // A new status puts a.md before guide.md in Changes: `ix` is another
    // row now.
    let mut status = root_status();
    status.entries.insert(
        0,
        entry("a.md", ordinary(Change::Unmodified, Change::Modified)),
    );
    flow.git.set_status(&flow.repo, status);
    flow.watcher
        .send(vec![FsEvent::Modified(flow.root.join(".git/index"))]);
    cx.run_until_parked();
    assert_ne!(flow.row("M guide.md docs", false, cx), ix);
    panel.update(cx, |panel, cx| panel.press_button(&target, false, cx));
    flow.draw(cx);
    assert_eq!(flow.take_writes(), [flow.stage(&["docs/guide.md"])]);

    // A row that is gone does nothing.
    let staged = flow.row("M staged.md", false, cx);
    let target = cx
        .read(|cx| panel.read(cx).button_target(staged))
        .expect("a row");
    let mut status = root_status();
    status.entries.retain(|e| e.path != Path::new("staged.md"));
    flow.git.set_status(&flow.repo, status);
    flow.watcher
        .send(vec![FsEvent::Modified(flow.root.join(".git/index"))]);
    flow.draw(cx);
    panel.update(cx, |panel, cx| panel.press_button(&target, false, cx));
    flow.draw(cx);
    assert!(flow.take_writes().is_empty());
}

#[gpui::test]
fn moving_files_to_the_trash_closes_their_clean_tabs(cx: &mut TestAppContext) {
    let flow = open(cx);
    // new.md: a clean document tab and its diff tab.
    flow.open_file("new.md", cx);
    flow.open_diff("new.md", DiffTarget::IndexToWorkingTree, cx);
    // docs/new2.md: a tab with unsaved text, its diff tab and its Compare
    // tab.
    flow.open_file("docs/new2.md", cx);
    flow.keys("cmd-e", cx);
    flow.visual(cx).simulate_input("Typed ");
    flow.draw(cx);
    flow.open_diff("docs/new2.md", DiffTarget::IndexToWorkingTree, cx);
    flow.open_diff("docs/new2.md", DiffTarget::DiskToWorkingTree, cx);
    let reopen = cx.read(|cx| flow.view.read(cx).closed_tab_count());

    flow.select("Untracked 2", false, cx);
    flow.click("git-discard-all", cx);
    flow.answer(strings::GIT_MOVE_TO_TRASH, cx);
    assert!(!flow.root.join("new.md").exists());
    // The clean tabs closed. The tab with unsaved text stays (its text is
    // not lost), and so does its Compare tab.
    assert_eq!(
        flow.tabs(cx),
        (
            vec![PathBuf::from("docs/new2.md")],
            vec![(PathBuf::from("docs/new2.md"), DiffTarget::DiskToWorkingTree)]
        )
    );
    // Not on the ⌘⇧T stack: the files are gone. The focus stays in the
    // list.
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), reopen);
    assert!(flow.list_focused(cx));
}

#[gpui::test]
fn a_failed_move_to_the_trash_keeps_the_tabs_of_the_files_not_moved(cx: &mut TestAppContext) {
    let flow = open(cx);
    // The second file of the group fails.
    cx.update(|cx| {
        cx.set_global(Trash(Arc::new(|path: &Path| {
            if path.ends_with("new.md") {
                return Err("no permission".to_owned());
            }
            fs::remove_file(path).map_err(|err| err.to_string())
        })))
    });
    flow.open_file("docs/new2.md", cx);
    flow.open_file("new.md", cx);
    flow.select("Untracked 2", false, cx);
    flow.click("git-discard-all", cx);
    flow.answer(strings::GIT_MOVE_TO_TRASH, cx);
    assert_eq!(
        flow.prompt(cx),
        Some((
            strings::GIT_TRASH_FAILED.to_owned(),
            "no permission".to_owned()
        ))
    );
    flow.answer(strings::OK, cx);
    assert_eq!(flow.tabs(cx), (vec![PathBuf::from("new.md")], Vec::new()));
}
