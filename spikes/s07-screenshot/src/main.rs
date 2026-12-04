//! S-07 spike: how screenshot tests get pixels of a real gpui render.
//!
//! Subcommands:
//!   headless            Metal offscreen render through `HeadlessAppContext`
//!                       (no window server, no Screen Recording permission).
//!                       Writes out/<name>.png and compares with golden/<name>.png.
//!                       SPRIG_UPDATE_GOLDEN=1 writes new goldens.
//!   window              Real NSWindow: `Window::render_to_image()`, then
//!                       CGWindowListCreateImage and `screencapture -l` for the
//!                       same window, to compare with the CoreGraphics path.
//!   diff <a.png> <b.png> Compare two PNGs with the tolerance rule.

use std::{path::Path, sync::Arc, time::Instant};

use anyhow::{Context as _, Result, bail};
use gpui_component::{
    ActiveTheme as _, Theme, ThemeMode,
    input::{Editor, EditorState},
    text::TextView,
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, HeadlessAppContext, IntoElement,
    ParentElement as _, Render, Styled as _, Window, WindowBounds, WindowOptions, div, px, size,
};
use gpui_kit::test::TestWindowExt as _;
use image::RgbaImage;

const SAMPLE: &str = include_str!("../fixtures/sample.md");
const W: f32 = 900.;
const H: f32 = 560.;

struct Fixture {
    editor: Entity<EditorState>,
}

impl Fixture {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
                .soft_wrap(true)
                .default_value(SAMPLE)
        });
        Self { editor }
    }
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().w_1_2().h_full().child(Editor::new(&self.editor).h_full()))
            .child(
                div()
                    .w_1_2()
                    .h_full()
                    .p_4()
                    .child(TextView::markdown("preview", SAMPLE)),
            )
    }
}

fn options(show: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(W), px(H)),
        })),
        focus: false,
        show,
        ..Default::default()
    }
}

// ---------- headless ----------

fn headless_context() -> HeadlessAppContext {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(gpui_kit::assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    cx
}

fn shot(cx: &mut HeadlessAppContext, mode: ThemeMode) -> Result<RgbaImage> {
    cx.update(|cx| Theme::change(mode, None, cx));
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options(false), cx, |window, cx| {
            cx.new(|cx| Fixture::new(window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    // Let background work (tree-sitter parse, highlight) finish, then paint.
    for _ in 0..3 {
        cx.run_until_parked();
        // Fire debounced work (e.g. injected-language highlight) on the fake clock.
        cx.advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))?;
    }
    let img = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(img)
}

fn headless() -> Result<()> {
    let update = std::env::var("SPRIG_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    std::fs::create_dir_all("out")?;
    std::fs::create_dir_all("golden")?;
    let t = Instant::now();
    let mut cx = headless_context();
    println!("context + renderer: {:?}", t.elapsed());
    let mut failed = false;
    for (name, mode) in [("fixture-light", ThemeMode::Light), ("fixture-dark", ThemeMode::Dark)] {
        let t = Instant::now();
        let img = shot(&mut cx, mode)?;
        // Second render in the same process: must be identical.
        let again = shot(&mut cx, mode)?;
        println!(
            "{name}: {}x{} in {:?} (2 renders), same-process repeat identical: {}",
            img.width(),
            img.height(),
            t.elapsed(),
            img == again
        );
        img.save(format!("out/{name}.png"))?;
        let golden = format!("golden/{name}.png");
        if update || !Path::new(&golden).exists() {
            img.save(&golden)?;
            println!("  wrote {golden}");
            continue;
        }
        let want = image::open(&golden)?.to_rgba8();
        let r = diff(&want, &img);
        println!("  vs golden: {r}");
        if !r.pass() {
            failed = true;
            r.diff_image.save(format!("out/{name}.diff.png"))?;
        }
    }
    if failed {
        bail!("screenshot mismatch; see out/*.diff.png (SPRIG_UPDATE_GOLDEN=1 to accept)");
    }
    Ok(())
}

// ---------- compare ----------

/// Per channel, a pixel "differs" when any channel moves more than
/// `CHANNEL_TOL` (0..255). The image fails when more than `MAX_RATIO` of
/// pixels differ, or when the sizes differ.
const CHANNEL_TOL: u8 = 24;
const MAX_RATIO: f64 = 0.001; // 0.1 %

struct DiffResult {
    size_ok: bool,
    exact: usize,
    over_tol: usize,
    total: usize,
    max_delta: u8,
    diff_image: RgbaImage,
}

impl DiffResult {
    fn pass(&self) -> bool {
        self.size_ok && (self.over_tol as f64) <= self.total as f64 * MAX_RATIO
    }
}

impl std::fmt::Display for DiffResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.size_ok {
            return write!(f, "FAIL size differs");
        }
        write!(
            f,
            "{} | differ(any)={} differ(>{CHANNEL_TOL})={} of {} ({:.4}%), max channel delta={}",
            if self.pass() { "PASS" } else { "FAIL" },
            self.exact,
            self.over_tol,
            self.total,
            self.over_tol as f64 * 100. / self.total as f64,
            self.max_delta
        )
    }
}

fn diff(a: &RgbaImage, b: &RgbaImage) -> DiffResult {
    if a.dimensions() != b.dimensions() {
        return DiffResult {
            size_ok: false,
            exact: 0,
            over_tol: 0,
            total: 0,
            max_delta: 0,
            diff_image: RgbaImage::new(1, 1),
        };
    }
    let mut out = RgbaImage::new(a.width(), a.height());
    let (mut exact, mut over, mut max_delta) = (0, 0, 0u8);
    for (x, y, pa) in a.enumerate_pixels() {
        let pb = b.get_pixel(x, y);
        let d = (0..4).map(|i| pa[i].abs_diff(pb[i])).max().unwrap();
        max_delta = max_delta.max(d);
        if d > 0 {
            exact += 1;
        }
        let px = if d > CHANNEL_TOL {
            over += 1;
            [255, 0, 255, 255]
        } else {
            // Faded copy of the golden so the diff has context.
            let g = ((pa[0] as u16 + pa[1] as u16 + pa[2] as u16) / 3 / 4 + 190) as u8;
            [g, g, g, 255]
        };
        out.put_pixel(x, y, image::Rgba(px));
    }
    DiffResult {
        size_ok: true,
        exact,
        over_tol: over,
        total: (a.width() * a.height()) as usize,
        max_delta,
        diff_image: out,
    }
}

fn diff_cmd(a: &str, b: &str) -> Result<()> {
    let a = image::open(a).with_context(|| a.to_string())?.to_rgba8();
    let b = image::open(b).with_context(|| b.to_string())?.to_rgba8();
    let r = diff(&a, &b);
    println!("{}x{} vs {}x{}: {r}", a.width(), a.height(), b.width(), b.height());
    std::fs::create_dir_all("out")?;
    if r.size_ok {
        r.diff_image.save("out/diff.png")?;
    }
    Ok(())
}

// ---------- real window ----------

fn our_window_ids() -> Vec<u32> {
    use core_foundation::{
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    };
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowListOptionAll, kCGWindowNumber,
        kCGWindowOwnerPID,
    };
    let pid = std::process::id() as i64;
    let Some(list) = copy_window_info(kCGWindowListOptionAll, kCGNullWindowID) else {
        return vec![];
    };
    let mut ids = vec![];
    for item in list.iter() {
        let dict: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*item as _) };
        let num = |k| {
            dict.find(unsafe { CFString::wrap_under_get_rule(k) })
                .and_then(|v| v.downcast::<CFNumber>())
                .and_then(|n| n.to_i64())
        };
        if num(unsafe { kCGWindowOwnerPID }) == Some(pid) {
            if let Some(id) = num(unsafe { kCGWindowNumber }) {
                ids.push(id as u32);
            }
        }
    }
    ids
}

fn cg_capture(id: u32) -> Result<RgbaImage> {
    use core_graphics::{
        geometry::CG_ZERO_RECT,
        window::{create_image, kCGWindowImageBoundsIgnoreFraming, kCGWindowListOptionIncludingWindow},
    };
    let img = create_image(
        CG_ZERO_RECT,
        kCGWindowListOptionIncludingWindow,
        id,
        kCGWindowImageBoundsIgnoreFraming,
    )
    .context("CGWindowListCreateImage returned NULL")?;
    let (w, h, bpr) = (img.width() as u32, img.height() as u32, img.bytes_per_row());
    let data = img.data();
    let bytes = data.bytes();
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = y as usize * bpr + x as usize * 4;
            // BGRA, premultiplied; window is opaque.
            out.put_pixel(x, y, image::Rgba([bytes[i + 2], bytes[i + 1], bytes[i], bytes[i + 3]]));
        }
    }
    Ok(out)
}

fn window() -> Result<()> {
    std::fs::create_dir_all("out")?;
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Light, None, cx);
        let (handle, _) = gpui_kit::open_window(options(true), cx, |window, cx| {
            cx.new(|cx| Fixture::new(window, cx))
        })
        .expect("open window");
        cx.activate(true);
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let res = cx.update(|cx| {
                handle.update(cx, |_, window, _| {
                    println!("window scale factor: {}", window.scale_factor());
                    window.render_to_image()
                })
            });
            match res {
                Ok(Ok(img)) => {
                    println!("render_to_image: {}x{}", img.width(), img.height());
                    img.save("out/window-render_to_image.png").ok();
                }
                Ok(Err(e)) => println!("render_to_image failed: {e:#}"),
                Err(e) => println!("window update failed: {e:#}"),
            }
            let ids = our_window_ids();
            println!("our CG window ids: {ids:?}");
            if let Some(&id) = ids.first() {
                match cg_capture(id) {
                    Ok(img) => {
                        println!("CGWindowListCreateImage: {}x{}", img.width(), img.height());
                        img.save("out/window-cg.png").ok();
                    }
                    Err(e) => println!("CGWindowListCreateImage failed: {e:#}"),
                }
                let st = std::process::Command::new("screencapture")
                    .args(["-x", "-o", "-l", &id.to_string(), "out/window-screencapture.png"])
                    .status();
                println!("screencapture -l {id}: {st:?}");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("headless") | None => headless(),
        Some("window") => window(),
        Some("thread") => std::thread::spawn(|| -> Result<()> {
            let mut cx = headless_context();
            let img = shot(&mut cx, ThemeMode::Light)?;
            let want = image::open("golden/fixture-light.png")?.to_rgba8();
            println!("non-main thread: {}", diff(&want, &img));
            Ok(())
        })
        .join()
        .expect("thread panicked"),
        Some("diff") if args.len() == 4 => diff_cmd(&args[2], &args[3]),
        _ => bail!("usage: s07-screenshot [headless|window|diff a.png b.png]"),
    }
}
