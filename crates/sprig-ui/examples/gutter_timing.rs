//! Cost of the git gutter marks (#125, P-2, TDD §9.6): one keystroke and
//! one frame of the document view in Source mode, with the marks of the
//! app (gutter and bucketed scrollbar) and with no git store, and the
//! background diff. Target: near the S-03 spike (0.45 ms with 5,000
//! marks).
//!
//! A measurement tool, not part of the app (as `preview_timing`). Run it in
//! a normal shell (Metal does not work in a macOS sandbox):
//!
//! ```text
//! cargo run --release -p sprig-ui --example gutter_timing
//! ```
//!
//! With the marks, the keystroke and the frame also run with the frame rate
//! counter of the status bar on (#140): it must add no measurable time.
//!
//! The text is the one of the spike: 100,000 lines, one change in each 20
//! lines (modified, added, deleted in turn), so 5,000 marks. The base comes
//! from the fake git backend, as the index version of the file.

#![allow(missing_docs)]

use std::{sync::Arc, time::Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, WindowBounds,
    WindowOptions, px, size,
};
use sprig_diff::LineDiff;
use sprig_git::{BlobRev, Change, EntryKind, RepoStatus, StatusEntry};
use sprig_test_support::FakeGitBackend;
use sprig_ui::{
    DocumentView, Git, GitStore, SettingsStore, ThemeStore, ViewMode, frame_rate::WithFrameRate,
};

/// Lines of the base text.
const LINES: usize = 100_000;
/// One change in each this many lines.
const CHANGE_EVERY: usize = 20;
/// Keystrokes per variant; the median counts.
const RUNS: usize = 41;
/// Runs of [`RUNS`] frames each with the frame rate counter on: the
/// keystrokes and the split costs.
const COUNTER_RUNS: usize = 2;
/// Window size in points: the default window size of the app.
const WINDOW_WIDTH: f32 = 1100.;
const WINDOW_HEIGHT: f32 = 760.;
/// The file name in the temp repository.
const FILE: &str = "gutter-timing.md";

/// The base and the edited text.
fn texts() -> (String, String) {
    let base: String = (0..LINES)
        .map(|i| format!("line {i:06} some markdown text with *emphasis* here\n"))
        .collect();
    let edited: String = base
        .lines()
        .enumerate()
        .filter_map(|(i, line)| match i % (CHANGE_EVERY * 3) {
            0 => Some(format!("{line} changed\n")),
            n if n == CHANGE_EVERY => Some(format!("{line}\nnew line\n")),
            n if n == CHANGE_EVERY * 2 => None,
            _ => Some(format!("{line}\n")),
        })
        .collect();
    (base, edited)
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn settle(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
    }
}

/// Median time of a keystroke at the top of the text and a frame.
fn keystrokes(
    cx: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    view: &Entity<DocumentView>,
) -> f64 {
    let editor = cx.update(|cx| view.read(cx).editor().cloned().expect("editor"));
    cx.update(|cx| editor.update(cx, |e, cx| e.set_selected_range(0..0, cx)));
    let times = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            cx.update_window(handle, |_, window, cx| {
                editor.update(cx, |e, cx| e.insert("x", window, cx));
                window.render_frame(cx);
            })
            .expect("window is open");
            ms(start)
        })
        .collect();
    median(times)
}

/// Median time of a keystroke alone, and of a frame alone.
fn split_costs(
    cx: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    view: &Entity<DocumentView>,
) -> (f64, f64) {
    let editor = cx.update(|cx| view.read(cx).editor().cloned().expect("editor"));
    let mut edits = Vec::new();
    let mut frames = Vec::new();
    for _ in 0..RUNS {
        cx.update_window(handle, |_, window, cx| {
            let start = Instant::now();
            editor.update(cx, |e, cx| e.insert("x", window, cx));
            edits.push(ms(start));
            let start = Instant::now();
            window.render_frame(cx);
            frames.push(ms(start));
        })
        .expect("window is open");
    }
    (median(edits), median(frames))
}

/// Open the file in Source mode, with the git store of `root` or none,
/// in a window with the frame rate counter off.
fn open(
    cx: &mut HeadlessAppContext,
    root: &std::path::Path,
    git: bool,
) -> (AnyWindowHandle, Entity<DocumentView>, Entity<WithFrameRate>) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let root_buf = root.to_path_buf();
    let mut document_view = None;
    let (handle, wrapper) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                let store = git.then(|| {
                    cx.new(|cx| {
                        let mut store = GitStore::new(cx);
                        store.set_workspace(root_buf.clone(), cx);
                        store
                    })
                });
                let view = cx.new(|cx| {
                    let mut view = DocumentView::new(Some(root_buf.clone()), cx);
                    if let Some(store) = store {
                        view.set_git_store(store, cx);
                    }
                    view
                });
                document_view = Some(view.clone());
                cx.new(|_| WithFrameRate::new(view))
            })
        })
        .expect("window opens");
    let view = document_view.expect("the document view is made");
    settle(cx, handle);
    let path = root.join(FILE);
    cx.update(|cx| view.update(cx, |v, cx| v.open_file(path, None, cx)));
    settle(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_mode(ViewMode::Source, window, cx));
    })
    .expect("window is open");
    settle(cx, handle);
    (handle, view, wrapper)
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
    let (base, edited) = texts();
    let dir = tempfile::tempdir().expect("temp dir");
    let root = std::fs::canonicalize(dir.path()).expect("temp dir path");
    std::fs::write(root.join(FILE), &edited).expect("temp file");

    let backend = Arc::new(FakeGitBackend::new());
    let repo = backend.add_repo(&root);
    backend.set_status(
        &repo,
        RepoStatus {
            entries: vec![StatusEntry {
                path: FILE.into(),
                kind: EntryKind::Ordinary {
                    index: Change::Unmodified,
                    worktree: Change::Modified,
                    submodule: None,
                },
            }],
            ..RepoStatus::default()
        },
    );
    backend.set_blob(&repo, BlobRev::Index, FILE, Some(base.as_bytes()));
    cx.update(|cx| cx.set_global(Git(backend)));

    let start = Instant::now();
    let marks = LineDiff::new(&base, &edited).gutter_marks();
    let diff_ms = ms(start);

    let (plain_handle, plain, _) = open(&mut cx, &root, false);
    let without = keystrokes(&mut cx, plain_handle, &plain);

    let (handle, view, wrapper) = open(&mut cx, &root, true);
    let gutter = cx.update(|cx| view.read(cx).git_gutter().cloned().expect("gutter"));
    let (set, ruler) = cx.update(|cx| {
        let gutter = gutter.read(cx);
        (gutter.marks().len(), gutter.ruler_len(cx))
    });
    assert_eq!(set, marks.len(), "the marks are set");
    let with = keystrokes(&mut cx, handle, &view);
    let (edit, frame) = split_costs(&mut cx, handle, &view);
    cx.update(|cx| wrapper.update(cx, |wrapper, cx| wrapper.set_counter(true, cx)));
    settle(&mut cx, handle);
    let with_fps = keystrokes(&mut cx, handle, &view);
    let (_, frame_fps) = split_costs(&mut cx, handle, &view);
    let counted = cx.update(|cx| {
        let frame_rate = wrapper.read(cx).frame_rate().expect("the counter shows");
        frame_rate.read(cx).frames_counted()
    });
    assert!(
        counted >= (COUNTER_RUNS * RUNS) as u64,
        "the counter counts the frames"
    );

    println!(
        "{} lines, {:.1} MB, {} marks, {ruler} scrollbar marks",
        edited.lines().count(),
        edited.len() as f64 / 1e6,
        marks.len(),
    );
    println!("| Step | Time |");
    println!("| --- | --- |");
    println!("| Line diff (background) | {diff_ms:.1} ms |");
    println!("| Keystroke + frame, no git | {without:.2} ms |");
    println!("| Keystroke + frame, marks | {with:.2} ms |");
    println!("| Keystroke alone, marks | {edit:.2} ms |");
    println!("| Frame alone, marks | {frame:.2} ms |");
    println!("| Keystroke + frame, marks, frame rate counter | {with_fps:.2} ms |");
    println!("| Frame alone, marks, frame rate counter | {frame_fps:.2} ms |");
}
