//! Hit-testing in the preview (#166): from a point in the window to a
//! place in the preview text model.
//!
//! Each frame, the renderer keeps the text layout of each piece that it
//! draws, with the bytes of the piece ([`HitPiece`]). A mouse event between
//! two frames finds its place in them. Only drawn pieces are in the list:
//! the layout of a piece that is not drawn has no place.

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{Pixels, Point, TextLayout, point};

/// The text layout of a piece that a frame drew.
#[derive(Clone)]
pub(super) struct HitPiece {
    /// The bytes of the piece in [`super::PreviewText::text`].
    pub range: Range<usize>,
    /// Its layout, with its place in the window.
    pub layout: TextLayout,
}

/// The pieces that the last frame drew, in the order of the text.
pub(super) type Hits = Rc<RefCell<Vec<HitPiece>>>;

/// The place in the text (a byte of [`super::PreviewText::text`]) that is
/// nearest to `position`: in the drawn piece nearest to it (first by
/// height, then by side), at the nearest character edge. `None` if the
/// frame drew no text.
pub(super) fn place_at(hits: &[HitPiece], position: Point<Pixels>) -> Option<usize> {
    let distance = |hit: &HitPiece| {
        let bounds = hit.layout.bounds();
        let off = |at: Pixels, start: Pixels, end: Pixels| {
            if at < start {
                start - at
            } else if at > end {
                at - end
            } else {
                Pixels::ZERO
            }
        };
        (
            off(position.y, bounds.top(), bounds.bottom()),
            off(position.x, bounds.left(), bounds.right()),
        )
    };
    let hit = hits.iter().min_by(|a, b| {
        distance(a)
            .partial_cmp(&distance(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    })?;
    let local = closest_index(&hit.layout, position).min(hit.range.len());
    Some(hit.range.start + local)
}

/// The character edge in `layout` that is nearest to `position`. A point
/// above the text goes to its first line, a point below to its last.
fn closest_index(layout: &TextLayout, position: Point<Pixels>) -> usize {
    let bounds = layout.bounds();
    let line_height = layout.line_height();
    let lines = layout.line_layouts();
    let mut origin = bounds.origin;
    let mut line_start = 0;
    for (ix, line) in lines.iter().enumerate() {
        let height = line.size(line_height).height;
        let bottom = origin.y + height;
        if position.y >= bottom && ix + 1 < lines.len() {
            origin.y = bottom;
            line_start += line.len() + 1;
            continue;
        }
        // Inside the rows of this line, so that a point above or below it
        // finds a row.
        let y =
            (position.y - origin.y).clamp(Pixels::ZERO, (height - line_height).max(Pixels::ZERO));
        let local = point(position.x - origin.x, y);
        let index = match line.closest_index_for_position(local, line_height) {
            Ok(index) | Err(index) => index,
        };
        return line_start + index.min(line.len());
    }
    0
}
