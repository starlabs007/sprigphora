//! UI flows of zoom (E-12) and View ▸ Scroll Sync (E-3), issue #53: ⌘+ /
//! ⌘- / ⌘0 change the editor and preview font sizes of the window, within
//! the limits, and the preview keeps its anchor block. Scroll Sync stops
//! and starts sync. Neither writes `settings.json` (F-11).

use std::fs;

use gpui::{Pixels, TestAppContext, px};
use gpui_kit::component::Theme;
use sprig_ui::{
    MenuChecks, SettingsStore, ViewMode, Zoom,
    actions::{ResetZoom, ToggleScrollSync, ZoomIn, ZoomOut},
    zoom::{MAX_ZOOM_PERCENT, MIN_ZOOM_PERCENT, ZOOM_STEP_PERCENT},
};

use crate::split_flow_tests::{Flow, disk_state, long_text, measure_only_visible_items, open};

/// How far a size may be from the expected one: layout rounds to whole
/// pixels.
const SIZE_TOLERANCE: f32 = 1.;

/// The preview item of the first paragraph of [`long_text`].
const PARAGRAPH_ITEM: usize = 1;

impl Flow {
    fn zoom(&self, cx: &TestAppContext) -> Zoom {
        cx.read(|cx| self.view.read(cx).zoom())
    }

    fn editor_line_height(&self, cx: &TestAppContext) -> Pixels {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor
                .read(cx)
                .line_height()
                .expect("the editor has a layout")
        })
    }

    fn preview_item_height(&self, ix: usize, cx: &TestAppContext) -> Pixels {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).item_height(ix))
            .expect("the item is measured")
    }

    fn settings_bytes(&self) -> Vec<u8> {
        fs::read(self.settings_file()).unwrap()
    }

    fn action_available(&self, action: &dyn gpui::Action, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.is_action_available(action, cx))
                .unwrap()
        })
    }

    fn editor_scroll_y(&self, cx: &TestAppContext) -> f64 {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).scroll_y_f64()
        })
    }

    /// The source line at the top of the editor.
    fn editor_top_line(&self, cx: &TestAppContext) -> u32 {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            let editor = editor.read(cx);
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = (-editor.scroll_y_f64() / line_height).round() as usize;
            editor.display_map().display_row_to_buffer_line(row) as u32
        })
    }

    fn anchor(&self, name: &str, cx: &TestAppContext) -> usize {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).document().anchors[name])
    }

    fn item_line(&self, ix: usize, cx: &TestAppContext) -> u32 {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).document().items[ix].lines.start)
    }

    fn set_mode(&self, mode: ViewMode, cx: &mut TestAppContext) {
        let document = self.document(cx);
        document.update_in(&mut self.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx)
        });
        self.draw(cx);
        self.draw(cx);
    }
}

fn assert_close(actual: Pixels, expected: Pixels) {
    assert!(
        (actual - expected).abs() <= px(SIZE_TOLERANCE),
        "{actual:?} is not {expected:?}"
    );
}

/// `size` after `steps` zoom steps from 100 %.
fn zoomed(size: Pixels, steps: i32) -> Pixels {
    let percent = 100 + steps * i32::from(ZOOM_STEP_PERCENT);
    size * (percent as f32 / 100.)
}

#[gpui::test]
fn zoom_keys_change_the_editor_and_preview_fonts(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    flow.keys("cmd-e", cx);
    let before = disk_state(&flow.root);
    let settings = flow.settings_bytes();
    let line_height = flow.editor_line_height(cx);
    // Item 1 is the paragraph "First paragraph.": one line, so its height
    // follows the font size.
    let paragraph = flow.preview_item_height(PARAGRAPH_ITEM, cx);

    flow.keys("cmd-=", cx);
    assert_eq!(flow.zoom(cx).percent(), 110);
    assert_close(flow.editor_line_height(cx), zoomed(line_height, 1));
    assert_close(
        flow.preview_item_height(PARAGRAPH_ITEM, cx),
        zoomed(paragraph, 1),
    );

    // ⌘+ as macOS can report it.
    flow.keys("cmd-+", cx);
    assert_eq!(flow.zoom(cx).percent(), 120);

    flow.keys("cmd-- cmd-- cmd--", cx);
    assert_eq!(flow.zoom(cx).percent(), 90);
    assert_close(flow.editor_line_height(cx), zoomed(line_height, -1));
    assert_close(
        flow.preview_item_height(PARAGRAPH_ITEM, cx),
        zoomed(paragraph, -1),
    );

    flow.keys("cmd-0", cx);
    assert!(flow.zoom(cx).is_default());
    assert_close(flow.editor_line_height(cx), line_height);
    assert_close(flow.preview_item_height(PARAGRAPH_ITEM, cx), paragraph);

    // The UI font does not change.
    let ui_size = cx.read(|cx| SettingsStore::global(cx).settings().ui.font_size);
    assert_eq!(cx.read(|cx| Theme::global(cx).font_size), px(ui_size));
    assert_eq!(flow.settings_bytes(), settings);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn the_status_bar_shows_the_zoom_when_it_is_not_100_percent(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let shows_zoom = |cx: &TestAppContext| flow.visual(cx).debug_bounds("zoom").is_some();
    // At 100% (POL-06 OQ-1): no zoom item.
    assert!(!shows_zoom(cx));
    flow.keys("cmd-= cmd-=", cx);
    assert!(shows_zoom(cx));
    assert_eq!(
        sprig_ui::strings::zoom_percent(flow.zoom(cx).percent()),
        "120%"
    );
    flow.keys("cmd-0", cx);
    assert!(!shows_zoom(cx));

    // A click on the item resets the zoom, as ⌘0.
    flow.keys("cmd--", cx);
    let bounds = flow
        .visual(cx)
        .debug_bounds("zoom")
        .expect("the zoom shows");
    flow.visual(cx)
        .simulate_click(bounds.center(), gpui::Modifiers::none());
    flow.draw(cx);
    assert!(flow.zoom(cx).is_default());
    assert!(!shows_zoom(cx));
}

#[gpui::test]
fn zoom_stops_at_the_limits(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    assert!(!flow.action_available(&ResetZoom, cx));
    let steps = usize::from((MAX_ZOOM_PERCENT - MIN_ZOOM_PERCENT) / ZOOM_STEP_PERCENT) + 1;

    for _ in 0..steps {
        flow.keys("cmd-=", cx);
    }
    assert_eq!(flow.zoom(cx).percent(), MAX_ZOOM_PERCENT);
    // At the limit the menu item is disabled.
    assert!(!flow.action_available(&ZoomIn, cx));
    assert!(flow.action_available(&ZoomOut, cx));
    assert!(flow.action_available(&ResetZoom, cx));

    for _ in 0..steps {
        flow.keys("cmd--", cx);
    }
    assert_eq!(flow.zoom(cx).percent(), MIN_ZOOM_PERCENT);
    assert!(flow.action_available(&ZoomIn, cx));
    assert!(!flow.action_available(&ZoomOut, cx));
}

#[gpui::test]
fn zoom_keeps_the_preview_anchor_block(cx: &mut TestAppContext) {
    zoom_keeps_the_preview_anchor_block_flow(cx);
}

#[gpui::test]
fn zoom_keeps_the_preview_anchor_block_without_measure_all(cx: &mut TestAppContext) {
    measure_only_visible_items(cx);
    zoom_keeps_the_preview_anchor_block_flow(cx);
}

fn zoom_keeps_the_preview_anchor_block_flow(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let preview = flow.preview(cx);
    let part_20 = flow.anchor("part-20", cx);
    let half = 0.5;
    // The list gives the height of the item at the top only after a frame.
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    preview.update(cx, |preview, cx| {
        preview.scroll_to_fraction(part_20, half, cx)
    });
    flow.draw(cx);
    let start = cx.read(|cx| preview.read(cx).scroll_fraction());
    assert_eq!(start, Some((part_20, half)));

    for keys in [
        "cmd-= cmd-= cmd-=",
        "cmd-- cmd-- cmd-- cmd-- cmd--",
        "cmd-0",
    ] {
        flow.keys(keys, cx);
        flow.draw(cx);
        let (ix, fraction) = cx
            .read(|cx| preview.read(cx).scroll_fraction())
            .expect("the preview has a layout");
        assert_eq!(ix, part_20, "after {keys}");
        assert!((fraction - half).abs() < 0.05, "after {keys}: {fraction}");
    }
}

#[gpui::test]
fn zoom_keeps_the_editor_top_line(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let part_20 = flow.anchor("part-20", cx);
    let line = flow.item_line(part_20, cx);
    flow.preview(cx)
        .update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    // Source mode takes the top line of the preview.
    flow.set_mode(ViewMode::Source, cx);
    assert_eq!(flow.editor_top_line(cx), line);

    for keys in ["cmd-= cmd-=", "cmd-- cmd-- cmd-- cmd--", "cmd-0"] {
        flow.keys(keys, cx);
        flow.draw(cx);
        assert_eq!(flow.editor_top_line(cx), line, "after {keys}");
    }
}

#[gpui::test]
fn a_new_tab_gets_the_zoom_of_the_window(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    flow.keys("cmd-= cmd-=", cx);
    flow.keys("cmd-n", cx);
    let document = flow.document(cx);
    assert_eq!(cx.read(|cx| document.read(cx).zoom()), flow.zoom(cx));
    let preview = flow.preview(cx);
    assert_eq!(cx.read(|cx| preview.read(cx).zoom()), flow.zoom(cx));
}

#[gpui::test]
fn toggle_scroll_sync_stops_and_starts_sync(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    // The menu bar shows the active window only.
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    flow.keys("cmd-e", cx);
    let before = disk_state(&flow.root);
    let settings = flow.settings_bytes();
    let preview = flow.preview(cx);
    let menu_check = |cx: &TestAppContext| cx.read(|cx| cx.global::<MenuChecks>().scroll_sync);
    assert!(menu_check(cx));

    // Off: a preview scroll does not move the editor.
    cx.dispatch_action(flow.handle, ToggleScrollSync);
    flow.draw(cx);
    assert!(!cx.read(|cx| flow.view.read(cx).scroll_sync()));
    assert!(!menu_check(cx));
    let part_20 = flow.anchor("part-20", cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    flow.draw(cx);
    assert_eq!(flow.editor_scroll_y(cx), 0.);

    // On again: the preview goes to the place of the editor at once, and
    // a preview scroll moves the editor again.
    cx.dispatch_action(flow.handle, ToggleScrollSync);
    flow.draw(cx);
    assert!(menu_check(cx));
    assert_eq!(cx.read(|cx| preview.read(cx).scroll_top().item_ix), 0);
    cx.executor()
        .advance_clock(sprig_ui::document_view::SCROLL_DRIVER_HOLD);
    cx.run_until_parked();
    let part_40 = flow.anchor("part-40", cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_40, cx));
    flow.draw(cx);
    flow.draw(cx);
    assert_eq!(flow.editor_top_line(cx), flow.item_line(part_40, cx));

    assert_eq!(flow.settings_bytes(), settings);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn a_settings_change_sets_scroll_sync_of_the_window(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    flow.keys("cmd-e", cx);
    fs::write(
        flow.settings_file(),
        r#"{"editor": {"scroll_sync": false}}"#,
    )
    .unwrap();
    cx.update(|cx| SettingsStore::reload(cx).detach());
    cx.run_until_parked();
    flow.draw(cx);
    assert!(!cx.read(|cx| flow.view.read(cx).scroll_sync()));
    let document = flow.document(cx);
    assert!(!cx.read(|cx| document.read(cx).scroll_sync()));
}

#[gpui::test]
fn an_inactive_window_does_not_set_the_scroll_sync_check(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let (other, other_view) = cx
        .update(|cx| crate::app::open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    cx.run_until_parked();
    let menu_check = |cx: &TestAppContext| cx.read(|cx| cx.global::<MenuChecks>().scroll_sync);
    assert!(menu_check(cx));

    // The other window turns sync off while it is not active: the menu
    // still shows the active window.
    cx.update(|cx| {
        other.update(cx, |_, window, cx| {
            other_view.update(cx, |view, cx| view.set_scroll_sync(false, window, cx));
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!cx.read(|cx| other_view.read(cx).scroll_sync()));
    assert!(menu_check(cx));

    // The other window comes to the front: the menu shows its state.
    cx.update(|cx| other.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    cx.run_until_parked();
    assert!(!menu_check(cx));
}
