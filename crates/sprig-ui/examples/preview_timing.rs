//! Preview cost of large files (issue #49, TDD §11.4): the parse, the first
//! frame, and one edit in the middle of the file.
//!
//! A measurement tool, not part of the app: the release build makes only
//! the `sprigphora` binary (`cargo build -p sprigphora`), and Cargo builds
//! an example only with `--example`, `--examples` or `--all-targets`.
//!
//! Run it in a normal shell (Metal does not work in a macOS sandbox):
//!
//! ```text
//! cargo run --release -p sprig-ui --example preview_timing
//! SPRIG_CORPUS=docs/TDD.md,docs/PRD.md cargo run --release -p sprig-ui --example preview_timing
//! ```
//!
//! The default text is the fixture corpus `fixtures/markdown/`: very small
//! blocks, so it is the worst case. `SPRIG_CORPUS` (a comma-separated list
//! of files) gives a text that is more like a real document.
//! `SPRIG_MEASURE_ALL=1` measures all blocks on the first frame, as the
//! preview did before #67 (it now measures all only up to
//! `MEASURE_ALL_MAX_ITEMS` blocks). "Scroll height" is the content height
//! minus the view height: an estimate when not all blocks are measured.

#![allow(missing_docs)]

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, HeadlessAppContext, WindowBounds, WindowOptions, px,
    size,
};
use sprig_ui::{
    PreviewView, SettingsStore, ThemeStore,
    preview::{MeasureAllLimit, parse_preview},
};

const MB: usize = 1024 * 1024;
/// File sizes to measure, in MB: the two large-file limits (TDD §11.4),
/// one size below and one above them.
const SIZES_MB: [usize; 4] = [1, 5, 10, 20];
/// Runs per size: the first run is often slower (caches are cold).
const RUNS: usize = 3;
/// Window size in points: about the size of a preview pane.
const WINDOW_WIDTH: f32 = 800.;
const WINDOW_HEIGHT: f32 = 900.;
/// Environment variable: files to repeat instead of the fixture corpus.
const CORPUS_VAR: &str = "SPRIG_CORPUS";
/// Environment variable: if set, the preview measures all items at every
/// size (as before #67), to compare times and the estimated height.
const MEASURE_ALL_VAR: &str = "SPRIG_MEASURE_ALL";
/// The text that the edit inserts at the start of a line.
const EDIT_TEXT: &str = "x";
/// The path the preview gets. Nothing is read from it or written to it:
/// relative links and images resolve against its folder.
const DOC_PATH: &str = "/nonexistent/large.md";

fn corpus_files() -> Vec<PathBuf> {
    if let Ok(list) = std::env::var(CORPUS_VAR) {
        return list.split(',').map(PathBuf::from).collect();
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/markdown");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("fixtures/markdown exists")
        .map(|e| e.expect("readable folder entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    files
}

/// The corpus, repeated and cut at a line end to at most `size` bytes.
fn text_of_size(size: usize) -> String {
    let mut one = String::new();
    for f in corpus_files() {
        one.push_str(&std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{f:?}: {e}")));
        one.push('\n');
    }
    let mut out = String::with_capacity(size + one.len());
    while out.len() < size {
        out.push_str(&one);
    }
    let cut = out[..size].rfind('\n').map_or(size, |i| i + 1);
    out.truncate(cut);
    out
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn render(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) -> f64 {
    let start = Instant::now();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .expect("window is open");
    ms(start)
}

fn main() {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(sprig_ui::SprigAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        SettingsStore::init(None, cx);
        ThemeStore::init(cx);
    });
    let path = PathBuf::from(DOC_PATH);
    if std::env::var_os(MEASURE_ALL_VAR).is_some() {
        cx.update(|cx| cx.set_global(MeasureAllLimit(usize::MAX)));
    }
    println!("| Size | Blocks | Parse | First frame | Scroll height | Edit parse | Edit frame |");
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for mb in SIZES_MB {
        let text = text_of_size(mb * MB);
        let mid = text[..text.len() / 2].rfind('\n').map_or(0, |i| i + 1);
        let mut edited = text.clone();
        edited.insert_str(mid, EDIT_TEXT);
        for _ in 0..RUNS {
            let start = Instant::now();
            let doc = parse_preview(&text, 0, &path, None);
            let parse = ms(start);
            let blocks = doc.items.len();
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
                .update(|cx| gpui_kit::open_window(options, cx, |_, cx| cx.new(PreviewView::new)))
                .expect("window opens");
            cx.update(|cx| view.update(cx, |v, cx| v.set_document(path.clone(), doc, None, cx)));
            let first = render(&mut cx, handle);
            let height = cx.update(|cx| view.read(cx).max_scroll_offset());

            let start = Instant::now();
            let doc = parse_preview(&edited, 1, &path, None);
            let edit_parse = ms(start);
            cx.update(|cx| view.update(cx, |v, cx| v.update_document(doc, cx)));
            let edit_frame = render(&mut cx, handle);
            println!(
                "| {mb} MB | {blocks} | {parse:.0} ms | {first:.0} ms | {height:.0} | {edit_parse:.0} ms | {edit_frame:.1} ms |"
            );
            cx.update_window(handle, |_, window, _| window.remove_window())
                .expect("window is open");
            cx.run_until_parked();
        }
    }
}
