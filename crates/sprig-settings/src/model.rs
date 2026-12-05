//! The typed settings and their defaults.
//!
//! All default values are here, and only here. Themes (TDD §12.1) and the
//! views read fonts and sizes from [`Settings`]; themes do not hold fonts.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

/// Font family value that means "the macOS system font" (San Francisco).
/// The UI crate maps it to the name that the text system knows.
pub const SYSTEM_FONT: &str = "system";

/// Default appearance (A-2): follow macOS.
pub const DEFAULT_APPEARANCE: Appearance = Appearance::System;

/// Default look of the title bar mode switch: icons only, the mode name
/// in the tooltip (owner decision on #63).
pub const DEFAULT_MODE_SWITCH: ModeSwitch = ModeSwitch::Icons;

/// Default UI font: the system font.
pub const DEFAULT_UI_FONT_FAMILY: &str = SYSTEM_FONT;
/// Default UI font size in points: the macOS default for app text.
pub const DEFAULT_UI_FONT_SIZE: f32 = 13.;

/// Default editor font.
pub const DEFAULT_EDITOR_FONT_FAMILY: &str = "SF Mono";
/// Default editor font size in points.
pub const DEFAULT_EDITOR_FONT_SIZE: f32 = 14.;
/// Default: long lines wrap in the editor.
pub const DEFAULT_SOFT_WRAP: bool = true;
/// Default: the editor shows line numbers.
pub const DEFAULT_LINE_NUMBERS: bool = true;
/// Default: in a split mode, the editor and the preview scroll together
/// (E-3).
pub const DEFAULT_SCROLL_SYNC: bool = true;

/// Default preview font: the system font.
pub const DEFAULT_PREVIEW_FONT_FAMILY: &str = SYSTEM_FONT;
/// Default preview font size in points.
pub const DEFAULT_PREVIEW_FONT_SIZE: f32 = 16.;
/// Default largest width of the preview content in points: the largest
/// value, so by default the content fills the pane (owner decision on #26).
/// A smaller value makes a centered column of text.
pub const DEFAULT_PREVIEW_CONTENT_WIDTH: f32 = MAX_CONTENT_WIDTH;

/// Smallest preview content width in points: near the smallest pane width.
pub const MIN_CONTENT_WIDTH: f32 = 200.;
/// Largest preview content width in points: wider than any screen.
pub const MAX_CONTENT_WIDTH: f32 = 10_000.;

/// Font sizes that the settings accept, in points. Smaller text cannot be
/// read; larger text does not fit a line of the smallest pane.
pub const FONT_SIZE_RANGE: RangeInclusive<f32> = 6.0..=72.0;

/// Preview content widths that the settings accept, in points.
pub const CONTENT_WIDTH_RANGE: RangeInclusive<f32> = MIN_CONTENT_WIDTH..=MAX_CONTENT_WIDTH;

/// All user settings (K-1). Every field has a default, so an empty file or
/// a file with some keys gives a full `Settings`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Light, dark, or follow macOS (A-2).
    pub appearance: Appearance,
    /// Font of the app UI: sidebar, bars, menus in the window (A-9).
    pub ui: UiSettings,
    /// The source editor (A-9).
    pub editor: EditorSettings,
    /// The rendered preview (A-9).
    pub preview: PreviewSettings,
}

/// Appearance of the app (A-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Follow the macOS appearance.
    System,
}

impl Default for Appearance {
    fn default() -> Self {
        DEFAULT_APPEARANCE
    }
}

/// How the title bar mode switch (Read, Split, Source) shows its buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSwitch {
    /// An icon only; the mode name is in the tooltip.
    Icons,
    /// An icon and the mode name.
    IconsAndLabels,
}

impl Default for ModeSwitch {
    fn default() -> Self {
        DEFAULT_MODE_SWITCH
    }
}

/// Settings of the app UI: font and title bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// How the title bar mode switch shows its buttons.
    pub mode_switch: ModeSwitch,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_UI_FONT_FAMILY.into(),
            font_size: DEFAULT_UI_FONT_SIZE,
            mode_switch: DEFAULT_MODE_SWITCH,
        }
    }
}

/// Source editor settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// Wrap long lines at the pane edge.
    pub soft_wrap: bool,
    /// Show line numbers in the gutter.
    pub line_numbers: bool,
    /// In a split mode, scroll the preview with the editor and the editor
    /// with the preview (E-3).
    pub scroll_sync: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_EDITOR_FONT_FAMILY.into(),
            font_size: DEFAULT_EDITOR_FONT_SIZE,
            soft_wrap: DEFAULT_SOFT_WRAP,
            line_numbers: DEFAULT_LINE_NUMBERS,
            scroll_sync: DEFAULT_SCROLL_SYNC,
        }
    }
}

/// Preview settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// Largest width of the content in points; the content is centered.
    #[serde(deserialize_with = "content_width")]
    pub content_width: f32,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_PREVIEW_FONT_FAMILY.into(),
            font_size: DEFAULT_PREVIEW_FONT_SIZE,
            content_width: DEFAULT_PREVIEW_CONTENT_WIDTH,
        }
    }
}

// The checks below run inside the JSON parser, so an error gets the line and
// column of the bad value (K-2).

fn font_family<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let family = String::deserialize(de)?;
    if family.trim().is_empty() {
        return Err(D::Error::custom(format!(
            "the font family is empty; use \"{SYSTEM_FONT}\" for the system font"
        )));
    }
    Ok(family)
}

fn font_size<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    in_range(de, FONT_SIZE_RANGE, "font size")
}

fn content_width<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    in_range(de, CONTENT_WIDTH_RANGE, "content width")
}

fn in_range<'de, D: Deserializer<'de>>(
    de: D,
    range: RangeInclusive<f32>,
    what: &str,
) -> Result<f32, D::Error> {
    let value = f32::deserialize(de)?;
    if !range.contains(&value) {
        return Err(D::Error::custom(format!(
            "the {what} must be from {} to {}, not {value}",
            range.start(),
            range.end()
        )));
    }
    Ok(value)
}
