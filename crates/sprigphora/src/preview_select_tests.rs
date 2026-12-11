//! Select text in the preview and copy it as plain text (V1.0-07 #166,
//! E-14, TDD §9.1): drag, double-click, triple-click, shift-click, a drag
//! past the edge, ⌘A and ⌘C (also of blocks that are not measured), links,
//! the split modes, ⌘F with a preview selection, and no change to the
//! buffer or the file (F-11).

use std::{fs, path::PathBuf, time::Duration};

use gpui::{
    Bounds, Entity, Focusable as _, Modifiers, MouseButton, MouseDownEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px,
};
use gpui_kit::AnyWindowHandle;
use gpui_kit::component::input::{Copy, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use sprig_ui::{
    DocumentView, ViewMode, WorkspaceView,
    document_view::PARSE_DEBOUNCE,
    preview::{MeasureAllLimit, PreviewView},
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

const TWO_BLOCKS: &str = "Alpha beta gamma.\n\nSecond block here.\n";
/// A document with front matter (open at the start) and a paragraph.
const FRONT_MATTER: &str = "---\ntitle: Notes\n---\n\nAlpha beta.\n";
/// What the clipboard holds before a ⌘C that must not change it.
const CLIPBOARD_BEFORE: &str = "before";

struct Flow {
    dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    path: PathBuf,
}

/// Open a workspace with `doc.md` (`bytes`) and open the file, in Read
/// mode. With `measure_all_limit`, the preview measures all items only up
/// to that count (#67).
fn open_with(bytes: &[u8], measure_all_limit: Option<usize>, cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), bytes).unwrap();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: None,
    };
    cx.update(|cx| init_with(paths, cx));
    if let Some(limit) = measure_all_limit {
        cx.update(|cx| cx.set_global(MeasureAllLimit(limit)));
    }
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let path = fs::canonicalize(dir.path()).unwrap().join("doc.md");
    let flow = Flow {
        dir,
        handle,
        view,
        path,
    };
    let path = flow.path.clone();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    flow
}

fn open(bytes: &str, cx: &mut TestAppContext) -> Flow {
    open_with(bytes.as_bytes(), None, cx)
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|cx| {
                self.handle
                    .update(cx, |_, window, cx| window.render_frame(cx))
                    .unwrap()
            });
        }
        cx.run_until_parked();
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn preview(&self, cx: &TestAppContext) -> Entity<PreviewView> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).preview().clone())
    }

    fn mode(&self, cx: &TestAppContext) -> ViewMode {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).mode())
    }

    fn set_mode(&self, mode: ViewMode, cx: &mut TestAppContext) {
        let document = self.document(cx);
        document.update_in(&mut self.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx);
        });
        self.draw(cx);
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    /// The bounds of the content of block `ix` of the preview.
    fn block(&self, ix: usize, cx: &TestAppContext) -> Bounds<Pixels> {
        let selector: &'static str = Box::leak(format!("preview-block-{ix}").into_boxed_str());
        self.visual(cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("block {ix} is drawn"))
    }

    /// A point on the first line of block `ix`, just right of its start.
    fn start_of(&self, ix: usize, cx: &TestAppContext) -> Point<Pixels> {
        let block = self.block(ix, cx);
        block.origin + point(px(1.), px(4.))
    }

    /// A point on the last line of block `ix`, right of its text.
    fn end_of(&self, ix: usize, cx: &TestAppContext) -> Point<Pixels> {
        let block = self.block(ix, cx);
        point(block.right() - px(1.), block.bottom() - px(4.))
    }

    /// A press with `clicks` clicks at `at`, and the release.
    fn click(
        &self,
        at: Point<Pixels>,
        clicks: usize,
        modifiers: Modifiers,
        cx: &mut TestAppContext,
    ) {
        let mut visual = self.visual(cx);
        visual.simulate_event(MouseDownEvent {
            position: at,
            modifiers,
            button: MouseButton::Left,
            click_count: clicks,
            first_mouse: false,
        });
        visual.simulate_mouse_up(at, MouseButton::Left, modifiers);
        self.draw(cx);
    }

    /// Press at `from`, drag to `to` and release there.
    fn drag(&self, from: Point<Pixels>, to: Point<Pixels>, cx: &mut TestAppContext) {
        let mut visual = self.visual(cx);
        visual.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        self.draw(cx);
        let mut visual = self.visual(cx);
        visual.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        self.draw(cx);
        let mut visual = self.visual(cx);
        visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        self.draw(cx);
    }

    /// The selected text, as copy gives it.
    fn selected(&self, cx: &TestAppContext) -> Option<String> {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).selected_text())
    }

    /// ⌘C, then the text on the clipboard. The clipboard has only text.
    fn copy(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        self.keys("cmd-c", cx);
        let item = cx.read_from_clipboard()?;
        assert_eq!(item.entries().len(), 1, "the clipboard has only text");
        item.text()
    }

    fn preview_focused(&self, cx: &mut TestAppContext) -> bool {
        let preview = self.preview(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    preview.read(cx).focus_handle(cx).is_focused(window)
                })
                .unwrap()
        })
    }

    /// The selection, in bytes of the preview text.
    fn selection(&self, cx: &TestAppContext) -> Option<(usize, usize)> {
        let preview = self.preview(cx);
        cx.read(|cx| {
            let selection = preview.read(cx).selection()?;
            Some((selection.anchor, selection.head))
        })
    }

    /// The length of the preview text.
    fn text_len(&self, cx: &TestAppContext) -> usize {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).find_text().len())
    }

    /// Type `text` at the start of the editor, and wait for the parse.
    fn type_in_editor(&self, text: &str, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.set_selected_range(0..0, cx);
                        editor.focus(window, cx);
                    })
                })
                .unwrap()
        });
        self.draw(cx);
        self.visual(cx).simulate_input(text);
        cx.executor().advance_clock(PARSE_DEBOUNCE);
        self.draw(cx);
    }

    fn editor_text(&self, cx: &TestAppContext) -> Option<String> {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor()?;
            Some(editor.read(cx).text().to_string())
        })
    }
}

#[gpui::test]
fn drag_selects_in_a_block_and_across_blocks(cx: &mut TestAppContext) {
    let flow = open(TWO_BLOCKS, cx);
    assert_eq!(flow.selected(cx), None, "no selection at the start");

    // In one block.
    flow.drag(flow.start_of(0, cx), flow.end_of(0, cx), cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("Alpha beta gamma."));

    // Across blocks: a blank line between them.
    flow.drag(flow.start_of(0, cx), flow.end_of(1, cx), cx);
    assert_eq!(
        flow.selected(cx).as_deref(),
        Some("Alpha beta gamma.\n\nSecond block here.")
    );
    assert!(
        flow.preview_focused(cx),
        "Read mode: the preview has the focus"
    );
    assert_eq!(
        flow.copy(cx).as_deref(),
        Some("Alpha beta gamma.\n\nSecond block here.")
    );

    // Upward from the end: the same text.
    flow.drag(flow.end_of(1, cx), flow.start_of(0, cx), cx);
    assert_eq!(
        flow.selected(cx).as_deref(),
        Some("Alpha beta gamma.\n\nSecond block here.")
    );
}

#[gpui::test]
fn double_triple_and_shift_click(cx: &mut TestAppContext) {
    let flow = open(TWO_BLOCKS, cx);
    flow.click(flow.start_of(0, cx), 2, Modifiers::none(), cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("Alpha"));

    flow.click(flow.start_of(1, cx), 3, Modifiers::none(), cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("Second block here."));

    // A plain click clears the selection; a shift-click extends from it.
    flow.click(flow.start_of(0, cx), 1, Modifiers::none(), cx);
    assert_eq!(flow.selected(cx), None);
    flow.click(flow.end_of(1, cx), 1, Modifiers::shift(), cx);
    assert_eq!(
        flow.selected(cx).as_deref(),
        Some("Alpha beta gamma.\n\nSecond block here.")
    );
}

#[gpui::test]
fn a_drag_past_the_bottom_scrolls_and_extends(cx: &mut TestAppContext) {
    let doc: String = (0..200).map(|ix| format!("Paragraph {ix}.\n\n")).collect();
    let flow = open(&doc, cx);
    let preview = flow.preview(cx);
    let view_bottom = cx.read(|cx| preview.read(cx).document().items.len());
    assert_eq!(view_bottom, 200);

    let start = flow.start_of(0, cx);
    let mut visual = flow.visual(cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    flow.draw(cx);
    // Far below the window: the view scrolls while the button is down.
    let below = point(start.x, px(5_000.));
    let mut visual = flow.visual(cx);
    visual.simulate_mouse_move(below, MouseButton::Left, Modifiers::none());
    flow.draw(cx);
    let before = cx.read(|cx| preview.read(cx).scroll_offset());
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(16));
        flow.draw(cx);
    }
    let after = cx.read(|cx| preview.read(cx).scroll_offset());
    assert!(after > before, "the view scrolls: {before:?} → {after:?}");
    let selected = flow.selected(cx).unwrap();
    assert!(selected.starts_with("Paragraph 0."), "{selected:?}");
    let top = cx.read(|cx| preview.read(cx).scroll_top().item_ix);
    assert!(
        selected.contains(&format!("Paragraph {top}.")),
        "the selection follows the view: top {top}, {selected:?}"
    );

    // Up: the scroll stops.
    let mut visual = flow.visual(cx);
    visual.simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    flow.draw(cx);
    let stopped = cx.read(|cx| preview.read(cx).scroll_offset());
    cx.executor().advance_clock(Duration::from_millis(200));
    flow.draw(cx);
    assert_eq!(cx.read(|cx| preview.read(cx).scroll_offset()), stopped);
}

#[gpui::test]
fn select_all_copies_all_blocks_also_not_measured(cx: &mut TestAppContext) {
    let mut doc =
        String::from("# Title\n\n- [x] done\n- open\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n");
    for ix in 0..300 {
        doc.push_str(&format!("Paragraph **{ix}**.\n\n"));
    }
    doc.push_str("```\nlast\n```\n");
    // A low limit: the preview measures only the visible blocks.
    let flow = open_with(doc.as_bytes(), Some(10), cx);
    let preview = flow.preview(cx);
    assert!(!cx.read(|cx| preview.read(cx).measures_all()));

    flow.click(flow.start_of(0, cx), 1, Modifiers::none(), cx);
    flow.keys("cmd-a", cx);
    let copied = flow.copy(cx).expect("text on the clipboard");
    assert!(
        copied.starts_with("Title\n\n[x] done\n- open\n\nA\tB\n1\t2\n\nParagraph 0.\n\n"),
        "{copied:?}"
    );
    assert!(copied.ends_with("Paragraph 299.\n\nlast"), "{copied:?}");
}

#[gpui::test]
fn edit_menu_copy_and_select_all_work_in_the_preview(cx: &mut TestAppContext) {
    let flow = open(TWO_BLOCKS, cx);
    flow.click(flow.start_of(0, cx), 1, Modifiers::none(), cx);
    let available = cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| {
                window.is_action_available(&Copy, cx) && window.is_action_available(&SelectAll, cx)
            })
            .unwrap()
    });
    assert!(available, "Edit ▸ Copy and Select All are enabled");
    // The menu items dispatch the actions to the focused preview.
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(SelectAll), cx)
            })
            .unwrap()
    });
    flow.draw(cx);
    assert_eq!(
        flow.selected(cx).as_deref(),
        Some("Alpha beta gamma.\n\nSecond block here.")
    );
}

#[gpui::test]
fn links_open_with_command_click_and_a_plain_click_clears(cx: &mut TestAppContext) {
    let flow = open("[link](https://example.com) and text\n\nOther.\n", cx);
    // A click gives the preview the focus, for ⌘A.
    flow.click(flow.start_of(1, cx), 1, Modifiers::none(), cx);
    flow.keys("cmd-a", cx);
    assert!(flow.selected(cx).is_some());

    let on_link = flow.start_of(0, cx);
    flow.click(on_link, 1, Modifiers::none(), cx);
    assert_eq!(
        flow.selected(cx),
        None,
        "a plain click clears the selection"
    );
    assert_eq!(
        cx.opened_url(),
        None,
        "a plain click does not open the link"
    );

    flow.click(on_link, 1, Modifiers::command(), cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
}

#[gpui::test]
fn split_modes_select_and_copy_with_no_change(cx: &mut TestAppContext) {
    let flow = open(TWO_BLOCKS, cx);
    let disk = fs::read(&flow.path).unwrap();
    for mode in [ViewMode::SplitVertical, ViewMode::SplitHorizontal] {
        flow.set_mode(mode, cx);
        let text = flow.editor_text(cx);
        assert!(text.is_some(), "the editor shows in {mode:?}");

        // A plain click leaves the focus where it is.
        flow.click(flow.start_of(0, cx), 1, Modifiers::none(), cx);
        assert!(
            !flow.preview_focused(cx),
            "{mode:?}: a click does not take it"
        );

        // A drag selects and takes the focus, so ⌘C copies the preview.
        flow.drag(flow.start_of(0, cx), flow.end_of(1, cx), cx);
        assert!(flow.preview_focused(cx), "{mode:?}: a drag takes the focus");
        assert_eq!(
            flow.copy(cx).as_deref(),
            Some("Alpha beta gamma.\n\nSecond block here.")
        );
        flow.keys("cmd-a", cx);
        assert_eq!(flow.mode(cx), mode, "the mode does not change");
        assert_eq!(
            flow.editor_text(cx),
            text,
            "F-11: the buffer does not change"
        );
    }
    assert_eq!(
        fs::read(&flow.path).unwrap(),
        disk,
        "F-11: the file does not change"
    );
    assert!(flow.dir.path().exists());
}

#[gpui::test]
fn command_f_puts_the_preview_selection_in_the_find_field(cx: &mut TestAppContext) {
    let flow = open(TWO_BLOCKS, cx);
    flow.click(flow.start_of(1, cx), 2, Modifiers::none(), cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("Second"));
    flow.keys("cmd-f", cx);
    let document = flow.document(cx);
    let bar = cx
        .read(|cx| document.read(cx).find_bar().cloned())
        .expect("the find bar is open");
    assert_eq!(cx.read(|cx| bar.read(cx).query().text.clone()), "Second");
}

#[gpui::test]
fn a_press_on_a_control_keeps_the_selection(cx: &mut TestAppContext) {
    // Review of #192: the front matter header is a control, not text.
    let flow = open(FRONT_MATTER, cx);
    flow.click(flow.start_of(1, cx), 1, Modifiers::none(), cx);
    flow.keys("cmd-a", cx);
    let all = Some((0, flow.text_len(cx)));
    assert_eq!(flow.selection(cx), all);

    let header = flow
        .visual(cx)
        .debug_bounds("front-matter-header")
        .expect("the front matter header is drawn");
    flow.click(header.center(), 1, Modifiers::none(), cx);
    let preview = flow.preview(cx);
    assert!(
        !cx.read(|cx| preview.read(cx).front_matter_open()),
        "the click collapses the front matter"
    );
    assert_eq!(flow.selection(cx), all, "the selection does not change");
}

#[gpui::test]
fn a_selection_with_no_text_does_not_copy(cx: &mut TestAppContext) {
    // Review of #192: a selection of only collapsed front matter gives no
    // text; ⌘C keeps the clipboard and ⌘F keeps its query.
    let flow = open(FRONT_MATTER, cx);
    flow.click(flow.start_of(1, cx), 1, Modifiers::none(), cx);
    let preview = flow.preview(cx);
    preview.update(cx, |preview, cx| preview.toggle_front_matter(cx));
    let hidden = cx
        .read(|cx| preview.read(cx).find_hidden())
        .expect("the front matter is collapsed");
    preview.update(cx, |preview, cx| {
        preview.set_selection(hidden.start, hidden.end, cx)
    });
    flow.draw(cx);
    assert_eq!(flow.selected(cx), None);

    cx.write_to_clipboard(gpui::ClipboardItem::new_string(CLIPBOARD_BEFORE.to_owned()));
    flow.keys("cmd-c", cx);
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(CLIPBOARD_BEFORE)
    );
}

#[gpui::test]
fn select_all_stays_all_after_an_edit(cx: &mut TestAppContext) {
    // Review of #192: in a split mode, ⌘A in the preview, then an edit
    // that adds a block: the selection is all the new text.
    let flow = open(TWO_BLOCKS, cx);
    flow.set_mode(ViewMode::SplitVertical, cx);
    flow.drag(flow.start_of(0, cx), flow.end_of(1, cx), cx);
    flow.keys("cmd-a", cx);
    assert_eq!(flow.selection(cx), Some((0, flow.text_len(cx))));

    flow.type_in_editor("New block.\n\n", cx);
    assert_eq!(flow.selection(cx), Some((0, flow.text_len(cx))));
    assert_eq!(
        flow.selected(cx).as_deref(),
        Some("New block.\n\nAlpha beta gamma.\n\nSecond block here.")
    );
}
