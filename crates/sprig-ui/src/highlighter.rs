//! Markdown source colors in the editor (M-7, M-10, A-3a; TDD §7.2).
//!
//! [`MdHighlighter`] is our `InputHighlighter` for the gpui-component editor.
//! The parse and the tokens come from `sprig-highlight`; this module adds
//! what needs gpui: the token styles of the active theme, the front matter
//! colors (the gpui-component highlighter for YAML or TOML), the code fence
//! colors (M-8, through [`crate::code`], as the preview), and the runs in
//! the form the editor wants (ordered, covering the painted range).
//!
//! The highlighter only reads the editor text (F-11).

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    AppContext as _, AsyncApp, Context, HighlightStyle, SharedString, Task, WeakEntity, Window,
};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit as EditorEdit, InputHighlighter,
    InputHighlighterFactory,
};
use gpui_component::highlighter::SyntaxHighlighter;
use ropey::Rope;
use sprig_highlight::{
    BlockParser, BlockTree, Embedded, Highlighter, InputEdit, Point, UI_PARSE_BUDGET,
};
use sprig_settings::LargeFileSettings;

use crate::{
    code::{self, CodeKey, Pending},
    theme::{SharedTheme, highlight_style},
};

/// The editor language name. Empty, as for an editor with no language:
/// gpui-component then keeps its default editing rules (no auto pairs), so
/// typing is the same with and without colors. The Markdown editing
/// commands are our own (E-10).
pub const EDITOR_LANGUAGE: &str = "";

/// Languages of front matter that get code colors here (M-10). Fences
/// (M-8) get theirs through [`crate::code`].
const FRONT_MATTER_LANGUAGES: [&str; 2] = [sprig_highlight::YAML, sprig_highlight::TOML];

/// A factory that makes an [`MdHighlighter`] for each editor, with the
/// large-file `limits`.
pub fn factory(theme: SharedTheme, limits: LargeFileSettings) -> InputHighlighterFactory {
    Rc::new(move |_language: &str| {
        Some(Box::new(MdHighlighter::new(theme.clone(), limits)) as Box<dyn InputHighlighter>)
    })
}

/// A factory that makes no highlighter: plain text in one color
/// (`editor.markdown_highlighting` off).
pub fn no_factory() -> InputHighlighterFactory {
    Rc::new(|_language: &str| None)
}

/// The gpui-component highlighter of the front matter, and the text it
/// has parsed.
struct FrontMatter {
    language: String,
    text: String,
    highlighter: SyntaxHighlighter,
}

/// The parse state of one editor. Shared with the task of a background
/// parse, which gives its tree back here.
#[derive(Default)]
struct ParseState {
    /// The tree that paints: the last parse, with every later edit given to
    /// it (its text is the editor text). `None` until the first parse ends:
    /// the text shows without styles.
    tree: Option<BlockTree>,
    /// The parser of the UI thread.
    parser: BlockParser,
    /// A background parse that runs. Dropping it stops it.
    task: Option<Task<()>>,
    /// Edits that came while the background parse ran, in order, and the
    /// text after the last of them.
    queued: Vec<InputEdit>,
    text: Rope,
}

/// Markdown source colors for one editor.
pub struct MdHighlighter {
    state: Rc<RefCell<ParseState>>,
    tokens: RefCell<Highlighter>,
    theme: SharedTheme,
    /// Over [`LargeFileSettings::plain_source_mb`], block styles only, no
    /// inline styles (TDD §11.4).
    limits: LargeFileSettings,
    front_matter: RefCell<Option<FrontMatter>>,
    /// Fences whose colors are made in the background.
    pending: Pending,
    /// The editor and its app, to make fence colors in the background and
    /// paint again when they are ready. Set by the first update.
    editor: RefCell<Option<(WeakEntity<EditorState>, AsyncApp)>>,
}

impl MdHighlighter {
    /// A highlighter that paints with the active theme of `theme`, with the
    /// large-file `limits`.
    pub fn new(theme: SharedTheme, limits: LargeFileSettings) -> Self {
        Self {
            state: Rc::default(),
            tokens: RefCell::new(Highlighter::new()),
            theme,
            limits,
            front_matter: RefCell::new(None),
            pending: Pending::default(),
            editor: RefCell::new(None),
        }
    }

    /// True if a tree paints the text (the first parse has ended).
    pub fn has_tree(&self) -> bool {
        self.state.borrow().tree.is_some()
    }

    /// True while a background parse runs.
    pub fn is_parsing(&self) -> bool {
        self.state.borrow().task.is_some()
    }

    /// Parse all of `text` now, on this thread. For tests and tools: the
    /// editor uses [`InputHighlighter::update`].
    pub fn parse_now(&mut self, text: &Rope) {
        let mut state = self.state.borrow_mut();
        state.task = None;
        state.queued.clear();
        state.text = text.clone();
        state.tree = state.parser.parse(text, None, None);
    }

    /// The editor text changed by `edit` (none: an unknown change) to
    /// `text`.
    ///
    /// - No tree yet, or an unknown change: parse all of the text in the
    ///   background, then once more (the "warm" parse: it makes the next
    ///   edit fast). Until then the text has no styles.
    /// - A background parse runs: move the painting tree with the edit and
    ///   keep the edit for when the parse ends.
    /// - Else: parse on this thread within [`UI_PARSE_BUDGET`]; over it,
    ///   go on in the background.
    fn text_changed(
        &mut self,
        edit: Option<&EditorEdit>,
        text: &Rope,
        cx: &mut Context<EditorState>,
    ) {
        let edit = edit.map(tree_sitter_edit);
        let mut state = self.state.borrow_mut();
        state.text = text.clone();
        let Some(edit) = edit.filter(|_| state.tree.is_some() || state.task.is_some()) else {
            state.tree = None;
            state.queued.clear();
            drop(state);
            spawn_parse(&self.state, None, text.clone(), true, cx);
            return;
        };
        if let Some(tree) = state.tree.as_mut() {
            tree.edit(&edit, text);
        }
        if state.task.is_some() {
            state.queued.push(edit);
            return;
        }
        drop(state);
        parse_on_ui_thread(&self.state, cx);
    }

    /// Styles of the fence `embedded` (M-8), clipped to `range`, if its
    /// colors are ready. Else they are made in the background, and the
    /// fence is plain until then.
    fn fence_styles(
        &self,
        embedded: &Embedded,
        text: &Rope,
        range: &Range<usize>,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(language) = code::fence_language(&embedded.language) else {
            return Vec::new();
        };
        let theme = self.theme.code();
        let slice = text.slice(embedded.range.clone());
        let key = CodeKey::new(language, slice.chunks(), &theme);
        let Some(runs) = code::cached(&key) else {
            if let Some((editor, cx)) = &*self.editor.borrow() {
                let editor = editor.clone();
                code::request(
                    key,
                    slice.to_string(),
                    theme,
                    &self.pending,
                    cx,
                    move |cx| {
                        editor.update(cx, |_, cx| cx.notify()).ok();
                    },
                );
            }
            return Vec::new();
        };
        let base = embedded.range.start;
        runs.iter()
            .map(|(r, style)| (r.start + base..r.end + base, *style))
            .filter(|(r, _)| r.start < range.end && range.start < r.end)
            .map(|(r, style)| (r.start.max(range.start)..r.end.min(range.end), style))
            .collect()
    }

    /// Styles of the code in `embedded`, clipped to `range`. Front matter
    /// only (M-10); the highlighter of the last front matter is kept.
    fn code_styles(
        &self,
        embedded: &Embedded,
        text: &Rope,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if !FRONT_MATTER_LANGUAGES.contains(&embedded.language.as_str()) {
            return Vec::new();
        }
        let code = text.slice(embedded.range.clone()).to_string();
        let mut cache = self.front_matter.borrow_mut();
        let fresh = cache
            .as_ref()
            .is_some_and(|fm| fm.language == embedded.language && fm.text == code);
        if !fresh {
            let mut highlighter = SyntaxHighlighter::new(&embedded.language);
            highlighter.update(None, &Rope::from(code.as_str()), None);
            *cache = Some(FrontMatter {
                language: embedded.language.clone(),
                text: code,
                highlighter,
            });
        }
        let Some(front_matter) = cache.as_ref() else {
            return Vec::new();
        };
        let base = embedded.range.start;
        let local = range.start.saturating_sub(base)..range.end.saturating_sub(base);
        front_matter
            .highlighter
            .styles(&local, resolver)
            .into_iter()
            .map(|(r, style)| (r.start + base..r.end + base, style))
            .filter(|(r, _)| r.start < r.end)
            .collect()
    }
}

impl InputHighlighter for MdHighlighter {
    fn language(&self) -> SharedString {
        EDITOR_LANGUAGE.into()
    }

    fn update(
        &mut self,
        edit: Option<EditorEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        self.editor
            .borrow_mut()
            .get_or_insert_with(|| (cx.weak_entity(), cx.to_async()));
        self.text_changed(edit.as_ref(), text, cx);
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let state = self.state.borrow();
        let Some(tree) = &state.tree else {
            return vec![(range.clone(), HighlightStyle::default())];
        };
        let theme = self.theme.get();
        let inline = !self.limits.plain_source(tree.text().len() as u64);
        let runs = self.tokens.borrow_mut().tokens(tree, range.clone(), inline);
        let markdown: Vec<_> = sprig_highlight::resolve(&runs, |token| theme.markdown(token))
            .into_iter()
            .map(|(r, style)| (r, highlight_style(style)))
            .collect();
        let mut code = Vec::new();
        for embedded in sprig_highlight::embedded(tree, range.clone()) {
            if embedded.front_matter {
                code.extend(self.code_styles(&embedded, tree.text(), range, resolver));
            } else if inline {
                // Over the plain source limit, fences are plain too.
                code.extend(self.fence_styles(&embedded, tree.text(), range));
            }
        }
        cover(range, overlay(markdown, code))
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        // No folds in v1.0 (E-11 is P2).
        Vec::new()
    }
}

/// Parse the text of `state` on the UI thread, from its tree (which has
/// every edit), within [`UI_PARSE_BUDGET`]. Over the budget, the tree stays
/// for painting and the parse goes on in the background.
fn parse_on_ui_thread(state: &Rc<RefCell<ParseState>>, cx: &mut Context<EditorState>) {
    let mut guard = state.borrow_mut();
    let ParseState {
        tree, parser, text, ..
    } = &mut *guard;
    let Some(old) = tree.clone() else {
        return;
    };
    if let Some(new) = parser.parse(text, Some(&old), Some(UI_PARSE_BUDGET)) {
        *tree = Some(new);
        return;
    }
    let text = text.clone();
    drop(guard);
    spawn_parse(state, Some(old), text, false, cx);
}

/// Parse `text` in the background, from `old` (with every edit) or from
/// nothing. With `warm`, parse once more with no edit (TDD §7.2). The tree
/// goes back to `state`; edits that came meanwhile are given to it, and
/// their parse runs as after an edit.
fn spawn_parse(
    state: &Rc<RefCell<ParseState>>,
    old: Option<BlockTree>,
    text: Rope,
    warm: bool,
    cx: &mut Context<EditorState>,
) {
    let parse = cx.background_spawn(async move {
        let mut parser = BlockParser::new();
        let tree = parser
            .parse(&text, old.as_ref(), None)
            .expect("no budget: always a tree");
        if warm {
            parser
                .parse(&text, Some(&tree), None)
                .expect("no budget: always a tree")
        } else {
            tree
        }
    });
    let shared = state.clone();
    let task = cx.spawn(async move |editor, cx| {
        let tree = parse.await;
        let _ = editor.update(cx, |_, cx| {
            let mut state = shared.borrow_mut();
            state.task = None;
            let queued = std::mem::take(&mut state.queued);
            let mut tree = tree;
            for edit in &queued {
                tree.edit(edit, &state.text);
            }
            state.tree = Some(tree);
            drop(state);
            if !queued.is_empty() {
                parse_on_ui_thread(&shared, cx);
            }
            // Paint with the new tree.
            cx.notify();
        });
    });
    state.borrow_mut().task = Some(task);
}

/// The edit in tree-sitter form.
pub(crate) fn tree_sitter_edit(edit: &EditorEdit) -> InputEdit {
    let point = |p: &gpui_base::input::Point| Point::new(p.row, p.column);
    InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: point(&edit.start_position),
        old_end_position: point(&edit.old_end_position),
        new_end_position: point(&edit.new_end_position),
    }
}

/// Lay `top` over `base` (each ordered, without overlaps): where both have
/// a run, the style of `top` wins field by field.
fn overlay(
    base: Vec<(Range<usize>, HighlightStyle)>,
    top: Vec<(Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if top.is_empty() {
        return base;
    }
    let mut cuts: Vec<usize> = base
        .iter()
        .chain(&top)
        .flat_map(|(r, _)| [r.start, r.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let style_at = |runs: &[(Range<usize>, HighlightStyle)], at: usize| {
        let ix = runs.partition_point(|(r, _)| r.end <= at);
        runs.get(ix)
            .filter(|(r, _)| r.start <= at)
            .map(|(_, style)| *style)
    };
    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for cut in cuts.windows(2) {
        let style = match (style_at(&base, cut[0]), style_at(&top, cut[0])) {
            (Some(base), Some(top)) => base.highlight(top),
            (Some(style), None) | (None, Some(style)) => style,
            (None, None) => continue,
        };
        match out.last_mut() {
            Some((last, last_style)) if last.end == cut[0] && *last_style == style => {
                last.end = cut[1];
            }
            _ => out.push((cut[0]..cut[1], style)),
        }
    }
    out
}

/// `runs` (ordered, without overlaps, inside `range`) with default styles
/// in the gaps, so they cover all of `range`, as the editor asks.
pub(crate) fn cover(
    range: &Range<usize>,
    runs: Vec<(Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut out = Vec::with_capacity(runs.len() * 2 + 1);
    let mut pos = range.start;
    for (r, style) in runs {
        let r = r.start.max(range.start)..r.end.min(range.end);
        if r.start >= r.end || r.start < pos {
            continue;
        }
        if r.start > pos {
            out.push((pos..r.start, HighlightStyle::default()));
        }
        pos = r.end;
        out.push((r, style));
    }
    if pos < range.end {
        out.push((pos..range.end, HighlightStyle::default()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontWeight, hsla};

    fn color(hue: f32) -> HighlightStyle {
        HighlightStyle {
            color: Some(hsla(hue, 1., 0.5, 1.)),
            ..Default::default()
        }
    }

    #[test]
    fn cover_fills_the_gaps() {
        let runs = cover(&(0..10), vec![(2..4, color(0.1)), (6..8, color(0.2))]);
        let ranges: Vec<_> = runs.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..2, 2..4, 4..6, 6..8, 8..10]);
        assert_eq!(runs[0].1, HighlightStyle::default());
        assert_eq!(
            cover(&(3..5), Vec::new()),
            [(3..5, HighlightStyle::default())]
        );
    }

    #[test]
    fn overlay_merges_field_by_field() {
        let bold = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let runs = overlay(vec![(0..10, bold)], vec![(4..6, color(0.3))]);
        let ranges: Vec<_> = runs.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..4, 4..6, 6..10]);
        assert_eq!(runs[1].1.font_weight, Some(FontWeight::BOLD));
        assert_eq!(runs[1].1.color, color(0.3).color);
    }
}
