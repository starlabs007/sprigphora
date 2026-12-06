//! Cost of the Remove Heading check (#52): with a selection of N lines, one
//! frame of the document view with the check, one without it, and the
//! check alone. The result sets `MAX_HEADING_CHECK_LINES`.
//!
//! A measurement tool, not part of the app (as `preview_timing`). Run it in
//! a normal shell (Metal does not work in a macOS sandbox):
//!
//! ```text
//! cargo run --release -p sprig-ui --example heading_check_timing
//! SPRIG_MODE=split cargo run --release -p sprig-ui --example heading_check_timing
//! ```
//!
//! The text is `docs/TDD.md`, `docs/PRD.md` and `README.md`, repeated, with
//! the heading lines left out: the check finds no heading and reads every
//! selected line (the worst case). The text stays under the large-file
//! limit (5 MB), so the editor has its usual colors.

#![allow(missing_docs)]

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, WindowBounds,
    WindowOptions, px, size,
};
use sprig_ui::{
    DocumentView, SettingsStore, ThemeStore, ViewMode, editor_commands::HeadingCheckLimit,
};

/// Selection sizes to measure, in lines.
const LINE_COUNTS: [usize; 9] = [100, 300, 1_000, 2_000, 3_000, 5_000, 10_000, 20_000, 40_000];
/// Lines in the text: more than the largest selection.
const TEXT_LINES: usize = 45_000;
/// Frames per selection size and variant; the median counts.
const RUNS: usize = 41;
/// Window size in points: the default window size of the app.
const WINDOW_WIDTH: f32 = 1100.;
const WINDOW_HEIGHT: f32 = 760.;
/// Environment variable: `split` measures Split mode; else Source mode
/// (editor only: the smallest frame, so the largest share for the check).
const MODE_VAR: &str = "SPRIG_MODE";
/// The files of the text, relative to the repository root.
const CORPUS: [&str; 3] = ["docs/TDD.md", "docs/PRD.md", "README.md"];

/// The corpus lines without headings, repeated to `TEXT_LINES` lines.
fn text() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut lines = Vec::new();
    for file in CORPUS {
        let text = std::fs::read_to_string(root.join(file)).expect("corpus file");
        lines.extend(
            text.lines()
                .filter(|l| !l.trim_start().starts_with('#'))
                .map(str::to_owned),
        );
    }
    let mut out = String::new();
    for line in lines.iter().cycle().take(TEXT_LINES) {
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn render_ms(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) -> f64 {
    let start = Instant::now();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("window is open");
    start.elapsed().as_secs_f64() * 1000.
}

/// Median frame time after a selection change, with the check limit
/// `limit` (0: the check is skipped).
fn frames(
    cx: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    view: &Entity<DocumentView>,
    end: usize,
    limit: usize,
) -> f64 {
    cx.update(|cx| cx.set_global(HeadingCheckLimit(limit)));
    let editor = cx.update(|cx| view.read(cx).editor().cloned().expect("editor"));
    let times = (0..RUNS)
        .map(|run| {
            // A new selection each time: the view renders again.
            let start = run % 2;
            cx.update(|cx| editor.update(cx, |e, cx| e.set_selected_range(start..end, cx)));
            render_ms(cx, handle)
        })
        .collect();
    median(times)
}

/// Median time of the check alone.
fn check(cx: &mut HeadlessAppContext, view: &Entity<DocumentView>) -> f64 {
    cx.update(|cx| cx.set_global(HeadingCheckLimit(usize::MAX)));
    let times = (0..RUNS)
        .map(|_| {
            cx.update(|cx| {
                let start = Instant::now();
                let found = view.read(cx).selection_has_heading(cx);
                assert!(!found, "the text has no headings");
                start.elapsed().as_secs_f64() * 1000.
            })
        })
        .collect();
    median(times)
}

fn main() {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(sprig_ui::SprigAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        sprig_ui::code::init();
        sprig_ui::editor_commands::init(cx);
        SettingsStore::init(None, cx);
        ThemeStore::init(cx);
    });
    let text = text();
    let path: PathBuf = std::env::temp_dir().join("sprig-heading-check.md");
    std::fs::write(&path, &text).expect("temp file");
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mode = if std::env::var(MODE_VAR).is_ok_and(|m| m == "split") {
        ViewMode::SplitVertical
    } else {
        ViewMode::Source
    };

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|cx| DocumentView::new(None, cx))
            })
        })
        .expect("window opens");
    cx.update(|cx| view.update(cx, |v, cx| v.open_file(path.clone(), None, cx)));
    for _ in 0..3 {
        cx.run_until_parked();
        render_ms(&mut cx, handle);
    }
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_mode(mode, window, cx));
    })
    .expect("window is open");
    for _ in 0..3 {
        cx.run_until_parked();
        render_ms(&mut cx, handle);
    }

    println!(
        "{mode:?}, {} lines, {} KB",
        line_starts.len() - 1,
        text.len() / 1024
    );
    println!("| Lines | Frame without check | Frame with check | Check alone | Check / frame |");
    println!("| --- | --- | --- | --- | --- |");
    for lines in LINE_COUNTS {
        // The selection ends inside the last line, so it takes `lines` lines.
        let end = line_starts[lines - 1] + 1;
        let without = frames(&mut cx, handle, &view, end, 0);
        let with = frames(&mut cx, handle, &view, end, usize::MAX);
        let alone = check(&mut cx, &view);
        println!(
            "| {lines} | {without:.3} ms | {with:.3} ms | {alone:.3} ms | {:.1} % |",
            alone / without * 100.
        );
    }
    std::fs::remove_file(&path).ok();
}
