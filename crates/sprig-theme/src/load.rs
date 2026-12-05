//! Theme file loader (A-3, TDD §12.1).
//!
//! A theme file is a gpui-component theme set: `{ "name", "themes": [...] }`.
//! Each theme has `name`, `mode`, `colors` and `highlight` (gpui-component
//! keys) and our own `"sprigphora"` object with `markdown`, `diff` and
//! `git`. gpui-component ignores the `"sprigphora"` object, so the same file
//! also loads as a gpui-component theme. Font keys (`font.family` and the
//! like) are ignored: fonts come from the settings (A-9).
//!
//! Missing keys come from the base theme of the same appearance (Default
//! Light or Default Dark). The built-in themes are the base themes, so they
//! must have every key.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    Appearance, Color, DiffColor, EDITOR_COLOR_KEYS, FONT_WEIGHT_MAX, FONT_WEIGHT_MIN, GitColor,
    MdToken, SYNTAX_KEYS, Theme, TokenStyle, UI_COLOR_KEYS, builtin,
};

/// The themes of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedThemes {
    /// The themes, in file order.
    pub themes: Vec<Theme>,
    /// Keys that the app does not know. They are ignored.
    pub warnings: Vec<String>,
}

/// Why a theme file cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// Not JSON, or a value of the wrong type. Has the line and column.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// The `themes` list is missing or empty.
    #[error("the file has no themes")]
    NoThemes,
    /// A color value is not a hex color.
    #[error("theme {theme:?}: {key}: {value:?} is not a color (use #rrggbb or #rrggbbaa)")]
    BadColor {
        /// Theme name.
        theme: String,
        /// Full key, for example `colors.background`.
        key: String,
        /// The value in the file.
        value: String,
    },
    /// A font weight is out of range.
    #[error(
        "theme {theme:?}: {key}: font weight {weight} is not {FONT_WEIGHT_MIN} to {FONT_WEIGHT_MAX}"
    )]
    BadWeight {
        /// Theme name.
        theme: String,
        /// Full key, for example `sprigphora.markdown.strong`.
        key: String,
        /// The value in the file.
        weight: u16,
    },
    /// Keys are missing and there is no base theme to fill them (only for a
    /// base theme).
    #[error("theme {theme:?}: missing keys: {}", keys.join(", "))]
    MissingKeys {
        /// Theme name.
        theme: String,
        /// Full keys, for example `sprigphora.git.added`.
        keys: Vec<String>,
    },
}

/// Load a theme file. Missing keys come from the built-in theme of the same
/// appearance (A-5 fallback).
pub fn parse(text: &str) -> Result<LoadedThemes, ThemeError> {
    parse_with(text, Some(builtin))
}

/// Load a base theme file: every key must be in the file.
pub(crate) fn parse_complete(text: &str) -> Result<LoadedThemes, ThemeError> {
    parse_with(text, None)
}

fn parse_with(
    text: &str,
    base: Option<fn(Appearance) -> &'static Theme>,
) -> Result<LoadedThemes, ThemeError> {
    let file: RawFile = serde_json::from_str(text)?;
    if file.themes.is_empty() {
        return Err(ThemeError::NoThemes);
    }
    let mut warnings = Vec::new();
    let themes = file
        .themes
        .into_iter()
        .map(|raw| {
            let base = base.map(|base| base(raw.mode));
            Builder {
                theme: raw.name.clone(),
                warnings: &mut warnings,
            }
            .build(raw, base)
        })
        .collect::<Result<_, _>>()?;
    Ok(LoadedThemes { themes, warnings })
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    themes: Vec<RawTheme>,
}

#[derive(Deserialize)]
struct RawTheme {
    name: String,
    #[serde(default)]
    mode: Appearance,
    #[serde(default)]
    colors: BTreeMap<String, String>,
    #[serde(default)]
    highlight: RawHighlight,
    #[serde(default)]
    sprigphora: RawExtension,
}

#[derive(Default, Deserialize)]
struct RawHighlight {
    #[serde(default)]
    syntax: BTreeMap<String, RawStyle>,
    /// Editor and status colors.
    #[serde(flatten)]
    colors: BTreeMap<String, String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawExtension {
    markdown: BTreeMap<String, RawStyle>,
    diff: BTreeMap<String, String>,
    git: BTreeMap<String, String>,
}

/// A token style in the file. The names are those of gpui-component (and
/// Zed) syntax styles, plus `background_color`, `underline` and
/// `strikethrough`.
#[derive(Deserialize)]
struct RawStyle {
    color: Option<String>,
    background_color: Option<String>,
    font_weight: Option<u16>,
    font_style: Option<FontStyle>,
    underline: Option<bool>,
    strikethrough: Option<bool>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FontStyle {
    Normal,
    Italic,
    Oblique,
}

/// Turns one raw theme into a [`Theme`].
struct Builder<'a> {
    theme: String,
    warnings: &'a mut Vec<String>,
}

impl Builder<'_> {
    fn build(mut self, raw: RawTheme, base: Option<&Theme>) -> Result<Theme, ThemeError> {
        let mut theme = Theme {
            name: raw.name,
            appearance: raw.mode,
            ui: self.colors("colors", raw.colors)?,
            editor: self.colors("highlight", raw.highlight.colors)?,
            syntax: self.styles("highlight.syntax", raw.highlight.syntax)?,
            markdown: self.keyed(
                "sprigphora.markdown",
                raw.sprigphora.markdown,
                MdToken::from_key,
                Self::style,
            )?,
            diff: self.keyed(
                "sprigphora.diff",
                raw.sprigphora.diff,
                DiffColor::from_key,
                Self::color,
            )?,
            git: self.keyed(
                "sprigphora.git",
                raw.sprigphora.git,
                GitColor::from_key,
                Self::color,
            )?,
        };
        if let Some(base) = base {
            fill(&mut theme.ui, &base.ui);
            fill(&mut theme.editor, &base.editor);
            fill(&mut theme.syntax, &base.syntax);
            fill(&mut theme.markdown, &base.markdown);
            fill(&mut theme.diff, &base.diff);
            fill(&mut theme.git, &base.git);
        }
        let missing = missing_keys(&theme);
        if !missing.is_empty() {
            return Err(ThemeError::MissingKeys {
                theme: self.theme,
                keys: missing,
            });
        }
        Ok(theme)
    }

    fn color(&mut self, key: &str, value: String) -> Result<Color, ThemeError> {
        value.parse().map_err(|_| ThemeError::BadColor {
            theme: self.theme.clone(),
            key: key.to_owned(),
            value,
        })
    }

    fn style(&mut self, key: &str, raw: RawStyle) -> Result<TokenStyle, ThemeError> {
        let mut color = |field: &str, value: Option<String>| {
            value
                .map(|value| self.color(&format!("{key}.{field}"), value))
                .transpose()
        };
        let fg = color("color", raw.color)?;
        let bg = color("background_color", raw.background_color)?;
        if let Some(weight) = raw.font_weight
            && !(FONT_WEIGHT_MIN..=FONT_WEIGHT_MAX).contains(&weight)
        {
            return Err(ThemeError::BadWeight {
                theme: self.theme.clone(),
                key: format!("{key}.font_weight"),
                weight,
            });
        }
        Ok(TokenStyle {
            fg,
            bg,
            weight: raw.font_weight,
            italic: raw
                .font_style
                .map(|style| !matches!(style, FontStyle::Normal)),
            underline: raw.underline,
            strikethrough: raw.strikethrough,
        })
    }

    fn colors(
        &mut self,
        group: &str,
        raw: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, Color>, ThemeError> {
        raw.into_iter()
            .map(|(key, value)| Ok((key.clone(), self.color(&format!("{group}.{key}"), value)?)))
            .collect()
    }

    fn styles(
        &mut self,
        group: &str,
        raw: BTreeMap<String, RawStyle>,
    ) -> Result<BTreeMap<String, TokenStyle>, ThemeError> {
        raw.into_iter()
            .map(|(key, value)| Ok((key.clone(), self.style(&format!("{group}.{key}"), value)?)))
            .collect()
    }

    /// Values of a group with our own keys. Unknown keys give a warning.
    fn keyed<K: Ord, R, V>(
        &mut self,
        group: &str,
        raw: BTreeMap<String, R>,
        from_key: fn(&str) -> Option<K>,
        value: fn(&mut Self, &str, R) -> Result<V, ThemeError>,
    ) -> Result<BTreeMap<K, V>, ThemeError> {
        let mut out = BTreeMap::new();
        for (key, raw) in raw {
            let full = format!("{group}.{key}");
            match from_key(&key) {
                Some(k) => {
                    out.insert(k, value(self, &full, raw)?);
                }
                None => self
                    .warnings
                    .push(format!("theme {:?}: unknown key {full}", self.theme)),
            }
        }
        Ok(out)
    }
}

/// Copy the values of `base` whose keys are not in `map`.
fn fill<K: Ord + Clone, V: Clone>(map: &mut BTreeMap<K, V>, base: &BTreeMap<K, V>) {
    for (key, value) in base {
        map.entry(key.clone()).or_insert_with(|| value.clone());
    }
}

/// The full keys that `theme` does not have.
fn missing_keys(theme: &Theme) -> Vec<String> {
    let mut missing = Vec::new();
    let mut check = |group: &str, key: &str, has: bool| {
        if !has {
            missing.push(format!("{group}.{key}"));
        }
    };
    for key in UI_COLOR_KEYS {
        check("colors", key, theme.ui.contains_key(*key));
    }
    for key in EDITOR_COLOR_KEYS {
        check("highlight", key, theme.editor.contains_key(*key));
    }
    for key in SYNTAX_KEYS {
        check("highlight.syntax", key, theme.syntax.contains_key(*key));
    }
    for token in MdToken::ALL {
        check(
            "sprigphora.markdown",
            token.key(),
            theme.markdown.contains_key(token),
        );
    }
    for color in DiffColor::ALL {
        check(
            "sprigphora.diff",
            color.key(),
            theme.diff.contains_key(color),
        );
    }
    for color in GitColor::ALL {
        check("sprigphora.git", color.key(), theme.git.contains_key(color));
    }
    missing
}
