//! Open a search result at its match (issue #107, S-4, TDD §13.2 flow 8):
//! the tab keeps its mode, the editor selects the match, each pane that
//! shows scrolls to it, the focus goes to the tab, and the find bar shows
//! the query with its matches marked (editor only), so ⌘G goes on with the
//! same query. No test writes to disk (F-11).

use std::ops::Range;

use gpui::{Focusable as _, TestAppContext, VisualTestContext};
use gpui_kit::Entity;
use sprig_ui::{
    DocumentView, ViewMode, document_view::MATCH_CONTEXT_LINES, search_panel::ResultRow,
};

use crate::search_flow_tests::{Flow, disk_of, open_with};

/// The line of the first "needle" in [`long_text`], from 1.
const MATCH_LINE: usize = 121;

/// The line of the second "needle", from 1.
const SECOND_MATCH_LINE: usize = 163;

/// "needle" in its lines, as byte offsets from the line start.
const MATCH_RANGE: Range<usize> = 19..25;

/// A heading and 100 one-line paragraphs, long enough to scroll. Paragraph
/// 59 (line 121) and 80 (line 163) have "needle".
fn long_text() -> String {
    let mut text = String::from("# Long\n\n");
    for i in 0..100 {
        let line = match i {
            59 | 80 => format!("Paragraph {i} has a needle in it."),
            _ => format!("Paragraph {i} is plain text."),
        };
        text.push_str(&line);
        text.push_str("\n\n");
    }
    text
}

fn files(long: &str) -> [(&str, &str); 3] {
    [
        (".git/HEAD", "ref: refs/heads/main\n"),
        ("long.md", long),
        ("other.md", "Nothing here.\n"),
    ]
}

/// The byte offset of the start of `line` (from 1) in `text`.
fn line_start(text: &str, line: usize) -> usize {
    text.split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum()
}

/// The match in the text of [`long_text`].
fn match_selection(text: &str) -> (usize, usize) {
    let start = line_start(text, MATCH_LINE);
    (start + MATCH_RANGE.start, start + MATCH_RANGE.end)
}

impl Flow {
    /// Open `name` in a tab and put it in `mode`.
    fn open_tab(
        &self,
        name: &str,
        mode: ViewMode,
        cx: &mut TestAppContext,
    ) -> Entity<DocumentView> {
        let path = self.root.join(name);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
        let document = self.active(cx);
        document.update_in(
            &mut VisualTestContext::from_window(self.handle, cx),
            |document, window, cx| document.set_mode(mode, window, cx),
        );
        self.draw(cx);
        document
    }

    fn active(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open")
    }

    fn tab_names(&self, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let view = self.view.read(cx);
            view.tab_documents(cx)
                .iter()
                .map(|d| d.read(cx).name())
                .collect()
        })
    }

    /// With the results in the list: select the first line row of `path`
    /// with the keys, and press ⏎.
    fn open_result(&self, path: &str, cx: &mut TestAppContext) {
        let results = self.results(cx);
        let (rows, _) = self.rows(cx);
        let ix = rows
            .iter()
            .position(|row| matches!(row, ResultRow::Line(file, _) if results[*file].0 == path))
            .expect("a line row of the file");
        self.keys("cmd-shift-f", cx);
        // ↓ from the field selects row 0.
        for _ in 0..=ix {
            self.keys("down", cx);
        }
        assert_eq!(self.rows(cx).1, Some(ix));
        self.keys("enter", cx);
        // The place applies after the layout of the panes.
        self.draw(cx);
    }

    fn editor_focused(&self, document: &Entity<DocumentView>, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    document
                        .read(cx)
                        .editor()
                        .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
                })
                .unwrap()
        })
    }

    fn preview_focused(&self, document: &Entity<DocumentView>, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    document
                        .read(cx)
                        .preview()
                        .focus_handle(cx)
                        .is_focused(window)
                })
                .unwrap()
        })
    }
}

/// The editor selection, as the tab view state has it (also in Read mode,
/// where the editor may not exist yet).
fn selection(document: &Entity<DocumentView>, cx: &TestAppContext) -> (usize, usize) {
    cx.read(|cx| document.read(cx).view_state(cx).editor)
        .expect("the tab has an editor selection")
        .selection
}

/// The line (from 0) at the top of the editor.
fn editor_top_row(document: &Entity<DocumentView>, cx: &TestAppContext) -> usize {
    cx.read(|cx| {
        let editor = document.read(cx).editor().expect("the editor").read(cx);
        let line_height = f64::from(f32::from(editor.line_height().expect("a layout")));
        (-editor.scroll_y_f64() / line_height).round() as usize
    })
}

/// Whether the top block of the preview holds `line` (from 1).
fn preview_top_holds(document: &Entity<DocumentView>, line: usize, cx: &TestAppContext) -> bool {
    cx.read(|cx| {
        let preview = document.read(cx).preview().read(cx);
        let top = preview.scroll_top().item_ix;
        let lines = &preview.document().items[top].lines;
        let line = u32::try_from(line - 1).unwrap();
        lines.start <= line && line < lines.end
    })
}

/// The query text, the matches and the current match index of the find
/// bar of `document`, if it is open.
fn bar_state(
    document: &Entity<DocumentView>,
    cx: &TestAppContext,
) -> Option<(String, Vec<Range<usize>>, Option<usize>)> {
    cx.read(|cx| {
        let bar = document.read(cx).find_bar()?.read(cx);
        Some((
            bar.query().text.clone(),
            bar.matches().to_vec(),
            bar.current(),
        ))
    })
}

/// Both "needle" matches of [`long_text`].
fn needle_matches(text: &str) -> Vec<Range<usize>> {
    [MATCH_LINE, SECOND_MATCH_LINE]
        .into_iter()
        .map(|line| {
            let start = line_start(text, line);
            start + MATCH_RANGE.start..start + MATCH_RANGE.end
        })
        .collect()
}

fn check_open_in_mode(mode: ViewMode, cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", mode, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);

    assert_eq!(flow.tab_names(cx), ["long.md"]);
    assert_eq!(cx.read(|cx| document.read(cx).mode()), mode, "TDD §9.3");
    assert_eq!(selection(&document, cx), match_selection(&long));
    if mode.shows_editor() {
        let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
        assert_eq!(editor_top_row(&document, cx), top as usize);
        assert!(flow.editor_focused(&document, cx), "#107 Q1");
        // The find bar marks the matches; the clicked one is current.
        assert_eq!(
            bar_state(&document, cx),
            Some(("needle".into(), needle_matches(&long), Some(0)))
        );
    } else {
        assert!(flow.preview_focused(&document, cx), "#107 Q1");
        assert_eq!(bar_state(&document, cx), None, "editor only");
    }
    if mode.shows_preview() {
        assert!(preview_top_holds(&document, MATCH_LINE, cx));
    }
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_result_opens_at_the_match_in_read_mode(cx: &mut TestAppContext) {
    check_open_in_mode(ViewMode::Read, cx);
}

#[gpui::test]
fn a_result_opens_at_the_match_in_split_vertical_mode(cx: &mut TestAppContext) {
    check_open_in_mode(ViewMode::SplitVertical, cx);
}

#[gpui::test]
fn a_result_opens_at_the_match_in_split_horizontal_mode(cx: &mut TestAppContext) {
    check_open_in_mode(ViewMode::SplitHorizontal, cx);
}

#[gpui::test]
fn a_result_opens_at_the_match_in_source_mode(cx: &mut TestAppContext) {
    check_open_in_mode(ViewMode::Source, cx);
}

#[gpui::test]
fn a_result_opens_a_new_tab_at_the_match(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    assert_eq!(flow.tab_names(cx), ["long.md"]);
    let document = flow.active(cx);
    assert_eq!(selection(&document, cx), match_selection(&long));
    let mode = cx.read(|cx| document.read(cx).mode());
    if mode.shows_preview() {
        assert!(preview_top_holds(&document, MATCH_LINE, cx));
    }
    // The selection shows in the editor when the mode changes.
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let range = cx.read(|cx| editor.read(cx).selected_range());
    let (start, end) = match_selection(&long);
    assert_eq!(range, start..end);
}

#[gpui::test]
fn a_result_in_a_file_that_a_tab_shows_activates_that_tab(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    flow.open_tab("other.md", ViewMode::Source, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    assert_eq!(flow.tab_names(cx), ["long.md", "other.md"], "no second tab");
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).active_tab_index(cx)),
        Some(0)
    );
    assert_eq!(flow.active(cx), document);
    assert_eq!(selection(&document, cx), match_selection(&long));
}

#[gpui::test]
fn a_result_that_is_out_of_date_opens_at_its_line_with_no_selection(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    flow.search("needle", cx);

    // Change "needle" to "noodle" after the search.
    let (start, end) = match_selection(&long);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(start..end, cx);
            editor.focus(window, cx);
        },
    );
    flow.type_text("noodle", cx);
    assert!(cx.read(|cx| document.read(cx).is_dirty()));

    flow.open_result("long.md", cx);
    let line = line_start(&long, MATCH_LINE);
    assert_eq!(selection(&document, cx), (line, line), "no selection");
    // The bar marks the match that is left; it does not select it.
    let second = needle_matches(&long).pop().unwrap();
    assert_eq!(
        bar_state(&document, cx),
        Some(("needle".into(), vec![second], Some(0)))
    );
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_match_in_the_unsaved_text_of_a_dirty_tab_opens(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("other.md", ViewMode::Source, cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(0..0, cx);
            editor.focus(window, cx);
        },
    );
    flow.type_text("A needle, unsaved.\n", cx);
    flow.search("needle", cx);
    flow.open_result("other.md", cx);
    assert_eq!(selection(&document, cx), (2, 8));
    assert!(cx.read(|cx| document.read(cx).is_dirty()));
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn the_find_bar_gets_the_query_so_cmd_g_goes_to_the_next_match(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    flow.keys("cmd-g", cx);
    let start = line_start(&long, SECOND_MATCH_LINE);
    assert_eq!(
        selection(&document, cx),
        (start + MATCH_RANGE.start, start + MATCH_RANGE.end)
    );
}

#[gpui::test]
fn an_open_find_bar_gets_the_query_of_the_result(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    flow.keys("cmd-f", cx);
    flow.type_text("plain", cx);
    assert_eq!(bar_state(&document, cx).unwrap().0, "plain");

    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    assert_eq!(
        bar_state(&document, cx),
        Some(("needle".into(), needle_matches(&long), Some(0)))
    );
    assert_eq!(selection(&document, cx), match_selection(&long));
    assert!(flow.editor_focused(&document, cx), "not the find field");
}
