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

/// Work budget of [`WordDiffs::new`] for one diff, in the unit of
/// `diff_words_with_work`. Measured (release, Apple silicon): 1.2 to 2.5
/// million units per ms on long lines that are almost all different; the
/// worst-case bench (3,000 such pairs) stops after 24 pairs in 82 ms, not
/// about 10 s. A usual pair (80 chars, one word changed) is about 1,300 units,
/// so usual diffs never reach it (#130 review).
pub const WORD_DIFF_MAX_WORK: u64 = 100_000_000;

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
    diff_words_with_work(old, new).map(|(words, _)| words)
}

/// [`diff_words`] and its work: `(old tokens + new tokens) × (changed
/// tokens + 1)`, the size of the Myers search (O((N + M) × D)). The `+ 1`
/// counts the token split of a pair with no change.
fn diff_words_with_work(old: &str, new: &str) -> Option<(WordDiff, u64)> {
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
    let changed = u64::from(diff.count_additions() + diff.count_removals());
    let work = (old_tokens.len() + new_tokens.len()) as u64 * (changed + 1);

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
    let words = WordDiff {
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
    };
    Some((words, work))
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
    ///
    /// The pairs are done from the top until their work reaches
    /// [`WORD_DIFF_MAX_WORK`]; the pairs after that get no word diff. So
    /// many long lines that are almost all different cannot take seconds.
    pub fn new(diff: &LineDiff, old: &str, new: &str, max_text_bytes: usize) -> Self {
        Self::with_max_work(diff, old, new, max_text_bytes, WORD_DIFF_MAX_WORK)
    }

    /// [`Self::new`] with a work budget of `max_work`.
    pub(crate) fn with_max_work(
        diff: &LineDiff,
        old: &str,
        new: &str,
        max_text_bytes: usize,
        max_work: u64,
    ) -> Self {
        if old.len() > max_text_bytes || new.len() > max_text_bytes {
            return Self::default();
        }
        let old_text = Lines::new(old);
        let new_text = Lines::new(new);
        let mut work = 0;
        let mut pairs = Vec::new();
        for (old_line, new_line) in diff.changed_pairs() {
            if work >= max_work {
                break;
            }
            let Some((words, pair_work)) =
                diff_words_with_work(old_text.get(old_line), new_text.get(new_line))
            else {
                continue;
            };
            work += pair_work;
            pairs.push(PairWords {
                old_line,
                new_line,
                words,
            });
        }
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
    /// word diff (not changed, no pair, too long, a text too large, or past
    /// the work budget).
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
