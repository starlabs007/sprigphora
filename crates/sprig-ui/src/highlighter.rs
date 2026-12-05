//! Markdown source colors in the editor (M-7, M-10, A-3a; TDD §7.2).
//!
//! [`MdHighlighter`] is our `InputHighlighter` for the gpui-component editor.
//! The parse and the tokens come from `sprig-highlight`; this module adds
//! what needs gpui: the token styles of the active theme, the front matter
//! colors (the gpui-component highlighter for YAML or TOML), and the runs
//! in the form the editor wants (ordered, covering the painted range).
//!
//! The highlighter only reads the editor text (F-11).

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{Context, HighlightStyle, SharedString, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit as EditorEdit, InputHighlighter,
    InputHighlighterFactory,
};
use gpui_component::highlighter::SyntaxHighlighter;
use ropey::Rope;
use sprig_highlight::{BlockParser, BlockTree, Embedded, Highlighter, InputEdit, Point};

use crate::theme::{SharedTheme, highlight_style};

/// The editor language name. Empty, as for an editor with no language:
/// gpui-component then keeps its default editing rules (no auto pairs), so
/// typing is the same with and without colors. The Markdown editing
/// commands are our own (E-10).
pub const EDITOR_LANGUAGE: &str = "";

/// Languages of front matter that get code colors here (M-10). Fences
/// (M-8) come in M1-05.
const FRONT_MATTER_LANGUAGES: [&str; 2] = [sprig_highlight::YAML, sprig_highlight::TOML];

/// A factory that makes an [`MdHighlighter`] for each editor.
pub fn factory(theme: SharedTheme) -> InputHighlighterFactory {
    Rc::new(move |_language: &str| {
        Some(Box::new(MdHighlighter::new(theme.clone())) as Box<dyn InputHighlighter>)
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

/// Markdown source colors for one editor.
pub struct MdHighlighter {
    parser: BlockParser,
    tree: Option<BlockTree>,
    tokens: RefCell<Highlighter>,
    theme: SharedTheme,
    /// Inline styles on (off for large files, TDD §11.4).
    inline: bool,
    front_matter: RefCell<Option<FrontMatter>>,
}

impl MdHighlighter {
    /// A highlighter that paints with the active theme of `theme`.
    pub fn new(theme: SharedTheme) -> Self {
        Self {
            parser: BlockParser::new(),
            tree: None,
            tokens: RefCell::new(Highlighter::new()),
            theme,
            inline: true,
            front_matter: RefCell::new(None),
        }
    }

    /// The block tree of the last parse, if there is one.
    pub fn tree(&self) -> Option<&BlockTree> {
        self.tree.as_ref()
    }

    /// Parse `text` after `edit` (none: all of the text).
    pub fn parse(&mut self, edit: Option<&EditorEdit>, text: &Rope) {
        let old = match (edit, self.tree.as_mut()) {
            (Some(edit), Some(tree)) => {
                tree.edit(&tree_sitter_edit(edit));
                Some(&*tree)
            }
            _ => None,
        };
        self.tree = self.parser.parse(text, old, None);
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
        _cx: &mut Context<EditorState>,
    ) {
        self.parse(edit.as_ref(), text);
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(tree) = &self.tree else {
            return vec![(range.clone(), HighlightStyle::default())];
        };
        let theme = self.theme.get();
        let runs = self
            .tokens
            .borrow_mut()
            .tokens(tree, range.clone(), self.inline);
        let markdown: Vec<_> = sprig_highlight::resolve(&runs, |token| theme.markdown(token))
            .into_iter()
            .map(|(r, style)| (r, highlight_style(style)))
            .collect();
        let mut code = Vec::new();
        for embedded in sprig_highlight::embedded(tree, range.clone()) {
            code.extend(self.code_styles(&embedded, tree.text(), range, resolver));
        }
        cover(range, overlay(markdown, code))
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        // No folds in v1.0 (E-11 is P2).
        Vec::new()
    }
}

/// The edit in tree-sitter form.
fn tree_sitter_edit(edit: &EditorEdit) -> InputEdit {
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
fn cover(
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
