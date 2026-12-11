//! Fixed sizes of the app shell, in points.
//!
//! The minimum window size of the app is made from these values, so that
//! the sidebar, the content area and the split panes cannot get too small.

/// Width of the left sidebar.
pub const SIDEBAR_WIDTH: f32 = 240.;

/// Smallest width of one pane in a split (editor or preview, E-2). The
/// content area must hold two of them side by side.
pub const MIN_PANE_WIDTH: f32 = 240.;

/// Smallest height of one pane in a horizontal split (E-2b). Two of them
/// and the divider fit in [`MIN_CONTENT_HEIGHT`].
pub const MIN_PANE_HEIGHT: f32 = 120.;

/// Width (vertical split) or height (horizontal split) of the area of the
/// split divider that the user can drag (E-2b).
pub const DIVIDER_HIT_SIZE: f32 = 6.;

/// Width of the line that the split divider draws.
pub const DIVIDER_LINE_SIZE: f32 = 1.;

/// Smallest height of the content area. Enough for some lines of text and
/// for the two panes of a horizontal split (E-2b).
pub const MIN_CONTENT_HEIGHT: f32 = 320.;

/// Height of the tab bar above the document (T-1).
pub const TAB_BAR_HEIGHT: f32 = 32.;

/// Width of a tab while the bar has room. With more tabs, tabs get
/// narrower down to [`TAB_MIN_WIDTH`], then the bar scrolls (#47 Q3).
pub const TAB_MAX_WIDTH: f32 = 200.;

/// Smallest width of a tab: enough for some letters of the name and the
/// close button.
pub const TAB_MIN_WIDTH: f32 = 96.;

/// Horizontal padding in a tab.
pub const TAB_PADDING_X: f32 = 10.;

/// Size of the close button of a tab, and of the place for the dirty dot.
pub const TAB_CLOSE_SIZE: f32 = 16.;

/// Size of the dirty dot of a tab.
pub const TAB_DIRTY_DOT_SIZE: f32 = 8.;

/// Height of the status bar.
pub const STATUS_BAR_HEIGHT: f32 = 24.;

/// Height of the switch at the bottom of the sidebar.
pub const SIDEBAR_SWITCH_HEIGHT: f32 = 32.;

/// Horizontal padding in the title bar, the status bar and the sidebar.
pub const BAR_PADDING_X: f32 = 8.;

/// Space between items in a bar.
pub const BAR_GAP: f32 = 6.;

/// Find bar (E-8): width of the find and replace fields. They shrink in a
/// narrow pane.
pub const FIND_FIELD_WIDTH: f32 = 240.;

/// Find bar: space above and below its rows.
pub const FIND_BAR_PADDING_Y: f32 = 4.;

/// Find bar: width of the button that shows or hides the replace field
/// (a small icon button).
pub const FIND_TOGGLE_WIDTH: f32 = 24.;

/// Find bar: indent of the replace row, so that the replace field lines up
/// with the find field.
pub const FIND_REPLACE_INDENT: f32 = FIND_TOGGLE_WIDTH + BAR_GAP;

/// Find bar: minimum width of the count (`n/total`), so that the buttons
/// after it do not move while the count changes.
pub const FIND_STATUS_MIN_WIDTH: f32 = 72.;

/// Space between the items of the status bar (cursor, word count, edited).
pub const STATUS_ITEM_GAP: f32 = 12.;

/// Gap between a small icon and its text (the branch in the status bar).
pub const ICON_TEXT_GAP: f32 = 4.;

/// Height of one row of the file tree.
pub const TREE_ROW_HEIGHT: f32 = 24.;

/// Indent of the file tree for each folder level.
pub const TREE_INDENT: f32 = 12.;

/// Width of the space for the expand arrow in a file tree row.
pub const TREE_ICON_SIZE: f32 = 12.;

/// Size of the git dot of a folder with changes below it (#123 Q1).
pub const TREE_GIT_DOT_SIZE: f32 = 6.;

/// Width of the git badge column at the right of a file tree or Git panel
/// row. The letter (or the folder dot) is centered in it, so letters of
/// different widths (`M`, `!`) line up on one center line.
pub const GIT_BADGE_WIDTH: f32 = 16.;

/// Quick Open (T-6): width of the panel. It shrinks in a narrow window.
pub const QUICK_OPEN_WIDTH: f32 = 560.;

/// Quick Open: space between the top of the content area and the panel.
pub const QUICK_OPEN_TOP: f32 = 8.;

/// Quick Open: height of one result row.
pub const QUICK_OPEN_ROW_HEIGHT: f32 = 28.;

/// Quick Open: the result list grows up to this many rows, then scrolls.
pub const QUICK_OPEN_MAX_ROWS: f32 = 12.;

/// Quick Open: space around the field and the list in the panel.
pub const QUICK_OPEN_PADDING: f32 = 6.;

/// Quick Open: corner radius of the panel.
pub const QUICK_OPEN_CORNER_RADIUS: f32 = 8.;

/// Hunk popover (G-14, #152): largest width of the panel. Long base lines
/// are cut at the edge.
pub const HUNK_POPOVER_MAX_WIDTH: f32 = 560.;

/// Hunk popover: the panel shows at most this many base lines, then a
/// "N more lines" note. A large hunk would else make one element per line
/// in each frame.
pub const HUNK_POPOVER_MAX_LINES: usize = 20;

/// Hunk popover: space between the click and the panel, so the pointer
/// does not hide the first line.
pub const HUNK_POPOVER_OFFSET: f32 = 4.;

/// Search panel (M2-02): height of one result row. The same as a file
/// tree row, so the two panels look alike.
pub const SEARCH_ROW_HEIGHT: f32 = TREE_ROW_HEIGHT;

/// Search panel: indent of a line row under its file row.
pub const SEARCH_LINE_INDENT: f32 = 2. * TREE_INDENT;

/// Search panel: space around the fields and between them.
pub const SEARCH_PADDING: f32 = 6.;

/// Search panel: space between the option buttons in the query field.
pub const SEARCH_OPTION_GAP: f32 = 2.;

/// Git panel (M3-04): height of one row. The same as a file tree row, so
/// the panels look alike.
pub const GIT_ROW_HEIGHT: f32 = TREE_ROW_HEIGHT;

/// Git panel: indent of a group title under its repository title.
pub const GIT_GROUP_INDENT: f32 = TREE_INDENT;

/// Git panel: indent of a file row under its group title.
pub const GIT_FILE_INDENT: f32 = 2. * TREE_INDENT;

/// Git panel: space around a message (no repository, git off).
pub const GIT_MESSAGE_PADDING: f32 = 8.;

/// Git panel: space around the commit box (#149).
pub const COMMIT_BOX_PADDING: f32 = 8.;

/// Git panel: space between the rows of the commit box.
pub const COMMIT_BOX_GAP: f32 = BAR_GAP;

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

// The tab bar, two panes of a horizontal split and the divider fit in the
// content area.
const _: () =
    assert!(TAB_BAR_HEIGHT + 2. * MIN_PANE_HEIGHT + DIVIDER_HIT_SIZE <= MIN_CONTENT_HEIGHT);

/// Smallest height of a window: the title bar, the content area and the
/// status bar.
pub const MIN_WINDOW_HEIGHT: f32 = TITLE_BAR_HEIGHT + MIN_CONTENT_HEIGHT + STATUS_BAR_HEIGHT;

/// Diff view (G-7, G-8): height of the bar above the rows, as the tab bar.
pub const DIFF_HEADER_HEIGHT: f32 = TAB_BAR_HEIGHT;

/// Diff view: row height as a multiple of the font size. All rows have
/// this one height, so the view can use `uniform_list` (TDD §9.5).
pub const DIFF_LINE_HEIGHT_EM: f32 = 1.5;

/// Diff view: padding left and right of a line number column and of the
/// text.
pub const DIFF_CELL_PADDING_X: f32 = 6.;

/// Diff view: width of the line between the two sides (side by side).
pub const DIFF_DIVIDER_WIDTH: f32 = 1.;

/// Diff view: padding around a message (no changes, binary).
pub const DIFF_MESSAGE_PADDING: f32 = 16.;

/// Diff view: space before the "No newline at end of file" marker, in
/// chars of the editor font.
pub const DIFF_NO_NEWLINE_GAP_CHARS: usize = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_height_matches_gpui_component() {
        assert_eq!(gpui_component::TITLE_BAR_HEIGHT, gpui::px(TITLE_BAR_HEIGHT));
    }
}
