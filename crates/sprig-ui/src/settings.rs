//! The live settings of the app (K-1, K-2, TDD §12.2).
//!
//! [`SettingsStore`] is a gpui global. It holds the last good [`Settings`]
//! and the problem with the file, if there is one. The app loads it before
//! the first window (TDD §11.2). In M0 the user edits `settings.json` in
//! another app; the store reads the file again when a Sprigphora window
//! becomes active. From M1, ⌘, opens the file in a tab and a save applies it.
//!
//! The store never writes `settings.json` (F-11).

use std::path::{Path, PathBuf};

use gpui::{App, AppContext as _, Global, SharedString, Task};
use gpui_component::Theme;
use sprig_settings::{SYSTEM_FONT, Settings, SettingsError, Warning};

use crate::strings;

/// Name of the macOS system font in the gpui text system.
pub const GPUI_SYSTEM_FONT: &str = ".SystemUIFont";

/// The gpui font family for a font family setting ([`SYSTEM_FONT`] is the
/// system font).
pub fn font_family(setting: &str) -> SharedString {
    if setting == SYSTEM_FONT {
        GPUI_SYSTEM_FONT.into()
    } else {
        SharedString::from(setting.to_owned())
    }
}

/// What is wrong with the settings file. The status bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsProblem {
    /// The file cannot be used; the app keeps the last good settings (K-2).
    Error(String),
    /// The file is used, but it has keys that the app does not know.
    Warnings(Vec<String>),
}

impl SettingsProblem {
    /// The text for the status bar.
    pub fn message(&self) -> String {
        match self {
            SettingsProblem::Error(error) => strings::settings_error(error),
            SettingsProblem::Warnings(warnings) => strings::settings_warnings(warnings),
        }
    }
}

/// The settings file text as the store last read it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FileText {
    /// Not read yet.
    Unknown,
    /// The file does not exist.
    Missing,
    /// The file text.
    Text(String),
    /// The file cannot be read (the error text).
    Unreadable(String),
}

/// The live settings: a gpui global.
pub struct SettingsStore {
    path: Option<PathBuf>,
    settings: Settings,
    file: FileText,
    problem: Option<SettingsProblem>,
}

impl Global for SettingsStore {}

impl SettingsStore {
    /// Read the settings file at `path` now, on this thread (a small file,
    /// TDD §11.2), and apply it. With no path (no home folder) the app uses
    /// the defaults.
    pub fn init(path: Option<PathBuf>, cx: &mut App) {
        let read = path.as_deref().map(sprig_settings::read);
        cx.set_global(SettingsStore {
            path,
            settings: Settings::default(),
            file: FileText::Unknown,
            problem: None,
        });
        apply_to_theme(&Settings::default(), cx);
        if let Some(read) = read {
            Self::update(read, cx);
        }
    }

    /// The store.
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// The last good settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The path of `settings.json`, if there is a home folder.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The problem with the settings file, if there is one.
    pub fn problem(&self) -> Option<&SettingsProblem> {
        self.problem.as_ref()
    }

    /// Read the file again on the background executor. If its text
    /// changed, parse it: apply good settings, or keep the last good ones
    /// and show the error (K-2).
    pub fn reload(cx: &mut App) -> Task<()> {
        let Some(path) = cx.try_global::<Self>().and_then(|s| s.path.clone()) else {
            return Task::ready(());
        };
        let read = cx.background_spawn(async move { sprig_settings::read(&path) });
        cx.spawn(async move |cx| {
            let read = read.await;
            cx.update(|cx| Self::update(read, cx));
        })
    }

    fn update(read: Result<Option<String>, SettingsError>, cx: &mut App) {
        let file = match &read {
            Ok(Some(text)) => FileText::Text(text.clone()),
            Ok(None) => FileText::Missing,
            Err(err) => FileText::Unreadable(err.to_string()),
        };
        if file == Self::global(cx).file {
            return;
        }
        let parsed = match read {
            Ok(Some(text)) => sprig_settings::parse(&text),
            Ok(None) => Ok(Default::default()),
            Err(err) => Err(err),
        };
        let store = cx.global_mut::<Self>();
        store.file = file;
        match parsed {
            Ok(loaded) => {
                for warning in &loaded.warnings {
                    tracing::warn!("settings: {warning}");
                }
                store.problem = (!loaded.warnings.is_empty()).then(|| {
                    SettingsProblem::Warnings(
                        loaded.warnings.iter().map(Warning::to_string).collect(),
                    )
                });
                let changed = store.settings != loaded.settings;
                store.settings = loaded.settings;
                if changed {
                    let settings = store.settings.clone();
                    apply_to_theme(&settings, cx);
                }
            }
            Err(err) => {
                tracing::warn!("settings: {err}");
                store.problem = Some(SettingsProblem::Error(err.to_string()));
            }
        }
        // The status bar shows the problem; fonts may have changed.
        cx.refresh_windows();
    }
}

/// Put the UI and editor fonts in the gpui-component theme. The theme sets
/// the window font and the rem size from them. The editor uses the mono
/// font of the theme. The preview reads its settings from the store.
///
/// A theme change (M0-10) must call this again: themes do not hold fonts.
pub fn apply_to_theme(settings: &Settings, cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.font_family = font_family(&settings.ui.font_family);
    theme.font_size = gpui::px(settings.ui.font_size);
    theme.mono_font_family = font_family(&settings.editor.font_family);
    theme.mono_font_size = gpui::px(settings.editor.font_size);
    Theme::sync_base(cx);
}
