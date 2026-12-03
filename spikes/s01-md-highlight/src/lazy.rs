//! Spike S-01, design B: our own `InputHighlighter` that does not use
//! gpui-component injection layers for Markdown.
//!
//! - Block structure: tree-sitter-md block grammar, incremental, every edit.
//! - Inline Markdown, fenced code, front matter: parsed lazily, only for the
//!   range the editor asks to paint, and cached by content hash. Positions
//!   are stored relative to the node, so edits elsewhere keep the cache.

use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::Arc,
    time::Instant,
};

use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit as BaseInputEdit, InputHighlighter,
    InputHighlighterFactory,
};
use gpui_component::highlighter::SyntaxHighlighter;
use gpui_kit::{Context, HighlightStyle, SharedString, Window};
use ropey::Rope;
use tree_sitter::{Node, Parser, Point, Query, QueryCursor, StreamingIterator as _, Tree};

use crate::md::{MdStyles, TIMINGS, report, to_ts_edit};

pub const LANG_BLOCK_ONLY: &str = "sprig-md-blockonly";
const INLINE_HIGHLIGHTS: &str = include_str!("../queries/inline_highlights.scm");
const MAX_CACHE_ENTRIES: usize = 8192;

/// Style runs relative to the start of a node, by token name.
type Runs = Arc<Vec<(Range<usize>, SharedString)>>;

pub struct LazyMdHighlighter {
    block: SyntaxHighlighter,
    styles: Arc<MdStyles>,
    inline_query: Query,
    inline_parser: RefCell<Parser>,
    /// (kind, content hash) -> runs.
    cache: RefCell<HashMap<(SharedString, u64), Runs>>,
}

impl LazyMdHighlighter {
    pub fn new(styles: Arc<MdStyles>) -> Self {
        let inline_lang: tree_sitter::Language = tree_sitter_md::INLINE_LANGUAGE.into();
        let mut inline_parser = Parser::new();
        inline_parser.set_language(&inline_lang).unwrap();
        Self {
            block: SyntaxHighlighter::new(LANG_BLOCK_ONLY),
            styles,
            inline_query: Query::new(&inline_lang, INLINE_HIGHLIGHTS).unwrap(),
            inline_parser: RefCell::new(inline_parser),
            cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn factory(styles: Arc<MdStyles>) -> InputHighlighterFactory {
        std::rc::Rc::new(move |language: &str| {
            (language == crate::md::LANG).then(|| {
                Box::new(LazyMdHighlighter::new(styles.clone())) as Box<dyn InputHighlighter>
            })
        })
    }

    /// Headless use (bench and dump).
    pub fn update_text(&mut self, edit: Option<tree_sitter::InputEdit>, text: &Rope) {
        self.block.update(edit, text, None);
    }

    pub fn cache_len(&self) -> usize {
        self.cache.borrow().len()
    }

    /// Block styles, then inline/code styles laid over them.
    pub fn styles_with(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let base = self.block.styles(range, resolver);
        let Some(tree) = self.block.tree() else {
            return base;
        };
        let text = self.block.text();
        let mut top: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut nodes = Vec::new();
        collect_nodes(tree, range, &mut nodes);
        for node in nodes {
            let start = node.start_byte();
            let runs = match node.kind() {
                "inline" | "pipe_table_cell" => self.inline_runs(node, text),
                "fenced_code_block" => self.fence_runs(node, text),
                "minus_metadata" => self.embedded_runs("yaml", node.byte_range(), text),
                "plus_metadata" => self.embedded_runs("toml", node.byte_range(), text),
                _ => None,
            };
            let Some(runs) = runs else { continue };
            for (r, name) in runs.iter() {
                let abs = start + r.start..start + r.end;
                if abs.end <= range.start || abs.start >= range.end {
                    continue;
                }
                if let Some(style) = resolver.style(name) {
                    top.push((abs.start.max(range.start)..abs.end.min(range.end), style));
                }
            }
        }
        overlay(base, top)
    }

    fn cached(
        &self,
        kind: &str,
        bytes: &[u8],
        compute: impl FnOnce() -> Vec<(Range<usize>, SharedString)>,
    ) -> Runs {
        let mut h = DefaultHasher::new();
        bytes.hash(&mut h);
        let key = (SharedString::from(kind.to_string()), h.finish());
        if let Some(runs) = self.cache.borrow().get(&key) {
            return runs.clone();
        }
        let runs = Arc::new(compute());
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, runs.clone());
        runs
    }

    /// Parse one inline node with the inline grammar. The included ranges
    /// skip block continuation markers (`> ` in quotes, list indents).
    fn inline_runs(&self, node: Node, text: &Rope) -> Option<Runs> {
        let base = node.start_byte();
        let source = text.slice(node.byte_range()).to_string();
        // Exclude block continuations (`> `, list indent). The block grammar
        // also gives inline nodes anonymous punctuation children: keep those.
        let mut gaps = Vec::new();
        let mut pos = base;
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.kind() != "block_continuation" {
                continue;
            }
            if child.start_byte() > pos {
                gaps.push(pos..child.start_byte());
            }
            pos = pos.max(child.end_byte());
        }
        if node.end_byte() > pos {
            gaps.push(pos..node.end_byte());
        }
        let mut key = source.clone().into_bytes();
        for g in &gaps {
            key.extend_from_slice(&(g.start - base).to_le_bytes());
        }
        Some(self.cached("inline", &key, || {
            let ranges: Vec<tree_sitter::Range> = gaps
                .iter()
                .map(|g| ts_range(&source, g.start - base..g.end - base))
                .collect();
            let mut parser = self.inline_parser.borrow_mut();
            if parser.set_included_ranges(&ranges).is_err() {
                return Vec::new();
            }
            let Some(tree) = parser.parse(&source, None) else {
                return Vec::new();
            };
            query_runs(&self.inline_query, &tree, source.as_bytes())
        }))
    }

    fn fence_runs(&self, node: Node, text: &Rope) -> Option<Runs> {
        let mut cursor = node.walk();
        let mut language = None;
        let mut content = None;
        for child in node.children(&mut cursor) {
            match child.kind() {
                "info_string" => {
                    let mut c2 = child.walk();
                    for g in child.children(&mut c2) {
                        if g.kind() == "language" {
                            language = Some(text.slice(g.byte_range()).to_string());
                        }
                    }
                }
                "code_fence_content" => content = Some(child.byte_range()),
                _ => {}
            }
        }
        let (language, content) = (language?, content?);
        let offset = content.start - node.start_byte();
        let runs = self.embedded_runs(&language, content, text)?;
        Some(Arc::new(
            runs.iter()
                .map(|(r, n)| (r.start + offset..r.end + offset, n.clone()))
                .collect(),
        ))
    }

    /// Highlight code with gpui-component's highlighter for `language`,
    /// once per distinct content.
    fn embedded_runs(&self, language: &str, range: Range<usize>, text: &Rope) -> Option<Runs> {
        let source = text.slice(range).to_string();
        let mut key = language.as_bytes().to_vec();
        key.extend_from_slice(source.as_bytes());
        Some(self.cached("code", &key, || {
            let rope = Rope::from(source.as_str());
            let mut hl = SyntaxHighlighter::new(language);
            hl.update(None, &rope, None);
            let names = NameCollector::default();
            let styled = hl.styles(&(0..rope.len()), &names);
            let table = names.names.into_inner().unwrap();
            styled
                .into_iter()
                .filter_map(|(r, s)| {
                    let ix = (s.color?.h * 10000.).round() as usize;
                    Some((r, table.get(ix)?.clone()))
                })
                .collect()
        }))
    }
}

/// Recovers token names from `SyntaxHighlighter::styles`, which only
/// returns styles: each name gets a unique hue.
#[derive(Default)]
struct NameCollector {
    names: std::sync::Mutex<Vec<SharedString>>,
}

impl HighlightStyleResolver for NameCollector {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let mut names = self.names.lock().unwrap();
        let ix = names.iter().position(|n| n == name).unwrap_or_else(|| {
            names.push(name.to_string().into());
            names.len() - 1
        });
        Some(HighlightStyle {
            color: Some(gpui_kit::hsla(ix as f32 / 10000., 1., 0.5, 1.)),
            ..Default::default()
        })
    }
}

fn ts_range(source: &str, r: Range<usize>) -> tree_sitter::Range {
    let point = |b: usize| {
        let before = &source.as_bytes()[..b];
        let row = before.iter().filter(|&&c| c == b'\n').count();
        let col = b - before.iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
        Point::new(row, col)
    };
    tree_sitter::Range {
        start_byte: r.start,
        end_byte: r.end,
        start_point: point(r.start),
        end_point: point(r.end),
    }
}

fn query_runs(query: &Query, tree: &Tree, source: &[u8]) -> Vec<(Range<usize>, SharedString)> {
    let names = query.capture_names();
    let mut cursor = QueryCursor::new();
    let mut out = Vec::new();
    let mut matches = cursor.matches(query, tree.root_node(), source);
    while let Some(m) = matches.next() {
        for cap in m.captures {
            out.push((
                cap.node.byte_range(),
                SharedString::from(names[cap.index as usize].to_string()),
            ));
        }
    }
    out
}

/// Nodes that need a second pass, inside `range`. Skips subtrees outside it.
fn collect_nodes<'t>(tree: &'t Tree, range: &Range<usize>, out: &mut Vec<Node<'t>>) {
    let mut cursor = tree.walk();
    'outer: loop {
        let node = cursor.node();
        let inside = node.end_byte() > range.start && node.start_byte() < range.end;
        if inside {
            match node.kind() {
                "inline" | "pipe_table_cell" | "fenced_code_block" | "minus_metadata"
                | "plus_metadata" => out.push(node),
                _ => {}
            }
        }
        let leaf_kind = matches!(
            node.kind(),
            "inline" | "pipe_table_cell" | "minus_metadata" | "plus_metadata" | "fenced_code_block"
        );
        if inside && !leaf_kind && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                continue 'outer;
            }
            if !cursor.goto_parent() {
                break 'outer;
            }
        }
    }
}

fn merge(style: &mut HighlightStyle, other: &HighlightStyle) {
    if other.color.is_some() {
        style.color = other.color;
    }
    if other.font_weight.is_some() {
        style.font_weight = other.font_weight;
    }
    if other.font_style.is_some() {
        style.font_style = other.font_style;
    }
    if other.background_color.is_some() {
        style.background_color = other.background_color;
    }
    if other.underline.is_some() {
        style.underline = other.underline;
    }
    if other.strikethrough.is_some() {
        style.strikethrough = other.strikethrough;
    }
}

/// Lay `top` runs (in priority order) over `base` runs (ordered, covering).
fn overlay(
    base: Vec<(Range<usize>, HighlightStyle)>,
    top: Vec<(Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if top.is_empty() {
        return base;
    }
    let mut cuts: Vec<usize> = Vec::with_capacity((base.len() + top.len()) * 2);
    for (r, _) in base.iter().chain(top.iter()) {
        cuts.push(r.start);
        cuts.push(r.end);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(cuts.len());
    let mut bi = 0;
    for w in cuts.windows(2) {
        let seg = w[0]..w[1];
        while bi < base.len() && base[bi].0.end <= seg.start {
            bi += 1;
        }
        let Some((br, bs)) = base.get(bi) else { break };
        if br.start > seg.start {
            continue;
        }
        let mut style = *bs;
        for (tr, ts) in &top {
            if tr.start <= seg.start && tr.end >= seg.end {
                merge(&mut style, ts);
            }
        }
        match out.last_mut() {
            Some((lr, ls)) if lr.end == seg.start && *ls == style => lr.end = seg.end,
            _ => out.push((seg, style)),
        }
    }
    out
}

impl InputHighlighter for LazyMdHighlighter {
    fn language(&self) -> SharedString {
        crate::md::LANG.into()
    }

    fn update(
        &mut self,
        edit: Option<BaseInputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        let start = Instant::now();
        self.block.update(edit.map(to_ts_edit), text, None);
        let mut t = TIMINGS.lock().unwrap();
        t.update.push(start.elapsed());
        if t.update.len() % 50 == 0 {
            eprintln!("{}", report("update", &t.update));
            eprintln!("{}", report("styles", &t.styles));
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let start = Instant::now();
        let styles = self.styles_with(range, &*self.styles);
        TIMINGS.lock().unwrap().styles.push(start.elapsed());
        styles
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}
