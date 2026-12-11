//! Sprigphora app: main, app init, menus, actions, keymap and windows.
//!
//! Usage: `sprigphora [PATH...]`. Each folder opens in its own window; each
//! file opens as a tab (F-1).

mod app;
#[cfg(test)]
mod branch_flow_tests;
#[cfg(test)]
mod code_file_flow_tests;
#[cfg(test)]
mod commit_flow_tests;
#[cfg(test)]
mod current_results_tests;
#[cfg(test)]
mod diff_view_tests;
#[cfg(test)]
mod f11_e2e_tests;
#[cfg(test)]
mod find_flow_tests;
#[cfg(test)]
mod focus_guard_tests;
#[cfg(test)]
mod format_flow_tests;
#[cfg(test)]
mod frame_rate_tests;
#[cfg(test)]
mod git_gutter_tests;
#[cfg(test)]
mod git_panel_tests;
#[cfg(test)]
mod git_status_tests;
#[cfg(test)]
mod git_write_tests;
#[cfg(test)]
mod guard_flow_tests;
#[cfg(test)]
mod highlight_tests;
#[cfg(test)]
mod idle_flow_tests;
#[cfg(test)]
mod image_flow_tests;
mod keymap;
mod logging;
mod menus;
#[cfg(test)]
mod menus_tests;
#[cfg(test)]
mod open_at_match_tests;
#[cfg(test)]
mod open_flow_tests;
#[cfg(test)]
mod preview_find_tests;
#[cfg(test)]
mod preview_flow_tests;
#[cfg(test)]
mod preview_select_tests;
#[cfg(test)]
mod quick_open_flow_tests;
#[cfg(test)]
mod remote_flow_tests;
#[cfg(test)]
mod save_flow_tests;
#[cfg(test)]
mod search_flow_tests;
mod session;
#[cfg(test)]
mod session_flow_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod sidebar_focus_tests;
#[cfg(test)]
mod split_flow_tests;
#[cfg(test)]
mod status_bar_flow_tests;
#[cfg(test)]
mod tab_flow_tests;
#[cfg(target_os = "macos")]
mod terminate;
#[cfg(test)]
mod theme_tests;
#[cfg(target_os = "macos")]
mod trash;
#[cfg(test)]
mod tree_flow_tests;
#[cfg(test)]
mod watch_flow_tests;
#[cfg(test)]
mod zoom_flow_tests;

use std::{path::PathBuf, time::Instant};

use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::App;

fn main() {
    let start = Instant::now();
    logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "start");
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    // The icon files of gpui-component (file tree, clear button) and of our
    // views (preview).
    let application = gpui_kit::application().with_assets(sprig_ui::SprigAssets);
    application.on_reopen(app::reopen);
    // Finder "Open With", double-click and Dock drops (F-1). macOS sends the
    // files of a launch before the app is ready, so they wait in a queue.
    let (url_sender, url_receiver) = unbounded::<Vec<String>>();
    application.on_open_urls(move |urls| {
        // The receiver is gone only when the app quits.
        let _ = url_sender.unbounded_send(urls);
    });
    application.run(move |cx| {
        app::init(cx);
        // FSEvents (W-7, F-5), before the first window. Tests set the fake
        // watcher instead, or none.
        cx.set_global(sprig_ui::FileWatcher::system());
        // Git (G-1): found in the background; windows show git state when
        // it is set. Tests set the fake backend instead, or none.
        sprig_ui::git_store::init_system_git(cx);
        // Discard of an untracked file (#148). Tests set a fake.
        #[cfg(target_os = "macos")]
        trash::install(cx);
        #[cfg(target_os = "macos")]
        terminate::install(cx);
        // The windows of the last session (F-9), then the paths of the
        // command line (#56 Q3) and of Finder.
        session::restore(cx);
        open_start_windows(paths, url_receiver, cx);
        log_first_frame(start, cx);
        // Start-up (TDD §11.2): the window first, then the rest.
        menus::install(cx);
        cx.activate(true);
    });
}

/// Log the time from the start of `main` to the first frame of the active
/// window (P-1 spot check).
fn log_first_frame(start: Instant, cx: &mut App) {
    let Some(handle) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
        return;
    };
    let _ = handle.update(cx, |_, window, _| {
        window.on_next_frame(move |_, _| {
            let ms = start.elapsed().as_millis();
            tracing::info!(ms, "first frame");
        });
    });
}

/// Open the paths from the command line and the files that macOS sent at
/// launch, or one empty window. Then open the files that macOS sends later.
fn open_start_windows(
    mut paths: Vec<PathBuf>,
    mut urls: UnboundedReceiver<Vec<String>>,
    cx: &mut App,
) {
    while let Ok(batch) = urls.try_recv() {
        paths.extend(app::paths_from_urls(batch));
    }
    app::open_paths(paths, cx);
    if cx.windows().is_empty() && app::open_workspace_window(None, cx).is_none() {
        cx.quit();
    }
    cx.spawn(async move |cx| {
        while let Ok(batch) = urls.recv().await {
            cx.update(|cx| {
                app::open_paths(app::paths_from_urls(batch), cx);
                cx.activate(true);
            });
        }
    })
    .detach();
}
