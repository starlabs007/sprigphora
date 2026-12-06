//! Token runs for a range: block query, then lazy inline parse (TDD §7.2
//! step 2).

use std::{collections::HashMap, ops::Range, sync::Arc};

use ropey::Rope;
use sprig_theme::MdToken;
use tree_sitter::{Node, Parser, Point, Query, QueryCursor, StreamingIterator as _, Tree};
use xxhash_rust::xxh3::Xxh3;

use crate::{
    BLOCK_QUERY, BlockTree, INLINE_QUERY,
    runs::{Capture, TokenRun, to_runs},
    token_of_capture,
};

/// Most inline results in the cache. A screen shows about 100 inline nodes,
/// so this holds many screens; an entry is a few captures. When it is full,
/// the cache starts again empty (simple, and the next paint fills it).
pub const MAX_CACHE_ENTRIES: usize = 8192;

/// Language name of YAML front matter (`---`), as gpui-component names it.
pub const YAML: &str = "yaml";
/// Language name of TOML front matter (`+++`), as gpui-component names it.
pub const TOML: &str = "toml";

/// Block tree nodes that the inline grammar parses.
const INLINE_KINDS: [&str; 2] = ["inline", "pipe_table_cell"];
/// Block tree nodes with code in another language.
const EMBEDDED_KINDS: [&str; 3] = ["fenced_code_block", "minus_metadata", "plus_metadata"];
/// Children of an inline node that are not inline text: `> ` of a quote and
/// the indent of a list item, on the lines after the first.
const BLOCK_CONTINUATION: &str = "block_continuation";

/// Code in another language in a Markdown text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Embedded {
    /// The code, without the fence or front matter lines.
    pub range: Range<usize>,
    /// The language: the first word of a fence info string, or [`YAML`] or
    /// [`TOML`] for front matter.
    pub language: String,
    /// True for front matter, false for a fence (a fence can be YAML too).
    pub front_matter: bool,
}

/// Makes the token runs of a [`BlockTree`]. Holds the compiled queries, the
/// inline parser and the inline cache. Not shared between threads.
pub struct Highlighter {
    block_query: Query,
    block_tokens: Vec<Option<MdToken>>,
    inline_query: Query,
    inline_tokens: Vec<Option<MdToken>>,
    /// Inline captures have this priority and up, so they win over block
    /// captures.
    inline_priority: u32,
    inline_parser: Parser,
    cursor: QueryCursor,
    /// Inline captures by content hash, relative to the start of the node.
    cache: HashMap<u64, Arc<[Capture]>>,
}

impl std::fmt::Debug for Highlighter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Highlighter")
            .field("cache_len", &self.cache.len())
            .finish_non_exhaustive()
    }
}

impl Default for Highlighter {
    fn default() -> Self {
        Self::new()
    }
}

impl Highlighter {
    /// Compile the queries (a few ms: make one highlighter per editor).
    pub fn new() -> Self {
        let block_language = tree_sitter_md::LANGUAGE.into();
        let inline_language = tree_sitter_md::INLINE_LANGUAGE.into();
        let block_query = Query::new(&block_language, BLOCK_QUERY).expect("block query compiles");
        let inline_query =
            Query::new(&inline_language, INLINE_QUERY).expect("inline query compiles");
        let mut inline_parser = Parser::new();
        inline_parser
            .set_language(&inline_language)
            .expect("the tree-sitter-md inline grammar matches the tree-sitter version");
        let tokens = |query: &Query| {
            query
                .capture_names()
                .iter()
                .map(|name| token_of_capture(name))
                .collect()
        };
        Self {
            block_tokens: tokens(&block_query),
            inline_tokens: tokens(&inline_query),
            inline_priority: u32::try_from(block_query.pattern_count())
                .expect("the block query has few patterns"),
            block_query,
            inline_query,
            inline_parser,
            cursor: QueryCursor::new(),
            cache: HashMap::new(),
        }
    }

    /// The token runs in `range` of `tree`, clipped to `range`. With
    /// `inline` false, block tokens only (large files, TDD §11.4).
    pub fn tokens(&mut self, tree: &BlockTree, range: Range<usize>, inline: bool) -> Vec<TokenRun> {
        let text = tree.text();
        let range = range.start.min(text.len())..range.end.min(text.len());
        if range.is_empty() {
            return Vec::new();
        }
        let mut captures = Vec::new();
        self.block_captures(tree, &range, &mut captures);
        if inline {
            for node in nodes_in(tree.tree(), &range, &INLINE_KINDS) {
                let base = node.start_byte();
                for c in self.inline_captures(node, text).iter() {
                    let (start, end) = (base + c.start, base + c.end);
                    if end > range.start && start < range.end {
                        captures.push(Capture {
                            start: start.max(range.start),
                            end: end.min(range.end),
                            ..*c
                        });
                    }
                }
            }
        }
        to_runs(captures)
    }

    /// Entries in the inline cache.
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Empty the inline cache.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    fn block_captures(&mut self, tree: &BlockTree, range: &Range<usize>, out: &mut Vec<Capture>) {
        let text = tree.text();
        self.cursor.set_byte_range(range.clone());
        let mut matches =
            self.cursor
                .matches(&self.block_query, tree.tree().root_node(), |node: Node| {
                    text.slice(node.byte_range()).chunks()
                });
        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Some(token) = self.block_tokens[capture.index as usize] else {
                    continue;
                };
                let node = capture.node;
                out.push(Capture {
                    start: node.start_byte().max(range.start),
                    end: node.end_byte().min(range.end),
                    priority: m.pattern_index as u32,
                    token,
                });
            }
        }
        // Do not keep the range for the next call.
        self.cursor.set_byte_range(0..usize::MAX);
    }

    /// The inline captures of one node, relative to its start. Parsed once
    /// per content (with the same continuation places), then cached.
    fn inline_captures(&mut self, node: Node, text: &Rope) -> Arc<[Capture]> {
        let base = node.start_byte();
        let source = text.slice(node.byte_range()).to_string();
        let parts = inline_parts(node);
        let mut hasher = Xxh3::new();
        hasher.update(source.as_bytes());
        for part in &parts {
            hasher.update(&(part.start - base).to_le_bytes());
            hasher.update(&(part.end - base).to_le_bytes());
        }
        let key = hasher.digest();
        if let Some(captures) = self.cache.get(&key) {
            return captures.clone();
        }
        let captures: Arc<[Capture]> = self.parse_inline(&source, &parts, base).into();
        if self.cache.len() >= MAX_CACHE_ENTRIES {
            self.cache.clear();
        }
        self.cache.insert(key, captures.clone());
        captures
    }

    fn parse_inline(&mut self, source: &str, parts: &[Range<usize>], base: usize) -> Vec<Capture> {
        if parts.is_empty() {
            return Vec::new();
        }
        let ranges: Vec<tree_sitter::Range> = parts
            .iter()
            .map(|part| ts_range(source, part.start - base..part.end - base))
            .collect();
        if self.inline_parser.set_included_ranges(&ranges).is_err() {
            return Vec::new();
        }
        let Some(tree) = self.inline_parser.parse(source, None) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut matches =
            self.cursor
                .matches(&self.inline_query, tree.root_node(), source.as_bytes());
        while let Some(m) = matches.next() {
            for capture in m.captures {
                let Some(token) = self.inline_tokens[capture.index as usize] else {
                    continue;
                };
                // A node that spans lines also spans the block continuations
                // between them: keep only its inline text.
                let node = capture.node.byte_range();
                for range in &ranges {
                    let (start, end) = (
                        node.start.max(range.start_byte),
                        node.end.min(range.end_byte),
                    );
                    if start < end {
                        out.push(Capture {
                            start,
                            end,
                            priority: self.inline_priority + m.pattern_index as u32,
                            token,
                        });
                    }
                }
            }
        }
        out
    }
}

/// The code in other languages in `range` of `tree`: fences with a
/// language, and front matter. The UI colors it (M-8, M-10).
pub fn embedded(tree: &BlockTree, range: Range<usize>) -> Vec<Embedded> {
    let text = tree.text();
    nodes_in(tree.tree(), &range, &EMBEDDED_KINDS)
        .into_iter()
        .filter_map(|node| match node.kind() {
            "minus_metadata" => front_matter(node, text, YAML),
            "plus_metadata" => front_matter(node, text, TOML),
            _ => fence(node, text),
        })
        .collect()
}

fn fence(node: Node, text: &Rope) -> Option<Embedded> {
    let mut cursor = node.walk();
    let mut language = None;
    let mut content = None;
    for child in node.children(&mut cursor) {
        match child.kind() {
            "info_string" => {
                let mut info = child.walk();
                language = child
                    .children(&mut info)
                    .find(|n| n.kind() == "language")
                    .map(|n| text.slice(n.byte_range()).to_string());
            }
            "code_fence_content" => content = Some(child.byte_range()),
            _ => {}
        }
    }
    Some(Embedded {
        range: content?,
        language: language?,
        front_matter: false,
    })
}

/// Front matter without its first and last line (`---` or `+++`).
fn front_matter(node: Node, text: &Rope, language: &str) -> Option<Embedded> {
    let source = text.slice(node.byte_range()).to_string();
    let start = source.find('\n')? + 1;
    let body = source[start..].trim_end_matches('\n');
    let end = start + body.rfind('\n').map_or(0, |i| i + 1);
    let base = node.start_byte();
    Some(Embedded {
        range: base + start..base + end.max(start),
        language: language.to_string(),
        front_matter: true,
    })
}

/// The parts of an inline node that are inline text: all of it except the
/// block continuations. (The block grammar also gives inline nodes other
/// children, for example punctuation: they stay.)
fn inline_parts(node: Node) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut pos = node.start_byte();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != BLOCK_CONTINUATION {
            continue;
        }
        if child.start_byte() > pos {
            parts.push(pos..child.start_byte());
        }
        pos = pos.max(child.end_byte());
    }
    if node.end_byte() > pos {
        parts.push(pos..node.end_byte());
    }
    parts
}

/// A tree-sitter range for `range` of `source`, with its row and column.
fn ts_range(source: &str, range: Range<usize>) -> tree_sitter::Range {
    let point = |byte: usize| {
        let before = &source.as_bytes()[..byte];
        let row = before.iter().filter(|&&b| b == b'\n').count();
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        Point::new(row, byte - line_start)
    };
    tree_sitter::Range {
        start_byte: range.start,
        end_byte: range.end,
        start_point: point(range.start),
        end_point: point(range.end),
    }
}

/// The nodes of the `kinds` that overlap `range`, in text order. Does not go
/// into a node outside the range, or into a node of the `kinds`.
fn nodes_in<'t>(tree: &'t Tree, range: &Range<usize>, kinds: &[&str]) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut cursor = tree.walk();
    'walk: loop {
        let node = cursor.node();
        let inside = node.end_byte() > range.start && node.start_byte() < range.end;
        let target = kinds.contains(&node.kind());
        if inside && target {
            out.push(node);
        }
        if inside && !target && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                continue 'walk;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockParser;

    fn tree(text: &str) -> BlockTree {
        BlockParser::new()
            .parse(&Rope::from(text), None, None)
            .unwrap()
    }

    #[test]
    fn fences_and_front_matter_are_embedded() {
        let text = "---\ntitle: A\n---\n\n```rust\nfn main() {}\n```\n\n```\nplain\n```\n";
        let found = embedded(&tree(text), 0..text.len());
        let got: Vec<_> = found
            .iter()
            .map(|e| (&text[e.range.clone()], e.language.as_str()))
            .collect();
        assert_eq!(got, [("title: A\n", YAML), ("fn main() {}\n", "rust")]);
    }

    #[test]
    fn toml_front_matter() {
        let text = "+++\ntitle = \"A\"\n+++\n\nText.\n";
        let found = embedded(&tree(text), 0..text.len());
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].range.clone()], "title = \"A\"\n");
        assert_eq!(found[0].language, TOML);
    }

    #[test]
    fn front_matter_only_at_the_start() {
        // #73: the same rule as the preview model (sprig-markdown).
        for text in [
            "Text.\n\n---\ntitle: A\n---\n",
            "Text.\n\n+++\ntitle = \"A\"\n+++\n",
        ] {
            assert!(embedded(&tree(text), 0..text.len()).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn the_cache_keeps_inline_results() {
        let text = "Some *text*.\n\nMore *text*.\n";
        let tree = tree(text);
        let mut highlighter = Highlighter::new();
        let first = highlighter.tokens(&tree, 0..text.len(), true);
        assert_eq!(highlighter.cache_len(), 2);
        let again = highlighter.tokens(&tree, 0..text.len(), true);
        assert_eq!(first, again);
        assert_eq!(highlighter.cache_len(), 2);
    }

    #[test]
    fn tokens_are_clipped_to_the_range() {
        let text = "# A heading\n";
        let runs = Highlighter::new().tokens(&tree(text), 4..8, true);
        assert!(!runs.is_empty());
        assert!(runs.iter().all(|r| r.range.start >= 4 && r.range.end <= 8));
    }
}
