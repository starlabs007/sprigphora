use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

/// The root view of a workspace window.
///
/// Empty for now. The app shell (M0-04) adds the title bar, sidebar, editor
/// area and status bar.
#[derive(Default)]
pub struct WorkspaceView;

impl WorkspaceView {
    /// Make an empty workspace view.
    pub fn new() -> Self {
        Self
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(div())
    }
}
