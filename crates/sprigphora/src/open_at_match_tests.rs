//! Open a search result at its match (issue #107, S-4, TDD §13.2 flow 8):
//! the tab keeps its mode, the editor selects the match, each pane that
//! shows scrolls to it, the focus goes to the tab, and the find bar shows
//! the query with its matches marked, so ⌘G goes on with the same query.
//! In Read mode the bar searches the preview, and the clicked match is
//! the current one and in view (V1.0-06 #81). No test writes to disk
//! (F-11).

use std::ops::Range;

use gpui::{Focusable as _, TestAppContext, VisualTestContext};
use gpui_kit::Entity;
use sprig_document::find::FindQuery;
use sprig_ui::{
    DocumentView, MatchTarget, ViewMode,
    document_view::{MATCH_CONTEXT_LINES, PARSE_DEBOUNCE},
    search_panel::ResultRow,
};

use crate::{
    preview_find_tests::{draw_frames, preview_match_in_view},
    search_flow_tests::{Flow, disk_of, open_with, open_with_settings},
};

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
        self.press_result(path, cx);
        // The place applies after the layout of the panes.
        self.draw(cx);
    }

    /// As [`Self::open_result`], but no frame is drawn after ⏎.
    fn press_result(&self, path: &str, cx: &mut TestAppContext) {
        let results = self.results(cx);
        let (rows, _) = self.rows(cx);
        let ix = rows
            .iter()
            .position(|row| matches!(row, ResultRow::Line(file, _) if results[*file].0 == path))
            .expect("a line row of the file");
        self.keys("cmd-shift-f", cx);
        // ↓ from the field goes into the list (⏎ in the field starts the
        // search again). The list keeps its selection from an earlier ⏎.
        self.keys("down", cx);
        let key = if self.rows(cx).1.is_some_and(|selected| selected > ix) {
            "up"
        } else {
            "down"
        };
        for _ in 0..rows.len() {
            if self.rows(cx).1 == Some(ix) {
                break;
            }
            self.keys(key, cx);
        }
        assert_eq!(
            self.rows(cx).1,
            Some(ix),
            "{key} did not select row {ix} of {} rows",
            rows.len()
        );
        cx.simulate_keystrokes(self.handle, "enter");
        cx.run_until_parked();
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

/// Whether the find bar of `document` searches the preview.
fn searches_preview(document: &Entity<DocumentView>, cx: &TestAppContext) -> bool {
    cx.read(|cx| {
        document
            .read(cx)
            .find_bar()
            .is_some_and(|bar| bar.read(cx).searches_preview())
    })
}

/// The "needle" matches in the text that the preview of `document` shows.
fn preview_needles(document: &Entity<DocumentView>, cx: &TestAppContext) -> Vec<Range<usize>> {
    cx.read(|cx| {
        let text = document.read(cx).preview().read(cx).find_text();
        text.text()
            .match_indices("needle")
            .map(|(at, found)| at..at + found.len())
            .collect()
    })
}

/// Whether the block at the top of the preview starts at most a few lines
/// before `line` (from 1): the view keeps context lines above the match.
fn near_preview_top(document: &Entity<DocumentView>, line: usize, cx: &TestAppContext) -> bool {
    cx.read(|cx| {
        let preview = document.read(cx).preview().read(cx);
        let top = &preview.document().items[preview.scroll_top().item_ix].lines;
        let line = u32::try_from(line - 1).unwrap();
        let context = MATCH_CONTEXT_LINES as u32 * 2;
        top.start <= line && line <= top.start + context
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
        if mode.shows_preview() {
            assert!(preview_top_holds(&document, MATCH_LINE, cx));
            // The preview marks the editor matches; the clicked one is
            // current (owner, PR #167).
            draw_frames(flow.handle, cx);
            let marks = cx.read(|cx| {
                let preview = document.read(cx).preview().read(cx);
                preview
                    .find_marks()
                    .map(|marks| (marks.matches.to_vec(), marks.current))
            });
            assert_eq!(marks, Some((preview_needles(&document, cx), Some(0))));
        }
    } else {
        assert!(flow.preview_focused(&document, cx), "#107 Q1");
        // The preview bar marks the matches of the shown text; the clicked
        // one is current and in view (V1.0-06).
        draw_frames(flow.handle, cx);
        assert!(searches_preview(&document, cx));
        assert_eq!(
            bar_state(&document, cx),
            Some(("needle".into(), preview_needles(&document, cx), Some(0)))
        );
        assert!(preview_match_in_view(flow.handle, &document, cx));
        assert!(near_preview_top(&document, MATCH_LINE, cx));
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

/// The item at the top of the preview of `document`.
fn preview_top_item(document: &Entity<DocumentView>, cx: &TestAppContext) -> usize {
    cx.read(|cx| document.read(cx).preview().read(cx).scroll_top().item_ix)
}

#[gpui::test]
fn with_scroll_sync_off_a_result_keeps_the_preview_place(cx: &mut TestAppContext) {
    // Owner, PR #167: in a split mode with scroll sync off, a result in a
    // file that shows moves the editor; the preview only marks the match,
    // as for find.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::SplitVertical, cx);
    document.update(cx, |document, cx| document.set_scroll_sync(false, cx));
    flow.draw(cx);
    let before = preview_top_item(&document, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);

    assert_eq!(selection(&document, cx), match_selection(&long));
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
    assert_eq!(preview_top_item(&document, cx), before, "the preview stays");
    let marks = cx.read(|cx| {
        let preview = document.read(cx).preview().read(cx);
        preview
            .find_marks()
            .map(|marks| (marks.matches.to_vec(), marks.current))
    });
    assert_eq!(marks, Some((preview_needles(&document, cx), Some(0))));
    assert!(
        !cx.read(|cx| document.read(cx).scroll_sync()),
        "sync stays off"
    );
}

#[gpui::test]
fn with_scroll_sync_off_a_result_in_a_new_tab_moves_both_panes(cx: &mut TestAppContext) {
    // A new tab has no preview place to keep: both panes go to the match.
    let long = long_text();
    let files = files(&long);
    let flow = open_with_settings(
        &files,
        Some(
            r#"{ "view": { "open_file_mode": "split_vertical" }, "editor": { "scroll_sync": false } }"#,
        ),
        cx,
    );
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    let document = flow.active(cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).mode()),
        ViewMode::SplitVertical
    );
    assert!(!cx.read(|cx| document.read(cx).scroll_sync()));
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
    assert!(preview_top_holds(&document, MATCH_LINE, cx));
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
    // A new tab is in Read mode: the preview scrolls to the current match,
    // with context lines above it.
    assert_eq!(cx.read(|cx| document.read(cx).mode()), ViewMode::Read);
    assert!(near_preview_top(&document, MATCH_LINE, cx));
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

#[gpui::test]
fn an_out_of_date_result_in_read_mode_has_no_current_match(cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    flow.search("needle", cx);

    // Change the first "needle" to "noodle" after the search, then go to
    // Read mode; the preview gets the new text after the parse.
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
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Read, window, cx),
    );
    flow.draw(cx);

    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    assert_eq!(cx.read(|cx| document.read(cx).mode()), ViewMode::Read);
    assert!(searches_preview(&document, cx));
    // The match that is left is marked, but it is not current.
    let left = preview_needles(&document, cx);
    assert_eq!(left.len(), 1);
    assert_eq!(
        bar_state(&document, cx),
        Some(("needle".into(), left, None))
    );
    // The preview is at the block of the line.
    assert!(preview_top_holds(&document, MATCH_LINE, cx));

    // ⌘G goes to the next match: the second "needle".
    flow.keys("cmd-g", cx);
    draw_frames(flow.handle, cx);
    assert_eq!(bar_state(&document, cx).unwrap().2, Some(0));
    assert!(preview_match_in_view(flow.handle, &document, cx));
    assert!(near_preview_top(&document, SECOND_MATCH_LINE, cx));
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_result_far_into_a_long_block_is_in_view_in_read_mode(cx: &mut TestAppContext) {
    // One paragraph of 300 lines (hard breaks), "needle" on line 250.
    let long: String = (0..300)
        .map(|n| {
            if n == 250 {
                format!("Line {n} has a needle.\\\n")
            } else {
                format!("Line {n} is plain.\\\n")
            }
        })
        .chain(std::iter::once("End.\n".to_owned()))
        .collect();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Read, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    assert_eq!(bar_state(&document, cx).unwrap().2, Some(0));
    assert!(preview_match_in_view(flow.handle, &document, cx));
    let top = cx.read(|cx| document.read(cx).preview().read(cx).scroll_top());
    assert_eq!(top.item_ix, 0, "one block");
    assert!(
        top.offset_in_item > gpui::px(0.),
        "into the block, not its top"
    );
}

/// How many frames drew `document` with its panes hidden.
fn hidden_frames(document: &Entity<DocumentView>, cx: &TestAppContext) -> u64 {
    cx.read(|cx| document.read(cx).hidden_frames())
}

/// How many frames drew `document` while a place waited.
fn waiting_frames(document: &Entity<DocumentView>, cx: &TestAppContext) -> u64 {
    cx.read(|cx| document.read(cx).waiting_frames())
}

/// V1.0-09: a click on a result in a tab that shows the file, twice, goes
/// to the match in the next frame: no frame draws while the place waits
/// (hidden or with the old view), and the find bar is open in that frame.
fn check_one_frame(mode: ViewMode, cx: &mut TestAppContext) {
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", mode, cx);
    draw_frames(flow.handle, cx);
    flow.search("needle", cx);
    for click in ["first", "second"] {
        let hidden = hidden_frames(&document, cx);
        let waiting = waiting_frames(&document, cx);
        flow.open_result("long.md", cx);
        draw_frames(flow.handle, cx);
        assert_eq!(
            hidden_frames(&document, cx),
            hidden,
            "{click} click in {mode:?}: hidden"
        );
        assert_eq!(
            waiting_frames(&document, cx),
            waiting,
            "{click} click in {mode:?}: waited"
        );
        assert_eq!(
            bar_state(&document, cx).map(|(query, _, _)| query),
            Some("needle".into())
        );
        assert_eq!(selection(&document, cx), match_selection(&long));
        if mode.shows_editor() {
            let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
            assert_eq!(editor_top_row(&document, cx), top as usize);
        }
        if mode.shows_preview() {
            assert!(near_preview_top(&document, MATCH_LINE, cx));
        }
    }
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_result_in_a_shown_file_moves_in_one_frame_in_read_mode(cx: &mut TestAppContext) {
    check_one_frame(ViewMode::Read, cx);
}

#[gpui::test]
fn a_result_in_a_shown_file_moves_in_one_frame_in_split_vertical_mode(cx: &mut TestAppContext) {
    check_one_frame(ViewMode::SplitVertical, cx);
}

#[gpui::test]
fn a_result_in_a_shown_file_moves_in_one_frame_in_split_horizontal_mode(cx: &mut TestAppContext) {
    check_one_frame(ViewMode::SplitHorizontal, cx);
}

#[gpui::test]
fn a_result_in_a_shown_file_moves_in_one_frame_in_source_mode(cx: &mut TestAppContext) {
    check_one_frame(ViewMode::Source, cx);
}

#[gpui::test]
fn a_result_in_a_new_tab_hides_the_panes_until_the_place(cx: &mut TestAppContext) {
    // M1-17: the panes of a file that loads are hidden until they have
    // their place, then show at the match.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    let document = flow.active(cx);
    let hidden = hidden_frames(&document, cx);
    assert!(hidden > 0, "hidden until the place applies");
    assert!(near_preview_top(&document, MATCH_LINE, cx));
    draw_frames(flow.handle, cx);
    assert_eq!(hidden_frames(&document, cx), hidden, "then shown");
}

#[gpui::test]
fn a_mode_change_and_a_zoom_still_hide_the_panes(cx: &mut TestAppContext) {
    // M1-17: a new width or line height wraps the lines differently.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    draw_frames(flow.handle, cx);
    let hidden = hidden_frames(&document, cx);
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::SplitVertical, window, cx),
    );
    draw_frames(flow.handle, cx);
    let after_mode = hidden_frames(&document, cx);
    assert!(after_mode > hidden, "mode change");

    let zoom = cx.read(|cx| document.read(cx).zoom()).zoomed_in();
    document.update(cx, |document, cx| document.set_zoom(zoom, cx));
    draw_frames(flow.handle, cx);
    assert!(hidden_frames(&document, cx) > after_mode, "zoom");
}

#[gpui::test]
fn a_zoom_before_the_place_of_a_result_hides_the_panes(cx: &mut TestAppContext) {
    // A zoom before the place of a result applies: the place needs the
    // new line height, so the panes hide.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::SplitVertical, cx);
    draw_frames(flow.handle, cx);
    let hidden = hidden_frames(&document, cx);
    let zoom = cx.read(|cx| document.read(cx).zoom()).zoomed_in();
    // No frame between the two.
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| {
            document.go_to_match(needle_target(), true, window, cx);
            document.set_zoom(zoom, cx);
        },
    );
    draw_frames(flow.handle, cx);
    assert!(hidden_frames(&document, cx) > hidden);
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
}

/// A result in a shown file, for [`DocumentView::go_to_match`].
fn needle_target() -> MatchTarget {
    MatchTarget {
        line: MATCH_LINE,
        range: MATCH_RANGE,
        query: FindQuery::new("needle"),
    }
}

#[gpui::test]
fn a_result_before_the_place_of_a_mode_change_keeps_the_panes_hidden(cx: &mut TestAppContext) {
    // The place of the result replaces the place of the mode change; the
    // new width still needs the panes hidden.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::Source, cx);
    draw_frames(flow.handle, cx);
    let hidden = hidden_frames(&document, cx);
    // No frame between the two.
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| {
            document.set_mode(ViewMode::SplitVertical, window, cx);
            document.go_to_match(needle_target(), true, window, cx);
        },
    );
    draw_frames(flow.handle, cx);
    assert!(hidden_frames(&document, cx) > hidden);
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
    assert!(preview_top_holds(&document, MATCH_LINE, cx));
}

#[gpui::test]
fn a_reload_still_hides_the_panes(cx: &mut TestAppContext) {
    // OQ-2: the new text can wrap differently.
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", ViewMode::SplitVertical, cx);
    draw_frames(flow.handle, cx);
    let hidden = hidden_frames(&document, cx);
    document.update(cx, |document, cx| document.reload(cx));
    draw_frames(flow.handle, cx);
    assert!(hidden_frames(&document, cx) > hidden);
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_result_in_a_tab_that_is_not_active_hides_the_panes_until_the_place(cx: &mut TestAppContext) {
    // The last layout of that tab can be at another window size, so its
    // lines can wrap differently (V1.0-09).
    let long = long_text();
    let files = files(&long);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::SplitVertical, cx);
    flow.open_tab("other.md", ViewMode::Source, cx);
    draw_frames(flow.handle, cx);
    let hidden = hidden_frames(&document, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    assert_eq!(flow.active(cx), document);
    assert!(hidden_frames(&document, cx) > hidden);
    let top = (MATCH_LINE - 1) as f64 - MATCH_CONTEXT_LINES;
    assert_eq!(editor_top_row(&document, cx), top as usize);
    assert!(preview_top_holds(&document, MATCH_LINE, cx));
}

/// 40 paragraphs, a paragraph of hard-broken lines with "needle" on its
/// fourth line and long lines after it, and 40 paragraphs. The long lines
/// wrap to many rows, so the place of the match line by its fraction of
/// the block is below the match, and the reveal moves the preview up.
fn uneven_block_text() -> (String, usize) {
    let mut text = String::from("# Uneven\n\n");
    for i in 0..40 {
        text.push_str(&format!("Paragraph {i} is plain text.\n\n"));
    }
    let match_line = text.lines().count() + 4;
    for i in 0..3 {
        text.push_str(&format!("Short line {i}.\\\n"));
    }
    text.push_str("This line has a needle.\\\n");
    for i in 0..12 {
        let long = "word ".repeat(120);
        text.push_str(&format!("Long line {i}: {long}\\\n"));
    }
    text.push_str("End of the block.\n\n");
    for i in 40..80 {
        text.push_str(&format!("Paragraph {i} is plain text.\n\n"));
    }
    (text, match_line)
}

/// How many times the preview of `document` moved from one frame to the
/// next.
fn preview_moves(document: &Entity<DocumentView>, cx: &TestAppContext) -> u64 {
    cx.read(|cx| document.read(cx).preview_moves())
}

/// How many times a pane of `document` moved from one frame to the next.
fn pane_moves(document: &Entity<DocumentView>, cx: &TestAppContext) -> u64 {
    cx.read(|cx| document.read(cx).pane_moves())
}

/// V1.0-09: in a block where the place by the line fraction is wrong, the
/// reveal moves the preview after the place. The editor keeps its place,
/// and a second and third click move no pane.
fn check_uneven_block(mode: ViewMode, cx: &mut TestAppContext) {
    let (text, match_line) = uneven_block_text();
    let files = files(&text);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", mode, cx);
    draw_frames(flow.handle, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    // The reveal of the preview does not drive the editor.
    let top = ((match_line - 1) as f64 - MATCH_CONTEXT_LINES) as usize;
    if mode.shows_editor() {
        assert_eq!(editor_top_row(&document, cx), top);
    }
    assert!(preview_match_in_view(flow.handle, &document, cx));

    for click in ["second", "third"] {
        let moves = pane_moves(&document, cx);
        flow.open_result("long.md", cx);
        draw_frames(flow.handle, cx);
        assert_eq!(
            pane_moves(&document, cx),
            moves,
            "{click} click in {mode:?}"
        );
        if mode.shows_editor() {
            assert_eq!(editor_top_row(&document, cx), top);
        }
        assert!(preview_match_in_view(flow.handle, &document, cx));
    }
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_second_click_in_an_uneven_block_moves_no_pane_in_split_mode(cx: &mut TestAppContext) {
    check_uneven_block(ViewMode::SplitVertical, cx);
}

#[gpui::test]
fn a_second_click_in_an_uneven_block_moves_no_pane_in_read_mode(cx: &mut TestAppContext) {
    check_uneven_block(ViewMode::Read, cx);
}

/// V1.0-11 (#191): the uneven block shows (below
/// [`SHOWN_BLOCKS_ABOVE`] blocks at the top of the preview), so the last
/// frame drew the match. The first click places the
/// preview by the text layout: it moves one time, and the reveal after it
/// does not scroll. In a split mode the editor goes to its place too.
/// The short paragraphs above the uneven block at the top of the preview
/// before the click: the match shows, but not where the click puts it
/// (with the block at the top, the match is already at that place).
const SHOWN_BLOCKS_ABOVE: usize = 2;

fn check_first_click_in_a_shown_uneven_block(mode: ViewMode, cx: &mut TestAppContext) {
    let (text, match_line) = uneven_block_text();
    let files = files(&text);
    let flow = open_with(&files, cx);
    let before = disk_of(&flow.root, &files);
    let document = flow.open_tab("long.md", mode, cx);
    draw_frames(flow.handle, cx);
    let preview = cx.read(|cx| document.read(cx).preview().clone());
    let (block, _) = cx
        .read(|cx| {
            preview
                .read(cx)
                .document()
                .item_fraction_at_line((match_line - 1) as f64)
        })
        .unwrap();
    preview.update(cx, |preview, cx| {
        preview.set_scroll_top(
            gpui::ListOffset {
                item_ix: block - SHOWN_BLOCKS_ABOVE,
                offset_in_item: gpui::px(0.),
            },
            cx,
        )
    });
    flow.search("needle", cx);
    draw_frames(flow.handle, cx);

    let moves = preview_moves(&document, cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    assert_eq!(
        preview_moves(&document, cx),
        moves + 1,
        "one move in {mode:?}, no scroll of the reveal after it"
    );
    assert!(preview_match_in_view(flow.handle, &document, cx));
    if mode.shows_editor() {
        let top = ((match_line - 1) as f64 - MATCH_CONTEXT_LINES) as usize;
        assert_eq!(editor_top_row(&document, cx), top);
    }
    assert_eq!(disk_of(&flow.root, &files), before, "F-11");
}

#[gpui::test]
fn a_first_click_in_a_shown_uneven_block_moves_once_in_split_vertical_mode(
    cx: &mut TestAppContext,
) {
    check_first_click_in_a_shown_uneven_block(ViewMode::SplitVertical, cx);
}

#[gpui::test]
fn a_first_click_in_a_shown_uneven_block_moves_once_in_split_horizontal_mode(
    cx: &mut TestAppContext,
) {
    check_first_click_in_a_shown_uneven_block(ViewMode::SplitHorizontal, cx);
}

#[gpui::test]
fn a_first_click_in_a_shown_uneven_block_moves_once_in_read_mode(cx: &mut TestAppContext) {
    check_first_click_in_a_shown_uneven_block(ViewMode::Read, cx);
}

/// The window width after a resize, as a part of the old width.
const RESIZED_WIDTH: f32 = 0.75;

#[gpui::test]
fn a_click_after_a_resize_goes_to_the_match_again(cx: &mut TestAppContext) {
    // Review of PR #190: at another width the blocks wrap differently, so
    // the place of the last reveal is not known to show the match.
    let (text, _) = uneven_block_text();
    let files = files(&text);
    let flow = open_with(&files, cx);
    let document = flow.open_tab("long.md", ViewMode::SplitVertical, cx);
    draw_frames(flow.handle, cx);
    flow.search("needle", cx);
    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    let shows = |cx: &TestAppContext| {
        cx.read(|cx| {
            document
                .read(cx)
                .preview()
                .read(cx)
                .shows_revealed_current()
        })
    };
    assert!(shows(cx));

    let window = cx
        .update(|cx| flow.handle.update(cx, |_, window, _| window.bounds().size))
        .unwrap();
    VisualTestContext::from_window(flow.handle, cx)
        .simulate_resize(gpui::size(window.width * RESIZED_WIDTH, window.height));
    draw_frames(flow.handle, cx);
    assert!(!shows(cx), "another width");

    flow.open_result("long.md", cx);
    draw_frames(flow.handle, cx);
    assert!(preview_match_in_view(flow.handle, &document, cx));
    assert!(shows(cx));
}
