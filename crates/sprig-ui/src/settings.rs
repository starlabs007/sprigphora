//! The live settings of the app (K-1, K-2, TDD §12.2).
//!
//! [`SettingsStore`] is a gpui global. It holds the last good [`Settings`]
//! and the problem with the file, if there is one. The app loads it before
//! the first window (TDD §11.2). ⌘, opens `settings.json` in a normal tab
//! (M1-13, #58). The store reads the file again when a tab saves it, and
//! when the file changes on disk: it watches the folder of the file, so a
//! change by another app applies also when no tab shows the file.
//!
//! The store never writes `settings.json` (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Instant,
};

use futures_channel::mpsc;
use gpui::{App, AppContext as _, Global, SharedString, Task};
use gpui_component::Theme;
use sprig_settings::{
    DEFAULT_EDITOR_FONT_FAMILY, DEFAULT_PREVIEW_FONT_FAMILY, DEFAULT_UI_FONT_FAMILY, SYSTEM_FONT,
    Settings, SettingsError, Warning,
};
use sprig_workspace::{FsEvent, Recursion, WatchHandle};

use crate::{strings, watch::FileWatcher};

/// Name of the macOS system font in the gpui text system.
pub const GPUI_SYSTEM_FONT: &str = ".SystemUIFont";

/// Name of the macOS system monospaced font (SF Mono, the font of
/// `NSFont.monospacedSystemFont`) in the macOS text system. The editor
/// gets it for [`SYSTEM_FONT`] (#173). Every Mac since macOS 10.15 has it,
/// but it is hidden: the list of installed families does not show it.
pub const GPUI_SYSTEM_MONO_FONT: &str = ".AppleSystemUIFontMonospaced";

/// Editor font when the editor font of the settings is not installed.
/// Menlo is part of every macOS install (and is the macOS default
/// monospaced font for apps).
pub const FALLBACK_MONO_FONT: &str = "Menlo";

/// The font families that the views use: the families of the settings, or a
/// fallback when a family is not installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fonts {
    /// The app UI.
    pub ui: SharedString,
    /// The source editor.
    pub editor: SharedString,
    /// The preview.
    pub preview: SharedString,
}

impl Fonts {
    /// Check each family of `settings`; use a fallback for a family that is
    /// not installed. Also returns a warning for each missing family that the
    /// user chose (a missing default family needs no warning).
    fn resolve(settings: &Settings) -> (Self, Vec<String>) {
        Self::resolve_with(settings, is_installed)
    }

    /// As [`Fonts::resolve`], with `installed` to check a gpui family.
    fn resolve_with(
        settings: &Settings,
        installed: impl Fn(&SharedString) -> bool,
    ) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        // `system`: the gpui family that `SYSTEM_FONT` gives for this view.
        let mut pick = |setting: &str, default: &str, fallback: &str, system: &'static str| {
            let family = font_family(setting, system);
            if installed(&family) {
                return family;
            }
            tracing::info!("font {setting:?} is not installed, using {fallback:?}");
            if setting != default {
                warnings.push(strings::font_not_installed(setting, fallback));
            }
            font_family(fallback, system)
        };
        let fonts = Fonts {
            ui: pick(
                &settings.ui.font_family,
                DEFAULT_UI_FONT_FAMILY,
                SYSTEM_FONT,
                GPUI_SYSTEM_FONT,
            ),
            editor: pick(
                &settings.editor.font_family,
                DEFAULT_EDITOR_FONT_FAMILY,
                FALLBACK_MONO_FONT,
                GPUI_SYSTEM_MONO_FONT,
            ),
            preview: pick(
                &settings.preview.font_family,
                DEFAULT_PREVIEW_FONT_FAMILY,
                SYSTEM_FONT,
                GPUI_SYSTEM_FONT,
            ),
        };
        (fonts, warnings)
    }
}

/// The installed font families. Listing them takes about 0.2 s on macOS,
/// so it runs on the background executor after start-up (TDD §11.2), once
/// per process (fonts installed while the app runs are rare).
static FONT_NAMES: OnceLock<Vec<String>> = OnceLock::new();

/// Whether `family` is installed. The system fonts always are. Before the
/// list is ready, and with an empty list (the gpui test platform), the
/// answer is not known: then the family is used as it is, and gpui uses its
/// own fallback font if the family is missing.
fn is_installed(family: &SharedString) -> bool {
    family == GPUI_SYSTEM_FONT
        || family == GPUI_SYSTEM_MONO_FONT
        || FONT_NAMES
            .get()
            .is_none_or(|names| names.is_empty() || names.iter().any(|name| name == family))
}

/// The gpui font family for a font family setting. [`SYSTEM_FONT`] gives
/// `system`: [`GPUI_SYSTEM_FONT`] for the UI and the preview,
/// [`GPUI_SYSTEM_MONO_FONT`] for the editor.
fn font_family(setting: &str, system: &'static str) -> SharedString {
    if setting == SYSTEM_FONT {
        system.into()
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
    fonts: Fonts,
    file: FileText,
    /// Why the file cannot be used (K-2).
    error: Option<String>,
    /// Unknown keys in the file.
    key_warnings: Vec<String>,
    /// Fonts of the settings that are not installed.
    font_warnings: Vec<String>,
    /// The watch of the folder of the file, and the task that reads the
    /// file again after a change. `None` with no watcher, or while the
    /// folder does not exist.
    watch: Option<(WatchHandle, Task<()>)>,
}

impl Global for SettingsStore {}

impl SettingsStore {
    /// Read the settings file at `path` now, on this thread (a small file,
    /// TDD §11.2), and apply it. With no path (no home folder) the app uses
    /// the defaults.
    pub fn init(path: Option<PathBuf>, cx: &mut App) {
        let read = path.as_deref().map(sprig_settings::read);
        let settings = Settings::default();
        let (fonts, font_warnings) = Fonts::resolve(&settings);
        cx.set_global(SettingsStore {
            path,
            settings,
            fonts,
            file: FileText::Unknown,
            error: None,
            key_warnings: Vec::new(),
            font_warnings,
            watch: None,
        });
        apply_to_theme(cx);
        if let Some(read) = read {
            Self::update(read, cx);
        }
        Self::list_fonts(cx);
        // The app sets the watcher after this (tests set a fake one).
        cx.observe_global::<FileWatcher>(Self::watch).detach();
        Self::watch(cx);
    }

    /// Watch the folder of the settings file (not recursive), if there is
    /// a watcher and the folder exists. A change of the file reads it
    /// again ([`Self::reload`]). Call it again after the folder is made
    /// (⌘,): it starts the watch then.
    pub fn watch(cx: &mut App) {
        let (Some(path), Some(watcher)) = (Self::global(cx).path.clone(), FileWatcher::get(cx))
        else {
            return;
        };
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return;
        };
        // The watcher reports canonical paths; only the name is compared.
        let Ok(folder) = fs::canonicalize(folder) else {
            // No folder yet: no file to watch.
            return;
        };
        let name = name.to_os_string();
        let (sender, mut receiver) = mpsc::unbounded::<Vec<FsEvent>>();
        let sink = Arc::new(move |batch| {
            // The receiver is gone only with the store: then no reload.
            let _ = sender.unbounded_send(batch);
        });
        let handle = match watcher.watch(&folder, Recursion::NonRecursive, sink) {
            Ok(handle) => handle,
            Err(err) => {
                // The settings still apply on save and at start.
                tracing::warn!(folder = %folder.display(), "cannot watch the settings: {err}");
                return;
            }
        };
        let receive = cx.spawn(async move |cx| {
            while let Ok(batch) = receiver.recv().await {
                let touched = batch.iter().any(|event| {
                    matches!(event, FsEvent::Rescan(_))
                        || event
                            .paths()
                            .any(|path| path.file_name() == Some(name.as_os_str()))
                });
                if touched {
                    cx.update(|cx| Self::reload(cx).detach());
                }
            }
        });
        cx.global_mut::<Self>().watch = Some((handle, receive));
    }

    /// Whether the store watches the settings file.
    pub fn is_watching(&self) -> bool {
        self.watch.is_some()
    }

    /// Whether `path` is the settings file.
    pub fn is_settings_file(&self, path: &Path) -> bool {
        self.path.as_deref().is_some_and(|own| {
            own == path
                || fs::canonicalize(own)
                    .ok()
                    .zip(fs::canonicalize(path).ok())
                    .is_some_and(|(a, b)| a == b)
        })
    }

    /// List the installed fonts on the background executor, then check the
    /// fonts of the settings again.
    fn list_fonts(cx: &mut App) {
        if FONT_NAMES.get().is_some() {
            return;
        }
        let text_system = cx.text_system().clone();
        let names = cx.background_spawn(async move {
            let start = Instant::now();
            let names = text_system.all_font_names();
            tracing::debug!(elapsed = ?start.elapsed(), count = names.len(), "listed fonts");
            names
        });
        cx.spawn(async move |cx| {
            let names = names.await;
            // Another app in the same process (tests) may have set it.
            let _ = FONT_NAMES.set(names);
            cx.update(Self::resolve_fonts);
        })
        .detach();
    }

    /// Check the fonts of the current settings and apply them if they
    /// changed.
    fn resolve_fonts(cx: &mut App) {
        let (fonts, font_warnings) = Fonts::resolve(&Self::global(cx).settings);
        let store = cx.global_mut::<Self>();
        let changed = store.fonts != fonts;
        store.fonts = fonts;
        store.font_warnings = font_warnings;
        if changed {
            apply_to_theme(cx);
        }
        cx.refresh_windows();
    }

    /// The store.
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// The last good settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The font families to use (installed; see [`Fonts`]).
    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    /// The path of `settings.json`, if there is a home folder.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The problem with the settings file, if there is one. An error comes
    /// before warnings.
    pub fn problem(&self) -> Option<SettingsProblem> {
        if let Some(error) = &self.error {
            return Some(SettingsProblem::Error(error.clone()));
        }
        let warnings: Vec<String> = self
            .key_warnings
            .iter()
            .chain(&self.font_warnings)
            .cloned()
            .collect();
        (!warnings.is_empty()).then_some(SettingsProblem::Warnings(warnings))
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
        match parsed {
            Ok(loaded) => {
                for warning in &loaded.warnings {
                    tracing::warn!("settings: {warning}");
                }
                let (fonts, font_warnings) = Fonts::resolve(&loaded.settings);
                let store = cx.global_mut::<Self>();
                store.file = file;
                store.error = None;
                store.key_warnings = loaded.warnings.iter().map(Warning::to_string).collect();
                store.font_warnings = font_warnings;
                let changed = store.settings != loaded.settings || store.fonts != fonts;
                store.settings = loaded.settings;
                store.fonts = fonts;
                let block_remote_images = store.settings.preview.block_remote_images;
                crate::images::set_remote_blocked(block_remote_images, cx);
                if changed {
                    apply_to_theme(cx);
                    crate::ThemeStore::settings_changed(cx);
                }
            }
            Err(err) => {
                tracing::warn!("settings: {err}");
                let store = cx.global_mut::<Self>();
                store.file = file;
                store.error = Some(err.to_string());
            }
        }
        // The status bar shows the problem; fonts may have changed.
        cx.refresh_windows();
    }
}

/// Put the UI and editor fonts of the store in the gpui-component theme.
/// The theme sets the window font and the rem size from them. The editor
/// uses the mono font of the theme. The preview reads its font from
/// [`SettingsStore::fonts`] and its other values from the settings.
///
/// [`crate::ThemeStore`] calls this again after a theme change: themes do
/// not hold fonts.
pub fn apply_to_theme(cx: &mut App) {
    let store = SettingsStore::global(cx);
    let (fonts, ui_size, editor_size) = (
        store.fonts.clone(),
        store.settings.ui.font_size,
        store.settings.editor.font_size,
    );
    let theme = Theme::global_mut(cx);
    theme.font_family = fonts.ui;
    theme.font_size = gpui::px(ui_size);
    theme.mono_font_family = fonts.editor;
    theme.mono_font_size = gpui::px(editor_size);
    Theme::sync_base(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real check needs the macOS text system; the gpui test platform
    /// has every font. So these tests give the check.
    fn resolve(settings: &Settings, missing: &[&str]) -> (Fonts, Vec<String>) {
        Fonts::resolve_with(settings, |family| !missing.contains(&family.as_ref()))
    }

    #[test]
    fn installed_fonts_are_used() {
        let (fonts, warnings) = resolve(&Settings::default(), &[]);
        assert_eq!(fonts.ui, GPUI_SYSTEM_FONT);
        // The default editor font is "system": the system monospaced font
        // (#173).
        assert_eq!(fonts.editor, GPUI_SYSTEM_MONO_FONT);
        assert_eq!(fonts.preview, GPUI_SYSTEM_FONT);
        assert!(warnings.is_empty());
    }

    #[test]
    fn system_font_is_monospaced_in_the_editor_only() {
        let mut settings = Settings::default();
        settings.ui.font_family = SYSTEM_FONT.into();
        settings.editor.font_family = SYSTEM_FONT.into();
        settings.preview.font_family = SYSTEM_FONT.into();
        let (fonts, warnings) = resolve(&settings, &[]);
        assert_eq!(fonts.ui, GPUI_SYSTEM_FONT);
        assert_eq!(fonts.editor, GPUI_SYSTEM_MONO_FONT);
        assert_eq!(fonts.preview, GPUI_SYSTEM_FONT);
        assert!(warnings.is_empty());
    }

    #[test]
    fn missing_default_editor_font_falls_back_without_warning() {
        let (fonts, warnings) = resolve(&Settings::default(), &[GPUI_SYSTEM_MONO_FONT]);
        assert_eq!(fonts.editor, FALLBACK_MONO_FONT);
        assert!(warnings.is_empty());
    }

    #[test]
    fn system_fonts_count_as_installed() {
        assert!(is_installed(&GPUI_SYSTEM_FONT.into()));
        assert!(is_installed(&GPUI_SYSTEM_MONO_FONT.into()));
    }

    #[test]
    fn missing_chosen_fonts_fall_back_with_warning() {
        let mut settings = Settings::default();
        settings.ui.font_family = "Nope Sans".into();
        settings.editor.font_family = "Nope Mono".into();
        let (fonts, warnings) = resolve(&settings, &["Nope Sans", "Nope Mono"]);
        assert_eq!(fonts.ui, GPUI_SYSTEM_FONT);
        assert_eq!(fonts.editor, FALLBACK_MONO_FONT);
        assert_eq!(
            warnings,
            [
                strings::font_not_installed("Nope Sans", SYSTEM_FONT),
                strings::font_not_installed("Nope Mono", FALLBACK_MONO_FONT),
            ]
        );
    }
}
