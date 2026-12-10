//! The branch picker (issue #150, G-16, TDD §9.4): how it opens and
//! closes, the list order and the filter, create, switch and delete with
//! their alerts, a refused switch, and a detached `HEAD`. The fake git
//! backend changes only its own state. One test switches with the real
//! git: a clean tab shows the new text, a tab with unsaved changes keeps
//! its buffer and shows the disk bar, and the app writes no file (F-11).

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

use gpui::{Action, Focusable as _, Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    Branch, BranchKind, BranchStatus, CliGitBackend, FindOptions, GitError, Head, Refusal, RepoId,
    RepoStatus, find_git,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher, WriteCall};
use sprig_ui::{
    BranchPicker, BranchRowKind, DiskNotice, DocumentView, FileWatcher, Git, WorkspaceView,
    actions::{QuickOpen, SwitchBranch},
    strings,
};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// The files of the workspace. `nested/` is a repository of its own.
const FILES: [(&str, &str); 4] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("a.md", "A\n"),
    ("nested/.git/HEAD", "ref: refs/heads/nested-main\n"),
    ("nested/notes.md", "Notes\n"),
];

/// The id of the `HEAD` commit of the fake status.
const HEAD_OID: &str = "0123456789abcdef0123456789abcdef01234567";

/// Its short form, as the status bar shows a detached `HEAD`.
const HEAD_SHORT: &str = "0123456";

fn branch(name: &str, kind: BranchKind, date: i64) -> Branch {
    Branch {
        name: name.into(),
        kind,
        oid: HEAD_OID.into(),
        upstream: None,
        date,
        current: false,
    }
}

/// `main` (current, oldest), `topic` (tracks `origin/topic`), `fix`,
/// `newest`; remotes `origin/main` (same name as `main`), `origin/topic`
/// (tracked), `origin/feature`.
fn branches() -> Vec<Branch> {
    let mut main = branch("main", BranchKind::Local, 1);
    main.current = true;
    let mut topic = branch("topic", BranchKind::Local, 3);
    topic.upstream = Some("origin/topic".into());
    vec![
        branch("fix", BranchKind::Local, 2),
        main,
        branch("newest", BranchKind::Local, 9),
        topic,
        branch("origin/main", BranchKind::Remote, 8),
        branch("origin/topic", BranchKind::Remote, 7),
        branch("origin/feature", BranchKind::Remote, 6),
    ]
}

fn status(head: Head) -> RepoStatus {
    RepoStatus {
        branch: BranchStatus {
            oid: Some(HEAD_OID.into()),
            head,
            upstream: None,
        },
        entries: Vec::new(),
        operation: None,
    }
}

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
    nested: RepoId,
    /// The write calls that [`Flow::take_writes`] gave already.
    seen_writes: Cell<usize>,
}

/// A workspace window on [`FILES`], with [`branches`] and `head`.
fn open_with(head: Head, cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, status(head));
    git.set_branches(&repo, branches());
    let nested = git.add_repo(root.join("nested"));
    git.set_status(&nested, status(Head::Branch("nested-main".into())));
    let mut nested_main = branch("nested-main", BranchKind::Local, 1);
    nested_main.current = true;
    git.set_branches(&nested, vec![nested_main]);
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
        nested,
        seen_writes: Cell::new(0),
    };
    flow.draw(cx);
    flow
}

fn open(cx: &mut TestAppContext) -> Flow {
    open_with(Head::Branch("main".into()), cx)
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        draw(self.handle, cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn picker(&self, cx: &TestAppContext) -> Option<Entity<BranchPicker>> {
        cx.read(|cx| self.view.read(cx).branch_picker().cloned())
    }

    /// The rows of the picker: kind and name.
    fn rows(&self, cx: &TestAppContext) -> Vec<(BranchRowKind, String)> {
        let picker = self.picker(cx).expect("the picker shows");
        cx.read(|cx| {
            picker
                .read(cx)
                .rows()
                .iter()
                .map(|row| (row.kind, row.name.clone()))
                .collect()
        })
    }

    fn names(&self, cx: &TestAppContext) -> Vec<String> {
        self.rows(cx).into_iter().map(|(_, name)| name).collect()
    }

    fn selected(&self, cx: &TestAppContext) -> Option<usize> {
        let picker = self.picker(cx).expect("the picker shows");
        cx.read(|cx| picker.read(cx).selected())
    }

    /// The picker field has the focus.
    fn field_focused(&self, cx: &mut TestAppContext) -> bool {
        let picker = self.picker(cx).expect("the picker shows");
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    picker
                        .read(cx)
                        .input()
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                })
                .unwrap()
        })
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    /// Press `keys` and draw, but run no task: a write or a load that the
    /// keys start waits.
    fn press_only(&self, keys: &'static str, cx: &mut TestAppContext) {
        for key in keys.split(' ') {
            cx.dispatch_keystroke(self.handle, gpui::Keystroke::parse(key).unwrap());
            cx.update(|cx| {
                self.handle
                    .update(cx, |_, window, cx| window.render_frame(cx))
                    .unwrap()
            });
        }
    }

    fn picker_repo(&self, cx: &TestAppContext) -> RepoId {
        let picker = self.picker(cx).expect("the picker shows");
        cx.read(|cx| picker.read(cx).repo().clone())
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        cx.simulate_input(self.handle, text);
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

    /// The write calls since the last call.
    fn take_writes(&self) -> Vec<WriteCall> {
        let calls = self.git.write_calls();
        let new = calls[self.seen_writes.get()..].to_vec();
        self.seen_writes.set(calls.len());
        new
    }

    fn status_branch(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).status_branch(cx))
    }
}

fn draw(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    cx.run_until_parked();
}

/// A local row (`current`: the current branch).
fn local(current: bool) -> BranchRowKind {
    BranchRowKind::Branch {
        kind: BranchKind::Local,
        current,
    }
}

fn remote() -> BranchRowKind {
    BranchRowKind::Branch {
        kind: BranchKind::Remote,
        current: false,
    }
}

#[gpui::test]
fn the_key_the_menu_and_the_status_bar_open_the_picker(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert!(flow.available(&SwitchBranch, cx), "Git ▸ Switch Branch…");
    flow.keys("ctrl-shift-b", cx);
    assert!(flow.shows("branch-picker", cx));
    assert!(flow.field_focused(cx));
    flow.keys("escape", cx);
    assert!(flow.picker(cx).is_none(), "Esc closes the picker");
    assert!(flow.take_writes().is_empty());

    flow.click("git-branch", cx);
    assert!(
        flow.shows("branch-picker", cx),
        "a click on the status bar branch"
    );
    // Quick Open replaces the picker, and the picker replaces Quick Open.
    cx.dispatch_action(flow.handle, QuickOpen);
    flow.draw(cx);
    assert!(flow.picker(cx).is_none());
    cx.dispatch_action(flow.handle, SwitchBranch);
    flow.draw(cx);
    assert!(flow.picker(cx).is_some());
    assert!(cx.read(|cx| flow.view.read(cx).quick_open_panel().is_none()));
}

#[gpui::test]
fn the_menu_item_is_off_without_a_branch_in_the_status_bar(cx: &mut TestAppContext) {
    let flow = open(cx);
    // A window with no folder and no tab has no repository.
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    draw(handle, cx);
    assert_eq!(cx.read(|cx| view.read(cx).status_branch(cx)), None);
    let available = cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| {
                window.is_action_available(&SwitchBranch, cx)
            })
            .unwrap()
    });
    assert!(!available);
    assert!(
        flow.available(&SwitchBranch, cx),
        "the other window has one"
    );
}

#[gpui::test]
fn the_list_order_and_the_filter_are_right(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    // The current branch, the other local ones (newest first), then the
    // remote ones that no local branch has.
    assert_eq!(
        flow.rows(cx),
        [
            (local(true), "main".to_owned()),
            (local(false), "newest".to_owned()),
            (local(false), "topic".to_owned()),
            (local(false), "fix".to_owned()),
            (remote(), "origin/feature".to_owned()),
        ]
    );
    assert_eq!(flow.selected(cx), Some(0));

    flow.type_text("FE", cx);
    assert_eq!(
        flow.rows(cx),
        [
            (remote(), "origin/feature".to_owned()),
            (BranchRowKind::Create, "FE".to_owned()),
        ],
        "a part of the name in any case; the Create row is last"
    );
    assert_eq!(flow.selected(cx), Some(0), "the best match is selected");
    flow.keys("down", cx);
    assert_eq!(flow.selected(cx), Some(1));
    flow.keys("down", cx);
    assert_eq!(flow.selected(cx), Some(1), "the selection stops at the end");

    flow.keys("backspace backspace", cx);
    flow.type_text("fix", cx);
    assert_eq!(flow.names(cx), ["fix"], "a branch name has no Create row");
}

#[gpui::test]
fn choosing_a_row_switches_and_closes_the_picker(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    flow.keys("down enter", cx);
    assert!(flow.picker(cx).is_none());
    assert_eq!(
        flow.take_writes(),
        [WriteCall::SwitchBranch {
            repo: flow.repo.clone(),
            name: "newest".into(),
            kind: BranchKind::Local,
        }]
    );
    assert_eq!(flow.status_branch(cx).as_deref(), Some("newest"));

    // A remote branch makes a local one that tracks it (#150 OQ-3).
    flow.keys("ctrl-shift-b", cx);
    flow.type_text("feature", cx);
    flow.keys("enter", cx);
    assert_eq!(
        flow.take_writes(),
        [WriteCall::SwitchBranch {
            repo: flow.repo.clone(),
            name: "origin/feature".into(),
            kind: BranchKind::Remote,
        }]
    );
    assert_eq!(flow.status_branch(cx).as_deref(), Some("feature"));

    // The current branch only closes the picker.
    flow.keys("ctrl-shift-b", cx);
    assert_eq!(flow.rows(cx)[0], (local(true), "feature".to_owned()));
    flow.keys("enter", cx);
    assert!(flow.picker(cx).is_none());
    assert!(flow.take_writes().is_empty());
}

#[gpui::test]
fn a_new_name_creates_the_branch_at_head(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    flow.type_text("release/2", cx);
    assert_eq!(
        flow.rows(cx),
        [(BranchRowKind::Create, "release/2".to_owned())]
    );
    flow.keys("enter", cx);
    assert!(flow.picker(cx).is_none());
    assert_eq!(
        flow.take_writes(),
        [WriteCall::CreateBranch {
            repo: flow.repo.clone(),
            name: "release/2".into(),
        }]
    );
    assert_eq!(flow.status_branch(cx).as_deref(), Some("release/2"));
}

#[gpui::test]
fn delete_asks_first_and_keeps_the_picker_open(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    assert!(
        !flow.shows("branch-delete", cx),
        "the current branch has no delete button"
    );
    flow.keys("down", cx);
    flow.click("branch-delete", cx);
    let (message, detail) = flow.prompt(cx).expect("the delete asks first");
    assert_eq!(message, strings::branch_delete_confirm("newest"));
    assert_eq!(detail, strings::BRANCH_DELETE_DETAIL);
    flow.answer(strings::CANCEL, cx);
    assert!(flow.take_writes().is_empty(), "Cancel deletes nothing");

    flow.click("branch-delete", cx);
    flow.answer(strings::BRANCH_DELETE_BUTTON, cx);
    assert_eq!(
        flow.take_writes(),
        [WriteCall::DeleteBranch {
            repo: flow.repo.clone(),
            name: "newest".into(),
            force: false,
        }]
    );
    assert!(flow.picker(cx).is_some(), "the picker stays open");
    assert_eq!(
        flow.names(cx),
        ["main", "topic", "fix", "origin/feature"],
        "the list loads again"
    );
    assert!(flow.prompt(cx).is_none());
    // A remote branch has no delete button.
    flow.keys("down down down", cx);
    assert_eq!(flow.selected(cx), Some(3));
    assert!(!flow.shows("branch-delete", cx));
}

#[gpui::test]
fn a_branch_that_is_not_merged_gets_a_second_alert(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    flow.type_text("fix", cx);
    let git_text = "error: The branch 'fix' is not fully merged.";
    let not_merged = || GitError::Refused {
        command: "branch",
        reason: Refusal::NotMerged,
        message: git_text.into(),
    };

    flow.git.fail_next_write(not_merged());
    flow.click("branch-delete", cx);
    flow.answer(strings::BRANCH_DELETE_BUTTON, cx);
    let (message, detail) = flow.prompt(cx).expect("the second alert");
    assert_eq!(message, strings::branch_not_merged("fix"));
    assert_eq!(
        detail,
        format!("{}\n\n{git_text}", strings::BRANCH_NOT_MERGED_DETAIL)
    );
    flow.answer(strings::CANCEL, cx);
    let delete = |force| WriteCall::DeleteBranch {
        repo: flow.repo.clone(),
        name: "fix".into(),
        force,
    };
    assert_eq!(flow.take_writes(), [delete(false)]);
    assert_eq!(flow.names(cx), ["fix"], "nothing was deleted");

    flow.git.fail_next_write(not_merged());
    flow.click("branch-delete", cx);
    flow.answer(strings::BRANCH_DELETE_BUTTON, cx);
    flow.answer(strings::BRANCH_DELETE_ANYWAY, cx);
    assert_eq!(flow.take_writes(), [delete(false), delete(true)]);
    assert!(flow.prompt(cx).is_none());
    assert_eq!(flow.rows(cx), [(BranchRowKind::Create, "fix".to_owned())]);
}

#[gpui::test]
fn a_refused_switch_shows_gits_text_and_the_hint(cx: &mut TestAppContext) {
    let flow = open(cx);
    let git_text = "error: Your local changes to the following files would be overwritten by checkout:\n\ta.md";
    flow.git.fail_next_write(GitError::Refused {
        command: "switch",
        reason: Refusal::LocalChanges,
        message: git_text.into(),
    });
    flow.keys("ctrl-shift-b", cx);
    flow.type_text("topic", cx);
    flow.keys("enter", cx);
    let (message, detail) = flow.prompt(cx).expect("an error alert");
    assert_eq!(message, strings::BRANCH_SWITCH_FAILED);
    assert_eq!(
        detail,
        format!("{}\n\n{git_text}", strings::GIT_HINT_LOCAL_CHANGES)
    );
    flow.answer(strings::OK, cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main"));

    // A create with a name that git refuses.
    flow.git.fail_next_write(GitError::Refused {
        command: "switch",
        reason: Refusal::InvalidName,
        message: "fatal: 'a b' is not a valid branch name".into(),
    });
    flow.keys("ctrl-shift-b", cx);
    flow.type_text("a b", cx);
    flow.keys("enter", cx);
    let (message, detail) = flow.prompt(cx).expect("an error alert");
    assert_eq!(message, strings::BRANCH_CREATE_FAILED);
    assert!(
        detail.starts_with(strings::GIT_HINT_INVALID_NAME),
        "{detail}"
    );
}

#[gpui::test]
fn a_detached_head_is_the_current_row(cx: &mut TestAppContext) {
    let flow = open_with(Head::Detached, cx);
    flow.git.set_branches(
        &flow.repo,
        branches()
            .into_iter()
            .map(|mut branch| {
                branch.current = false;
                branch
            })
            .collect(),
    );
    assert_eq!(flow.status_branch(cx).as_deref(), Some(HEAD_SHORT));
    flow.keys("ctrl-shift-b", cx);
    assert_eq!(
        flow.rows(cx)[..2],
        [
            (BranchRowKind::Detached, HEAD_SHORT.to_owned()),
            (local(false), "newest".to_owned()),
        ]
    );
    flow.keys("enter", cx);
    assert!(flow.picker(cx).is_none(), "the current row only closes");
    assert!(flow.take_writes().is_empty());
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

/// The bytes and modification time of each file of the work tree (not in
/// `.git`).
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    sprig_workspace::walk_files(dir, sprig_workspace::IgnoredFiles::Include)
        .into_iter()
        .filter(|path| !path.starts_with(".git"))
        .map(|path| {
            let full = dir.join(&path);
            let bytes = fs::read(&full).unwrap();
            let time = fs::metadata(&full).unwrap().modified().unwrap();
            (path, (bytes, time))
        })
        .collect()
}

/// The open document of `path`.
fn document_of(
    view: &Entity<WorkspaceView>,
    path: &Path,
    cx: &TestAppContext,
) -> Entity<DocumentView> {
    cx.read(|cx| {
        view.read(cx)
            .tab_documents(cx)
            .into_iter()
            .find(|document| document.read(cx).path() == Some(path))
            .expect("the tab is open")
    })
}

/// The text of the document of a tab (a tab in Read mode has no editor).
fn document_text(document: &Entity<DocumentView>, cx: &TestAppContext) -> String {
    cx.read(|cx| {
        document
            .read(cx)
            .document()
            .expect("the file is loaded")
            .text()
            .to_string()
    })
}

/// A switch with the real git: `a.md` (clean tab) shows the text of the
/// other branch; `b.md` (unsaved changes) keeps its buffer and shows the
/// disk bar (#150 OQ-2). The app writes no file: after the switch the
/// files have git's bytes, and the reload changes no time.
#[gpui::test]
fn after_a_real_switch_clean_tabs_reload_and_dirty_tabs_show_the_bar(cx: &mut TestAppContext) {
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
    let (a, b) = (work.join("a.md"), work.join("b.md"));
    fs::write(&a, "A main\n").unwrap();
    fs::write(&b, "B main\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "main"]);
    git(&work, &["switch", "-q", "-c", "other"]);
    fs::write(&a, "A other\n").unwrap();
    fs::write(&b, "B other\n").unwrap();
    git(&work, &["commit", "-q", "-am", "other"]);
    git(&work, &["switch", "-q", "main"]);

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
    draw(handle, cx);
    for path in [&a, &b] {
        view.update(cx, |view, cx| view.open_file(path.clone(), None, cx));
        draw(handle, cx);
    }
    // `b.md` is the active tab: give it unsaved changes.
    cx.simulate_keystrokes(handle, "cmd-e");
    draw(handle, cx);
    let b_tab = document_of(&view, &b, cx);
    let editor = cx.read(|cx| b_tab.read(cx).editor().cloned()).unwrap();
    editor.update(cx, |editor, cx| editor.set_selected_range(0..0, cx));
    cx.simulate_input(handle, "mine ");
    draw(handle, cx);
    assert!(cx.read(|cx| b_tab.read(cx).is_dirty()));
    assert_eq!(
        cx.read(|cx| view.read(cx).status_branch(cx)).as_deref(),
        Some("main")
    );

    cx.simulate_keystrokes(handle, "ctrl-shift-b");
    draw(handle, cx);
    cx.simulate_input(handle, "other");
    draw(handle, cx);
    cx.simulate_keystrokes(handle, "enter");
    draw(handle, cx);
    assert!(
        VisualTestContext::from_window(handle, cx)
            .pending_prompt()
            .is_none(),
        "no error alert"
    );
    assert_eq!(git(&work, &["branch", "--show-current"]), b"other\n");
    assert_eq!(
        cx.read(|cx| view.read(cx).status_branch(cx)).as_deref(),
        Some("other")
    );
    // git wrote the files of `other`; the app wrote none.
    let after_switch = snapshot(&work);
    assert_eq!(after_switch[Path::new("a.md")].0, b"A other\n");
    assert_eq!(after_switch[Path::new("b.md")].0, b"B other\n");

    // The watcher reports the files that git changed.
    watcher.send(vec![
        FsEvent::Modified(a.clone()),
        FsEvent::Modified(b.clone()),
    ]);
    draw(handle, cx);
    let a_tab = document_of(&view, &a, cx);
    assert_eq!(
        document_text(&a_tab, cx),
        "A other\n",
        "the clean tab reloads"
    );
    assert!(!cx.read(|cx| a_tab.read(cx).is_dirty()));
    assert_eq!(
        document_text(&b_tab, cx),
        "mine B main\n",
        "the dirty tab keeps its buffer"
    );
    assert!(matches!(
        cx.read(|cx| b_tab.read(cx).disk_notice()),
        Some(DiskNotice::Changed(_))
    ));
    assert!(
        VisualTestContext::from_window(handle, cx)
            .debug_bounds("disk-bar")
            .is_some(),
        "the active dirty tab shows the disk bar"
    );
    assert_eq!(snapshot(&work), after_switch, "no file was written");
}

/// A picker opened while a switch waits in the write queue loads the list
/// again when the switch ends, so the new branch is current (#160 review).
#[gpui::test]
fn a_picker_opened_during_a_switch_shows_the_new_current_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    flow.keys("down", cx);
    flow.press_only("enter", cx);
    assert!(flow.picker(cx).is_none());
    flow.press_only("ctrl-shift-b", cx);
    assert!(flow.picker(cx).is_some());
    flow.draw(cx);
    assert_eq!(
        flow.take_writes(),
        [WriteCall::SwitchBranch {
            repo: flow.repo.clone(),
            name: "newest".into(),
            kind: BranchKind::Local,
        }]
    );
    assert_eq!(flow.rows(cx)[0], (local(true), "newest".to_owned()));
    assert!(!flow.rows(cx).contains(&(local(true), "main".to_owned())));
}

/// Until the list is loaded, typed text gives no Create row: the name can
/// be a branch (#160 review).
#[gpui::test]
fn no_create_row_before_the_list_is_loaded(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.press_only("ctrl-shift-b f i x", cx);
    let picker = flow.picker(cx).expect("the picker shows");
    assert!(cx.read(|cx| picker.read(cx).is_loading()));
    assert!(flow.rows(cx).is_empty());
    flow.press_only("enter", cx);
    flow.draw(cx);
    assert!(flow.take_writes().is_empty(), "nothing was created");
    assert_eq!(flow.rows(cx), [(local(false), "fix".to_owned())]);
}

/// ⌃⇧B with a picker of another repository (the active tab changed)
/// shows the picker of the status bar repository (#160 review).
#[gpui::test]
fn the_picker_follows_the_repository_of_the_status_bar(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("ctrl-shift-b", cx);
    assert_eq!(flow.picker_repo(cx), flow.repo);
    let notes = flow.nested.root().join("notes.md");
    flow.view
        .update(cx, |view, cx| view.open_file(notes, None, cx));
    flow.draw(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("nested-main"));
    flow.keys("ctrl-shift-b", cx);
    assert_eq!(flow.picker_repo(cx), flow.nested);
    assert_eq!(flow.names(cx), ["nested-main"]);
}
