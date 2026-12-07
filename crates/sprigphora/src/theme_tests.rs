//! gpui tests for themes (M0-10): the `appearance` setting picks Default
//! Light or Default Dark, and "follow macOS" follows the window appearance
//! (A-1, A-2).

use gpui::{HighlightStyle, TestAppContext, WindowAppearance};
use gpui_base::input::{HighlightStyleResolver, InputHighlighter as _};
use gpui_kit::{Hsla, Rgba, component::Theme};
use ropey::Rope;
use sprig_settings::LargeFileSettings;
use sprig_theme::{Appearance, MdToken};
use sprig_ui::{ThemeStore, highlighter::MdHighlighter, theme::hsla};

use crate::settings_tests::{Setup, start};

/// The color as bytes, so that float rounding does not matter.
fn bytes(color: Hsla) -> [u8; 4] {
    let rgba = Rgba::from(color);
    [rgba.r, rgba.g, rgba.b, rgba.a].map(|v| (v * f32::from(u8::MAX)).round() as u8)
}

/// Check that the theme of `appearance` is active: in our store and in the
/// gpui-component theme that the views draw with.
fn assert_active(appearance: Appearance, cx: &TestAppContext) {
    let expected = sprig_theme::builtin(appearance);
    cx.read(|cx| {
        let store = ThemeStore::global(cx);
        assert_eq!(store.appearance(), appearance);
        assert_eq!(store.theme().name, expected.name);
        let theme = Theme::global(cx);
        assert_eq!(theme.is_dark(), appearance == Appearance::Dark);
        for key in ["background", "foreground", "sidebar.background"] {
            let ours = expected.ui_color(key).expect(key);
            let drawn = match key {
                "background" => theme.background,
                "foreground" => theme.foreground,
                _ => theme.sidebar,
            };
            assert_eq!(bytes(drawn), bytes(hsla(ours)), "{key}");
        }
    });
}

/// macOS changes to light or dark mode (the test platform has no real
/// appearance change, so the call is the one the window observer makes).
fn macos_changes_to(appearance: WindowAppearance, setup: &Setup, cx: &mut TestAppContext) {
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    cx.run_until_parked();
    // The window still draws.
    cx.update(|cx| {
        setup
            .handle
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
    })
    .unwrap();
}

#[gpui::test]
fn default_follows_macos(cx: &mut TestAppContext) {
    // The test platform reports a light macOS appearance.
    let setup = start(None, cx);
    assert_active(Appearance::Light, cx);
    macos_changes_to(WindowAppearance::Dark, &setup, cx);
    assert_active(Appearance::Dark, cx);
    macos_changes_to(WindowAppearance::VibrantLight, &setup, cx);
    assert_active(Appearance::Light, cx);
}

#[gpui::test]
fn dark_setting_applies_before_the_first_window(cx: &mut TestAppContext) {
    let _setup = start(Some(r#"{ "appearance": "dark" }"#), cx);
    assert_active(Appearance::Dark, cx);
}

#[gpui::test]
fn changing_the_setting_changes_the_theme(cx: &mut TestAppContext) {
    let setup = start(
        Some(r#"{ "appearance": "light", "ui": { "font_size": 15 } }"#),
        cx,
    );
    assert_active(Appearance::Light, cx);
    setup.write_settings(r#"{ "appearance": "dark", "ui": { "font_size": 15 } }"#);
    setup.settings_changed(cx);
    assert_active(Appearance::Dark, cx);
    // Themes do not hold fonts: the settings font stays.
    assert_eq!(cx.read(|cx| f32::from(Theme::global(cx).font_size)), 15.);
    setup.write_settings(r#"{ "appearance": "system" }"#);
    setup.settings_changed(cx);
    assert_active(Appearance::Light, cx);
}

#[gpui::test]
fn a_forced_appearance_ignores_macos(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "appearance": "light" }"#), cx);
    macos_changes_to(WindowAppearance::Dark, &setup, cx);
    assert_active(Appearance::Light, cx);
    // Back to "follow macOS": the app reads the macOS appearance again.
    setup.write_settings(r#"{ "appearance": "system" }"#);
    setup.settings_changed(cx);
    assert_active(Appearance::Light, cx);
    macos_changes_to(WindowAppearance::Dark, &setup, cx);
    assert_active(Appearance::Dark, cx);
}

/// A code style resolver with no styles: the Markdown styles come from our
/// theme, not from it.
struct NoCodeStyles;

impl HighlightStyleResolver for NoCodeStyles {
    fn style(&self, _: &str) -> Option<HighlightStyle> {
        None
    }
}

#[gpui::test]
fn editor_colors_follow_the_theme_without_a_new_parse(cx: &mut TestAppContext) {
    // Issue #49: a theme change gives new colors without reopening the file.
    let setup = start(None, cx);
    let text = "# Title\n";
    let title = text.find("Title").unwrap();
    let mut highlighter = cx.read(|cx| {
        MdHighlighter::new(
            ThemeStore::global(cx).shared(),
            LargeFileSettings::default(),
        )
    });
    highlighter.parse_now(&Rope::from(text));
    let color = |highlighter: &MdHighlighter| {
        highlighter
            .styles(&(0..text.len()), &NoCodeStyles)
            .into_iter()
            .find(|(range, _)| range.contains(&title))
            .and_then(|(_, style)| style.color)
            .map(bytes)
    };
    let expected = |appearance| {
        sprig_theme::builtin(appearance)
            .markdown(MdToken::Heading1Text)
            .fg
            .map(|c| bytes(hsla(c)))
    };
    assert_eq!(color(&highlighter), expected(Appearance::Light));
    macos_changes_to(WindowAppearance::Dark, &setup, cx);
    assert_eq!(color(&highlighter), expected(Appearance::Dark));
    assert_ne!(expected(Appearance::Light), expected(Appearance::Dark));
}
