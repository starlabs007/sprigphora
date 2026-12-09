//! The frame rate counter of the status bar (#140, TDD §11.3): hidden by
//! default; `ui.show_fps` and View ▸ Show Frame Rate show and hide it; it
//! counts the frames that the window draws; one timer shows 0 when drawing
//! stops, and after it an idle window draws nothing (P-8). Nothing writes
//! to disk (F-11).

use std::{fs, time::Duration};

use gpui::{Entity, TestAppContext};
use sprig_ui::{
    MenuChecks, SettingsStore,
    actions::ToggleFrameRate,
    frame_rate::{FRAME_RATE_ID, FRAME_RATE_WINDOW, FrameRate, FrameSummary},
};

use crate::split_flow_tests::{Flow, disk_state, open, open_with_settings};

const TEXT: &str = "# Frames\n\nalpha beta\n";

/// Settings that show the counter.
const SHOW_FPS: &str = r#"{"ui": {"show_fps": true}}"#;

/// Frames drawn in a row in the counting tests.
const FRAMES: u64 = 7;

/// An idle time much longer than the counter's timer.
const IDLE: Duration = Duration::from_secs(10);

impl Flow {
    fn shows_fps(&self, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(FRAME_RATE_ID).is_some()
    }

    fn frame_rate(&self, cx: &TestAppContext) -> Entity<FrameRate> {
        cx.read(|cx| self.view.read(cx).frame_rate().cloned())
            .expect("the counter shows")
    }

    fn frames_counted(&self, cx: &TestAppContext) -> u64 {
        let frame_rate = self.frame_rate(cx);
        cx.read(|cx| frame_rate.read(cx).frames_counted())
    }

    fn summary(&self, cx: &TestAppContext) -> FrameSummary {
        let frame_rate = self.frame_rate(cx);
        cx.read(|cx| {
            let now = cx.background_executor().now();
            frame_rate.read(cx).summary(now)
        })
    }

    fn zero_timer_pending(&self, cx: &TestAppContext) -> bool {
        let frame_rate = self.frame_rate(cx);
        cx.read(|cx| frame_rate.read(cx).zero_timer_pending())
    }

    /// One frame, as the display link draws it: no refresh of all views
    /// first, and no task runs.
    fn draw_frame(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap()
        });
    }

    /// Let the time pass and run what wakes up.
    fn wait(&self, time: Duration, cx: &mut TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    fn activate(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, _| window.activate_window())
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn fps_settings_bytes(&self) -> Vec<u8> {
        fs::read(self.settings_file()).unwrap()
    }
}

fn menu_check(cx: &TestAppContext) -> bool {
    cx.read(|cx| cx.global::<MenuChecks>().show_fps)
}

#[gpui::test]
fn the_counter_is_hidden_by_default(cx: &mut TestAppContext) {
    let flow = open(TEXT, cx);
    flow.activate(cx);
    assert!(!cx.read(|cx| flow.view.read(cx).show_fps()));
    assert!(cx.read(|cx| flow.view.read(cx).frame_rate().is_none()));
    assert!(!flow.shows_fps(cx));
    assert!(!menu_check(cx));
}

#[gpui::test]
fn the_menu_item_shows_and_hides_the_counter(cx: &mut TestAppContext) {
    let flow = open(TEXT, cx);
    flow.activate(cx);
    let before = disk_state(&flow.root);
    let settings = flow.fps_settings_bytes();

    cx.dispatch_action(flow.handle, ToggleFrameRate);
    flow.draw(cx);
    assert!(flow.shows_fps(cx));
    assert!(menu_check(cx));

    cx.dispatch_action(flow.handle, ToggleFrameRate);
    flow.draw(cx);
    assert!(!flow.shows_fps(cx));
    assert!(!menu_check(cx));
    assert!(cx.read(|cx| flow.view.read(cx).frame_rate().is_none()));

    // The app does not write the setting (F-11).
    assert_eq!(flow.fps_settings_bytes(), settings);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn the_setting_shows_and_hides_the_counter(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SHOW_FPS, cx);
    flow.activate(cx);
    assert!(flow.shows_fps(cx));
    assert!(menu_check(cx));

    fs::write(flow.settings_file(), r#"{"ui": {"show_fps": false}}"#).unwrap();
    cx.update(|cx| SettingsStore::reload(cx).detach());
    flow.draw(cx);
    assert!(!flow.shows_fps(cx));
    assert!(!menu_check(cx));

    fs::write(flow.settings_file(), SHOW_FPS).unwrap();
    cx.update(|cx| SettingsStore::reload(cx).detach());
    flow.draw(cx);
    assert!(flow.shows_fps(cx));
    assert!(menu_check(cx));
}

#[gpui::test]
fn the_counter_counts_the_frames_drawn(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SHOW_FPS, cx);
    // Start from an idle window: the timer of the first frames ended.
    flow.wait(IDLE, cx);
    assert_eq!(flow.summary(cx).frames, 0);
    let counted = flow.frames_counted(cx);

    for _ in 0..FRAMES {
        flow.draw_frame(cx);
    }
    assert_eq!(flow.frames_counted(cx), counted + FRAMES);
    let summary = flow.summary(cx);
    assert_eq!(summary.frames as u64, FRAMES);
    // The test clock does not move while a frame draws.
    assert_eq!(summary.slowest, Some(Duration::ZERO));
    assert_eq!(summary.label(), format!("{FRAMES} fps · 0.0 ms"));
}

#[gpui::test]
fn one_timer_shows_0_and_then_the_idle_window_draws_nothing(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SHOW_FPS, cx);
    flow.wait(IDLE, cx);
    let counted = flow.frames_counted(cx);

    // Frames half a window apart: the timer waits, it shows no 0 and draws
    // no frame between them.
    let half = FRAME_RATE_WINDOW / 2;
    for _ in 0..FRAMES {
        flow.draw_frame(cx);
        flow.wait(half, cx);
        assert!(flow.zero_timer_pending(cx));
        assert_eq!(flow.summary(cx).frames, 1);
    }
    assert_eq!(flow.frames_counted(cx), counted + FRAMES);

    // One window after the last frame, the timer draws the window: the
    // counter shows 0, and that frame is not counted.
    flow.wait(FRAME_RATE_WINDOW - half, cx);
    assert!(!flow.zero_timer_pending(cx));
    assert_eq!(flow.summary(cx).label(), "0 fps");
    assert_eq!(flow.frames_counted(cx), counted + FRAMES);

    // Idle (P-8): no more frames, no timer. A frame would be counted.
    flow.wait(IDLE, cx);
    assert_eq!(flow.frames_counted(cx), counted + FRAMES);
    assert!(!flow.zero_timer_pending(cx));
}
