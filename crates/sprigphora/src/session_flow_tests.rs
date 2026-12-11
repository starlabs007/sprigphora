//! Session restore and recent items (issue #56, F-9, F-7, TDD §13.2 flow
//! 10): quit → start gives the same windows, tabs, modes, split layouts,
//! cursors and scroll; a deleted file is skipped with a notice; restore
//! writes no document file (F-11); File ▸ Open Recent and the empty Quick
//! Open list; the file tree state (#88).

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{Modifiers, TestAppContext, VisualTestContext, px};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, WindowBounds};
use sprig_ui::FileTreeView;
use sprig_ui::{
    DocumentView, RecentItems, ViewMode, ViewState, WorkspaceView, Zoom,
    actions::{ClearRecentItems, OpenRecentFile, OpenRecentWorkspace, QuickOpen},
};
use sprig_workspace::{TreeSession, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders, open_workspace_window},
    session::{self, SESSION_SAVE_DELAY},
    tab_flow_tests::disk_state,
};

/// A document with many blocks, so that the preview can scroll.
fn long_text(title: &str) -> String {
    let mut text = format!("# {title}\n\nFirst paragraph.\n\n");
    for n in 0..60 {
        text.push_str(&format!("## Part {n}\n\nText {n}, line one.\n\n"));
    }
    text
}

/// A workspace folder and a session file in a temporary folder.
struct Setup {
    _dir: TempDir,
    /// The workspace folder (canonical).
    root: PathBuf,
    /// A second workspace folder (canonical).
    other: PathBuf,
    /// The session file.
    session: PathBuf,
}

fn setup(files: &[(&str, &str)]) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Setup {
        root: fs::canonicalize(&root).unwrap(),
        other: fs::canonicalize(&other).unwrap(),
        session: dir.path().join("support").join("session.json"),
        _dir: dir,
    }
}

/// Start the app as `main` does: init, restore the session, then one empty
/// window if none opened.
fn start(setup: &Setup, cx: &mut TestAppContext) {
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: Some(setup.session.clone()),
    };
    cx.update(|cx| init_with(paths, cx));
    cx.update(|cx| {
        session::restore(cx);
        if cx.windows().is_empty() {
            open_workspace_window(None, cx);
        }
    });
    draw_all(cx);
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

fn windows(cx: &TestAppContext) -> Vec<(AnyWindowHandle, Entity<WorkspaceView>)> {
    cx.read(live_workspaces)
}

fn only_window(cx: &TestAppContext) -> (AnyWindowHandle, Entity<WorkspaceView>) {
    let windows = windows(cx);
    assert_eq!(windows.len(), 1, "one window");
    windows[0].clone()
}

fn open_file(view: &Entity<WorkspaceView>, path: PathBuf, cx: &mut TestAppContext) {
    view.update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
}

fn documents(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Vec<Entity<DocumentView>> {
    cx.read(|cx| view.read(cx).tab_documents(cx))
}

fn names(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Vec<String> {
    cx.read(|cx| {
        view.read(cx)
            .tab_documents(cx)
            .iter()
            .map(|d| d.read(cx).name())
            .collect()
    })
}

fn view_states(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Vec<ViewState> {
    cx.read(|cx| {
        view.read(cx)
            .tab_documents(cx)
            .iter()
            .map(|d| d.read(cx).view_state(cx))
            .collect()
    })
}

fn bounds(handle: AnyWindowHandle, cx: &mut TestAppContext) -> WindowBounds {
    cx.update(|cx| handle.update(cx, |_, window, _| window.window_bounds()))
        .unwrap()
}

fn keys(handle: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(handle, keys);
    draw_all(cx);
}

fn dispatch(handle: AnyWindowHandle, action: impl gpui::Action, cx: &mut TestAppContext) {
    cx.dispatch_action(handle, action);
    draw_all(cx);
}

/// Open `files` of the workspace in the first app, set up the tabs and
/// the window, and quit. Returns the view states of the tabs.
fn run_first_session(setup: &Setup, cx: &mut TestAppContext) -> (Vec<ViewState>, WindowBounds) {
    start(setup, cx);
    let (handle, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    for name in ["a.md", "b.md", "sub/c.md"] {
        open_file(&view, setup.root.join(name), cx);
    }
    view.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |view, window, cx| {
            view.set_scroll_sync(false, window, cx);
            view.set_zoom(Zoom::from_percent(130), cx);
        },
    );
    keys(handle, "cmd-b", cx);

    // a.md: horizontal split, sides swapped, a selection, both panes
    // scrolled.
    keys(handle, "cmd-1", cx);
    keys(handle, "cmd-e cmd-e alt-cmd-e", cx);
    let docs = documents(&view, cx);
    let editor = cx.read(|cx| docs[0].read(cx).editor().cloned()).unwrap();
    editor.update_in(
        &mut VisualTestContext::from_window(handle, cx),
        |editor, _, cx| {
            editor.set_selected_range(20..31, cx);
            editor.set_scroll_y_f64(-200., cx);
        },
    );
    let preview = cx.read(|cx| docs[0].read(cx).preview().clone());
    preview.update(cx, |preview, cx| preview.scroll_to_item(12, cx));
    draw_all(cx);

    // b.md: Source mode.
    keys(handle, "cmd-2", cx);
    keys(handle, "cmd-e cmd-e cmd-e", cx);
    // c.md: Read, scrolled.
    keys(handle, "cmd-3", cx);
    let preview = cx.read(|cx| docs[2].read(cx).preview().clone());
    preview.update(cx, |preview, cx| preview.scroll_to_item(30, cx));
    draw_all(cx);
    // b.md is the active tab.
    keys(handle, "cmd-2", cx);

    let states = view_states(&view, cx);
    // The set-up took effect, so the comparison after the restore means
    // something.
    let a = states[0];
    assert_eq!(a.mode, ViewMode::SplitHorizontal);
    assert!(a.horizontal.editor_first, "sides swapped");
    assert_eq!(a.editor.map(|e| e.selection), Some((20, 31)));
    assert!(a.editor.is_some_and(|e| e.scroll_y < 0.));
    assert_eq!(a.preview_top.item_ix, 12);
    assert_eq!(states[1].mode, ViewMode::Source);
    assert_eq!(states[2].preview_top.item_ix, 30);
    let frame = bounds(handle, cx);
    cx.quit();
    (states, frame)
}

fn session_files() -> Vec<(&'static str, String)> {
    vec![
        ("a.md", long_text("A")),
        ("b.md", "# B\n\nText of B.\n".to_owned()),
        ("sub/c.md", long_text("C")),
    ]
}

#[gpui::test]
fn quit_and_start_restore_windows_tabs_modes_cursors_and_scroll(cx: &mut TestAppContext) {
    let files = session_files();
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let setup = setup(&files);
    let (states, frame) = run_first_session(&setup, cx);
    assert!(setup.session.exists(), "quit writes the session file");
    let before = disk_state(&setup.root);

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (handle, view) = only_window(&cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).root().map(Path::to_path_buf)),
        Some(setup.root.clone())
    );
    assert_eq!(names(&view, &cx), ["a.md", "b.md", "c.md"]);
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab_index(cx)),
        Some(1),
        "b.md is active"
    );
    // The recent-tab order is not saved: the active tab first, then bar
    // order (#180 OQ-4).
    assert_eq!(
        cx.read(|cx| view.read(cx).recent_tab_indices(cx)),
        [1, 0, 2]
    );
    let restored = view_states(&view, &cx);
    assert_eq!(restored[0].mode, ViewMode::SplitHorizontal);
    assert_eq!(restored[1].mode, ViewMode::Source);
    assert_eq!(restored[2].mode, ViewMode::Read);
    assert_eq!(restored, states);
    assert_eq!(bounds(handle, &mut cx), frame);
    cx.read(|cx| {
        let view = view.read(cx);
        assert!(!view.sidebar_visible());
        assert!(!view.scroll_sync());
        assert_eq!(view.zoom(), Zoom::from_percent(130));
        assert_eq!(view.session_notice(), None);
    });
    // F-11: restore writes no document file.
    assert_eq!(disk_state(&setup.root), before);
}

#[gpui::test]
fn a_deleted_file_is_skipped_with_a_notice(cx: &mut TestAppContext) {
    let files = session_files();
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let setup = setup(&files);
    run_first_session(&setup, cx);
    fs::remove_file(setup.root.join("b.md")).unwrap();

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (handle, view) = only_window(&cx);
    assert_eq!(names(&view, &cx), ["a.md", "c.md"]);
    assert_eq!(
        cx.read(|cx| view.read(cx).session_notice()),
        Some(sprig_ui::strings::session_files_missing(1))
    );
    // A click hides the notice.
    let mut visual = VisualTestContext::from_window(handle, &cx);
    let notice = visual
        .debug_bounds("session-notice")
        .expect("the notice shows");
    visual.simulate_click(notice.center(), Modifiers::none());
    draw_all(&mut cx);
    assert_eq!(cx.read(|cx| view.read(cx).session_notice()), None);
}

#[gpui::test]
fn a_bad_session_file_gives_the_default_start(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    fs::create_dir_all(setup.session.parent().unwrap()).unwrap();
    fs::write(&setup.session, "{ not json").unwrap();
    start(&setup, cx);
    let (_, view) = only_window(cx);
    assert!(cx.read(|cx| view.read(cx).root().is_none()));
    assert!(cx.read(|cx| RecentItems::lists(cx).is_empty()));
}

#[gpui::test]
fn a_missing_workspace_folder_is_not_restored(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    start(&setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone(), setup.other.clone()], cx));
    draw_all(cx);
    assert_eq!(windows(cx).len(), 2);
    cx.quit();
    fs::remove_dir_all(&setup.other).unwrap();

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (_, view) = only_window(&cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).root().map(Path::to_path_buf)),
        Some(setup.root.clone())
    );
}

#[gpui::test]
fn a_start_with_a_folder_restores_the_session_first(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    start(&setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    cx.quit();

    // As `main` with a folder on the command line (#56 Q3): the session
    // window, then a new window for the other folder.
    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    cx.update(|cx| open_folders(vec![setup.other.clone()], cx));
    draw_all(&mut cx);
    let roots: Vec<_> = windows(&cx)
        .iter()
        .map(|(_, view)| cx.read(|cx| view.read(cx).root().map(Path::to_path_buf)))
        .collect();
    assert_eq!(roots, [Some(setup.root.clone()), Some(setup.other.clone())]);
    // The folder of the session does not open a second time.
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(&mut cx);
    assert_eq!(windows(&cx).len(), 2);
}

#[gpui::test]
fn the_session_saves_one_second_after_a_change(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    start(&setup, cx);
    let (_, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    cx.executor().advance_clock(SESSION_SAVE_DELAY);
    cx.run_until_parked();
    let tabs = |setup: &Setup| {
        read_session(&setup.session)
            .unwrap()
            .map(|s| s.windows[0].tabs.len())
    };
    assert_eq!(tabs(&setup), Some(0));

    open_file(&view, setup.root.join("a.md"), cx);
    let almost = SESSION_SAVE_DELAY - Duration::from_millis(1);
    cx.executor().advance_clock(almost);
    cx.run_until_parked();
    assert_eq!(tabs(&setup), Some(0), "not saved yet");
    cx.executor().advance_clock(SESSION_SAVE_DELAY - almost);
    cx.run_until_parked();
    assert_eq!(tabs(&setup), Some(1));
}

#[gpui::test]
fn recent_items_follow_opens_and_clear(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n"), ("sub/b.md", "# B\n")]);
    start(&setup, cx);
    let (handle, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let a = setup.root.join("a.md");
    let b = setup.root.join("sub/b.md");
    open_file(&view, a.clone(), cx);
    open_file(&view, b.clone(), cx);
    cx.read(|cx| {
        let lists = RecentItems::lists(cx);
        assert_eq!(lists.workspaces, std::slice::from_ref(&setup.root));
        assert_eq!(lists.files, [b.clone(), a.clone()]);
    });

    // The empty Quick Open list shows the recent files (#55 Q2).
    keys(handle, "cmd-w cmd-w", cx);
    dispatch(handle, QuickOpen, cx);
    let results: Vec<PathBuf> = cx.read(|cx| {
        let panel = view.read(cx).quick_open_panel().unwrap().read(cx);
        panel
            .result_paths()
            .into_iter()
            .map(Path::to_path_buf)
            .collect()
    });
    assert_eq!(results, [PathBuf::from("sub/b.md"), PathBuf::from("a.md")]);
    keys(handle, "escape", cx);

    // File ▸ Open Recent opens the file in the window of its workspace.
    dispatch(handle, OpenRecentFile { path: a.clone() }, cx);
    assert_eq!(names(&view, cx), ["a.md"]);

    // A recent workspace that is open: its window comes to the front.
    dispatch(
        handle,
        OpenRecentWorkspace {
            path: setup.root.clone(),
        },
        cx,
    );
    assert_eq!(windows(cx).len(), 1);

    // A file that is gone: an alert, and it leaves the menu.
    fs::remove_file(&b).unwrap();
    dispatch(handle, OpenRecentFile { path: b.clone() }, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(sprig_ui::strings::OK);
    cx.read(|cx| assert_eq!(RecentItems::lists(cx).files, std::slice::from_ref(&a)));

    dispatch(handle, ClearRecentItems, cx);
    assert!(cx.read(|cx| RecentItems::lists(cx).is_empty()));
}

#[gpui::test]
fn a_recent_file_outside_the_open_workspaces_opens_as_a_tab(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    let outside = setup.other.join("o.md");
    fs::write(&outside, "# O\n").unwrap();
    start(&setup, cx);
    let (handle, view) = only_window(cx);
    dispatch(handle, OpenRecentFile { path: outside }, cx);
    // Same rule as a file from Finder (#57 Q1): no folder opens for it.
    assert_eq!(
        cx.read(|cx| view.read(cx).root().map(Path::to_path_buf)),
        None
    );
    assert_eq!(names(&view, cx), ["o.md"]);
}

/// Open the workspace with two tabs, give the window another size, and
/// close it with ⌘⇧W.
fn close_a_workspace_window(setup: &Setup, cx: &mut TestAppContext) -> (Vec<String>, WindowBounds) {
    start(setup, cx);
    let (handle, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    open_file(&view, setup.root.join("a.md"), cx);
    open_file(&view, setup.root.join("sub/b.md"), cx);
    keys(handle, "cmd-e", cx);
    VisualTestContext::from_window(handle, cx).simulate_resize(gpui::size(px(900.), px(640.)));
    draw_all(cx);
    let frame = bounds(handle, cx);
    assert_ne!(
        frame.get_bounds().size,
        gpui::size(
            px(crate::app::DEFAULT_WINDOW_SIZE.0),
            px(crate::app::DEFAULT_WINDOW_SIZE.1)
        )
    );
    let tabs = names(&view, cx);
    // The test must not keep the view: it is released when the window
    // closes.
    drop(view);
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    keys(handle, "cmd-shift-w", cx);
    assert!(windows(cx).is_empty(), "the window closed");
    (tabs, frame)
}

#[gpui::test]
fn a_closed_workspace_opens_again_as_it_was(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n"), ("sub/b.md", "# B\n")]);
    let (tabs, frame) = close_a_workspace_window(&setup, cx);
    // Open Recent, Open Folder and drops all come here. (The test platform
    // keeps the closed window as the active one, so a menu action has no
    // target in a test.)
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let (handle, view) = only_window(cx);
    assert_eq!(names(&view, cx), tabs);
    assert_eq!(bounds(handle, cx), frame);
    let mode = cx.read(|cx| view.read(cx).document().unwrap().read(cx).mode());
    assert_eq!(mode, ViewMode::SplitVertical);
    drop(view);

    // It is in the session file too: the next start opens it as it was.
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    draw_all(cx);
    cx.quit();
    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (_, empty) = only_window(&cx);
    assert!(cx.read(|cx| empty.read(cx).root().is_none()));
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(&mut cx);
    assert_eq!(names(&empty, &cx), tabs);
}

#[gpui::test]
fn a_closed_workspace_in_an_empty_window_keeps_that_frame(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n"), ("sub/b.md", "# B\n")]);
    let (tabs, frame) = close_a_workspace_window(&setup, cx);
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    draw_all(cx);
    let empty_frame = bounds(handle, cx);
    assert_ne!(empty_frame, frame);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    assert_eq!(windows(cx).len(), 1);
    assert_eq!(names(&view, cx), tabs);
    assert_eq!(bounds(handle, cx), empty_frame);
}

#[gpui::test]
fn a_tab_opened_during_the_restore_check_stays_active(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n"), ("b.md", "# B\n"), ("c.md", "# C\n")]);
    start(&setup, cx);
    let (_, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    open_file(&view, setup.root.join("a.md"), cx);
    open_file(&view, setup.root.join("b.md"), cx);
    drop(view);
    cx.quit();

    let mut cx = cx.new_app();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: Some(setup.session.clone()),
    };
    cx.update(|cx| init_with(paths, cx));
    cx.update(session::restore);
    // The user opens a file before the restore has checked its files (no
    // background task ran yet).
    let (_, view) = only_window(&cx);
    let c = setup.root.join("c.md");
    view.update(&mut cx, |view, cx| view.open_file(c.clone(), None, cx));
    assert!(cx.read(|cx| view.read(cx).is_restoring()));
    // A save now keeps the tabs of the session and the new tab.
    let saved = cx.update(session::capture);
    let saved_tabs: Vec<PathBuf> = saved.windows[0]
        .tabs
        .iter()
        .map(|tab| tab.path.clone())
        .collect();
    assert_eq!(
        saved_tabs,
        [setup.root.join("a.md"), setup.root.join("b.md"), c.clone()]
    );
    assert_eq!(saved.windows[0].active_tab, Some(2));

    draw_all(&mut cx);
    assert!(!cx.read(|cx| view.read(cx).is_restoring()));
    let mut tabs = names(&view, &cx);
    tabs.sort();
    assert_eq!(tabs, ["a.md", "b.md", "c.md"]);
    let active = cx.read(|cx| view.read(cx).document().unwrap().read(cx).name());
    assert_eq!(active, "c.md", "the user's tab stays active");
}

#[gpui::test]
fn a_failed_session_write_is_tried_again(cx: &mut TestAppContext) {
    let mut setup = setup(&[("a.md", "# A\n")]);
    // The folder of the session file is a file: the write fails.
    let blocker = setup.session.parent().unwrap().to_path_buf();
    fs::write(&blocker, "").unwrap();
    setup.session = blocker.join("session.json");
    start(&setup, cx);
    let (_, view) = only_window(cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    cx.executor().advance_clock(SESSION_SAVE_DELAY);
    cx.run_until_parked();
    assert!(!setup.session.exists());

    // The folder is fixed. A change that does not change the session text
    // still writes it now.
    fs::remove_file(&blocker).unwrap();
    view.update(cx, |_, cx| cx.notify());
    cx.executor().advance_clock(SESSION_SAVE_DELAY);
    cx.run_until_parked();
    let saved = read_session(&setup.session).unwrap().expect("written");
    assert_eq!(saved.windows[0].root, Some(setup.root.clone()));
}

#[gpui::test]
fn the_last_active_window_is_saved_when_the_app_is_not_in_front(cx: &mut TestAppContext) {
    let setup = setup(&[("a.md", "# A\n")]);
    start(&setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone(), setup.other.clone()], cx));
    draw_all(cx);
    let (second, _) = windows(cx)[1].clone();
    cx.update(|cx| second.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    draw_all(cx);
    VisualTestContext::from_window(second, cx).deactivate_window();
    draw_all(cx);
    assert_eq!(cx.update(|cx| cx.active_window()), None);
    let saved = cx.update(session::capture);
    assert_eq!(saved.active_window, Some(1));
}

/// A workspace with many folders, so that the tree can scroll (#88):
/// `f000/` to `f079/`, each with `x.md`, and `f005/inner/y.md`.
fn tree_setup() -> Setup {
    let mut files: Vec<(String, &str)> = (0..80)
        .map(|n| (format!("f{n:03}/x.md"), "# X\n"))
        .collect();
    files.push(("f005/inner/y.md".to_owned(), "# Y\n"));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    setup(&files)
}

fn file_tree(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Entity<FileTreeView> {
    cx.read(|cx| view.read(cx).file_tree().cloned())
        .expect("a folder is open")
}

fn tree_session(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> TreeSession {
    let tree = file_tree(view, cx);
    cx.read(|cx| tree.read(cx).session(cx))
}

/// Expand `folders` in this order and select `select`, all relative paths.
fn set_up_tree(
    view: &Entity<WorkspaceView>,
    folders: &[&str],
    select: &str,
    cx: &mut TestAppContext,
) {
    let tree = file_tree(view, cx);
    let find = |path: &str, cx: &TestAppContext| {
        cx.read(|cx| {
            let model = tree.read(cx).workspace().read(cx).tree();
            model.find(Path::new(path)).expect("the path is loaded")
        })
    };
    for folder in folders {
        let id = find(folder, cx);
        tree.update(cx, |tree, cx| tree.expand(id, cx));
        draw_all(cx);
    }
    let id = find(select, cx);
    tree.update(cx, |tree, cx| tree.select(id, cx));
    draw_all(cx);
}

/// The window of `root` in a first app, with the tree set up: three
/// folders expanded and a file far down selected, so the list scrolled.
fn first_tree_session(setup: &Setup, cx: &mut TestAppContext) -> TreeSession {
    start(setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let (_, view) = only_window(cx);
    set_up_tree(&view, &["f005", "f005/inner", "f060"], "f060/x.md", cx);
    let state = tree_session(&view, cx);
    // The set-up took effect, so the comparison after the restore means
    // something.
    assert_eq!(
        state.expanded,
        ["f005", "f060", "f005/inner"].map(PathBuf::from),
        "by depth, then tree order"
    );
    assert_eq!(state.selected, Some(PathBuf::from("f060/x.md")));
    assert!(
        state
            .top
            .as_ref()
            .is_some_and(|top| top != Path::new("f000")),
        "the list scrolled: {:?}",
        state.top
    );
    state
}

#[gpui::test]
fn quit_and_start_restore_the_file_tree(cx: &mut TestAppContext) {
    let setup = tree_setup();
    let state = first_tree_session(&setup, cx);
    cx.quit();
    let saved = read_session(&setup.session).unwrap().unwrap();
    assert_eq!(saved.windows[0].tree, state);

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (_, view) = only_window(&cx);
    let tree = file_tree(&view, &cx);
    assert!(!cx.read(|cx| tree.read(cx).is_restoring()));
    assert_eq!(tree_session(&view, &cx), state);
}

#[gpui::test]
fn a_closed_workspace_opens_again_with_its_tree(cx: &mut TestAppContext) {
    let setup = tree_setup();
    let state = first_tree_session(&setup, cx);
    let (handle, _) = only_window(cx);
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    keys(handle, "cmd-shift-w", cx);
    assert!(windows(cx).is_empty(), "the window closed");

    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let (_, view) = only_window(cx);
    assert_eq!(tree_session(&view, cx), state);
}

#[gpui::test]
fn a_tree_restore_skips_folders_that_are_gone_or_became_files(cx: &mut TestAppContext) {
    let setup = tree_setup();
    start(&setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let (_, view) = only_window(cx);
    set_up_tree(
        &view,
        &["f005", "f005/inner", "f010", "f020"],
        "f005/inner/y.md",
        cx,
    );
    cx.quit();
    // `f005` (with `inner` and the selected file) is deleted; `f010`
    // becomes a file.
    fs::remove_dir_all(setup.root.join("f005")).unwrap();
    fs::remove_dir_all(setup.root.join("f010")).unwrap();
    fs::write(setup.root.join("f010"), "now a file").unwrap();

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (_, view) = only_window(&cx);
    let state = tree_session(&view, &cx);
    assert_eq!(state.expanded, [PathBuf::from("f020")]);
    // The selected file and all its parents are gone: no selection.
    assert_eq!(state.selected, None);
}

#[gpui::test]
fn a_gone_selection_selects_its_nearest_parent(cx: &mut TestAppContext) {
    let setup = tree_setup();
    start(&setup, cx);
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    draw_all(cx);
    let (_, view) = only_window(cx);
    set_up_tree(&view, &["f005", "f005/inner"], "f005/inner/y.md", cx);
    cx.quit();
    fs::remove_dir_all(setup.root.join("f005/inner")).unwrap();

    let mut cx = cx.new_app();
    start(&setup, &mut cx);
    let (_, view) = only_window(&cx);
    let state = tree_session(&view, &cx);
    assert_eq!(state.expanded, [PathBuf::from("f005")]);
    assert_eq!(state.selected, Some(PathBuf::from("f005")));
}
