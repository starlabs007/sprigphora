//! Sprigphora app: main, app init, menus, actions, keymap and windows.
//!
//! Usage: `sprigphora [FOLDER...]`. Each folder opens in its own window.

mod app;
#[cfg(test)]
mod find_flow_tests;
#[cfg(test)]
mod format_flow_tests;
#[cfg(test)]
mod guard_flow_tests;
#[cfg(test)]
mod highlight_tests;
mod keymap;
mod logging;
mod menus;
#[cfg(test)]
mod preview_flow_tests;
#[cfg(test)]
mod quick_open_flow_tests;
#[cfg(test)]
mod save_flow_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod split_flow_tests;
#[cfg(test)]
mod tab_flow_tests;
#[cfg(target_os = "macos")]
mod terminate;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod tree_flow_tests;
#[cfg(test)]
mod watch_flow_tests;
#[cfg(test)]
mod zoom_flow_tests;

use std::path::PathBuf;

use gpui_kit::App;

fn main() {
    logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "start");
    let folders: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    // The icon files of gpui-component (file tree, clear button) and of our
    // views (preview).
    let application = gpui_kit::application().with_assets(sprig_ui::SprigAssets);
    application.on_reopen(app::reopen);
    application.run(move |cx| {
        app::init(cx);
        // FSEvents (W-7, F-5), before the first window. Tests set the fake
        // watcher instead, or none.
        cx.set_global(sprig_ui::FileWatcher::system());
        #[cfg(target_os = "macos")]
        terminate::install(cx);
        open_start_windows(folders, cx);
        // Start-up (TDD §11.2): the window first, then the rest.
        menus::install(cx);
        cx.activate(true);
    });
}

/// Open the folders from the command line, or one empty window.
fn open_start_windows(folders: Vec<PathBuf>, cx: &mut App) {
    app::open_folders(folders, cx);
    if cx.windows().is_empty() && app::open_workspace_window(None, cx).is_none() {
        cx.quit();
    }
}
