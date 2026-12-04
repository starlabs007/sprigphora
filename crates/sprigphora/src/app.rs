//! App init, app-level actions and workspace windows (W-1).

use std::path::PathBuf;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, PathPromptOptions, PromptLevel,
    TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions,
    component::{Theme, TitleBar, input::CursorBlink},
    point, px, size,
};
use sprig_ui::{
    WorkspaceView,
    actions::{
        About, CloseWindow, Hide, HideOthers, Minimize, OpenFolder, OpenFolderPaths, Quit, ShowAll,
        ShowHelp, ToggleFullScreen, Zoom,
    },
    layout, strings,
};

use crate::keymap;

/// Default window size (width, height) in points. Used only when there is
/// no saved window frame: on the first start, or with no session. From M1,
/// session restore (F-9, TDD §12.3) opens each window with its saved frame.
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (1100., 760.);

/// Smallest window size (width, height) in points: the sidebar and two
/// split panes side by side, and the bars above and below the content.
pub const MIN_WINDOW_SIZE: (f32, f32) = (layout::MIN_WINDOW_WIDTH, layout::MIN_WINDOW_HEIGHT);

/// A new window opens this far right and down from the active window
/// (points), so that it does not hide that window fully.
const CASCADE_OFFSET: f32 = 24.;

/// Stop the cursor blink after this time without input (C-12, P-8). The
/// blink is the only timer in `Input` that redraws while the app is idle.
const CURSOR_BLINK_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The open workspace windows.
#[derive(Default)]
struct Workspaces(Vec<(AnyWindowHandle, WeakEntity<WorkspaceView>)>);

impl Global for Workspaces {}

/// Initialize the app: components, theme, app-level actions and keys. All
/// of this is fast; call it before the first window opens (TDD §11.2).
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    Theme::global_mut(cx).cursor_blink =
        CursorBlink::default().with_idle_timeout(CURSOR_BLINK_IDLE_TIMEOUT);
    Theme::sync_base(cx);
    cx.set_global(Workspaces::default());
    register_actions(cx);
    keymap::bind_default_keys(cx);
}

/// The user clicked the Dock icon: open an empty window if none is open.
pub fn reopen(cx: &mut App) {
    if cx.windows().is_empty() {
        open_workspace_window(None, cx);
    }
}

fn register_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &ShowHelp, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY")));
    cx.on_action(|_: &OpenFolder, cx| prompt_for_folders(cx));
    cx.on_action(|action: &OpenFolderPaths, cx| {
        let OpenFolderPaths { paths, target } = action.clone();
        // Deferred: see `with_active_window`.
        cx.defer(move |cx| open_folders_for(paths, target, cx));
    });
    cx.on_action(|_: &CloseWindow, cx| with_active_window(cx, |window, _| window.remove_window()));
    cx.on_action(|_: &Minimize, cx| with_active_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| with_active_window(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &ToggleFullScreen, cx| {
        with_active_window(cx, |window, _| window.toggle_fullscreen());
    });
    cx.on_action(|_: &About, cx| {
        with_active_window(cx, |window, cx| {
            let detail = strings::about_detail(env!("CARGO_PKG_VERSION"));
            // The panel closes itself; the answer is not needed.
            drop(window.prompt(
                PromptLevel::Info,
                strings::APP_NAME,
                Some(&detail),
                &[strings::OK],
                cx,
            ));
        });
    });
}

/// Run `f` on the active window. A global action handler runs while that
/// window is in an update, and it cannot be updated again until that update
/// ends. So the work is deferred.
fn with_active_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        if let Some(handle) = cx.active_window()
            && let Err(err) = handle.update(cx, |_, window, cx| f(window, cx))
        {
            tracing::warn!("cannot use the active window: {err:#}");
        }
    });
}

/// The options of a new workspace window.
pub fn window_options(cx: &mut App) -> WindowOptions {
    let (width, height) = DEFAULT_WINDOW_SIZE;
    let (min_width, min_height) = MIN_WINDOW_SIZE;
    let window_size = size(px(width), px(height));
    let active_bounds = cx
        .active_window()
        .and_then(|handle| handle.update(cx, |_, window, _| window.bounds()).ok());
    let bounds = match active_bounds {
        Some(active) => Bounds::new(
            active.origin + point(px(CASCADE_OFFSET), px(CASCADE_OFFSET)),
            window_size,
        ),
        None => Bounds::centered(None, window_size, cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(min_width), px(min_height))),
        titlebar: Some(TitlebarOptions {
            title: Some(strings::APP_NAME.into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// Open a new workspace window, with or without a folder.
pub fn open_workspace_window(
    root: Option<PathBuf>,
    cx: &mut App,
) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    let options = window_options(cx);
    match gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| WorkspaceView::new(root, window, cx))
    }) {
        Ok((handle, view)) => {
            let workspaces = &mut cx.global_mut::<Workspaces>().0;
            workspaces.retain(|(_, view)| view.upgrade().is_some());
            workspaces.push((handle, view.downgrade()));
            Some((handle, view))
        }
        Err(err) => {
            tracing::error!("cannot open a window: {err:#}");
            None
        }
    }
}

/// Show the folder picker, then open the folders that the user selects.
fn prompt_for_folders(cx: &mut App) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: true,
        prompt: Some(strings::OPEN_FOLDER_PROMPT.into()),
    });
    cx.spawn(async move |cx| match answer.await {
        Ok(Ok(Some(paths))) => cx.update(|cx| open_folders(paths, cx)),
        Ok(Ok(None)) | Err(_) => {}
        Ok(Err(err)) => tracing::error!("cannot show the folder picker: {err:#}"),
    })
    .detach();
}

/// Open each folder as a workspace (W-1). If a window has the folder open
/// already, activate it. Else use the active window if it has no folder,
/// then any window with no folder, else open a new window.
pub fn open_folders(paths: Vec<PathBuf>, cx: &mut App) {
    open_folders_for(paths, None, cx);
}

/// As [`open_folders`], but if `target` has no folder, it is used before
/// the other empty windows (the window of a drop).
fn open_folders_for(paths: Vec<PathBuf>, target: Option<AnyWindowHandle>, cx: &mut App) {
    for path in paths {
        let root = match std::fs::canonicalize(&path) {
            Ok(root) if root.is_dir() => root,
            Ok(_) => {
                tracing::warn!(path = %path.display(), "not a folder");
                continue;
            }
            Err(err) => {
                tracing::warn!(path = %path.display(), "cannot open the folder: {err}");
                continue;
            }
        };
        open_folder(root, target, cx);
    }
}

fn open_folder(root: PathBuf, target: Option<AnyWindowHandle>, cx: &mut App) {
    let windows = live_workspaces(cx);
    let has_root = |view: &Entity<WorkspaceView>, cx: &App| view.read(cx).root().is_some();

    if let Some((handle, _)) = windows
        .iter()
        .find(|(_, view)| view.read(cx).root() == Some(root.as_path()))
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }

    let active = cx.active_window();
    let empty = windows
        .iter()
        .filter(|(_, view)| !has_root(view, cx))
        .min_by_key(|(handle, _)| (Some(*handle) != target, Some(*handle) != active))
        .cloned();
    match empty {
        Some((handle, view)) => {
            let result = handle.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| view.set_root(root, window, cx));
            });
            if let Err(err) = result {
                tracing::warn!("cannot use the empty window: {err:#}");
            }
        }
        None => {
            open_workspace_window(Some(root), cx);
        }
    }
}

fn live_workspaces(cx: &App) -> Vec<(AnyWindowHandle, Entity<WorkspaceView>)> {
    cx.global::<Workspaces>()
        .0
        .iter()
        .filter_map(|(handle, view)| Some((*handle, view.upgrade()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use gpui::TestAppContext;
    use gpui_kit::{AnyWindowHandle, Entity, px, size};
    use sprig_ui::{WorkspaceView, actions::OpenFolder};

    use super::*;

    fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<WorkspaceView>) {
        cx.update(init);
        let opened = cx.update(|cx| open_workspace_window(None, cx));
        cx.run_until_parked();
        opened.expect("the window opens")
    }

    fn root(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> Option<PathBuf> {
        cx.read(|cx| view.read(cx).root().map(Path::to_path_buf))
    }

    /// Two real folders of this repository.
    fn folders() -> (PathBuf, PathBuf) {
        let crate_dir = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap();
        (crate_dir.join("src"), crate_dir)
    }

    /// Drop `paths` on the middle of the window.
    fn drop_on(handle: AnyWindowHandle, paths: Vec<PathBuf>, cx: &mut TestAppContext) {
        let mut vcx = gpui::VisualTestContext::from_window(handle, cx);
        let center = point(
            px(DEFAULT_WINDOW_SIZE.0 / 2.),
            px(DEFAULT_WINDOW_SIZE.1 / 2.),
        );
        vcx.simulate_event(gpui::FileDropEvent::Entered {
            position: center,
            paths: gpui::ExternalPaths(paths.into()),
        });
        vcx.simulate_event(gpui::FileDropEvent::Submit { position: center });
        vcx.run_until_parked();
    }

    #[gpui::test]
    fn window_opens_with_min_size(cx: &mut TestAppContext) {
        let (handle, _) = start(cx);
        let (min_width, min_height) = MIN_WINDOW_SIZE;
        let min = size(px(min_width), px(min_height));
        let options = cx.update(window_options);
        assert_eq!(options.window_min_size, Some(min));

        let bounds = cx
            .update(|cx| handle.update(cx, |_, window, _| window.bounds()))
            .unwrap();
        assert!(bounds.size.width >= min.width && bounds.size.height >= min.height);
    }

    #[gpui::test]
    fn cmd_b_toggles_sidebar(cx: &mut TestAppContext) {
        let (handle, view) = start(cx);
        let visible = |cx: &TestAppContext| cx.read(|cx| view.read(cx).sidebar_visible());
        assert!(visible(cx));
        cx.simulate_keystrokes(handle, "cmd-b");
        assert!(!visible(cx));
        cx.simulate_keystrokes(handle, "cmd-b");
        assert!(visible(cx));
    }

    #[gpui::test]
    fn open_folder_action_sets_root(cx: &mut TestAppContext) {
        let (handle, view) = start(cx);
        let (first, second) = folders();
        assert_eq!(root(&view, cx), None);

        cx.dispatch_action(handle, OpenFolder);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files);
            Some(vec![first.clone()])
        });
        cx.run_until_parked();
        assert_eq!(root(&view, cx), Some(first.clone()));
        assert_eq!(cx.windows().len(), 1);

        // Another folder opens in a new window.
        cx.dispatch_action(handle, OpenFolder);
        cx.simulate_path_prompt_response(|_| Some(vec![second.clone()]));
        cx.run_until_parked();
        assert_eq!(root(&view, cx), Some(first.clone()));
        assert_eq!(cx.windows().len(), 2);

        // The same folder again does not open a third window.
        cx.update(|cx| open_folders(vec![first.clone()], cx));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 2);
    }

    #[gpui::test]
    fn cursor_blink_stops_when_idle(cx: &mut TestAppContext) {
        start(cx);
        let blink = cx.read(|cx| Theme::global(cx).cursor_blink);
        assert_eq!(
            blink,
            CursorBlink::default().with_idle_timeout(CURSOR_BLINK_IDLE_TIMEOUT)
        );
    }

    #[gpui::test]
    fn dropped_folders_open(cx: &mut TestAppContext) {
        let (handle, view) = start(cx);
        let (first, second) = folders();
        let file = first.join("main.rs");
        drop_on(handle, vec![file, first.clone(), second.clone()], cx);
        // The empty window takes the first folder; the next one gets its own
        // window. The file is not a folder (files open in M1).
        assert_eq!(root(&view, cx), Some(first));
        assert_eq!(cx.windows().len(), 2);
    }

    #[gpui::test]
    fn cmd_shift_w_closes_window(cx: &mut TestAppContext) {
        let (handle, _) = start(cx);
        // The test platform does not activate a new window by itself.
        cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(handle));
        cx.simulate_keystrokes(handle, "cmd-shift-w");
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 0);
    }

    #[gpui::test]
    fn drop_of_open_folder_leaves_empty_window_empty(cx: &mut TestAppContext) {
        let (_, view) = start(cx);
        let (folder, _) = folders();
        cx.update(|cx| open_folders(vec![folder.clone()], cx));
        let (handle, empty) = cx
            .update(|cx| open_workspace_window(None, cx))
            .expect("the window opens");
        cx.run_until_parked();

        // A path that is not canonical, for the same folder.
        drop_on(handle, vec![folder.join("..").join("src")], cx);
        assert_eq!(root(&view, cx), Some(folder));
        assert_eq!(root(&empty, cx), None);
        assert_eq!(cx.windows().len(), 2);
    }

    #[gpui::test]
    fn drop_prefers_the_target_window(cx: &mut TestAppContext) {
        let (target, view) = start(cx);
        let (other_handle, other) = cx
            .update(|cx| open_workspace_window(None, cx))
            .expect("the window opens");
        cx.update(|cx| other_handle.update(cx, |_, window, _| window.activate_window()))
            .unwrap();
        cx.run_until_parked();

        let (folder, _) = folders();
        drop_on(target, vec![folder.clone()], cx);
        assert_eq!(root(&view, cx), Some(folder));
        assert_eq!(root(&other, cx), None);
    }

    #[gpui::test]
    fn open_folders_skips_files_and_missing_paths(cx: &mut TestAppContext) {
        let (_, view) = start(cx);
        let (folder, _) = folders();
        let file = folder.join("main.rs");
        let missing = folder.join("no-such-folder");
        cx.update(|cx| open_folders(vec![file, missing], cx));
        cx.run_until_parked();
        assert_eq!(root(&view, cx), None);
        assert_eq!(cx.windows().len(), 1);
    }
}
