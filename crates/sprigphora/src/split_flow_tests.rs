//! UI flows of the split modes (issue #27, TDD §13.2 flows 6 and 7) and
//! Source mode (issue #63, E-1a): mode cycle ⌘E, swap ⌥⌘E, divider drag and
//! reset, the preview update after an edit (E-4), the Paste guard (C-7),
//! scroll sync (E-3), no write to disk (F-11), large files (TDD §11.4),
//! and a new tab that shows its content (#69).

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, SystemTime},
};

use gpui::{
    ClipboardItem, Modifiers, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, size,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{
    DocumentView, PreviewView, SettingsStore, SplitLayout, ViewMode, WorkspaceView,
    document_view::{LoadingIndicatorDelay, PARSE_DEBOUNCE, SCROLL_DRIVER_HOLD},
    preview::MeasureAllLimit,
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// A document with many blocks, so that both panes can scroll.
pub(crate) fn long_text() -> String {
    let mut text = String::from("# Top\n\nFirst paragraph.\n\n");
    for n in 0..60 {
        text.push_str(&format!(
            "## Part {n}\n\nText {n}, line one.\nLine two.\n\n"
        ));
    }
    text
}

/// Make the preview measure only the visible items, as it does for a
/// large document (#67), also for the small documents of these tests.
pub(crate) fn measure_only_visible_items(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(MeasureAllLimit(0)));
}

/// Bytes and modification time of every file below `root`.
pub(crate) fn disk_state(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut files: Vec<_> =
        sprig_workspace::walk_files(root, sprig_workspace::IgnoredFiles::Include)
            .into_iter()
            .map(|p| {
                let path = root.join(&p);
                let mtime = fs::metadata(&path).unwrap().modified().unwrap();
                (p, fs::read(&path).unwrap(), mtime)
            })
            .collect();
    files.sort();
    files
}

pub(crate) struct Flow {
    _dirs: [TempDir; 2],
    pub(crate) handle: AnyWindowHandle,
    pub(crate) view: Entity<WorkspaceView>,
    pub(crate) root: PathBuf,
}

/// Open a workspace with `doc.md` (`text`) and open the file.
pub(crate) fn open(text: &str, cx: &mut TestAppContext) -> Flow {
    open_with_settings(text, "{}", cx)
}

/// As [`open`], with `settings` as the text of the settings file.
pub(crate) fn open_with_settings(text: &str, settings: &str, cx: &mut TestAppContext) -> Flow {
    let flow = open_without_frame(text, settings, cx);
    flow.draw(cx);
    flow
}

/// As [`open_with_settings`], but no frame is drawn yet: the file loads
/// when the executor runs.
fn open_without_frame(text: &str, settings: &str, cx: &mut TestAppContext) -> Flow {
    open_named_without_frame("doc.md", text.as_bytes(), settings, cx)
}

/// Open a workspace with the file `name` (`bytes`) and open the file, with
/// `settings` as the text of the settings file.
pub(crate) fn open_named(
    name: &str,
    bytes: &[u8],
    settings: &str,
    cx: &mut TestAppContext,
) -> Flow {
    let flow = open_named_without_frame(name, bytes, settings, cx);
    flow.draw(cx);
    flow
}

fn open_named_without_frame(
    name: &str,
    bytes: &[u8],
    settings: &str,
    cx: &mut TestAppContext,
) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let support = tempfile::tempdir().unwrap();
    let settings_path = support.path().join("settings.json");
    fs::write(&settings_path, settings).unwrap();
    fs::write(dir.path().join(name), bytes).unwrap();
    let paths = AppPaths {
        settings: Some(settings_path),
        default_settings: None,
        session: None,
    };
    cx.update(|cx| init_with(paths, cx));
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let root = fs::canonicalize(dir.path()).unwrap();
    let path = root.join(name);
    view.update(cx, |view, cx| view.open_file(path, None, cx));
    Flow {
        _dirs: [dir, support],
        handle,
        view,
        root,
    }
}

impl Flow {
    pub(crate) fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    pub(crate) fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a file is open")
    }

    pub(crate) fn preview(&self, cx: &TestAppContext) -> Entity<PreviewView> {
        cx.read(|cx| self.view.read(cx).preview(cx))
            .expect("a file is open")
    }

    pub(crate) fn mode(&self, cx: &TestAppContext) -> ViewMode {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).mode())
    }

    pub(crate) fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    /// The settings file of the app.
    pub(crate) fn settings_file(&self) -> PathBuf {
        self._dirs[1].path().join("settings.json")
    }

    pub(crate) fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    pub(crate) fn editor_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    /// Put the editor cursor at the end of the text.
    fn cursor_to_end(&self, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        editor.update(cx, |editor, cx| {
            let end = editor.text().len();
            editor.set_selected_range(end..end, cx);
        });
    }

    /// Debug text of every preview item.
    pub(crate) fn preview_items(&self, cx: &TestAppContext) -> Vec<String> {
        let preview = self.preview(cx);
        cx.read(|cx| {
            preview
                .read(cx)
                .document()
                .items
                .iter()
                .map(|item| format!("{:?}", item.node))
                .collect()
        })
    }

    fn divider(&self, cx: &TestAppContext) -> gpui::Bounds<gpui::Pixels> {
        self.visual(cx)
            .debug_bounds("split-divider")
            .expect("the divider shows")
    }

    fn layout(&self, cx: &TestAppContext) -> SplitLayout {
        let document = self.document(cx);
        cx.read(|cx| match document.read(cx).mode() {
            ViewMode::SplitHorizontal => document.read(cx).horizontal_layout(),
            _ => document.read(cx).vertical_layout(),
        })
    }
}

#[gpui::test]
fn mode_cycle_swap_and_divider(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    let document = flow.document(cx);
    assert!(cx.read(|cx| document.read(cx).editor().is_none()));

    // ⌘E: vertical split, editor left at 50 % (E-2).
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    assert_eq!(flow.layout(cx), SplitLayout::VERTICAL);
    assert_eq!(flow.editor_text(cx), long_text());
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let editor_x = |flow: &Flow, cx: &TestAppContext| {
        flow.visual(cx)
            .debug_bounds("split-divider")
            .unwrap()
            .left()
    };
    let divider_left = editor_x(&flow, cx);

    // ⌥⌘E: the preview goes left (E-2c); the sizes stay.
    flow.keys("alt-cmd-e", cx);
    assert!(!flow.layout(cx).editor_first);
    assert_eq!(editor_x(&flow, cx), divider_left);

    // Drag the divider 100 points to the right: the preview (left) grows.
    let start = flow.divider(cx).center();
    let size = flow.layout(cx).editor_fraction;
    let mut visual = flow.visual(cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    // The first move starts the drag; the next moves resize.
    visual.simulate_mouse_move(
        point(start.x + px(50.), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_move(
        point(start.x + px(100.), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_up(
        point(start.x + px(100.), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    flow.draw(cx);
    assert!(flow.layout(cx).editor_fraction < size);
    let moved = flow.divider(cx).center().x - start.x;
    assert!((moved - px(100.)).abs() < px(2.), "divider moved {moved:?}");

    // A drag to the right edge of the window stops at the minimum editor
    // width (E-2b).
    let start = flow.divider(cx).center();
    let right_edge = flow.visual(cx).debug_bounds("editor-pane").unwrap().right() - px(1.);
    let mut visual = flow.visual(cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    // The first move starts the drag; the next moves resize.
    visual.simulate_mouse_move(
        point(start.x + px(10.), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_move(
        point(right_edge, start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_up(
        point(right_edge, start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    flow.draw(cx);
    let editor_bounds = flow.visual(cx).debug_bounds("editor-pane").unwrap();
    assert!(
        (editor_bounds.size.width - px(sprig_ui::layout::MIN_PANE_WIDTH)).abs() < px(1.),
        "editor width {:?}",
        editor_bounds.size.width
    );

    // Double-click: back to 50 %, the side order stays.
    let center = flow.divider(cx).center();
    flow.visual(cx).simulate_event(MouseDownEvent {
        position: center,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    flow.visual(cx)
        .simulate_mouse_up(center, MouseButton::Left, Modifiers::none());
    flow.draw(cx);
    assert_eq!(
        flow.layout(cx),
        SplitLayout {
            editor_first: false,
            ..SplitLayout::VERTICAL
        }
    );

    // ⌘E: horizontal split, preview on top at 30 % (E-2a).
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitHorizontal);
    assert_eq!(flow.layout(cx), SplitLayout::HORIZONTAL);
    let divider = flow.divider(cx);
    assert!(divider.size.width > divider.size.height);

    // ⌘E: Source, the editor only (E-1a). ⌥⌘E does nothing there.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert!(flow.visual(cx).debug_bounds("split-divider").is_none());
    assert!(flow.visual(cx).debug_bounds("editor-pane").is_some());
    flow.keys("alt-cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(
        cx.read(|cx| document.read(cx).horizontal_layout()),
        SplitLayout::HORIZONTAL
    );

    // ⌘E: back to Read; the editor is kept with its text (TDD §9.3).
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert!(flow.visual(cx).debug_bounds("editor-pane").is_none());
    assert!(flow.visual(cx).debug_bounds("split-divider").is_none());
    let kept = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    assert_eq!(kept, editor);
    // The vertical split remembers its swapped order.
    flow.keys("cmd-e", cx);
    assert!(!flow.layout(cx).editor_first);
}

/// The debug selectors of the mode switch buttons, left to right (#172).
const MODE_SWITCH_BUTTONS: [(&str, ViewMode); 4] = [
    ("mode-read", ViewMode::Read),
    ("mode-split-vertical", ViewMode::SplitVertical),
    ("mode-split-horizontal", ViewMode::SplitHorizontal),
    ("mode-source", ViewMode::Source),
];

#[gpui::test]
fn title_bar_switch(cx: &mut TestAppContext) {
    let flow = open("# Hi\n", cx);
    let click = |selector: &'static str, cx: &mut TestAppContext| {
        let mut visual = flow.visual(cx);
        let button = visual.debug_bounds(selector).expect("the switch shows");
        visual.simulate_click(button.center(), Modifiers::none());
        flow.draw(cx);
    };
    // Each button sets its mode, from each mode.
    for (from, from_mode) in MODE_SWITCH_BUTTONS {
        for (to, to_mode) in MODE_SWITCH_BUTTONS {
            click(from, cx);
            assert_eq!(flow.mode(cx), from_mode);
            click(to, cx);
            assert_eq!(flow.mode(cx), to_mode, "{from} then {to}");
        }
    }
}

#[gpui::test]
fn title_bar_switch_has_the_cmd_e_order(cx: &mut TestAppContext) {
    let flow = open("# Hi\n", cx);
    let mut visual = flow.visual(cx);
    let left = MODE_SWITCH_BUTTONS.map(|(selector, _)| {
        visual
            .debug_bounds(selector)
            .expect("the switch shows")
            .origin
            .x
    });
    assert!(left.is_sorted(), "{left:?}");
    // ⌘E goes from each button to the button on its right, and from the
    // last one to the first.
    assert_eq!(flow.mode(cx), MODE_SWITCH_BUTTONS[0].1);
    for index in 1..=MODE_SWITCH_BUTTONS.len() {
        flow.keys("cmd-e", cx);
        let (selector, mode) = MODE_SWITCH_BUTTONS[index % MODE_SWITCH_BUTTONS.len()];
        assert_eq!(flow.mode(cx), mode, "{selector}");
    }
}

#[gpui::test]
fn mode_switch_labels_follow_the_setting(cx: &mut TestAppContext) {
    let width = |settings: &str, cx: &mut TestAppContext| {
        let flow = open_with_settings("# Hi\n", settings, cx);
        let mut visual = flow.visual(cx);
        MODE_SWITCH_BUTTONS.map(|(selector, _)| {
            visual
                .debug_bounds(selector)
                .expect("the switch shows")
                .size
                .width
        })
    };
    // Default: icons only, so the buttons are the same small size.
    let icons = width("{}", cx);
    assert!(icons.iter().all(|width| *width == icons[0]), "{icons:?}");
    let labels = width(r#"{"ui": {"mode_switch": "icons_and_labels"}}"#, cx);
    for (icon, label) in icons.iter().zip(&labels) {
        assert!(label > icon, "{icons:?} {labels:?}");
    }
}

/// The mode of the tab that ⌘N makes in `flow`.
fn new_file_mode(flow: &Flow, cx: &mut TestAppContext) -> ViewMode {
    let before = flow.document(cx);
    flow.keys("cmd-n", cx);
    let document = flow.document(cx);
    assert_ne!(document, before, "⌘N makes a new tab");
    cx.read(|cx| document.read(cx).mode())
}

#[gpui::test]
fn new_file_mode_sets_the_mode_of_new_files(cx: &mut TestAppContext) {
    // The default, and `open_file_mode` does not apply to ⌘N (#172).
    let flow = open_with_settings("# Hi\n", r#"{"view": {"open_file_mode": "source"}}"#, cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(new_file_mode(&flow, cx), ViewMode::SplitVertical);

    let flow = open_with_settings(
        "# Hi\n",
        r#"{"view": {"new_file_mode": "split_horizontal"}}"#,
        cx,
    );
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert_eq!(new_file_mode(&flow, cx), ViewMode::SplitHorizontal);

    let flow = open_with_settings("# Hi\n", r#"{"view": {"new_file_mode": "source"}}"#, cx);
    assert_eq!(new_file_mode(&flow, cx), ViewMode::Source);
}

#[gpui::test]
fn new_file_mode_change_applies_to_the_next_new_file(cx: &mut TestAppContext) {
    let flow = open("# Hi\n", cx);
    let first = {
        flow.keys("cmd-n", cx);
        flow.document(cx)
    };
    assert_eq!(cx.read(|cx| first.read(cx).mode()), ViewMode::SplitVertical);

    // The user changes the setting while the app runs (K-1).
    fs::write(
        flow._dirs[1].path().join("settings.json"),
        r#"{"view": {"new_file_mode": "source"}}"#,
    )
    .unwrap();
    cx.update(SettingsStore::reload).detach();
    cx.run_until_parked();
    // The open tab keeps its mode; the next ⌘N gets the new one.
    assert_eq!(new_file_mode(&flow, cx), ViewMode::Source);
    assert_eq!(cx.read(|cx| first.read(cx).mode()), ViewMode::SplitVertical);
}

#[gpui::test]
fn typing_updates_the_preview_after_the_debounce(cx: &mut TestAppContext) {
    let text = "# Title\n\nFirst paragraph.\n";
    let flow = open(text, cx);
    flow.keys("cmd-e", cx);
    flow.cursor_to_end(cx);
    let document = flow.document(cx);
    let before = flow.preview_items(cx);
    assert_eq!(before.len(), 2);

    // Type; the preview waits for 100 ms of no edits (E-4).
    flow.visual(cx).simulate_input("\nAdded");
    assert!(cx.read(|cx| document.read(cx).is_dirty()));
    cx.executor().advance_clock(PARSE_DEBOUNCE / 2);
    cx.run_until_parked();
    // A new edit before the debounce ends drops the waiting parse.
    flow.visual(cx).simulate_input(" text");
    cx.executor()
        .advance_clock(PARSE_DEBOUNCE - Duration::from_millis(10));
    cx.run_until_parked();
    assert_eq!(flow.preview_items(cx), before, "no parse yet");

    cx.executor().advance_clock(Duration::from_millis(10));
    flow.draw(cx);
    let after = flow.preview_items(cx);
    assert_eq!(after.len(), 3, "{after:?}");
    assert!(after[2].contains("Added text"), "{after:?}");
    // The heading item did not change, so it was kept.
    assert_eq!(after[0], before[0]);
}

#[gpui::test]
fn paste_with_crlf_inserts_lf(cx: &mut TestAppContext) {
    let flow = open("a\n", cx);
    flow.keys("cmd-e", cx);
    flow.cursor_to_end(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("p\r\nq\rr".into()));
    flow.keys("cmd-v", cx);
    assert_eq!(flow.editor_text(cx), "a\np\nq\nr");
    // One undo step.
    flow.keys("cmd-z", cx);
    assert_eq!(flow.editor_text(cx), "a\n");
    // Text with no "\r" pastes as usual.
    cx.write_to_clipboard(ClipboardItem::new_string("plain".into()));
    flow.keys("cmd-v", cx);
    assert_eq!(flow.editor_text(cx), "a\nplain");
}

#[gpui::test]
fn read_only_file_has_a_read_only_editor(cx: &mut TestAppContext) {
    let flow = open("a\r\nb\nc\n", cx);
    flow.keys("cmd-e", cx);
    flow.cursor_to_end(cx);
    flow.visual(cx).simulate_input("x");
    cx.write_to_clipboard(ClipboardItem::new_string("p\r\nq".into()));
    flow.keys("cmd-v", cx);
    assert_eq!(flow.editor_text(cx), "a\nb\nc\n");
    let document = flow.document(cx);
    assert!(!cx.read(|cx| document.read(cx).is_dirty()));
}

#[gpui::test]
fn scroll_sync_both_ways(cx: &mut TestAppContext) {
    scroll_sync_both_ways_flow(cx);
}

#[gpui::test]
fn scroll_sync_both_ways_without_measure_all(cx: &mut TestAppContext) {
    measure_only_visible_items(cx);
    scroll_sync_both_ways_flow(cx);
}

fn scroll_sync_both_ways_flow(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    flow.keys("cmd-e", cx);
    let document = flow.document(cx);
    let preview = flow.preview(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let anchor =
        |name: &str, cx: &TestAppContext| cx.read(|cx| preview.read(cx).document().anchors[name]);

    // Preview → editor: the heading "Part 20" at the top of the preview puts
    // its source line at the top of the editor.
    let part_20 = anchor("part-20", cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    flow.draw(cx);
    let line_of = |item: usize, cx: &TestAppContext| {
        cx.read(|cx| preview.read(cx).document().items[item].lines.start)
    };
    let top_line = |cx: &TestAppContext| {
        cx.read(|cx| {
            let editor = editor.read(cx);
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = (-editor.scroll_y_f64() / line_height).round() as usize;
            editor.display_map().display_row_to_buffer_line(row) as u32
        })
    };
    assert_eq!(top_line(cx), line_of(part_20, cx));

    // Editor → preview, after the hold time of the preview as driver.
    cx.executor().advance_clock(SCROLL_DRIVER_HOLD);
    cx.run_until_parked();
    let part_40 = anchor("part-40", cx);
    let line = line_of(part_40, cx);
    // The user scrolls the editor with the wheel.
    let distance = cx.read(|cx| {
        let editor = editor.read(cx);
        let line_height = f64::from(f32::from(editor.line_height().unwrap()));
        let row = editor
            .display_map()
            .buffer_line_to_display_row(line as usize);
        row as f64 * line_height + editor.scroll_y_f64()
    });
    let pane = flow.visual(cx).debug_bounds("editor-pane").unwrap();
    flow.visual(cx).simulate_event(ScrollEvent {
        position: pane.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-(distance as f32)))),
        ..ScrollEvent::default()
    });
    flow.draw(cx);
    flow.draw(cx);
    let top = cx.read(|cx| preview.read(cx).scroll_top());
    assert_eq!(top.item_ix, part_40);
    assert!(top.offset_in_item.abs() < px(1.), "{top:?}");
}

#[gpui::test]
fn scroll_sync_off_in_settings(cx: &mut TestAppContext) {
    let flow = open_with_settings(&long_text(), r#"{"editor": {"scroll_sync": false}}"#, cx);
    flow.keys("cmd-e", cx);
    let preview = flow.preview(cx);
    let document = flow.document(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let part_20 = cx.read(|cx| preview.read(cx).document().anchors["part-20"]);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    assert_eq!(cx.read(|cx| editor.read(cx).scroll_y_f64()), 0.);
}

#[gpui::test]
fn modes_edits_and_scrolls_never_write(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let before = disk_state(&flow.root);
    flow.keys("cmd-e", cx);
    flow.cursor_to_end(cx);
    flow.visual(cx).simulate_input("typed");
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    flow.draw(cx);
    let preview = flow.preview(cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(30, cx));
    flow.draw(cx);
    flow.keys("alt-cmd-e cmd-e", cx);
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    flow.visual(cx).simulate_input(" more");
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    flow.draw(cx);
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn source_mode_does_not_update_the_preview(cx: &mut TestAppContext) {
    let flow = open("# Title\n\nFirst paragraph.\n", cx);
    let document = flow.document(cx);
    document.update_in(&mut flow.visual(cx), |document, window, cx| {
        document.set_mode(ViewMode::Source, window, cx)
    });
    flow.draw(cx);
    flow.cursor_to_end(cx);
    let before = flow.preview_items(cx);
    let words = |cx: &TestAppContext| cx.read(|cx| document.read(cx).word_count(cx));
    assert_eq!(words(cx), Some(3));

    flow.visual(cx).simulate_input("\nTwo more");
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(flow.preview_items(cx), before, "the preview waits");
    // The status bar word count still follows the text.
    assert_eq!(words(cx), Some(5));

    // The preview shows the text when it shows again.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    let after = flow.preview_items(cx);
    assert_eq!(after.len(), 3, "{after:?}");
    assert!(after[2].contains("Two more"), "{after:?}");
    assert_eq!(words(cx), Some(5));
}

#[gpui::test]
fn source_and_read_keep_the_top_line(cx: &mut TestAppContext) {
    source_and_read_keep_the_top_line_flow(cx);
}

#[gpui::test]
fn source_and_read_keep_the_top_line_without_measure_all(cx: &mut TestAppContext) {
    measure_only_visible_items(cx);
    source_and_read_keep_the_top_line_flow(cx);
}

fn source_and_read_keep_the_top_line_flow(cx: &mut TestAppContext) {
    // Scroll sync off: switching modes still keeps the place.
    let flow = open_with_settings(&long_text(), r#"{"editor": {"scroll_sync": false}}"#, cx);
    let document = flow.document(cx);
    let preview = flow.preview(cx);
    let anchor =
        |name: &str, cx: &TestAppContext| cx.read(|cx| preview.read(cx).document().anchors[name]);
    let line_of = |item: usize, cx: &TestAppContext| {
        cx.read(|cx| preview.read(cx).document().items[item].lines.start)
    };
    let set_mode = |mode: ViewMode, cx: &mut TestAppContext| {
        document.update_in(&mut flow.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx)
        });
        flow.draw(cx);
        flow.draw(cx);
    };

    // Read → Source: the editor starts at the preview's top line.
    let part_20 = anchor("part-20", cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);
    set_mode(ViewMode::Source, cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let top_line = |cx: &TestAppContext| {
        cx.read(|cx| {
            let editor = editor.read(cx);
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = (-editor.scroll_y_f64() / line_height).round() as usize;
            editor.display_map().display_row_to_buffer_line(row) as u32
        })
    };
    assert_eq!(top_line(cx), line_of(part_20, cx));

    // Source → Read: the preview starts at the editor's top line.
    let part_40 = anchor("part-40", cx);
    let line = line_of(part_40, cx);
    editor.update(cx, |editor, cx| {
        let line_height = f64::from(f32::from(editor.line_height().unwrap()));
        let row = editor
            .display_map()
            .buffer_line_to_display_row(line as usize);
        editor.set_scroll_y_f64(-(row as f64 * line_height), cx);
    });
    flow.draw(cx);
    set_mode(ViewMode::Read, cx);
    let top = cx.read(|cx| preview.read(cx).scroll_top());
    assert_eq!(top.item_ix, part_40);
    assert!(top.offset_in_item.abs() < px(1.), "{top:?}");
}

#[gpui::test]
fn read_to_split_keeps_the_top_line_with_scroll_sync_off(cx: &mut TestAppContext) {
    read_to_split_keeps_the_top_line_with_scroll_sync_off_flow(cx);
}

#[gpui::test]
fn read_to_split_keeps_the_top_line_with_scroll_sync_off_without_measure_all(
    cx: &mut TestAppContext,
) {
    measure_only_visible_items(cx);
    read_to_split_keeps_the_top_line_with_scroll_sync_off_flow(cx);
}

fn read_to_split_keeps_the_top_line_with_scroll_sync_off_flow(cx: &mut TestAppContext) {
    let flow = open_with_settings(
        &long_text().replace("\n\n", &format!("\n\n{}\n\n", "wrap ".repeat(40))),
        r#"{"editor": {"scroll_sync": false}}"#,
        cx,
    );
    let document = flow.document(cx);
    let preview = flow.preview(cx);
    let set_mode = |mode: ViewMode, cx: &mut TestAppContext| {
        document.update_in(&mut flow.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx)
        });
        flow.draw(cx);
        flow.draw(cx);
    };

    // The first split makes the editor; the next ones use the kept editor,
    // also after it had the full width of Source mode.
    for (name, mode) in [
        ("part-20", ViewMode::SplitVertical),
        ("part-40", ViewMode::SplitVertical),
        ("part-10", ViewMode::Source),
        ("part-30", ViewMode::SplitVertical),
    ] {
        let item = cx.read(|cx| preview.read(cx).document().anchors[name]);
        preview.update(cx, |preview, cx| preview.scroll_to_item(item, cx));
        flow.draw(cx);
        set_mode(mode, cx);
        let line = cx.read(|cx| preview.read(cx).document().items[item].lines.start);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        let top_line = cx.read(|cx| {
            let editor = editor.read(cx);
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = (-editor.scroll_y_f64() / line_height).round() as usize;
            editor.display_map().display_row_to_buffer_line(row) as u32
        });
        assert_eq!(top_line, line, "{name}");
        set_mode(ViewMode::Read, cx);
    }
}

#[gpui::test]
fn mode_cycles_do_not_move_the_place(cx: &mut TestAppContext) {
    mode_cycles_do_not_move_the_place_flow(cx);
}

#[gpui::test]
fn mode_cycles_do_not_move_the_place_without_measure_all(cx: &mut TestAppContext) {
    measure_only_visible_items(cx);
    mode_cycles_do_not_move_the_place_flow(cx);
}

fn mode_cycles_do_not_move_the_place_flow(cx: &mut TestAppContext) {
    // Long lines, so that each width wraps them differently.
    let text = long_text().replace("\n\n", &format!("\n\n{}\n\n", "wrap ".repeat(40)));
    for sync in [false, true] {
        let flow = open_with_settings(
            &text,
            &format!(r#"{{"editor": {{"scroll_sync": {sync}}}}}"#),
            cx,
        );
        let document = flow.document(cx);
        let preview = flow.preview(cx);
        // Start in the middle of a long paragraph.
        let item = cx.read(|cx| preview.read(cx).document().anchors["part-20"]) + 1;
        preview.update(cx, |preview, cx| preview.scroll_to_fraction(item, 0.5, cx));
        flow.draw(cx);
        let preview_line = |cx: &TestAppContext| {
            cx.read(|cx| {
                let preview = preview.read(cx);
                let (item, fraction) = preview.scroll_fraction().unwrap();
                preview
                    .document()
                    .line_at_item_fraction(item, fraction)
                    .unwrap()
            })
        };
        let editor_line = |cx: &TestAppContext| {
            cx.read(|cx| {
                let editor = document.read(cx).editor().unwrap().read(cx);
                let line_height = f64::from(f32::from(editor.line_height().unwrap()));
                let top = -editor.scroll_y_f64() / line_height;
                let display = editor.display_map();
                let line = display.display_row_to_buffer_line(top as usize);
                let rows = display.buffer_line_to_display_row_range(line).unwrap();
                line as f64 + (top - rows.start as f64) / rows.len() as f64
            })
        };
        let start = preview_line(cx);
        for step in 0..16 {
            flow.keys("cmd-e", cx);
            flow.draw(cx);
            flow.draw(cx);
            cx.executor().advance_clock(SCROLL_DRIVER_HOLD);
            flow.draw(cx);
            let mode = flow.mode(cx);
            let mut lines = Vec::new();
            if mode.shows_preview() {
                lines.push(preview_line(cx));
            }
            if mode.shows_editor() {
                lines.push(editor_line(cx));
            }
            for line in lines {
                assert!(
                    (line - start).abs() < 0.5,
                    "sync={sync} step {step} {mode:?}: {line}, start {start}"
                );
            }
        }
    }
}

#[gpui::test]
fn with_scroll_sync_off_the_pane_scrolled_last_decides(cx: &mut TestAppContext) {
    with_scroll_sync_off_the_pane_scrolled_last_decides_flow(cx);
}

#[gpui::test]
fn with_scroll_sync_off_the_pane_scrolled_last_decides_without_measure_all(
    cx: &mut TestAppContext,
) {
    measure_only_visible_items(cx);
    with_scroll_sync_off_the_pane_scrolled_last_decides_flow(cx);
}

fn with_scroll_sync_off_the_pane_scrolled_last_decides_flow(cx: &mut TestAppContext) {
    let flow = open_with_settings(&long_text(), r#"{"editor": {"scroll_sync": false}}"#, cx);
    let document = flow.document(cx);
    let preview = flow.preview(cx);
    let item =
        |name: &str, cx: &TestAppContext| cx.read(|cx| preview.read(cx).document().anchors[name]);
    let line = |name: &str, cx: &TestAppContext| {
        let item = item(name, cx);
        cx.read(|cx| preview.read(cx).document().items[item].lines.start)
    };
    let set_mode = |mode: ViewMode, cx: &mut TestAppContext| {
        document.update_in(&mut flow.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx)
        });
        flow.draw(cx);
        flow.draw(cx);
    };
    let scroll_preview = |name: &str, cx: &mut TestAppContext| {
        let item = item(name, cx);
        preview.update(cx, |preview, cx| preview.scroll_to_item(item, cx));
        flow.draw(cx);
        flow.draw(cx);
    };
    let scroll_editor = |name: &str, cx: &mut TestAppContext| {
        let line = line(name, cx) as usize;
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        editor.update(cx, |editor, cx| {
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = editor.display_map().buffer_line_to_display_row(line);
            editor.set_scroll_y_f64(-(row as f64 * line_height), cx);
        });
        flow.draw(cx);
        flow.draw(cx);
    };
    let editor_line = |cx: &TestAppContext| {
        cx.read(|cx| {
            let editor = document.read(cx).editor().unwrap().read(cx);
            let line_height = f64::from(f32::from(editor.line_height().unwrap()));
            let row = (-editor.scroll_y_f64() / line_height).round() as usize;
            editor.display_map().display_row_to_buffer_line(row) as u32
        })
    };
    let preview_item = |cx: &TestAppContext| cx.read(|cx| preview.read(cx).scroll_top().item_ix);

    // The first time, the editor takes the place of the preview.
    scroll_preview("part-10", cx);
    set_mode(ViewMode::SplitVertical, cx);
    assert_eq!(editor_line(cx), line("part-10", cx));

    // A scroll in Read after the editor was hidden: the editor follows.
    set_mode(ViewMode::Read, cx);
    scroll_preview("part-30", cx);
    set_mode(ViewMode::SplitVertical, cx);
    assert_eq!(editor_line(cx), line("part-30", cx));

    // Only the preview scrolls in the split. Source shows the editor's own
    // line, and Read brings the preview back to where it was.
    scroll_preview("part-40", cx);
    set_mode(ViewMode::Source, cx);
    assert_eq!(editor_line(cx), line("part-30", cx));
    set_mode(ViewMode::Read, cx);
    assert_eq!(preview_item(cx), item("part-40", cx));

    // No scroll in Read: the editor returns to its own line.
    set_mode(ViewMode::SplitVertical, cx);
    assert_eq!(editor_line(cx), line("part-30", cx));
    assert_eq!(preview_item(cx), item("part-40", cx));

    // A scroll in Source: the preview follows the editor.
    set_mode(ViewMode::Source, cx);
    scroll_editor("part-20", cx);
    set_mode(ViewMode::Read, cx);
    assert_eq!(preview_item(cx), item("part-20", cx));
}

#[gpui::test]
fn a_new_tab_in_read_mode_draws_its_content(cx: &mut TestAppContext) {
    // #69: the content of a new tab is hidden until the panes have their
    // place. When the place is set, the document must ask for a new frame,
    // also in Read mode where nothing scrolls. Else the content stays
    // hidden until something else redraws the window (a mouse move).
    let flow = open_without_frame("# Title\n\nText.\n", "{}", cx);
    // The executor loads the file and draws the frames that the app asks
    // for; nothing else draws.
    cx.run_until_parked();
    assert_eq!(flow.mode(cx), ViewMode::Read);
    // A hidden element does not paint its children, so their debug bounds
    // are only there once the content shows.
    assert!(
        flow.visual(cx).debug_bounds("preview-block-0").is_some(),
        "the content shows without a mouse move"
    );
}

/// The Markdown source fixture with every token (issue #49).
fn all_tokens_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/highlight/all-tokens.md");
    fs::read_to_string(path).unwrap()
}

#[gpui::test]
fn highlighting_never_changes_the_text(cx: &mut TestAppContext) {
    // F-11 (issue #49): coloring the source, and turning the colors off and
    // on, changes no byte of the editor text and of the disk.
    let text = all_tokens_text();
    let flow = open(&text, cx);
    let before = disk_state(&flow.root);
    flow.keys("cmd-e", cx);
    assert!(flow.mode(cx).is_split());
    flow.draw(cx);
    let settings = flow._dirs[1].path().join("settings.json");
    for value in [false, true] {
        fs::write(
            &settings,
            format!(r#"{{"editor": {{"markdown_highlighting": {value}}}}}"#),
        )
        .unwrap();
        cx.update(|cx| sprig_ui::SettingsStore::reload(cx).detach());
        flow.draw(cx);
        let on = cx.read(|cx| {
            sprig_ui::SettingsStore::global(cx)
                .settings()
                .editor
                .markdown_highlighting
        });
        assert_eq!(on, value);
    }
    assert_eq!(flow.editor_text(cx).as_bytes(), text.as_bytes());
    let document = flow.document(cx);
    assert!(!cx.read(|cx| document.read(cx).is_dirty()));
    assert_eq!(disk_state(&flow.root), before);
}

/// Settings with both large-file limits at 1 MB (TDD §11.4).
const LARGE_FILE_SETTINGS: &str =
    r#"{"large_files": {"preview_on_save_mb": 1, "plain_source_mb": 1}}"#;

/// A text a little over 1 MB, ending with a line break.
fn large_text() -> String {
    let unit = "# Title\n\nSome *text* here.\n\n";
    let mb = usize::try_from(sprig_settings::BYTES_PER_MB).unwrap();
    unit.repeat(mb / unit.len() + 1)
}

impl Flow {
    pub(crate) fn word_count(&self, cx: &TestAppContext) -> Option<usize> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).word_count(cx))
    }

    fn preview_stale(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).is_preview_stale())
    }

    pub(crate) fn large_file_notice(&self, cx: &TestAppContext) -> Option<&'static str> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).large_file_notice(cx))
    }

    /// Type `text` at the end, and wait longer than the parse debounce.
    pub(crate) fn type_at_end(&self, text: &str, cx: &mut TestAppContext) {
        let document = self.document(cx);
        document.update_in(&mut self.visual(cx), |document, window, cx| {
            document.focus(window, cx)
        });
        self.cursor_to_end(cx);
        self.visual(cx).simulate_input(text);
        cx.executor().advance_clock(PARSE_DEBOUNCE * 2);
        self.draw(cx);
    }
}

#[gpui::test]
fn a_large_file_opens_in_source_mode_and_updates_the_preview_on_save(cx: &mut TestAppContext) {
    // TDD §11.4, issue #49.
    let text = large_text();
    let flow = open_with_settings(&text, LARGE_FILE_SETTINGS, cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(
        flow.large_file_notice(cx),
        Some(sprig_ui::strings::LARGE_FILE_BOTH)
    );
    assert!(flow.visual(cx).debug_bounds("large-file").is_some());
    let words = flow.word_count(cx).unwrap();

    // An edit does not update the preview.
    flow.type_at_end("More words", cx);
    assert!(flow.preview_stale(cx));
    assert_eq!(flow.word_count(cx), Some(words));

    // ⌘R does.
    flow.keys("cmd-r", cx);
    assert!(!flow.preview_stale(cx));
    assert_eq!(flow.word_count(cx), Some(words + 2));

    // And so does a save.
    flow.type_at_end(" again", cx);
    assert!(flow.preview_stale(cx));
    flow.keys("cmd-s", cx);
    assert!(!flow.preview_stale(cx));
    assert_eq!(flow.word_count(cx), Some(words + 3));
    let saved = fs::read_to_string(flow.root.join("doc.md")).unwrap();
    assert!(saved.ends_with("More words again"));

    // The user can still go to Read mode; the preview has the saved text.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    let items = flow.preview_items(cx);
    assert!(items.last().unwrap().contains("More words again"));
}

#[gpui::test]
fn a_small_file_has_no_large_file_notice(cx: &mut TestAppContext) {
    let flow = open_with_settings("# Title\n\nText.\n", LARGE_FILE_SETTINGS, cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert_eq!(flow.large_file_notice(cx), None);
    assert!(flow.visual(cx).debug_bounds("large-file").is_none());
    // The preview updates after each edit, as usual.
    flow.keys("cmd-e", cx);
    flow.type_at_end("\nMore", cx);
    assert!(!flow.preview_stale(cx));
    assert_eq!(flow.word_count(cx), Some(3));
}

#[gpui::test]
fn without_highlighting_the_plain_source_limit_does_nothing(cx: &mut TestAppContext) {
    let settings = r#"{
        "editor": {"markdown_highlighting": false},
        "large_files": {"preview_on_save_mb": 1, "plain_source_mb": 1}
    }"#;
    let flow = open_with_settings(&large_text(), settings, cx);
    assert_eq!(
        flow.large_file_notice(cx),
        Some(sprig_ui::strings::LARGE_FILE_PREVIEW_ON_SAVE)
    );
}

#[gpui::test]
fn a_file_over_the_plain_source_limit_only(cx: &mut TestAppContext) {
    let settings = r#"{"large_files": {"preview_on_save_mb": 5, "plain_source_mb": 1}}"#;
    let flow = open_with_settings(&large_text(), settings, cx);
    // Under the preview limit: Read mode, preview after each edit.
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert_eq!(
        flow.large_file_notice(cx),
        Some(sprig_ui::strings::LARGE_FILE_PLAIN_SOURCE)
    );
}

/// How much the estimated scroll height may differ from the measured one
/// in [`without_measure_all_the_scroll_height_is_estimated`]: the estimate
/// has no line wraps (#67).
const SCROLL_HEIGHT_TOLERANCE: f32 = 0.25;
/// How much the scroll height may change in one scroll step there.
const SCROLL_STEP_HEIGHT_CHANGE: f32 = 0.05;

#[gpui::test]
fn without_measure_all_the_scroll_height_is_estimated(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    let preview = flow.preview(cx);
    let height =
        |cx: &TestAppContext| f32::from(cx.read(|cx| preview.read(cx).max_scroll_offset()));
    // Few items: all are measured, so this is the real height.
    assert!(cx.read(|cx| preview.read(cx).measures_all()));
    let measured = height(cx);
    let near = |estimate: f32| (estimate - measured).abs() < measured * SCROLL_HEIGHT_TOLERANCE;

    // The same document, as if it were large (#67).
    measure_only_visible_items(cx);
    preview.update(cx, |preview, cx| {
        let path = preview.path().unwrap().to_path_buf();
        let doc = preview.document().clone();
        preview.set_document(path, doc, None, cx);
    });
    flow.draw(cx);
    assert!(!cx.read(|cx| preview.read(cx).measures_all()));
    let estimate = height(cx);
    assert!(near(estimate), "estimate {estimate}, measured {measured}");

    // The thumb does not jump while the user scrolls to the end: the items
    // that get measured change the height only a little each step.
    let pane = flow.visual(cx).debug_bounds("preview-list").unwrap();
    let mut last = estimate;
    while cx.read(|cx| preview.read(cx).scroll_top().item_ix)
        < cx.read(|cx| preview.read(cx).document().items.len()) - 1
        && f32::from(pane.size.height) > 0.
    {
        let before = cx.read(|cx| preview.read(cx).scroll_top());
        flow.visual(cx).simulate_event(ScrollEvent {
            position: pane.center(),
            delta: ScrollDelta::Pixels(point(px(0.), -pane.size.height)),
            ..ScrollEvent::default()
        });
        flow.draw(cx);
        let now = height(cx);
        assert!(
            (now - last).abs() < measured * SCROLL_STEP_HEIGHT_CHANGE,
            "{last} → {now}"
        );
        last = now;
        if cx.read(|cx| preview.read(cx).scroll_top()) == before {
            break;
        }
    }

    // A new width: gpui clears the hints; the items get them again in the
    // same frame.
    let window = cx
        .update(|cx| flow.handle.update(cx, |_, window, _| window.bounds().size))
        .unwrap();
    flow.visual(cx)
        .simulate_resize(size(window.width * 0.75, window.height));
    flow.draw(cx);
    let resized = height(cx);
    assert!(
        resized > estimate * (1. - SCROLL_HEIGHT_TOLERANCE),
        "{resized}"
    );
}

#[gpui::test]
fn a_yaml_block_at_the_end_does_not_move_the_open_place(cx: &mut TestAppContext) {
    // #73: a metadata block that is not at the start is not front matter,
    // so it is not the first preview item, and the editor opens at the top.
    let text = format!("{}\n---\ntitle: A\n---\n", large_text());
    let flow = open_with_settings(&text, LARGE_FILE_SETTINGS, cx);
    flow.draw(cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    let document = flow.document(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    assert_eq!(cx.read(|cx| editor.read(cx).scroll_y_f64()), 0.);
    // The preview gets its parse when it shows (#74): its first item is
    // the first block, not the block at the end.
    flow.keys("cmd-e", cx);
    let preview = flow.preview(cx);
    let first = cx.read(|cx| preview.read(cx).document().items[0].lines.start);
    assert_eq!(first, 0);
}

impl Flow {
    /// Draw a frame without running other tasks first: a load that waits
    /// on the background executor stays unfinished.
    fn draw_only(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }

    /// Run the callbacks for the next frame, as the display link does.
    fn next_frame(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap()
        });
    }

    /// Which loading spinners show: pane, tab (#74).
    fn loading_spinners(&self, cx: &TestAppContext) -> [bool; 2] {
        ["loading-spinner", "tab-loading-0"]
            .map(|selector| self.visual(cx).debug_bounds(selector).is_some())
    }

    fn soft_wraps(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).soft_wraps())
    }

    /// Which loading indicators show: pane, tab, status bar (#74).
    fn loading_indicators(&self, cx: &TestAppContext) -> [bool; 3] {
        ["loading", "tab-loading-0", "status-loading"]
            .map(|selector| self.visual(cx).debug_bounds(selector).is_some())
    }
}

#[gpui::test]
fn a_slow_load_shows_the_loading_indicator(cx: &mut TestAppContext) {
    // #74. The test executor runs the load as soon as the test moves its
    // clock, so the delay is 0 here: the frame drawn while the load waits
    // shows the indicator.
    cx.update(|cx| cx.set_global(LoadingIndicatorDelay(Duration::ZERO)));
    let flow = open_without_frame("# Hi\n", "{}", cx);
    // The tab has the file name before the document is there.
    let document = flow.document(cx);
    cx.read(|cx| {
        let document = document.read(cx);
        assert!(document.path().is_none());
        assert_eq!(document.name(), "doc.md");
    });
    flow.draw_only(cx);
    assert_eq!(flow.loading_indicators(cx), [true; 3]);
    assert_eq!(flow.loading_spinners(cx), [true; 2]);

    // The load ends. One frame shows the indicator without the spinners: the
    // first layout of a large file stops all drawing for a short time, and a
    // spinner that stops looks like a hang.
    flow.draw(cx);
    assert!(cx.read(|cx| document.read(cx).path().is_none()));
    assert_eq!(flow.loading_indicators(cx), [true, false, true]);
    assert_eq!(flow.loading_spinners(cx), [false; 2]);

    // The file shows in the next frame: the indicators go away.
    flow.next_frame(cx);
    flow.draw(cx);
    assert!(!cx.read(|cx| document.read(cx).is_loading(cx)));
    assert_eq!(flow.loading_indicators(cx), [false; 3]);
    assert_eq!(flow.preview_items(cx).len(), 1);
}

#[gpui::test]
fn no_loading_indicator_before_the_delay(cx: &mut TestAppContext) {
    let flow = open_without_frame("# Hi\n", "{}", cx);
    cx.executor()
        .advance_clock(sprig_ui::document_view::LOADING_INDICATOR_DELAY / 2);
    flow.draw_only(cx);
    assert_eq!(flow.loading_indicators(cx), [false; 3]);
}

#[gpui::test]
fn a_fast_load_shows_no_loading_indicator(cx: &mut TestAppContext) {
    let flow = open(&long_text(), cx);
    assert_eq!(flow.loading_indicators(cx), [false; 3]);
    cx.executor()
        .advance_clock(sprig_ui::document_view::LOADING_INDICATOR_DELAY * 2);
    flow.draw(cx);
    assert_eq!(flow.loading_indicators(cx), [false; 3]);
}

#[gpui::test]
fn a_large_file_shows_before_its_preview_is_parsed(cx: &mut TestAppContext) {
    // #74: the load does not parse the preview of a file that opens in
    // Source mode; the parse runs after the file shows.
    let flow = open_without_frame(&large_text(), LARGE_FILE_SETTINGS, cx);
    let document = flow.document(cx);
    let shown_unparsed = Rc::new(Cell::new(false));
    let _subscription = cx.update(|cx| {
        let shown_unparsed = shown_unparsed.clone();
        cx.observe(&document, move |document, cx| {
            let document = document.read(cx);
            if document.path().is_some() && document.preview().read(cx).document().items.is_empty()
            {
                shown_unparsed.set(true);
            }
        })
    });
    flow.draw(cx);
    assert!(shown_unparsed.get());
    assert_eq!(flow.mode(cx), ViewMode::Source);
    // The parse ran after: the word count is there.
    assert!(flow.word_count(cx).is_some_and(|words| words > 0));
    assert!(!flow.preview_stale(cx));

    // The preview gets the parse when it shows.
    flow.keys("cmd-e", cx);
    assert!(!flow.preview_items(cx).is_empty());
}

#[gpui::test]
fn a_large_file_has_no_soft_wrap(cx: &mut TestAppContext) {
    // #74: the wrap of all lines of a large file stops all drawing in the
    // first editor layout.
    let flow = open_with_settings(&large_text(), LARGE_FILE_SETTINGS, cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert!(!flow.soft_wraps(cx));
}

#[gpui::test]
fn a_small_file_has_soft_wrap(cx: &mut TestAppContext) {
    let flow = open_with_settings(&long_text(), LARGE_FILE_SETTINGS, cx);
    flow.keys("cmd-e", cx);
    assert!(flow.soft_wraps(cx));
}

#[gpui::test]
fn a_small_file_is_parsed_in_the_load(cx: &mut TestAppContext) {
    let flow = open_without_frame(&long_text(), "{}", cx);
    let document = flow.document(cx);
    let shown_unparsed = Rc::new(Cell::new(false));
    let _subscription = cx.update(|cx| {
        let shown_unparsed = shown_unparsed.clone();
        cx.observe(&document, move |document, cx| {
            let document = document.read(cx);
            if document.path().is_some() && document.preview().read(cx).document().items.is_empty()
            {
                shown_unparsed.set(true);
            }
        })
    });
    flow.draw(cx);
    assert!(!shown_unparsed.get());
}
