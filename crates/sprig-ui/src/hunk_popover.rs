//! The hunk popover (G-14, #152, TDD §9.6): a click on a git gutter mark
//! shows the base lines of its hunk (no colors) and a Revert button.
//!
//! [`HunkPopover`] only holds what it shows and draws it. The document view
//! opens and closes it, and applies Revert as one edit of the buffer.

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, Pixels, Point, SharedString, Styled as _, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use sprig_diff::MarkKind;

use crate::{git_gutter::GutterHunk, layout, settings::SettingsStore, strings};

/// The key that closes the popover (the gpui name of the Esc key).
pub const ESCAPE_KEY: &str = "escape";

/// The debug selector of the popover panel (tests).
pub const POPOVER_SELECTOR: &str = "hunk-popover";

/// The debug selector of the Revert button (tests).
pub const REVERT_SELECTOR: &str = "hunk-revert";

/// The popover of one hunk, at the place of the click.
#[derive(Clone, Debug)]
pub struct HunkPopover {
    /// Unique in its document view: a mouse down outside closes only this
    /// popover, not a newer one.
    id: u64,
    hunk: GutterHunk,
    /// The editor line of the click: Revert looks the hunk up again there.
    line: usize,
    /// The click, in window coordinates.
    position: Point<Pixels>,
    /// The editor scroll offset at the click: a scroll closes the popover.
    scroll: Point<Pixels>,
}

impl HunkPopover {
    /// The popover `id` of `hunk`, for a click on editor line `line` at
    /// `position`, with the editor at scroll offset `scroll`.
    pub fn new(
        id: u64,
        hunk: GutterHunk,
        line: usize,
        position: Point<Pixels>,
        scroll: Point<Pixels>,
    ) -> Self {
        Self {
            id,
            hunk,
            line,
            position,
            scroll,
        }
    }

    /// The id of the popover in its document view.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The hunk that the popover shows.
    pub fn hunk(&self) -> &GutterHunk {
        &self.hunk
    }

    /// The editor line of the click.
    pub fn line(&self) -> usize {
        self.line
    }

    /// The click, in window coordinates.
    pub fn position(&self) -> Point<Pixels> {
        self.position
    }

    /// The editor scroll offset when the popover opened.
    pub fn scroll(&self) -> Point<Pixels> {
        self.scroll
    }

    /// The panel. `can_revert` is false in a read-only document: the
    /// button shows, disabled. `on_close` runs on a mouse down outside the
    /// panel.
    pub fn render(
        &self,
        can_revert: bool,
        text_size: Pixels,
        on_revert: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let padding = px(layout::QUICK_OPEN_PADDING);
        let offset = px(layout::HUNK_POPOVER_OFFSET);
        let font = SettingsStore::global(cx).fonts().editor.clone();
        // The base text has only "\n" line endings (`sprig_document::decode`).
        let lines: Vec<&str> = self.hunk.old_text.lines().collect();
        let shown = lines.len().min(layout::HUNK_POPOVER_MAX_LINES);
        let more = lines.len() - shown;
        let body: AnyElement = if self.hunk.kind == MarkKind::Added {
            div()
                .text_color(theme.muted_foreground)
                .child(strings::HUNK_NO_BASE_LINES)
                .into_any_element()
        } else {
            v_flex()
                .font_family(font)
                .text_size(text_size)
                .children(lines[..shown].iter().map(|line| {
                    // A space keeps the row height of an empty line.
                    let text: SharedString = if line.is_empty() {
                        " ".into()
                    } else {
                        line.to_string().into()
                    };
                    div().whitespace_nowrap().overflow_hidden().child(text)
                }))
                .into_any_element()
        };
        deferred(
            anchored()
                .position(self.position + Point::new(offset, offset))
                .snap_to_window()
                .child(
                    v_flex()
                        .id(POPOVER_SELECTOR)
                        .debug_selector(|| POPOVER_SELECTOR.into())
                        .occlude()
                        // A click in the panel does not reach the editor.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(on_close)
                        .max_w(px(layout::HUNK_POPOVER_MAX_WIDTH))
                        .p(padding)
                        .gap(padding)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(px(layout::QUICK_OPEN_CORNER_RADIUS))
                        .shadow_lg()
                        .child(body)
                        .when(more > 0, |panel| {
                            panel.child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .child(strings::hunk_more_lines(more)),
                            )
                        })
                        .child(
                            h_flex().justify_end().child(
                                Button::new(REVERT_SELECTOR)
                                    .debug_selector(|| REVERT_SELECTOR.into())
                                    .label(strings::HUNK_REVERT)
                                    .small()
                                    .primary()
                                    .disabled(!can_revert)
                                    .on_click(on_revert),
                            ),
                        ),
                ),
        )
        .into_any_element()
    }
}
