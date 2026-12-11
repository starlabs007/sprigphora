//! Diff tabs (issue #126, G-7, G-8, G-10, TDD §9.5): the versions of each
//! target, close and ⌘⇧T, the session, File ▸ Compare with HEAD, and the
//! updates after typing, a disk change and an index change. The
//! fake git backend reads nothing and runs nothing; no test writes to the
//! work tree (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{BlobRev, BranchStatus, Change, EntryKind, Head, RepoId, RepoStatus, StatusEntry};
use sprig_settings::DiffLayout;
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    DiffContent, DiffView, FileWatcher, Git, WorkspaceView,
    actions::{CloseAllTabs, CompareWithHead, ReopenClosedTab, ToggleDiffLayout},
    diff_view::DIFF_UPDATE_DEBOUNCE,
};
use sprig_workspace::{DiffTarget, FsEvent, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders},
    session,
};

/// The file of the tests, in `HEAD`, in the index and on disk.
const FILE: &str = "notes.md";
const HEAD_TEXT: &str = "title\nhead line\nend\n";
const INDEX_TEXT: &str = "title\nindex line\nend\n";
const DISK_TEXT: &str = "title\ndisk line\nend\n";

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    session_file: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
}

/// A repository with [`FILE`] staged and changed again.
fn setup(dir: &TempDir) -> (PathBuf, Arc<FakeGitBackend>, RepoId) {
    let root = dir.path().join("work");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(root.join(FILE), DISK_TEXT).unwrap();
    let root = fs::canonicalize(root).unwrap();
    let git = Arc::new(FakeGitBackend::new());
    let repo: RepoId = git.add_repo(&root);
    git.set_status(
        &repo,
        RepoStatus {
            branch: BranchStatus {
                oid: None,
                head: Head::Branch("main".into()),
                upstream: None,
            },
            entries: vec![StatusEntry {
                path: PathBuf::from(FILE),
                kind: EntryKind::Ordinary {
                    index: Change::Modified,
                    worktree: Change::Modified,
                    submodule: None,
                },
            }],
            operation: None,
        },
    );
    git.set_blob(&repo, BlobRev::Head, FILE, Some(HEAD_TEXT.as_bytes()));
    git.set_blob(&repo, BlobRev::Index, FILE, Some(INDEX_TEXT.as_bytes()));
    (root, git, repo)
}

fn start_app(
    git: &Arc<FakeGitBackend>,
    session_file: &Path,
    cx: &mut TestAppContext,
) -> FakeWatcher {
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: None,
                default_settings: None,
                session: Some(session_file.to_path_buf()),
            },
            cx,
        );
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(git.clone()));
    });
    watcher
}

fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let (root, git, repo) = setup(&dir);
    let session_file = dir.path().join("support/session.json");
    let watcher = start_app(&git, &session_file, cx);
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    draw_all(cx);
    let (handle, view) = cx.read(live_workspaces)[0].clone();
    Flow {
        _dir: dir,
        handle,
        view,
        root,
        session_file,
        watcher,
        git,
        repo,
    }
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

impl Flow {
    fn file(&self) -> PathBuf {
        self.root.join(FILE)
    }

    fn open_diff(&self, target: DiffTarget, cx: &mut TestAppContext) -> Entity<DiffView> {
        let path = self.file();
        self.view
            .update(cx, |view, cx| view.open_diff(path, target, cx));
        draw_all(cx);
        self.active_diff(cx).expect("a diff tab is active")
    }

    /// The new text of the changed pair of `diff`.
    fn new_line(&self, diff: &Entity<DiffView>, cx: &TestAppContext) -> String {
        changed_pair(diff, cx).1
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        draw_all(cx);
    }

    /// Set the index version of [`FILE`] and the file on disk.
    fn set_texts(&self, index: &[u8], disk: &[u8]) {
        self.git
            .set_blob(&self.repo, BlobRev::Index, FILE, Some(index));
        fs::write(self.file(), disk).unwrap();
    }

    fn bounds(
        &self,
        selector: &'static str,
        cx: &mut TestAppContext,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        VisualTestContext::from_window(self.handle, cx).debug_bounds(selector)
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let bounds = self
            .bounds(selector, cx)
            .unwrap_or_else(|| panic!("{selector} shows"));
        VisualTestContext::from_window(self.handle, cx)
            .simulate_click(bounds.center(), Modifiers::none());
        draw_all(cx);
    }

    fn active_diff(&self, cx: &TestAppContext) -> Option<Entity<DiffView>> {
        cx.read(|cx| self.view.read(cx).diff().cloned())
    }

    fn diff_tabs(&self, cx: &TestAppContext) -> Vec<(DiffTarget, DiffLayout)> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_diffs(cx)
                .iter()
                .map(|d| (d.read(cx).target(), d.read(cx).layout()))
                .collect()
        })
    }
}

/// The changed line pair of a diff: old and new text.
fn changed_pair(diff: &Entity<DiffView>, cx: &TestAppContext) -> (String, String) {
    cx.read(|cx| {
        let diff = diff.read(cx);
        let Some(model) = diff.model() else {
            panic!("no diff: {:?}", diff.content());
        };
        let rows = model.side_rows();
        let changed = rows
            .iter()
            .find_map(|row| match *row {
                sprig_diff::SideRow::Changed { old, new } => Some((old, new)),
                _ => None,
            })
            .expect("a changed pair");
        (
            model.old_line(changed.0).to_owned(),
            model.new_line(changed.1).to_owned(),
        )
    })
}

#[gpui::test]
fn each_target_shows_its_two_versions(cx: &mut TestAppContext) {
    let flow = open(cx);
    let pairs = [
        (DiffTarget::IndexToWorkingTree, ("index line", "disk line")),
        (DiffTarget::HeadToIndex, ("head line", "index line")),
        (DiffTarget::HeadToWorkingTree, ("head line", "disk line")),
    ];
    for (target, (old, new)) in pairs {
        let diff = flow.open_diff(target, cx);
        assert_eq!(
            changed_pair(&diff, cx),
            (old.to_owned(), new.to_owned()),
            "{target:?}"
        );
    }
    // One tab per target; the same target goes to its open tab.
    flow.open_diff(DiffTarget::HeadToIndex, cx);
    assert_eq!(flow.diff_tabs(cx).len(), 3);
    // The tab bar, the breadcrumb and the status bar name the diff.
    cx.read(|cx| {
        let view = flow.view.read(cx);
        assert_eq!(
            view.breadcrumb_parts(cx),
            ["work", "notes.md (HEAD ↔ Index)"]
        );
        assert!(view.status_values(cx).diff);
    });
    // "Diff" is the one mode-like item left (POL-06 OQ-4).
    assert!(flow.bounds("status-diff", cx).is_some());
    assert!(flow.bounds("word-count", cx).is_none());
}

#[gpui::test]
fn a_diff_tab_shows_a_compare_icon(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    flow.open_diff(DiffTarget::HeadToIndex, cx);
    // Tab 0 is the document, tab 1 the diff.
    assert!(flow.bounds("tab-diff-0", cx).is_none());
    assert!(flow.bounds("tab-diff-1", cx).is_some());
    assert_eq!(
        sprig_ui::diff_view::target_word(DiffTarget::HeadToIndex),
        sprig_ui::strings::DIFF_TAB_STAGED
    );
}

#[gpui::test]
fn a_closed_diff_tab_reopens_with_its_target_and_layout(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::HeadToIndex, cx);
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    let id = cx.read(|cx| {
        let view = flow.view.read(cx);
        view.workspace()
            .unwrap()
            .read(cx)
            .state()
            .active_tab()
            .unwrap()
            .id
    });
    flow.handle
        .update(cx, |_, window, cx| {
            flow.view
                .update(cx, |view, cx| view.close_tab_id(id, window, cx));
        })
        .unwrap();
    draw_all(cx);
    assert!(flow.diff_tabs(cx).is_empty());
    cx.dispatch_action(flow.handle, ReopenClosedTab);
    draw_all(cx);
    assert_eq!(
        flow.diff_tabs(cx),
        [(DiffTarget::HeadToIndex, DiffLayout::Inline)]
    );
}

/// Close the active tab of `flow` with ⌘W's path (it goes on the ⌘⇧T
/// stack).
fn close_active_tab(flow: &Flow, cx: &mut TestAppContext) {
    let id = cx.read(|cx| {
        let view = flow.view.read(cx);
        view.workspace()
            .unwrap()
            .read(cx)
            .state()
            .active_tab()
            .unwrap()
            .id
    });
    flow.handle
        .update(cx, |_, window, cx| {
            flow.view
                .update(cx, |view, cx| view.close_tab_id(id, window, cx));
        })
        .unwrap();
    draw_all(cx);
}

#[gpui::test]
fn a_closed_diff_opened_again_gets_its_layout_also_after_a_restart(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::HeadToIndex, cx);
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    close_active_tab(&flow, cx);
    // Open again in another way than ⌘⇧T (POL-07): the layout comes back,
    // and the entry leaves the ⌘⇧T stack.
    flow.open_diff(DiffTarget::HeadToIndex, cx);
    assert_eq!(
        flow.diff_tabs(cx),
        [(DiffTarget::HeadToIndex, DiffLayout::Inline)]
    );
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), 0);
    // Another target of the same file has no kept layout.
    flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    assert_eq!(
        flow.diff_tabs(cx)[1],
        (DiffTarget::IndexToWorkingTree, DiffLayout::SideBySide)
    );

    // The session keeps the state of a closed tab (#182 OQ-4).
    flow.view.update(cx, |view, cx| {
        let _ = view.open_diff(flow.file(), DiffTarget::HeadToIndex, cx);
    });
    draw_all(cx);
    close_active_tab(&flow, cx);
    let (root, session_file) = (flow.root.clone(), flow.session_file.clone());
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].view_states.tabs().len(), 1);

    let mut cx = cx.new_app();
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_blob(&repo, BlobRev::Head, FILE, Some(HEAD_TEXT.as_bytes()));
    git.set_blob(&repo, BlobRev::Index, FILE, Some(INDEX_TEXT.as_bytes()));
    git.set_status(&repo, RepoStatus::default());
    start_app(&git, &session_file, &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    view.update(&mut cx, |view, cx| {
        let _ = view.open_diff(root.join(FILE), DiffTarget::HeadToIndex, cx);
    });
    draw_all(&mut cx);
    let active = cx.read(|cx| view.read(cx).diff().cloned()).unwrap();
    assert_eq!(cx.read(|cx| active.read(cx).layout()), DiffLayout::Inline);
}

#[gpui::test]
fn compare_with_head_opens_the_diff_of_the_active_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    cx.dispatch_action(flow.handle, CompareWithHead);
    draw_all(cx);
    let diff = flow.active_diff(cx).expect("a diff tab opens");
    assert_eq!(
        cx.read(|cx| diff.read(cx).target()),
        DiffTarget::HeadToWorkingTree
    );
    assert_eq!(
        changed_pair(&diff, cx),
        ("head line".to_owned(), "disk line".to_owned())
    );
}

/// Smoke 9.24 (#164): View ▸ Toggle Diff Layout is enabled in a diff tab
/// and disabled in a document tab.
#[gpui::test]
fn toggle_diff_layout_is_enabled_only_in_a_diff_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    let available = |flow: &Flow, cx: &mut TestAppContext| {
        cx.update(|cx| {
            flow.handle
                .update(cx, |_, window, cx| {
                    window.is_action_available(&ToggleDiffLayout, cx)
                })
                .unwrap()
        })
    };
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    assert!(!available(&flow, cx), "a document tab");
    flow.open_diff(DiffTarget::HeadToWorkingTree, cx);
    assert!(available(&flow, cx), "a diff tab");
}

#[gpui::test]
fn quit_and_start_restore_the_diff_tabs(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let staged = flow.open_diff(DiffTarget::HeadToIndex, cx);
    staged.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    draw_all(cx);
    let (root, session_file) = (flow.root.clone(), flow.session_file.clone());
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].tabs.len(), 2);

    let mut cx = cx.new_app();
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_blob(&repo, BlobRev::Head, FILE, Some(HEAD_TEXT.as_bytes()));
    git.set_blob(&repo, BlobRev::Index, FILE, Some(INDEX_TEXT.as_bytes()));
    git.set_status(&repo, RepoStatus::default());
    start_app(&git, &session_file, &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    let tabs: Vec<_> = cx.read(|cx| {
        view.read(cx)
            .tab_diffs(cx)
            .iter()
            .map(|d| (d.read(cx).target(), d.read(cx).layout()))
            .collect()
    });
    assert_eq!(
        tabs,
        [
            (DiffTarget::IndexToWorkingTree, DiffLayout::SideBySide),
            (DiffTarget::HeadToIndex, DiffLayout::Inline),
        ]
    );
    // The active tab of the session is active again, and it has its diff.
    let active = cx.read(|cx| view.read(cx).diff().cloned()).unwrap();
    assert!(matches!(
        cx.read(|cx| active.read(cx).content().clone()),
        DiffContent::Diff(_)
    ));
    assert_eq!(
        cx.read(|cx| active.read(cx).target()),
        DiffTarget::HeadToIndex
    );
}

#[gpui::test]
fn the_diff_follows_typing_after_the_debounce(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let loads = cx.read(|cx| diff.read(cx).loads());
    // The file in an editor (Read → Split), then type at its start.
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    cx.simulate_keystrokes(flow.handle, "cmd-e");
    draw_all(cx);
    flow.type_text("new\n", cx);
    // Before the debounce: the old diff stays.
    assert_eq!(
        cx.read(|cx| diff.read(cx).loads()),
        loads,
        "the debounce runs"
    );
    cx.executor().advance_clock(DIFF_UPDATE_DEBOUNCE);
    draw_all(cx);
    assert_eq!(cx.read(|cx| diff.read(cx).loads()), loads + 1);
    // The dirty buffer is the working tree: an added first line.
    let added = cx.read(|cx| {
        let model = diff.read(cx).model().cloned().expect("a diff");
        model.side_rows()[0]
    });
    assert_eq!(added, sprig_diff::SideRow::Added { new: 0 });
    assert_eq!(flow.new_line(&diff, cx), "disk line");
    // Nothing was written: the disk has its old text (F-11).
    assert_eq!(fs::read_to_string(flow.file()).unwrap(), DISK_TEXT);
}

#[gpui::test]
fn the_diff_follows_the_disk_and_the_index(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    // Another app changes the file: the watcher reports it.
    fs::write(flow.file(), "title\nother app\nend\n").unwrap();
    flow.watcher.send(vec![FsEvent::Modified(flow.file())]);
    draw_all(cx);
    assert_eq!(flow.new_line(&diff, cx), "other app");
    // `git add` from a terminal: the index changes, the status may not.
    flow.git.set_blob(
        &flow.repo,
        BlobRev::Index,
        FILE,
        Some(b"title\nstaged again\nend\n"),
    );
    flow.watcher
        .send(vec![FsEvent::Modified(flow.root.join(".git/index"))]);
    draw_all(cx);
    assert_eq!(
        changed_pair(&diff, cx),
        ("staged again".to_owned(), "other app".to_owned())
    );
}

#[gpui::test]
fn messages_for_no_changes_and_a_binary_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_texts(DISK_TEXT.as_bytes(), DISK_TEXT.as_bytes());
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    assert!(matches!(
        cx.read(|cx| diff.read(cx).content().clone()),
        DiffContent::NoChanges
    ));
    assert!(flow.bounds("diff-message", cx).is_some());
    assert!(flow.bounds("diff-list", cx).is_none());
    // A NUL byte: git and the app see a binary file.
    flow.set_texts(DISK_TEXT.as_bytes(), b"GIF89a\0\0");
    diff.update(cx, |diff, cx| diff.reload(cx));
    draw_all(cx);
    assert!(matches!(
        cx.read(|cx| diff.read(cx).content().clone()),
        DiffContent::Binary
    ));
    assert!(flow.bounds("diff-message", cx).is_some());
    // `touch new.md`: no index version, an empty file on disk.
    flow.git.set_blob(&flow.repo, BlobRev::Index, FILE, None);
    fs::write(flow.file(), "").unwrap();
    diff.update(cx, |diff, cx| diff.reload(cx));
    draw_all(cx);
    assert!(matches!(
        cx.read(|cx| diff.read(cx).content().clone()),
        DiffContent::EmptyFileAdded
    ));
}

#[gpui::test]
fn the_left_scroll_stays_in_range_after_a_toggle_and_a_new_diff(cx: &mut TestAppContext) {
    let flow = open(cx);
    let long = "x".repeat(400);
    flow.set_texts(b"title\nend\n", format!("title\n{long}\nend\n").as_bytes());
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let scroll_x = |cx: &TestAppContext| cx.read(|cx| diff.read(cx).scroll_x());
    // Scroll far to the right: the scroll stops at the end of the line.
    let list = flow.bounds("diff-list", cx).expect("the rows show");
    VisualTestContext::from_window(flow.handle, cx).simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-100_000.), gpui::px(0.))),
        ..gpui::ScrollEvent::default()
    });
    draw_all(cx);
    let side_by_side = scroll_x(cx);
    assert!(side_by_side < gpui::px(0.), "the text scrolled");
    // Inline has a wider text column, so a smaller largest scroll.
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    draw_all(cx);
    assert!(scroll_x(cx) > side_by_side, "the scroll is clamped");
    assert!(scroll_x(cx) < gpui::px(0.));
    // A new diff with short lines: no scroll.
    flow.set_texts(b"title\nend\n", b"title\nshort\nend\n");
    diff.update(cx, |diff, cx| diff.reload(cx));
    draw_all(cx);
    assert_eq!(scroll_x(cx), gpui::px(0.));
}

#[gpui::test]
fn the_layout_buttons_and_the_action_change_only_the_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let layout = |cx: &TestAppContext| cx.read(|cx| diff.read(cx).layout());
    assert_eq!(layout(cx), DiffLayout::SideBySide, "the setting");
    flow.click("diff-inline", cx);
    assert_eq!(layout(cx), DiffLayout::Inline);
    // Inline: the old and the new line are two rows (- then +).
    let rows = cx.read(|cx| {
        let diff = diff.read(cx);
        diff.model().unwrap().row_count(diff.layout())
    });
    assert_eq!(rows, 4);
    flow.click("diff-side-by-side", cx);
    assert_eq!(layout(cx), DiffLayout::SideBySide);
    // The action (with the focus in the tab) toggles too.
    cx.dispatch_action(flow.handle, ToggleDiffLayout);
    draw_all(cx);
    assert_eq!(layout(cx), DiffLayout::Inline);
    // A new diff tab takes the setting, not the layout of this tab.
    let staged = flow.open_diff(DiffTarget::HeadToIndex, cx);
    assert_eq!(
        cx.read(|cx| staged.read(cx).layout()),
        DiffLayout::SideBySide
    );
}

/// Whether the "No newline at end of file" marker shows, and if so,
/// whether it is in the left half of the rows.
fn marker_on_left(flow: &Flow, cx: &mut TestAppContext) -> Option<bool> {
    let marker = flow.bounds("diff-no-newline", cx)?;
    let list = flow.bounds("diff-list", cx).expect("the rows show");
    Some(marker.center().x < list.center().x)
}

#[gpui::test]
fn a_final_newline_added_or_removed_shows_the_marker(cx: &mut TestAppContext) {
    let flow = open(cx);
    // Added: the old side (index) has no final newline.
    flow.set_texts(b"title\nend", b"title\nend\n");
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let sides = |cx: &TestAppContext| {
        cx.read(|cx| {
            let model = diff.read(cx).model().cloned().expect("a diff");
            (model.old_no_newline(), model.new_no_newline())
        })
    };
    assert_eq!(sides(cx), (Some(1), None));
    assert_eq!(marker_on_left(&flow, cx), Some(true), "side by side: left");
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    draw_all(cx);
    assert!(marker_on_left(&flow, cx).is_some(), "inline: on the - row");

    // Removed: the new side (disk) has no final newline.
    flow.set_texts(b"title\nend\n", b"title\nend");
    diff.update(cx, |diff, cx| diff.reload(cx));
    draw_all(cx);
    assert_eq!(sides(cx), (None, Some(1)));
    assert!(marker_on_left(&flow, cx).is_some(), "inline: on the + row");
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::SideBySide, cx));
    draw_all(cx);
    assert_eq!(
        marker_on_left(&flow, cx),
        Some(false),
        "side by side: right"
    );

    // Both with no final newline and the last line the same: no marker.
    flow.set_texts(b"old\nend", b"new\nend");
    diff.update(cx, |diff, cx| diff.reload(cx));
    draw_all(cx);
    assert_eq!(sides(cx), (None, None));
    assert_eq!(marker_on_left(&flow, cx), None);
}

#[gpui::test]
fn the_layout_toggle_keeps_the_top_line(cx: &mut TestAppContext) {
    let flow = open(cx);
    // Many lines, one change at the start: the rows of both layouts
    // differ by one after it.
    let lines: String = (0..500).map(|i| format!("line {i}\n")).collect();
    let disk = format!("added\n{lines}");
    flow.set_texts(lines.as_bytes(), disk.as_bytes());
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    diff.update(cx, |diff, cx| diff.scroll_to_row(200, cx));
    draw_all(cx);
    draw_all(cx);
    let top = |cx: &TestAppContext| cx.read(|cx| diff.read(cx).top_row());
    assert_eq!(top(cx), 200, "the scroll shows row 200 at the top");
    // Side by side row 200 is new line 200 ("line 199"): inline row 200
    // too (the added row is the only one with no old line).
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    draw_all(cx);
    let inline = top(cx);
    let line = cx.read(|cx| {
        let model = diff.read(cx).model().cloned().unwrap();
        match model.inline_rows()[inline] {
            sprig_diff::InlineRow::Equal { new, .. } => model.new_line(new).to_owned(),
            other => panic!("not an equal row: {other:?}"),
        }
    });
    assert_eq!(line, "line 199");
}

#[gpui::test]
fn cmd_e_toggles_the_layout_of_the_active_diff_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let layout = |cx: &TestAppContext| cx.read(|cx| diff.read(cx).layout());
    cx.simulate_keystrokes(flow.handle, "cmd-e");
    draw_all(cx);
    assert_eq!(layout(cx), DiffLayout::Inline);
    // The focus in the Git panel list: ⌘E still acts on the diff tab.
    cx.simulate_keystrokes(flow.handle, "ctrl-shift-g");
    draw_all(cx);
    cx.simulate_keystrokes(flow.handle, "cmd-e");
    draw_all(cx);
    assert_eq!(layout(cx), DiffLayout::SideBySide);
}

#[gpui::test]
fn a_save_makes_the_diff_read_the_disk(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    cx.simulate_keystrokes(flow.handle, "cmd-e");
    draw_all(cx);
    flow.type_text("new\n", cx);
    cx.executor().advance_clock(DIFF_UPDATE_DEBOUNCE);
    draw_all(cx);
    cx.simulate_keystrokes(flow.handle, "cmd-s");
    draw_all(cx);
    assert_eq!(
        fs::read_to_string(flow.file()).unwrap(),
        format!("new\n{DISK_TEXT}")
    );
    // The tab is clean: the diff has no buffer, so a disk change counts
    // (with a buffer, `disk_changed` keeps the buffer text).
    fs::write(flow.file(), "title\nsaved elsewhere\nend\n").unwrap();
    diff.update(cx, |diff, cx| diff.disk_changed(cx));
    draw_all(cx);
    assert_eq!(flow.new_line(&diff, cx), "saved elsewhere");
}

#[gpui::test]
fn the_line_numbers_stay_in_place_when_the_text_scrolls(cx: &mut TestAppContext) {
    let flow = open(cx);
    let long = "x".repeat(400);
    flow.set_texts(b"title\nend\n", format!("title\n{long}\nend\n").as_bytes());
    flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let number = flow.bounds("diff-number", cx).expect("numbers show");
    let text = flow.bounds("diff-text", cx).expect("text shows");
    let list = flow.bounds("diff-list", cx).expect("the rows show");
    VisualTestContext::from_window(flow.handle, cx).simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-200.), gpui::px(0.))),
        ..gpui::ScrollEvent::default()
    });
    draw_all(cx);
    assert_eq!(flow.bounds("diff-number", cx), Some(number));
    let moved = flow.bounds("diff-text", cx).expect("text shows");
    assert_eq!(moved.origin.x, text.origin.x - gpui::px(200.));
}

#[gpui::test]
fn the_tab_tooltip_has_the_path_and_the_versions(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::HeadToIndex, cx);
    let path = flow.file();
    cx.read(|cx| {
        let diff = diff.read(cx);
        assert_eq!(diff.name(), FILE);
        assert_eq!(diff.tooltip(), format!("{} (HEAD ↔ Index)", path.display()));
    });
}

/// Layout rounds cells to whole pixels; the scroll limit uses the exact
/// halves and the fractional number column, so they can differ by a pixel.
const LAYOUT_ROUNDING_PX: f32 = 2.;

#[gpui::test]
fn the_scroll_stops_at_the_end_of_a_line_of_wide_chars(cx: &mut TestAppContext) {
    let flow = open(cx);
    // One added line: the only cell with text. CJK chars are wider than
    // one column of the editor font but narrower than two.
    let line = "これは差分表示のテストです。".repeat(20);
    flow.set_texts(b"", format!("{line}\n").as_bytes());
    let diff = flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    for layout in [DiffLayout::SideBySide, DiffLayout::Inline] {
        diff.update(cx, |diff, cx| diff.set_layout(layout, cx));
        draw_all(cx);
        let list = flow.bounds("diff-list", cx).expect("the rows show");
        VisualTestContext::from_window(flow.handle, cx).simulate_event(gpui::ScrollEvent {
            position: list.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-100_000.), gpui::px(0.))),
            ..gpui::ScrollEvent::default()
        });
        draw_all(cx);
        let cell = flow.bounds("diff-cell", cx).expect("the cell shows");
        let text = flow.bounds("diff-text", cx).expect("the text shows");
        // At the largest scroll the end of the text is at the end of the
        // cell: not short of it, not past it.
        assert!(
            (text.right() - cell.right()).abs() <= gpui::px(LAYOUT_ROUNDING_PX),
            "{layout:?}: text ends at {:?}, cell at {:?}",
            text.right(),
            cell.right()
        );
    }
}

#[gpui::test]
fn a_resize_keeps_the_scroll_limit_at_the_line_end(cx: &mut TestAppContext) {
    let flow = open(cx);
    let line = "x".repeat(300);
    flow.set_texts(b"", format!("{line}\n").as_bytes());
    flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let window = cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.bounds().size)
            .unwrap()
    });
    // Narrow: scroll fully to the right.
    VisualTestContext::from_window(flow.handle, cx)
        .simulate_resize(gpui::size(window.width * 0.5, window.height));
    draw_all(cx);
    let list = flow.bounds("diff-list", cx).expect("the rows show");
    VisualTestContext::from_window(flow.handle, cx).simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-100_000.), gpui::px(0.))),
        ..gpui::ScrollEvent::default()
    });
    draw_all(cx);
    // The scroll stops at the line end in the narrow window.
    let line_end_at_edge = |cx: &mut TestAppContext| {
        let cell = flow.bounds("diff-cell", cx).expect("the cell shows");
        let text = flow.bounds("diff-text", cx).expect("the text shows");
        (text.right() - cell.right()).abs() <= gpui::px(LAYOUT_ROUNDING_PX)
    };
    assert!(line_end_at_edge(cx), "narrow: the line end shows");
    // Wider, one frame: the line end is at the right edge of its cell
    // in that frame, with no empty space after it.
    VisualTestContext::from_window(flow.handle, cx).simulate_resize(window);
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    assert!(line_end_at_edge(cx), "wide: no empty space after the line");
}

#[gpui::test]
fn close_all_tabs_closes_the_diff_tabs_too(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    flow.open_diff(DiffTarget::HeadToIndex, cx);
    cx.dispatch_action(flow.handle, CloseAllTabs);
    draw_all(cx);
    assert!(flow.active_diff(cx).is_none());
    assert!(flow.diff_tabs(cx).is_empty());
    assert!(cx.read(|cx| flow.view.read(cx).tab_documents(cx).is_empty()));
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), 2);

    // The diff tab was last, so ⌘⇧T opens it first.
    cx.dispatch_action(flow.handle, ReopenClosedTab);
    draw_all(cx);
    let diff = flow.active_diff(cx).expect("the diff tab opens again");
    assert_eq!(
        cx.read(|cx| diff.read(cx).target()),
        DiffTarget::HeadToIndex
    );
}
