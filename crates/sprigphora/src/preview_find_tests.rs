//! Find in Read mode, in the preview (V1.0-06 #81, E-8, TDD §7.1, §9.1):
//! ⌘F, ⌘G and ⌘⇧G search the text that the preview shows, the mode stays
//! Read, the preview marks the matches and scrolls to the current one
//! (also in a long block, and in a block that is not measured yet), the
//! query and options carry to the editor bar, replace is disabled, and
//! find never changes the buffer or the file (F-11).

use std::{fs, ops::Range, path::PathBuf};

use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::AnyWindowHandle;
use gpui_kit::test::TestWindowExt as _;
use sprig_document::find::{FindQuery, Matcher};
use sprig_ui::{
    DocumentView, FindBar, FindOption, ViewMode, WorkspaceView,
    document_view::PARSE_DEBOUNCE,
    find_bar::FIND_BACKGROUND_BYTES,
    preview::{MeasureAllLimit, Node, PreviewView},
    strings,
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

const TEXT: &str = "foo **bar** foo baz foo\n";

/// Frames that [`Flow::draw`] renders: a scroll to a match that is far
/// away takes two (its block to the top, then the match in view), and a
/// block that is not measured one more.
const FRAMES: usize = 4;

struct Flow {
    _dir: TempDir,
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
        _dir: dir,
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

fn open(bytes: &[u8], cx: &mut TestAppContext) -> Flow {
    open_with(bytes, None, cx)
}

/// Render [`FRAMES`] frames in `handle`.
pub(crate) fn draw_frames(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..FRAMES {
        cx.run_until_parked();
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }
    cx.run_until_parked();
}

/// Whether the current match of the preview of `document` is fully in
/// view: a new scroll to it does not move the view.
pub(crate) fn preview_match_in_view(
    handle: AnyWindowHandle,
    document: &Entity<DocumentView>,
    cx: &mut TestAppContext,
) -> bool {
    let preview = cx.read(|cx| document.read(cx).preview().clone());
    let current = cx.read(|cx| preview.read(cx).find_marks().and_then(|m| m.current));
    let before = cx.read(|cx| preview.read(cx).scroll_top());
    preview.update(cx, |preview, cx| {
        preview.set_find_current(current, true, cx)
    });
    draw_frames(handle, cx);
    let after = cx.read(|cx| preview.read(cx).scroll_top());
    current.is_some() && before == after && !cx.read(|cx| preview.read(cx).reveal_pending())
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        draw_frames(self.handle, cx);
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

    fn bar(&self, cx: &TestAppContext) -> Option<Entity<FindBar>> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).find_bar().cloned())
    }

    fn open_bar(&self, cx: &TestAppContext) -> Entity<FindBar> {
        self.bar(cx).expect("the find bar is open")
    }

    fn searches_preview(&self, cx: &TestAppContext) -> bool {
        let bar = self.open_bar(cx);
        cx.read(|cx| bar.read(cx).searches_preview())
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

    fn status(&self, cx: &TestAppContext) -> Option<String> {
        let bar = self.open_bar(cx);
        cx.read(|cx| bar.read(cx).status())
    }

    fn query(&self, cx: &TestAppContext) -> FindQuery {
        let bar = self.open_bar(cx);
        cx.read(|cx| bar.read(cx).query().clone())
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

    /// The marked texts of the preview and the index of the current one.
    fn marks(&self, cx: &TestAppContext) -> (Vec<String>, Option<usize>) {
        let preview = self.preview(cx);
        cx.read(|cx| {
            let preview = preview.read(cx);
            let Some(marks) = preview.find_marks() else {
                return (Vec::new(), None);
            };
            let text = preview.find_text();
            let found = marks
                .matches
                .iter()
                .map(|range| text.text()[range.clone()].to_owned())
                .collect();
            (found, marks.current)
        })
    }

    fn match_in_view(&self, cx: &mut TestAppContext) -> bool {
        let document = self.document(cx);
        preview_match_in_view(self.handle, &document, cx)
    }

    /// The source lines of the block at the top of the preview.
    fn top_lines(&self, cx: &TestAppContext) -> Range<u32> {
        let preview = self.preview(cx);
        cx.read(|cx| {
            let preview = preview.read(cx);
            preview.document().items[preview.scroll_top().item_ix]
                .lines
                .clone()
        })
    }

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

    fn preview_focused(&self, cx: &mut TestAppContext) -> bool {
        let preview = self.preview(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    preview.focus_handle(cx).contains_focused(window, cx)
                })
                .unwrap()
        })
    }

    fn editor_focused(&self, cx: &mut TestAppContext) -> bool {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    editor.focus_handle(cx).is_focused(window)
                })
                .unwrap()
        })
    }

    /// The source line (from 0) at the top of the editor.
    fn editor_top_row(&self, cx: &TestAppContext) -> u32 {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor").read(cx);
            let line_height = f64::from(f32::from(editor.line_height().expect("a layout")));
            (-editor.scroll_y_f64() / line_height).round() as u32
        })
    }

    fn file_bytes(&self) -> Vec<u8> {
        fs::read(&self.path).unwrap()
    }
}

/// The paragraphs of a long test document: many more than a window shows.
const LONG_PARAGRAPHS: usize = 200;
/// A paragraph of a long document far below the first window.
const FAR_PARAGRAPH: usize = 150;
/// A paragraph of a long document below [`FAR_PARAGRAPH`].
const FARTHER_PARAGRAPH: usize = 190;
/// Paragraphs between the blocks of a test: more than a window shows, so
/// a block after them is not measured at the start.
const FILLER_PARAGRAPHS: usize = 60;
/// A block whose text wraps is at least this many times as high as a
/// one-line paragraph: a wrap to fewer lines would not test the wrap.
const WRAPPED_LINES: f32 = 3.;
/// The source lines of a paragraph of [`paragraphs`]: its text and a blank
/// line.
const LINES_PER_PARAGRAPH: u32 = 2;

/// The first source line (from 0) of paragraph `n` of [`paragraphs`].
fn paragraph_line(n: usize) -> u32 {
    n as u32 * LINES_PER_PARAGRAPH
}

/// `count` paragraphs; the ones in `needles` have "needle".
fn paragraphs(count: usize, needles: &[usize]) -> String {
    (0..count)
        .map(|n| {
            if needles.contains(&n) {
                format!("Paragraph {n} has a needle.\n\n")
            } else {
                format!("Paragraph {n} is plain.\n\n")
            }
        })
        .collect()
}

#[gpui::test]
fn find_in_read_mode_stays_in_read_mode(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-f", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read, "PRD §7.4: no mode change");
    assert!(flow.searches_preview(cx));
    assert!(flow.shows("find-bar", cx));
    assert_eq!(flow.status(cx), None, "no query, no count");

    flow.type_text("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    assert_eq!(flow.marks(cx), (vec!["foo".into(); 3], Some(0)));
    assert_eq!(flow.mode(cx), ViewMode::Read);

    flow.type_text("x", cx);
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_NO_RESULTS));
    assert_eq!(flow.marks(cx), (Vec::new(), None));
    // In Read mode a click gives the preview the focus.
    let list = flow
        .visual(cx)
        .debug_bounds("preview-list")
        .expect("the preview shows");
    flow.visual(cx)
        .simulate_click(list.center(), Modifiers::none());
    flow.draw(cx);
    assert!(flow.preview_focused(cx));
}

#[gpui::test]
fn next_and_previous_wrap_and_scroll_to_unmeasured_blocks(cx: &mut TestAppContext) {
    // The preview measures only the visible blocks, as for a document over
    // `MEASURE_ALL_MAX_ITEMS`. A needle in the first window, one in the
    // middle and one near the end.
    let first = 3;
    let middle = LONG_PARAGRAPHS / 2;
    let flow = open_with(
        paragraphs(LONG_PARAGRAPHS, &[first, middle, FARTHER_PARAGRAPH]).as_bytes(),
        Some(0),
        cx,
    );
    flow.find("needle", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    assert!(flow.match_in_view(cx));

    // ⏎ in the find field, and ⌘G.
    flow.keys("enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert!(flow.match_in_view(cx), "a block that was not measured");
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("3/3"));
    assert!(flow.match_in_view(cx));
    assert!(
        flow.top_lines(cx).start > paragraph_line(FAR_PARAGRAPH),
        "the view is near paragraph {FARTHER_PARAGRAPH}"
    );
    flow.keys("cmd-g", cx);
    assert_eq!(
        flow.status(cx).as_deref(),
        Some("1/3"),
        "wraps to the first"
    );
    assert!(flow.match_in_view(cx));

    // ⇧⏎ and ⌘⇧G go back, with wrap.
    flow.keys("shift-enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("3/3"));
    flow.keys("cmd-shift-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert!(flow.match_in_view(cx));
    assert_eq!(flow.mode(cx), ViewMode::Read);
}

#[gpui::test]
fn a_match_far_into_a_long_block_is_in_view(cx: &mut TestAppContext) {
    // One paragraph of 400 lines (hard breaks), "needle" on line 350.
    let mut text: String = (0..400)
        .map(|n| {
            if n == 350 {
                format!("line {n} needle\\\n")
            } else {
                format!("line {n}\\\n")
            }
        })
        .collect();
    text.push_str("end\n");
    let flow = open(text.as_bytes(), cx);
    flow.find("needle", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
    assert!(flow.match_in_view(cx));
    let preview = flow.preview(cx);
    let top = cx.read(|cx| preview.read(cx).scroll_top());
    assert_eq!(top.item_ix, 0, "one block");
    assert!(
        top.offset_in_item > gpui::px(0.),
        "the view scrolled into the block, not only to its top"
    );

    // The check can fail: at the top of the block, line 350 is not in view.
    preview.update(cx, |preview, cx| {
        preview.set_scroll_top(gpui::ListOffset::default(), cx)
    });
    flow.draw(cx);
    assert!(!flow.match_in_view(cx));
    // That check scrolled to the match.
    assert!(flow.match_in_view(cx));
}

#[gpui::test]
fn the_query_and_options_carry_between_read_and_split_modes(cx: &mut TestAppContext) {
    let flow = open("Foo foo food\n".as_bytes(), cx);
    flow.find("foo", cx);
    flow.update_bar(cx, |bar, _, cx| bar.set_option(FindOption::Case, true, cx));
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    flow.keys("escape", cx);
    assert!(flow.bar(cx).is_none());
    assert!(flow.preview_focused(cx), "Esc focuses the preview");

    // ⌘E: Split V, the editor has the focus, so ⌘F searches the editor.
    flow.keys("cmd-e", cx);
    flow.keys("cmd-f", cx);
    assert!(!flow.searches_preview(cx));
    assert_eq!(flow.query(cx).text, "foo");
    assert!(flow.query(cx).case_sensitive);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    flow.update_bar(cx, |bar, window, cx| bar.set_query_text("food", window, cx));
    flow.keys("escape", cx);

    // ⌘E three times: Split H, Source, Read.
    flow.keys("cmd-e cmd-e cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    flow.keys("cmd-f", cx);
    assert!(flow.searches_preview(cx));
    assert_eq!(flow.query(cx).text, "food");
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
}

#[gpui::test]
fn text_in_links_code_tables_and_fences_is_found(cx: &mut TestAppContext) {
    let text = "A [alpha](https://alpha.example/alpha) link, `alpha` code and **al**pha.\n\n\
                | x | alpha |\n|---|---|\n\n```txt\nalpha\n```\n\n![alpha](alpha.png)\n";
    let flow = open(text.as_bytes(), cx);
    flow.find("alpha", cx);
    // The link label, the code span, "al" + "pha" over a style (#81 OQ-2),
    // the table cell and the fence. Not the URL, the image alt or its
    // file name (OQ-3).
    assert_eq!(flow.status(cx).as_deref(), Some("1/5"));
    assert_eq!(flow.marks(cx).0, vec!["alpha".to_owned(); 5]);
}

#[gpui::test]
fn options_give_the_same_matches_as_in_the_editor(cx: &mut TestAppContext) {
    // Plain text: the preview shows the same text as the source line.
    let line = "Foo foo food café cafés (foo) x_foo";
    let flow = open(format!("{line}\n").as_bytes(), cx);
    flow.keys("cmd-f", cx);
    let cases = [
        FindQuery::new("foo"),
        FindQuery {
            case_sensitive: true,
            ..FindQuery::new("foo")
        },
        FindQuery {
            whole_word: true,
            ..FindQuery::new("foo")
        },
        FindQuery {
            whole_word: true,
            ..FindQuery::new("café")
        },
        FindQuery {
            regex: true,
            ..FindQuery::new(r"^\w+")
        },
        FindQuery {
            regex: true,
            whole_word: true,
            ..FindQuery::new(r"f\w+")
        },
    ];
    for query in cases {
        let editor: Vec<String> = Matcher::new(&query)
            .unwrap()
            .unwrap()
            .find_all(line)
            .into_iter()
            .map(|range| line[range].to_owned())
            .collect();
        let set = query.clone();
        flow.update_bar(cx, move |bar, window, cx| bar.set_query(set, window, cx));
        assert_eq!(flow.marks(cx).0, editor, "{query:?}");
    }
}

#[gpui::test]
fn a_large_document_is_scanned_in_the_background(cx: &mut TestAppContext) {
    let paragraph = "some text with a needle in it\n\n";
    let count = FIND_BACKGROUND_BYTES / (paragraph.len() - 2) + 1;
    let flow = open(paragraph.repeat(count).as_bytes(), cx);
    let preview = flow.preview(cx);
    assert!(cx.read(|cx| preview.read(cx).find_text().len()) > FIND_BACKGROUND_BYTES);
    flow.find("needle", cx);
    let bar = flow.open_bar(cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), count);
    assert_eq!(flow.status(cx), Some(strings::find_count(Some(0), count)));
    assert_eq!(flow.marks(cx).1, Some(0));
}

#[gpui::test]
fn replace_is_disabled_in_the_preview(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    let before = flow.file_bytes();
    // ⌥⌘F shows the replace field, but the mode stays (#81 OQ-1).
    flow.keys("alt-cmd-f", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    let bar = flow.open_bar(cx);
    assert!(cx.read(|cx| bar.read(cx).replace_shown()));
    assert!(flow.shows("replace-field", cx));
    flow.type_text("foo", cx);
    assert_eq!(
        flow.status(cx).as_deref(),
        Some("1/3"),
        "the find field has the focus"
    );
    assert!(!cx.read(|cx| bar.read(cx).can_replace()));
    flow.update_bar(cx, |bar, window, cx| {
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("X", window, cx));
        bar.replace_one(window, cx);
        bar.replace_all(window, cx);
    });
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    assert!(!flow.document(cx).read_with(cx, |d, _| d.is_dirty()));
    assert_eq!(flow.file_bytes(), before);
}

#[gpui::test]
fn find_in_read_mode_changes_nothing(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    let before = flow.file_bytes();
    flow.find("foo", cx);
    flow.keys("cmd-g", cx);
    flow.keys("cmd-shift-g", cx);
    flow.keys("escape", cx);
    assert!(flow.bar(cx).is_none());
    assert!(!flow.shows("find-bar", cx));
    assert_eq!(flow.marks(cx), (Vec::new(), None), "the marks are gone");
    assert!(flow.preview_focused(cx));
    assert_eq!(flow.mode(cx), ViewMode::Read);
    // F-11: find does not change the buffer or the file.
    assert!(!flow.document(cx).read_with(cx, |d, _| d.is_dirty()));
    assert_eq!(flow.file_bytes(), before);
}

#[gpui::test]
fn collapsed_front_matter_is_not_searched(cx: &mut TestAppContext) {
    let flow = open("---\ntitle: word\n---\nA word here.\n".as_bytes(), cx);
    flow.find("word", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    let preview = flow.preview(cx);
    preview.update(cx, |preview, cx| preview.toggle_front_matter(cx));
    flow.draw(cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"), "#81 OQ-3");
    preview.update(cx, |preview, cx| preview.toggle_front_matter(cx));
    flow.draw(cx);
    let bar = flow.open_bar(cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), 2);
}

#[gpui::test]
fn in_a_split_mode_find_is_in_the_editor_and_the_preview_marks(cx: &mut TestAppContext) {
    // Owner, PR #167: in a split mode the editor keeps the focus and the
    // find bar; the preview marks the editor matches.
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);

    // A click in the preview does not give it the focus.
    let list = flow
        .visual(cx)
        .debug_bounds("preview-list")
        .expect("the preview shows");
    flow.visual(cx)
        .simulate_click(list.center(), Modifiers::none());
    flow.draw(cx);
    assert!(!flow.preview_focused(cx));
    assert!(flow.editor_focused(cx), "the editor keeps the focus");
    // With the focus in the file tree, a click in the preview gives it to
    // the editor (review of #167).
    let tree = cx
        .read(|cx| flow.view.read(cx).file_tree().cloned())
        .unwrap();
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| {
                window.focus(&tree.read(cx).focus_handle(cx), cx)
            })
            .unwrap()
    });
    flow.draw(cx);
    assert!(!flow.editor_focused(cx));
    flow.visual(cx)
        .simulate_click(list.center(), Modifiers::none());
    flow.draw(cx);
    assert!(flow.editor_focused(cx), "a click focuses the editor");

    flow.find("foo", cx);
    assert!(!flow.searches_preview(cx));
    assert_eq!(flow.status(cx).as_deref(), Some("1/3"));
    assert_eq!(flow.marks(cx), (vec!["foo".into(); 3], Some(0)));
    flow.keys("enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert_eq!(flow.marks(cx).1, Some(1), "the current match follows");
    flow.keys("escape", cx);
    assert_eq!(flow.marks(cx), (Vec::new(), None), "Esc removes the marks");
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
}

#[gpui::test]
fn the_preview_marks_only_editor_matches_that_show(cx: &mut TestAppContext) {
    // The editor finds "foo" in the text and in the link URL, not over
    // the style markers of `**fo**o`; the preview shows "foo" over the
    // style but not the URL. Only the plain "foo" shows an editor match.
    let text = "A foo, [link](https://foo.example), **fo**o.\n";
    let flow = open(text.as_bytes(), cx);
    flow.keys("cmd-e", cx);
    flow.find("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    let (found, current) = flow.marks(cx);
    assert_eq!(found, vec!["foo".to_owned()]);
    assert_eq!(current, Some(0));
    // The URL match: no current mark in the preview.
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/2"));
    assert_eq!(flow.marks(cx), (vec!["foo".to_owned()], None));
}

#[gpui::test]
fn a_mode_change_moves_the_bar_and_the_marks(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.find("foo", cx);
    assert!(flow.searches_preview(cx));
    // Split V and Split H: the bar moves to the editor, and the preview
    // marks its matches.
    for mode in [ViewMode::SplitVertical, ViewMode::SplitHorizontal] {
        flow.keys("cmd-e", cx);
        assert_eq!(flow.mode(cx), mode);
        assert!(!flow.searches_preview(cx));
        assert_eq!(flow.query(cx).text, "foo");
        assert_eq!(flow.marks(cx).0.len(), 3);
    }
    // Source mode has no preview: no marks there.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert!(!flow.searches_preview(cx));
    let bar = flow.open_bar(cx);
    assert_eq!(cx.read(|cx| bar.read(cx).matches().len()), 3);
    assert!(!cx.read(|cx| bar.read(cx).mirrors()));
    assert_eq!(flow.marks(cx), (Vec::new(), None));
    // Read mode has no editor: back to the preview.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert!(flow.searches_preview(cx));
    assert_eq!(flow.marks(cx).0.len(), 3);
}

#[gpui::test]
fn an_edit_updates_the_preview_marks_after_the_parse(cx: &mut TestAppContext) {
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-e", cx);
    flow.find("foo", cx);
    assert_eq!(flow.marks(cx).0.len(), 3);

    flow.focus_editor_at(0, cx);
    flow.type_text("foo ", cx);
    // The editor has 4 matches at once. Until the parse, the preview
    // shows the old text, and its marks are those of the old text.
    assert_eq!(flow.status(cx).as_deref(), Some("2/4"));
    assert_eq!(flow.marks(cx).0, vec!["foo".to_owned(); 3]);
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(flow.marks(cx).0, vec!["foo".to_owned(); 4]);
    assert_eq!(flow.marks(cx).1, Some(1));
}

#[gpui::test]
fn a_new_query_removes_the_old_marks_while_the_parse_waits(cx: &mut TestAppContext) {
    // Review of #167: while the preview waits for a parse, it keeps the
    // marks of the same query only.
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-e", cx);
    flow.find("foo", cx);
    flow.focus_editor_at(0, cx);
    flow.type_text("foo ", cx);
    assert_eq!(flow.marks(cx).0, vec!["foo".to_owned(); 3]);
    flow.update_bar(cx, |bar, window, cx| bar.set_query_text("baz", window, cx));
    assert_eq!(flow.status(cx).as_deref(), Some("1/1"));
    assert_eq!(flow.marks(cx), (Vec::new(), None), "no marks of foo");
    cx.executor().advance_clock(PARSE_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(flow.marks(cx), (vec!["baz".to_owned()], Some(0)));
}

#[gpui::test]
fn a_bar_from_source_mode_marks_the_preview(cx: &mut TestAppContext) {
    // A scan in Source mode has no hash of the text (no preview): a split
    // mode scans again for the marks, with the same current match.
    let flow = open(TEXT.as_bytes(), cx);
    let document = flow.document(cx);
    let set_mode = |mode, flow: &Flow, cx: &mut TestAppContext| {
        document.update_in(&mut flow.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx)
        });
        flow.draw(cx);
    };
    set_mode(ViewMode::Source, &flow, cx);
    flow.find("foo", cx);
    flow.keys("enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert_eq!(flow.marks(cx), (Vec::new(), None));
    set_mode(ViewMode::SplitVertical, &flow, cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));
    assert_eq!(flow.marks(cx), (vec!["foo".to_owned(); 3], Some(1)));
}

#[gpui::test]
fn a_crlf_file_gets_preview_marks(cx: &mut TestAppContext) {
    // The preview marks need the editor and the preview to have the same
    // text; a file with CRLF line ends must not break that.
    let flow = open(b"p0 foo\r\n\r\np1 foo\r\n", cx);
    flow.keys("cmd-e", cx);
    flow.find("foo", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    assert_eq!(flow.marks(cx), (vec!["foo".to_owned(); 2], Some(0)));
}

#[gpui::test]
fn with_scroll_sync_off_the_preview_only_marks(cx: &mut TestAppContext) {
    // Owner, PR #167: with scroll sync on, the preview follows the editor;
    // with it off, the preview marks the matches but does not scroll.
    let flow = open(
        paragraphs(LONG_PARAGRAPHS, &[FAR_PARAGRAPH, FARTHER_PARAGRAPH]).as_bytes(),
        cx,
    );
    flow.keys("cmd-e", cx);
    let document = flow.document(cx);
    document.update(cx, |document, cx| document.set_scroll_sync(false, cx));
    flow.draw(cx);
    let start = flow.top_lines(cx);
    flow.find("needle", cx);
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/2"));
    assert_eq!(flow.marks(cx).1, Some(1));
    assert_eq!(flow.top_lines(cx), start, "the preview did not scroll");

    // Sync on: the preview follows the editor to the match. Its top block
    // holds the editor's top line (or ends just above it: a blank line
    // maps to the block before it, TDD §9.2).
    document.update(cx, |document, cx| document.set_scroll_sync(true, cx));
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    let row = flow.editor_top_row(cx);
    let top = flow.top_lines(cx);
    assert!(
        (top.start..=top.end).contains(&row),
        "the preview top {top:?} has the editor top line {row}"
    );
    assert!(
        row > start.end,
        "the editor moved to the match, at line {row}"
    );
}

#[gpui::test]
fn find_in_a_preview_with_no_text_yet(cx: &mut TestAppContext) {
    // Review of #167: a new document's preview has an empty model until
    // its first parse; find from it must not panic.
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-n", cx);
    let document = flow.document(cx);
    document.update_in(&mut flow.visual(cx), |document, window, cx| {
        document.set_mode(ViewMode::Read, window, cx)
    });
    flow.draw(cx);
    flow.find("foo", cx);
    assert!(flow.searches_preview(cx));
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_NO_RESULTS));
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some(strings::FIND_NO_RESULTS));
}

#[gpui::test]
fn next_goes_to_a_marked_match_that_was_not_shown(cx: &mut TestAppContext) {
    // Review of #167: a bar that moves to the preview only marks the
    // first match from the top of the view; ⌘G goes to it, not past it.
    let flow = open(
        paragraphs(LONG_PARAGRAPHS, &[FAR_PARAGRAPH, FARTHER_PARAGRAPH]).as_bytes(),
        cx,
    );
    flow.keys("cmd-e", cx);
    flow.keys("cmd-f", cx);
    flow.type_text("needle", cx);
    assert!(!flow.searches_preview(cx));
    flow.keys("enter", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/2"));
    // Split H, Source, Read: the bar moves to the preview.
    flow.keys("cmd-e cmd-e cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
    assert!(flow.searches_preview(cx));
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"), "marked, not shown");
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("1/2"));
    assert!(flow.match_in_view(cx));
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/2"));
}

#[gpui::test]
fn a_reload_keeps_the_current_match(cx: &mut TestAppContext) {
    // Review of #167: when the file changes on disk, the current match in
    // Read mode is the same text, and ⌘G goes on after it.
    let flow = open(b"p0 foo\n\np1 foo\n\np2 foo\n", cx);
    flow.find("foo", cx);
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("2/3"));

    // A new paragraph with a match above all others.
    fs::write(&flow.path, b"new foo\n\np0 foo\n\np1 foo\n\np2 foo\n").unwrap();
    let document = flow.document(cx);
    document.update(cx, |document, cx| document.check_disk(cx));
    flow.draw(cx);
    assert!(flow.searches_preview(cx));
    assert_eq!(flow.status(cx).as_deref(), Some("3/4"), "still p1 foo");
    let (found, current) = flow.marks(cx);
    assert_eq!(found.len(), 4);
    let preview = flow.preview(cx);
    let at = cx.read(|cx| {
        let preview = preview.read(cx);
        let marks = preview.find_marks().unwrap();
        let start = marks.matches[current.unwrap()].start;
        preview.find_text().text()[..start]
            .rsplit('\n')
            .next()
            .unwrap()
            .to_owned()
    });
    assert_eq!(at, "p1 ");
    flow.keys("cmd-g", cx);
    assert_eq!(flow.status(cx).as_deref(), Some("4/4"));
}

#[gpui::test]
fn the_replace_text_moves_with_the_bar(cx: &mut TestAppContext) {
    // Review of #167: the bar moves between the panes with its replace
    // text.
    let flow = open(TEXT.as_bytes(), cx);
    flow.keys("cmd-e", cx);
    flow.keys("alt-cmd-f", cx);
    assert!(!flow.searches_preview(cx));
    flow.update_bar(cx, |bar, window, cx| {
        bar.set_query_text("foo", window, cx);
        bar.replace_input()
            .update(cx, |input, cx| input.set_value("X", window, cx));
    });
    let replace = |flow: &Flow, cx: &TestAppContext| {
        let bar = flow.open_bar(cx);
        cx.read(|cx| {
            let bar = bar.read(cx);
            (
                bar.replace_shown(),
                bar.replace_input().read(cx).value().to_string(),
            )
        })
    };
    // Split H, Source, Read: the bar moves to the preview.
    flow.keys("cmd-e cmd-e cmd-e", cx);
    assert!(flow.searches_preview(cx));
    assert_eq!(replace(&flow, cx), (true, "X".to_owned()));
    // Split V: back to the editor.
    flow.keys("cmd-e", cx);
    assert!(!flow.searches_preview(cx));
    assert_eq!(replace(&flow, cx), (true, "X".to_owned()));
}

/// The index of the first item of the preview of `flow` that `is` picks.
fn item_where(flow: &Flow, is: impl Fn(&Node) -> bool, cx: &TestAppContext) -> usize {
    let preview = flow.preview(cx);
    cx.read(|cx| {
        preview
            .read(cx)
            .document()
            .items
            .iter()
            .position(|item| is(&item.node))
            .expect("the document has the block")
    })
}

#[gpui::test]
fn the_scroll_to_a_match_keeps_the_layout_of_cells_and_list_items(cx: &mut TestAppContext) {
    // Review of #167 (finding 6): while the preview scrolls to a match, the
    // piece with the match has a wrapper (`with_reveal`), and the scroll
    // uses the match position in that layout. The wrapper must not change
    // how the text wraps, also in a table cell and a list item: the block
    // has the same height with and without it. Only the visible blocks are
    // measured, so the scroll also reaches blocks that are not measured.
    let long = "word ".repeat(120);
    let mut text = paragraphs(FILLER_PARAGRAPHS, &[]);
    text.push_str(&format!(
        "| a | b |\n|---|---|\n| short | {long}needle end |\n\n"
    ));
    text.push_str(&paragraphs(FILLER_PARAGRAPHS, &[]));
    text.push_str(&format!("- {long}needle end\n- x\n\n"));
    text.push_str(&paragraphs(FILLER_PARAGRAPHS, &[]));
    let flow = open_with(text.as_bytes(), Some(0), cx);
    let table = item_where(&flow, |node| matches!(node, Node::Table { .. }), cx);
    let list = item_where(&flow, |node| matches!(node, Node::List(_)), cx);
    flow.find("needle", cx);
    let preview = flow.preview(cx);
    let height = |item: usize, cx: &TestAppContext| {
        cx.read(|cx| preview.read(cx).item_height(item))
            .expect("the block shows")
    };
    for (step, item) in [table, list].into_iter().enumerate() {
        assert_eq!(flow.status(cx), Some(format!("{}/2", step + 1)));
        assert!(flow.match_in_view(cx), "the match in item {item}");
        let without = height(item, cx);
        // The text in the block wraps: it is much higher than the
        // one-line paragraph after it.
        assert!(
            without > height(item + 1, cx) * WRAPPED_LINES,
            "item {item} wraps"
        );
        // In a test, the update draws a frame: the one with the wrapper,
        // in which the scroll reads the match position.
        let current = flow.marks(cx).1;
        preview.update(cx, |preview, cx| {
            preview.set_find_current(current, true, cx)
        });
        assert_eq!(
            height(item, cx),
            without,
            "the wrapper keeps the layout of item {item}"
        );
        flow.draw(cx);
        flow.keys("cmd-g", cx);
    }
}
