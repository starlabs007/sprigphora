//! Sprigphora app: main, app init, menus, actions, keymap and windows.

mod logging;

use gpui_kit::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use sprig_ui::{WorkspaceView, strings};

fn main() {
    logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "start");

    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(strings::APP_NAME.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        match gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| WorkspaceView::new())) {
            Ok(_) => cx.activate(true),
            Err(err) => {
                tracing::error!("cannot open the window: {err:#}");
                cx.quit();
            }
        }
    });
}
