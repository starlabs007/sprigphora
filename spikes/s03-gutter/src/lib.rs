//! Spike S-03 (issue #4): git gutter marks (G-4) in the gpui-component code
//! editor, through the public `GutterDecoration` API of gpui-base 0.12.
//!
//! Two steps, as in TDD §9.6:
//! 1. `diff_marks`: line diff of base text (index or HEAD) and buffer text,
//!    as line ranges with a kind. Pure, runs on the background executor.
//! 2. `to_gutter`: line ranges to UTF-8 byte ranges of the buffer, as
//!    `GutterDecoration` (strip before the line numbers) and
//!    `OverviewRulerDecoration` (marks on the scrollbar track). Set them on
//!    the editor with one `set` call per collection.
//!
//! Between two diffs, the editor moves the byte ranges with each edit, so
//! marks stay on their lines.

use std::ops::Range;

use gpui::{Hsla, hsla};
use gpui_base::input::{GutterDecoration, OverviewRulerDecoration, OverviewRulerLane};
use similar::{DiffOp, TextDiff};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Added,
    Modified,
    /// Lines were removed above line `lines.start`. `lines` is empty.
    Deleted,
}

/// A change in the buffer, in zero-based buffer lines (half-open).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: MarkKind,
    pub lines: Range<usize>,
}

/// Line diff of `base` against `buffer`. A replaced block is `Modified`
/// (all its new lines), as in VS Code and Zed.
pub fn diff_marks(base: &str, buffer: &str) -> Vec<Mark> {
    let diff = TextDiff::from_lines(base, buffer);
    diff.ops()
        .iter()
        .filter_map(|op| match *op {
            DiffOp::Equal { .. } => None,
            DiffOp::Insert {
                new_index, new_len, ..
            } => Some(Mark {
                kind: MarkKind::Added,
                lines: new_index..new_index + new_len,
            }),
            DiffOp::Replace {
                new_index, new_len, ..
            } => Some(Mark {
                kind: MarkKind::Modified,
                lines: new_index..new_index + new_len,
            }),
            DiffOp::Delete { new_index, .. } => Some(Mark {
                kind: MarkKind::Deleted,
                lines: new_index..new_index,
            }),
        })
        .collect()
}

/// Byte offset where each line of `text` starts, plus `text.len()` at the
/// end. So line `i` is `starts[i]..starts[i + 1]`.
pub fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(ix, _)| ix + 1));
    if *starts.last().unwrap() != text.len() {
        starts.push(text.len());
    }
    starts
}

/// The byte range of `lines` in a text with these `starts`.
pub fn byte_range(starts: &[usize], lines: &Range<usize>) -> Range<usize> {
    let at = |line: usize| starts[line.min(starts.len() - 1)];
    at(lines.start)..at(lines.end)
}

#[derive(Clone, Copy, Debug)]
pub struct MarkColors {
    pub added: Hsla,
    pub modified: Hsla,
    pub deleted: Hsla,
}

impl Default for MarkColors {
    /// Spike colors only. The app takes them from the theme (§12.1).
    fn default() -> Self {
        Self {
            added: hsla(130. / 360., 0.50, 0.50, 1.),
            modified: hsla(210. / 360., 0.70, 0.60, 1.),
            deleted: hsla(0., 0.70, 0.60, 1.),
        }
    }
}

impl MarkColors {
    pub fn of(&self, kind: MarkKind) -> Hsla {
        match kind {
            MarkKind::Added => self.added,
            MarkKind::Modified => self.modified,
            MarkKind::Deleted => self.deleted,
        }
    }
}

/// Marks as gutter decorations. `buffer` must be the text the marks were
/// computed for.
pub fn to_gutter(buffer: &str, marks: &[Mark], colors: &MarkColors) -> Vec<GutterDecoration> {
    let starts = line_starts(buffer);
    marks
        .iter()
        .map(|m| GutterDecoration::new(byte_range(&starts, &m.lines)).with_color(colors.of(m.kind)))
        .collect()
}

/// Marks as overview ruler (scrollbar) decorations, left lane as in Monaco.
/// One decoration per mark. Slow with many mixed marks: see `to_overview_bucketed`.
pub fn to_overview(
    buffer: &str,
    marks: &[Mark],
    colors: &MarkColors,
) -> Vec<OverviewRulerDecoration> {
    let starts = line_starts(buffer);
    marks
        .iter()
        .map(|m| {
            OverviewRulerDecoration::new(byte_range(&starts, &m.lines))
                .with_color(colors.of(m.kind))
                .with_lane(OverviewRulerLane::Left)
        })
        .collect()
}

/// Like `to_overview`, but at most about `buckets` decorations. The editor
/// merges only touching ruler marks of the same color, so many marks of mixed
/// kinds give one quad each, every frame. Marks in the same bucket of
/// `lines / buckets` lines become one decoration over their span, in the
/// color of the strongest kind (Deleted, then Modified, then Added).
pub fn to_overview_bucketed(
    buffer: &str,
    marks: &[Mark],
    colors: &MarkColors,
    buckets: usize,
) -> Vec<OverviewRulerDecoration> {
    let starts = line_starts(buffer);
    let lines = starts.len().max(1);
    let size = lines.div_ceil(buckets.max(1)).max(1);
    let rank = |k: MarkKind| match k {
        MarkKind::Added => 0,
        MarkKind::Modified => 1,
        MarkKind::Deleted => 2,
    };
    let mut out: Vec<(usize, MarkKind, Range<usize>)> = Vec::new();
    for m in marks {
        let bucket = m.lines.start / size;
        let span = m.lines.start..m.lines.end.max(m.lines.start);
        match out.last_mut() {
            Some((b, kind, lines)) if *b == bucket => {
                lines.end = lines.end.max(span.end);
                if rank(m.kind) > rank(*kind) {
                    *kind = m.kind;
                }
            }
            _ => out.push((bucket, m.kind, span)),
        }
    }
    out.into_iter()
        .map(|(_, kind, lines)| {
            OverviewRulerDecoration::new(byte_range(&starts, &lines))
                .with_color(colors.of(kind))
                .with_lane(OverviewRulerLane::Left)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(kind: MarkKind, lines: Range<usize>) -> Mark {
        Mark { kind, lines }
    }

    #[test]
    fn no_change_no_marks() {
        assert!(diff_marks("a\nb\n", "a\nb\n").is_empty());
    }

    #[test]
    fn added_modified_deleted() {
        let base = "a\nb\nc\nd\ne\n";
        let buf = "a\nX\nc\nnew1\nnew2\nd\n";
        // b -> X modified; new1,new2 added after c; e deleted at the end.
        assert_eq!(
            diff_marks(base, buf),
            vec![
                m(MarkKind::Modified, 1..2),
                m(MarkKind::Added, 3..5),
                m(MarkKind::Deleted, 6..6),
            ]
        );
    }

    #[test]
    fn deleted_at_top() {
        assert_eq!(diff_marks("x\na\n", "a\n"), vec![m(MarkKind::Deleted, 0..0)]);
    }

    #[test]
    fn byte_ranges() {
        let buf = "a\nX\nc\n";
        let starts = line_starts(buf);
        assert_eq!(starts, vec![0, 2, 4, 6]);
        assert_eq!(byte_range(&starts, &(1..2)), 2..4);
        assert_eq!(byte_range(&starts, &(3..3)), 6..6);
        // No final newline: the last line ends at text.len().
        let starts = line_starts("a\nb");
        assert_eq!(starts, vec![0, 2, 3]);
        assert_eq!(byte_range(&starts, &(1..2)), 2..3);
    }
}
