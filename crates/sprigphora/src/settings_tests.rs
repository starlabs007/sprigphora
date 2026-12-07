//! gpui tests for settings (M0-09): ⌘, opens the file, a changed file
//! applies when a window becomes active, a bad file keeps the last good
//! values and shows the error (K-1, K-2).

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{AnyWindowHandle, Entity, component::Theme, px};
use sprig_ui::{
    SettingsStore, WorkspaceView,
    actions::ShowDefaultSettings,
    settings::{GPUI_SYSTEM_FONT, SettingsProblem},
};
use tempfile::TempDir;

use crate::app::{AppPaths, FileOpener, init_with, open_workspace_window};

pub(crate) struct Setup {
    dir: TempDir,
    pub(crate) handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    opened: Rc<RefCell<Vec<PathBuf>>>,
}

impl Setup {
    fn settings_path(&self) -> PathBuf {
        self.dir.path().join("support/settings.json")
    }

    fn default_settings_path(&self) -> PathBuf {
        self.dir.path().join("cache/default-settings.json")
    }

    pub(crate) fn write_settings(&self, text: &str) {
        std::fs::write(self.settings_path(), text).unwrap();
    }

    /// The user goes to another app and comes back to the window.
    pub(crate) fn reactivate(&self, cx: &mut TestAppContext) {
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.deactivate_window();
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
    }

    /// The rem size of the window: the gpui-component root sets it from the
    /// UI font size when it draws.
    fn rem_size(&self, cx: &mut TestAppContext) -> f32 {
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            f32::from(window.rem_size())
        })
    }

    fn status(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).settings_status(cx))
    }

    fn status_is_drawn(&self, cx: &mut TestAppContext) -> bool {
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.debug_bounds("settings-status").is_some()
    }
}

/// Start the app with a settings file in a temporary folder. `settings`:
/// the file text, or `None` for no file.
pub(crate) fn start(settings: Option<&str>, cx: &mut TestAppContext) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths {
        settings: Some(dir.path().join("support/settings.json")),
        default_settings: Some(dir.path().join("cache/default-settings.json")),
        session: None,
    };
    if let Some(text) = settings {
        let path = paths.settings.as_ref().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    cx.update(|cx| init_with(paths, cx));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let record = opened.clone();
    cx.update(|cx| {
        cx.set_global(FileOpener(Rc::new(move |path: &Path, _| {
            record.borrow_mut().push(path.to_path_buf());
        })));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    cx.run_until_parked();
    Setup {
        dir,
        handle,
        view,
        opened,
    }
}

fn ui_font_size(cx: &TestAppContext) -> f32 {
    cx.read(|cx| f32::from(Theme::global(cx).font_size))
}

#[gpui::test]
fn no_file_gives_defaults(cx: &mut TestAppContext) {
    let setup = start(None, cx);
    let defaults = sprig_settings::Settings::default();
    assert_eq!(
        cx.read(|cx| SettingsStore::global(cx).settings().clone()),
        defaults
    );
    assert_eq!(ui_font_size(cx), defaults.ui.font_size);
    assert_eq!(
        cx.read(|cx| Theme::global(cx).font_family.clone()),
        GPUI_SYSTEM_FONT
    );
    assert_eq!(
        cx.read(|cx| Theme::global(cx).mono_font_family.clone()),
        defaults.editor.font_family.as_str()
    );
    assert_eq!(setup.status(cx), None);
    // The app does not make the file by itself (F-11).
    assert!(!setup.settings_path().exists());
}

#[gpui::test]
fn cmd_comma_creates_and_opens_settings(cx: &mut TestAppContext) {
    let setup = start(None, cx);
    cx.simulate_keystrokes(setup.handle, "cmd-,");
    cx.run_until_parked();
    let path = setup.settings_path();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        sprig_settings::NEW_FILE_TEXT
    );
    assert_eq!(*setup.opened.borrow(), std::slice::from_ref(&path));

    // An existing file does not change.
    let text = "{ \"appearance\": \"dark\" }";
    setup.write_settings(text);
    cx.simulate_keystrokes(setup.handle, "cmd-,");
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert_eq!(setup.opened.borrow().len(), 2);
}

#[gpui::test]
fn changed_file_applies_on_activation(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15 } }"#), cx);
    assert_eq!(ui_font_size(cx), 15.);
    assert_eq!(setup.rem_size(cx), 15.);

    setup.write_settings(
        "// comment\n{ \"ui\": { \"font_size\": 18, \"font_family\": \"Helvetica\" },\n \
         \"editor\": { \"font_size\": 20 }, }",
    );
    // Nothing changes until the window becomes active again.
    assert_eq!(ui_font_size(cx), 15.);
    setup.reactivate(cx);
    assert_eq!(ui_font_size(cx), 18.);
    assert_eq!(setup.rem_size(cx), 18.);
    cx.read(|cx| {
        let theme = Theme::global(cx);
        assert_eq!(theme.font_family, "Helvetica");
        assert_eq!(theme.mono_font_size, px(20.));
    });
    assert_eq!(setup.status(cx), None);
}

#[gpui::test]
fn bad_file_keeps_last_good_values_and_shows_error(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15 } }"#), cx);
    assert!(!setup.status_is_drawn(cx));

    setup.write_settings("{\n  \"ui\": {\n    \"font_size\": \"big\"\n  }\n}");
    setup.reactivate(cx);
    assert_eq!(ui_font_size(cx), 15.);
    assert_eq!(setup.rem_size(cx), 15.);
    let status = setup.status(cx).expect("the error shows");
    assert!(status.contains("line 3, column"), "{status}");
    assert!(matches!(
        cx.read(|cx| SettingsStore::global(cx).problem()),
        Some(SettingsProblem::Error(_))
    ));
    assert!(setup.status_is_drawn(cx));

    // Fix the file: the new values apply and the error goes away.
    setup.write_settings(r#"{ "ui": { "font_size": 17 } }"#);
    setup.reactivate(cx);
    assert_eq!(ui_font_size(cx), 17.);
    assert_eq!(setup.status(cx), None);
    assert!(!setup.status_is_drawn(cx));
}

#[gpui::test]
fn bad_file_at_start_uses_defaults_and_shows_error(cx: &mut TestAppContext) {
    let setup = start(Some("{ \"ui\": { \"font_size\": 15 "), cx);
    assert_eq!(
        ui_font_size(cx),
        sprig_settings::Settings::default().ui.font_size
    );
    let status = setup.status(cx).expect("the error shows");
    assert!(status.contains("line 1, column"), "{status}");
}

#[gpui::test]
fn unknown_key_shows_warning(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15, "fontsize": 9 } }"#), cx);
    assert_eq!(ui_font_size(cx), 15.);
    assert!(matches!(
        cx.read(|cx| SettingsStore::global(cx).problem()),
        Some(SettingsProblem::Warnings(_))
    ));
    let status = setup.status(cx).unwrap();
    assert!(status.contains("ui.fontsize"), "{status}");
}

#[gpui::test]
fn default_settings_open_read_only(cx: &mut TestAppContext) {
    let setup = start(None, cx);
    let path = setup.default_settings_path();
    // Twice: the second time replaces the read-only file.
    for _ in 0..2 {
        cx.dispatch_action(setup.handle, ShowDefaultSettings);
        cx.run_until_parked();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        sprig_settings::default_settings_text()
    );
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(*setup.opened.borrow(), [path.clone(), path]);
    // The user settings file is not made.
    assert!(!setup.settings_path().exists());
}
