//! Spike S-08 (issue #9): idle CPU of gpui + the gpui-component code editor.
//!
//! Usage:
//!   s08-idle-cpu [CASE] [--blink POLICY] [--blur] [--empty]
//!                [--click] [--warmup SECS] [--secs SECS] [--mb MB]
//!
//! CASE:
//!   focused     editor focused, app active (default)
//!   unfocused   editor not focused, app active
//!   background  editor focused, app not active (another app is in front)
//!   minimized   editor focused, window minimized after start
//!   hidden      editor focused, app hidden (Cmd-H) after start
//!
//! POLICY (gpui-component `Theme::cursor_blink`):
//!   default     500 ms blink, no idle timeout (gpui-component default)
//!   steady      no blink, no timer
//!   idle:N      500 ms blink, stops after N seconds without activity
//!
//! --click: macOS does not let a process started from a shell take focus,
//! so the app waits until a click makes it active (for `background`: active,
//! then inactive again) before minimize/hide and before the warmup starts.
//!
//! The app measures itself: after the warmup it reads process CPU time
//! (`getrusage(RUSAGE_SELF)`, all threads) and its frame counters every 10 s
//! on a plain std thread (no gpui timer, so the sampler does not wake the
//! UI thread), prints one line per interval and a summary, then exits.

use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::{Duration, Instant},
};

use gpui_component::{
    ActiveTheme as _, Theme, ThemeMode,
    input::{CursorBlink, Editor, EditorState},
};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    canvas, div, px, size,
};

/// Frames painted (a canvas in the root view runs prepaint once per frame).
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// Root view renders.
static RENDERS: AtomicU64 = AtomicU64::new(0);
/// `cx.notify()` calls of the editor state (blink toggles and others).
static NOTIFIES: AtomicU64 = AtomicU64::new(0);
/// Last known window activation.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Window activation changes (to spot a user click during a suite phase).
static ACTIVATIONS: AtomicU64 = AtomicU64::new(0);
/// Translucent root background (for the blurred backdrop phase).
static TRANSLUCENT: AtomicBool = AtomicBool::new(false);

const FIXTURE: &str = include_str!("../fixtures/unit.md");

#[derive(Clone, Copy, PartialEq, Debug)]
enum Case {
    Focused,
    Unfocused,
    Background,
    Minimized,
    Hidden,
}

struct Opts {
    case: Case,
    blink: CursorBlink,
    blink_name: String,
    blur: bool,
    empty: bool,
    click: bool,
    suite: bool,
    active_only: bool,
    warmup: u64,
    secs: u64,
    mb: f64,
}

fn parse() -> Opts {
    let mut o = Opts {
        case: Case::Focused,
        blink: CursorBlink::default(),
        blink_name: "default".into(),
        blur: false,
        empty: false,
        click: false,
        suite: false,
        active_only: false,
        warmup: 10,
        secs: 60,
        mb: 1.0,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "focused" => o.case = Case::Focused,
            "unfocused" => o.case = Case::Unfocused,
            "background" => o.case = Case::Background,
            "minimized" => o.case = Case::Minimized,
            "hidden" => o.case = Case::Hidden,
            "--blur" => o.blur = true,
            "--empty" => o.empty = true,
            "--click" => o.click = true,
            "suite" => o.suite = true,
            "--active-only" => o.active_only = true,
            "--warmup" => o.warmup = args.next().unwrap().parse().unwrap(),
            "--secs" => o.secs = args.next().unwrap().parse().unwrap(),
            "--mb" => o.mb = args.next().unwrap().parse().unwrap(),
            "--blink" => {
                let p = args.next().unwrap();
                o.blink = match p.as_str() {
                    "default" => CursorBlink::default(),
                    "steady" => CursorBlink::steady(),
                    s if s.starts_with("idle:") => CursorBlink::default()
                        .with_idle_timeout(Duration::from_secs_f64(s[5..].parse().unwrap())),
                    other => panic!("unknown blink policy {other}"),
                };
                o.blink_name = p;
            }
            other => panic!("unknown argument {other}"),
        }
    }
    o
}

/// Process CPU time (user + system, all threads).
fn cpu_time() -> Duration {
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

/// Build about `mb` MiB of Markdown from the fixture.
fn source(mb: f64) -> String {
    let target = (mb * 1024. * 1024.) as usize;
    let mut s = String::with_capacity(target + FIXTURE.len());
    while s.len() < target {
        s.push_str(FIXTURE);
    }
    s
}

fn sampler(o: &Opts) {
    let label = format!(
        "case={:?} blink={} blur={} empty={} mb={}",
        o.case, o.blink_name, o.blur, o.empty, o.mb
    );
    let (warmup, secs, click, case) = (o.warmup, o.secs, o.click, o.case);
    std::thread::spawn(move || {
        if click {
            while !ACTIVE.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
            eprintln!("active");
            if case == Case::Background {
                while ACTIVE.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                eprintln!("inactive");
            }
        }
        std::thread::sleep(Duration::from_secs(warmup));
        let snap = || {
            (
                Instant::now(),
                cpu_time(),
                FRAMES.load(Relaxed),
                RENDERS.load(Relaxed),
                NOTIFIES.load(Relaxed),
            )
        };
        let start = snap();
        let mut prev = start;
        let step = 10.min(secs);
        let mut done = 0;
        while done < secs {
            std::thread::sleep(Duration::from_secs(step));
            done += step;
            let now = snap();
            let wall = (now.0 - prev.0).as_secs_f64();
            eprintln!(
                "  t={:>3}s cpu={:>5.2}% frames/s={:>6.2} renders/s={:>6.2} notifies/s={:>6.2} active={}",
                done,
                (now.1 - prev.1).as_secs_f64() / wall * 100.,
                (now.2 - prev.2) as f64 / wall,
                (now.3 - prev.3) as f64 / wall,
                (now.4 - prev.4) as f64 / wall,
                ACTIVE.load(Relaxed),
            );
            prev = now;
        }
        let end = snap();
        let wall = (end.0 - start.0).as_secs_f64();
        println!(
            "RESULT {label} secs={:.0} cpu%={:.2} cpu_ms={:.0} frames/s={:.2} renders/s={:.2} notifies/s={:.2} active={}",
            wall,
            (end.1 - start.1).as_secs_f64() / wall * 100.,
            (end.1 - start.1).as_secs_f64() * 1000.,
            (end.2 - start.2) as f64 / wall,
            (end.3 - start.3) as f64 / wall,
            (end.4 - start.4) as f64 / wall,
            ACTIVE.load(Relaxed),
        );
        std::process::exit(0);
    });
}

struct Spike {
    editor: Option<Entity<EditorState>>,
    _subs: Vec<Subscription>,
}

impl Spike {
    fn new(o: &Opts, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subs = vec![cx.observe_window_activation(window, |_, window, _| {
            ACTIVE.store(window.is_window_active(), Relaxed);
            ACTIVATIONS.fetch_add(1, Relaxed);
        })];
        let editor = (!o.empty).then(|| {
            let text = source(o.mb);
            eprintln!("text: {} bytes", text.len());
            let editor = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("markdown")
                    .line_number(true)
                    .soft_wrap(true)
                    .default_value(text)
            });
            subs.push(cx.observe(&editor, |_, _, _| {
                NOTIFIES.fetch_add(1, Relaxed);
            }));
            if o.case != Case::Unfocused {
                editor.update(cx, |state, cx| state.focus(window, cx));
            }
            editor
        });
        Self {
            editor,
            _subs: subs,
        }
    }
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        RENDERS.fetch_add(1, Relaxed);
        let frame_counter = canvas(
            |_, _, _| {
                FRAMES.fetch_add(1, Relaxed);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size(px(1.));
        let mut root = div()
            .size_full()
            .bg(if TRANSLUCENT.load(Relaxed) {
                cx.theme().background.opacity(0.7)
            } else {
                cx.theme().background
            })
            .child(frame_counter);
        if let Some(editor) = &self.editor {
            root = root.child(Editor::new(editor).h_full());
        }
        root
    }
}

fn main() {
    let o = parse();
    eprintln!(
        "pid {} case={:?} blink={} blur={} empty={}",
        std::process::id(),
        o.case,
        o.blink_name,
        o.blur,
        o.empty
    );
    TRANSLUCENT.store(o.blur, Relaxed);
    if !o.suite {
        sampler(&o);
    }
    let suite_mode = o.suite;
    let active_only = o.active_only;
    let (warmup, secs) = (o.warmup, o.secs);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let blink = o.blink;
        Theme::update(cx, |theme| theme.cursor_blink = blink);
        let bounds = Bounds::centered(None, size(px(1000.), px(900.)), cx);
        let case = o.case;
        let click = o.click;
        let (window, root) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: if o.blur {
                    WindowBackgroundAppearance::Blurred
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Spike::new(&o, window, cx)),
        )
        .expect("open window");
        cx.activate(true);
        if suite_mode {
            cx.spawn(async move |cx| suite(window, root, warmup, secs, active_only, cx).await)
                .detach();
            return;
        }
        // Minimize or hide after the first frames are on screen.
        cx.spawn(async move |cx| {
            if click {
                while !ACTIVE.load(Relaxed) {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                }
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
            match case {
                Case::Minimized => {
                    _ = window.update(cx, |_, window, _| window.minimize_window());
                }
                Case::Hidden => {
                    _ = cx.update(|cx| cx.hide());
                }
                _ => {}
            }
        })
        .detach();
    });
}

type Snap = (Instant, Duration, u64, u64, u64, u64);

fn snap() -> Snap {
    (
        Instant::now(),
        cpu_time(),
        FRAMES.load(Relaxed),
        RENDERS.load(Relaxed),
        NOTIFIES.load(Relaxed),
        ACTIVATIONS.load(Relaxed),
    )
}

fn report(label: &str, a: Snap, b: Snap) {
    let wall = (b.0 - a.0).as_secs_f64();
    println!(
        "RESULT {label:<44} secs={:.0} cpu%={:.3} cpu_ms={:.0} frames/s={:.2} notifies/s={:.2} active={} activation_changes={}",
        wall,
        (b.1 - a.1).as_secs_f64() / wall * 100.,
        (b.1 - a.1).as_secs_f64() * 1000.,
        (b.2 - a.2) as f64 / wall,
        (b.4 - a.4) as f64 / wall,
        ACTIVE.load(Relaxed),
        b.5 - a.5,
    );
}

/// All cases in one process, so one click (activation) is enough.
/// Phase changes run on gpui timers, which wake the UI thread only at
/// phase boundaries.
async fn suite(
    window: gpui_kit::AnyWindowHandle,
    root: Entity<Spike>,
    warmup: u64,
    secs: u64,
    active_only: bool,
    cx: &mut gpui_kit::AsyncApp,
) {
    let executor = cx.background_executor().clone();
    let sleep = |s: u64| executor.timer(Duration::from_secs(s));
    eprintln!("suite: click the window to make the app active");
    while !ACTIVE.load(Relaxed) {
        cx.background_executor().timer(Duration::from_millis(200)).await;
    }
    let set_blink = |b: CursorBlink, cx: &mut gpui_kit::AsyncApp| {
        _ = cx.update(|cx| Theme::update(cx, |t| t.cursor_blink = b));
    };
    let editor = root.read_with(cx, |r, _| r.editor.clone());
    let focus = |cx: &mut gpui_kit::AsyncApp| {
        if let Some(e) = &editor {
            let e = e.clone();
            _ = window.update(cx, |_, window, cx| e.update(cx, |s, cx| s.focus(window, cx)));
        }
    };
    macro_rules! measure {
        ($label:expr) => {{
            sleep(warmup).await;
            let a = snap();
            sleep(secs).await;
            report($label, a, snap());
        }};
    }

    focus(cx);
    measure!("active focused blink=default");

    set_blink(CursorBlink::default().with_idle_timeout(Duration::from_secs(5)), cx);
    measure!("active focused blink=idle:5");

    set_blink(CursorBlink::steady(), cx);
    measure!("active focused blink=steady");

    set_blink(CursorBlink::default(), cx);
    TRANSLUCENT.store(true, Relaxed);
    _ = window.update(cx, |_, window, _| {
        window.set_background_appearance(WindowBackgroundAppearance::Blurred);
        window.refresh();
    });
    focus(cx);
    measure!("active focused blink=default blur");
    TRANSLUCENT.store(false, Relaxed);
    _ = window.update(cx, |_, window, _| {
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        window.refresh();
    });

    _ = window.update(cx, |_, window, cx| window.blur(cx));
    measure!("active unfocused blink=default");
    if active_only {
        std::process::exit(0);
    }

    focus(cx);
    _ = cx.update(|cx| cx.hide());
    measure!("hidden focused blink=default");

    eprintln!("suite: UNHIDE the window now without activating it (60 s)");
    sleep(60).await;
    measure!("background focused blink=default");

    set_blink(CursorBlink::default().with_idle_timeout(Duration::from_secs(5)), cx);
    measure!("background focused blink=idle:5");
    set_blink(CursorBlink::default(), cx);

    _ = window.update(cx, |_, window, _| window.minimize_window());
    measure!("minimized focused blink=default");

    std::process::exit(0);
}
