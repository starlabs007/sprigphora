//! The "Idle" notice of the status bar (P-8, TDD §11.3, C-12).
//!
//! The editor cursor stops blinking after [`CURSOR_BLINK_IDLE_TIMEOUT`]
//! with no input, so that an idle app draws no frames. The blink state is
//! private in gpui-base (`BlinkCursor` is `pub(crate)`), so the app keeps a
//! copy of it here: [`EditorIdle`] starts its time again on the same events
//! that start the blink again (a keystroke, a click, an edit or a cursor
//! move in the editor, the editor focus, a window activation), and it
//! uses the idle timeout of the blink policy itself.

use std::time::Duration;

use gpui::{App, Context, Task};
use gpui_component::{ActiveTheme as _, input::CursorBlink};

/// Stop the cursor blink after this time without input (C-12, P-8). The
/// blink is the only timer in `Input` that redraws while the app is idle.
pub const CURSOR_BLINK_IDLE_TIMEOUT: Duration = Duration::from_secs(5);

/// The blink policy of the app: the default blink, which stops after
/// [`CURSOR_BLINK_IDLE_TIMEOUT`].
pub fn cursor_blink() -> CursorBlink {
    CursorBlink::default().with_idle_timeout(CURSOR_BLINK_IDLE_TIMEOUT)
}

/// The time after which the blink stops, from the policy in the theme (the
/// value that gpui-base uses). `None`: the cursor does not blink, or it
/// never stops.
fn idle_timeout(cx: &App) -> Option<Duration> {
    cx.theme().cursor_blink.idle_timeout()
}

/// Whether the blink of one editor has stopped. One timer, which runs
/// once: when the editor is idle, nothing runs (P-8).
///
/// As `BlinkCursor` in gpui-base: [`start`](Self::start) (the editor
/// focus, a window activation) arms it, [`stop`](Self::stop) (blur)
/// disarms it, and [`pause`](Self::pause) (a key, a click, an edit, a
/// cursor move) starts the time again only while it is armed. So no timer
/// runs for an editor without the focus.
#[derive(Default)]
pub struct EditorIdle {
    idle: bool,
    /// The editor has the focus: gpui-base runs its blink.
    armed: bool,
    timer: Option<Task<()>>,
}

impl EditorIdle {
    /// The time with no input is over: the blink has stopped.
    pub fn is_idle(&self) -> bool {
        self.idle
    }

    /// The editor got the focus, or its window became active: gpui-base
    /// starts the blink. Start the time.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.armed = true;
        self.restart(cx);
    }

    /// Input that starts the blink again: start the time again. Nothing
    /// while the editor has no focus, as gpui-base does not blink then.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if self.armed {
            self.restart(cx);
        }
    }

    /// The editor lost the focus: gpui-base stops the blink, so stop the
    /// timer too. The next focus starts both again.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.armed = false;
        self.timer = None;
        self.set_idle(false, cx);
    }

    /// Whether a timer is waiting (for tests: P-8).
    pub fn timer_pending(&self) -> bool {
        self.timer.is_some()
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.set_idle(false, cx);
        self.timer = idle_timeout(cx).map(|timeout| {
            let timer = cx.background_executor().timer(timeout);
            cx.spawn(async move |this, cx| {
                timer.await;
                _ = this.update(cx, |this, cx| {
                    this.timer = None;
                    this.set_idle(true, cx);
                });
            })
        });
    }

    fn set_idle(&mut self, idle: bool, cx: &mut Context<Self>) {
        if self.idle != idle {
            self.idle = idle;
            cx.notify();
        }
    }
}
