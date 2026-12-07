//! Settings model for Sprigphora.
//!
//! Holds the settings model, the JSON load and the validation (TDD §12.2).
//! This crate has no gpui dependency (TDD §2, rule 4).
//!
//! The settings file is JSON with `//` and `/* */` comments and trailing
//! commas. Groups of keys are nested objects with `snake_case` names:
//!
//! ```
//! let text = r#"{
//!     // Bigger text in the editor.
//!     "editor": { "font_size": 16, },
//! }"#;
//! let loaded = sprig_settings::parse(text).unwrap();
//! assert_eq!(loaded.settings.editor.font_size, 16.);
//! assert!(loaded.warnings.is_empty());
//! ```
//!
//! The app never writes `settings.json` by itself (F-11). The only write is
//! when the user opens the settings and the file does not exist: then the
//! app makes it with [`NEW_FILE_TEXT`].

#![forbid(unsafe_code)]

mod defaults_text;
mod jsonc;
mod load;
mod model;

pub use defaults_text::{NEW_FILE_TEXT, default_settings_text};
pub use load::{Loaded, SettingsError, Warning, load, parse, read};
pub use model::*;

use std::path::PathBuf;

/// Folder of the app files below the home folder (TDD §12.2, §12.3).
pub const APP_SUPPORT_DIR: &str = "Library/Application Support/Sprigphora";

/// File name of the user settings, in [`APP_SUPPORT_DIR`].
pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// File name of the session state (F-9, TDD §12.3), in [`APP_SUPPORT_DIR`].
pub const SESSION_FILE_NAME: &str = "session.json";

/// Folder for files that the app can make again at any time.
pub const CACHE_DIR: &str = "Library/Caches/Sprigphora";

/// File name of the read-only copy of the default settings, in
/// [`CACHE_DIR`]. The "Default Settings" command writes it and opens it.
pub const DEFAULT_SETTINGS_FILE_NAME: &str = "default-settings.json";

/// The path of the user settings file:
/// `~/Library/Application Support/Sprigphora/settings.json`. `None` if
/// `HOME` is not set.
pub fn settings_path() -> Option<PathBuf> {
    home().map(|home| home.join(APP_SUPPORT_DIR).join(SETTINGS_FILE_NAME))
}

/// The path of the session file:
/// `~/Library/Application Support/Sprigphora/session.json`. `None` if `HOME`
/// is not set.
pub fn session_path() -> Option<PathBuf> {
    home().map(|home| home.join(APP_SUPPORT_DIR).join(SESSION_FILE_NAME))
}

/// The path of the read-only default settings file:
/// `~/Library/Caches/Sprigphora/default-settings.json`. `None` if `HOME` is
/// not set.
pub fn default_settings_path() -> Option<PathBuf> {
    home().map(|home| home.join(CACHE_DIR).join(DEFAULT_SETTINGS_FILE_NAME))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}
