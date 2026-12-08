//! Rows of the diff view (G-7, G-8): one row per line of the view, so the
//! view can use a list with one fixed row height (TDD §9.5).

use crate::LineDiff;

/// A row of the side-by-side view (G-7): old text left, new text right.
/// Where a side has no line, the view shows an empty filler row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideRow {
    /// The same line on both sides.
    Equal {
        /// Old line.
        old: usize,
        /// New line.
        new: usize,
    },
    /// A changed line pair (see [`LineDiff::changed_pairs`]).
    Changed {
        /// Old line.
        old: usize,
        /// New line.
        new: usize,
    },
    /// A removed old line; filler on the right.
    Removed {
        /// Old line.
        old: usize,
    },
    /// An added new line; filler on the left.
    Added {
        /// New line.
        new: usize,
    },
}

impl SideRow {
    /// The old line of the row, if the left side has one.
    pub fn old_line(&self) -> Option<usize> {
        match *self {
            Self::Equal { old, .. } | Self::Changed { old, .. } | Self::Removed { old } => {
                Some(old)
            }
            Self::Added { .. } => None,
        }
    }

    /// The new line of the row, if the right side has one.
    pub fn new_line(&self) -> Option<usize> {
        match *self {
            Self::Equal { new, .. } | Self::Changed { new, .. } | Self::Added { new } => Some(new),
            Self::Removed { .. } => None,
        }
    }
}

/// A row of the inline view (G-8): one column, removed lines (`-`) then
/// added lines (`+`) of each change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineRow {
    /// The same line on both sides.
    Equal {
        /// Old line.
        old: usize,
        /// New line.
        new: usize,
    },
    /// A removed old line (`-`).
    Removed {
        /// Old line.
        old: usize,
    },
    /// An added new line (`+`).
    Added {
        /// New line.
        new: usize,
    },
}

impl LineDiff {
    /// All rows of the side-by-side view, equal lines included. In each
    /// hunk the changed pairs come first, then the lines that are left
    /// over on the longer side, with a filler on the other side.
    pub fn side_by_side(&self) -> Vec<SideRow> {
        let mut rows = Vec::with_capacity(self.old_lines().max(self.new_lines()));
        let (mut old, mut new) = (0, 0);
        for hunk in self.hunks() {
            rows.extend(
                (old..hunk.old.start)
                    .zip(new..hunk.new.start)
                    .map(|(old, new)| SideRow::Equal { old, new }),
            );
            let pairs = hunk.old.len().min(hunk.new.len());
            rows.extend(
                hunk.old
                    .clone()
                    .zip(hunk.new.clone())
                    .map(|(old, new)| SideRow::Changed { old, new }),
            );
            rows.extend((hunk.old.start + pairs..hunk.old.end).map(|old| SideRow::Removed { old }));
            rows.extend((hunk.new.start + pairs..hunk.new.end).map(|new| SideRow::Added { new }));
            (old, new) = (hunk.old.end, hunk.new.end);
        }
        rows.extend(
            (old..self.old_lines())
                .zip(new..self.new_lines())
                .map(|(old, new)| SideRow::Equal { old, new }),
        );
        rows
    }

    /// All rows of the inline view, equal lines included.
    pub fn inline(&self) -> Vec<InlineRow> {
        let changed: usize = self.hunks().iter().map(|hunk| hunk.old.len()).sum();
        let mut rows = Vec::with_capacity(self.new_lines() + changed);
        let (mut old, mut new) = (0, 0);
        for hunk in self.hunks() {
            rows.extend(
                (old..hunk.old.start)
                    .zip(new..hunk.new.start)
                    .map(|(old, new)| InlineRow::Equal { old, new }),
            );
            rows.extend(hunk.old.clone().map(|old| InlineRow::Removed { old }));
            rows.extend(hunk.new.clone().map(|new| InlineRow::Added { new }));
            (old, new) = (hunk.old.end, hunk.new.end);
        }
        rows.extend(
            (old..self.old_lines())
                .zip(new..self.new_lines())
                .map(|(old, new)| InlineRow::Equal { old, new }),
        );
        rows
    }
}
