//! Read and parse the settings file (K-1, K-2).

use std::{fmt, io, path::Path, path::PathBuf};

use crate::{Settings, jsonc};

/// Settings from a file, with the warnings for keys that the app does not
/// know.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Loaded {
    /// The settings. Keys that the file does not have use their defaults.
    pub settings: Settings,
    /// Unknown keys. The app ignores them and shows a warning (K-2).
    pub warnings: Vec<Warning>,
}

/// A key that the app does not know (for example a spelling mistake).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The key path, with dots between groups (`editor.fontsize`).
    pub key: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown key \"{}\"", self.key)
    }
}

/// The settings file cannot be used. The app keeps the last good settings
/// (K-2).
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The file exists but cannot be read.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The settings file.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// The text is not valid settings: bad JSON or a bad value.
    #[error("line {line}, column {column}: {message}")]
    Invalid {
        /// Line of the error, from 1.
        line: usize,
        /// Column of the error in characters, from 1.
        column: usize,
        /// What is wrong, without the position.
        message: String,
    },
}

/// Error message when the top level is not a JSON object.
const NOT_AN_OBJECT: &str = "the settings must be a JSON object: { ... }";

/// Error message for a block comment with no end.
const UNCLOSED_COMMENT: &str = "the comment has no end: add */";

/// Byte order mark that some editors put at the start of a UTF-8 file.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// The first column of a line.
const FIRST_COLUMN: usize = 1;

/// Parse the text of a settings file. Text that has only white space and
/// comments gives the defaults.
pub fn parse(text: &str) -> Result<Loaded, SettingsError> {
    // Editors do not show the mark, so positions do not count it.
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let json = jsonc::to_json(text)
        .map_err(|comment| invalid_at_byte(text, comment.start, UNCLOSED_COMMENT))?;
    let Some(start) = json.find(|c: char| !c.is_ascii_whitespace()) else {
        return Ok(Loaded::default());
    };
    // A struct also accepts a JSON array (its fields in order). The settings
    // must be an object.
    if !json[start..].starts_with('{') {
        return Err(invalid_at_byte(text, start, NOT_AN_OBJECT));
    }
    let mut warnings = Vec::new();
    let mut de = serde_json::Deserializer::from_str(&json);
    let settings: Settings = serde_ignored::deserialize(&mut de, |path| {
        warnings.push(Warning {
            key: path.to_string(),
        });
    })
    .and_then(|settings| de.end().map(|()| settings))
    .map_err(|err| invalid(text, &err))?;
    Ok(Loaded { settings, warnings })
}

/// Read the settings file. `None` if it does not exist.
pub fn read(path: &Path) -> Result<Option<String>, SettingsError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SettingsError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Read and parse the settings file. A file that does not exist gives the
/// defaults.
pub fn load(path: &Path) -> Result<Loaded, SettingsError> {
    match read(path)? {
        Some(text) => parse(&text),
        None => Ok(Loaded::default()),
    }
}

/// [`SettingsError::Invalid`] at the byte index `at` of `text`.
fn invalid_at_byte(text: &str, at: usize, message: &str) -> SettingsError {
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    SettingsError::Invalid {
        line,
        column: char_column(text, line, at - line_start + 1),
        message: message.into(),
    }
}

/// Turn a `serde_json` error into [`SettingsError::Invalid`]. `serde_json`
/// counts columns in bytes; the user counts characters.
fn invalid(text: &str, err: &serde_json::Error) -> SettingsError {
    let line = err.line();
    let column = char_column(text, line, err.column());
    let full = err.to_string();
    let suffix = format!(" at line {} column {}", err.line(), err.column());
    let message = full.strip_suffix(&suffix).unwrap_or(&full).to_string();
    SettingsError::Invalid {
        line,
        column,
        message,
    }
}

/// The character column of byte column `byte_column` on line `line` (both
/// from 1). `serde_json` gives byte column 0 for an error at the end of the
/// text after a line break; the result is then the first column.
fn char_column(text: &str, line: usize, byte_column: usize) -> usize {
    let Some(source_line) = text.split('\n').nth(line.saturating_sub(1)) else {
        return byte_column;
    };
    // Round up: a byte column inside a character means that character.
    let mut end = byte_column.min(source_line.len());
    while !source_line.is_char_boundary(end) {
        end += 1;
    }
    source_line[..end].chars().count().max(FIRST_COLUMN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Appearance, BYTES_PER_MB, DEFAULT_EDITOR_FONT_SIZE, DiffLayout, ModeSwitch, NewFileMode,
        OpenFileMode, OpenOutsideWorkspace, WordCountItem,
    };

    fn invalid_at(text: &str) -> (usize, usize, String) {
        match parse(text) {
            Err(SettingsError::Invalid {
                line,
                column,
                message,
            }) => (line, column, message),
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(&dir.path().join("settings.json")).unwrap();
        assert_eq!(loaded, Loaded::default());
    }

    #[test]
    fn empty_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "").unwrap();
        assert_eq!(load(&path).unwrap(), Loaded::default());
        for text in ["", "  \n", "// only a comment\n", "/* x */", "{}", "{ }\n"] {
            assert_eq!(parse(text).unwrap(), Loaded::default(), "{text:?}");
        }
    }

    #[test]
    fn unreadable_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        // A folder cannot be read as a file.
        let err = load(dir.path()).unwrap_err();
        assert!(matches!(err, SettingsError::Read { .. }), "{err:?}");
    }

    #[test]
    fn some_keys_keep_other_defaults() {
        let loaded = parse(r#"{ "appearance": "dark", "editor": { "soft_wrap": false } }"#)
            .unwrap()
            .settings;
        assert_eq!(loaded.appearance, Appearance::Dark);
        assert!(!loaded.editor.soft_wrap);
        assert_eq!(loaded.editor.font_size, DEFAULT_EDITOR_FONT_SIZE);
        assert_eq!(loaded.ui, Settings::default().ui);
    }

    #[test]
    fn show_fps_is_off_by_default_and_can_be_turned_on() {
        assert!(!Settings::default().ui.show_fps);
        let loaded = parse(r#"{ "ui": { "show_fps": true } }"#).unwrap().settings;
        assert!(loaded.ui.show_fps);
        assert_eq!(loaded.ui.mode_switch, Settings::default().ui.mode_switch);
    }

    #[test]
    fn status_bar_items_load_with_no_warning() {
        let defaults = Settings::default().ui;
        assert!(defaults.show_zoom);
        assert!(defaults.show_word_count);
        assert_eq!(defaults.word_count_item, WordCountItem::Words);
        let loaded = parse(
            r#"{ "ui": { "show_zoom": false, "show_word_count": false, "word_count_item": "size" } }"#,
        )
        .unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(!loaded.settings.ui.show_zoom);
        assert!(!loaded.settings.ui.show_word_count);
        assert_eq!(loaded.settings.ui.word_count_item, WordCountItem::Size);
        assert!(parse(r#"{ "ui": { "word_count_item": "lines" } }"#).is_err());
    }

    #[test]
    fn mode_switch_values() {
        let parse_switch = |value: &str| {
            parse(&format!(r#"{{ "ui": {{ "mode_switch": {value} }} }}"#))
                .map(|loaded| loaded.settings.ui.mode_switch)
        };
        assert_eq!(Settings::default().ui.mode_switch, ModeSwitch::Icons);
        assert_eq!(
            parse_switch(r#""icons_and_labels""#).unwrap(),
            ModeSwitch::IconsAndLabels
        );
        assert_eq!(parse_switch(r#""icons""#).unwrap(), ModeSwitch::Icons);
        let err = parse_switch(r#""labels""#).unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn open_outside_workspace_values() {
        let parse_value = |value: &str| {
            parse(&format!(
                r#"{{ "files": {{ "open_outside_workspace": {value} }} }}"#
            ))
            .map(|loaded| loaded.settings.files.open_outside_workspace)
        };
        assert_eq!(
            Settings::default().files.open_outside_workspace,
            OpenOutsideWorkspace::Tab
        );
        assert_eq!(parse_value(r#""tab""#).unwrap(), OpenOutsideWorkspace::Tab);
        assert_eq!(
            parse_value(r#""parent_folder""#).unwrap(),
            OpenOutsideWorkspace::ParentFolder
        );
        let err = parse_value(r#""folder""#).unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn diff_layout_values() {
        let parse_layout = |value: &str| {
            parse(&format!(r#"{{ "diff": {{ "layout": {value} }} }}"#))
                .map(|loaded| loaded.settings.diff.layout)
        };
        assert_eq!(Settings::default().diff.layout, DiffLayout::SideBySide);
        assert_eq!(
            parse_layout(r#""side_by_side""#).unwrap(),
            DiffLayout::SideBySide
        );
        assert_eq!(parse_layout(r#""inline""#).unwrap(), DiffLayout::Inline);
        let err = parse_layout(r#""columns""#).unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn git_path_values() {
        let parse_path = |value: &str| {
            parse(&format!(r#"{{ "git": {{ "path": {value} }} }}"#))
                .map(|loaded| loaded.settings.git.path)
        };
        assert_eq!(Settings::default().git.path, None);
        assert_eq!(parse_path("null").unwrap(), None);
        assert_eq!(
            parse_path(r#""/opt/homebrew/bin/git""#).unwrap(),
            Some(PathBuf::from("/opt/homebrew/bin/git"))
        );
        let err = parse_path("true").unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn open_file_mode_values() {
        let parse_mode = |value: &str| {
            parse(&format!(r#"{{ "view": {{ "open_file_mode": {value} }} }}"#))
                .map(|loaded| loaded.settings.view.open_file_mode)
        };
        assert_eq!(Settings::default().view.open_file_mode, OpenFileMode::Read);
        for (value, mode) in [
            (r#""read""#, OpenFileMode::Read),
            (r#""split_vertical""#, OpenFileMode::SplitVertical),
            (r#""split_horizontal""#, OpenFileMode::SplitHorizontal),
            (r#""source""#, OpenFileMode::Source),
        ] {
            assert_eq!(parse_mode(value).unwrap(), mode, "{value}");
        }
        let err = parse_mode(r#""split""#).unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn new_file_mode_values() {
        let parse_mode = |value: &str| {
            parse(&format!(r#"{{ "view": {{ "new_file_mode": {value} }} }}"#))
                .map(|loaded| loaded.settings.view.new_file_mode)
        };
        assert_eq!(
            Settings::default().view.new_file_mode,
            NewFileMode::SplitVertical
        );
        for (value, mode) in [
            (r#""split_vertical""#, NewFileMode::SplitVertical),
            (r#""split_horizontal""#, NewFileMode::SplitHorizontal),
            (r#""source""#, NewFileMode::Source),
        ] {
            assert_eq!(parse_mode(value).unwrap(), mode, "{value}");
        }
        // A new file in Read mode could not be typed in (#172).
        let err = parse_mode(r#""read""#).unwrap_err();
        assert!(
            matches!(err, SettingsError::Invalid { line: 1, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn old_default_mode_key_is_unknown() {
        // Renamed to `open_file_mode` in #172, with no alias.
        let loaded = parse(r#"{ "view": { "default_mode": "source" } }"#).unwrap();
        assert_eq!(loaded.settings.view.open_file_mode, OpenFileMode::Read);
        let keys: Vec<_> = loaded.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["view.default_mode"]);
    }

    #[test]
    fn large_file_limits() {
        let defaults = Settings::default().large_files;
        assert_eq!(
            (defaults.preview_on_save_mb, defaults.plain_source_mb),
            (5, 10)
        );
        let limits =
            parse(r#"{ "large_files": { "preview_on_save_mb": 1, "plain_source_mb": 100 } }"#)
                .unwrap()
                .settings
                .large_files;
        assert_eq!(
            (limits.preview_on_save_mb, limits.plain_source_mb),
            (1, 100)
        );
        // A file of exactly the limit keeps all features.
        assert!(!limits.preview_on_save(BYTES_PER_MB));
        assert!(limits.preview_on_save(BYTES_PER_MB + 1));
        assert!(!limits.plain_source(100 * BYTES_PER_MB));
        assert!(limits.plain_source(100 * BYTES_PER_MB + 1));
    }

    #[test]
    fn markdown_highlighting_can_be_off() {
        assert!(Settings::default().editor.markdown_highlighting);
        let editor = parse(r#"{ "editor": { "markdown_highlighting": false } }"#)
            .unwrap()
            .settings
            .editor;
        assert!(!editor.markdown_highlighting);
        assert_eq!(editor.font_size, DEFAULT_EDITOR_FONT_SIZE);
    }

    #[test]
    fn comments_and_trailing_commas() {
        let text = "// header\n{\n  /* block */ \"ui\": { \"font_size\": 15, }, // end\n}\n";
        let loaded = parse(text).unwrap();
        assert_eq!(loaded.settings.ui.font_size, 15.);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn unknown_keys_give_warnings() {
        let text = r#"{
            "editor": { "fontsize": 20, "font_size": 18 },
            "colour": "red"
        }"#;
        let loaded = parse(text).unwrap();
        assert_eq!(loaded.settings.editor.font_size, 18.);
        let keys: Vec<_> = loaded.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["editor.fontsize", "colour"]);
        assert_eq!(
            loaded.warnings[0].to_string(),
            "unknown key \"editor.fontsize\""
        );
    }

    #[test]
    fn syntax_error_has_line_and_column() {
        // Line 3: the value is missing.
        let (line, column, message) = invalid_at("{\n  \"ui\": {\n    \"font_size\": ,\n  }\n}");
        assert_eq!((line, column), (3, 18));
        assert!(message.starts_with("expected value"), "{message}");
        assert!(!message.contains(" at line "), "{message}");
    }

    #[test]
    fn bad_values_have_line() {
        let cases = [
            (
                "{\n\"appearance\": \"blue\"\n}",
                2,
                "unknown variant `blue`",
            ),
            (
                "{\n\n\"editor\": {\"font_size\": \"big\"}}",
                3,
                "invalid type",
            ),
            (
                "{\"preview\":\n{\"font_size\": 500}}",
                2,
                "font size must be",
            ),
            (
                "{\"preview\": {\n\"content_width\": 1}}",
                2,
                "content width",
            ),
            (
                "{\"ui\": {\n\n\n\"font_family\": \" \"}}",
                4,
                "font family is empty",
            ),
            ("{\"editor\": {\"line_numbers\": 1}}", 1, "invalid type"),
            (
                "{\"large_files\": {\n\"plain_source_mb\": 0}}",
                2,
                "large-file limit (MB) must be from 1 to 100, not 0",
            ),
            (
                "{\"large_files\": {\"preview_on_save_mb\": 101}}",
                1,
                "large-file limit",
            ),
            (
                "{\"large_files\": {\"preview_on_save_mb\": 2.5}}",
                1,
                "invalid type",
            ),
            (
                "{\"editor\": {\"markdown_highlighting\": \"no\"}}",
                1,
                "invalid type",
            ),
            ("// x\n\n  []", 3, "must be a JSON object"),
            ("\"dark\"", 1, "must be a JSON object"),
            ("{}\n{}", 2, "trailing characters"),
        ];
        for (text, want_line, want_message) in cases {
            let (line, _, message) = invalid_at(text);
            assert_eq!(line, want_line, "{text:?}: {message}");
            assert!(message.contains(want_message), "{text:?}: {message}");
        }
    }

    #[test]
    fn column_counts_characters() {
        // "é" is two bytes; the error column counts it as one character. The
        // `1` (a `:` is missing before it) is character 33, byte 34.
        let (line, column, _) = invalid_at("{\"ui\": {\"font_family\": \"é\", \"x\" 1}}");
        assert_eq!(line, 1);
        assert_eq!(column, 33);
        let (_, column, _) = invalid_at("  é[]");
        assert_eq!(column, 3);
    }

    #[test]
    fn open_block_comment_has_its_position() {
        for text in ["/*\n{}", "{}\n/* open"] {
            let (_, column, message) = invalid_at(text);
            assert_eq!((column, message.as_str()), (1, UNCLOSED_COMMENT));
        }
        let (line, column, _) = invalid_at("{\n  \"é\": 1, /* open\n}");
        assert_eq!((line, column), (2, 11));
    }

    #[test]
    fn byte_order_mark_is_ignored() {
        assert_eq!(parse("\u{feff}{}").unwrap(), Loaded::default());
        let (line, column, _) = invalid_at("\u{feff}[]");
        assert_eq!((line, column), (1, 1));
    }

    #[test]
    fn error_at_end_of_text_has_a_column() {
        let (line, column, _) = invalid_at("{\n");
        assert_eq!((line, column), (2, 1));
    }

    #[test]
    fn error_display_has_position() {
        let err = parse("{\n:}").unwrap_err();
        assert!(err.to_string().starts_with("line 2, column 1: "), "{err}");
    }
}
