//! Colors of a file that is not Markdown in the editor (F-3, TDD §7.3).
//!
//! [`CodeHighlighter`] is our `InputHighlighter` for a code file. It uses
//! the gpui-component highlighter of the language (the same grammars and
//! theme as the code fences, M-8), but keeps the editing rules of our
//! editor language: the editor language stays
//! [`highlighter::EDITOR_LANGUAGE`], so no auto pairs or indent rules of the
//! language apply (F-11, #77 decision 6).
//!
//! - The first parse, and a parse after an unknown change (a new text),
//!   runs on the background executor. Until it ends, the text has no
//!   colors.
//! - An edit parses on the UI thread within [`UI_PARSE_BUDGET`]. Over it,
//!   the old tree paints, and a parse goes on in the background.
//! - Edits that come while a background parse runs wait in a queue, and go
//!   to its result when it ends.
//! - Over `large_files.plain_source_mb`, no colors and no parse (§11.4).
//!
//! The highlighter only reads the editor text (F-11).

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{AppContext as _, Context, HighlightStyle, SharedString, Task, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit as EditorEdit, InputHighlighter,
    InputHighlighterFactory,
};
use gpui_component::highlighter::SyntaxHighlighter;
use ropey::Rope;
use sprig_highlight::{InputEdit, UI_PARSE_BUDGET};
use sprig_settings::LargeFileSettings;

use crate::highlighter::{self, cover, tree_sitter_edit};

/// A factory that makes a [`CodeHighlighter`] for `language` (a registry
/// name of [`crate::code::LANGUAGES`]) with the large-file `limits`.
pub fn factory(language: &'static str, limits: LargeFileSettings) -> InputHighlighterFactory {
    Rc::new(move |_editor_language: &str| {
        Some(Box::new(CodeHighlighter::new(language, limits)) as Box<dyn InputHighlighter>)
    })
}

/// The parse state of one editor. Shared with the task of a background
/// parse, which gives its highlighter back here.
#[derive(Default)]
struct CodeState {
    /// The highlighter that paints. Its tree has every edit, but its last
    /// parse can be older (then a background parse runs). `None` until the
    /// first parse ends.
    highlighter: Option<SyntaxHighlighter>,
    /// A background parse that runs. Dropping it stops it.
    task: Option<Task<()>>,
    /// Edits that came while the background parse ran, in order, each with
    /// the text after it.
    queued: Vec<(InputEdit, Rope)>,
}

/// Colors of one code file in the editor.
pub struct CodeHighlighter {
    language: &'static str,
    /// Over [`LargeFileSettings::plain_source_mb`], no colors.
    limits: LargeFileSettings,
    state: Rc<RefCell<CodeState>>,
}

impl CodeHighlighter {
    /// A highlighter for `language` with the large-file `limits`.
    pub fn new(language: &'static str, limits: LargeFileSettings) -> Self {
        Self {
            language,
            limits,
            state: Rc::default(),
        }
    }

    /// True once a parse paints the text.
    pub fn has_tree(&self) -> bool {
        self.state.borrow().highlighter.is_some()
    }

    /// True while a background parse runs.
    pub fn is_parsing(&self) -> bool {
        self.state.borrow().task.is_some()
    }

    /// The editor text changed by `edit` (none: an unknown change) to
    /// `text`.
    fn text_changed(
        &mut self,
        edit: Option<&EditorEdit>,
        text: &Rope,
        cx: &mut Context<EditorState>,
    ) {
        let mut state = self.state.borrow_mut();
        if self.limits.plain_source(text.len() as u64) {
            *state = CodeState::default();
            return;
        }
        let edit = edit
            .map(tree_sitter_edit)
            .filter(|_| state.highlighter.is_some() || state.task.is_some());
        let Some(edit) = edit else {
            // A new text: the old tree does not fit it.
            *state = CodeState::default();
            drop(state);
            spawn_parse(&self.state, self.language, text.clone(), cx);
            return;
        };
        if state.task.is_some() {
            if let Some(highlighter) = state.highlighter.as_mut() {
                highlighter.edit_tree(Some(edit), text);
            }
            state.queued.push((edit, text.clone()));
            return;
        }
        let done = state
            .highlighter
            .as_mut()
            .is_some_and(|highlighter| highlighter.update(Some(edit), text, Some(UI_PARSE_BUDGET)));
        drop(state);
        if !done {
            spawn_parse(&self.state, self.language, text.clone(), cx);
        }
    }
}

impl InputHighlighter for CodeHighlighter {
    fn language(&self) -> SharedString {
        highlighter::EDITOR_LANGUAGE.into()
    }

    fn update(
        &mut self,
        edit: Option<EditorEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        self.text_changed(edit.as_ref(), text, cx);
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let state = self.state.borrow();
        let runs = state
            .highlighter
            .as_ref()
            .map(|highlighter| highlighter.styles(range, resolver))
            .unwrap_or_default();
        cover(range, runs)
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        // No folds in v1.0 (E-11 is P2).
        Vec::new()
    }
}

/// Parse all of `text` in `language` on the background executor. When it
/// ends, its highlighter takes the queued edits and paints; the editor
/// draws again.
fn spawn_parse(
    state: &Rc<RefCell<CodeState>>,
    language: &'static str,
    text: Rope,
    cx: &mut Context<EditorState>,
) {
    let parse = cx.background_spawn(async move {
        let mut highlighter = SyntaxHighlighter::new(language);
        highlighter.update(None, &text, None);
        highlighter
    });
    let shared = state.clone();
    let task = cx.spawn(async move |editor, cx| {
        let mut highlighter = parse.await;
        let again = {
            let mut state = shared.borrow_mut();
            state.task = None;
            let queued = std::mem::take(&mut state.queued);
            let done = match queued.split_last() {
                None => true,
                Some(((last, text), earlier)) => {
                    for (edit, text) in earlier {
                        highlighter.edit_tree(Some(*edit), text);
                    }
                    highlighter.update(Some(*last), text, Some(UI_PARSE_BUDGET))
                }
            };
            let text = highlighter.text().clone();
            state.highlighter = Some(highlighter);
            (!done).then_some(text)
        };
        let _ = editor.update(cx, |_, cx| {
            if let Some(text) = again {
                spawn_parse(&shared, language, text, cx);
            }
            cx.notify();
        });
    });
    state.borrow_mut().task = Some(task);
}
