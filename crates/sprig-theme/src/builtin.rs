//! The built-in themes (A-1): Default Light and Default Dark. They are the
//! base themes: other themes get their missing keys from them.

use std::sync::LazyLock;

use crate::{Appearance, Theme, load::parse_complete};

/// The Default Light theme file.
pub const DEFAULT_LIGHT_JSON: &str = include_str!("../../../assets/themes/default-light.json");
/// The Default Dark theme file.
pub const DEFAULT_DARK_JSON: &str = include_str!("../../../assets/themes/default-dark.json");

static DEFAULT_LIGHT: LazyLock<Theme> = LazyLock::new(|| load(DEFAULT_LIGHT_JSON));
static DEFAULT_DARK: LazyLock<Theme> = LazyLock::new(|| load(DEFAULT_DARK_JSON));

/// The built-in theme of `appearance`.
pub fn builtin(appearance: Appearance) -> &'static Theme {
    match appearance {
        Appearance::Light => &DEFAULT_LIGHT,
        Appearance::Dark => &DEFAULT_DARK,
    }
}

/// Load a built-in theme file. The files are part of the binary and a test
/// loads them, so this cannot fail in a release.
fn load(text: &str) -> Theme {
    match parse_complete(text) {
        Ok(loaded) => loaded.themes.into_iter().next().expect("one theme"),
        Err(err) => panic!("built-in theme: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, DiffColor, GitColor, MdToken, ThemeError, parse};

    #[test]
    fn builtin_themes_load_with_no_missing_keys() {
        for (text, appearance, name) in [
            (DEFAULT_LIGHT_JSON, Appearance::Light, "Default Light"),
            (DEFAULT_DARK_JSON, Appearance::Dark, "Default Dark"),
        ] {
            let loaded = parse_complete(text).unwrap();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            assert_eq!(loaded.themes.len(), 1);
            let theme = &loaded.themes[0];
            assert_eq!(theme.appearance, appearance);
            assert_eq!(theme.name, name);
            assert_eq!(builtin(appearance), theme);
            assert_eq!(theme.markdown.len(), MdToken::ALL.len());
            assert_eq!(theme.diff.len(), DiffColor::ALL.len());
            assert_eq!(theme.git.len(), GitColor::ALL.len());
        }
    }

    #[test]
    fn light_and_dark_differ() {
        let light = builtin(Appearance::Light);
        let dark = builtin(Appearance::Dark);
        assert_ne!(light.ui_color("background"), dark.ui_color("background"));
    }

    #[test]
    fn missing_keys_come_from_the_base_theme() {
        let text = r##"{ "themes": [ {
            "name": "Partial Dark", "mode": "dark",
            "colors": { "background": "#102030" },
            "highlight": { "syntax": { "keyword": { "color": "#ff0000", "font_style": "italic" } } },
            "sprigphora": {
                "markdown": { "strong": { "color": "#00ff00", "font_weight": 800 } },
                "git": { "added": "#0000ff" }
            }
        } ] }"##;
        let loaded = parse(text).unwrap();
        assert!(loaded.warnings.is_empty());
        let theme = &loaded.themes[0];
        let base = builtin(Appearance::Dark);
        assert_eq!(theme.name, "Partial Dark");
        assert_eq!(
            theme.ui_color("background"),
            Some(Color::rgb(0x10, 0x20, 0x30))
        );
        assert_eq!(theme.ui_color("foreground"), base.ui_color("foreground"));
        assert_eq!(theme.syntax["keyword"].fg, Some(Color::rgb(0xff, 0, 0)));
        assert_eq!(theme.syntax["keyword"].italic, Some(true));
        assert_eq!(theme.syntax["string"], base.syntax["string"]);
        let strong = theme.markdown(MdToken::Strong);
        assert_eq!(strong.fg, Some(Color::rgb(0, 0xff, 0)));
        assert_eq!(strong.weight, Some(800));
        assert_eq!(
            theme.markdown(MdToken::Emphasis),
            base.markdown(MdToken::Emphasis)
        );
        assert_eq!(theme.git(GitColor::Added), Color::rgb(0, 0, 0xff));
        assert_eq!(theme.git(GitColor::Deleted), base.git(GitColor::Deleted));
        assert_eq!(theme.diff(DiffColor::Added), base.diff(DiffColor::Added));
        assert_eq!(theme.editor, base.editor);
    }

    #[test]
    fn a_light_theme_falls_back_to_default_light() {
        let loaded = parse(r#"{ "themes": [ { "name": "Empty" } ] }"#).unwrap();
        let theme = &loaded.themes[0];
        let base = builtin(Appearance::Light);
        assert_eq!(theme.appearance, Appearance::Light);
        assert_eq!((&theme.ui, &theme.markdown), (&base.ui, &base.markdown));
    }

    #[test]
    fn unknown_keys_give_warnings() {
        let text = r##"{ "themes": [ { "name": "X", "sprigphora": {
            "markdown": { "blink": { "color": "#fff" } },
            "git": { "stashed": "#fff" }
        } } ] }"##;
        let loaded = parse(text).unwrap();
        assert_eq!(
            loaded.warnings,
            [
                r#"theme "X": unknown key sprigphora.markdown.blink"#,
                r#"theme "X": unknown key sprigphora.git.stashed"#,
            ]
        );
    }

    #[test]
    fn a_base_theme_with_missing_keys_is_an_error() {
        let err = parse_complete(r#"{ "themes": [ { "name": "Bare" } ] }"#).unwrap_err();
        let ThemeError::MissingKeys { theme, keys } = err else {
            panic!("{err}");
        };
        assert_eq!(theme, "Bare");
        assert!(keys.contains(&"colors.background".to_owned()));
        assert!(keys.contains(&"sprigphora.markdown.heading.1.text".to_owned()));
        assert!(keys.contains(&"sprigphora.git.gutter.deleted".to_owned()));
    }

    #[test]
    fn bad_files_give_errors() {
        let cases = [
            ("{ nope", "line 1 column 3"),
            ("{}", "no themes"),
            (r#"{ "themes": [] }"#, "no themes"),
            (
                r#"{ "themes": [ { "mode": "light" } ] }"#,
                "missing field `name`",
            ),
            (
                r#"{ "themes": [ { "name": "X", "mode": "sepia" } ] }"#,
                "unknown variant `sepia`",
            ),
            (
                r#"{ "themes": [ { "name": "X", "colors": { "background": "white" } } ] }"#,
                r#"theme "X": colors.background: "white" is not a color"#,
            ),
            (
                r##"{ "themes": [ { "name": "X", "highlight": { "editor.background": "#12" } } ] }"##,
                r##"highlight.editor.background: "#12" is not a color"##,
            ),
            (
                r##"{ "themes": [ { "name": "X", "sprigphora": { "markdown": { "strong": { "background_color": "#xyz" } } } } ] }"##,
                "sprigphora.markdown.strong.background_color",
            ),
            (
                r#"{ "themes": [ { "name": "X", "sprigphora": { "markdown": { "strong": { "font_weight": 1000 } } } } ] }"#,
                "sprigphora.markdown.strong.font_weight: font weight 1000 is not 100 to 900",
            ),
            (
                r#"{ "themes": [ { "name": "X", "sprigphora": { "diff": { "added.background": 3 } } } ] }"#,
                "invalid type",
            ),
        ];
        for (text, expected) in cases {
            let err = parse(text).unwrap_err().to_string();
            assert!(err.contains(expected), "{text}: {err}");
        }
    }

    #[test]
    fn font_style_maps_to_italic() {
        let text = r#"{ "themes": [ { "name": "X", "sprigphora": { "markdown": {
            "emphasis": { "font_style": "oblique" },
            "strong": { "font_style": "normal" }
        } } } ] }"#;
        let theme = &parse(text).unwrap().themes[0];
        assert_eq!(theme.markdown(MdToken::Emphasis).italic, Some(true));
        assert_eq!(theme.markdown(MdToken::Strong).italic, Some(false));
    }
}
