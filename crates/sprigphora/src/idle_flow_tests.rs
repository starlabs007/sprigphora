//! The status bar notices of #174: the warning notices ("Read-only", the
//! large-file notice), and "Idle" while the cursor of the editor does not
//! blink (P-8, TDD §11.3). No test writes to disk (F-11).

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{Entity, Focusable as _, TestAppContext};
use gpui_kit::component::input::EditorState;
use sprig_ui::{ViewMode, idle::CURSOR_BLINK_IDLE_TIMEOUT};

use crate::split_flow_tests::{Flow, disk_state, open_named, open_with_settings};

const TEXT: &str = "# Idle\n\nalpha beta\n";

/// New tabs open in Source mode: the editor shows and takes the focus.
const SOURCE: &str = r#"{"view": {"open_file_mode": "source"}}"#;

/// A short time: less than one blink phase.
const TICK: Duration = Duration::from_millis(1);

/// An idle time much longer than the blink timeout.
const LONG_IDLE: Duration = Duration::from_secs(60);

impl Flow {
    fn shows_item(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    fn shows_idle(&self, cx: &TestAppContext) -> bool {
        self.shows_item("status-idle", cx)
    }

    /// Let the time pass, run what wakes up, and draw.
    fn wait_and_draw(&self, time: Duration, cx: &mut TestAppContext) {
        cx.executor().advance_clock(time);
        self.draw(cx);
    }

    fn activate_window(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, _| window.activate_window())
        })
        .unwrap();
        self.draw(cx);
    }

    fn focus_document(&self, cx: &mut TestAppContext) {
        let document = self.document(cx);
        document.update_in(&mut self.visual(cx), |document, window, cx| {
            document.focus(window, cx)
        });
        self.draw(cx);
    }

    fn editor(&self, cx: &TestAppContext) -> Entity<EditorState> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).editor().cloned())
            .expect("the editor shows")
    }

    /// An active window with the focus in the editor, which starts the
    /// blink and the idle time now.
    fn editor_ready(&self, cx: &mut TestAppContext) {
        self.activate_window(cx);
        self.focus_document(cx);
    }
}

/// Counts the redraw requests of `entity` (each one is a frame).
fn count_notifies<T: 'static>(
    entity: &Entity<T>,
    cx: &mut TestAppContext,
) -> (Rc<Cell<usize>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let subscription = cx.update(|cx| {
        let count = count.clone();
        cx.observe(entity, move |_, _| count.set(count.get() + 1))
    });
    (count, subscription)
}

#[gpui::test]
fn read_only_and_large_file_notices_show_as_warnings(cx: &mut TestAppContext) {
    // Mixed line endings: the file is read-only (F-2). Over 1 MB: the
    // large-file notice. Both are warnings (the color is the helper's,
    // `a_status_warning_has_the_warning_color`).
    let mut bytes = b"one\ntwo\r\n".to_vec();
    bytes.extend(std::iter::repeat_n(b"word ".as_slice(), 250_000).flatten());
    let flow = open_named(
        "big.md",
        &bytes,
        r#"{"large_files": {"preview_on_save_mb": 1, "plain_source_mb": 1}}"#,
        cx,
    );
    let before = disk_state(&flow.root);
    assert!(flow.shows_item("read-only", cx));
    assert!(flow.shows_item("large-file", cx));
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn idle_shows_when_the_blink_stops_and_a_key_removes_it(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SOURCE, cx);
    let before = disk_state(&flow.root);
    flow.editor_ready(cx);
    assert!(!flow.shows_idle(cx));

    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT - TICK, cx);
    assert!(!flow.shows_idle(cx));
    flow.wait_and_draw(TICK, cx);
    assert!(flow.shows_idle(cx));

    // A key (a cursor move, no edit) starts the time again.
    flow.keys("right", cx);
    assert!(!flow.shows_idle(cx));
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(flow.shows_idle(cx));
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn a_click_in_the_editor_removes_idle(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SOURCE, cx);
    flow.editor_ready(cx);
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(flow.shows_idle(cx));

    let pane = flow
        .visual(cx)
        .debug_bounds("editor-pane")
        .expect("the editor shows");
    flow.visual(cx)
        .simulate_click(pane.center(), gpui::Modifiers::none());
    flow.draw(cx);
    assert!(!flow.shows_idle(cx));
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(flow.shows_idle(cx));
}

#[gpui::test]
fn idle_shows_only_in_the_active_window_and_activation_removes_it(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SOURCE, cx);
    flow.editor_ready(cx);
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(flow.shows_idle(cx));

    // No cursor shows in a window that is not active (#174 OQ-2).
    flow.visual(cx).deactivate_window();
    flow.draw(cx);
    assert!(!flow.shows_idle(cx));

    // The activation starts the blink again.
    flow.activate_window(cx);
    assert!(!flow.shows_idle(cx));
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(flow.shows_idle(cx));
}

#[gpui::test]
fn read_mode_shows_no_idle(cx: &mut TestAppContext) {
    // No editor, no cursor (#174 OQ-2).
    let flow = open_with_settings(TEXT, "{}", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    flow.editor_ready(cx);
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT, cx);
    assert!(!flow.shows_idle(cx));
}

#[gpui::test]
fn idle_shows_with_the_last_blink_and_then_nothing_draws(cx: &mut TestAppContext) {
    let flow = open_with_settings(TEXT, SOURCE, cx);
    flow.editor_ready(cx);
    let editor = flow.editor(cx);
    let (blinks, _blink_subscription) = count_notifies(&editor, cx);

    // The cursor blinks until just before the timeout.
    flow.wait_and_draw(CURSOR_BLINK_IDLE_TIMEOUT - TICK, cx);
    assert!(blinks.get() > 0);
    assert!(!flow.shows_idle(cx));

    // At the timeout the blink stops and "Idle" shows: the same time.
    flow.wait_and_draw(TICK, cx);
    assert!(flow.shows_idle(cx));

    // Idle (P-8): no blink, no timer, nothing asks for a frame.
    let (frames, _frame_subscription) = count_notifies(&flow.view, cx);
    blinks.set(0);
    flow.wait_and_draw(LONG_IDLE, cx);
    assert_eq!(blinks.get(), 0);
    assert_eq!(frames.get(), 0);
    assert!(flow.shows_idle(cx));
}

#[gpui::test]
fn no_idle_timer_runs_for_an_editor_without_the_focus(cx: &mut TestAppContext) {
    // A split: the preview can take the focus from the editor.
    let flow = open_with_settings(
        TEXT,
        r#"{"view": {"open_file_mode": "split_vertical"}}"#,
        cx,
    );
    flow.editor_ready(cx);
    let document = flow.document(cx);
    let idle = cx.read(|cx| document.read(cx).editor_idle_state().clone());
    assert!(cx.read(|cx| idle.read(cx).timer_pending()));

    // The preview takes the focus: gpui-base stops the blink.
    let preview = flow.preview(cx);
    flow.visual(cx).update(|window, cx| {
        window.focus(&preview.focus_handle(cx), cx);
    });
    flow.draw(cx);
    assert!(!cx.read(|cx| idle.read(cx).timer_pending()));

    // A cursor move made by code (as the find bar does) does not start the
    // blink of an editor without the focus, nor a timer (P-8).
    let editor = flow.editor(cx);
    editor.update(cx, |editor, cx| editor.set_selected_range(2..2, cx));
    flow.draw(cx);
    assert!(!cx.read(|cx| idle.read(cx).timer_pending()));
    let (frames, _subscription) = count_notifies(&flow.view, cx);
    flow.wait_and_draw(LONG_IDLE, cx);
    assert_eq!(frames.get(), 0);
    assert!(!flow.shows_idle(cx));
}
