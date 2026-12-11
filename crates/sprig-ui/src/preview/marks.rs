//! Find marks in the preview (V1.0-06, E-8): the fills of the matches of
//! the find bar, as text highlight runs.
//!
//! gpui needs the highlight runs of a text in order and with no overlap.
//! The renderer has its own runs (inline styles, code colors), so
//! [`merge`] cuts them at the match edges and puts the match style on top.
//! The marks come from the text model, so a block that is not laid out
//! needs nothing (the list is virtual).

use std::{cell::Cell, ops::Range, rc::Rc, sync::Arc};

use gpui::{HighlightStyle, Hsla, Pixels};

use super::text::PreviewText;
use crate::find_bar::MATCH_FILL_OPACITY;

/// The matches of the find bar, for the renderer.
#[derive(Debug, Clone)]
pub struct FindMarks {
    /// The text that the matches are in. The renderer uses the marks only
    /// while the view shows this text.
    pub text: Arc<PreviewText>,
    /// All matches, as bytes of `text`, in order.
    pub matches: Rc<[Range<usize>]>,
    /// The index of the current match.
    pub current: Option<usize>,
}

/// The two match styles: all matches, and the current match.
#[derive(Debug, Clone, Copy)]
pub(super) struct MarkStyles {
    all: HighlightStyle,
    current: HighlightStyle,
}

impl MarkStyles {
    /// The style of the current match.
    pub(super) fn current(&self) -> HighlightStyle {
        self.current
    }

    /// Styles from the theme `warning` color (as in the editor) and the
    /// theme `background` color. The current match has a solid fill, and
    /// its text has the background color so it stays easy to read (#81:
    /// no frame, as a text run cannot draw one; no underline, which looks
    /// like a link).
    pub(super) fn new(warning: Hsla, background: Hsla) -> Self {
        Self {
            all: HighlightStyle {
                background_color: Some(warning.opacity(MATCH_FILL_OPACITY)),
                ..HighlightStyle::default()
            },
            current: HighlightStyle {
                background_color: Some(warning),
                color: Some(background),
                ..HighlightStyle::default()
            },
        }
    }
}

/// Where the current match is on screen, from the frame that drew it: the
/// top of its line in window coordinates, and the line height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RevealPoint {
    pub y: Pixels,
    pub line_height: Pixels,
}

/// Highlight runs of a text: bytes and style, in order, with no overlap.
pub(super) type Runs = Vec<(Range<usize>, HighlightStyle)>;

/// The renderer writes the [`RevealPoint`] here when it draws the current
/// match.
pub(super) type RevealCell = Rc<Cell<Option<RevealPoint>>>;

impl FindMarks {
    /// The marks of the piece with the bytes `piece` of the text: ranges
    /// in the piece, with their style, and the range of the current match
    /// if it is in the piece.
    pub(super) fn for_piece(
        &self,
        piece: &Range<usize>,
        styles: MarkStyles,
    ) -> (Runs, Option<Range<usize>>) {
        let first = self
            .matches
            .partition_point(|found| found.end <= piece.start);
        let mut marks = Vec::new();
        let mut current = None;
        for (ix, found) in self.matches.iter().enumerate().skip(first) {
            if found.start >= piece.end {
                break;
            }
            let local =
                found.start.max(piece.start) - piece.start..found.end.min(piece.end) - piece.start;
            let style = if self.current == Some(ix) {
                current = Some(local.clone());
                styles.current
            } else {
                styles.all
            };
            marks.push((local, style));
        }
        (marks, current)
    }
}

/// `runs` with `marks` on top: each mark style goes over the run style
/// under it. Both must be in order and with no overlap; so is the result.
/// Text with no run and no mark has no entry.
pub(super) fn merge(
    runs: &[(Range<usize>, HighlightStyle)],
    marks: &[(Range<usize>, HighlightStyle)],
) -> Vec<(Range<usize>, HighlightStyle)> {
    if marks.is_empty() {
        return runs.to_vec();
    }
    let mut edges: Vec<usize> = runs
        .iter()
        .chain(marks)
        .flat_map(|(range, _)| [range.start, range.end])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut out = Vec::with_capacity(edges.len());
    let (mut run, mut mark) = (0, 0);
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        // Skip the runs and marks that end at or before this part.
        while runs.get(run).is_some_and(|(range, _)| range.end <= start) {
            run += 1;
        }
        while marks.get(mark).is_some_and(|(range, _)| range.end <= start) {
            mark += 1;
        }
        let covers = |item: Option<&(Range<usize>, HighlightStyle)>| {
            item.filter(|(range, _)| range.start <= start)
                .map(|(_, style)| *style)
        };
        let style = match (covers(runs.get(run)), covers(marks.get(mark))) {
            (None, None) => continue,
            (Some(style), None) | (None, Some(style)) => style,
            (Some(base), Some(top)) => base.highlight(top),
        };
        out.push((start..end, style));
    }
    out
}

#[cfg(test)]
mod tests {
    use gpui::{FontWeight, hsla};

    use super::*;

    fn bold() -> HighlightStyle {
        HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        }
    }

    fn fill() -> HighlightStyle {
        HighlightStyle {
            background_color: Some(hsla(0.1, 0.5, 0.5, 1.)),
            ..HighlightStyle::default()
        }
    }

    #[test]
    fn merge_cuts_runs_at_mark_edges() {
        let runs = [(2..6, bold())];
        let marks = [(0..3, fill()), (5..8, fill())];
        assert_eq!(
            merge(&runs, &marks),
            [
                (0..2, fill()),
                (2..3, bold().highlight(fill())),
                (3..5, bold()),
                (5..6, bold().highlight(fill())),
                (6..8, fill()),
            ]
        );
    }

    #[test]
    fn merge_with_no_marks_keeps_the_runs() {
        let runs = [(0..2, bold()), (4..5, bold())];
        assert_eq!(merge(&runs, &[]), runs);
        assert_eq!(merge(&[], &[(1..2, fill())]), [(1..2, fill())]);
    }

    #[test]
    fn marks_of_a_piece_are_local_and_know_the_current_match() {
        let marks = FindMarks {
            text: Arc::default(),
            matches: Rc::from(vec![0..2, 5..7, 9..12, 20..22]),
            current: Some(2),
        };
        let styles = MarkStyles::new(hsla(0.1, 0.5, 0.5, 1.), hsla(0., 0., 1., 1.));
        let (local, current) = marks.for_piece(&(6..11), styles);
        assert_eq!(
            local
                .iter()
                .map(|(range, _)| range.clone())
                .collect::<Vec<_>>(),
            [0..1, 3..5]
        );
        assert_eq!(current, Some(3..5));
        assert_eq!(local[1].1, styles.current);
        assert_eq!(local[0].1, styles.all);
    }
}
