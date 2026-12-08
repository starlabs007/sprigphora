//! Word diff inside changed line pairs (G-7, G-8, #122 Q2, Q3).

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::{LineDiff, Lines};

/// A line pair gets a word diff only when both lines have fewer chars than
/// this. Longer lines get line marks only (#122 Q2): the diff view shows
/// one row per line with no wrap, so words far out on a very long line are
/// rarely seen, and the cost grows with the line length.
pub const WORD_DIFF_MAX_LINE_CHARS: usize = 2_000;

/// The changed parts of an old and a new line: byte ranges into each line
/// (line ending not included), in order, not touching each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordDiff {
    /// Removed parts of the old line.
    pub old: Vec<Range<usize>>,
    /// Added parts of the new line.
    pub new: Vec<Range<usize>>,
}

/// The word diff of two lines (no line endings). `None` when a line has
/// [`WORD_DIFF_MAX_LINE_CHARS`] chars or more.
///
/// Tokens are the parts between Unicode word boundaries (UAX #29): words
/// (`can't`, `foo_bar` and `1.5` are one word each), runs of spaces, and
/// each other char alone. Each CJK ideograph is a token of its own, so a
/// change in text with no spaces does not mark the whole sentence. A token
/// never splits a char with its combining marks or an emoji sequence. Two
/// changes with only white space between them make one range, so a changed
/// phrase is one range and not one per word.
pub fn diff_words(old: &str, new: &str) -> Option<WordDiff> {
    if too_long(old) || too_long(new) {
        return None;
    }
    let old_tokens = tokens(old);
    let new_tokens = tokens(new);
    let mut input = InternedInput::default();
    input.update_before(old_tokens.iter().map(|&(_, token)| token));
    input.update_after(new_tokens.iter().map(|&(_, token)| token));
    // Myers, not histogram: words are small tokens that repeat a lot, where
    // histogram falls back to Myers after a costly check (imara-diff docs).
    let diff = Diff::compute(Algorithm::Myers, &input);

    let mut hunks: Vec<imara_diff::Hunk> = Vec::new();
    for hunk in diff.hunks() {
        if let Some(last) = hunks.last_mut() {
            // The gap is equal on both sides, so the merged ranges stay in
            // step: the unchanged parts of the two lines are still equal.
            let gap = &old_tokens[last.before.end as usize..hunk.before.start as usize];
            if gap
                .iter()
                .all(|(_, token)| token.chars().all(char::is_whitespace))
            {
                last.before.end = hunk.before.end;
                last.after.end = hunk.after.end;
                continue;
            }
        }
        hunks.push(hunk);
    }

    let ranges = |tokens: &[(usize, &str)], line: &str, range: Range<u32>| {
        let at = |ix: u32| {
            tokens
                .get(ix as usize)
                .map_or(line.len(), |&(start, _)| start)
        };
        at(range.start)..at(range.end)
    };
    Some(WordDiff {
        old: hunks
            .iter()
            .filter(|hunk| !hunk.before.is_empty())
            .map(|hunk| ranges(&old_tokens, old, hunk.before.clone()))
            .collect(),
        new: hunks
            .iter()
            .filter(|hunk| !hunk.after.is_empty())
            .map(|hunk| ranges(&new_tokens, new, hunk.after.clone()))
            .collect(),
    })
}

/// True when `line` has [`WORD_DIFF_MAX_LINE_CHARS`] chars or more. A line
/// with fewer bytes has fewer chars, so most lines are not counted.
fn too_long(line: &str) -> bool {
    line.len() >= WORD_DIFF_MAX_LINE_CHARS && line.chars().count() >= WORD_DIFF_MAX_LINE_CHARS
}

/// The tokens of `line` with their start byte offsets.
pub(crate) fn tokens(line: &str) -> Vec<(usize, &str)> {
    line.split_word_bound_indices().collect()
}

/// The word diffs of all changed line pairs of a [`LineDiff`], for the
/// diff view. Look up a line with [`WordDiffs::old_line`] or
/// [`WordDiffs::new_line`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordDiffs {
    /// One entry per changed pair with a word diff. In order of both the old
    /// and the new line (pairs never cross).
    pairs: Vec<PairWords>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PairWords {
    old_line: usize,
    new_line: usize,
    words: WordDiff,
}

impl WordDiffs {
    /// Word diffs of the changed pairs of `diff`, the line diff of `old`
    /// against `new`. Empty when a text is longer than `max_text_bytes`
    /// (#122 Q3: callers pass `large_files.plain_source_mb`); the view then
    /// shows line colors only.
    pub fn new(diff: &LineDiff, old: &str, new: &str, max_text_bytes: usize) -> Self {
        if old.len() > max_text_bytes || new.len() > max_text_bytes {
            return Self::default();
        }
        let old_text = Lines::new(old);
        let new_text = Lines::new(new);
        let pairs = diff
            .changed_pairs()
            .filter_map(|(old_line, new_line)| {
                let words = diff_words(old_text.get(old_line), new_text.get(new_line))?;
                Some(PairWords {
                    old_line,
                    new_line,
                    words,
                })
            })
            .collect();
        Self { pairs }
    }

    /// The number of line pairs with a word diff.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// True when no line pair has a word diff.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The removed parts of old line `line`, or `None` if the line has no
    /// word diff (not changed, no pair, too long, or a text too large).
    pub fn old_line(&self, line: usize) -> Option<&[Range<usize>]> {
        let ix = self
            .pairs
            .binary_search_by_key(&line, |pair| pair.old_line)
            .ok()?;
        Some(&self.pairs[ix].words.old)
    }

    /// The added parts of new line `line`, or `None` as for [`Self::old_line`].
    pub fn new_line(&self, line: usize) -> Option<&[Range<usize>]> {
        let ix = self
            .pairs
            .binary_search_by_key(&line, |pair| pair.new_line)
            .ok()?;
        Some(&self.pairs[ix].words.new)
    }
}
