//! gpui tests for the editor highlighter (issue #49, TDD §7.2): the first
//! parse runs in the background (the text shows first), edits during a
//! background parse are kept, and an edit over the time budget goes on in
//! the background.

use std::ops::Range;

use gpui::{AppContext as _, HighlightStyle, TestAppContext};
use gpui_base::input::{
    EditorState, HighlightStyleResolver, InputEdit, InputHighlighter as _, Point,
};
use ropey::Rope;
use sprig_settings::LargeFileSettings;
use sprig_theme::MdToken;
use sprig_ui::{
    ThemeStore,
    code::{self, CodeKey},
    highlighter::MdHighlighter,
    theme::{highlight_style, hsla},
};

use crate::settings_tests::{Setup, start};

/// The size of the large test text (issue #49: "open a 1 MB file").
const MB: usize = 1024 * 1024;

/// A code style resolver with no styles: the Markdown styles come from our
/// theme.
struct NoCodeStyles;

impl HighlightStyleResolver for NoCodeStyles {
    fn style(&self, _: &str) -> Option<HighlightStyle> {
        None
    }
}

/// `unit` repeated to about `size` bytes.
pub(crate) fn repeated(unit: &str, size: usize) -> String {
    unit.repeat(size / unit.len() + 1)
}

/// The edit that inserts `inserted` (one line, no line break) at `byte` of
/// `before`, and the text after it.
pub(crate) fn insert(before: &Rope, byte: usize, inserted: &str) -> (InputEdit, Rope) {
    let text = before.to_string();
    let row = text[..byte].matches('\n').count();
    let column = byte - text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let mut after = before.clone();
    after.insert(byte, inserted);
    let at = Point::new(row, column);
    let edit = InputEdit {
        start_byte: byte,
        old_end_byte: byte,
        new_end_byte: byte + inserted.len(),
        start_position: at,
        old_end_position: at,
        new_end_position: Point::new(row, column + inserted.len()),
    };
    (edit, after)
}

/// A highlighter that paints with the active theme, and an editor to give
/// it its context.
struct Rig {
    setup: Setup,
    highlighter: MdHighlighter,
    editor: gpui::Entity<EditorState>,
}

impl Rig {
    fn new(cx: &mut TestAppContext) -> Self {
        let setup = start(None, cx);
        let highlighter = cx.read(|cx| {
            MdHighlighter::new(
                ThemeStore::global(cx).shared(),
                LargeFileSettings::default(),
            )
        });
        let editor = cx
            .update(|cx| {
                setup.handle.update(cx, |_, window, cx| {
                    cx.new(|cx| EditorState::new(window, cx))
                })
            })
            .unwrap();
        Self {
            setup,
            highlighter,
            editor,
        }
    }

    /// The editor gives the highlighter a change, as it does after an edit.
    fn update(&mut self, edit: Option<InputEdit>, text: &Rope, cx: &mut TestAppContext) {
        let Self {
            setup,
            highlighter,
            editor,
        } = self;
        cx.update(|cx| {
            setup.handle.update(cx, |_, window, cx| {
                editor.update(cx, |_, cx| {
                    highlighter.update(edit, text, false, window, cx)
                })
            })
        })
        .unwrap();
    }

    /// The style of the first run that holds `byte`.
    fn style_at(&self, range: Range<usize>, byte: usize) -> HighlightStyle {
        self.highlighter
            .styles(&range, &NoCodeStyles)
            .into_iter()
            .find(|(r, _)| r.contains(&byte))
            .map(|(_, style)| style)
            .unwrap_or_default()
    }
}

/// The editor style of `token` in the active (light) theme.
fn token_style(token: MdToken) -> HighlightStyle {
    highlight_style(sprig_theme::builtin(sprig_theme::Appearance::Light).markdown(token))
}

#[gpui::test]
fn the_text_shows_before_the_styles_of_a_large_file(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let text = Rope::from(repeated("# Title\n\nSome *text* here.\n\n", MB).as_str());
    rig.update(None, &text, cx);
    // The UI thread did not parse: no styles yet, the parse runs.
    assert!(!rig.highlighter.has_tree());
    assert!(rig.highlighter.is_parsing());
    let title = 2;
    assert_eq!(rig.style_at(0..30, title), HighlightStyle::default());

    cx.run_until_parked();
    assert!(rig.highlighter.has_tree());
    assert!(!rig.highlighter.is_parsing());
    let heading = token_style(MdToken::Heading1Text);
    assert!(heading.color.is_some());
    assert_eq!(rig.style_at(0..30, title).color, heading.color);
    assert_eq!(
        heading.color.map(|c| c.to_rgb()),
        sprig_theme::builtin(sprig_theme::Appearance::Light)
            .markdown(MdToken::Heading1Text)
            .fg
            .map(|c| hsla(c).to_rgb())
    );
}

#[gpui::test]
fn edits_during_the_first_parse_are_kept(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let text = Rope::from(repeated("Some text here.\n\n", MB / 4).as_str());
    rig.update(None, &text, cx);
    assert!(rig.highlighter.is_parsing());
    // While the parse runs, the paragraph at the start becomes a heading.
    let (edit, after) = insert(&text, 0, "# ");
    rig.update(Some(edit), &after, cx);
    cx.run_until_parked();
    assert!(!rig.highlighter.is_parsing());
    let heading = token_style(MdToken::Heading1Text).color;
    assert!(heading.is_some());
    assert_eq!(rig.style_at(0..20, 4).color, heading);
}

#[gpui::test]
fn an_edit_over_the_budget_goes_on_in_the_background(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    // No headings: in tree-sitter-md each edit parses all the blocks again,
    // far over the budget (TDD §7.2).
    let text = Rope::from(repeated("Some text here.\n\n", MB).as_str());
    rig.update(None, &text, cx);
    cx.run_until_parked();
    assert!(rig.highlighter.has_tree());

    let middle = text.len() / 2;
    let line = text.to_string()[..middle].rfind("\n\n").unwrap() + 2;
    let (edit, after) = insert(&text, line, "# ");
    rig.update(Some(edit), &after, cx);
    assert!(rig.highlighter.is_parsing(), "the edit is over the budget");
    // Meanwhile the old tree paints the new text: the rest keeps its place.
    let heading = token_style(MdToken::Heading1Text).color;
    assert_ne!(rig.style_at(line..line + 20, line + 4).color, heading);

    cx.run_until_parked();
    assert!(!rig.highlighter.is_parsing());
    assert_eq!(rig.style_at(line..line + 20, line + 4).color, heading);
    // The window still draws.
    cx.update(|cx| {
        rig.setup
            .handle
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
    })
    .unwrap();
}

#[gpui::test]
fn over_the_plain_source_limit_only_block_styles_show(cx: &mut TestAppContext) {
    // TDD §11.4: no inline styles over `large_files.plain_source_mb`.
    let text = Rope::from(repeated("# Title\n\nSome *text* here.\n\n", MB).as_str());
    let emphasis = "# Title\n\nSome *".len();
    let title = 2;
    for (limit_mb, inline) in [(1, false), (2, true)] {
        let mut rig = Rig::new(cx);
        rig.highlighter = cx.read(|cx| {
            MdHighlighter::new(
                ThemeStore::global(cx).shared(),
                LargeFileSettings {
                    plain_source_mb: limit_mb,
                    ..LargeFileSettings::default()
                },
            )
        });
        rig.update(None, &text, cx);
        cx.run_until_parked();
        let heading = token_style(MdToken::Heading1Text).color;
        assert_eq!(rig.style_at(0..40, title).color, heading);
        let italic = rig.style_at(0..40, emphasis).font_style;
        assert_eq!(italic.is_some(), inline, "limit {limit_mb} MB");
    }
}

/// The colored runs of `fence` (a byte range of the editor text), from the
/// start of the fence. The Markdown code block style has a background but
/// no color, so a run with a color is a code color.
fn fence_runs(rig: &Rig, fence: Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
    rig.highlighter
        .styles(&fence, &NoCodeStyles)
        .into_iter()
        .filter(|(_, style)| style.color.is_some())
        .map(|(r, style)| (r.start - fence.start..r.end - fence.start, style))
        .collect()
}

/// The color and font style of each byte that `runs` color.
fn code_style_by_byte(
    runs: &[(Range<usize>, HighlightStyle)],
) -> Vec<(usize, Option<gpui::Hsla>, Option<gpui::FontStyle>)> {
    runs.iter()
        .filter(|(_, style)| style.color.is_some())
        .flat_map(|(r, style)| {
            r.clone()
                .map(move |byte| (byte, style.color, style.font_style))
        })
        .collect()
}

/// A Markdown text with one Rust fence of `code`, and the byte range of
/// the code in it.
fn rust_fence(code: &str) -> (Rope, Range<usize>) {
    let text = format!("Some text.\n\n```rust\n{code}\n```\n");
    let start = text.find(code).unwrap();
    // The fence content has the line break of its last line.
    (Rope::from(text.as_str()), start..start + code.len() + 1)
}

#[gpui::test]
fn a_fence_shows_plain_first_then_colored(cx: &mut TestAppContext) {
    // M-8: the colors of a fence are made in the background. The code is
    // in no other test, so its colors are not in the cache.
    let mut rig = Rig::new(cx);
    let (text, fence) = rust_fence("fn plain_first() -> u32 { 42 } // M1-05");
    rig.update(None, &text, cx);
    cx.run_until_parked();
    assert!(rig.highlighter.has_tree());
    assert!(fence_runs(&rig, fence.clone()).is_empty(), "plain first");

    cx.run_until_parked();
    let runs = fence_runs(&rig, fence.clone());
    assert!(!runs.is_empty(), "then colored");
    // `fn` is a keyword.
    assert!(runs.iter().any(|(r, s)| r.start == 0 && s.color.is_some()));
}

#[gpui::test]
fn a_fence_has_the_same_colors_in_the_editor_and_the_preview(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let code = "let same = vec![1, 2]; // M1-05 editor and preview";
    let (text, fence) = rust_fence(code);
    rig.update(None, &text, cx);
    cx.run_until_parked();
    let _ = fence_runs(&rig, fence.clone());
    cx.run_until_parked();
    let editor = fence_runs(&rig, fence);
    assert!(!editor.is_empty());

    // The preview colors the code of its model (without the last line
    // break) with the theme of the components, as the editor does.
    let theme = cx.read(|cx| ThemeStore::global(cx).shared().code());
    let preview = code::highlight("rust", &format!("{code}\n"), &theme);
    let key = CodeKey::new("rust", [code, "\n"], &theme);
    assert_eq!(code::cached(&key).as_deref(), Some(&*preview));
    // The editor lays the code colors over the code block background.
    assert_eq!(code_style_by_byte(&editor), code_style_by_byte(&preview));
}
