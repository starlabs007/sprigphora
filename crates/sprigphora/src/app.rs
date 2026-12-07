//! App init, app-level actions and workspace windows (W-1).

use std::{
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, PathPromptOptions, PromptLevel,
    Task, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions,
    component::{Theme, TitleBar, input::CursorBlink},
    point, px, size,
};
use sprig_ui::{
    GuardResult, RecentItems, SettingsStore, ThemeStore, WorkspaceView,
    actions::{
        About, ClearRecentItems, CloseWindow, Hide, HideOthers, Minimize, OpenFolder,
        OpenFolderPaths, OpenRecentFile, OpenRecentWorkspace, OpenSettings, Quit, ShowAll,
        ShowDefaultSettings, ShowHelp, ToggleFullScreen, Zoom,
    },
    layout, strings,
};

use crate::{keymap, session};

/// Default window size (width, height) in points. Used only when there is
/// no saved window frame: on the first start, or with no session. Session
/// restore (F-9, TDD §12.3) opens each window with its saved frame.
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

/// Paths of the files that the app reads and opens. Tests use a temporary
/// folder, so that they do not read the settings of the user.
#[derive(Clone, Debug, Default)]
pub struct AppPaths {
    /// `settings.json` (K-1). `None`: use the defaults.
    pub settings: Option<PathBuf>,
    /// The read-only copy of the default settings.
    pub default_settings: Option<PathBuf>,
    /// `session.json` (F-9). `None`: no session restore and no save.
    pub session: Option<PathBuf>,
}

impl Global for AppPaths {}

impl AppPaths {
    /// The paths in the home folder of the user (TDD §12.2).
    pub fn from_home() -> Self {
        Self {
            settings: sprig_settings::settings_path(),
            default_settings: sprig_settings::default_settings_path(),
            session: sprig_settings::session_path(),
        }
    }
}

/// A function that opens a file.
pub type OpenFile = dyn Fn(&Path, &mut App);

/// Opens a file in its default macOS app. A global, so that tests can
/// record the files (the test platform cannot open files).
#[derive(Clone)]
pub struct FileOpener(pub Rc<OpenFile>);

impl Global for FileOpener {}

impl FileOpener {
    fn system() -> Self {
        Self(Rc::new(|path, cx| cx.open_with_system(path)))
    }
}

/// The open workspace windows.
#[derive(Default)]
struct Workspaces(Vec<(AnyWindowHandle, WeakEntity<WorkspaceView>)>);

impl Global for Workspaces {}

/// The state of a quit with the unsaved-changes guard (F-6).
#[derive(Default)]
struct QuitState {
    /// The guard asks about the dirty documents. A second quit does
    /// nothing meanwhile.
    asking: bool,
}

impl Global for QuitState {}

/// Initialize the app: components, theme, settings, app-level actions and
/// keys. All of this is fast; call it before the first window opens (TDD
/// §11.2).
pub fn init(cx: &mut App) {
    init_with(AppPaths::from_home(), cx);
}

/// As [`init`], with the given file paths.
pub fn init_with(paths: AppPaths, cx: &mut App) {
    gpui_kit::init(cx);
    // Code fence grammars (M-8, TDD §7.3), before the first highlighter.
    sprig_ui::code::init();
    // Bracket pairs and indent of the Markdown editor (E-7).
    sprig_ui::editor_commands::init(cx);
    Theme::global_mut(cx).cursor_blink =
        CursorBlink::default().with_idle_timeout(CURSOR_BLINK_IDLE_TIMEOUT);
    // Applies the fonts of the settings to the theme (and syncs it).
    SettingsStore::init(paths.settings.clone(), cx);
    // Needs the settings (`appearance`); re-applies the fonts.
    ThemeStore::init(cx);
    cx.set_global(paths);
    cx.set_global(FileOpener::system());
    cx.set_global(Workspaces::default());
    cx.set_global(QuitState::default());
    // Reads the session file and sets the recent items (F-9, F-7).
    session::init(cx);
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
    cx.on_action(|_: &Quit, cx| quit(cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &ShowHelp, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY")));
    cx.on_action(|_: &OpenFolder, cx| prompt_for_folders(cx));
    cx.on_action(|_: &OpenSettings, cx| open_settings(cx));
    cx.on_action(|_: &ShowDefaultSettings, cx| show_default_settings(cx));
    cx.on_action(|action: &OpenFolderPaths, cx| {
        let OpenFolderPaths { paths, target } = action.clone();
        // Deferred: see `with_active_window`.
        cx.defer(move |cx| open_folders_for(paths, target, cx));
    });
    cx.on_action(|_: &ClearRecentItems, cx| RecentItems::clear(cx));
    cx.on_action(|action: &OpenRecentWorkspace, cx| {
        let path = action.path.clone();
        cx.defer(move |cx| open_recent(path, true, cx));
    });
    cx.on_action(|action: &OpenRecentFile, cx| {
        let path = action.path.clone();
        cx.defer(move |cx| open_recent(path, false, cx));
    });
    cx.on_action(|_: &CloseWindow, cx| with_active_window(cx, close_window));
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

/// Open `settings.json` in the default macOS editor (K-1 in M0). If the file
/// does not exist, make it first with a short header: the user asked for
/// it, so this is not a passive edit (F-11). The app reads the file again
/// when the user comes back to a window.
fn open_settings(cx: &mut App) {
    let Some(path) = cx.global::<AppPaths>().settings.clone() else {
        tracing::warn!("no settings file: HOME is not set");
        return;
    };
    let target = path.clone();
    let task = cx.background_spawn(async move { create_settings_file(&target) });
    open_when_ready(task, path, cx);
}

/// Write all settings with their defaults to a read-only file and open it.
/// The file is made again each time, so it always matches this version.
fn show_default_settings(cx: &mut App) {
    let Some(path) = cx.global::<AppPaths>().default_settings.clone() else {
        tracing::warn!("no default settings file: HOME is not set");
        return;
    };
    let target = path.clone();
    let task = cx.background_spawn(async move { write_default_settings(&target) });
    open_when_ready(task, path, cx);
}

/// Make `settings.json` with [`sprig_settings::NEW_FILE_TEXT`] if it does not
/// exist. An existing file does not change.
fn create_settings_file(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file.write_all(sprig_settings::NEW_FILE_TEXT.as_bytes()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

fn write_default_settings(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // The last copy is read-only: remove it, then write the new one.
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    fs::write(path, sprig_settings::default_settings_text())?;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

/// When `task` is done, open `path`, or tell the user why it cannot open.
fn open_when_ready(task: Task<io::Result<()>>, path: PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(()) => {
                let opener = cx.global::<FileOpener>().0.clone();
                opener(&path, cx);
            }
            Err(err) => {
                tracing::error!(path = %path.display(), "cannot make the settings file: {err}");
                let detail = format!("{}\n{err}", path.display());
                with_active_window(cx, move |window, cx| {
                    drop(window.prompt(
                        PromptLevel::Critical,
                        strings::SETTINGS_OPEN_FAILED,
                        Some(&detail),
                        &[strings::OK],
                        cx,
                    ));
                });
            }
        });
    })
    .detach();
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
#[cfg(test)]
pub fn window_options(cx: &mut App) -> WindowOptions {
    window_options_with(None, cx)
}

/// The options of a new workspace window with `bounds` (a saved frame), or
/// with the default frame.
fn window_options_with(bounds: Option<WindowBounds>, cx: &mut App) -> WindowOptions {
    let (width, height) = DEFAULT_WINDOW_SIZE;
    let (min_width, min_height) = MIN_WINDOW_SIZE;
    let window_size = size(px(width), px(height));
    let bounds = bounds.unwrap_or_else(|| {
        let active_bounds = cx
            .active_window()
            .and_then(|handle| handle.update(cx, |_, window, _| window.bounds()).ok());
        WindowBounds::Windowed(match active_bounds {
            Some(active) => Bounds::new(
                active.origin + point(px(CASCADE_OFFSET), px(CASCADE_OFFSET)),
                window_size,
            ),
            None => Bounds::centered(None, window_size, cx),
        })
    });
    WindowOptions {
        window_bounds: Some(bounds),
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
    open_workspace_window_with(root, None, cx)
}

/// As [`open_workspace_window`], with `bounds` (a saved frame) or the
/// default frame. The session observes the window (F-9).
pub fn open_workspace_window_with(
    root: Option<PathBuf>,
    bounds: Option<WindowBounds>,
    cx: &mut App,
) -> Option<(AnyWindowHandle, Entity<WorkspaceView>)> {
    let options = window_options_with(bounds, cx);
    match gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| WorkspaceView::new(root, window, cx))
    }) {
        Ok((handle, view)) => {
            let workspaces = &mut cx.global_mut::<Workspaces>().0;
            workspaces.retain(|(_, view)| view.upgrade().is_some());
            workspaces.push((handle, view.downgrade()));
            session::watch(&view, cx);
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
    RecentItems::add_workspace(&root, cx);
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
    // The folder comes back as its window was when it closed (F-9).
    let remembered = session::take_closed(&root, cx);
    match empty {
        Some((handle, view)) => {
            // The empty window keeps its frame: it is on screen already.
            let result = handle.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.set_root(root, window, cx);
                    if let Some(state) = remembered {
                        view.restore_session(state, window, cx);
                    }
                });
            });
            if let Err(err) = result {
                tracing::warn!("cannot use the empty window: {err:#}");
            }
        }
        None => {
            let bounds = remembered
                .as_ref()
                .and_then(|state| state.frame)
                .and_then(|frame| session::window_bounds(frame, cx));
            let opened = open_workspace_window_with(Some(root), bounds, cx);
            if let (Some((handle, view)), Some(state)) = (opened, remembered) {
                let result = handle.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.restore_session(state, window, cx));
                });
                if let Err(err) = result {
                    tracing::warn!("cannot restore the window: {err:#}");
                }
            }
        }
    }
}

/// File ▸ Open Recent (F-7): open the recent workspace (`folder`) or file
/// at `path`. The check runs on the background executor. A path that does
/// not exist any more is removed from the menu, and an alert tells the
/// user.
fn open_recent(path: PathBuf, folder: bool, cx: &mut App) {
    let check = cx.background_spawn({
        let path = path.clone();
        async move {
            std::fs::canonicalize(&path)
                .ok()
                .filter(|p| if folder { p.is_dir() } else { p.is_file() })
        }
    });
    cx.spawn(async move |cx| {
        let found = check.await;
        cx.update(|cx| match found {
            Some(found) if folder => open_folder(found, None, cx),
            Some(found) => open_file_in_workspace(found, cx),
            None => {
                RecentItems::remove(&path, cx);
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                with_active_window(cx, move |window, cx| {
                    drop(window.prompt(
                        PromptLevel::Warning,
                        &strings::recent_item_missing(&name),
                        Some(strings::RECENT_ITEM_MISSING_DETAIL),
                        &[strings::OK],
                        cx,
                    ));
                });
            }
        });
    })
    .detach();
}

/// Open the file at `path` (canonical) in a tab: in the window whose
/// workspace holds it (the deepest one), else in the active window if it
/// has a workspace, else its folder opens as a workspace first.
pub fn open_file_in_workspace(path: PathBuf, cx: &mut App) {
    let windows = live_workspaces(cx);
    let holder = windows
        .iter()
        .filter_map(|(handle, view)| {
            let root = view.read(cx).root()?;
            path.starts_with(root)
                .then(|| (root.components().count(), *handle, view.clone()))
        })
        .max_by_key(|(depth, _, _)| *depth)
        .map(|(_, handle, view)| (handle, view));
    let active = cx.active_window();
    let target = holder.or_else(|| {
        windows
            .iter()
            .find(|(handle, view)| Some(*handle) == active && view.read(cx).root().is_some())
            .cloned()
    });
    let target = match target {
        Some(target) => Some(target),
        None => path.parent().and_then(|folder| {
            open_folder(folder.to_path_buf(), None, cx);
            live_workspaces(cx)
                .into_iter()
                .find(|(_, view)| view.read(cx).root() == Some(folder))
        }),
    };
    let Some((handle, view)) = target else {
        tracing::warn!(path = %path.display(), "no window for the file");
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        view.update(cx, |view, cx| view.open_file(path, None, cx));
    });
}

/// ⌘⇧W: close `window` if the unsaved-changes guard (F-6) lets it.
fn close_window(window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let view = live_workspaces(cx)
        .into_iter()
        .find_map(|(other, view)| (other == handle).then_some(view));
    let close = match view {
        Some(view) => view.update(cx, |view, cx| view.should_close_window(window, cx)),
        None => true,
    };
    if close {
        window.remove_window();
    }
}

/// Quit (⌘Q, app menu): first the unsaved-changes guard (F-6), see
/// [`quit_guard`]. The Dock menu, logout and restart come through
/// [`crate::terminate`].
pub fn quit(cx: &mut App) {
    let guard = quit_guard(cx);
    cx.spawn(async move |cx| {
        if guard.await {
            cx.update(approve_quit);
        }
    })
    .detach();
}

/// The unsaved-changes guard (F-6) for a quit: ask about each dirty
/// document, window by window (the active window first), tabs in tab order.
/// `true`: the app can quit. `false`: the user cancelled, a save failed, or
/// a guard runs already.
pub fn quit_guard(cx: &mut App) -> Task<bool> {
    if cx.global::<QuitState>().asking {
        return Task::ready(false);
    }
    let mut windows = live_workspaces(cx);
    let active = cx.active_window();
    // The active window first; the rest keep their order.
    windows.sort_by_key(|(handle, _)| Some(*handle) != active);
    let dirty: Vec<_> = windows
        .into_iter()
        .filter(|(_, view)| view.read(cx).is_dirty(cx))
        .collect();
    if dirty.is_empty() {
        return Task::ready(true);
    }
    cx.global_mut::<QuitState>().asking = true;
    cx.spawn(async move |cx| {
        let mut approved = true;
        for (ix, (handle, view)) in dirty.iter().enumerate() {
            let guard = handle.update(cx, |_, window, cx| {
                window.activate_window();
                // For "Don't Save All": the dirty tabs of the next windows.
                let open = cx.windows();
                let later = dirty[ix + 1..]
                    .iter()
                    .filter(|(handle, _)| open.contains(handle))
                    .map(|(_, view)| view.read(cx).dirty_count(cx))
                    .sum();
                view.update(cx, |view, cx| view.confirm_close_all(later, window, cx))
            });
            let Ok(guard) = guard else {
                // The window closed meanwhile.
                continue;
            };
            match guard.await {
                GuardResult::Close => {}
                GuardResult::DropAll => break,
                GuardResult::Stop => {
                    approved = false;
                    break;
                }
            }
        }
        cx.update(|cx| cx.global_mut::<QuitState>().asking = false);
        approved
    })
}

/// The guard let the app quit: quit with no new dialog.
fn approve_quit(cx: &mut App) {
    #[cfg(target_os = "macos")]
    crate::terminate::approve();
    cx.quit();
}

/// The open workspace windows, in the order they opened.
pub fn live_workspaces(cx: &App) -> Vec<(AnyWindowHandle, Entity<WorkspaceView>)> {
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
        // No settings file: the tests do not read the settings of the user.
        cx.update(|cx| init_with(AppPaths::default(), cx));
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
