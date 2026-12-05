//! The theme model (TDD §12.1). No gpui types: the UI crate converts.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Color, DiffColor, GitColor, MdToken};

/// Lightest font weight that a theme can set (CSS scale).
pub const FONT_WEIGHT_MIN: u16 = 100;
/// Heaviest font weight that a theme can set (CSS scale).
pub const FONT_WEIGHT_MAX: u16 = 900;

/// Light or dark. A theme file calls it `mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// A light theme.
    #[default]
    Light,
    /// A dark theme.
    Dark,
}

/// The style of a token (A-3a). A field with no value keeps the style
/// below it (for example the editor text color).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TokenStyle {
    /// Text color.
    pub fg: Option<Color>,
    /// Background color.
    pub bg: Option<Color>,
    /// Font weight, [`FONT_WEIGHT_MIN`] to [`FONT_WEIGHT_MAX`].
    pub weight: Option<u16>,
    /// Italic.
    pub italic: Option<bool>,
    /// Underline.
    pub underline: Option<bool>,
    /// Strikethrough.
    pub strikethrough: Option<bool>,
}

/// A theme with all keys (missing keys of a file come from the base theme
/// of its appearance).
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The name, for example "Default Light".
    pub name: String,
    /// Light or dark.
    pub appearance: Appearance,
    /// gpui-component UI colors (`colors`), by gpui-component key.
    pub ui: BTreeMap<String, Color>,
    /// gpui-component editor and status colors (`highlight` apart from
    /// `syntax`), by gpui-component key.
    pub editor: BTreeMap<String, Color>,
    /// Code highlight styles (`highlight.syntax`), by capture name.
    pub syntax: BTreeMap<String, TokenStyle>,
    /// Markdown token styles. Has every [`MdToken`].
    pub(crate) markdown: BTreeMap<MdToken, TokenStyle>,
    /// Diff colors. Has every [`DiffColor`].
    pub(crate) diff: BTreeMap<DiffColor, Color>,
    /// Git colors. Has every [`GitColor`].
    pub(crate) git: BTreeMap<GitColor, Color>,
}

impl Theme {
    /// The style of a Markdown token.
    pub fn markdown(&self, token: MdToken) -> TokenStyle {
        // Every theme has every token (the loader checks it).
        self.markdown.get(&token).copied().unwrap_or_default()
    }

    /// A diff view color.
    pub fn diff(&self, color: DiffColor) -> Color {
        // Every theme has every diff color (the loader checks it).
        self.diff.get(&color).copied().unwrap_or_default()
    }

    /// A git status color.
    pub fn git(&self, color: GitColor) -> Color {
        // Every theme has every git color (the loader checks it).
        self.git.get(&color).copied().unwrap_or_default()
    }

    /// A gpui-component UI color, if the theme sets it.
    pub fn ui_color(&self, key: &str) -> Option<Color> {
        self.ui.get(key).copied()
    }
}
