//! Unit tests of the line diff, gutter marks, rows and word diff (#122).

// A list of one range is the expected value in these tests, not a range
// that should have been a list of its numbers.
#![allow(clippy::single_range_in_vec_init)]

use super::*;
use crate::words::tokens;

fn hunk(old: std::ops::Range<usize>, new: std::ops::Range<usize>) -> Hunk {
    Hunk { old, new }
}

fn mark(kind: MarkKind, lines: std::ops::Range<usize>) -> GutterMark {
    GutterMark { kind, lines }
}

/// The text of each word range, to read the expected values easily.
fn parts<'a>(line: &'a str, ranges: &[std::ops::Range<usize>]) -> Vec<&'a str> {
    ranges.iter().map(|range| &line[range.clone()]).collect()
}

// Lines.

#[test]
fn lines_split_as_the_diff_does() {
    let lines = Lines::new("");
    assert_eq!(lines.len(), 0);
    assert!(lines.is_empty());

    let lines = Lines::new("a\r\nb\nc");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines.with_ending(0), "a\r\n");
    assert_eq!(lines.get(0), "a");
    assert_eq!(lines.get(1), "b");
    assert_eq!(lines.with_ending(2), "c");
    assert_eq!(lines.get(2), "c");

    let lines = Lines::new("a\n\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines.get(1), "");
}

#[test]
fn byte_ranges_of_lines_clamp_at_the_end() {
    let text = "ab\ncd\nef\n";
    let lines = Lines::new(text);
    assert_eq!(lines.byte_range(1..2), 3..6);
    assert_eq!(lines.byte_range(1..1), 3..3);
    assert_eq!(lines.byte_range(3..3), text.len()..text.len());
    assert_eq!(lines.byte_range(2..9), 6..text.len());
}

// Line diff and gutter marks.

#[test]
fn empty_sides() {
    let diff = LineDiff::new("", "");
    assert!(diff.is_empty());
    assert_eq!(diff.old_lines(), 0);
    assert!(diff.side_by_side().is_empty());
    assert!(diff.inline().is_empty());

    let diff = LineDiff::new("", "a\nb\n");
    assert_eq!(diff.hunks(), &[hunk(0..0, 0..2)]);
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Added, 0..2)]);

    let diff = LineDiff::new("a\nb\n", "");
    assert_eq!(diff.hunks(), &[hunk(0..2, 0..0)]);
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Deleted, 0..0)]);
}

#[test]
fn equal_texts() {
    let text = "# Title\n\nSome text.\n";
    let diff = LineDiff::new(text, text);
    assert!(diff.is_empty());
    assert!(diff.gutter_marks().is_empty());
    assert_eq!(diff.changed_pairs().count(), 0);
    assert_eq!(
        diff.side_by_side(),
        vec![
            SideRow::Equal { old: 0, new: 0 },
            SideRow::Equal { old: 1, new: 1 },
            SideRow::Equal { old: 2, new: 2 },
        ]
    );
    assert!(WordDiffs::new(&diff, text, text, usize::MAX).is_empty());
}

#[test]
fn only_added() {
    let diff = LineDiff::new("a\nd\n", "a\nb\nc\nd\n");
    assert_eq!(diff.hunks(), &[hunk(1..1, 1..3)]);
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Added, 1..3)]);
    assert_eq!(
        diff.side_by_side(),
        vec![
            SideRow::Equal { old: 0, new: 0 },
            SideRow::Added { new: 1 },
            SideRow::Added { new: 2 },
            SideRow::Equal { old: 1, new: 3 },
        ]
    );
}

#[test]
fn only_removed() {
    let diff = LineDiff::new("a\nb\nc\nd\n", "a\nd\n");
    assert_eq!(diff.hunks(), &[hunk(1..3, 1..1)]);
    // The mark is on the line below the removed lines: "d".
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Deleted, 1..1)]);
    assert_eq!(
        diff.inline(),
        vec![
            InlineRow::Equal { old: 0, new: 0 },
            InlineRow::Removed { old: 1 },
            InlineRow::Removed { old: 2 },
            InlineRow::Equal { old: 3, new: 1 },
        ]
    );
}

#[test]
fn removed_at_the_end_marks_below_the_last_line() {
    let new = "a\nb\n";
    let diff = LineDiff::new("a\nb\nc\n", new);
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Deleted, 2..2)]);
    // The editor shows an empty last line after the final newline: the
    // mark's byte range is the end of the text.
    assert_eq!(Lines::new(new).byte_range(2..2), new.len()..new.len());
}

#[test]
fn replaced_blocks() {
    let old = "a\nb\nc\nd\ne\n";
    let new = "a\nB\nC\nX\nd\ne2\n";
    let diff = LineDiff::new(old, new);
    assert_eq!(diff.hunks(), &[hunk(1..3, 1..4), hunk(4..5, 5..6)]);
    assert_eq!(
        diff.gutter_marks(),
        vec![
            mark(MarkKind::Modified, 1..4),
            mark(MarkKind::Modified, 5..6)
        ]
    );
    assert_eq!(
        diff.changed_pairs().collect::<Vec<_>>(),
        vec![(1, 1), (2, 2), (4, 5)]
    );
    assert_eq!(
        diff.side_by_side(),
        vec![
            SideRow::Equal { old: 0, new: 0 },
            SideRow::Changed { old: 1, new: 1 },
            SideRow::Changed { old: 2, new: 2 },
            SideRow::Added { new: 3 },
            SideRow::Equal { old: 3, new: 4 },
            SideRow::Changed { old: 4, new: 5 },
        ]
    );
    assert_eq!(
        diff.inline(),
        vec![
            InlineRow::Equal { old: 0, new: 0 },
            InlineRow::Removed { old: 1 },
            InlineRow::Removed { old: 2 },
            InlineRow::Added { new: 1 },
            InlineRow::Added { new: 2 },
            InlineRow::Added { new: 3 },
            InlineRow::Equal { old: 3, new: 4 },
            InlineRow::Removed { old: 4 },
            InlineRow::Added { new: 5 },
        ]
    );
}

#[test]
fn replaced_block_longer_on_the_old_side_gets_left_rows() {
    let diff = LineDiff::new("a\nb\nc\nz\n", "X\nz\n");
    assert_eq!(
        diff.side_by_side(),
        vec![
            SideRow::Changed { old: 0, new: 0 },
            SideRow::Removed { old: 1 },
            SideRow::Removed { old: 2 },
            SideRow::Equal { old: 3, new: 1 },
        ]
    );
    assert_eq!(diff.side_by_side()[1].old_line(), Some(1));
    assert_eq!(diff.side_by_side()[1].new_line(), None);
}

#[test]
fn crlf_texts() {
    let diff = LineDiff::new("a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\n");
    assert_eq!(diff.hunks(), &[hunk(1..2, 1..2)]);
    let words = WordDiffs::new(&diff, "a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\n", usize::MAX);
    // The line ending is not part of the word diff.
    assert_eq!(words.old_line(1), Some(&[0..1][..]));
    assert_eq!(words.new_line(1), Some(&[0..1][..]));
}

#[test]
fn line_endings_are_part_of_the_compare() {
    // As in git: decode both texts (sprig_document::decode) to compare
    // with no regard to "\r\n".
    let diff = LineDiff::new("a\r\nb\r\n", "a\nb\r\n");
    assert_eq!(diff.hunks(), &[hunk(0..1, 0..1)]);
    let words = WordDiffs::new(&diff, "a\r\nb\r\n", "a\nb\r\n", usize::MAX);
    assert_eq!(words.old_line(0), Some(&[][..]));
}

#[test]
fn no_final_newline() {
    let diff = LineDiff::new("a\nb", "a\nb\n");
    assert_eq!(diff.hunks(), &[hunk(1..2, 1..2)]);
    assert_eq!(diff.gutter_marks(), vec![mark(MarkKind::Modified, 1..2)]);

    let diff = LineDiff::new("a\nb", "a\nb\nc");
    assert_eq!(diff.hunks(), &[hunk(1..2, 1..3)]);
    assert_eq!(diff.old_lines(), 2);
    assert_eq!(diff.new_lines(), 3);
}

#[test]
fn indent_heuristic_places_an_added_block_at_its_heading() {
    // Without the heuristic, the added block could start at the blank line
    // above "## B" and end before the blank line below "b": both are valid.
    let old = "## A\n\na\n\n## C\n\nc\n";
    let new = "## A\n\na\n\n## B\n\nb\n\n## C\n\nc\n";
    let diff = LineDiff::new(old, new);
    assert_eq!(diff.hunks(), &[hunk(4..4, 4..8)]);
}

// Word diff.

#[test]
fn tokens_are_words_spaces_and_single_other_chars() {
    let line = "foo_bar  = x2+(1.5); can't";
    let got: Vec<&str> = tokens(line).into_iter().map(|(_, token)| token).collect();
    assert_eq!(
        got,
        [
            "foo_bar", "  ", "=", " ", "x2", "+", "(", "1.5", ")", ";", " ", "can't"
        ]
    );
}

#[test]
fn unicode_words() {
    // Precomposed and combining "é", Cyrillic, CJK (one token per
    // ideograph), an emoji ZWJ sequence and an emoji with a variation selector.
    let line = "café cafe\u{301} привет 日本語 👩\u{200D}💻 ✌\u{FE0F}";
    let got: Vec<&str> = tokens(line).into_iter().map(|(_, token)| token).collect();
    assert_eq!(
        got,
        [
            "café",
            " ",
            "cafe\u{301}",
            " ",
            "привет",
            " ",
            "日",
            "本",
            "語",
            " ",
            "👩\u{200D}💻",
            " ",
            "✌\u{FE0F}"
        ]
    );

    let old = "Привет, мир — café";
    let new = "Привет, друг — cafés";
    let words = diff_words(old, new).unwrap();
    assert_eq!(parts(old, &words.old), ["мир", "café"]);
    assert_eq!(parts(new, &words.new), ["друг", "cafés"]);

    // Text with no spaces: only the changed ideograph is marked.
    let old = "今日は良い天気です。";
    let new = "今日は悪い天気です。";
    let words = diff_words(old, new).unwrap();
    assert_eq!(parts(old, &words.old), ["良"]);
    assert_eq!(parts(new, &words.new), ["悪"]);
}

#[test]
fn word_diff_marks_changed_words() {
    let old = "The quick brown fox jumps.";
    let new = "The slow brown fox jumped!";
    let words = diff_words(old, new).unwrap();
    assert_eq!(parts(old, &words.old), ["quick", "jumps."]);
    assert_eq!(parts(new, &words.new), ["slow", "jumped!"]);
}

#[test]
fn word_diff_joins_changes_split_only_by_white_space() {
    let old = "a red car here";
    let new = "a blue bus here";
    let words = diff_words(old, new).unwrap();
    assert_eq!(parts(old, &words.old), ["red car"]);
    assert_eq!(parts(new, &words.new), ["blue bus"]);
}

#[test]
fn word_diff_insert_only_has_no_old_range() {
    let old = "one three";
    let new = "one two three";
    let words = diff_words(old, new).unwrap();
    assert!(words.old.is_empty());
    assert_eq!(parts(new, &words.new), ["two "]);
}

#[test]
fn very_long_lines_get_no_word_diff() {
    let short = "x".repeat(WORD_DIFF_MAX_LINE_CHARS - 1);
    let long = "x".repeat(WORD_DIFF_MAX_LINE_CHARS);
    assert!(diff_words(&short, "y").is_some());
    assert!(diff_words(&long, "y").is_none());
    assert!(diff_words("y", &long).is_none());
    // The limit counts chars, not bytes.
    let wide = "é".repeat(WORD_DIFF_MAX_LINE_CHARS - 1);
    assert!(diff_words(&wide, "y").is_some());

    let old = format!("a\n{long}\nb\n");
    let new = format!("a\n{long}y\nB\n");
    let diff = LineDiff::new(&old, &new);
    let words = WordDiffs::new(&diff, &old, &new, usize::MAX);
    assert_eq!(words.len(), 1);
    assert_eq!(words.old_line(1), None);
    assert_eq!(words.old_line(2), Some(&[0..1][..]));
}

#[test]
fn word_diffs_follow_the_changed_pairs() {
    let old = "same\nold one\nkeep\nlast a\n";
    let new = "same\nnew one\nextra\nkeep\nlast b\n";
    let diff = LineDiff::new(old, new);
    let words = WordDiffs::new(&diff, old, new, usize::MAX);
    assert_eq!(words.len(), 2);
    assert_eq!(words.old_line(0), None);
    assert_eq!(words.old_line(1), Some(&[0..3][..]));
    assert_eq!(words.new_line(1), Some(&[0..3][..]));
    // "extra" is left over in its hunk: no pair, no word diff.
    assert_eq!(words.new_line(2), None);
    assert_eq!(words.old_line(3), Some(&[5..6][..]));
    assert_eq!(words.new_line(4), Some(&[5..6][..]));
}

#[test]
fn word_diffs_stop_at_the_work_budget() {
    let old = "a b\nc d\ne f\n";
    let new = "a x\nc y\ne z\n";
    let diff = LineDiff::new(old, new);
    let all = WordDiffs::new(&diff, old, new, usize::MAX);
    assert_eq!(all.len(), 3);

    // One pair has 3 + 3 tokens and 2 changed tokens: work 6 × 3 = 18. A
    // budget of 19 lets the first pair use 18, so the second pair runs and
    // passes the budget; the third pair gets no word diff.
    let some = WordDiffs::with_max_work(&diff, old, new, usize::MAX, 19);
    assert_eq!(some.len(), 2);
    assert_eq!(some.old_line(1), Some(&[2..3][..]));
    assert_eq!(some.old_line(2), None);
    assert_eq!(some.new_line(2), None);

    let none = WordDiffs::with_max_work(&diff, old, new, usize::MAX, 0);
    assert!(none.is_empty());
}

#[test]
fn large_texts_get_no_word_diffs() {
    let old = "a b\n";
    let new = "a c\n";
    let diff = LineDiff::new(old, new);
    assert_eq!(WordDiffs::new(&diff, old, new, old.len()).len(), 1);
    assert!(WordDiffs::new(&diff, old, new, old.len() - 1).is_empty());
}
