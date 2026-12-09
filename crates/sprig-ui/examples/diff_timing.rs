//! Scroll cost of the diff view in a 5 MB diff (#126, P-4, TDD §9.5): the
//! time of one frame after a scroll by one screen of rows (all rows new,
//! the worst case), in both layouts, and the background diff. Target: a
//! frame well under 8.3 ms (120 Hz, the fastest display of the M3 Macs).
//!
//! A measurement tool, not part of the app (as `gutter_timing`). Run it in
//! a normal shell (Metal does not work in a macOS sandbox):
//!
//! ```text
//! cargo run --release -p sprig-ui --example diff_timing
//! ```
//!
//! Each layout runs with the frame rate counter of the status bar off and
//! on (#140): the counter must add no measurable time to a frame.
//!
//! The text is the one of `gutter_timing`: 100,000 lines (5.2 MB), one
//! change in each 20 lines. The base comes from the fake git backend, as
//! the index version of the file.

#![allow(missing_docs)]

use std::{sync::Arc, time::Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, WindowBounds,
    WindowOptions, px, size,
};
use sprig_git::{BlobRev, Change, EntryKind, RepoStatus, StatusEntry};
use sprig_settings::DiffLayout;
use sprig_test_support::FakeGitBackend;
use sprig_ui::{
    DiffContent, DiffView, Git, GitStore, SettingsStore, ThemeStore, frame_rate::WithFrameRate,
};
use sprig_workspace::DiffTarget;

/// Lines of the base text.
const LINES: usize = 100_000;
/// One change in each this many lines.
const CHANGE_EVERY: usize = 20;
/// Scroll steps per layout; the median and the worst count.
const STEPS: usize = 200;
/// Rows moved in each step: more than one screen, so each frame lays out
/// only new rows.
const ROWS_PER_STEP: usize = 60;
/// Window size in points: the default window size of the app.
const WINDOW_WIDTH: f32 = 1100.;
const WINDOW_HEIGHT: f32 = 760.;
/// The file name in the temp repository.
const FILE: &str = "diff-timing.md";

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

fn settle(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
    }
}

/// Median and worst frame time after a scroll of [`ROWS_PER_STEP`] rows.
fn scroll(
    cx: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    view: &Entity<DiffView>,
) -> (f64, f64) {
    let rows = cx.update(|cx| {
        let view = view.read(cx);
        view.model().expect("a diff").row_count(view.layout())
    });
    let mut times: Vec<f64> = (0..STEPS)
        .map(|step| {
            let row = (step * ROWS_PER_STEP) % rows;
            let start = Instant::now();
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |view, cx| view.scroll_to_row(row, cx));
                window.render_frame(cx);
            })
            .expect("window is open");
            ms(start)
        })
        .collect();
    let top = cx.update(|cx| view.read(cx).top_row());
    assert!(top > 0, "the list scrolled");
    times.sort_by(f64::total_cmp);
    (times[times.len() / 2], times[times.len() - 1])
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

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let path = root.join(FILE);
    let mut diff_view = None;
    let (handle, wrapper) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                let store = cx.new(|cx| {
                    let mut store = GitStore::new(cx);
                    store.set_workspace(root.clone(), cx);
                    store
                });
                let view = cx.new(|cx| {
                    DiffView::new(
                        path,
                        DiffTarget::IndexToWorkingTree,
                        DiffLayout::SideBySide,
                        None,
                        store,
                        cx,
                    )
                });
                diff_view = Some(view.clone());
                cx.new(|_| WithFrameRate::new(view))
            })
        })
        .expect("window opens");
    let view = diff_view.expect("the diff view is made");
    let handle: AnyWindowHandle = handle;
    let start = Instant::now();
    settle(&mut cx, handle);
    let load_ms = ms(start);
    let rows = cx.update(|cx| match view.read(cx).content() {
        DiffContent::Diff(model) => (
            model.row_count(DiffLayout::SideBySide),
            model.row_count(DiffLayout::Inline),
        ),
        other => panic!("no diff: {other:?}"),
    });

    let side = scroll(&mut cx, handle, &view);
    set_counter(&mut cx, handle, &wrapper, true);
    let side_fps = scroll(&mut cx, handle, &view);
    let counted = cx.update(|cx| {
        let frame_rate = wrapper.read(cx).frame_rate().expect("the counter shows");
        frame_rate.read(cx).frames_counted()
    });
    assert!(counted >= STEPS as u64, "the counter counts the frames");
    set_counter(&mut cx, handle, &wrapper, false);
    cx.update(|cx| view.update(cx, |v, cx| v.set_layout(DiffLayout::Inline, cx)));
    settle(&mut cx, handle);
    let inline = scroll(&mut cx, handle, &view);
    set_counter(&mut cx, handle, &wrapper, true);
    let inline_fps = scroll(&mut cx, handle, &view);

    println!(
        "{} lines, {:.1} MB, {} side by side rows, {} inline rows",
        edited.lines().count(),
        edited.len() as f64 / 1e6,
        rows.0,
        rows.1,
    );
    println!("| Step | Median | Worst |");
    println!("| --- | --- | --- |");
    println!("| Open: read, diff, first frame | {load_ms:.0} ms | |");
    println!(
        "| Scroll frame, side by side | {:.2} ms | {:.2} ms |",
        side.0, side.1
    );
    println!(
        "| Scroll frame, side by side, frame rate counter | {:.2} ms | {:.2} ms |",
        side_fps.0, side_fps.1
    );
    println!(
        "| Scroll frame, inline | {:.2} ms | {:.2} ms |",
        inline.0, inline.1
    );
    println!(
        "| Scroll frame, inline, frame rate counter | {:.2} ms | {:.2} ms |",
        inline_fps.0, inline_fps.1
    );
}

/// Turn the frame rate counter (#140) off or on, and draw.
fn set_counter(
    cx: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    wrapper: &Entity<WithFrameRate>,
    on: bool,
) {
    cx.update(|cx| wrapper.update(cx, |wrapper, cx| wrapper.set_counter(on, cx)));
    settle(cx, handle);
}
