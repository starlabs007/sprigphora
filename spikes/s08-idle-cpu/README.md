# Spike S-08: idle CPU of gpui + `Input` (issue #9)

Question (PRD P-8, TDD §11.3): is idle CPU near 0% with the gpui-component
code editor open? Does gpui draw frames when nothing changes? What wakes
the app?

Answer: gpui draws no frames when nothing changes (macOS 14+). The only
wake source in an idle editor is the cursor blink timer. With the
gpui-component default (blink every 500 ms, no stop) the app draws about
2 frames per second and uses about 1.3–1.7% CPU, also when the window is
not active. A public setting stops it: `Theme::cursor_blink` with an idle
timeout. Then idle CPU is 0.01% and there are no frames.

## Setup

- Mac: Apple silicon (arm64), macOS 26.7.3. Release build.
- gpui-kit, gpui-component, gpui-base `=0.12.0` (gpui-pre 0.3.15), lock
  file copied from S-01.
- One window, 1000 x 900 pt, dark theme. `EditorState` + `Editor`,
  language `markdown` (gpui-component tree-sitter highlighter), line
  numbers on, soft wrap on, 1 MiB of Markdown (S-01 `all-tokens.md`
  repeated, 1,048,800 bytes). No file watcher, no preview.

## Method

The app measures itself (`src/main.rs`):

- CPU: `getrusage(RUSAGE_SELF)` (user + system, all threads) at the start
  and end of a 60 s window, after a 10 s warmup. CPU % = CPU time / wall
  time.
- Frames: a `canvas` in the root view adds 1 to a counter in prepaint, so
  it counts painted frames.
- Editor notifies: `cx.observe(&editor)` counts `cx.notify()` calls of the
  `EditorState` (each blink toggle is one).
- Window activation: `observe_window_activation`. Each result line shows
  the activation state and the number of activation changes, so a run
  with a stray click is easy to see (and was done again).
- The sampler is a plain std thread (or, in `suite`, gpui timers only at
  phase limits), so it does not wake the UI thread during a measurement.
- Cross-check: `run.sh` samples the process with
  `top -l 2 -s 30 -stats pid,cpu,idlew,power` (no sudo).

`suite` runs all cases in one process, so one window activation is
enough: it changes the blink policy (`Theme::update`), the backdrop
(`set_background_appearance`), focus (`window.blur`), and hides
(`cx.hide`) and minimizes the window by itself.

Note: macOS does not let a process started from a shell take focus. Some
runs became active by themselves, some did not. Each result says if the
window was active.

## Results

Each row is a 60 s window. "Blink" is `Theme::cursor_blink`:
`default` = 500 ms, never stops; `idle:5` = stops 5 s after the last
focus, edit or cursor move; `steady` = no timer.

| Case | Blink | CPU % | Frames/s | Notifies/s | Source |
| --- | --- | --- | --- | --- | --- |
| Active, editor focused | default | 1.26 / 1.38 / 1.72 | 1.92 | 1.90 | suite2, suite1, bare |
| Active, editor focused | idle:5 | 0.007 / 0.006 / 0.02 | 0 | 0 | suite2, suite1, bare |
| Active, editor focused | steady | 0.008 / 0.01 | 0 | 0 | suite2, bare |
| Active, focused, blurred backdrop (R-7) | default | 1.34 | 1.92 | 1.92 | suite2 |
| Active, editor not focused | default | 0.010 | 0 | 0 | suite2 |
| Not active, window visible (blurred backdrop) | default | 1.36 | 1.90 | 1.90 | suite1 |
| Not active, window covered by other windows | default | 0.058 | 0 | 1.89 | suite1 |
| Not active, window covered | idle:5 | 0.005 | 0 | 0 | suite1 |
| App hidden (Cmd-H) | default | 0.070 | 0 | 1.90 | suite1 |
| Window minimized | default | 0.060 | 0 | 1.90 | suite1 |
| Empty window (no editor), baseline | – | 0.02 | 0 | – | bare |

`top` cross-check (last 30 s of the bare runs; CPU %, idle wakeups/s,
energy impact):

| Run | CPU % | Idle wakeups | Power |
| --- | --- | --- | --- |
| Focused, blink default | 1.4 | 21 | 1.4 |
| Focused, blink idle:5 | 0.0 | 2 | 0.0 |
| Focused, blink steady | 0.0 | 2 | 0.0 |
| Empty window | 0.0 | 2 | 0.0 |

Raw logs are in `target/s08-logs/` of the build (not committed).

## What wakes the app

1. **Cursor blink** (gpui-base `input/base/blink_cursor.rs`). Each toggle
   calls `cx.notify()` on the `EditorState`, which marks the window dirty,
   so gpui draws a full frame: layout, highlight of the visible lines,
   paint. That is about 2 frames/s and 1.3–1.7% CPU with a 1 MiB file.
   - The timer does not stop when the window becomes inactive. The input
     only hides the caret (`show_cursor` checks `is_window_active`), but
     the toggles still repaint, so an inactive, visible window still draws
     2 frames/s that show no change. This is against P-8.
   - When the window is covered, hidden or minimized, gpui stops the frame
     source, so the toggles cost only the timer and a notify
     (0.06–0.07% CPU).
   - Blur of the editor (focus elsewhere) stops the timer: 0.01%.
2. **Frames.** gpui draws only on demand. On macOS 14+ the window has a
   `CADisplayLink` that pauses after a tick with no present and no request
   (gpui-pre-apple `DisplayLinkFrames`). With the blink off: 0 frames in
   60 s, same CPU as an empty window.
3. **File watcher, other timers.** None in this spike. The empty-window
   baseline and the steady-blink runs show no other wake source in gpui or
   gpui-component (the 2 idle wakeups/s in `top` are the same for an empty
   window).

## Blink control through public API

`gpui_component::Theme::cursor_blink: CursorBlink` (re-exported as
`gpui_component::input::CursorBlink`), set with `Theme::update`:

- `CursorBlink::steady()`: no timer.
- `CursorBlink::blinking(interval)`: change the rate.
- `.with_idle_timeout(d)`: blink, then stop with the caret visible `d`
  after the last focus, edit or cursor move. Any key or move starts it
  again.

A change applies at once to all inputs (the blink entity observes the
theme global). The policy survives `Theme::change` (light/dark switch).

## Blurred backdrop (R-7)

The blurred backdrop adds no idle CPU in our process (1.34% vs 1.26%, both
with blink on; 0 frames when idle). GPU and WindowServer cost of the blur
were not measured (needs Instruments/sudo); with no frames from us, the
system only composites a static layer.

## Not tested: macOS 13

Update (#60): the minimum is now macOS 14, so this check is not
necessary. The note below is kept for history.

On macOS 13 (the PRD minimum at the time) gpui uses a shared
`CVDisplayLink` instead of `CADisplayLink`. It stops only when the window is covered, so a visible
idle window still gets one callback per display refresh; gpui skips the
frame because nothing is dirty. CPU will be low but idle wakeups are not
near 0. This Mac runs macOS 26, so this needs a check on a macOS 13
machine (M1 test list, TDD §11.5).

## Decision (TDD §14 C-12)

Set `Theme::cursor_blink` to
`CursorBlink::default().with_idle_timeout(5 s)` at start-up (macOS-like
blink while the user works, then steady). If users ask, an
`editor.cursor_blink` setting (`false` = `steady()`) is one line. No fork,
no patch. With this, all idle cases are 0.005–0.02% CPU and 0 frames/s,
which meets P-8. Our own code must follow the same rule: no repeating
timers; the file watcher is event-driven (FSEvents), animations stop when
done.

## Run

```bash
cargo build --release
# Wrap target/release/s08-idle-cpu in a minimal .app (Contents/MacOS +
# Info.plist with CFBundleExecutable, CFBundleIdentifier), then:
S08Idle.app/Contents/MacOS/s08-idle-cpu suite                # all cases, ~12 min
S08Idle.app/Contents/MacOS/s08-idle-cpu suite --active-only  # active cases, ~6 min
./run.sh S08Idle.app/Contents/MacOS/s08-idle-cpu focused --blink idle:5   # one case + top
```

In `suite`, after the "hidden" case the app waits 60 s: bring its window
back without activating it (we used a background window tool; the window
came back behind the front app, so that case measured a covered window).
