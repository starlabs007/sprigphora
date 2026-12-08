//! Property tests of the diff invariants (issue #122, TDD §13): applying
//! the hunks to the old text gives the new text; rows, marks and word
//! ranges agree with the hunks.

use proptest::prelude::*;
use sprig_diff::{InlineRow, LineDiff, Lines, MarkKind, SideRow, WordDiffs, diff_words};

/// Most lines in a random text. Long enough for many hunks, short enough
/// to keep the test fast.
const MAX_LINES: usize = 40;
/// No limit on the text size for word diffs.
const NO_TEXT_LIMIT: usize = usize::MAX;

/// A few lines that repeat, so random texts share lines and the diff has
/// equal parts, plus line endings of all kinds and non-ASCII text.
const LINES: &[&str] = &[
    "\n",
    "# Title\n",
    "Some text.\n",
    "Some text.\r\n",
    "- item\n",
    "café ☕ 日本\n",
    "a b c\n",
    "a x c\n",
    "```\n",
    "end",
];

fn text() -> impl Strategy<Value = String> {
    let line = prop_oneof![
        3 => prop::sample::select(LINES).prop_map(str::to_string),
        1 => "[a-cé ]{0,6}\n",
    ];
    prop::collection::vec(line, 0..MAX_LINES).prop_map(|lines| lines.concat())
}

/// Words, spaces and punctuation, with a combining mark and a ZWJ.
fn word_line() -> impl Strategy<Value = String> {
    "([a-c]{1,3}|é|e\u{301}|日本| |  |[.,;]|👩\u{200D}💻){0,12}"
}

/// The new text, made from the old text's lines and the hunks' new lines.
fn apply(diff: &LineDiff, old: &str, new: &str) -> String {
    let old_lines = Lines::new(old);
    let new_lines = Lines::new(new);
    let mut out = String::new();
    let mut at = 0;
    for hunk in diff.hunks() {
        out.push_str(&old[old_lines.byte_range(at..hunk.old.start)]);
        out.push_str(&new[new_lines.byte_range(hunk.new.clone())]);
        at = hunk.old.end;
    }
    out.push_str(&old[old_lines.byte_range(at..old_lines.len())]);
    out
}

/// The parts of `line` outside `ranges`.
fn unchanged(line: &str, ranges: &[std::ops::Range<usize>]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for range in ranges {
        out.push_str(&line[at..range.start]);
        at = range.end;
    }
    out.push_str(&line[at..]);
    out
}

proptest! {
    #[test]
    fn applying_the_hunks_to_the_old_text_gives_the_new_text(old in text(), new in text()) {
        let diff = LineDiff::new(&old, &new);
        prop_assert_eq!(apply(&diff, &old, &new), new.clone());
        prop_assert_eq!(diff.old_lines(), Lines::new(&old).len());
        prop_assert_eq!(diff.new_lines(), Lines::new(&new).len());
        prop_assert_eq!(diff.is_empty(), old == new);

        // Hunks are not empty, in order, and do not touch.
        let mut end = None;
        for hunk in diff.hunks() {
            prop_assert!(!hunk.old.is_empty() || !hunk.new.is_empty());
            if let Some((old_end, new_end)) = end {
                prop_assert!(hunk.old.start > old_end && hunk.new.start > new_end);
            }
            end = Some((hunk.old.end, hunk.new.end));
        }
    }

    #[test]
    fn rows_show_each_line_once_in_order(old in text(), new in text()) {
        let diff = LineDiff::new(&old, &new);
        let all_old: Vec<usize> = (0..diff.old_lines()).collect();
        let all_new: Vec<usize> = (0..diff.new_lines()).collect();

        let side = diff.side_by_side();
        prop_assert_eq!(side.iter().filter_map(SideRow::old_line).collect::<Vec<_>>(), all_old.clone());
        prop_assert_eq!(side.iter().filter_map(SideRow::new_line).collect::<Vec<_>>(), all_new.clone());
        let changed: Vec<(usize, usize)> = side
            .iter()
            .filter_map(|row| match *row {
                SideRow::Changed { old, new } => Some((old, new)),
                _ => None,
            })
            .collect();
        prop_assert_eq!(changed, diff.changed_pairs().collect::<Vec<_>>());

        let inline = diff.inline();
        let olds: Vec<usize> = inline
            .iter()
            .filter_map(|row| match *row {
                InlineRow::Equal { old, .. } | InlineRow::Removed { old } => Some(old),
                InlineRow::Added { .. } => None,
            })
            .collect();
        let news: Vec<usize> = inline
            .iter()
            .filter_map(|row| match *row {
                InlineRow::Equal { new, .. } | InlineRow::Added { new } => Some(new),
                InlineRow::Removed { .. } => None,
            })
            .collect();
        prop_assert_eq!(olds, all_old);
        prop_assert_eq!(news, all_new);

        // Equal rows hold the same line text on both sides.
        let (old_lines, new_lines) = (Lines::new(&old), Lines::new(&new));
        for row in &side {
            if let SideRow::Equal { old, new } = *row {
                prop_assert_eq!(old_lines.with_ending(old), new_lines.with_ending(new));
            }
        }
    }

    #[test]
    fn gutter_marks_follow_the_hunks(old in text(), new in text()) {
        let diff = LineDiff::new(&old, &new);
        let marks = diff.gutter_marks();
        prop_assert_eq!(marks.len(), diff.hunks().len());
        for (mark, hunk) in marks.iter().zip(diff.hunks()) {
            prop_assert_eq!(&mark.lines, &hunk.new);
            let kind = match (hunk.old.is_empty(), hunk.new.is_empty()) {
                (true, _) => MarkKind::Added,
                (_, true) => MarkKind::Deleted,
                _ => MarkKind::Modified,
            };
            prop_assert_eq!(mark.kind, kind);
            prop_assert!(mark.lines.end <= diff.new_lines());
        }
    }

    #[test]
    fn word_ranges_leave_equal_text_on_char_boundaries(old in word_line(), new in word_line()) {
        let words = diff_words(&old, &new).unwrap();
        for (line, ranges) in [(&old, &words.old), (&new, &words.new)] {
            let mut end = None;
            for range in ranges {
                prop_assert!(!range.is_empty());
                prop_assert!(line.is_char_boundary(range.start));
                prop_assert!(line.is_char_boundary(range.end));
                if let Some(end) = end {
                    prop_assert!(range.start > end);
                }
                end = Some(range.end);
            }
        }
        prop_assert_eq!(unchanged(&old, &words.old), unchanged(&new, &words.new));
        if old == new {
            prop_assert!(words.old.is_empty() && words.new.is_empty());
        }
    }

    #[test]
    fn word_diffs_are_found_for_each_short_changed_pair(old in text(), new in text()) {
        let diff = LineDiff::new(&old, &new);
        let words = WordDiffs::new(&diff, &old, &new, NO_TEXT_LIMIT);
        prop_assert_eq!(words.len(), diff.changed_pairs().count());
        for (old_line, new_line) in diff.changed_pairs() {
            prop_assert!(words.old_line(old_line).is_some());
            prop_assert!(words.new_line(new_line).is_some());
        }
    }
}
