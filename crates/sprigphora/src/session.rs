//! Session restore and save (F-9, F-7, TDD §12.3, §11.2).
//!
//! At start the app reads `session.json` (a small file, read before the
//! first window as the settings are, because the windows need their
//! frames). [`restore`] opens the windows of the session; each window then
//! checks and loads its tabs on the background executor.
//!
//! The app saves the session [`SESSION_SAVE_DELAY`] after the last change
//! of a window, a tab or the recent items, and on quit. A save writes only
//! if the text is not the same as the last one. Writes run in order on the
//! background executor; the write on quit waits for the one before it.
//!
//! When a workspace window closes, its state is kept in the session file
//! (per folder, [`ClosedWorkspaces`]). When that folder opens again, its
//! window comes back with the same frame, tabs and view settings.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, Task, WindowBounds, point, px,
    size,
};
use sprig_ui::{LastActiveWorkspace, RecentItems, WorkspaceView};
use sprig_workspace::{
    ClosedWorkspaces, FrameState, Session, WindowFrame, WindowSession, load_session, session_text,
    write_session_text,
};

use crate::app::{self, AppPaths};

/// The session is saved this long after the last change (TDD §12.3).
pub const SESSION_SAVE_DELAY: Duration = Duration::from_secs(1);

/// The state of the session file.
#[derive(Default)]
struct SessionStore {
    /// The session file. `None`: no session (tests, no `HOME`).
    path: Option<PathBuf>,
    /// The session of the file, until [`restore`] takes it.
    pending: Option<Session>,
    /// The state of the workspace windows that closed.
    closed: ClosedWorkspaces,
    /// The text that was last written (or read).
    written: Option<String>,
    /// The timer of the next save. A new change starts it again.
    save_task: Option<Task<()>>,
    /// The last write. The next write waits for it.
    write_task: Option<Task<()>>,
    /// A write failed: the next save writes also if the text is the same.
    write_failed: Arc<AtomicBool>,
    /// The app quits: the session is saved, and the windows that close now
    /// do not change it.
    quitting: bool,
}

impl Global for SessionStore {}

/// Read the session file of [`AppPaths`] and set the recent items. Call it
/// once in app init, before [`restore`].
pub fn init(cx: &mut App) {
    let path = cx.global::<AppPaths>().session.clone();
    let session = path.as_deref().map(load_session).unwrap_or_default();
    RecentItems::init(session.recent.clone(), cx);
    let written = path.is_some().then(|| session_text(&session));
    cx.set_global(SessionStore {
        path,
        closed: session.closed_workspaces.clone(),
        pending: Some(session),
        written,
        ..SessionStore::default()
    });
    cx.observe_global::<RecentItems>(schedule_save).detach();
    cx.on_app_quit(save_on_quit).detach();
}

/// Open the windows of the session read in [`init`]; each restores its
/// tabs. A window whose workspace folder does not exist any more is not
/// opened. The window that was active comes to the front.
pub fn restore(cx: &mut App) {
    let Some(session) = cx
        .try_global::<SessionStore>()
        .is_some()
        .then(|| cx.global_mut::<SessionStore>().pending.take())
        .flatten()
    else {
        return;
    };
    let mut active = None;
    for (ix, mut window) in session.windows.into_iter().enumerate() {
        // A few `stat` calls before the first window (as the settings
        // read): a window with a missing folder would show an empty tree.
        if let Some(root) = &window.root
            && !root.is_dir()
        {
            tracing::warn!(root = %root.display(), "the workspace of the last session was not found");
            continue;
        }
        // An open window replaces the state of its closed window.
        if let Some(root) = &window.root {
            take_closed(root, cx);
        }
        let bounds = window.frame.and_then(|frame| window_bounds(frame, cx));
        let Some((handle, view)) = app::open_workspace_window_with(window.root.take(), bounds, cx)
        else {
            continue;
        };
        let restored = handle.update(cx, |_, win, cx| {
            view.update(cx, |view, cx| view.restore_session(window, win, cx));
        });
        if let Err(err) = restored {
            tracing::warn!("cannot restore the window: {err:#}");
        }
        if Some(ix) == session.active_window {
            active = Some(handle);
        }
    }
    if let Some(handle) = active {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

/// Save the session when `view` changes or its window closes. The state
/// of a window that closes is kept for its folder.
pub fn watch(view: &Entity<WorkspaceView>, cx: &mut App) {
    cx.observe(view, |_, cx| schedule_save(cx)).detach();
    cx.observe_release(view, |view, cx| {
        let quitting = cx
            .try_global::<SessionStore>()
            .is_none_or(|store| store.quitting);
        // On quit the windows are in the session already.
        if !quitting {
            let state = view.session(cx);
            cx.global_mut::<SessionStore>().closed.remember(state);
            schedule_save(cx);
        }
    })
    .detach();
    schedule_save(cx);
}

/// Take the kept state of the closed window of the folder `root`, if
/// there is one.
pub fn take_closed(root: &std::path::Path, cx: &mut App) -> Option<WindowSession> {
    cx.try_global::<SessionStore>()?;
    let state = cx.global_mut::<SessionStore>().closed.take(root);
    if state.is_some() {
        schedule_save(cx);
    }
    state
}

/// The session as it is now: the workspace windows in the order they
/// opened, and the recent items.
pub fn capture(cx: &mut App) -> Session {
    // The active window, or the one active last if the app is not in
    // front (a quit from the Dock).
    let workspaces = app::live_workspaces(cx);
    let is_workspace = |handle: &AnyWindowHandle| workspaces.iter().any(|(h, _)| h == handle);
    let active = cx.active_window().filter(is_workspace).or_else(|| {
        cx.try_global::<LastActiveWorkspace>()
            .and_then(|last| last.0)
            .filter(is_workspace)
    });
    let mut session = Session {
        recent: RecentItems::lists(cx).clone(),
        closed_workspaces: cx
            .try_global::<SessionStore>()
            .map(|store| store.closed.clone())
            .unwrap_or_default(),
        ..Session::default()
    };
    for (handle, view) in workspaces {
        let mut window = view.read(cx).session(cx);
        // The frame now; the view's own copy if the window is busy.
        window.frame = frame_of(handle, cx).or(window.frame);
        if Some(handle) == active {
            session.active_window = Some(session.windows.len());
        }
        session.windows.push(window);
    }
    session
}

/// Save the session after [`SESSION_SAVE_DELAY`]; a change meanwhile starts
/// the time again.
fn schedule_save(cx: &mut App) {
    let Some(store) = cx.try_global::<SessionStore>() else {
        return;
    };
    if store.path.is_none() || store.quitting {
        return;
    }
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(SESSION_SAVE_DELAY).await;
        cx.update(save);
    });
    cx.global_mut::<SessionStore>().save_task = Some(task);
}

/// Write the session if it changed, after the last write.
fn save(cx: &mut App) {
    let Some((path, text)) = changed_text(cx) else {
        return;
    };
    let store = cx.global_mut::<SessionStore>();
    store.save_task = None;
    let before = store.write_task.take();
    let failed = store.write_failed.clone();
    let task = cx.background_spawn(async move {
        if let Some(before) = before {
            before.await;
        }
        if !write(&path, &text) {
            failed.store(true, Ordering::Relaxed);
        }
    });
    cx.global_mut::<SessionStore>().write_task = Some(task);
}

/// On quit (the guard approved it, F-6): write the session now. The windows
/// still exist here; gpui closes them after this.
fn save_on_quit(cx: &mut App) -> impl Future<Output = ()> + use<> {
    let changed = changed_text(cx);
    let store = cx.global_mut::<SessionStore>();
    store.quitting = true;
    store.save_task = None;
    let before = store.write_task.take();
    async move {
        if let Some(before) = before {
            before.await;
        }
        if let Some((path, text)) = changed {
            write(&path, &text);
        }
    }
}

/// The path and the session text, if the text is not the last one written.
fn changed_text(cx: &mut App) -> Option<(PathBuf, String)> {
    let path = cx.try_global::<SessionStore>()?.path.clone()?;
    let text = session_text(&capture(cx));
    let store = cx.global_mut::<SessionStore>();
    // After a failed write the file may be old: write the text again.
    let failed = store.write_failed.swap(false, Ordering::Relaxed);
    if !failed && store.written.as_ref() == Some(&text) {
        return None;
    }
    store.written = Some(text.clone());
    Some((path, text))
}

/// Write the session file. `false` if the write failed (logged).
fn write(path: &std::path::Path, text: &str) -> bool {
    match write_session_text(path, text) {
        Ok(()) => true,
        Err(err) => {
            tracing::error!(path = %path.display(), "cannot write the session file: {err}");
            false
        }
    }
}

/// The frame of the window `handle`. `None` if it is in an update now.
fn frame_of(handle: AnyWindowHandle, cx: &mut App) -> Option<WindowFrame> {
    let bounds = handle
        .update(cx, |_, window, _| window.window_bounds())
        .ok()?;
    let (state, rect) = match bounds {
        WindowBounds::Windowed(rect) => (FrameState::Normal, rect),
        WindowBounds::Maximized(rect) => (FrameState::Maximized, rect),
        WindowBounds::Fullscreen(rect) => (FrameState::FullScreen, rect),
    };
    Some(WindowFrame {
        state,
        x: rect.origin.x.as_f32(),
        y: rect.origin.y.as_f32(),
        width: rect.size.width.as_f32(),
        height: rect.size.height.as_f32(),
    })
}

/// The window bounds of a saved frame. `None` (the default frame) if the
/// frame is not valid or is on no display now (a display was removed).
pub fn window_bounds(frame: WindowFrame, cx: &App) -> Option<WindowBounds> {
    if !frame.is_valid() {
        return None;
    }
    let rect = Bounds::new(
        point(px(frame.x), px(frame.y)),
        size(px(frame.width), px(frame.height)),
    );
    let displays = cx.displays();
    if !displays.is_empty() && !displays.iter().any(|d| d.bounds().intersects(&rect)) {
        return None;
    }
    Some(match frame.state {
        FrameState::Normal => WindowBounds::Windowed(rect),
        FrameState::Maximized => WindowBounds::Maximized(rect),
        FrameState::FullScreen => WindowBounds::Fullscreen(rect),
    })
}
