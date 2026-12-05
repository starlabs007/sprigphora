//! Fixed sizes of the app shell, in points.
//!
//! The minimum window size of the app is made from these values, so that
//! the sidebar, the content area and the split panes cannot get too small.

/// Width of the left sidebar.
pub const SIDEBAR_WIDTH: f32 = 240.;

/// Smallest width of one pane in a split (editor or preview, E-2). The
/// content area must hold two of them side by side.
pub const MIN_PANE_WIDTH: f32 = 240.;

/// Smallest height of the content area. Enough for some lines of text and
/// for the two panes of a horizontal split (E-2b).
pub const MIN_CONTENT_HEIGHT: f32 = 320.;

/// Height of the status bar.
pub const STATUS_BAR_HEIGHT: f32 = 24.;

/// Height of the switch at the bottom of the sidebar.
pub const SIDEBAR_SWITCH_HEIGHT: f32 = 32.;

/// Horizontal padding in the title bar, the status bar and the sidebar.
pub const BAR_PADDING_X: f32 = 8.;

/// Space between items in a bar.
pub const BAR_GAP: f32 = 6.;

/// Height of one row of the file tree.
pub const TREE_ROW_HEIGHT: f32 = 24.;

/// Indent of the file tree for each folder level.
pub const TREE_INDENT: f32 = 12.;

/// Width of the space for the expand arrow in a file tree row.
pub const TREE_ICON_SIZE: f32 = 12.;

/// Number of split panes side by side in the widest view mode (E-2).
pub const MAX_PANES_SIDE_BY_SIDE: f32 = 2.;

/// Preview (TDD §9.1): space around the content, left and right.
pub const PREVIEW_PADDING_X: f32 = 32.;

/// Preview: space above the first block and below the last block.
pub const PREVIEW_PADDING_Y: f32 = 32.;

/// Preview: height of the area above and below the visible blocks that the
/// list lays out too, so that blocks do not pop in on scroll.
pub const PREVIEW_OVERDRAW: f32 = 800.;

/// Preview: width of the bar at the left of a quote or an alert.
pub const PREVIEW_QUOTE_BAR_WIDTH: f32 = 4.;

/// Preview: corner radius of code blocks, the front matter box and image
/// placeholders.
pub const PREVIEW_CORNER_RADIUS: f32 = 6.;

/// Preview: width of the line between table cells and under headings 1
/// and 2.
pub const PREVIEW_BORDER_WIDTH: f32 = 1.;

/// Height of the title bar. Same value as `gpui_component::TITLE_BAR_HEIGHT`
/// (that one is `Pixels` and cannot be read in a `const`). A test checks
/// that the two stay equal.
pub const TITLE_BAR_HEIGHT: f32 = 34.;

/// Smallest width of a window: the sidebar and two split panes side by side.
pub const MIN_WINDOW_WIDTH: f32 = SIDEBAR_WIDTH + MAX_PANES_SIDE_BY_SIDE * MIN_PANE_WIDTH;

/// Smallest height of a window: the title bar, the content area and the
/// status bar.
pub const MIN_WINDOW_HEIGHT: f32 = TITLE_BAR_HEIGHT + MIN_CONTENT_HEIGHT + STATUS_BAR_HEIGHT;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_height_matches_gpui_component() {
        assert_eq!(gpui_component::TITLE_BAR_HEIGHT, gpui::px(TITLE_BAR_HEIGHT));
    }
}
