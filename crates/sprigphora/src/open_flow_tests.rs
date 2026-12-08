//! UI flows of opening files and folders (issue #57, F-1): the open handler
//! that Finder, the Dock, the command line, ⌘O and drops use. A file in a
//! workspace opens in that window; a file outside all workspaces opens as a
//! tab in the front window (#57 Q1); with no window, a new window with no
//! folder opens, with the sidebar hidden. A folder does not take the tabs of
//! such a window: it opens in a new window. With
//! `files.open_outside_workspace` = `"parent_folder"` (#89), the parent
//! folder of such a file opens first, by the rule of Open Folder.

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{TestAppContext, VisualTestContext, point, px};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{
    SettingsStore, WorkspaceView,
    actions::{OpenFile, OpenRecentFile},
};
use tempfile::TempDir;

use crate::app::{
    AppPaths, DEFAULT_WINDOW_SIZE, init_with, live_workspaces, open_paths, open_workspace_window,
    parent_workspace, paths_from_urls,
};

/// A workspace folder and a folder outside it, each with one file.
struct Setup {
    _dir: TempDir,
    root: PathBuf,
    inside: PathBuf,
    outside: PathBuf,
    other: PathBuf,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    let other = base.join("other");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::create_dir_all(&other).unwrap();
    let inside = root.join("sub").join("in.md");
    let outside = other.join("out.md");
    fs::write(&inside, "# In\n").unwrap();
    fs::write(&outside, "# Out\n").unwrap();
    Setup {
        _dir: dir,
        root,
        inside,
        outside,
        other,
    }
}

fn init(cx: &mut TestAppContext) {
    // No settings and no session: the tests do not read the user's files.
    cx.update(|cx| init_with(AppPaths::default(), cx));
}

/// The settings text of `files.open_outside_workspace` = `"parent_folder"`.
const PARENT_FOLDER: &str = r#"{ "files": { "open_outside_workspace": "parent_folder" } }"#;

/// As [`init`], with a settings file of `text` in a temporary folder. Keep
/// the folder until the test ends.
fn init_with_settings(text: &str, cx: &mut TestAppContext) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, text).unwrap();
    let paths = AppPaths {
        settings: Some(path),
        ..AppPaths::default()
    };
    cx.update(|cx| init_with(paths, cx));
    dir
}

/// Write `text` to the settings file in `dir` and apply it, as a save of
/// the settings tab does.
fn change_settings(dir: &TempDir, text: &str, cx: &mut TestAppContext) {
    fs::write(dir.path().join("settings.json"), text).unwrap();
    cx.update(SettingsStore::reload).detach();
    cx.run_until_parked();
}

/// The window whose view is not one of `known`.
fn new_view(
    known: &[&Entity<WorkspaceView>],
    cx: &TestAppContext,
) -> (AnyWindowHandle, Entity<WorkspaceView>) {
    workspaces(cx)
        .into_iter()
        .find(|(_, view)| !known.contains(&view))
        .expect("a new window opened")
}

fn new_window(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<WorkspaceView>) {
    let opened = cx.update(|cx| open_workspace_window(None, cx));
    cx.run_until_parked();
    opened.expect("the window opens")
}

fn activate(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    // The test platform does not activate a new window by itself.
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    cx.run_until_parked();
}

fn open(paths: Vec<PathBuf>, cx: &mut TestAppContext) {
    cx.update(|cx| open_paths(paths, cx));
    cx.run_until_parked();
}

fn root(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Option<PathBuf> {
    cx.read(|cx| view.read(cx).root().map(Path::to_path_buf))
}

/// The paths of the tabs, in bar order.
fn tabs(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Vec<PathBuf> {
    cx.read(|cx| {
        view.read(cx)
            .tab_documents(cx)
            .iter()
            .filter_map(|d| d.read(cx).path().map(Path::to_path_buf))
            .collect()
    })
}

fn workspaces(cx: &TestAppContext) -> Vec<(AnyWindowHandle, Entity<WorkspaceView>)> {
    cx.read(live_workspaces)
}

#[gpui::test]
fn a_file_in_a_workspace_opens_in_its_window(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (_, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);
    // Another window is in front.
    let (front, _) = new_window(cx);
    activate(front, cx);

    open(vec![setup.inside.clone()], cx);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.inside));
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    assert_eq!(
        cx.update(|cx| cx.active_window()),
        Some(view_handle(&view, cx))
    );
    assert_eq!(workspaces(cx).len(), 2);
}

fn view_handle(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> AnyWindowHandle {
    workspaces(cx)
        .into_iter()
        .find_map(|(handle, other)| (other == *view).then_some(handle))
        .expect("the view has a window")
}

#[gpui::test]
fn a_file_outside_the_workspaces_opens_in_the_front_window(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (front, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);
    let (_, back) = new_window(cx);
    activate(front, cx);

    open(vec![setup.outside.clone()], cx);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));
    assert!(tabs(&back, cx).is_empty());
    // The tree does not change: no folder opens for the file (#57 Q1).
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    assert_eq!(root(&back, cx), None);
    assert_eq!(workspaces(cx).len(), 2);
}

#[gpui::test]
fn parent_folder_opens_a_new_window_for_a_file_outside(cx: &mut TestAppContext) {
    let setup = setup();
    let _settings = init_with_settings(PARENT_FOLDER, cx);
    let (front, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);
    activate(front, cx);

    open(vec![setup.outside.clone()], cx);
    // The front window has a folder: its parent opens in a new window
    // (W-1), and the file opens there.
    assert_eq!(workspaces(cx).len(), 2);
    assert!(tabs(&view, cx).is_empty());
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    let (handle, other) = new_view(&[&view], cx);
    assert_eq!(root(&other, cx), Some(setup.other.clone()));
    assert_eq!(tabs(&other, cx), std::slice::from_ref(&setup.outside));
    assert!(cx.read(|cx| other.read(cx).sidebar_visible()));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(handle));
}

#[gpui::test]
fn parent_folder_uses_an_empty_window(cx: &mut TestAppContext) {
    let setup = setup();
    let _settings = init_with_settings(PARENT_FOLDER, cx);
    let (_, view) = new_window(cx);

    open(vec![setup.outside.clone()], cx);
    assert_eq!(workspaces(cx).len(), 1);
    assert_eq!(root(&view, cx), Some(setup.other.clone()));
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));
}

#[gpui::test]
fn parent_folder_with_no_window_opens_the_folder(cx: &mut TestAppContext) {
    let setup = setup();
    let _settings = init_with_settings(PARENT_FOLDER, cx);
    let second = setup.other.join("second.md");
    fs::write(&second, "# Second\n").unwrap();

    open(vec![setup.outside.clone(), second.clone()], cx);
    let windows = workspaces(cx);
    assert_eq!(windows.len(), 1);
    let (_, view) = &windows[0];
    assert_eq!(root(view, cx), Some(setup.other.clone()));
    assert!(cx.read(|cx| view.read(cx).sidebar_visible()));
    assert_eq!(tabs(view, cx), [setup.outside.clone(), second]);
}

#[gpui::test]
fn parent_folder_uses_the_window_of_that_folder(cx: &mut TestAppContext) {
    let setup = setup();
    let _settings = init_with_settings(PARENT_FOLDER, cx);
    let (_, view) = new_window(cx);
    open(vec![setup.other.clone()], cx);
    let (front, _) = new_window(cx);
    activate(front, cx);

    open(vec![setup.outside.clone()], cx);
    assert_eq!(workspaces(cx).len(), 2);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));
}

#[gpui::test]
fn parent_folder_keeps_a_file_of_a_workspace_in_it(cx: &mut TestAppContext) {
    // #89 Q2: the workspace that holds the file comes first, also for a
    // file in a subfolder.
    let setup = setup();
    let _settings = init_with_settings(PARENT_FOLDER, cx);
    let (_, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);

    open(vec![setup.inside.clone()], cx);
    assert_eq!(workspaces(cx).len(), 1);
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.inside));
}

#[test]
fn parent_folder_is_never_the_disk_root() {
    let root = Path::new("/");
    assert_eq!(parent_workspace(&root.join("a.md")), None);
    assert_eq!(parent_workspace(root), None);
    let folder = root.join("work");
    assert_eq!(
        parent_workspace(&folder.join("a.md")),
        Some(folder.as_path())
    );
}

#[gpui::test]
fn open_recent_follows_the_setting(cx: &mut TestAppContext) {
    let setup = setup();
    let settings = init_with_settings("{}", cx);
    let (handle, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);
    activate(handle, cx);
    let recent = |path: &PathBuf, cx: &mut TestAppContext| {
        cx.dispatch_action(handle, OpenRecentFile { path: path.clone() });
        cx.run_until_parked();
    };

    // "tab" (the default): a tab of the front window, no folder opens.
    recent(&setup.outside, cx);
    assert_eq!(workspaces(cx).len(), 1);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));
    cx.dispatch_action(handle, sprig_ui::actions::CloseTab);
    cx.run_until_parked();

    // "parent_folder" applies with no restart.
    change_settings(&settings, PARENT_FOLDER, cx);
    recent(&setup.outside, cx);
    assert!(tabs(&view, cx).is_empty());
    let (_, other) = new_view(&[&view], cx);
    assert_eq!(root(&other, cx), Some(setup.other.clone()));
    assert_eq!(tabs(&other, cx), std::slice::from_ref(&setup.outside));
}

#[gpui::test]
fn a_change_of_the_setting_applies_to_the_next_open(cx: &mut TestAppContext) {
    let setup = setup();
    let settings = init_with_settings(PARENT_FOLDER, cx);
    let (_, view) = new_window(cx);
    open(vec![setup.root.clone()], cx);
    let third = setup.other.join("third.md");
    fs::write(&third, "# Third\n").unwrap();

    change_settings(
        &settings,
        r#"{ "files": { "open_outside_workspace": "tab" } }"#,
        cx,
    );
    open(vec![setup.outside.clone()], cx);
    assert_eq!(workspaces(cx).len(), 1);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));

    change_settings(&settings, PARENT_FOLDER, cx);
    open(vec![third.clone()], cx);
    let (_, other) = new_view(&[&view], cx);
    assert_eq!(root(&other, cx), Some(setup.other.clone()));
    assert_eq!(tabs(&other, cx), [third]);
}

#[gpui::test]
fn a_file_with_no_window_opens_a_window_with_no_folder(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let second = setup.other.join("second.md");
    fs::write(&second, "# Second\n").unwrap();

    open(vec![setup.outside.clone(), second.clone()], cx);
    let windows = workspaces(cx);
    assert_eq!(windows.len(), 1);
    let (_, view) = &windows[0];
    assert_eq!(root(view, cx), None);
    assert!(!cx.read(|cx| view.read(cx).sidebar_visible()));
    // Both files go to the one new window.
    assert_eq!(tabs(view, cx), [setup.outside.clone(), second]);
}

#[gpui::test]
fn a_folder_does_not_take_the_tabs_of_a_window_with_no_folder(cx: &mut TestAppContext) {
    // A file that opened alone (for example settings.json) must not join
    // the workspace and its saved session.
    let setup = setup();
    init(cx);
    open(vec![setup.outside.clone()], cx);
    let (_, first) = workspaces(cx).remove(0);
    assert!(!cx.read(|cx| first.read(cx).sidebar_visible()));

    open(vec![setup.root.clone()], cx);
    let windows = workspaces(cx);
    assert_eq!(windows.len(), 2);
    // The first window is as it was.
    assert_eq!(root(&first, cx), None);
    assert_eq!(tabs(&first, cx), std::slice::from_ref(&setup.outside));
    // The folder is in a new window, with the sidebar.
    let (_, second) = windows
        .into_iter()
        .find(|(_, view)| view != &first)
        .unwrap();
    assert_eq!(root(&second, cx), Some(setup.root.clone()));
    assert!(tabs(&second, cx).is_empty());
    assert!(cx.read(|cx| second.read(cx).sidebar_visible()));
}

#[gpui::test]
fn a_window_with_no_folder_and_no_tabs_takes_the_folder(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    open(vec![setup.outside.clone()], cx);
    let (handle, view) = workspaces(cx).remove(0);
    cx.dispatch_action(handle, sprig_ui::actions::CloseTab);
    cx.run_until_parked();
    assert!(tabs(&view, cx).is_empty());

    open(vec![setup.root.clone()], cx);
    assert_eq!(workspaces(cx).len(), 1);
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    // The window hid its sidebar for the file; the folder shows it.
    assert!(cx.read(|cx| view.read(cx).sidebar_visible()));
}

#[gpui::test]
fn a_folder_opens_as_a_workspace(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (_, view) = new_window(cx);

    // Not canonical: the same folder by another path.
    open(vec![setup.root.join("sub").join("..")], cx);
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    assert!(tabs(&view, cx).is_empty());
    assert!(cx.read(|cx| view.read(cx).sidebar_visible()));
    assert_eq!(workspaces(cx).len(), 1);
}

#[gpui::test]
fn folders_open_before_files(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (_, view) = new_window(cx);
    let missing = setup.root.join("no-such-file.md");

    // The file comes first, but its folder opens first, so the file opens
    // in that workspace. A missing path is skipped.
    open(vec![missing, setup.inside.clone(), setup.root.clone()], cx);
    assert_eq!(root(&view, cx), Some(setup.root.clone()));
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.inside));
    assert_eq!(workspaces(cx).len(), 1);
}

#[gpui::test]
fn dropped_files_open_in_the_drop_window(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (target, view) = new_window(cx);
    let (front, other) = new_window(cx);
    activate(front, cx);

    let mut vcx = VisualTestContext::from_window(target, cx);
    let center = point(
        px(DEFAULT_WINDOW_SIZE.0 / 2.),
        px(DEFAULT_WINDOW_SIZE.1 / 2.),
    );
    vcx.simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths: gpui::ExternalPaths(vec![setup.outside.clone(), setup.other.clone()].into()),
    });
    vcx.simulate_event(gpui::FileDropEvent::Submit { position: center });
    vcx.run_until_parked();

    // The folder of the file and the file both go to the drop window.
    assert_eq!(root(&view, cx), Some(setup.other.clone()));
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.outside));
    assert!(tabs(&other, cx).is_empty());
    assert_eq!(root(&other, cx), None);
}

#[gpui::test]
fn cmd_o_opens_the_selected_files(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (handle, view) = new_window(cx);
    activate(handle, cx);

    cx.dispatch_action(handle, OpenFile);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && options.multiple);
        Some(vec![setup.inside.clone(), setup.outside.clone()])
    });
    cx.run_until_parked();
    assert_eq!(
        tabs(&view, cx),
        [setup.inside.clone(), setup.outside.clone()]
    );
    assert_eq!(root(&view, cx), None);
}

#[test]
fn file_urls_become_paths() {
    let paths = paths_from_urls(vec![
        "file:///Users/me/My%20Notes/read%20me.md".into(),
        "file:///tmp/a%C3%A9.md".into(),
        "https://example.com/x.md".into(),
        "not a url".into(),
    ]);
    assert_eq!(
        paths,
        [
            PathBuf::from("/Users/me/My Notes/read me.md"),
            PathBuf::from("/tmp/aé.md"),
        ]
    );
}

/// Draw a frame of `handle`, so that debug bounds are current.
fn draw(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update(|cx| handle.update(cx, |_, window, cx| window.render_frame(cx)))
        .unwrap();
    cx.run_until_parked();
}

/// The drop feedback covers the whole window, also when a file is open and
/// its panes draw their own background (smoke check 2.5). It goes away when
/// the drag leaves the window or the files drop.
#[gpui::test]
fn the_drop_feedback_covers_a_window_with_an_open_file(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (handle, view) = new_window(cx);
    open(vec![setup.root.clone(), setup.inside.clone()], cx);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.inside));
    draw(handle, cx);
    let overlay = |cx: &TestAppContext| {
        VisualTestContext::from_window(handle, cx).debug_bounds("drop-overlay")
    };
    assert!(overlay(cx).is_none(), "no overlay with no drag");

    let center = point(
        px(DEFAULT_WINDOW_SIZE.0 / 2.),
        px(DEFAULT_WINDOW_SIZE.1 / 2.),
    );
    let paths = gpui::ExternalPaths(vec![setup.outside.clone()].into());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths: paths.clone(),
    });
    draw(handle, cx);
    let bounds = overlay(cx).expect("the overlay shows during the drag");
    let window = cx
        .update(|cx| handle.update(cx, |_, window, _| window.bounds()))
        .unwrap();
    assert_eq!(bounds.size, window.size, "it covers the whole window");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Exited);
    draw(handle, cx);
    assert!(overlay(cx).is_none(), "the drag left the window");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths,
    });
    vcx.simulate_event(gpui::FileDropEvent::Submit { position: center });
    draw(handle, cx);
    assert!(overlay(cx).is_none(), "the files dropped");
    assert_eq!(
        tabs(&view, cx),
        [setup.inside.clone(), setup.outside.clone()],
        "the drop still opens the file"
    );
}

/// A drag that moves from one window to another moves the drop feedback:
/// the first window does not keep it (smoke check 2.5, two windows).
#[gpui::test]
fn the_drop_feedback_follows_the_drag_to_another_window(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (first, view) = new_window(cx);
    open(vec![setup.root.clone(), setup.inside.clone()], cx);
    assert_eq!(tabs(&view, cx), std::slice::from_ref(&setup.inside));
    let (second, _) = new_window(cx);
    draw(first, cx);
    draw(second, cx);
    let shows = |handle: AnyWindowHandle, cx: &TestAppContext| {
        VisualTestContext::from_window(handle, cx)
            .debug_bounds("drop-overlay")
            .is_some()
    };
    let center = point(
        px(DEFAULT_WINDOW_SIZE.0 / 2.),
        px(DEFAULT_WINDOW_SIZE.1 / 2.),
    );
    let paths = gpui::ExternalPaths(vec![setup.outside.clone()].into());

    VisualTestContext::from_window(first, cx).simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths: paths.clone(),
    });
    draw(first, cx);
    draw(second, cx);
    assert!(shows(first, cx));
    assert!(!shows(second, cx));

    // macOS: the drag leaves the first window, then enters the second.
    VisualTestContext::from_window(first, cx).simulate_event(gpui::FileDropEvent::Exited);
    VisualTestContext::from_window(second, cx).simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths,
    });
    draw(first, cx);
    draw(second, cx);
    assert!(!shows(first, cx), "the first window lost the feedback");
    assert!(shows(second, cx));
}

/// The drop window is cleared when the files drop and when the drag moves
/// out of the window, so a later drag does not start with an old one.
#[gpui::test]
fn a_drop_or_a_move_out_clears_the_drop_window(cx: &mut TestAppContext) {
    let setup = setup();
    init(cx);
    let (handle, _) = new_window(cx);
    draw(handle, cx);
    let drop_window = |cx: &TestAppContext| cx.read(sprig_ui::external_drop_window);
    let id = handle.window_id();
    let center = point(
        px(DEFAULT_WINDOW_SIZE.0 / 2.),
        px(DEFAULT_WINDOW_SIZE.1 / 2.),
    );
    let outside = point(px(-10.), px(-10.));
    let paths = gpui::ExternalPaths(vec![setup.outside.clone()].into());

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Entered {
        position: center,
        paths: paths.clone(),
    });
    assert_eq!(drop_window(cx), Some(id));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Pending { position: outside });
    assert_eq!(drop_window(cx), None, "the drag moved out");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_event(gpui::FileDropEvent::Pending { position: center });
    assert_eq!(drop_window(cx), Some(id));
    vcx.simulate_event(gpui::FileDropEvent::Submit { position: center });
    draw(handle, cx);
    assert_eq!(drop_window(cx), None, "the files dropped");
}
