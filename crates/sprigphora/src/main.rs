//! Sprigphora app: main, app init, menus, actions, keymap and windows.

mod logging;

use gpui_kit::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use sprig_ui::{WorkspaceView, strings};

/// Default window size (width, height) in points. Used only when there is
/// no saved window frame: on the first start, or with no session. From M1,
/// session restore (F-9, TDD §12.3) opens each window with its saved frame.
const DEFAULT_WINDOW_SIZE: (f32, f32) = (1100., 760.);

fn main() {
    logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "start");

    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let (width, height) = DEFAULT_WINDOW_SIZE;
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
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
