//! The incremental block parse (TDD §7.2 step 1).

use std::{
    ops::ControlFlow,
    time::{Duration, Instant},
};

use ropey::Rope;
use tree_sitter::{InputEdit, ParseOptions, ParseState, Parser, Tree};

/// A block tree and the text it was parsed from. Cheap to clone (the tree
/// and the rope share their data), and `Send`.
#[derive(Clone)]
pub struct BlockTree {
    tree: Tree,
    text: Rope,
}

impl std::fmt::Debug for BlockTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockTree")
            .field("len", &self.text.len())
            .finish_non_exhaustive()
    }
}

impl BlockTree {
    /// The tree-sitter tree.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The text that the tree was parsed from.
    pub fn text(&self) -> &Rope {
        &self.text
    }

    /// Tell the tree about an edit: `text` is the text after it. Do it
    /// before the next [`BlockParser::parse`] with this tree as the old
    /// tree.
    ///
    /// Until that parse, the tree can still give tokens for `text`: the
    /// nodes after the edit move with it, but the structure is the one of
    /// the old text. So the styles near the edit can be wrong for a short
    /// time; the rest stay right. (The editor paints like this while a
    /// parse runs in the background, TDD §7.2.)
    pub fn edit(&mut self, edit: &InputEdit, text: &Rope) {
        self.tree.edit(edit);
        self.text = text.clone();
    }
}

/// Parses Markdown text with the tree-sitter-md block grammar. `Send`: it
/// can move to a background thread.
pub struct BlockParser {
    parser: Parser,
}

impl std::fmt::Debug for BlockParser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockParser").finish_non_exhaustive()
    }
}

impl Default for BlockParser {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockParser {
    /// A parser for the block grammar.
    pub fn new() -> Self {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_md::LANGUAGE.into())
            .expect("the tree-sitter-md block grammar matches the tree-sitter version");
        Self { parser }
    }

    /// Parse `text`. `old` is the tree of the text before the edits, with
    /// each edit given to [`BlockTree::edit`]: then only the changed part is
    /// parsed again. `None` parses all of the text.
    ///
    /// With a `budget`, the parse stops when the time is over and gives
    /// `None`; parse again without a budget (for example on a background
    /// thread). Without a budget it always gives a tree.
    pub fn parse(
        &mut self,
        text: &Rope,
        old: Option<&BlockTree>,
        budget: Option<Duration>,
    ) -> Option<BlockTree> {
        let start = Instant::now();
        let mut out_of_time = false;
        let mut progress = |_: &ParseState| {
            if budget.is_some_and(|budget| start.elapsed() > budget) {
                out_of_time = true;
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let options = ParseOptions::new().progress_callback(&mut progress);
        let tree = self.parser.parse_with_options(
            &mut |offset, _| chunk_at(text, offset),
            old.map(|old| &old.tree),
            Some(options),
        );
        if out_of_time {
            // A stopped parse continues on the next call unless it is reset,
            // also for another text.
            self.parser.reset();
            return None;
        }
        Some(BlockTree {
            tree: tree?,
            text: text.clone(),
        })
    }
}

/// The bytes of `text` from `offset` to the end of its chunk.
fn chunk_at(text: &Rope, offset: usize) -> &[u8] {
    if offset >= text.len() {
        return &[];
    }
    let (chunk, chunk_start) = text.chunk(offset);
    &chunk.as_bytes()[offset - chunk_start..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tree_sitter::Point;

    #[test]
    fn incremental_parse_matches_a_full_parse() {
        let mut parser = BlockParser::new();
        let before = Rope::from("# Title\n\nSome text.\n");
        let mut tree = parser.parse(&before, None, None).unwrap();
        // Insert "## " at the start of line 3: the paragraph is a heading now.
        let after = Rope::from("# Title\n\n## Some text.\n");
        tree.edit(
            &InputEdit {
                start_byte: 9,
                old_end_byte: 9,
                new_end_byte: 12,
                start_position: Point::new(2, 0),
                old_end_position: Point::new(2, 0),
                new_end_position: Point::new(2, 3),
            },
            &after,
        );
        let incremental = parser.parse(&after, Some(&tree), None).unwrap();
        let full = BlockParser::new().parse(&after, None, None).unwrap();
        assert_eq!(
            incremental.tree().root_node().to_sexp(),
            full.tree().root_node().to_sexp()
        );
        assert!(
            incremental
                .tree()
                .root_node()
                .to_sexp()
                .contains("atx_h2_marker")
        );
    }

    #[test]
    fn a_zero_budget_stops_and_the_parser_still_works() {
        let text = Rope::from("- item\n".repeat(20_000).as_str());
        let mut parser = BlockParser::new();
        assert!(parser.parse(&text, None, Some(Duration::ZERO)).is_none());
        let other = Rope::from("# Other\n");
        let tree = parser.parse(&other, None, None).unwrap();
        assert!(!tree.tree().root_node().has_error());
        assert_eq!(tree.tree().root_node().end_byte(), other.len());
    }

    #[test]
    fn parses_text_across_rope_chunks() {
        let source = "Some *text* in a paragraph.\n\n".repeat(5_000);
        let text = Rope::from(source.as_str());
        let tree = BlockParser::new().parse(&text, None, None).unwrap();
        assert_eq!(tree.tree().root_node().end_byte(), source.len());
        assert!(!tree.tree().root_node().has_error());
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;
    use tree_sitter::Point;

    #[test]
    fn an_edited_tree_paints_the_new_text_with_moved_nodes() {
        let before = Rope::from("Text.\n\n# Title\n");
        let mut tree = BlockParser::new().parse(&before, None, None).unwrap();
        // Insert "More " at the start: the heading moves by 5 bytes.
        let after = Rope::from("More Text.\n\n# Title\n");
        tree.edit(
            &InputEdit {
                start_byte: 0,
                old_end_byte: 0,
                new_end_byte: 5,
                start_position: Point::new(0, 0),
                old_end_position: Point::new(0, 0),
                new_end_position: Point::new(0, 5),
            },
            &after,
        );
        assert_eq!(tree.text(), &after);
        let mut heading = None;
        let mut cursor = tree.tree().walk();
        'walk: loop {
            if cursor.node().kind() == "atx_heading" {
                heading = Some(cursor.node().byte_range());
                break;
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        let heading = heading.expect("the heading is in the tree");
        assert_eq!(
            after.slice(heading.start..heading.start + 7).to_string(),
            "# Title"
        );
    }
}
