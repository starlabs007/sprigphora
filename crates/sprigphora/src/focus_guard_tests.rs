//! Keys after the focused element is gone (issue #118): when the element
//! with the focus no longer draws, or the focus is on an element of another
//! window, gpui sends keys and menu checks to the window root, which has no
//! actions of ours. The workspace then takes the focus back (to the active
//! tab, else the window), so ⌘W still closes the tab and its menu item stays
//! enabled. All keys go through the real key path.

use gpui::{Focusable as _, TestAppContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{DocumentView, WorkspaceView, actions::CloseTab};

use crate::{
    app::open_workspace_window,
    search_flow_tests::{FILES, Flow, open_with},
};

/// A file of [`FILES`] to open in a tab.
const TAB_FILE: &str = "notes.md";
/// Another file of [`FILES`], for the second window.
const OTHER_FILE: &str = "README.md";

impl Flow {
    fn open_named_tab(&self, name: &str, cx: &mut TestAppContext) -> Entity<DocumentView> {
        open_in(&self.view, self.root.join(name), cx);
        self.draw(cx);
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open")
    }

    fn tab_count(&self, cx: &TestAppContext) -> usize {
        tab_count(&self.view, cx)
    }

    /// Whether Close Tab is enabled in this window (the menu check).
    fn close_tab_available(&self, cx: &mut TestAppContext) -> bool {
        close_tab_available(self.handle, cx)
    }

    /// Put the focus on a new handle that no element draws, as a focus on
    /// an element that went away.
    fn focus_orphan(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    let orphan = cx.focus_handle();
                    window.focus(&orphan, cx);
                })
                .unwrap()
        });
        self.draw(cx);
    }
}

fn open_in(view: &Entity<WorkspaceView>, path: std::path::PathBuf, cx: &mut TestAppContext) {
    view.update(cx, |view, cx| view.open_file(path, None, cx));
}

fn tab_count(view: &Entity<WorkspaceView>, cx: &TestAppContext) -> usize {
    cx.read(|cx| view.read(cx).tab_documents(cx).len())
}

fn close_tab_available(handle: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| {
                window.is_action_available(&CloseTab, cx)
            })
            .unwrap()
    })
}

fn draw(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn cmd_w_works_after_the_focused_element_is_gone(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    flow.open_named_tab(TAB_FILE, cx);
    flow.open_named_tab(OTHER_FILE, cx);
    assert!(flow.close_tab_available(cx));
    flow.focus_orphan(cx);
    assert!(flow.close_tab_available(cx), "the menu item stays enabled");
    flow.keys("cmd-w", cx);
    assert_eq!(flow.tab_count(cx), 1, "⌘W closed the active tab");
}

#[gpui::test]
fn cmd_w_works_with_no_tab_after_the_focused_element_is_gone(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    flow.open_named_tab(TAB_FILE, cx);
    flow.keys("cmd-w", cx);
    assert_eq!(flow.tab_count(cx), 0);
    flow.focus_orphan(cx);
    // ⌘⇧T reopens the closed tab: the window has the keys.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tab_count(cx), 1);
}

#[gpui::test]
fn cmd_w_works_after_the_focus_moves_to_an_element_of_another_window(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    let first_tab = flow.open_named_tab(TAB_FILE, cx);
    let (other, other_view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the second window opens");
    open_in(&other_view, flow.root.join(OTHER_FILE), cx);
    open_in(&other_view, flow.root.join(TAB_FILE), cx);
    draw(other, cx);
    assert_eq!(tab_count(&other_view, cx), 2);

    // The second window gets the focus handle of a tab of the first.
    cx.update(|cx| {
        other
            .update(cx, |_, window, cx| {
                let handle = first_tab.focus_handle(cx);
                window.focus(&handle, cx);
            })
            .unwrap()
    });
    draw(other, cx);
    assert!(
        close_tab_available(other, cx),
        "the menu item stays enabled"
    );
    cx.simulate_keystrokes(other, "cmd-w");
    draw(other, cx);
    assert_eq!(tab_count(&other_view, cx), 1, "⌘W closed a tab here");
    assert_eq!(flow.tab_count(cx), 1, "the first window keeps its tab");
}
