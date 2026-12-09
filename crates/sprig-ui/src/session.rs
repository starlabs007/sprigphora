//! Conversions between the view state of a tab and its entry in the session
//! file (F-9, TDD §12.3).

use std::path::PathBuf;

use gpui::{ListOffset, WindowBounds, px};
use sprig_settings::DiffLayout;
use sprig_workspace::{
    DiffSession, DiffTarget, EditorSession, FrameState, PreviewTop, SessionDiffLayout, SessionMode,
    SessionPanel, SessionSplit, TabSession, WindowFrame,
};

use crate::{
    document_view::{EditorView, SplitLayout, ViewMode, ViewState},
    workspace_view::SidebarPanel,
};

impl From<SidebarPanel> for SessionPanel {
    fn from(panel: SidebarPanel) -> Self {
        match panel {
            SidebarPanel::Files => SessionPanel::Files,
            SidebarPanel::Search => SessionPanel::Search,
            SidebarPanel::Git => SessionPanel::Git,
        }
    }
}

impl From<SessionPanel> for SidebarPanel {
    fn from(panel: SessionPanel) -> Self {
        match panel {
            SessionPanel::Files => SidebarPanel::Files,
            SessionPanel::Search => SidebarPanel::Search,
            SessionPanel::Git => SidebarPanel::Git,
        }
    }
}

impl From<ViewMode> for SessionMode {
    fn from(mode: ViewMode) -> Self {
        match mode {
            ViewMode::Read => SessionMode::Read,
            ViewMode::SplitVertical => SessionMode::SplitVertical,
            ViewMode::SplitHorizontal => SessionMode::SplitHorizontal,
            ViewMode::Source => SessionMode::Source,
        }
    }
}

impl From<SessionMode> for ViewMode {
    fn from(mode: SessionMode) -> Self {
        match mode {
            SessionMode::Read => ViewMode::Read,
            SessionMode::SplitVertical => ViewMode::SplitVertical,
            SessionMode::SplitHorizontal => ViewMode::SplitHorizontal,
            SessionMode::Source => ViewMode::Source,
        }
    }
}

impl From<SplitLayout> for SessionSplit {
    fn from(layout: SplitLayout) -> Self {
        SessionSplit {
            editor_fraction: layout.editor_fraction,
            editor_first: layout.editor_first,
        }
    }
}

/// The session entry of a window frame.
pub fn window_frame(bounds: WindowBounds) -> WindowFrame {
    let (state, rect) = match bounds {
        WindowBounds::Windowed(rect) => (FrameState::Normal, rect),
        WindowBounds::Maximized(rect) => (FrameState::Maximized, rect),
        WindowBounds::Fullscreen(rect) => (FrameState::FullScreen, rect),
    };
    WindowFrame {
        state,
        x: rect.origin.x.as_f32(),
        y: rect.origin.y.as_f32(),
        width: rect.size.width.as_f32(),
        height: rect.size.height.as_f32(),
    }
}

/// The session entry of a tab of `path` with `view`.
pub fn tab_session(path: PathBuf, view: &ViewState) -> TabSession {
    TabSession {
        path,
        mode: view.mode.into(),
        last_split: view.last_split.into(),
        vertical: Some(view.vertical.into()),
        horizontal: Some(view.horizontal.into()),
        preview_top: PreviewTop {
            item: view.preview_top.item_ix,
            offset: view.preview_top.offset_in_item.as_f32(),
        },
        editor: view.editor.map(|editor| EditorSession {
            selection_start: editor.selection.0,
            selection_end: editor.selection.1,
            scroll_y: editor.scroll_y,
        }),
        diff: None,
    }
}

/// The session entry of a diff tab of `path` (#126 Q4).
pub fn diff_tab_session(path: PathBuf, target: DiffTarget, layout: DiffLayout) -> TabSession {
    TabSession {
        path,
        mode: SessionMode::default(),
        last_split: SessionMode::SplitVertical,
        vertical: None,
        horizontal: None,
        preview_top: PreviewTop::default(),
        editor: None,
        diff: Some(DiffSession {
            target,
            layout: match layout {
                DiffLayout::SideBySide => SessionDiffLayout::SideBySide,
                DiffLayout::Inline => SessionDiffLayout::Inline,
            },
        }),
    }
}

/// The layout of a diff tab of the session.
pub fn diff_layout(layout: SessionDiffLayout) -> DiffLayout {
    match layout {
        SessionDiffLayout::SideBySide => DiffLayout::SideBySide,
        SessionDiffLayout::Inline => DiffLayout::Inline,
    }
}

/// The view state of a session entry. Values out of range (a file of
/// another version or edited by hand) take the defaults.
pub fn view_state(tab: &TabSession) -> ViewState {
    let layout = |split: Option<SessionSplit>, default: SplitLayout| {
        split
            .and_then(SessionSplit::checked)
            .map_or(default, |split| SplitLayout {
                editor_fraction: split.editor_fraction,
                editor_first: split.editor_first,
            })
    };
    let last_split = ViewMode::from(tab.last_split);
    let offset = tab.preview_top.offset;
    ViewState {
        mode: tab.mode.into(),
        last_split: if last_split.is_split() {
            last_split
        } else {
            ViewMode::SplitVertical
        },
        vertical: layout(tab.vertical, SplitLayout::VERTICAL),
        horizontal: layout(tab.horizontal, SplitLayout::HORIZONTAL),
        preview_top: ListOffset {
            item_ix: tab.preview_top.item,
            offset_in_item: px(if offset.is_finite() { offset } else { 0. }),
        },
        editor: tab.editor.map(|editor| EditorView {
            selection: (editor.selection_start, editor.selection_end),
            scroll_y: if editor.scroll_y.is_finite() {
                editor.scroll_y
            } else {
                0.
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_state_round_trips() {
        let view = ViewState {
            mode: ViewMode::SplitHorizontal,
            last_split: ViewMode::SplitHorizontal,
            vertical: SplitLayout {
                editor_fraction: 0.25,
                editor_first: false,
            },
            horizontal: SplitLayout::HORIZONTAL,
            preview_top: ListOffset {
                item_ix: 7,
                offset_in_item: px(3.5),
            },
            editor: Some(EditorView {
                selection: (4, 10),
                scroll_y: -120.,
            }),
        };
        let tab = tab_session(PathBuf::from("/a.md"), &view);
        assert_eq!(view_state(&tab), view);
    }

    #[test]
    fn bad_values_take_defaults() {
        let mut tab = tab_session(
            PathBuf::from("/a.md"),
            &ViewState {
                mode: ViewMode::Read,
                last_split: ViewMode::SplitVertical,
                vertical: SplitLayout::VERTICAL,
                horizontal: SplitLayout::HORIZONTAL,
                preview_top: ListOffset::default(),
                editor: None,
            },
        );
        tab.last_split = SessionMode::Source;
        tab.vertical = Some(SessionSplit {
            editor_fraction: f32::NAN,
            editor_first: true,
        });
        tab.horizontal = None;
        let view = view_state(&tab);
        assert_eq!(view.last_split, ViewMode::SplitVertical);
        assert_eq!(view.vertical, SplitLayout::VERTICAL);
        assert_eq!(view.horizontal, SplitLayout::HORIZONTAL);
    }
}
