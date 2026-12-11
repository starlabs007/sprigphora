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
pub struct EditorIdle {
    idle: bool,
    timer: Task<()>,
}

impl Default for EditorIdle {
    fn default() -> Self {
        Self {
            idle: false,
            timer: Task::ready(()),
        }
    }
}

impl EditorIdle {
    /// The time with no input is over: the blink has stopped.
    pub fn is_idle(&self) -> bool {
        self.idle
    }

    /// Input that starts the blink again: start the time again.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.set_idle(false, cx);
        let Some(timeout) = idle_timeout(cx) else {
            self.timer = Task::ready(());
            return;
        };
        let timer = cx.background_executor().timer(timeout);
        self.timer = cx.spawn(async move |this, cx| {
            timer.await;
            _ = this.update(cx, |this, cx| this.set_idle(true, cx));
        });
    }

    /// The editor lost the focus: gpui-base stops the blink, so stop the
    /// timer too. The next focus starts both again.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.timer = Task::ready(());
        self.set_idle(false, cx);
    }

    fn set_idle(&mut self, idle: bool, cx: &mut Context<Self>) {
        if self.idle != idle {
            self.idle = idle;
            cx.notify();
        }
    }
}
