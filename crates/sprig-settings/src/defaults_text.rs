//! Texts of settings files: the header of a new file, and the read-only
//! list of all keys with their defaults ("Default Settings").

use crate::{
    CONTENT_WIDTH_RANGE, DEFAULT_BLOCK_REMOTE_IMAGES, DEFAULT_EDITOR_FONT_FAMILY,
    DEFAULT_EDITOR_FONT_SIZE, DEFAULT_LINE_NUMBERS, DEFAULT_MARKDOWN_HIGHLIGHTING,
    DEFAULT_PLAIN_SOURCE_MB, DEFAULT_PREVIEW_CONTENT_WIDTH, DEFAULT_PREVIEW_FONT_FAMILY,
    DEFAULT_PREVIEW_FONT_SIZE, DEFAULT_PREVIEW_ON_SAVE_MB, DEFAULT_RESTORE_VIEW_STATE,
    DEFAULT_SCROLL_SYNC, DEFAULT_SHOW_FPS, DEFAULT_SHOW_WORD_COUNT, DEFAULT_SHOW_ZOOM,
    DEFAULT_SOFT_WRAP, DEFAULT_UI_FONT_FAMILY, DEFAULT_UI_FONT_SIZE, FONT_SIZE_RANGE,
    LARGE_FILE_MB_RANGE, SYSTEM_FONT, Settings,
};

/// Text of a new `settings.json`. The app writes it only when the user opens
/// the settings and the file does not exist (F-11). It gives the defaults.
pub const NEW_FILE_TEXT: &str = "\
// Sprigphora settings.
//
// Add only the keys that you want to change. Other keys use their default
// values. To see all keys, choose Sprigphora > Default Settings.
// Changes apply when you save this file.
{
}
";

/// All keys with their default values and a comment for each, as JSON with
/// comments. A test checks that this text gives exactly
/// [`Settings::default`] and has all keys.
pub fn default_settings_text() -> String {
    let defaults = Settings::default();
    let appearance = serde_json::to_string(&defaults.appearance).expect("an enum value serializes");
    let mode_switch =
        serde_json::to_string(&defaults.ui.mode_switch).expect("an enum value serializes");
    let word_count_item =
        serde_json::to_string(&defaults.ui.word_count_item).expect("an enum value serializes");
    let open_file_mode =
        serde_json::to_string(&defaults.view.open_file_mode).expect("an enum value serializes");
    let new_file_mode =
        serde_json::to_string(&defaults.view.new_file_mode).expect("an enum value serializes");
    let open_outside_workspace = serde_json::to_string(&defaults.files.open_outside_workspace)
        .expect("an enum value serializes");
    let diff_layout =
        serde_json::to_string(&defaults.diff.layout).expect("an enum value serializes");
    let font_min = FONT_SIZE_RANGE.start();
    let font_max = FONT_SIZE_RANGE.end();
    let width_min = CONTENT_WIDTH_RANGE.start();
    let width_max = CONTENT_WIDTH_RANGE.end();
    let mb_min = LARGE_FILE_MB_RANGE.start();
    let mb_max = LARGE_FILE_MB_RANGE.end();
    format!(
        r#"// Sprigphora default settings. This file is read-only.
//
// To change a value, copy its key to your settings file
// (Sprigphora > Settings, ⌘,). Keep the group: for example
//   {{ "editor": {{ "font_size": 16 }} }}
//
// Font family: the name of an installed font, or "{SYSTEM_FONT}" for the
// macOS system font (in the editor: the system monospaced font). Sizes and
// widths are in points. Font sizes: {font_min} to {font_max}.
{{
  // "light", "dark", or "system" (follow macOS).
  "appearance": {appearance},

  // The app: sidebar, title bar and status bar.
  "ui": {{
    "font_family": "{DEFAULT_UI_FONT_FAMILY}",
    "font_size": {DEFAULT_UI_FONT_SIZE},
    // The Read, Split V, Split H and Source buttons in the title bar:
    // "icons" (the mode name shows when the pointer is on a button), or
    // "icons_and_labels".
    "mode_switch": {mode_switch},
    // Show the frame rate in the status bar: frames drawn in the last
    // second and the slowest frame. For checks of smooth scrolling.
    "show_fps": {DEFAULT_SHOW_FPS},
    // Show the zoom of the window (⌘+, ⌘-) in the status bar when it is
    // not 100%. A click on it resets the zoom.
    "show_zoom": {DEFAULT_SHOW_ZOOM},
    // Show the word count / file size item in the status bar.
    "show_word_count": {DEFAULT_SHOW_WORD_COUNT},
    // What that item shows in a new window: "words" or "size". A click on
    // the item changes it in that window. A file that is not Markdown
    // always shows its size.
    "word_count_item": {word_count_item}
  }},

  // The view of a tab.
  "view": {{
    // The mode of a Markdown file that opens in a new tab: "read",
    // "split_vertical", "split_horizontal" or "source". Open tabs keep
    // their mode. Other text files always open in Source mode.
    "open_file_mode": {open_file_mode},

    // The mode of a new file (File > New, ⌘N): "split_vertical",
    // "split_horizontal" or "source".
    "new_file_mode": {new_file_mode},

    // A file that opens again (Reopen Closed Tab, ⌘⇧T, or any other way)
    // gets back the mode, split layouts, cursor and scroll that it had when
    // its tab closed; a diff tab gets back its layout. false: it opens as a
    // new tab does. Tabs restored at launch always keep their state.
    "restore_view_state": {DEFAULT_RESTORE_VIEW_STATE}
  }},

  // The source editor (Markdown and other text files).
  "editor": {{
    "font_family": "{DEFAULT_EDITOR_FONT_FAMILY}",
    "font_size": {DEFAULT_EDITOR_FONT_SIZE},
    // Wrap long lines at the edge of the pane.
    "soft_wrap": {DEFAULT_SOFT_WRAP},
    // Show line numbers next to the text.
    "line_numbers": {DEFAULT_LINE_NUMBERS},
    // In a split mode, scroll the preview with the editor, and the editor
    // with the preview. View > Scroll Sync turns it off or on in one window.
    "scroll_sync": {DEFAULT_SCROLL_SYNC},
    // Color the Markdown source. false: plain text in one color.
    "markdown_highlighting": {DEFAULT_MARKDOWN_HIGHLIGHTING}
  }},

  // The rendered preview.
  "preview": {{
    "font_family": "{DEFAULT_PREVIEW_FONT_FAMILY}",
    "font_size": {DEFAULT_PREVIEW_FONT_SIZE},
    // Largest width of the text ({width_min} to {width_max}). The default
    // fills the pane; with a smaller value, a wider pane centers the text.
    "content_width": {DEFAULT_PREVIEW_CONTENT_WIDTH},
    // true: do not load images from the internet (http, https). The
    // preview shows a placeholder, and no request goes to any server.
    "block_remote_images": {DEFAULT_BLOCK_REMOTE_IMAGES}
  }},

  // Large files: sizes in MB ({mb_min} to {mb_max}). Some features turn off
  // above them, so that typing stays fast. The status bar tells you.
  "large_files": {{
    // Above this size, a file opens in Source mode, and the preview
    // updates only when you save or choose View > Refresh Preview (⌘R).
    "preview_on_save_mb": {DEFAULT_PREVIEW_ON_SAVE_MB},
    // Above this size, the editor colors only the blocks (headings,
    // quotes, lists), not the text styles in a line.
    "plain_source_mb": {DEFAULT_PLAIN_SOURCE_MB}
  }},

  // How files open.
  "files": {{
    // A file that is not in an open workspace folder (from Finder, the
    // Dock, a drop, the command line, File > Open or Open Recent):
    // "tab" (open only the file, in the front window), or "parent_folder"
    // (open the folder of the file as a workspace, and the file in it).
    "open_outside_workspace": {open_outside_workspace}
  }},

  // Git.
  "git": {{
    // The git program, for example "/opt/homebrew/bin/git". null: the app
    // finds git (the PATH of your login shell, then Homebrew).
    "path": null
  }},

  // The diff view (from the Git panel).
  "diff": {{
    // The layout of a new diff tab: "side_by_side" (two columns) or
    // "inline" (one column with removed and added lines). The button in
    // a diff tab changes only that tab.
    "layout": {diff_layout}
  }}
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{jsonc, parse};

    #[test]
    fn new_file_gives_defaults() {
        let loaded = parse(NEW_FILE_TEXT).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn default_text_gives_defaults() {
        let loaded = parse(&default_settings_text()).unwrap();
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warnings.is_empty());
    }

    /// A key with no `serde` default would make parse fail; a key missing
    /// from the text would not. So compare the JSON trees.
    #[test]
    fn default_text_has_all_keys() {
        let text: serde_json::Value =
            serde_json::from_str(&jsonc::to_json(&default_settings_text()).unwrap()).unwrap();
        let defaults = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(numbers_as_f64(text), numbers_as_f64(defaults));
    }

    /// The text writes `13`, the serializer `13.0`: the same value.
    fn numbers_as_f64(value: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match value {
            Value::Number(n) => serde_json::json!(n.as_f64().unwrap()),
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (k, numbers_as_f64(v)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.into_iter().map(numbers_as_f64).collect()),
            other => other,
        }
    }
}
