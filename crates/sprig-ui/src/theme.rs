//! The active theme (A-1, A-2, TDD §12.1).
//!
//! [`ThemeStore`] is a gpui global. It holds Default Light and Default Dark
//! (v1.0 has no theme picker, A-2a is v1.1) and picks one from the
//! `appearance` setting: light, dark, or the macOS appearance. It puts the
//! picked theme into the gpui-component theme global, so components and
//! views get its colors, and keeps it for the token styles (A-3a) that the
//! editor highlighter and the preview read.
//!
//! The app loads it before the first window (TDD §11.2). Each workspace
//! window tells it when the macOS appearance changes.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui::{App, FontStyle, FontWeight, Global, HighlightStyle, Hsla, Rgba, WindowAppearance};
use gpui_component::{
    ActiveTheme as _, Theme as ComponentTheme, ThemeConfig, ThemeMode, highlighter::HighlightTheme,
};
use serde_json::{Map, Value, json};
use sprig_settings::Appearance as AppearanceSetting;
use sprig_theme::{Appearance, Color, Theme, TokenStyle};

use crate::settings::{SettingsStore, apply_to_theme};

/// gpui-component reads font weights only in steps of this size (100 to
/// 900, the CSS names).
const COMPONENT_FONT_WEIGHT_STEP: u16 = 100;

/// Line thickness of a token underline or strikethrough: one point, the
/// thinnest line that is sharp on every display.
const TOKEN_LINE_THICKNESS: gpui::Pixels = gpui::px(1.);

/// A handle to the active theme, for code that has no `App` when it needs
/// the theme: the editor highlighter paints from it (TDD §7.2 step 4). The
/// store puts each new theme into it before the windows redraw.
#[derive(Clone)]
pub struct SharedTheme(Rc<RefCell<ActiveThemes>>);

/// The active theme, and its code colors in the gpui-component form.
struct ActiveThemes {
    theme: Arc<Theme>,
    code: Arc<HighlightTheme>,
}

impl SharedTheme {
    /// The active theme.
    pub fn get(&self) -> Arc<Theme> {
        self.0.borrow().theme.clone()
    }

    /// The code colors of the active theme (M-8): the same as the editor
    /// and the preview give to the gpui-component highlighter.
    pub fn code(&self) -> Arc<HighlightTheme> {
        self.0.borrow().code.clone()
    }
}

/// The active theme: a gpui global.
pub struct ThemeStore {
    light: Arc<Theme>,
    dark: Arc<Theme>,
    /// The `appearance` setting that the store last applied.
    setting: Option<AppearanceSetting>,
    /// The macOS appearance, as last seen.
    system: Appearance,
    /// The appearance of the theme in the gpui-component global, once one
    /// is applied.
    applied: Option<Appearance>,
    /// The active theme, for the editor highlighters.
    shared: SharedTheme,
}

impl Global for ThemeStore {}

impl ThemeStore {
    /// Load the built-in themes and apply the one that the settings ask
    /// for. Call it after [`SettingsStore::init`] and before the first
    /// window, so the first frame has the right colors (TDD §11.2).
    pub fn init(cx: &mut App) {
        let light = Arc::new(sprig_theme::builtin(Appearance::Light).clone());
        let dark = Arc::new(sprig_theme::builtin(Appearance::Dark).clone());
        let (light_config, dark_config) = (component_config(&light), component_config(&dark));
        ComponentTheme::update(cx, |theme| {
            if let Some(config) = light_config {
                theme.light_theme = Rc::new(config);
            }
            if let Some(config) = dark_config {
                theme.dark_theme = Rc::new(config);
            }
        });
        cx.set_global(ThemeStore {
            shared: SharedTheme(Rc::new(RefCell::new(ActiveThemes {
                theme: light.clone(),
                code: cx.theme().highlight_theme.clone(),
            }))),
            light,
            dark,
            setting: None,
            system: appearance_of(cx.window_appearance()),
            applied: None,
        });
        Self::settings_changed(cx);
    }

    /// The store.
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// The active theme.
    pub fn theme(&self) -> &Arc<Theme> {
        match self.appearance() {
            Appearance::Light => &self.light,
            Appearance::Dark => &self.dark,
        }
    }

    /// A handle that always gives the active theme.
    pub fn shared(&self) -> SharedTheme {
        self.shared.clone()
    }

    /// The appearance that the settings and macOS ask for.
    pub fn appearance(&self) -> Appearance {
        match self.setting {
            Some(AppearanceSetting::Light) => Appearance::Light,
            Some(AppearanceSetting::Dark) => Appearance::Dark,
            Some(AppearanceSetting::System) | None => self.system,
        }
    }

    /// Apply the `appearance` setting if it changed. The settings store
    /// calls this after it applies new settings.
    pub fn settings_changed(cx: &mut App) {
        let Some(store) = cx.try_global::<Self>() else {
            // Not loaded yet: `init` reads the settings.
            return;
        };
        let setting = SettingsStore::global(cx).settings().appearance;
        if store.setting == Some(setting) {
            return;
        }
        // The window frame and title bar buttons follow the app appearance
        // that macOS draws them with. Force it to the theme, or let it
        // follow macOS. While it is forced, windows do not see macOS
        // changes, so read the macOS appearance again after the force ends.
        cx.set_window_appearance(match setting {
            AppearanceSetting::Light => Some(WindowAppearance::Light),
            AppearanceSetting::Dark => Some(WindowAppearance::Dark),
            AppearanceSetting::System => None,
        });
        let system = appearance_of(cx.window_appearance());
        let store = cx.global_mut::<Self>();
        store.setting = Some(setting);
        if setting == AppearanceSetting::System {
            store.system = system;
        }
        Self::activate(cx);
    }

    /// macOS changed the appearance of a window (light or dark mode). With
    /// "follow macOS", the theme changes too.
    pub fn system_appearance_changed(appearance: WindowAppearance, cx: &mut App) {
        let store = cx.global_mut::<Self>();
        // A forced appearance (light or dark setting) also changes the
        // window appearance; that is not the macOS one.
        if store.setting != Some(AppearanceSetting::System) {
            return;
        }
        store.system = appearance_of(appearance);
        Self::activate(cx);
    }

    /// Put the active theme into the gpui-component global if it is not
    /// there yet, and redraw the windows.
    fn activate(cx: &mut App) {
        let store = Self::global(cx);
        let appearance = store.appearance();
        if store.applied == Some(appearance) {
            return;
        }
        tracing::info!(theme = %store.theme().name, "apply theme");
        let theme = store.theme().clone();
        cx.global_mut::<Self>().applied = Some(appearance);
        // Loads the theme config of the mode, then refreshes all windows.
        ComponentTheme::change(component_mode(appearance), None, cx);
        let code = cx.theme().highlight_theme.clone();
        *Self::global(cx).shared.0.borrow_mut() = ActiveThemes { theme, code };
        // Themes do not hold fonts; put the fonts of the settings back.
        apply_to_theme(cx);
        cx.refresh_windows();
    }
}

fn appearance_of(appearance: WindowAppearance) -> Appearance {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
    }
}

fn component_mode(appearance: Appearance) -> ThemeMode {
    match appearance {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    }
}

/// A gpui color.
pub fn hsla(color: Color) -> Hsla {
    let channel = |value: u8| f32::from(value) / f32::from(u8::MAX);
    Rgba {
        r: channel(color.r),
        g: channel(color.g),
        b: channel(color.b),
        a: channel(color.a),
    }
    .into()
}

/// A gpui highlight style for a token style (A-3a).
pub fn highlight_style(style: TokenStyle) -> HighlightStyle {
    HighlightStyle {
        color: style.fg.map(hsla),
        background_color: style.bg.map(hsla),
        font_weight: style.weight.map(|weight| FontWeight(f32::from(weight))),
        font_style: style.italic.map(|italic| {
            if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            }
        }),
        underline: style.underline.and_then(|on| {
            on.then(|| gpui::UnderlineStyle {
                thickness: TOKEN_LINE_THICKNESS,
                ..Default::default()
            })
        }),
        strikethrough: style.strikethrough.and_then(|on| {
            on.then(|| gpui::StrikethroughStyle {
                thickness: TOKEN_LINE_THICKNESS,
                ..Default::default()
            })
        }),
        ..Default::default()
    }
}

/// The gpui-component theme config for `theme`: its UI colors, editor
/// colors and code highlight styles. `None` (and a log entry) if
/// gpui-component does not accept it; then it keeps its own theme.
pub fn component_config(theme: &Theme) -> Option<ThemeConfig> {
    let colors = |map: &std::collections::BTreeMap<String, Color>| -> Map<String, Value> {
        map.iter()
            .map(|(key, color)| (key.clone(), Value::from(color.to_hex())))
            .collect()
    };
    let syntax: Map<String, Value> = theme
        .syntax
        .iter()
        .map(|(key, style)| (key.clone(), component_style(*style)))
        .collect();
    let mut highlight = colors(&theme.editor);
    highlight.insert("syntax".into(), syntax.into());
    let mode = match theme.appearance {
        Appearance::Light => "light",
        Appearance::Dark => "dark",
    };
    let value = json!({
        "name": theme.name,
        "mode": mode,
        "colors": colors(&theme.ui),
        "highlight": highlight,
    });
    serde_json::from_value(value)
        .inspect_err(|err| tracing::error!("theme {:?} for gpui-component: {err}", theme.name))
        .ok()
}

/// A code highlight style in the gpui-component format. It has no
/// background, underline or strikethrough.
fn component_style(style: TokenStyle) -> Value {
    let mut out = Map::new();
    if let Some(fg) = style.fg {
        out.insert("color".into(), fg.to_hex().into());
    }
    if let Some(italic) = style.italic {
        out.insert(
            "font_style".into(),
            if italic { "italic" } else { "normal" }.into(),
        );
    }
    if let Some(weight) = style.weight {
        let step = COMPONENT_FONT_WEIGHT_STEP;
        let rounded = (weight + step / 2) / step * step;
        out.insert("font_weight".into(), rounded.into());
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use gpui_component::ThemeSet;
    use sprig_theme::{EDITOR_COLOR_KEYS, MdToken, SYNTAX_KEYS, UI_COLOR_KEYS};

    use super::*;

    /// The keys of `ours` that have no value in `read` (a gpui-component
    /// value, serialized again after it read our file).
    fn not_read(read: &Value, ours: &[&str]) -> Vec<String> {
        ours.iter()
            .filter(|key| read.get(**key).is_none_or(Value::is_null))
            .map(|key| key.to_string())
            .collect()
    }

    /// gpui-component reads every key of our key lists from the built-in
    /// theme files (it ignores keys that it does not know).
    #[test]
    fn gpui_component_reads_all_our_keys() {
        for text in [
            sprig_theme::DEFAULT_LIGHT_JSON,
            sprig_theme::DEFAULT_DARK_JSON,
        ] {
            let set: ThemeSet = serde_json::from_str(text).unwrap();
            let config = &set.themes[0];
            let colors = serde_json::to_value(&config.colors).unwrap();
            assert_eq!(not_read(&colors, UI_COLOR_KEYS), Vec::<String>::new());
            let highlight = serde_json::to_value(&config.highlight).unwrap();
            // Without its `tree-sitter` feature (M0 has no editor yet),
            // gpui-component builds a stub highlight style that reads the
            // editor and status colors under other names. The editor (M1)
            // turns the feature on; from then this check runs.
            let stub = highlight.get("editor_background").is_some();
            if !stub {
                assert_eq!(
                    not_read(&highlight, EDITOR_COLOR_KEYS),
                    Vec::<String>::new()
                );
            }
            assert_eq!(
                not_read(&highlight["syntax"], SYNTAX_KEYS),
                Vec::<String>::new()
            );
        }
    }

    #[test]
    fn builtin_themes_convert_to_gpui_component() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let theme = sprig_theme::builtin(appearance);
            let config = component_config(theme).expect("config");
            assert_eq!(config.name.as_ref(), theme.name);
            assert_eq!(config.mode, component_mode(appearance));
            assert_eq!(
                config.colors.background.as_deref(),
                Some(theme.ui["background"].to_hex().as_str())
            );
            let style = config.highlight.expect("highlight");
            let keyword = style.syntax.style("keyword").expect("keyword");
            assert_eq!(keyword.color, theme.syntax["keyword"].fg.map(hsla));
        }
    }

    #[test]
    fn token_style_converts_field_by_field() {
        let theme = sprig_theme::builtin(Appearance::Light);
        let style = highlight_style(theme.markdown(MdToken::CodeInline));
        assert!(style.color.is_some() && style.background_color.is_some());
        assert_eq!(style.font_weight, None);
        let strike = highlight_style(theme.markdown(MdToken::Strikethrough));
        assert!(strike.strikethrough.is_some());
        let strong = highlight_style(theme.markdown(MdToken::Strong));
        assert_eq!(strong.font_weight, Some(FontWeight::BOLD));
    }

    #[test]
    fn colors_convert_exactly() {
        let color: Color = "#2f6fde33".parse().unwrap();
        let rgba = Rgba::from(hsla(color));
        let byte = |v: f32| (v * f32::from(u8::MAX)).round() as u8;
        assert_eq!(
            [byte(rgba.r), byte(rgba.g), byte(rgba.b), byte(rgba.a)],
            [color.r, color.g, color.b, color.a]
        );
    }
}
