//! All UI strings of the app, in one place, so that translation is easy
//! later (TDD §12.4, PRD §2.2).
//!
//! Put every text that the user can see here. Do not write UI text in views.

/// The app name, as the user sees it (window title, menus).
pub const APP_NAME: &str = "Sprigphora";

/// Text of the About panel, below the app name.
pub fn about_detail(version: &str) -> String {
    format!("Version {version}")
}

/// Button that closes a panel or an alert.
pub const OK: &str = "OK";

// Menu bar (macOS). AppKit fills a menu named exactly "Window" with the list
// of windows, so translate `MENU_WINDOW` with the system name of that menu.

/// File menu.
pub const MENU_FILE: &str = "File";
/// Edit menu.
pub const MENU_EDIT: &str = "Edit";
/// View menu.
pub const MENU_VIEW: &str = "View";
/// Window menu.
pub const MENU_WINDOW: &str = "Window";
/// Help menu.
pub const MENU_HELP: &str = "Help";

/// App menu: About.
pub fn menu_about() -> String {
    format!("About {APP_NAME}")
}
/// App menu: Settings.
pub const MENU_SETTINGS: &str = "Settings…";
/// App menu: Default Settings (read-only list of all keys).
pub const MENU_DEFAULT_SETTINGS: &str = "Default Settings";
/// App menu: Services submenu.
pub const MENU_SERVICES: &str = "Services";
/// App menu: Hide.
pub fn menu_hide() -> String {
    format!("Hide {APP_NAME}")
}
/// App menu: Hide Others.
pub const MENU_HIDE_OTHERS: &str = "Hide Others";
/// App menu: Show All.
pub const MENU_SHOW_ALL: &str = "Show All";
/// App menu: Quit.
pub fn menu_quit() -> String {
    format!("Quit {APP_NAME}")
}

/// File menu: Open Folder.
pub const MENU_OPEN_FOLDER: &str = "Open Folder…";
/// File menu: Close Window.
pub const MENU_CLOSE_WINDOW: &str = "Close Window";

/// Edit menu: Undo.
pub const MENU_UNDO: &str = "Undo";
/// Edit menu: Redo.
pub const MENU_REDO: &str = "Redo";
/// Edit menu: Cut.
pub const MENU_CUT: &str = "Cut";
/// Edit menu: Copy.
pub const MENU_COPY: &str = "Copy";
/// Edit menu: Paste.
pub const MENU_PASTE: &str = "Paste";
/// Edit menu: Select All.
pub const MENU_SELECT_ALL: &str = "Select All";

/// View menu: Toggle Sidebar.
pub const MENU_TOGGLE_SIDEBAR: &str = "Toggle Sidebar";
/// View menu: Cycle View Mode.
pub const MENU_CYCLE_VIEW_MODE: &str = "Cycle View Mode";
/// View menu: Swap the editor and the preview in a split (E-2c).
pub const MENU_SWAP_SPLIT_SIDES: &str = "Swap Split Sides";
/// View menu: Enter or exit full screen.
pub const MENU_TOGGLE_FULL_SCREEN: &str = "Toggle Full Screen";

/// Window menu: Minimize.
pub const MENU_MINIMIZE: &str = "Minimize";
/// Window menu: Zoom.
pub const MENU_ZOOM: &str = "Zoom";

/// Help menu: open the project page.
pub fn menu_help() -> String {
    format!("{APP_NAME} Help")
}

// Window content.

/// Folder picker: the button that selects the folder.
pub const OPEN_FOLDER_PROMPT: &str = "Open";
/// Empty window: the button that opens a folder.
pub const OPEN_FOLDER_BUTTON: &str = "Open Folder";
/// Empty window: the text above the button.
pub const NO_FOLDER_OPEN: &str = "No folder is open.";
/// Empty window: tip for drag and drop.
pub const DROP_FOLDER_TIP: &str = "Or drop a folder on this window.";

/// Sidebar panel switch: the Files panel (file tree, M0-05).
pub const PANEL_FILES: &str = "Files";

/// File tree: hint text in the empty filter field.
pub const FILTER_PLACEHOLDER: &str = "Filter files";
/// File tree: the filter looks for files now.
pub const FILTER_SEARCHING: &str = "Searching…";
/// File tree: no file name matches the filter.
pub const FILTER_NO_MATCHES: &str = "No matching files";

/// Preview: label of a GFM alert `[!NOTE]` (M-3).
pub const ALERT_NOTE: &str = "Note";
/// Preview: label of a GFM alert `[!TIP]`.
pub const ALERT_TIP: &str = "Tip";
/// Preview: label of a GFM alert `[!IMPORTANT]`.
pub const ALERT_IMPORTANT: &str = "Important";
/// Preview: label of a GFM alert `[!WARNING]`.
pub const ALERT_WARNING: &str = "Warning";
/// Preview: label of a GFM alert `[!CAUTION]`.
pub const ALERT_CAUTION: &str = "Caution";

/// Preview: title of the front matter box (M-10), with its language.
pub fn front_matter_title(language: &str) -> String {
    format!("Front matter ({language})")
}
/// Preview: front matter language `---`.
pub const FRONT_MATTER_YAML: &str = "YAML";
/// Preview: front matter language `+++`.
pub const FRONT_MATTER_TOML: &str = "TOML";

/// Preview: placeholder of an image with no alt text.
pub const IMAGE_NO_ALT: &str = "Image";
/// Preview: placeholder of a remote image (M0 does not load them, M1 does).
pub fn image_remote(alt: &str) -> String {
    format!("{alt} (remote image not loaded)")
}

/// Content area: the file has mixed or old Mac line endings (C-5).
pub const READ_ONLY_MIXED_LINE_ENDINGS: &str = "Read-only: this file has mixed line endings.";
/// Content area: the file is not UTF-8 (F-10).
pub const READ_ONLY_ENCODING: &str = "Read-only: the encoding of this file is not supported.";
/// Content area: the file cannot be read. `error` says why.
pub fn file_open_failed(error: &str) -> String {
    format!("Cannot open the file: {error}")
}

/// Status bar: view mode Read (E-1).
pub const VIEW_MODE_READ: &str = "Read";
/// Status bar: view mode vertical split (E-2).
pub const VIEW_MODE_SPLIT_VERTICAL: &str = "Split vertical";
/// Status bar: view mode horizontal split (E-2a).
pub const VIEW_MODE_SPLIT_HORIZONTAL: &str = "Split horizontal";

/// Title bar mode switch: Read mode (E-1).
pub const MODE_SWITCH_READ: &str = "Read";
/// Title bar mode switch: a split mode (E-2, E-2a).
pub const MODE_SWITCH_SPLIT: &str = "Split";

/// Status bar: the text was changed in the editor. M0 has no save (M1), so
/// the changes stay in memory only.
pub const NOT_SAVED: &str = "Edited (not saved)";

/// Status bar: cursor position (1-based line and column).
pub fn cursor_position(line: usize, column: usize) -> String {
    format!("Ln {line}, Col {column}")
}

/// Status bar: the settings file has an error (K-2). `error` has the line
/// and column. The app uses the last good settings.
pub fn settings_error(error: &str) -> String {
    format!("Settings not applied: {error}")
}

/// Status bar: the settings file has keys that the app does not know.
pub fn settings_warnings(warnings: &[String]) -> String {
    match warnings {
        [] => String::new(),
        [one] => format!("Settings: {one}"),
        [first, rest @ ..] => format!("Settings: {first} (and {} more)", rest.len()),
    }
}

/// Settings warning: a font of the settings is not installed.
pub fn font_not_installed(family: &str, fallback: &str) -> String {
    format!("font \"{family}\" is not installed, using \"{fallback}\"")
}

/// Alert title: the app cannot open a settings file.
pub const SETTINGS_OPEN_FAILED: &str = "Cannot open the settings file.";
