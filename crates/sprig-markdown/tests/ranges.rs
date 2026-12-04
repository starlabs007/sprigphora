//! Property test: for random input, all block and inline ranges are inside
//! the text, on char boundaries, and in order (issue #25).

use std::ops::Range;

use proptest::prelude::*;
use sprig_markdown::{Block, Inline, MdDoc, parse};

/// The version passed to `parse`; not used by these checks.
const VERSION: u64 = 0;
/// Longest random document, in pieces. Long enough for nested blocks,
/// short enough to keep the test fast.
const MAX_PIECES: usize = 64;

/// Markdown syntax pieces, mixed with random text, so the input reaches
/// most parser paths (not only plain paragraphs).
const PIECES: &[&str] = &[
    "\n",
    "\n\n",
    "  ",
    "\t",
    "# ",
    "## ",
    "> ",
    ">",
    "> [!NOTE]\n",
    "- ",
    "* ",
    "1. ",
    "3) ",
    "- [ ] ",
    "- [x] ",
    "    ",
    "```",
    "```rust\n",
    "~~~",
    "---",
    "+++",
    "***",
    "===",
    "|",
    "| --- |",
    ":-:",
    "*",
    "**",
    "_",
    "__",
    "~~",
    "`",
    "``",
    "[",
    "]",
    "(",
    ")",
    "![",
    "](",
    "[^1]",
    "[^1]: ",
    "<",
    ">",
    "<div>",
    "</div>",
    "<span>",
    "&amp;",
    "&copy;",
    "&#35;",
    "\\",
    "\\*",
    "www.",
    "www.a.com",
    "http://",
    "https://x.y/(z)",
    "a@b.cd",
    "mailto:",
    "xmpp:",
    ".",
    ",",
    "é",
    "日本",
    "🎉",
    "\r\n",
    "a",
    "word",
];

fn doc_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        3 => proptest::sample::select(PIECES).prop_map(str::to_owned),
        1 => "\\PC{0,6}",
    ];
    proptest::collection::vec(piece, 0..MAX_PIECES).prop_map(|v| v.concat())
}

fn check_range(src: &str, r: &Range<usize>, what: &str) {
    assert!(r.start <= r.end, "{what} {r:?}: start after end");
    assert!(
        r.end <= src.len(),
        "{what} {r:?}: past the end ({})",
        src.len()
    );
    assert!(
        src.is_char_boundary(r.start),
        "{what} {r:?}: start not on a char boundary"
    );
    assert!(
        src.is_char_boundary(r.end),
        "{what} {r:?}: end not on a char boundary"
    );
}

/// Siblings in source order: each starts at or after the end of the one
/// before. Children inside the parent.
fn check_siblings<'a>(
    parent: Option<&Range<usize>>,
    ranges: impl Iterator<Item = &'a Range<usize>>,
    what: &str,
) {
    let mut prev_end = parent.map_or(0, |p| p.start);
    for r in ranges {
        assert!(r.start >= prev_end, "{what} {r:?} starts before {prev_end}");
        if let Some(p) = parent {
            assert!(r.end <= p.end, "{what} {r:?} ends after parent {p:?}");
        }
        prev_end = r.end;
    }
}

fn check_inline(src: &str, i: &Inline) {
    check_range(src, &i.range, "inline");
    check_siblings(
        Some(&i.range),
        i.children.iter().map(|c| &c.range),
        "inline child",
    );
    i.children.iter().for_each(|c| check_inline(src, c));
}

fn check_block(src: &str, doc: &MdDoc, b: &Block) {
    check_range(src, &b.range, "block");
    assert_eq!(b.lines, doc.line_index.lines_of(&b.range), "block lines");
    assert!(b.lines.end <= doc.line_index.line_count());
    check_siblings(
        Some(&b.range),
        b.children.iter().map(|c| &c.range),
        "block child",
    );
    check_siblings(
        Some(&b.range),
        b.inlines.iter().map(|i| &i.range),
        "block inline",
    );
    b.inlines.iter().for_each(|i| check_inline(src, i));
    b.children.iter().for_each(|c| check_block(src, doc, c));
}

fn check_doc(src: &str) {
    let doc = parse(src, VERSION);
    if let Some(fm) = &doc.front_matter {
        check_range(src, &fm.range, "front matter");
        check_range(src, &fm.content, "front matter content");
    }
    check_siblings(None, doc.blocks.iter().map(|b| &b.range), "block");
    doc.blocks.iter().for_each(|b| check_block(src, &doc, b));
    for h in &doc.headings {
        check_range(src, &h.range, "heading");
    }
    // Ids are unique and count up in source order.
    let ids: Vec<u32> = doc
        .blocks
        .iter()
        .flat_map(Block::walk)
        .map(|b| b.id.0)
        .collect();
    assert!(
        ids.windows(2).all(|w| w[0] < w[1]),
        "block ids not in order"
    );
}

proptest! {
    // Found failures go into `known_inputs` by hand: an integration test
    // has no `lib.rs` next to it for proptest's regression file.
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn ranges_in_bounds_on_boundaries_in_order(src in doc_text()) {
        check_doc(&src);
    }
}

/// Inputs that found bugs, or that are good edge cases.
#[test]
fn known_inputs() {
    const INPUTS: &[&str] = &[
        "",
        "\n",
        "#",
        "> ",
        "- ",
        "|a|\n|-|\n",
        "---\n---\n",
        "[^1]: ",
        "\\",
        // Autolink that ends right before a `\` escape (spike bug).
        "---a@b.cd\\*\n",
        // pulldown-cmark starts the nested list on the `\n` (overlap).
        "- [^1]:     > [!NOTE]\n\t- ",
    ];
    for src in INPUTS {
        check_doc(src);
    }
}
