# S-07 (Spike): screenshot test capture method (C-11)

Issue: #8. Throwaway code. Not part of the app workspace.

## Result

**Decision (C-11): render offscreen through gpui. Use
`HeadlessAppContext` with the real macOS text system (CoreText) and the
Metal headless renderer, then `capture_screenshot(window)` → `RgbaImage`.
Do not capture a real window with CoreGraphics or `screencapture`.**

- It is real Metal rendering with real fonts and the real gpui-component
  views (Editor with tree-sitter highlight, `TextView` Markdown).
- No window server, no visible window, no Screen Recording (TCC)
  permission, no `.app` bundle.
- Fixed scale factor 2.0 (the test window default), so the images do not
  depend on the display of the machine.
- Deterministic: the same image, byte for byte, in the same process and
  in 3 separate processes (0 pixels differ).
- Fast: about 0.3 s to make the context and renderer, then 40–150 ms for
  each image (900×560 pt → 1800×1120 px).
- The image is the same as what a real window shows: a capture of a real
  `NSWindow` (`Window::render_to_image`) differs from the headless image
  only at the fold chevron (62 of 2,016,000 pixels, hover state).

Tested on macOS 26.7.3, Apple M2 Pro, Rust 1.100.1, gpui-kit /
gpui-component / gpui-base 0.12.0 (gpui-pre 0.3.15).

## The API (gpui-pre 0.3.15, feature `test-support`)

```rust
let mut cx = HeadlessAppContext::with_platform(
    gpui_kit::platform::current_platform(true).text_system(), // CoreText
    Arc::new(gpui_kit::assets::Assets),
    gpui_kit::platform::current_headless_renderer,          // MetalHeadlessRenderer
);
cx.update(gpui_kit::init);
cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
let (handle, _) = cx.update(|cx| gpui_kit::open_window(opts /* show: false */, cx, build))?;
cx.run_until_parked();
cx.advance_clock(Duration::from_secs(1)); // fire debounced highlight work
cx.run_until_parked();
cx.update_window(handle, |_, w, cx| w.render_frame(cx))?; // gpui_kit::test::TestWindowExt
let img: RgbaImage = cx.capture_screenshot(handle)?;
```

Enable `test-support` on `gpui-kit`, `gpui-component` and `gpui-base`
(dev-dependencies only in the app). gpui-kit's own
`tests/rendering.rs` uses the same pattern, so it is a supported path.

## What we tried

| Method | Result |
| --- | --- |
| A. `HeadlessAppContext` + `MetalHeadlessRenderer` (`capture_screenshot`) | **Works.** See above. Chosen. |
| B. Real window, `Window::render_to_image()` (Metal, into an own texture) | Works; same pixels as A. Needs a window server and a GUI session; no benefit over A. Kept as a cross-check only. |
| C. Real window, `CGWindowListCreateImage` (core-graphics 0.24) | **Fails**: returns NULL without Screen Recording permission. Also deprecated (obsoleted in the macOS 15 SDK; Apple says use ScreenCaptureKit). |
| D. Real window, `screencapture -x -o -l <windowid>` | **Fails silently**: exit 0, but the image is blank (wallpaper only) without Screen Recording permission. |
| E. ScreenCaptureKit | Not tried: same TCC permission as C and D, and we cannot grant it on a GitHub-hosted runner without hacks (writing `TCC.db`). |
| F. gpui `TestAppContext` / `VisualTestContext` alone | No pixels: the test platform has no renderer unless one is given (as in A). |

## Things to know

- **Main thread.** `current_platform(true)` panics with "Mac platform not
  created on main thread" on a worker thread. So the screenshot tests must
  be a `[[test]]` target with `harness = false` and a `fn main()` (as
  gpui-kit does), not normal `#[test]` functions. Run them in one process,
  one after another.
- **Fake clock.** The test dispatcher does not move time. Without
  `advance_clock`, debounced work (the injected Markdown inline highlight)
  does not run and the image has fewer colors than a real window. Always
  `run_until_parked` + `advance_clock` + `render_frame` before capture.
- **Sandbox.** Inside a macOS Seatbelt sandbox (for example Claude Code's
  sandbox) the renderer fails with "accessing a compatible Metal device".
  Run outside it. A normal shell and CI are not affected.
- **Fonts.** The text system is the system CoreText, with system fonts.
  A new macOS version can change glyphs. Pin the runner image
  (`macos-15`, not `macos-latest`) and bundle the app fonts when we have
  them, so goldens change only when we change them.

## Image compare

Rule used here (`src/main.rs`, `diff`): a pixel differs when one RGBA
channel moves more than 24 (of 255). An image fails when more than 0.1 %
of pixels differ, or when the size differs. On fail, write
`out/<name>.diff.png` (golden faded to gray, differing pixels magenta).

- Locally and on a runner with the same macOS version the output is exact
  (0 pixels differ). A different macOS version (15 vs 26) gave a max
  channel delta of 1, so the tolerance has a large margin.
- It detects real changes: missing inline highlight was 0.41 % of pixels
  (8,390 over the threshold) → FAIL.
- We do not need a perceptual library (SSIM, `dssim`) now. If CI shows
  antialiasing noise above 0.1 %, first try a small blur or a 1 px
  neighbor match, then a perceptual metric.
- `SPRIG_UPDATE_GOLDEN=1` writes new goldens. A person reviews the PNGs in
  the PR. A missing golden is written on first run (the app should fail
  instead, so a new test needs an explicit update).

## CI check (GitHub Actions)

`ci-check.yml` ran on a throwaway branch (`spike/s07-ci-check`, run
47253301458) on two GitHub-hosted arm64 runners: `macos-15` (macOS 15.8.2)
and `macos-latest` (macOS 26.7.2). Both jobs passed.

1. **Metal headless renderer works** on both runners (VMs with a
   paravirtual GPU). No setup, no permissions.
2. **Run-to-run stable:** same image in the same process and in a second
   process on the same runner (0 pixels differ).
3. **Goldens from the dev Mac (macOS 26.7.3) pass on both runners:**
   - `macos-latest` (26.7.2): byte-exact (0 pixels differ).
   - `macos-15`: 125 (light) and 105 (dark) of 2,016,000 pixels differ,
     max channel delta 1, far under the tolerance.
4. Time: about 0.1–0.7 s to make the context, 0.4–0.9 s for each image on
   the runner (first image up to 3.9 s, cold start). Build about 8 min
   without a cache.

So goldens can be made on a dev Mac and checked in CI. Still pin the
runner image: a different macOS major version gives small changes.

## Run

```sh
cargo build --release
./target/release/s07-screenshot headless   # compare with golden/
SPRIG_UPDATE_GOLDEN=1 ./target/release/s07-screenshot headless
./target/release/s07-screenshot window     # methods B, C, D on a real window
./target/release/s07-screenshot thread     # shows the main-thread limit
./target/release/s07-screenshot diff a.png b.png
```

## Files

- `src/main.rs`: fixture view (Editor + `TextView` Markdown), headless
  capture, real-window capture, image diff.
- `fixtures/sample.md`: front matter, heading, inline styles, alert, lists,
  code fence, table.
- `golden/`: light and dark goldens from the dev Mac above.
- `ci-check.yml`: the workflow used for the CI check.
