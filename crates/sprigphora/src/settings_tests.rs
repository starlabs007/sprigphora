//! gpui tests for settings (M0-09, M1-13 #58): ⌘, opens the file in a
//! tab, a save or a change on disk applies it, a bad file keeps the last
//! good values and shows the error (K-1, K-2), Default Settings opens in a
//! read-only tab, and `view.open_file_mode` sets the mode of new tabs
//! (`view.new_file_mode`: `split_flow_tests`).

use std::{fs, path::PathBuf, sync::Arc};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{AnyWindowHandle, Entity, component::Theme, px};
use sprig_document::ReadOnlyReason;
use sprig_test_support::FakeWatcher;
use sprig_ui::{
    DocumentView, FileWatcher, SettingsStore, ViewMode, WorkspaceView,
    actions::ShowDefaultSettings,
    file_kind::FileKind,
    settings::{GPUI_SYSTEM_FONT, GPUI_SYSTEM_MONO_FONT, SettingsProblem},
};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, live_workspaces, open_paths, open_workspace_window};

pub(crate) struct Setup {
    dir: TempDir,
    pub(crate) handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    watcher: FakeWatcher,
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

    /// The watcher reports a change of the settings file (another app
    /// wrote it).
    pub(crate) fn settings_changed(&self, cx: &mut TestAppContext) {
        let path = fs::canonicalize(self.settings_path()).unwrap();
        self.watcher.send(vec![FsEvent::Modified(path)]);
        cx.run_until_parked();
    }

    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    /// The document of the active tab.
    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open")
    }

    fn tab_count(&self, cx: &TestAppContext) -> usize {
        cx.read(|cx| self.view.read(cx).tab_documents(cx).len())
    }

    /// Put `text` in the editor of the active tab in place of all its
    /// text, as the user types it, and save with ⌘S.
    fn type_and_save(&self, text: &str, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let mut vcx = VisualTestContext::from_window(self.handle, cx);
        document.update_in(&mut vcx, |document, window, cx| document.focus(window, cx));
        self.keys("cmd-a", cx);
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        self.keys("cmd-s", cx);
    }

    fn open_file(&self, path: PathBuf, cx: &mut TestAppContext) {
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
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
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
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
        watcher,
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
        GPUI_SYSTEM_MONO_FONT
    );
    assert_eq!(setup.status(cx), None);
    // The app does not make the file by itself (F-11).
    assert!(!setup.settings_path().exists());
}

#[gpui::test]
fn cmd_comma_creates_and_opens_settings_in_a_tab(cx: &mut TestAppContext) {
    let setup = start(None, cx);
    setup.keys("cmd-,", cx);
    let path = setup.settings_path();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        sprig_settings::NEW_FILE_TEXT
    );
    let document = setup.document(cx);
    cx.read(|cx| {
        let document = document.read(cx);
        assert_eq!(
            document.path(),
            Some(fs::canonicalize(&path).unwrap().as_path())
        );
        // A JSON file: Source mode only, JSON colors (#77).
        assert_eq!(document.kind(), FileKind::Code("json"));
        assert_eq!(document.mode(), ViewMode::Source);
        assert!(!document.is_read_only());
    });
    // ⌘, made the folder: the store watches it now.
    assert!(cx.read(|cx| SettingsStore::global(cx).is_watching()));

    // An existing file does not change, and its tab is used again.
    let text = "{ \"appearance\": \"dark\" }";
    setup.write_settings(text);
    setup.keys("cmd-,", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(setup.tab_count(cx), 1);
}

/// The settings text of `files.open_outside_workspace` = `"parent_folder"`.
const PARENT_FOLDER: &str = r#"{ "files": { "open_outside_workspace": "parent_folder" } }"#;

impl Setup {
    /// Open the folder `name` in the temporary folder as the workspace of
    /// the window.
    fn open_workspace(&self, name: &str, cx: &mut TestAppContext) {
        let root = self.dir.path().join(name);
        fs::create_dir_all(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let view = self.view.clone();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.set_root(root, window, cx));
                })
                .unwrap();
        });
        self.draw(cx);
    }

    /// The windows other than the one of the setup, with their views.
    fn other_windows(&self, cx: &TestAppContext) -> Vec<Entity<WorkspaceView>> {
        cx.read(|cx| {
            live_workspaces(cx)
                .into_iter()
                .filter(|(handle, _)| *handle != self.handle)
                .map(|(_, view)| view)
                .collect()
        })
    }
}

#[gpui::test]
fn settings_open_as_tabs_with_parent_folder(cx: &mut TestAppContext) {
    // The folder of the app's own files is not a workspace (#89).
    let setup = start(Some(PARENT_FOLDER), cx);
    setup.keys("cmd-,", cx);
    cx.dispatch_action(setup.handle, ShowDefaultSettings);
    setup.draw(cx);
    assert_eq!(setup.tab_count(cx), 2);
    assert!(cx.read(|cx| setup.view.read(cx).root().is_none()));
    assert_eq!(cx.read(|cx| cx.windows().len()), 1);
}

#[gpui::test]
fn settings_do_not_open_in_a_workspace_window(cx: &mut TestAppContext) {
    // The settings are not a file of the workspace: they open in a new
    // window with no folder (#89), and the next one uses that window.
    let setup = start(None, cx);
    setup.open_workspace("work", cx);
    setup.keys("cmd-,", cx);
    cx.dispatch_action(setup.handle, ShowDefaultSettings);
    setup.draw(cx);
    assert_eq!(setup.tab_count(cx), 0);
    let others = setup.other_windows(cx);
    assert_eq!(others.len(), 1);
    cx.read(|cx| {
        let view = others[0].read(cx);
        assert!(view.root().is_none());
        assert_eq!(view.tab_documents(cx).len(), 2);
    });
}

#[gpui::test]
fn settings_open_by_path_ignore_the_setting(cx: &mut TestAppContext) {
    // ⌘O, Finder, Dock, a drop and the command line: the same rule as ⌘,
    // for all values of `files.open_outside_workspace` (#89).
    let setup = start(Some(PARENT_FOLDER), cx);
    setup.open_workspace("work", cx);
    let path = setup.settings_path();
    cx.update(|cx| open_paths(vec![path], cx));
    setup.draw(cx);
    assert_eq!(setup.tab_count(cx), 0);
    let others = setup.other_windows(cx);
    assert_eq!(others.len(), 1);
    cx.read(|cx| {
        let view = others[0].read(cx);
        assert!(view.root().is_none());
        assert_eq!(view.tab_documents(cx).len(), 1);
    });
}

#[gpui::test]
fn a_save_in_the_tab_applies_the_settings(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15 } }"#), cx);
    setup.keys("cmd-,", cx);
    setup.type_and_save(
        "// comment\n{ \"ui\": { \"font_size\": 18, \"font_family\": \"Helvetica\" },\n \
         \"editor\": { \"font_size\": 20 }, }",
        cx,
    );
    assert_eq!(ui_font_size(cx), 18.);
    assert_eq!(setup.rem_size(cx), 18.);
    cx.read(|cx| {
        let theme = Theme::global(cx);
        assert_eq!(theme.font_family, "Helvetica");
        assert_eq!(theme.mono_font_size, px(20.));
    });
    assert_eq!(setup.status(cx), None);

    // A bad value: an error with line and column; the last good values
    // stay (K-2).
    setup.type_and_save("{\n  \"ui\": {\n    \"font_size\": \"big\"\n  }\n}", cx);
    assert_eq!(ui_font_size(cx), 18.);
    let status = setup.status(cx).expect("the error shows");
    assert!(status.contains("line 3, column"), "{status}");
    assert!(setup.status_is_drawn(cx));
}

#[gpui::test]
fn a_change_on_disk_applies_through_the_watch(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15 } }"#), cx);
    assert!(cx.read(|cx| SettingsStore::global(cx).is_watching()));
    setup.write_settings(r#"{ "ui": { "font_size": 18 } }"#);
    // No tab shows the file, and nothing changes until the watch reports
    // the change.
    assert_eq!(ui_font_size(cx), 15.);
    setup.settings_changed(cx);
    assert_eq!(ui_font_size(cx), 18.);
    assert_eq!(setup.rem_size(cx), 18.);

    // A change of another file in the folder (the session) reads nothing.
    setup.write_settings(r#"{ "ui": { "font_size": 20 } }"#);
    let other = fs::canonicalize(setup.settings_path().parent().unwrap())
        .unwrap()
        .join("session.json");
    setup.watcher.send(vec![FsEvent::Modified(other)]);
    cx.run_until_parked();
    assert_eq!(ui_font_size(cx), 18.);
    // A window that becomes active reads nothing either (the M0 path is
    // gone).
    let mut vcx = VisualTestContext::from_window(setup.handle, cx);
    vcx.deactivate_window();
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    assert_eq!(ui_font_size(cx), 18.);
}

#[gpui::test]
fn bad_file_keeps_last_good_values_and_shows_error(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "ui": { "font_size": 15 } }"#), cx);
    assert!(!setup.status_is_drawn(cx));

    setup.write_settings("{\n  \"ui\": {\n    \"font_size\": \"big\"\n  }\n}");
    setup.settings_changed(cx);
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
    setup.settings_changed(cx);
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
fn default_settings_open_in_a_read_only_tab(cx: &mut TestAppContext) {
    let setup = start(None, cx);
    let path = setup.default_settings_path();
    // Twice: the second time replaces the read-only file and uses the tab
    // again.
    for _ in 0..2 {
        cx.dispatch_action(setup.handle, ShowDefaultSettings);
        setup.draw(cx);
    }
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        sprig_settings::default_settings_text()
    );
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(setup.tab_count(cx), 1);
    let document = setup.document(cx);
    cx.read(|cx| {
        let document = document.read(cx);
        assert_eq!(
            document.path(),
            Some(fs::canonicalize(&path).unwrap().as_path())
        );
        assert_eq!(
            document.document().and_then(|d| d.read_only()),
            Some(ReadOnlyReason::NoWritePermission)
        );
        assert!(document.is_read_only());
        assert_eq!(document.mode(), ViewMode::Source);
    });
    let mut vcx = VisualTestContext::from_window(setup.handle, cx);
    assert!(vcx.debug_bounds("read-only").is_some());
    // Typing changes nothing.
    setup.keys("a", cx);
    let text = cx.read(|cx| document.read(cx).document().unwrap().text().to_string());
    assert_eq!(text, sprig_settings::default_settings_text());
    // The user settings file is not made.
    assert!(!setup.settings_path().exists());
}

#[gpui::test]
fn open_file_mode_sets_the_mode_of_new_tabs_only(cx: &mut TestAppContext) {
    let setup = start(
        Some(r#"{ "view": { "open_file_mode": "split_horizontal" } }"#),
        cx,
    );
    let a = setup.dir.path().join("a.md");
    let b = setup.dir.path().join("b.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();
    setup.open_file(a, cx);
    let first = setup.document(cx);
    assert_eq!(
        cx.read(|cx| first.read(cx).mode()),
        ViewMode::SplitHorizontal
    );

    setup.write_settings(r#"{ "view": { "open_file_mode": "source" } }"#);
    setup.settings_changed(cx);
    // The open tab keeps its mode; a new tab gets the new default.
    assert_eq!(
        cx.read(|cx| first.read(cx).mode()),
        ViewMode::SplitHorizontal
    );
    setup.open_file(b, cx);
    let second = setup.document(cx);
    assert_ne!(first, second);
    assert_eq!(cx.read(|cx| second.read(cx).mode()), ViewMode::Source);
}

#[gpui::test]
fn line_numbers_follow_the_setting(cx: &mut TestAppContext) {
    let setup = start(Some(r#"{ "editor": { "line_numbers": false } }"#), cx);
    let path = setup.dir.path().join("main.rs");
    fs::write(&path, "fn main() {}\n").unwrap();
    setup.open_file(path, cx);
    let document = setup.document(cx);
    assert!(!cx.read(|cx| document.read(cx).shows_line_numbers()));

    setup.write_settings(r#"{ "editor": { "line_numbers": true } }"#);
    setup.settings_changed(cx);
    setup.draw(cx);
    assert!(cx.read(|cx| document.read(cx).shows_line_numbers()));
}

#[gpui::test]
fn restore_view_state_is_on_by_default_and_loads(cx: &mut TestAppContext) {
    assert!(sprig_settings::Settings::default().view.restore_view_state);
    let _setup = start(Some(r#"{ "view": { "restore_view_state": false } }"#), cx);
    let settings = cx.read(|cx| SettingsStore::global(cx).settings().clone());
    assert!(!settings.view.restore_view_state);
    assert!(cx.read(|cx| SettingsStore::global(cx).problem()).is_none());
}
