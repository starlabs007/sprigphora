//! UI flows of the Markdown commands, list continuation and bracket pairs
//! (issue #52, E-10, E-7): each command through its key is one undo step,
//! Enter continues lists, Tab and ⇧Tab move list items, and no command runs
//! by itself (F-11).

use std::{fs, ops::Range, path::PathBuf};

use gpui::{Focusable as _, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{DocumentView, WorkspaceView, actions::RemoveHeading};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
}

/// Open a workspace with `doc.md` (`bytes`), open the file and show the
/// editor.
fn open(bytes: &[u8], cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), bytes).unwrap();
    cx.update(|cx| init_with(AppPaths::default(), cx));
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let root = fs::canonicalize(dir.path()).unwrap();
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        root,
    };
    let path = flow.path();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    // Read → Split: the editor shows and has the focus.
    flow.keys("cmd-e", cx);
    flow
}

impl Flow {
    fn path(&self) -> PathBuf {
        self.root.join("doc.md")
    }

    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        self.draw(cx);
    }

    fn text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    fn selection(&self, cx: &TestAppContext) -> Range<usize> {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).selected_range()
        })
    }

    fn select(&self, range: Range<usize>, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
    }

    /// Select `range`, press `keys`, and check the text. Then ⌘Z, and check
    /// that one undo gives the old text back.
    fn one_undo_step(&self, range: Range<usize>, keys: &str, want: &str, cx: &mut TestAppContext) {
        let before = self.text(cx);
        self.select(range, cx);
        self.keys(keys, cx);
        assert_eq!(self.text(cx), want, "after {keys}");
        self.keys("cmd-z", cx);
        assert_eq!(self.text(cx), before, "one ⌘Z undoes {keys}");
    }
}

#[gpui::test]
fn each_command_is_one_undo_step(cx: &mut TestAppContext) {
    let flow = open(b"one two\n", cx);
    let word = 4..7;
    let cases = [
        ("cmd-shift-b", "one **two**\n"),
        ("cmd-i", "one *two*\n"),
        ("cmd-shift-c", "one `two`\n"),
        ("cmd-k", "one [two]()\n"),
        ("alt-cmd-2", "## one two\n"),
        ("cmd-shift-8", "- one two\n"),
        ("cmd-shift-7", "1. one two\n"),
        ("cmd-shift-9", "- [ ] one two\n"),
        ("cmd-shift-.", "> one two\n"),
    ];
    for (keys, want) in cases {
        flow.one_undo_step(word.clone(), keys, want, cx);
    }
}

#[gpui::test]
fn a_command_with_no_selection_puts_the_cursor_between_the_markers(cx: &mut TestAppContext) {
    let flow = open(b"ab\n", cx);
    flow.select(1..1, cx);
    flow.keys("cmd-shift-b", cx);
    assert_eq!(flow.text(cx), "a****b\n");
    assert_eq!(flow.selection(cx), 3..3);
    flow.type_text("x", cx);
    assert_eq!(flow.text(cx), "a**x**b\n");
}

#[gpui::test]
fn heading_keys_set_the_level(cx: &mut TestAppContext) {
    let flow = open(b"## Title\n", cx);
    flow.select(4..4, cx);
    flow.keys("alt-cmd-1", cx);
    assert_eq!(flow.text(cx), "# Title\n");
    flow.keys("alt-cmd-0", cx);
    assert_eq!(flow.text(cx), "Title\n");
}

#[gpui::test]
fn enter_continues_lists(cx: &mut TestAppContext) {
    let cases: [(&str, &str); 8] = [
        ("- a", "- a\n- "),
        ("* a", "* a\n* "),
        ("+ a", "+ a\n+ "),
        ("1. a", "1. a\n2. "),
        ("1) a", "1) a\n2) "),
        ("- [x] a", "- [x] a\n- [ ] "),
        ("- a\n  - b", "- a\n  - b\n  - "),
        ("> - a", "> - a\n> - "),
    ];
    for (text, want) in cases {
        let flow = open(text.as_bytes(), cx);
        flow.select(text.len()..text.len(), cx);
        flow.keys("enter", cx);
        assert_eq!(flow.text(cx), want, "Enter after {text:?}");
        flow.keys("cmd-z", cx);
        assert_eq!(flow.text(cx), text, "one ⌘Z undoes Enter after {text:?}");
    }
}

#[gpui::test]
fn enter_on_an_empty_item_ends_the_list(cx: &mut TestAppContext) {
    let flow = open(b"- a", cx);
    flow.select(3..3, cx);
    flow.keys("enter", cx);
    flow.keys("enter", cx);
    assert_eq!(flow.text(cx), "- a\n");
    flow.type_text("b", cx);
    assert_eq!(flow.text(cx), "- a\nb");
}

#[gpui::test]
fn enter_outside_a_list_keeps_the_indent(cx: &mut TestAppContext) {
    let flow = open(b"  text", cx);
    flow.select(6..6, cx);
    flow.keys("enter", cx);
    assert_eq!(flow.text(cx), "  text\n  ");
}

#[gpui::test]
fn tab_and_shift_tab_move_a_list_item(cx: &mut TestAppContext) {
    let flow = open(b"- a\n- b", cx);
    flow.one_undo_step(7..7, "tab", "- a\n  - b", cx);
    flow.select(7..7, cx);
    flow.keys("tab", cx);
    assert_eq!(flow.selection(cx), 9..9, "the cursor moves with the item");
    flow.keys("shift-tab", cx);
    assert_eq!(flow.text(cx), "- a\n- b");
}

#[gpui::test]
fn brackets_close_as_pairs_but_not_emphasis_or_quotes(cx: &mut TestAppContext) {
    let flow = open(b"", cx);
    flow.select(0..0, cx);
    flow.type_text("(", cx);
    assert_eq!(flow.text(cx), "()");
    flow.type_text(")", cx);
    assert_eq!(flow.text(cx), "()", "typing the closer steps over it");
    for c in ["*", "_", "\"", "'", "`"] {
        flow.type_text(c, cx);
    }
    assert_eq!(flow.text(cx), "()*_\"'`");
}

#[gpui::test]
fn an_open_bracket_adds_no_indent_on_enter(cx: &mut TestAppContext) {
    // Four spaces would make a code block in Markdown.
    let flow = open(b"see (", cx);
    flow.select(5..5, cx);
    flow.keys("enter", cx);
    assert_eq!(flow.text(cx), "see (\n");
}

/// CRLF: the commands put no `"\r"` in the buffer, and a save keeps CRLF
/// (C-7, F-11).
#[gpui::test]
fn commands_in_a_crlf_document_keep_its_line_endings(cx: &mut TestAppContext) {
    let flow = open(b"- a\r\nb\r\n", cx);
    assert_eq!(flow.text(cx), "- a\nb\n");
    flow.select(3..3, cx);
    flow.keys("enter", cx);
    flow.type_text("x", cx);
    flow.select(8..9, cx);
    flow.keys("cmd-shift-b", cx);
    assert_eq!(flow.text(cx), "- a\n- x\n**b**\n");
    flow.keys("cmd-s", cx);
    assert_eq!(
        fs::read(flow.path()).unwrap(),
        b"- a\r\n- x\r\n**b**\r\n".to_vec()
    );
}

/// F-11: no command runs by itself. Opening a file with lists, an edit and
/// its undo, and a save change no bytes.
#[gpui::test]
fn opening_and_saving_a_list_file_changes_no_bytes(cx: &mut TestAppContext) {
    let bytes = b"* a\n  + b\n1) c\n- [ ] d\n> - e\n\n```\n- f\n```\n".to_vec();
    let flow = open(&bytes, cx);
    assert_eq!(flow.text(cx).as_bytes(), bytes.as_slice());
    let end = bytes.len();
    flow.select(end..end, cx);
    flow.type_text("x", cx);
    flow.keys("cmd-z", cx);
    flow.keys("cmd-s", cx);
    assert_eq!(fs::read(flow.path()).unwrap(), bytes);
}

#[gpui::test]
fn line_commands_over_many_lines_and_tab_with_children_are_one_undo_step(cx: &mut TestAppContext) {
    let flow = open(b"a\nb\nc\n", cx);
    flow.one_undo_step(0..5, "cmd-shift-7", "1. a\n2. b\n3. c\n", cx);
    flow.one_undo_step(0..5, "cmd-shift-.", "> a\n> b\n> c\n", cx);
    let flow = open(b"- a\n- b\n  - c\n", cx);
    flow.one_undo_step(7..7, "tab", "- a\n  - b\n    - c\n", cx);
}

#[gpui::test]
fn tab_on_a_first_item_changes_nothing(cx: &mut TestAppContext) {
    let flow = open(b"- ab", cx);
    flow.select(3..3, cx);
    flow.keys("tab", cx);
    assert_eq!(flow.text(cx), "- ab", "no spaces in the item text");
}

#[gpui::test]
fn shift_enter_in_a_list_is_a_plain_new_line(cx: &mut TestAppContext) {
    let flow = open(b"- a", cx);
    flow.select(3..3, cx);
    flow.keys("shift-enter", cx);
    assert_eq!(flow.text(cx), "- a\n");
}

#[gpui::test]
fn commands_do_not_change_a_read_only_document(cx: &mut TestAppContext) {
    // Mixed line endings: the document opens read-only (C-5).
    let flow = open(b"- a\r\nb\n", cx);
    let read_only = flow.document(cx).read_with(cx, |d, _| d.is_read_only());
    assert!(read_only);
    let before = flow.text(cx);
    for keys in ["cmd-shift-b", "alt-cmd-1", "cmd-shift-8", "cmd-shift-."] {
        flow.select(0..3, cx);
        flow.keys(keys, cx);
    }
    flow.select(3..3, cx);
    flow.keys("enter", cx);
    flow.keys("tab", cx);
    assert_eq!(flow.text(cx), before);
}

#[gpui::test]
fn enter_while_an_input_method_composes_is_not_a_list_enter(cx: &mut TestAppContext) {
    let flow = open(b"- a", cx);
    flow.select(3..3, cx);
    let document = flow.document(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let mut visual = VisualTestContext::from_window(flow.handle, cx);
    visual.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            use gpui::EntityInputHandler as _;
            editor.replace_and_mark_text_in_range(None, "b", None, window, cx);
            assert!(editor.is_composing());
        });
    });
    flow.keys("enter", cx);
    assert!(
        !flow.text(cx).contains("\n- "),
        "no new list item while composing: {:?}",
        flow.text(cx)
    );
}

/// CRLF: every command keeps the buffer free of `"\r"`, and a save writes
/// CRLF (C-7, F-11).
#[gpui::test]
fn every_command_in_a_crlf_document_keeps_crlf(cx: &mut TestAppContext) {
    let flow = open(b"a\r\nb\r\n", cx);
    for keys in [
        "cmd-i",
        "cmd-shift-c",
        "cmd-k",
        "alt-cmd-3",
        "cmd-shift-8",
        "cmd-shift-7",
        "cmd-shift-9",
        "cmd-shift-.",
    ] {
        let len = flow.text(cx).len();
        flow.select(0..len, cx);
        flow.keys(keys, cx);
        assert!(!flow.text(cx).contains('\r'), "after {keys}");
    }
    flow.keys("cmd-s", cx);
    let saved = String::from_utf8(fs::read(flow.path()).unwrap()).unwrap();
    assert_eq!(saved.matches("\r\n").count(), saved.matches('\n').count());
    assert_eq!(saved.replace("\r\n", "\n"), flow.text(cx));
}

/// F-11 with CRLF: open and save with no edit writes nothing new.
#[gpui::test]
fn opening_and_saving_a_crlf_list_file_changes_no_bytes(cx: &mut TestAppContext) {
    let bytes = b"- a\r\n  1. b\r\n> - [x] c\r\n".to_vec();
    let flow = open(&bytes, cx);
    flow.keys("cmd-s", cx);
    assert_eq!(fs::read(flow.path()).unwrap(), bytes);
}

impl Flow {
    /// Whether Remove Heading is enabled (the menu item and ⌥⌘0).
    fn can_remove_heading(&self, cx: &mut TestAppContext) -> bool {
        self.draw(cx);
        VisualTestContext::from_window(self.handle, cx)
            .update(|window, cx| window.is_action_available(&RemoveHeading, cx))
    }
}

#[gpui::test]
fn remove_heading_is_enabled_only_on_heading_lines(cx: &mut TestAppContext) {
    let flow = open(b"# Title\ntext\n#tag\n", cx);
    flow.select(2..2, cx);
    assert!(flow.can_remove_heading(cx), "on a heading");
    flow.select(9..9, cx);
    assert!(!flow.can_remove_heading(cx), "on a plain line");
    flow.select(14..14, cx);
    assert!(!flow.can_remove_heading(cx), "`#tag` is no heading");
    flow.select(0..13, cx);
    assert!(flow.can_remove_heading(cx), "a selection with a heading");
    flow.select(8..13, cx);
    assert!(!flow.can_remove_heading(cx), "a selection without one");
    // A selection that ends at the heading's line start does not take it.
    let flow = open(b"text\n# Title\n", cx);
    flow.select(0..5, cx);
    assert!(!flow.can_remove_heading(cx));
    // After the command, the line is no heading: disabled again.
    flow.select(7..7, cx);
    assert!(flow.can_remove_heading(cx));
    flow.keys("alt-cmd-0", cx);
    assert_eq!(flow.text(cx), "text\nTitle\n");
    assert!(!flow.can_remove_heading(cx));
}

#[gpui::test]
fn remove_heading_is_disabled_in_a_read_only_document(cx: &mut TestAppContext) {
    // Mixed line endings: read-only (C-5).
    let flow = open(b"# a\r\nb\n", cx);
    flow.select(2..2, cx);
    assert!(!flow.can_remove_heading(cx));
}

/// With the focus in the find field, the Format keys, Enter and Tab do
/// not change the editor text (the editor pane also holds the find bar).
#[gpui::test]
fn format_keys_in_the_find_field_leave_the_editor_alone(cx: &mut TestAppContext) {
    let flow = open(b"- one two\n", cx);
    flow.select(2..5, cx);
    flow.keys("cmd-f", cx);
    let document = flow.document(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let editor_focused = |cx: &mut TestAppContext| {
        VisualTestContext::from_window(flow.handle, cx)
            .update(|window, cx| editor.read(cx).focus_handle(cx).is_focused(window))
    };
    assert!(!editor_focused(cx), "the find field has the focus");
    for keys in [
        "cmd-shift-b",
        "cmd-i",
        "cmd-shift-c",
        "cmd-k",
        "alt-cmd-1",
        "alt-cmd-0",
        "cmd-shift-8",
        "cmd-shift-7",
        "cmd-shift-9",
        "cmd-shift-.",
        "enter",
        "tab",
        "shift-tab",
    ] {
        flow.keys(keys, cx);
        assert_eq!(flow.text(cx), "- one two\n", "after {keys}");
    }
}

/// A `#` comment in fenced code is no heading (#80 review).
#[gpui::test]
fn remove_heading_leaves_fenced_code(cx: &mut TestAppContext) {
    let text = "```bash\n# install\n```\n";
    let flow = open(text.as_bytes(), cx);
    // The selection holds the fence: disabled.
    flow.select(0..text.len(), cx);
    assert!(!flow.can_remove_heading(cx));
    // The cursor on the comment only: the fence above is not seen, so it is
    // enabled (TDD §7.1), but the command changes nothing.
    flow.select(10..10, cx);
    assert!(flow.can_remove_heading(cx));
    flow.keys("alt-cmd-0", cx);
    assert_eq!(flow.text(cx), text);
}
