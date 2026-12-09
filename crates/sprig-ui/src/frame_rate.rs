//! The frame rate counter of the status bar (P-4, P-8, #140, TDD §11.3).
//!
//! The counter does not ask for frames. gpui draws only on demand, so an
//! idle window keeps 0 frames/s. The status bar has a paint callback: gpui
//! draws all views that are not cached on each frame, so the callback runs
//! once for each frame that the window draws. A frame that gpui shows again
//! with no new draw (the display needs it, but nothing changed) has no new
//! content and is not counted.
//!
//! The frame time is the time from the start of the root view's render to
//! the paint of the status bar: the time to make the frame on the UI
//! thread. The time of the GPU and of the deferred draws (menus, tooltips)
//! is not in it.
//!
//! When drawing stops, one timer at [`FRAME_RATE_WINDOW`] after the last
//! frame draws the window one more time, so the counter shows 0. That frame
//! is not counted and starts no timer. While frames come, the same timer
//! waits again until it is [`FRAME_RATE_WINDOW`] after the last frame.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use gpui::{
    AnyView, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Stateful, Styled as _, Subscription, Task, Window, canvas, div,
    prelude::FluentBuilder as _,
};

use crate::strings;

/// The frames counted are the ones of this last time span.
pub const FRAME_RATE_WINDOW: Duration = Duration::from_secs(1);

/// The element id and debug selector of the [`counter`].
pub const FRAME_RATE_ID: &str = "frame-rate";

/// The frame rate of the last [`FRAME_RATE_WINDOW`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSummary {
    /// Frames drawn in the last [`FRAME_RATE_WINDOW`].
    pub frames: usize,
    /// The longest frame time of these frames, if there is a frame.
    pub slowest: Option<Duration>,
}

impl FrameSummary {
    /// The text of the status bar: "120 fps · 4.1 ms", or "0 fps".
    pub fn label(&self) -> String {
        strings::frame_rate(self.frames, self.slowest)
    }
}

/// The frames of the last [`FRAME_RATE_WINDOW`]: when each one was painted
/// and its frame time.
#[derive(Debug, Default)]
pub struct FrameStats {
    frames: VecDeque<(Instant, Duration)>,
}

impl FrameStats {
    /// Record a frame painted at `at` that took `time` to make. Frames
    /// older than [`FRAME_RATE_WINDOW`] go away.
    pub fn record(&mut self, at: Instant, time: Duration) {
        self.frames.push_back((at, time));
        self.prune(at);
    }

    /// The frames of the [`FRAME_RATE_WINDOW`] before `now`.
    pub fn summary(&self, now: Instant) -> FrameSummary {
        let mut frames = 0;
        let mut slowest = None;
        for (_, time) in self.frames.iter().filter(|(at, _)| in_window(*at, now)) {
            frames += 1;
            slowest = slowest.max(Some(*time));
        }
        FrameSummary { frames, slowest }
    }

    /// When the last frame was painted.
    pub fn last(&self) -> Option<Instant> {
        self.frames.back().map(|(at, _)| *at)
    }

    fn prune(&mut self, now: Instant) {
        while self
            .frames
            .front()
            .is_some_and(|(at, _)| !in_window(*at, now))
        {
            self.frames.pop_front();
        }
    }
}

/// Whether a frame painted at `at` is in the [`FRAME_RATE_WINDOW`] before
/// `now`. A frame exactly one window old is out, so the timer at that time
/// shows 0.
fn in_window(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < FRAME_RATE_WINDOW
}

/// The counter of one window. The window has one only while the counter
/// shows; turned off, it goes away with its timer.
///
/// The window observes it: [`FrameRate`] notifies only when its timer ends,
/// to draw the window one more time.
#[derive(Default)]
pub struct FrameRate {
    stats: FrameStats,
    /// When the render of the current frame started.
    frame_start: Option<Instant>,
    /// The timer that shows 0 when drawing stops.
    zero_timer: Option<Task<()>>,
    /// The next frame is the one of the timer: not counted, and it starts
    /// no timer (P-8).
    zero_frame: bool,
    /// All frames counted, for tests.
    counted: u64,
}

impl FrameRate {
    /// The render of a frame starts: call this at the start of the render
    /// of the window's top view.
    pub fn start_frame(this: &Entity<Self>, cx: &mut App) {
        let now = cx.background_executor().now();
        this.update(cx, |this, _| this.frame_started(now));
    }

    /// The render of a frame starts (the root view's render).
    fn frame_started(&mut self, now: Instant) {
        self.frame_start = Some(now);
    }

    /// The status bar of a frame is painted.
    pub fn frame_painted(&mut self, now: Instant, cx: &mut Context<Self>) {
        let start = self.frame_start.take();
        if std::mem::take(&mut self.zero_frame) {
            return;
        }
        let time = start.map_or(Duration::ZERO, |start| now.saturating_duration_since(start));
        self.stats.record(now, time);
        self.counted += 1;
        if self.zero_timer.is_none() {
            self.zero_timer = Some(self.start_zero_timer(cx));
        }
    }

    /// The frame rate of the last [`FRAME_RATE_WINDOW`] before `now`.
    pub fn summary(&self, now: Instant) -> FrameSummary {
        self.stats.summary(now)
    }

    /// All frames that this counter counted.
    pub fn frames_counted(&self) -> u64 {
        self.counted
    }

    /// Whether the timer that shows 0 waits.
    pub fn zero_timer_pending(&self) -> bool {
        self.zero_timer.is_some()
    }

    /// Wait until [`FRAME_RATE_WINDOW`] after the last frame, then draw the
    /// window one more time. One timer: a new frame meanwhile makes it wait
    /// again, it does not start a second one.
    fn start_zero_timer(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let now = cx.background_executor().now();
                let Ok(due) = this.read_with(cx, |this, _| {
                    this.stats.last().map(|last| last + FRAME_RATE_WINDOW)
                }) else {
                    return;
                };
                match due {
                    Some(due) if due > now => {
                        cx.background_executor().timer(due - now).await;
                    }
                    _ => break,
                }
            }
            this.update(cx, |this, cx| {
                this.zero_timer = None;
                this.zero_frame = true;
                cx.notify();
            })
            .ok();
        })
    }
}

/// The counter of a status bar: the frames of the last
/// [`FRAME_RATE_WINDOW`], up to the frame before this one. Its paint
/// callback counts each frame that the window draws.
pub fn counter(frame_rate: &Entity<FrameRate>, cx: &App) -> Stateful<gpui::Div> {
    let now = cx.background_executor().now();
    let label = frame_rate.read(cx).summary(now).label();
    let frame_rate = frame_rate.clone();
    div()
        .id(FRAME_RATE_ID)
        .debug_selector(|| FRAME_RATE_ID.into())
        .relative()
        .child(label)
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, _, cx| {
                    let now = cx.background_executor().now();
                    frame_rate.update(cx, |frame_rate, cx| frame_rate.frame_painted(now, cx));
                },
            )
            .absolute()
            .size_0(),
        )
}

/// A view that draws `content` with a [`counter`] under it, as the
/// workspace window does. Only for the timing examples (`diff_timing`,
/// `gutter_timing`), which draw one view with no status bar: they measure
/// a frame with the counter off and on.
pub struct WithFrameRate {
    content: AnyView,
    /// The counter and the observer that draws the view when its timer
    /// ends, as in the workspace window.
    frame_rate: Option<(Entity<FrameRate>, Subscription)>,
}

impl WithFrameRate {
    /// `content`, with the counter off.
    pub fn new(content: impl Into<AnyView>) -> Self {
        Self {
            content: content.into(),
            frame_rate: None,
        }
    }

    /// Show the counter or not. A counter that shows again starts with no
    /// frames.
    pub fn set_counter(&mut self, on: bool, cx: &mut Context<Self>) {
        self.frame_rate = on.then(|| {
            let frame_rate = cx.new(|_| FrameRate::default());
            let observer = cx.observe(&frame_rate, |_, _, cx| cx.notify());
            (frame_rate, observer)
        });
        cx.notify();
    }

    /// The counter while it shows.
    pub fn frame_rate(&self) -> Option<&Entity<FrameRate>> {
        self.frame_rate.as_ref().map(|(frame_rate, _)| frame_rate)
    }
}

impl Render for WithFrameRate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(frame_rate) = self.frame_rate() {
            FrameRate::start_frame(frame_rate, cx);
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(self.content.clone()))
            .when_some(self.frame_rate(), |this, frame_rate| {
                this.child(counter(frame_rate, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn counts_the_frames_of_the_last_second_and_the_slowest() {
        let start = Instant::now();
        let mut stats = FrameStats::default();
        assert_eq!(
            stats.summary(start),
            FrameSummary {
                frames: 0,
                slowest: None
            }
        );
        stats.record(start, 9 * MS);
        stats.record(start + 100 * MS, 2 * MS);
        stats.record(start + 900 * MS, 4 * MS);
        assert_eq!(
            stats.summary(start + 900 * MS),
            FrameSummary {
                frames: 3,
                slowest: Some(9 * MS)
            }
        );
        // One second after the first frame, it is out.
        assert_eq!(
            stats.summary(start + FRAME_RATE_WINDOW),
            FrameSummary {
                frames: 2,
                slowest: Some(4 * MS)
            }
        );
        assert_eq!(stats.summary(start + 2 * FRAME_RATE_WINDOW).frames, 0);
    }

    #[test]
    fn old_frames_go_away() {
        let start = Instant::now();
        let mut stats = FrameStats::default();
        for i in 0..1_000 {
            stats.record(start + i * 10 * MS, MS);
        }
        // 10 ms apart: the last second has 100 frames, no more are kept.
        assert_eq!(stats.frames.len(), 100);
        assert_eq!(stats.last(), Some(start + 9_990 * MS));
    }

    #[test]
    fn label() {
        let summary = FrameSummary {
            frames: 120,
            slowest: Some(Duration::from_micros(4_149)),
        };
        assert_eq!(summary.label(), "120 fps · 4.1 ms");
        let idle = FrameSummary {
            frames: 0,
            slowest: None,
        };
        assert_eq!(idle.label(), "0 fps");
    }
}
