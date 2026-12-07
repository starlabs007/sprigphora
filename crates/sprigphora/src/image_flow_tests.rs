//! gpui tests for images in the preview (M-5, #59): a remote image shows a
//! placeholder first and the image after the load, the scroll anchor stays,
//! `preview.block_remote_images` makes no request, one load for an image
//! that shows twice, and a failed load is tried again only when the
//! document comes from disk again. A local test server stands in for the
//! internet.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{ListOffset, TestAppContext, VisualTestContext, px};
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_test_support::{FakeWatcher, Route, TestServer};
use sprig_ui::{
    FileWatcher, PreviewView, WorkspaceView,
    images::{self, ImageStore},
    preview::{IMAGE_PLACEHOLDER_SELECTOR, IMAGE_SELECTOR},
};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_workspace_window};

/// A PNG image of the Read mode fixture.
fn png() -> Vec<u8> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/preview/images/sprig.png");
    fs::read(path).unwrap()
}

/// A 2 × 2 BMP image (24-bit, bottom-up rows padded to 4 bytes).
fn bmp() -> Vec<u8> {
    const HEADER: u32 = 54;
    const ROW: u32 = 8; // 2 pixels × 3 bytes, padded to 4 bytes.
    let size = HEADER + 2 * ROW;
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&HEADER.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER size.
    out.extend_from_slice(&2i32.to_le_bytes());
    out.extend_from_slice(&2i32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // Planes.
    out.extend_from_slice(&24u16.to_le_bytes()); // Bits per pixel.
    out.extend_from_slice(&[0; 24]); // No compression, sizes, colors.
    for _ in 0..2 {
        out.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
    }
    out
}

fn dropped_textures(cx: &TestAppContext) -> u64 {
    cx.read(|cx| cx.global::<ImageStore>().dropped_textures())
}

struct Flow {
    dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    watcher: FakeWatcher,
}

/// Start the app with `settings` (the text of `settings.json`, or `None`)
/// and a fake file watcher.
fn start(settings: Option<&str>, cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("support/settings.json");
    if let Some(text) = settings {
        fs::create_dir_all(settings_path.parent().unwrap()).unwrap();
        fs::write(&settings_path, text).unwrap();
    }
    let paths = AppPaths {
        settings: Some(settings_path),
        default_settings: None,
        session: None,
    };
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.run_until_parked();
    Flow {
        dir,
        handle,
        view,
        watcher,
    }
}

impl Flow {
    /// Write `text` as `doc.md` and open it. The file loads; no frame is
    /// drawn yet, so no image is asked for.
    fn open(&self, text: &str, cx: &mut TestAppContext) -> PathBuf {
        let path = fs::canonicalize(self.dir.path()).unwrap().join("doc.md");
        fs::write(&path, text).unwrap();
        let opened = path.clone();
        self.view
            .update(cx, |view, cx| view.open_file(opened, None, cx));
        cx.run_until_parked();
        path
    }

    /// As [`Self::open`], but run the tasks one at a time and stop as soon
    /// as the preview has the document: before a frame asks for its images.
    fn open_one_step_at_a_time(&self, text: &str, cx: &mut TestAppContext) {
        let path = fs::canonicalize(self.dir.path()).unwrap().join("doc.md");
        fs::write(&path, text).unwrap();
        let opened = path.clone();
        self.view
            .update(cx, |view, cx| view.open_file(opened, None, cx));
        let preview = self.preview(cx);
        while cx.read(|cx| preview.read(cx).document().items.is_empty()) {
            assert!(cx.executor().tick(), "the document did not load");
        }
    }

    /// Draw one frame, without running the background work after it.
    fn frame(&self, cx: &mut TestAppContext) {
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// Run all work (the image loads too), then draw.
    fn settle(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.frame(cx);
        cx.run_until_parked();
        self.frame(cx);
    }

    fn shows(&self, selector: &'static str, cx: &mut TestAppContext) -> bool {
        VisualTestContext::from_window(self.handle, cx)
            .debug_bounds(selector)
            .is_some()
    }

    fn preview(&self, cx: &TestAppContext) -> Entity<PreviewView> {
        cx.read(|cx| self.view.read(cx).preview(cx))
            .expect("a file is open")
    }
}

#[gpui::test]
fn a_remote_image_shows_a_placeholder_then_the_image(cx: &mut TestAppContext) {
    let server = TestServer::start([("/a.png", Route::ok(png()))]);
    let flow = start(None, cx);
    flow.open_one_step_at_a_time(&format!("![pic]({})\n", server.url("/a.png")), cx);
    // The image is asked for, but its load has not run yet.
    flow.frame(cx);
    assert!(flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_SELECTOR, cx));
    flow.settle(cx);
    assert!(flow.shows(IMAGE_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert_eq!(server.requests(), 1);
}

#[gpui::test]
fn an_image_that_loads_above_the_view_keeps_the_scroll_anchor(cx: &mut TestAppContext) {
    let server = TestServer::start([("/a.png", Route::ok(png()))]);
    let flow = start(None, cx);
    let mut text = format!("# Top\n\n![pic]({})\n\n", server.url("/a.png"));
    for n in 0..60 {
        text.push_str(&format!("Paragraph {n}.\n\n"));
    }
    flow.open_one_step_at_a_time(&text, cx);
    let preview = flow.preview(cx);
    let top = ListOffset {
        item_ix: 20,
        offset_in_item: px(5.),
    };
    preview.update(cx, |preview, cx| preview.set_scroll_top(top, cx));
    // The first frame asks for the image; the load ends after it.
    flow.frame(cx);
    assert_eq!(server.requests(), 0);
    flow.settle(cx);
    assert_eq!(server.requests(), 1);
    assert_eq!(cx.read(|cx| preview.read(cx).scroll_top()), top);
}

#[gpui::test]
fn blocked_remote_images_make_no_request(cx: &mut TestAppContext) {
    let server = TestServer::start([("/a.png", Route::ok(png()))]);
    let flow = start(
        Some(r#"{ "preview": { "block_remote_images": true } }"#),
        cx,
    );
    flow.open(&format!("![pic]({})\n", server.url("/a.png")), cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_SELECTOR, cx));
    assert_eq!(server.requests(), 0);
}

#[gpui::test]
fn the_same_image_twice_loads_once(cx: &mut TestAppContext) {
    let server = TestServer::start([("/a.png", Route::ok(png()))]);
    let flow = start(None, cx);
    let url = server.url("/a.png");
    flow.open(&format!("![one]({url})\n\ntext\n\n![two]({url})\n"), cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert_eq!(server.requests(), 1);
}

#[gpui::test]
fn a_failed_image_loads_again_only_after_a_reload(cx: &mut TestAppContext) {
    let server = TestServer::start([]);
    let flow = start(None, cx);
    let path = flow.open(&format!("![pic]({})\n", server.url("/missing.png")), cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert_eq!(server.requests(), 1);
    // More frames do not ask again.
    flow.settle(cx);
    assert_eq!(server.requests(), 1);
    // The file changes on disk: the document loads again, and so does the
    // image.
    fs::write(
        &path,
        format!("![pic]({})\n\nmore\n", server.url("/missing.png")),
    )
    .unwrap();
    flow.watcher.send(vec![FsEvent::Modified(path)]);
    flow.settle(cx);
    assert_eq!(server.requests(), 2);
}

#[gpui::test]
fn a_remote_svg_does_not_load(cx: &mut TestAppContext) {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#;
    let server = TestServer::start([("/a.svg", Route::ok(svg.as_bytes().to_vec()))]);
    let flow = start(None, cx);
    flow.open(&format!("![pic]({})\n", server.url("/a.svg")), cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_SELECTOR, cx));
}

#[gpui::test]
fn a_local_bmp_still_shows(cx: &mut TestAppContext) {
    let flow = start(None, cx);
    fs::write(flow.dir.path().join("logo.bmp"), bmp()).unwrap();
    flow.open("![logo](logo.bmp)\n", cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_SELECTOR, cx));
    assert!(!flow.shows(IMAGE_PLACEHOLDER_SELECTOR, cx));
}

#[gpui::test]
fn a_reload_frees_the_texture_of_the_old_local_image(cx: &mut TestAppContext) {
    let flow = start(None, cx);
    fs::write(flow.dir.path().join("a.png"), png()).unwrap();
    let path = flow.open("![a](a.png)\n", cx);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_SELECTOR, cx));
    assert_eq!(dropped_textures(cx), 0);
    fs::write(&path, "![a](a.png)\n\nmore\n").unwrap();
    flow.watcher.send(vec![FsEvent::Modified(path)]);
    flow.settle(cx);
    assert!(flow.shows(IMAGE_SELECTOR, cx));
    assert_eq!(dropped_textures(cx), 1);
}

#[gpui::test]
fn a_block_during_the_loads_stops_the_queued_requests(cx: &mut TestAppContext) {
    let paths: Vec<String> = (0..images::MAX_CONCURRENT_LOADS + 2)
        .map(|n| format!("/{n}.png"))
        .collect();
    let server = TestServer::start(paths.iter().map(|path| (path.as_str(), Route::ok(png()))));
    let flow = start(None, cx);
    let text: String = paths
        .iter()
        .map(|path| format!("![pic]({})\n\n", server.url(path)))
        .collect();
    flow.open_one_step_at_a_time(&text, cx);
    // The frame asks for all images: some start, the others wait.
    flow.frame(cx);
    cx.update(|cx| images::set_remote_blocked(true, cx));
    flow.settle(cx);
    assert_eq!(server.requests(), images::MAX_CONCURRENT_LOADS);
}
