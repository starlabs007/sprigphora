//! Block model cases found in code review (issue #25).

use sprig_markdown::{Block, BlockKind, Slugger, parse};

/// The version passed to `parse`; any value works.
const VERSION: u64 = 1;

fn tasks(blocks: &[Block]) -> Vec<Option<bool>> {
    blocks
        .iter()
        .flat_map(Block::walk)
        .filter_map(|b| match b.kind {
            BlockKind::Item { task } => Some(task),
            _ => None,
        })
        .collect()
}

#[test]
fn loose_task_list_keeps_task_state() {
    let doc = parse("- [x] one\n\n- [ ] two\n\n- not a task\n", VERSION);
    assert_eq!(tasks(&doc.blocks), [Some(true), Some(false), None]);
}

#[test]
fn slug_keeps_combining_marks_of_all_scripts() {
    // Devanagari with a virama (U+094D), Thai with a tone mark (U+0E48).
    for text in [
        "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}",
        "\u{e17}\u{e35}\u{e48}",
    ] {
        assert_eq!(Slugger::new().slug(text), text);
    }
}

#[test]
fn multi_line_heading_keeps_words_apart() {
    for src in ["Foo\nbar\n===\n", "Foo\\\nbar\n===\n"] {
        let doc = parse(src, VERSION);
        assert_eq!(doc.headings[0].text, "Foo bar");
        // GitHub removes the line break from the anchor.
        assert_eq!(doc.headings[0].slug, "foobar");
    }
}
