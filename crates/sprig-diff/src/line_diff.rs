//! The line diff and the gutter marks.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};

/// A changed part of the texts: the old lines `old` became the new lines
/// `new`. At least one of the two ranges is not empty. An empty range is
/// the place where the lines of the other side were removed or added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Old lines (removed).
    pub old: Range<usize>,
    /// New lines (added).
    pub new: Range<usize>,
}

/// The line diff of an old and a new text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineDiff {
    hunks: Vec<Hunk>,
    old_lines: usize,
    new_lines: usize,
}

impl LineDiff {
    /// Diffs `old` against `new` by lines (the split of [`crate::Lines`]).
    ///
    /// Histogram algorithm (as `git diff --histogram`), then the git
    /// indent heuristic for the place of a hunk that could move up or down.
    pub fn new(old: &str, new: &str) -> Self {
        let input = InternedInput::new(old, new);
        let mut diff = Diff::compute(Algorithm::Histogram, &input);
        diff.postprocess_lines(&input);
        let hunks = diff
            .hunks()
            .map(|hunk| Hunk {
                old: hunk.before.start as usize..hunk.before.end as usize,
                new: hunk.after.start as usize..hunk.after.end as usize,
            })
            .collect();
        Self {
            hunks,
            old_lines: input.before.len(),
            new_lines: input.after.len(),
        }
    }

    /// The changes, in line order. Hunks do not touch: between two hunks
    /// there is at least one equal line.
    pub fn hunks(&self) -> &[Hunk] {
        &self.hunks
    }

    /// True when the texts have the same lines.
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    /// The number of lines in the old text.
    pub fn old_lines(&self) -> usize {
        self.old_lines
    }

    /// The number of lines in the new text.
    pub fn new_lines(&self) -> usize {
        self.new_lines
    }

    /// Pairs of an old and a new line that changed (a "modified" line). In
    /// a hunk, old line `i` pairs with new line `i`; the lines that are
    /// left over on the longer side have no pair. Word diffs and the
    /// changed rows of the side-by-side view use these pairs.
    pub fn changed_pairs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.hunks
            .iter()
            .flat_map(|hunk| hunk.old.clone().zip(hunk.new.clone()))
    }

    /// The gutter marks of the new text (TDD §9.6): lines only added are
    /// `Added`, a replaced block is `Modified` (all its new lines), and
    /// removed lines are a `Deleted` mark with an empty range at the new
    /// line below them.
    pub fn gutter_marks(&self) -> Vec<GutterMark> {
        self.hunks
            .iter()
            .map(|hunk| {
                let kind = if hunk.old.is_empty() {
                    MarkKind::Added
                } else if hunk.new.is_empty() {
                    MarkKind::Deleted
                } else {
                    MarkKind::Modified
                };
                GutterMark {
                    kind,
                    lines: hunk.new.clone(),
                }
            })
            .collect()
    }
}

/// The kind of a gutter mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkKind {
    /// New lines, with no old lines in their place.
    Added,
    /// New lines in place of old lines.
    Modified,
    /// Old lines were removed above line `lines.start`; `lines` is empty.
    Deleted,
}

/// A gutter mark: a range of new lines with a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GutterMark {
    /// What changed.
    pub kind: MarkKind,
    /// New lines. Empty for `Deleted`: then `lines.start` is the line below
    /// the removed lines (it can be the line count: below the last line).
    pub lines: Range<usize>,
}
