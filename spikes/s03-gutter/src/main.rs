//! Spike S-03 demo window: an edited buffer diffed against `fixtures/base.md`
//! (the "index" text). Marks update 300 ms after the last change, on the
//! background executor, as TDD §9.6 says. Line numbers and soft wrap on.
//!
//! Usage: s03-gutter [WIDTH]   (window width in px, default 720)

use std::time::Duration;

use gpui_base::input::{GutterDecorationCollection, OverviewRulerDecorationCollection};
use gpui_component::{
    ActiveTheme as _, Theme, ThemeMode,
    input::{Editor, EditorState, InputEvent},
};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Task, Window, WindowBounds, WindowOptions, div, px, size,
};
use s03_gutter::{MarkColors, diff_marks, to_gutter, to_overview_bucketed};

const BASE: &str = include_str!("../fixtures/base.md");

/// The demo buffer: BASE with one line changed, two lines added, two lines
/// deleted and the long wrapped paragraph changed.
fn edited() -> String {
    BASE.replace("- second item\n", "- second item, changed\n")
        .replace("- third item\n", "- third item\n- new item one\n- new item two\n")
        .replace(
            "Line that will be deleted in the buffer.\nAnother line that will be deleted.\n",
            "",
        )
        .replace("It goes on for a while", "It now goes on for a long while")
}

struct Spike {
    editor: Entity<EditorState>,
    gutter: GutterDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    pending: Option<Task<()>>,
    _sub: Subscription,
}

impl Spike {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
                .soft_wrap(true)
                .default_value(edited())
        });
        let (gutter, ruler) = editor.update(cx, |s, cx| {
            (
                s.create_gutter_decorations_collection(Vec::new(), cx),
                s.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        });
        let _sub = cx.subscribe(&editor, |this: &mut Self, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.schedule(cx);
            }
        });
        let mut this = Self {
            editor,
            gutter,
            ruler,
            pending: None,
            _sub,
        };
        this.schedule(cx);
        this
    }

    /// Debounce 300 ms, then diff a snapshot in the background, then set
    /// both collections. A newer change drops the older task.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).text().clone();
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let job = cx.background_spawn(async move {
                let buf = text.to_string();
                let marks = diff_marks(BASE, &buf);
                let colors = MarkColors::default();
                let gutter = to_gutter(&buf, &marks, &colors);
                let ruler = to_overview_bucketed(&buf, &marks, &colors, 400);
                (buf, gutter, ruler)
            });
            let (buf, gutter, ruler) = job.await;
            let _ = this.update(cx, |this, cx| {
                // Drop a stale result: the buffer changed while we diffed.
                // Its own task comes later.
                if this.editor.read(cx).text().to_string() != buf {
                    return;
                }
                this.gutter.set(gutter, cx);
                this.ruler.set(ruler, cx);
            });
        }));
    }
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .child(Editor::new(&self.editor).h_full())
    }
}

fn main() {
    let width: f32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(720.);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let bounds = Bounds::centered(None, size(px(width), px(820.)), cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Spike::new(window, cx)),
        )
        .expect("open window");
        cx.activate(true);
    });
}
