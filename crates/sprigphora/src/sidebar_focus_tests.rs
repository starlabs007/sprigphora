//! ⌘B with the focus in the sidebar (issue #115, smoke check 8.12): the
//! hidden sidebar does not keep the focus, so a second ⌘B shows it again,
//! and keys go to the active tab (or to the window with no tab), not to a
//! hidden field. All keys go through the real key path.

use gpui::{Focusable as _, Modifiers, TestAppContext, VisualTestContext, point, px};
use gpui_kit::Entity;
use sprig_ui::{DocumentView, ViewMode};

use crate::search_flow_tests::{FILES, Flow, open_with};

/// How far from the right edge of the switch bar the empty-area click is,
/// in points: right of the buttons, inside the bar.
const EMPTY_INSET: f32 = 4.;

/// A file of [`FILES`] to open in a tab.
const TAB_FILE: &str = "notes.md";

impl Flow {
    fn sidebar_visible(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| self.view.read(cx).sidebar_visible())
    }

    fn query(&self, cx: &TestAppContext) -> String {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).query_input().read(cx).value().to_string())
    }

    /// Open [`TAB_FILE`] in a tab in Source mode.
    fn open_source_tab(&self, cx: &mut TestAppContext) -> Entity<DocumentView> {
        let path = self.root.join(TAB_FILE);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
        let document = cx
            .read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open");
        document.update_in(
            &mut VisualTestContext::from_window(self.handle, cx),
            |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
        );
        self.draw(cx);
        document
    }

    fn tab_focused(&self, document: &Entity<DocumentView>, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    document.focus_handle(cx).contains_focused(window, cx)
                })
                .unwrap()
        })
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        // gpui moves the focus on a click only to a hovered element: move
        // the mouse there first, as a real click does.
        vcx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
        self.draw(cx);
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.simulate_click(bounds.center(), Modifiers::none());
        self.draw(cx);
    }

    /// ⌘B hides the sidebar, a second ⌘B shows it.
    fn check_cmd_b_twice(&self, cx: &mut TestAppContext) {
        assert!(self.sidebar_visible(cx));
        self.keys("cmd-b", cx);
        assert!(!self.sidebar_visible(cx), "the first ⌘B hides");
        self.keys("cmd-b", cx);
        assert!(self.sidebar_visible(cx), "the second ⌘B shows");
    }
}

#[gpui::test]
fn cmd_b_twice_from_the_search_field_hides_and_shows_the_sidebar(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    flow.keys("cmd-shift-f", cx);
    flow.check_cmd_b_twice(cx);
}

#[gpui::test]
fn keys_after_the_hide_do_not_reach_the_hidden_search_field(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    flow.keys("cmd-shift-f", cx);
    flow.type_text("alpha", cx);
    flow.keys("cmd-b", cx);
    flow.type_text("zz", cx);
    assert_eq!(flow.query(cx), "alpha");
}

#[gpui::test]
fn the_hide_from_the_result_list_moves_the_focus_to_the_tab(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    let document = flow.open_source_tab(cx);
    flow.search("alpha", cx);
    // ↓ from the field moves to the result list.
    flow.keys("down", cx);
    assert!(flow.focused(cx, |panel, window, _| panel.results_focused(window)));
    flow.keys("cmd-b", cx);
    assert!(flow.tab_focused(&document, cx));
    flow.keys("cmd-b", cx);
    assert!(flow.sidebar_visible(cx));
}

#[gpui::test]
fn cmd_b_twice_from_the_file_tree_filter_hides_and_shows_the_sidebar(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    let tree = cx
        .read(|cx| flow.view.read(cx).file_tree().cloned())
        .expect("a folder is open");
    tree.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |tree, window, cx| tree.filter_input().focus_handle(cx).focus(window, cx),
    );
    flow.draw(cx);
    flow.check_cmd_b_twice(cx);
}

#[gpui::test]
fn cmd_b_twice_from_the_file_tree_hides_and_shows_the_sidebar(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    let tree = cx
        .read(|cx| flow.view.read(cx).file_tree().cloned())
        .expect("a folder is open");
    tree.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |tree, window, cx| tree.focus_handle(cx).focus(window, cx),
    );
    flow.draw(cx);
    flow.check_cmd_b_twice(cx);
}

#[gpui::test]
fn cmd_b_twice_after_a_click_on_a_search_option_hides_and_shows_the_sidebar(
    cx: &mut TestAppContext,
) {
    let flow = open_with(&FILES, cx);
    flow.keys("cmd-shift-f", cx);
    // A click on a button gives the button the focus.
    flow.click("search-case", cx);
    flow.check_cmd_b_twice(cx);
}

#[gpui::test]
fn cmd_b_twice_after_a_click_on_the_panel_switch_hides_and_shows_the_sidebar(
    cx: &mut TestAppContext,
) {
    let flow = open_with(&FILES, cx);
    flow.click("panel-search", cx);
    flow.check_cmd_b_twice(cx);
}

#[gpui::test]
fn cmd_b_twice_after_a_click_on_an_empty_part_of_the_sidebar_hides_and_shows_it(
    cx: &mut TestAppContext,
) {
    let flow = open_with(&FILES, cx);
    flow.keys("cmd-shift-f", cx);
    // The switch bar right of its buttons is empty: the window takes the
    // focus.
    let bounds = VisualTestContext::from_window(flow.handle, cx)
        .debug_bounds("sidebar-switch")
        .expect("the switch bar shows");
    let empty = point(bounds.right() - px(EMPTY_INSET), bounds.center().y);
    VisualTestContext::from_window(flow.handle, cx).simulate_click(empty, Modifiers::none());
    flow.draw(cx);
    flow.check_cmd_b_twice(cx);
}
