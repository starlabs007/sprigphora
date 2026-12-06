//! Markdown commands, list continuation and bracket pairs in the editor
//! (E-10, E-7, TDD §7.1).
//!
//! The text logic is in [`sprig_markdown::commands`]. Here each result is
//! applied to the editor as one replace, which is one undo step (TDD §5.5).
//! Commands run only from a menu item or a key, never on load or save
//! (F-11).

use std::ops::Range;

use gpui::{App, Context, Entity, Focusable as _, Window};
use gpui_component::input::language_config::LanguageConfig;
use gpui_component::input::{
    AutoClosingPair, EditorState, Enter, IndentInline, OutdentInline, RopeExt as _,
    set_language_config,
};
use sprig_markdown::commands::{self, InlineStyle, LineCommand, PARAGRAPH_LEVEL, TextEdit};

use crate::{
    actions::{
        InsertLink, RemoveHeading, SetHeading, ToggleBold, ToggleBulletList, ToggleInlineCode,
        ToggleItalic, ToggleNumberedList, ToggleQuote, ToggleTaskList,
    },
    document_view::DocumentView,
    highlighter,
};

/// Characters that the editor closes as a pair (E-7, #52 Q4). Not `*` and
/// `_`: they also start list items, and emphasis is a command. Not `` ` ``:
/// with a pair, typing a ```` ``` ```` fence gives four backticks, and the
/// editor cannot know that a backtick is in code.
pub const AUTO_CLOSING_PAIRS: [(&str, &str); 3] = [("(", ")"), ("[", "]"), ("{", "}")];

/// A selection over more lines than this enables Remove Heading without a
/// check of each line: the check runs on each render, and a long selection
/// (Select All in a large file) would make each frame slow. The command
/// itself then changes nothing if no line is a heading.
///
/// Measured with `examples/heading_check_timing.rs` (release build, lines
/// with no heading, the worst case): the check costs about 75 ns per line,
/// one frame of the document view about 1.7 ms (Source and Split). 1,000
/// lines cost 4 % of a frame, 2,000 lines 9 %. The target is at most 5 %.
pub const MAX_HEADING_CHECK_LINES: usize = 1_000;

/// Overrides [`MAX_HEADING_CHECK_LINES`]: for the timing tool
/// `examples/heading_check_timing.rs` only, not a user setting.
#[derive(Clone, Copy, Debug)]
pub struct HeadingCheckLimit(pub usize);

impl gpui::Global for HeadingCheckLimit {}

/// Set the editing rules of the Markdown editor: the bracket pairs above,
/// and no extra indent after an open bracket (four spaces of indent make a
/// code block in Markdown). Enter keeps the indent of the line (E-7). Call
/// it once at start, after gpui-component is set up.
pub fn init(cx: &mut App) {
    let config = LanguageConfig::default()
        // Brackets give an extra indent level and split `(|)` on Enter.
        .brackets([])
        .auto_closing_pairs(
            AUTO_CLOSING_PAIRS
                .iter()
                .map(|(open, close)| AutoClosingPair::new(*open, *close)),
        );
    set_language_config(highlighter::EDITOR_LANGUAGE, config, cx);
}

/// Put `edit` in the editor as one undo step, then set its selection. A
/// reversed selection stays reversed.
///
/// Known limit: `set_selected_range` removes extra cursors, and gpui-base
/// has no public way to know whether there are any (TDD §7.1).
fn apply(editor: &Entity<EditorState>, edit: TextEdit, window: &mut Window, cx: &mut App) {
    editor.update(cx, |editor, cx| {
        let reversed = editor.is_selection_reversed();
        editor.set_selected_range(edit.range, cx);
        editor.replace(edit.text, window, cx);
        editor.set_selected_range_with_direction(edit.selection, reversed, cx);
    });
}

/// What a command did.
enum Outcome {
    /// Not for this command: the key goes on to the editor.
    Pass,
    /// The command took the key (and changed the text if it could).
    Done,
}

/// The line of the cursor, without a copy of the whole text.
fn cursor_line(editor: &EditorState) -> String {
    let text = editor.text();
    let row = text.offset_to_point(editor.cursor()).row;
    text.slice_line(row).to_string()
}

impl DocumentView {
    /// The editor, if a command can change its text now: the document is
    /// not read-only (`replace` ignores read-only) and the editor has the
    /// focus (the pane also holds the find fields).
    fn editable_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorState>> {
        let editor = self.editor()?;
        (!self.is_read_only() && editor.focus_handle(cx).is_focused(window)).then(|| editor.clone())
    }

    /// Run `command` on the text and selection, and apply its edit.
    /// `command` gives `None` to pass the key on, `Some(None)` to take it
    /// with no change. A list key (`list_key`) passes at once when the
    /// cursor line is no list item, or while an input method composes: the
    /// whole text is copied only for a list line.
    fn run_command(
        &mut self,
        list_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        command: impl FnOnce(&str, Range<usize>) -> Option<Option<TextEdit>>,
    ) -> Outcome {
        let Some(editor) = self.editable_editor(window, cx) else {
            return Outcome::Pass;
        };
        let state = editor.read(cx);
        if list_key && (state.is_composing() || !commands::is_list_item_line(&cursor_line(state))) {
            return Outcome::Pass;
        }
        let (text, selection) = (state.text().to_string(), state.selected_range());
        match command(&text, selection) {
            None => Outcome::Pass,
            Some(None) => Outcome::Done,
            Some(Some(edit)) => {
                apply(&editor, edit, window, cx);
                Outcome::Done
            }
        }
    }

    fn inline(&mut self, style: InlineStyle, window: &mut Window, cx: &mut Context<Self>) {
        self.run_command(false, window, cx, |text, selection| {
            Some(Some(commands::toggle_inline(text, selection, style)))
        });
    }

    fn line(&mut self, command: LineCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.run_command(false, window, cx, |text, selection| {
            Some(commands::apply_line_command(text, selection, command))
        });
    }

    pub(crate) fn toggle_bold(
        &mut self,
        _: &ToggleBold,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inline(InlineStyle::Bold, window, cx);
    }

    pub(crate) fn toggle_italic(
        &mut self,
        _: &ToggleItalic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inline(InlineStyle::Italic, window, cx);
    }

    pub(crate) fn toggle_inline_code(
        &mut self,
        _: &ToggleInlineCode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inline(InlineStyle::Code, window, cx);
    }

    pub(crate) fn insert_link(
        &mut self,
        _: &InsertLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_command(false, window, cx, |text, selection| {
            Some(Some(commands::insert_link(text, selection)))
        });
    }

    pub(crate) fn set_heading(
        &mut self,
        action: &SetHeading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::Heading(action.level), window, cx);
    }

    /// Remove Heading (⌥⌘0): the selected heading lines become paragraphs.
    pub(crate) fn remove_heading(
        &mut self,
        _: &RemoveHeading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::Heading(PARAGRAPH_LEVEL), window, cx);
    }

    /// Whether Remove Heading would change the text: a line that the
    /// selection touches is a heading. The editor pane has the handler of
    /// [`RemoveHeading`] only then, so the menu item and ⌥⌘0 are enabled
    /// only then. Called on each render of the pane (the pane renders again
    /// when the selection moves).
    pub fn selection_has_heading(&self, cx: &App) -> bool {
        let Some(editor) = self.editor() else {
            return false;
        };
        if self.is_read_only() {
            return false;
        }
        let state = editor.read(cx);
        let text = state.text();
        let selection = state.selected_range();
        let first = text.offset_to_point(selection.start).row;
        let end = text.offset_to_point(selection.end);
        // A selection that ends at a line start does not take that line,
        // as in the line commands.
        let last = if end.column == 0 && end.row > first {
            end.row - 1
        } else {
            end.row
        };
        let limit = cx
            .try_global::<HeadingCheckLimit>()
            .map_or(MAX_HEADING_CHECK_LINES, |limit| limit.0);
        if last - first >= limit {
            return true;
        }
        commands::has_heading_line(&text.slice_lines(first..last + 1).to_string())
    }

    pub(crate) fn toggle_bullet_list(
        &mut self,
        _: &ToggleBulletList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::BulletList, window, cx);
    }

    pub(crate) fn toggle_numbered_list(
        &mut self,
        _: &ToggleNumberedList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::NumberedList, window, cx);
    }

    pub(crate) fn toggle_task_list(
        &mut self,
        _: &ToggleTaskList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::TaskList, window, cx);
    }

    pub(crate) fn toggle_quote(
        &mut self,
        _: &ToggleQuote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line(LineCommand::Quote, window, cx);
    }

    /// List continuation (E-10): Enter in a list item. Runs before the
    /// editor gets Enter; other Enter presses go on to the editor as usual.
    pub(crate) fn list_enter(
        &mut self,
        action: &Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.secondary || action.shift {
            return;
        }
        let outcome = self.run_command(true, window, cx, |text, selection| {
            let edit = selection
                .is_empty()
                .then(|| commands::continue_list(text, selection.start))
                .flatten()?;
            Some(Some(edit))
        });
        if let Outcome::Done = outcome {
            cx.stop_propagation();
        }
    }

    /// Tab in a list item: indent the item (E-10). Else the editor indents.
    pub(crate) fn list_indent(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_tab(false, window, cx);
    }

    /// ⇧Tab in a list item: outdent the item (E-10).
    pub(crate) fn list_outdent(
        &mut self,
        _: &OutdentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_tab(true, window, cx);
    }

    fn list_tab(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) {
        // In a list item, Tab is a list key even when the item cannot move:
        // the editor would put spaces in the middle of the text.
        let outcome = self.run_command(true, window, cx, |text, selection| {
            commands::is_list_item_at(text, selection.clone())
                .then(|| commands::indent_list_item(text, selection, outdent))
        });
        if let Outcome::Done = outcome {
            cx.stop_propagation();
        }
    }
}
