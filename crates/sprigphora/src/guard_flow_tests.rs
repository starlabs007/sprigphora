//! UI flows of the unsaved-changes guard (issue #48, F-6, TDD §13.2 flow
//! 5): close tab, close window and quit with unsaved changes show a dialog;
//! Save, Don't Save, Don't Save All and Cancel each do the right thing; the
//! bytes on disk change only after Save.

use std::{cell::Cell, fs, os::unix::fs::PermissionsExt as _, rc::Rc};

use gpui::{Modifiers, TestAppContext};
use sprig_ui::strings;

use crate::{
    app::{open_workspace_window, quit_guard},
    tab_flow_tests::{Flow, open},
};

/// Open `a.md` and `b.md` in two tabs and type in each, so that both are
/// dirty. `b.md` is active.
fn two_dirty_tabs(cx: &mut TestAppContext) -> Flow {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.type_text("x", cx);
    flow.open_file("b.md", cx);
    flow.type_text("y", cx);
    flow
}

/// The message of the open dialog.
fn dialog(cx: &TestAppContext) -> String {
    cx.pending_prompt().expect("the dialog shows").0
}

/// Answer the open dialog with `button`. The window may close.
fn answer(flow: &Flow, button: &str, cx: &mut TestAppContext) {
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
    if cx.windows().contains(&flow.handle) {
        flow.draw(cx);
    }
}

/// Start the quit guard; the result shows in the cell when it ends.
fn start_quit(flow: &Flow, cx: &mut TestAppContext) -> Rc<Cell<Option<bool>>> {
    let result = Rc::new(Cell::new(None));
    let guard = cx.update(quit_guard);
    let done = result.clone();
    cx.foreground_executor()
        .spawn(async move { done.set(Some(guard.await)) })
        .detach();
    flow.draw(cx);
    result
}

fn read(flow: &Flow, name: &str) -> String {
    fs::read_to_string(flow.root.join(name)).unwrap()
}

#[gpui::test]
fn close_tab_asks_and_each_answer_works(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.keys("cmd-1", cx);
    flow.type_text("x", cx);

    // Cancel: nothing changes.
    flow.keys("cmd-w", cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    answer(&flow, strings::CANCEL, cx);
    assert_eq!(flow.tabs(cx), ["a.md", "b.md"]);
    assert!(flow.dirty(cx));
    assert_eq!(read(&flow, "a.md"), "a\n");

    // Save: the file is written, then the tab closes.
    flow.keys("cmd-w", cx);
    answer(&flow, strings::SAVE, cx);
    assert_eq!(flow.tabs(cx), ["b.md"]);
    assert_eq!(read(&flow, "a.md"), "xa\n");

    // Don't Save: the tab closes and the file stays as it is.
    flow.type_text("y", cx);
    flow.keys("cmd-w", cx);
    assert_eq!(dialog(cx), strings::save_changes("b.md"));
    answer(&flow, strings::DONT_SAVE, cx);
    assert_eq!(flow.tabs(cx), Vec::<String>::new());
    assert_eq!(read(&flow, "b.md"), "b\n");
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn clean_tabs_close_with_no_dialog(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.keys("cmd-w", cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(flow.tabs(cx), ["a.md"]);

    let result = start_quit(&flow, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(result.get(), Some(true));
}

#[gpui::test]
fn the_close_button_of_a_dirty_tab_asks(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    let mut visual = flow.visual(cx);
    let close = visual
        .debug_bounds("tab-close-0")
        .expect("the button is there");
    // A dirty tab shows its dot; the button shows on hover.
    visual.simulate_mouse_move(close.center(), None, Modifiers::none());
    flow.draw(cx);
    visual.simulate_click(close.center(), Modifiers::none());
    flow.draw(cx);
    // The guard makes the tab active, so that the user sees what it asks
    // about.
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    assert_eq!(flow.active(cx), Some(0));
    answer(&flow, strings::DONT_SAVE, cx);
    assert_eq!(flow.tabs(cx), ["b.md"]);
    assert_eq!(read(&flow, "a.md"), "a\n");
}

#[gpui::test]
fn untitled_save_shows_the_save_panel(cx: &mut TestAppContext) {
    let flow = open(&[], cx);
    flow.keys("cmd-n", cx);
    flow.type_text("# New", cx);

    // Cancel in the save panel: the tab stays open.
    flow.keys("cmd-w", cx);
    assert_eq!(dialog(cx), strings::save_changes(strings::UNTITLED));
    answer(&flow, strings::SAVE, cx);
    cx.simulate_new_path_selection(|_| None);
    flow.draw(cx);
    assert_eq!(flow.tabs(cx), ["-"]);
    assert!(flow.dirty(cx));

    // A path: the file is written, then the tab closes.
    flow.keys("cmd-w", cx);
    answer(&flow, strings::SAVE, cx);
    let new = flow.root.join("new.md");
    cx.simulate_new_path_selection(|_| Some(new.clone()));
    flow.draw(cx);
    assert_eq!(fs::read_to_string(&new).unwrap(), "# New");
    assert_eq!(flow.tabs(cx), Vec::<String>::new());
}

#[gpui::test]
fn a_failed_save_stops_the_close(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n")], cx);
    flow.open_file("a.md", cx);
    flow.type_text("x", cx);
    // No permission to make the temp file in the folder.
    let permissions = fs::metadata(&flow.root).unwrap().permissions();
    fs::set_permissions(&flow.root, fs::Permissions::from_mode(0o555)).unwrap();
    flow.keys("cmd-w", cx);
    answer(&flow, strings::SAVE, cx);
    fs::set_permissions(&flow.root, permissions).unwrap();

    assert_eq!(dialog(cx), strings::save_failed("a.md"));
    answer(&flow, strings::OK, cx);
    assert_eq!(flow.tabs(cx), ["a.md"]);
    assert!(flow.dirty(cx));
    assert_eq!(read(&flow, "a.md"), "a\n");
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn close_window_asks_for_each_dirty_tab(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);

    // The red button: Cancel on the first dialog keeps the window.
    let mut visual = flow.visual(cx);
    assert!(!visual.simulate_close(), "the window waits for the guard");
    flow.draw(cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    answer(&flow, strings::CANCEL, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows().len(), 1);

    // Again: Save the first, Don't Save the second. Tab order.
    assert!(!visual.simulate_close());
    flow.draw(cx);
    answer(&flow, strings::SAVE, cx);
    assert_eq!(dialog(cx), strings::save_changes("b.md"));
    answer(&flow, strings::DONT_SAVE, cx);
    assert_eq!(cx.windows().len(), 0);
    assert_eq!(read(&flow, "a.md"), "xa\n");
    assert_eq!(read(&flow, "b.md"), "b\n");
}

#[gpui::test]
fn cmd_shift_w_asks_first(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    // The test platform does not activate a new window by itself.
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    flow.keys("cmd-shift-w", cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    answer(&flow, strings::DONT_SAVE_ALL, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows().len(), 0);
    assert_eq!(read(&flow, "a.md"), "a\n");
    assert_eq!(read(&flow, "b.md"), "b\n");
}

#[gpui::test]
fn quit_save_first_cancel_second_does_not_quit(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    let result = start_quit(&flow, cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    answer(&flow, strings::SAVE, cx);
    assert_eq!(dialog(cx), strings::save_changes("b.md"));
    answer(&flow, strings::CANCEL, cx);

    assert_eq!(result.get(), Some(false), "the app does not quit");
    assert_eq!(read(&flow, "a.md"), "xa\n");
    assert_eq!(read(&flow, "b.md"), "b\n");
    assert_eq!(flow.tabs(cx), ["a.md", "b.md"]);
    assert_eq!(flow.active_name(cx), "b.md");
    assert!(flow.dirty(cx), "the second is still dirty");
}

#[gpui::test]
fn quit_with_dont_save_all_quits_and_writes_nothing(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    let result = start_quit(&flow, cx);
    answer(&flow, strings::DONT_SAVE_ALL, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(result.get(), Some(true));
    assert_eq!(read(&flow, "a.md"), "a\n");
    assert_eq!(read(&flow, "b.md"), "b\n");
}

#[gpui::test]
fn quit_with_dont_save_all_covers_all_windows(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n")], cx);
    flow.open_file("a.md", cx);
    flow.type_text("x", cx);
    // A second window with one dirty untitled document.
    let (other, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the second window opens");
    let draw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update(|cx| other.update(cx, |_, window, cx| window.draw(cx).clear(cx)))
            .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    // A new window has no folder: open one, as ⌘N needs a workspace.
    let folder = flow.root.clone();
    other
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| view.set_root(folder, window, cx))
        })
        .unwrap();
    draw(cx);
    cx.simulate_keystrokes(other, "cmd-n");
    draw(cx);
    cx.simulate_input(other, "y");
    draw(cx);
    assert_eq!(cx.read(|cx| view.read(cx).dirty_count(cx)), 1);

    let result = start_quit(&flow, cx);
    answer(&flow, strings::DONT_SAVE_ALL, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(result.get(), Some(true));
    assert_eq!(read(&flow, "a.md"), "a\n");
}

#[gpui::test]
fn cmd_q_asks_first(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    flow.keys("cmd-q", cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    // A second quit while the guard asks does not start a second guard.
    let second = start_quit(&flow, cx);
    assert_eq!(second.get(), Some(false));
    answer(&flow, strings::CANCEL, cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows().len(), 1);
}

/// Open `a.md`, `b.md` and `c.md`; only `b.md` is dirty.
fn three_tabs_one_dirty(cx: &mut TestAppContext) -> Flow {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.type_text("x", cx);
    flow.open_file("c.md", cx);
    flow
}

#[gpui::test]
fn close_all_tabs_asks_then_closes_all(cx: &mut TestAppContext) {
    let flow = three_tabs_one_dirty(cx);

    // Cancel: no tab closes, the text stays unsaved.
    flow.keys("alt-cmd-w", cx);
    assert_eq!(dialog(cx), strings::save_changes("b.md"));
    answer(&flow, strings::CANCEL, cx);
    assert_eq!(flow.tabs(cx), ["a.md", "b.md", "c.md"]);
    assert!(flow.dirty(cx));
    assert_eq!(read(&flow, "b.md"), "b\n");

    // Save: the file is written, all tabs close, the window stays.
    flow.keys("alt-cmd-w", cx);
    answer(&flow, strings::SAVE, cx);
    assert!(!cx.has_pending_prompt());
    assert!(flow.tabs(cx).is_empty());
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(read(&flow, "b.md"), "xb\n");
    // F-11: the clean tabs close with no write.
    assert_eq!(read(&flow, "a.md"), "a\n");
    assert_eq!(read(&flow, "c.md"), "c\n");
}

#[gpui::test]
fn close_all_tabs_with_two_dirty_tabs_offers_dont_save_all(cx: &mut TestAppContext) {
    let flow = two_dirty_tabs(cx);
    flow.keys("alt-cmd-w", cx);
    assert_eq!(dialog(cx), strings::save_changes("a.md"));
    answer(&flow, strings::DONT_SAVE_ALL, cx);
    assert!(!cx.has_pending_prompt());
    assert!(flow.tabs(cx).is_empty());
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(read(&flow, "a.md"), "a\n");
    assert_eq!(read(&flow, "b.md"), "b\n");
}
