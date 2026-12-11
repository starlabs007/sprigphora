//! Files that are not Markdown (F-3, issue #77, TDD §7.3): code opens in
//! Source mode only with colors, other text as plain text, a binary file
//! shows a notice, and none of it changes the bytes on disk (F-11).

use std::fs;

use gpui::{AppContext as _, HighlightStyle, TestAppContext};
use gpui_base::input::{EditorState, InputHighlighter as _};
use ropey::Rope;
use sprig_settings::LargeFileSettings;
use sprig_ui::{
    ThemeStore, ViewMode, code_highlighter::CodeHighlighter, file_kind::FileKind, strings,
};

use crate::{
    highlight_tests::{insert, repeated},
    settings_tests::{Setup, start},
    split_flow_tests::{Flow, disk_state, open_named},
};

/// Some Rust, with a keyword at byte 0 and a string after it.
const RUST: &str = "fn main() {\n    let s = \"text\";\n}\n";

/// The settings of the large-file tests: limits of 1 MB.
const LARGE_FILE_SETTINGS: &str =
    r#"{"large_files": {"preview_on_save_mb": 1, "plain_source_mb": 1}}"#;

/// The size of the large test text.
const MB: usize = 1024 * 1024;

/// A [`CodeHighlighter`] and an editor to give it its context.
struct Rig {
    setup: Setup,
    highlighter: CodeHighlighter,
    editor: gpui::Entity<EditorState>,
}

impl Rig {
    fn new(limits: LargeFileSettings, cx: &mut TestAppContext) -> Self {
        let setup = start(None, cx);
        let editor = cx
            .update(|cx| {
                setup.handle.update(cx, |_, window, cx| {
                    cx.new(|cx| EditorState::new(window, cx))
                })
            })
            .unwrap();
        Self {
            setup,
            highlighter: CodeHighlighter::new("rust", limits),
            editor,
        }
    }

    fn update(
        &mut self,
        edit: Option<gpui_base::input::InputEdit>,
        text: &Rope,
        cx: &mut TestAppContext,
    ) {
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

    /// The runs of `range`, with the code theme of the app.
    fn runs(
        &self,
        range: std::ops::Range<usize>,
        cx: &TestAppContext,
    ) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
        let theme = cx.read(|cx| ThemeStore::global(cx).shared().code());
        self.highlighter.styles(&range, &*theme)
    }

    fn color_at(
        &self,
        range: std::ops::Range<usize>,
        byte: usize,
        cx: &TestAppContext,
    ) -> Option<gpui::Hsla> {
        self.runs(range, cx)
            .into_iter()
            .find(|(r, _)| r.contains(&byte))
            .and_then(|(_, style)| style.color)
    }
}

#[gpui::test]
fn code_gets_colors_after_the_background_parse(cx: &mut TestAppContext) {
    let mut rig = Rig::new(LargeFileSettings::default(), cx);
    let text = Rope::from(RUST);
    rig.update(None, &text, cx);
    // The first parse runs in the background: the text shows first.
    assert!(rig.highlighter.is_parsing());
    assert_eq!(rig.color_at(0..text.len(), 0, cx), None);

    cx.run_until_parked();
    assert!(rig.highlighter.has_tree());
    let keyword = rig.color_at(0..text.len(), 0, cx);
    assert!(keyword.is_some(), "`fn` has a color");
    // The runs cover the range in order, as the editor needs them.
    let runs = rig.runs(0..text.len(), cx);
    assert_eq!(runs.first().unwrap().0.start, 0);
    assert_eq!(runs.last().unwrap().0.end, text.len());
    assert!(runs.windows(2).all(|w| w[0].0.end == w[1].0.start));

    // An edit parses on the UI thread: a new string gets its color at once.
    let string = RUST.find('"').unwrap();
    let string_color = rig.color_at(0..text.len(), string + 1, cx);
    assert!(string_color.is_some());
    let at = RUST.find('}').unwrap();
    let (edit, after) = insert(&text, at, "\"more\"");
    rig.update(Some(edit), &after, cx);
    assert!(!rig.highlighter.is_parsing());
    assert_eq!(rig.color_at(0..after.len(), at + 2, cx), string_color);
}

#[gpui::test]
fn edits_during_the_first_parse_of_code_are_kept(cx: &mut TestAppContext) {
    let mut rig = Rig::new(LargeFileSettings::default(), cx);
    let text = Rope::from(repeated("let x = 1;\n", MB / 4).as_str());
    rig.update(None, &text, cx);
    assert!(rig.highlighter.is_parsing());
    let (edit, after) = insert(&text, 0, "fn f() {}\n");
    rig.update(Some(edit), &after, cx);
    cx.run_until_parked();
    assert!(!rig.highlighter.is_parsing());
    let keyword = rig.color_at(0..20, 0, cx);
    assert!(keyword.is_some(), "the inserted `fn` has a color");
}

#[gpui::test]
fn code_over_the_plain_source_limit_has_no_colors(cx: &mut TestAppContext) {
    // TDD §11.4: over `large_files.plain_source_mb`, no colors.
    let text = Rope::from(repeated(RUST, MB).as_str());
    for (limit_mb, colored) in [(1, false), (2, true)] {
        let limits = LargeFileSettings {
            plain_source_mb: limit_mb,
            ..LargeFileSettings::default()
        };
        let mut rig = Rig::new(limits, cx);
        rig.update(None, &text, cx);
        cx.run_until_parked();
        assert_eq!(
            rig.color_at(0..20, 0, cx).is_some(),
            colored,
            "limit {limit_mb} MB"
        );
    }
}

impl Flow {
    fn kind(&self, cx: &TestAppContext) -> FileKind {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).kind())
    }

    pub(crate) fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    fn status_language(&self, cx: &TestAppContext) -> Option<&'static str> {
        self.kind(cx).label().filter(|_| self.shows("language", cx))
    }
}

#[gpui::test]
fn a_rust_file_opens_in_source_mode_only(cx: &mut TestAppContext) {
    let flow = open_named("main.rs", RUST.as_bytes(), "{}", cx);
    let before = disk_state(&flow.root);
    assert_eq!(flow.kind(cx), FileKind::Code("rust"));
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(flow.editor_text(cx), RUST);
    // No mode switch, the language in the status bar, no word count: the
    // word count item shows the file size (POL-06 OQ-5).
    assert!(!flow.shows("mode-switch", cx));
    assert_eq!(flow.status_language(cx), Some("Rust"));
    assert_eq!(flow.word_count(cx), None);
    assert!(flow.shows("word-count", cx));
    // No preview parse.
    assert!(flow.preview_items(cx).is_empty());

    // ⌘E does nothing.
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    // Nor does a mode command.
    let document = flow.document(cx);
    document.update_in(&mut flow.visual(cx), |document, window, cx| {
        document.set_mode(ViewMode::Read, window, cx);
        document.set_mode(ViewMode::SplitVertical, window, cx);
    });
    flow.draw(cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);

    // The Markdown commands are off: ⌘B changes nothing.
    flow.type_at_end("", cx);
    flow.keys("cmd-b", cx);
    assert_eq!(flow.editor_text(cx), RUST);
    // Nothing above wrote to disk (F-11).
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn a_text_file_opens_as_plain_text(cx: &mut TestAppContext) {
    let text = "# Not a heading\n\n- not a list\n";
    let flow = open_named("notes.txt", text.as_bytes(), "{}", cx);
    assert_eq!(flow.kind(cx), FileKind::PlainText);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(flow.editor_text(cx), text);
    assert_eq!(flow.status_language(cx), Some(strings::PLAIN_TEXT));
    assert!(!flow.shows("mode-switch", cx));
    assert!(flow.preview_items(cx).is_empty());
    // No list continuation: Enter after a list line adds a line break only.
    flow.type_at_end("", cx);
    flow.keys("enter", cx);
    assert_eq!(flow.editor_text(cx), format!("{text}\n"));
}

#[gpui::test]
fn a_binary_file_shows_a_notice_and_no_editor(cx: &mut TestAppContext) {
    let bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let flow = open_named("image.png", bytes, "{}", cx);
    let document = flow.document(cx);
    assert!(flow.shows("binary-file", cx));
    assert!(flow.shows("open-with-default-app", cx));
    assert!(cx.read(|cx| document.read(cx).editor().is_none()));
    assert!(cx.read(|cx| document.read(cx).document().is_none()));
    assert_eq!(
        cx.read(|cx| document.read(cx).binary_path().map(|p| p.to_path_buf())),
        Some(flow.root.join("image.png"))
    );
    assert_eq!(cx.read(|cx| document.read(cx).name()), "image.png");
    // The tab tooltip shows the path, as for a text file (#170).
    assert_eq!(
        cx.read(|cx| document.read(cx).tooltip()),
        Some(flow.root.join("image.png").to_string_lossy().into_owned())
    );
    assert!(!flow.shows("editor-pane", cx));
    assert_eq!(fs::read(flow.root.join("image.png")).unwrap(), bytes);
}

#[gpui::test]
fn edit_undo_and_save_of_code_keep_the_bytes(cx: &mut TestAppContext) {
    // F-11: CRLF, tabs, trailing spaces and no final line break stay.
    let bytes = b"fn main() {\r\n\tlet x = 1;   \r\n}";
    let flow = open_named("main.rs", bytes, "{}", cx);
    let before = disk_state(&flow.root);
    flow.type_at_end("// note", cx);
    flow.keys("cmd-z", cx);
    flow.keys("cmd-s", cx);
    assert_eq!(disk_state(&flow.root), before);

    // An edit that is saved changes only the edit.
    flow.type_at_end("\n", cx);
    flow.keys("cmd-s", cx);
    assert_eq!(
        fs::read(flow.root.join("main.rs")).unwrap(),
        b"fn main() {\r\n\tlet x = 1;   \r\n}\r\n"
    );
}

#[gpui::test]
fn a_large_code_file_has_no_colors_and_no_preview_notice(cx: &mut TestAppContext) {
    let text = repeated(RUST, MB + 1);
    let flow = open_named("big.rs", text.as_bytes(), LARGE_FILE_SETTINGS, cx);
    assert_eq!(flow.mode(cx), ViewMode::Source);
    assert_eq!(
        flow.large_file_notice(cx),
        Some(strings::LARGE_FILE_NO_COLORS)
    );
}
