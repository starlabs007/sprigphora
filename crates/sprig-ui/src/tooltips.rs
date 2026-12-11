//! Text tooltips that a test can find (V1.0-05 #164, smoke 6.1 and 8.3).
//!
//! gpui keeps the shown tooltip to itself, so a test cannot ask for it. A
//! tooltip of [`text_tooltip`] has a debug selector with its text
//! ([`selector`]): once it shows, a test finds its bounds. It looks the
//! same as a gpui-component [`Tooltip`] with the text.

use gpui::{
    AnyView, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Window,
    div,
};
use gpui_component::tooltip::Tooltip;

/// The start of the debug selector of a tooltip, before its text.
const SELECTOR_PREFIX: &str = "tooltip: ";

/// The debug selector of a shown tooltip with `text`.
pub fn selector(text: &str) -> String {
    format!("{SELECTOR_PREFIX}{text}")
}

/// A tooltip builder for `.tooltip(…)`: a gpui-component tooltip with
/// `text`, that a test can find by [`selector`].
pub fn text_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| {
        let text = text.clone();
        Tooltip::element(move |_, _| {
            let text = text.clone();
            let name = text.clone();
            div()
                .debug_selector(move || selector(&name))
                .child(text)
                .into_any_element()
        })
        .build(window, cx)
    }
}
