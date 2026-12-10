//! UI flows of find and replace (issue #51, E-8, TDD §7.1): ⌘F, `n/total`
//! and the current match, ⌘G with wrap, replace one, replace all as one
//! undo step, a read-only file, edits while the bar is open, and F-11 (find
//! never changes the buffer or the file).

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext};
use gpui_kit::AnyWindowHandle;
use gpui_kit::test::TestWindowExt as _;
use sprig_ui::{
    DocumentView, FindBar, FindOption, ViewMode, WorkspaceView, find_bar::FIND_BACKGROUND_BYTES,
    strings,
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

const TEXT: &str = "foo bar foo baz foo\n";

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    path: PathBuf,
}

/// Open a workspace with `doc.md` (`bytes`), open the file and go from
/// Read mode to Split V (⌘E), so the editor has the focus and ⌘F searches
/// it. Find in Read mode is in `preview_find_tests`.
fn open(bytes: &[u8], cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), bytes).unwrap();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: None,
    };
    cx.update(|cx| init_with(paths, cx));
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let path = fs::canonicalize(dir.path()).unwrap().join("doc.md");
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        path,
    };
    let path = flow.path.clone();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    flow.keys("cmd-e", cx);
    flow
}

impl Flow {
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

    fn bar(&self, cx: &TestAppContext) -> Option<Entity<FindBar>> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).find_bar().cloned())
    }

    fn open_bar(&self, cx: &TestAppContext) -> Entity<FindBar> {
        self.bar(cx).expect("the find bar is open")
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        self.visual(cx).simulate_input(text);
        self.draw(cx);
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    fn editor_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    fn selection(&self, cx: &TestAppContext) -> std::ops::Range<usize> {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).selected_range()
        })
    }

    fn status(&self, cx: &TestAppContext) -> Option<String> {
        let bar = self.open_bar(cx);
        cx.read(|cx| bar.read(cx).status())
    }

    fn query_text(&self, cx: &TestAppContext) -> String {
        let bar = self.open_bar(cx);
        cx.read(|cx| bar.read(cx).query_input().read(cx).value().to_string())
    }

    fn query_focused(&self, cx: &mut TestAppContext) -> bool {
        let bar = self.open_bar(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    bar.read(cx)
                        .query_input()
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                })
                .unwrap()
        })
    }

    fn editor_focused(&self, cx: &mut TestAppContext) -> bool {
        let document = self.document(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    let editor = document.read(cx).editor().unwrap();
                    editor.read(cx).focus_handle(cx).is_focused(window)
                })
                .unwrap()
        })
    }

    /// Focus the editor and put the cursor at byte `offset`.
    fn focus_editor_at(&self, offset: usize, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.set_selected_range(offset..offset, cx);
                        editor.focus(window, cx);
                    })
                })
                .unwrap()
        });
        self.draw(cx);
    }

    /// Focus the editor and select `range` (bytes).
    fn select_in_editor(&self, range: std::ops::Range<usize>, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.set_selected_range(range, cx);
                        editor.focus(window, cx);
                    })
                })
                .unwrap()
        });
        self.draw(cx);
    }

    /// ⌘F, then type `query` in the find field.
    fn find(&self, query: &str, cx: &mut TestAppContext) {
        self.keys("cmd-f", cx);
        self.type_text(query, cx);
    }

    fn update_bar(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut FindBar, &mut gpui::Window, &mut gpui::Context<FindBar>),
    ) {
        let bar = self.open_bar(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    bar.update(cx, |bar, cx| f(bar, window, cx))
                })
                .unwrap()
        });
        self.draw(cx);
    }

    fn file_bytes(&self) -> Vec<u8> {
        fs::read(Path::new(&self.path)).unwrap()
    }
}

#[gpui::test]
fn find_shows_count_and_current_match(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    assert_eq!(
        flow.document(cx).read_with(cx, |d, _| d.mode()),
        ViewMode::SplitVertical
    );

    // ⌘F with the focus in the editor searches the editor. The mode stays.
    flow.keys("cmd-f", cx);
    assert_eq!(
        flow.document(cx).read_with(cx, |d, _| d.mode()),
        ViewMode::SplitVertical
    );
    let bar = flow.open_bar(cx);
    assert!(!cx.read(|cx| bar.read(cx).searches_preview()));
    assert!(flow.shows("find-bar", cx));
    assert!(flow.query_focused(cx));
    assert_eq!(flow.status(cx), None, "no query, no count");

    flow.type_text("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    assert_eq!(flow.selection(cx), 0..3);
    assert!(flow.shows("find-status", cx));

    flow.type_text("x", cx);
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_NO_RESULTS));
}

#[gpui::test]
fn next_and_previous_wrap(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));

    // ⏎ in the find field, and ⌘G.
    flow.keys("enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert_eq!(flow.selection(cx), 8..11);
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("3/3"));
    flow.keys("cmd-g", cx);
    assert_eq!(
        flow.status(cx).as_deref(),
        Some("1/3"),
        "wraps to the first"
    );
    assert_eq!(flow.selection(cx), 0..3);

    // ⇧⏎ and ⌘⇧G go back, with wrap.
    flow.keys("shift-enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("3/3"));
    flow.keys("cmd-shift-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));

    // ⌘G from the editor: the first match at or after the cursor.
    flow.focus_editor_at(5, cx);
    flow.keys("cmd-g", cx);
    assert_eq!(flow.selection(cx), 8..11);
    assert!(flow.editor_focused(cx), "the focus stays in the editor");
}

#[gpui::test]
fn options_and_bad_regex(cx: &mut TestAppContext) {
    let flow = open("Foo foo food\n".as_bytes(), cx);
    flow.find("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    flow.update_bar(cx, |bar, _, cx| bar.set_option(FindOption::Case, true, cx));
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    flow.update_bar(cx, |bar, _, cx| {
        bar.set_option(FindOption::WholeWord, true, cx)
    });
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
    assert_eq!(flow.selection(cx), 4..7);

    flow.update_bar(cx, |bar, _, cx| bar.set_option(FindOption::Regex, true, cx));
    flow.type_text("(", cx);
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_BAD_REGEX));
    let bar = flow.open_bar(cx);
    assert!(cx.read(|cx| bar.read(cx).matches().is_empty()));
}

#[gpui::test]
fn esc_closes_the_bar_and_nothing_changes(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    let before = flow.file_bytes();
    flow.find("foo", cx);
    flow.keys("cmd-g", cx);
    flow.keys("escape", cx);
    assert!(flow.bar(cx).is_none());
    assert!(!flow.shows("find-bar", cx));
    assert!(flow.editor_focused(cx));
    // F-11: find does not change the buffer or the file.
    assert_eq!(flow.editor_text(cx), TEXT);
    assert!(!flow.document(cx).read_with(cx, |d, _| d.is_dirty()));
    assert_eq!(flow.file_bytes(), before);

    // The window keeps the last query (#51 Q3).
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "foo");
    // The first match from the selection (the second match).
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
}

#[gpui::test]
fn replace_one_selects_the_next_match(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("alt-cmd-f", cx);
    let bar = flow.open_bar(cx);
    assert!(cx.read(|cx| bar.read(cx).replace_shown()));
    assert!(flow.shows("replace-field", cx));
    flow.type_text("foo", cx);
    assert_eq!(flow.selection(cx), 0..3);

    // ⌥⌘F again: the find field has text, so the replace field gets the focus.
    flow.keys("alt-cmd-f", cx);
    flow.type_text("X", cx);
    flow.keys("enter", cx);
    assert_eq!(flow.editor_text(cx), "X bar foo baz foo\n");
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    assert_eq!(flow.selection(cx), 6..9, "the next match");
    flow.keys("enter", cx);
    assert_eq!(flow.editor_text(cx), "X bar X baz foo\n");
    assert!(flow.document(cx).read_with(cx, |d, _| d.is_dirty()));
}

#[gpui::test]
fn replace_all_is_one_undo_step(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("alt-cmd-f", cx);
    flow.type_text("foo", cx);
    flow.update_bar(cx, |bar, window, cx| {
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("X", window, cx));
        bar.replace_all(window, cx);
    });
    assert_eq!(flow.editor_text(cx), "X bar X baz X\n");
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_NO_RESULTS));

    // Esc goes back to the editor; one ⌘Z undoes all, one ⌘⇧Z redoes all.
    flow.keys("escape", cx);
    flow.keys("cmd-z", cx);
    assert_eq!(flow.editor_text(cx), TEXT);
    flow.keys("cmd-shift-z", cx);
    assert_eq!(flow.editor_text(cx), "X bar X baz X\n");
}

#[gpui::test]
fn regex_replace_all_expands_groups(cx: &mut TestAppContext) {
    let flow = open("[a](x.md) [b](y.md)\n".as_bytes(), cx);
    flow.keys("alt-cmd-f", cx);
    flow.update_bar(cx, |bar, window, cx| {
        bar.set_option(FindOption::Regex, true, cx);
        bar.set_query_text(r"\[(\w)\]\((\w+)\.md\)", window, cx);
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("$2:$1", window, cx));
        bar.replace_all(window, cx);
    });
    assert_eq!(flow.editor_text(cx), "x:a y:b\n");
}

#[gpui::test]
fn read_only_file_cannot_replace(cx: &mut TestAppContext) {
    // Mixed line endings open read-only (F-10).
    let flow = open(b"foo\r\nfoo\n", cx);
    assert!(flow.document(cx).read_with(cx, |d, _| d.is_read_only()));
    flow.keys("alt-cmd-f", cx);
    flow.type_text("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    let bar = flow.open_bar(cx);
    assert!(!cx.read(|cx| bar.read(cx).can_replace()));
    flow.update_bar(cx, |bar, window, cx| {
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("X", window, cx));
        bar.replace_one(window, cx);
        bar.replace_all(window, cx);
    });
    assert_eq!(flow.editor_text(cx), "foo\nfoo\n");
    assert!(!flow.document(cx).read_with(cx, |d, _| d.is_dirty()));
}

#[gpui::test]
fn an_edit_updates_the_matches(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    flow.focus_editor_at(TEXT.len() - 1, cx);
    flow.type_text(" foo", cx);
    let bar = flow.open_bar(cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), 4);
    // Deleting a match updates the count too.
    flow.focus_editor_at(0, cx);
    flow.keys("delete", cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), 3);
}

#[gpui::test]
fn a_large_file_is_scanned_in_the_background(cx: &mut TestAppContext) {
    let line = "some text with a needle in it\n";
    let text = line.repeat(FIND_BACKGROUND_BYTES / line.len() + 1);
    let lines = text.lines().count();
    let flow = open(text.as_bytes(), cx);
    flow.find("needle", cx);
    let bar = flow.open_bar(cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), lines);
    assert_eq!(flow.status(cx), Some(strings::find_count(Some(0), lines)));
}

#[gpui::test]
fn find_uses_the_selection(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("foo", cx);
    flow.keys("escape", cx);

    // A selection on one line goes in the find field (#51 Q2).
    flow.select_in_editor(4..7, cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "bar");
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
    assert_eq!(flow.selection(cx), 4..7);
    assert!(flow.query_focused(cx));

    // With the bar open, ⌘F from the editor uses the new selection; ⌥⌘F too.
    flow.select_in_editor(12..15, cx);
    flow.keys("alt-cmd-f", cx);
    assert_eq!(flow.query_text(cx), "baz");
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));

    // With the focus in the find bar, ⌘F keeps the query.
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "baz");
}

#[gpui::test]
fn find_with_no_selection_keeps_the_last_query(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("ba", cx);
    flow.keys("escape", cx);

    // No selection.
    flow.focus_editor_at(0, cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "ba");
    flow.keys("escape", cx);

    // A selection on more than one line is not a usual query.
    flow.select_in_editor(0..TEXT.len(), cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "ba");
}

#[gpui::test]
fn find_in_read_mode_does_not_use_a_hidden_selection(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("foo", cx);
    flow.keys("escape", cx);
    flow.select_in_editor(4..7, cx);
    // ⌘E: split vertical → split horizontal → Source → Read.
    flow.keys("cmd-e cmd-e cmd-e", cx);
    assert_eq!(
        flow.document(cx).read_with(cx, |d, _| d.mode()),
        ViewMode::Read
    );

    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "foo");
    let bar = flow.open_bar(cx);
    assert!(
        cx.read(|cx| bar.read(cx).searches_preview()),
        "Read mode: the preview"
    );
}

#[gpui::test]
fn a_selection_is_escaped_for_a_regex_query(cx: &mut TestAppContext) {
    let flow = open("a.b axb\n".as_bytes(), cx);
    flow.find("x", cx);
    flow.update_bar(cx, |bar, _, cx| bar.set_option(FindOption::Regex, true, cx));
    flow.keys("escape", cx);

    flow.select_in_editor(0..3, cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), r"a\.b");
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
}

#[gpui::test]
fn a_selected_match_keeps_a_regex_query(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-f", cx);
    flow.update_bar(cx, |bar, _, cx| bar.set_option(FindOption::Regex, true, cx));
    flow.type_text("ba.", cx);

    // ⌘G from the editor selects a match; ⌘F keeps the query.
    flow.focus_editor_at(0, cx);
    flow.keys("cmd-g", cx);
    assert_eq!(flow.selection(cx), 4..7);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "ba.");

    // After Esc too.
    flow.keys("escape", cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.query_text(cx), "ba.");
}

#[gpui::test]
fn replace_with_the_same_text_leaves_later_edits_alone(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("alt-cmd-f", cx);
    flow.type_text("foo", cx);
    flow.update_bar(cx, |bar, window, cx| {
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("foo", window, cx));
        bar.replace_one(window, cx);
    });
    assert_eq!(flow.editor_text(cx), TEXT);
    assert_eq!(flow.selection(cx), 8..11, "goes to the next match");

    // A later edit keeps the cursor where the user types.
    flow.focus_editor_at(4, cx);
    flow.type_text("x", cx);
    assert_eq!(flow.editor_text(cx), "foo xbar foo baz foo\n");
    assert_eq!(flow.selection(cx), 5..5);
}
