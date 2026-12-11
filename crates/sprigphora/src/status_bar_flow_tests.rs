//! The status bar while a new tab's file loads (issue #133): it keeps the
//! values of the last file until the new file's values are there, so it
//! changes once, with no flash. After the loading indicator delay it shows
//! "Loading…" as before (#74). No test writes to disk (F-11).
//!
//! POL-06: no view mode item; the word count / file size item and the
//! settings that hide the status bar items.

use std::{fs, sync::Arc, time::Duration};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use sprig_settings::WordCountItem;
use sprig_test_support::FakeWatcher;
use sprig_ui::{
    FileWatcher, SettingsStore, StatusValues, ViewMode, document_view::LoadingIndicatorDelay,
};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, open_folders, open_workspace_window},
    search_flow_tests::{Flow, disk_of, open_with},
    split_flow_tests::{self, disk_state},
};

/// Two Markdown files that differ in each status bar value they have.
const FILES: [(&str, &str); 2] = [
    ("first.md", "# First\nalpha beta gamma\n"),
    ("second.md", "one two\r\nthree\r\n"),
];

/// Words in the large file: over 1 MB (5 bytes each).
const LARGE_FILE_WORDS: usize = 250_000;

/// Draw one frame and run no task: a load that started stays running.
fn frame_only(flow: &Flow, cx: &mut TestAppContext) {
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
}

fn status(flow: &Flow, cx: &TestAppContext) -> StatusValues {
    cx.read(|cx| flow.view.read(cx).status_values(cx))
}

fn open_file(flow: &Flow, name: &str, cx: &mut TestAppContext) {
    let path = flow.root.join(name);
    cx.update(|cx| {
        flow.view
            .update(cx, |view, cx| view.open_file(path, None, cx))
    });
}

fn shows(flow: &Flow, selector: &'static str, cx: &TestAppContext) -> bool {
    VisualTestContext::from_window(flow.handle, cx)
        .debug_bounds(selector)
        .is_some()
}

#[gpui::test]
fn a_new_tab_keeps_the_last_values_until_its_file_loads(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    let before = disk_of(&flow.root, &FILES);
    open_file(&flow, "first.md", cx);
    flow.draw(cx);
    let first = status(&flow, cx);
    assert_eq!(first.words.as_deref(), Some("4 words"));
    assert_eq!(first.line_ending, Some(sprig_ui::strings::LINE_ENDING_LF));

    // The second file loads: the frame keeps the values of the first one.
    open_file(&flow, "second.md", cx);
    frame_only(&flow, cx);
    assert_eq!(status(&flow, cx), first);
    assert!(shows(&flow, "word-count", cx));
    assert!(!shows(&flow, "status-loading", cx));

    // The load ends: the values of the second file, at once.
    flow.draw(cx);
    let second = status(&flow, cx);
    assert_eq!(second.words.as_deref(), Some("3 words"));
    assert_eq!(
        second.line_ending,
        Some(sprig_ui::strings::LINE_ENDING_CRLF)
    );
    assert_eq!(disk_of(&flow.root, &FILES), before);
}

/// A workspace window on `files` with the settings file `settings`.
fn open_with_settings(
    settings: &str,
    files: &[(&str, &str)],
    cx: &mut TestAppContext,
) -> (TempDir, Flow) {
    let settings_dir = tempfile::tempdir().unwrap();
    let settings_path = settings_dir.path().join("settings.json");
    fs::write(&settings_path, settings).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in files {
        fs::write(root.join(name), text).unwrap();
    }
    let paths = AppPaths {
        settings: Some(settings_path),
        default_settings: None,
        session: None,
    };
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        root,
        watcher,
    };
    flow.draw(cx);
    (settings_dir, flow)
}

#[gpui::test]
fn a_new_tab_in_split_mode_keeps_the_values_until_its_file_loads(cx: &mut TestAppContext) {
    // New tabs open in Split mode: their editor is made at their first
    // frame, also while the file loads.
    let (_settings, flow) = open_with_settings(
        r#"{ "view": { "open_file_mode": "split_vertical" } }"#,
        &FILES,
        cx,
    );
    open_file(&flow, "first.md", cx);
    flow.draw(cx);
    let first = status(&flow, cx);
    assert!(first.cursor.is_some());

    // The tab of the second file has an empty editor while its file
    // loads ("Ln 1, Col 1", no word count): the status bar keeps the
    // values of the first file.
    open_file(&flow, "second.md", cx);
    frame_only(&flow, cx);
    assert_eq!(status(&flow, cx), first);
    flow.draw(cx);
    let shown = status(&flow, cx);
    assert!(shown.cursor.is_some());
    assert_eq!(shown.words.as_deref(), Some("3 words"));
}

#[gpui::test]
fn after_the_delay_the_status_bar_shows_loading(cx: &mut TestAppContext) {
    // The test executor runs a load as soon as the test moves its clock,
    // so the delay is 0 here (#74).
    let flow = open_with(&FILES, cx);
    open_file(&flow, "first.md", cx);
    flow.draw(cx);
    cx.update(|cx| cx.set_global(LoadingIndicatorDelay(Duration::ZERO)));
    open_file(&flow, "second.md", cx);
    frame_only(&flow, cx);
    let loading = status(&flow, cx);
    assert!(loading.loading);
    assert_eq!(loading.words, None);
    assert!(shows(&flow, "status-loading", cx));
}

#[gpui::test]
fn the_first_tab_shows_its_values_when_they_are_there(cx: &mut TestAppContext) {
    let flow = open_with(&FILES, cx);
    open_file(&flow, "first.md", cx);
    frame_only(&flow, cx);
    // No last values: nothing of a file yet.
    assert_eq!(status(&flow, cx).words, None);
    flow.draw(cx);
    assert_eq!(status(&flow, cx).words.as_deref(), Some("4 words"));
}

#[gpui::test]
fn no_word_count_before_the_first_parse_of_a_large_file(cx: &mut TestAppContext) {
    // Over `large_files.preview_on_save_mb` the load skips the parse (#74),
    // and the parse runs after the file shows.
    let large = "word ".repeat(LARGE_FILE_WORDS);
    let (_settings, flow) = open_with_settings(
        r#"{ "large_files": { "preview_on_save_mb": 1 } }"#,
        &[("large.md", &large)],
        cx,
    );
    open_file(&flow, "large.md", cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    // Run tasks one at a time until the file shows: its parse has not
    // run yet.
    while cx.read(|cx| document.read(cx).document().is_none()) {
        assert!(cx.executor().tick(), "the load did not end");
    }
    assert_eq!(cx.read(|cx| document.read(cx).word_count(cx)), None);
    flow.draw(cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).word_count(cx)),
        Some(LARGE_FILE_WORDS)
    );
}

#[gpui::test]
fn an_edit_before_the_first_parse_keeps_the_word_count_hidden(cx: &mut TestAppContext) {
    // A large file parses only on save or ⌘R (#74). An edit drops the
    // first parse, so no count shows until ⌘R: a count would be old text.
    let large = "word ".repeat(LARGE_FILE_WORDS);
    let (_settings, flow) = open_with_settings(
        r#"{ "large_files": { "preview_on_save_mb": 1 } }"#,
        &[("large.md", &large)],
        cx,
    );
    open_file(&flow, "large.md", cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    while cx.read(|cx| document.read(cx).document().is_none()) {
        assert!(cx.executor().tick(), "the load did not end");
    }
    // The first frame makes the editor. Edit before the parse runs.
    frame_only(&flow, cx);
    let editor = cx
        .read(|cx| document.read(cx).editor().cloned())
        .expect("the editor exists");
    VisualTestContext::from_window(flow.handle, cx).update(|window, cx| {
        editor.update(cx, |editor, cx| {
            use gpui::EntityInputHandler as _;
            editor.replace_text_in_range(Some(0..0), "more ", window, cx);
        });
    });
    flow.draw(cx);
    assert_eq!(cx.read(|cx| document.read(cx).word_count(cx)), None);
    assert_eq!(status(&flow, cx).words, None);
    flow.keys("cmd-r", cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).word_count(cx)),
        Some(LARGE_FILE_WORDS + 1)
    );
}

/// More than `document_view::LOADED_SHOW_FALLBACK` (250 ms, private): the
/// time after which a loaded file shows with no display frame.
const LOADED_SHOW_FALLBACK: Duration = Duration::from_secs(1);

/// A Markdown file with 3 words and 20 bytes.
const SMALL_TEXT: &str = "# Title\n\nalpha beta\n";

fn split_status(flow: &split_flow_tests::Flow, cx: &TestAppContext) -> StatusValues {
    cx.read(|cx| flow.view.read(cx).status_values(cx))
}

fn word_count_item(flow: &split_flow_tests::Flow, cx: &TestAppContext) -> WordCountItem {
    cx.read(|cx| flow.view.read(cx).word_count_item())
}

fn click(flow: &split_flow_tests::Flow, selector: &'static str, cx: &mut TestAppContext) {
    let bounds = flow
        .visual(cx)
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} shows"));
    flow.visual(cx)
        .simulate_click(bounds.center(), gpui::Modifiers::none());
    flow.draw(cx);
}

/// Write `settings` to the settings file and load it, as a save of the
/// file does.
fn change_settings(flow: &split_flow_tests::Flow, settings: &str, cx: &mut TestAppContext) {
    fs::write(flow.settings_file(), settings).unwrap();
    cx.update(|cx| SettingsStore::reload(cx).detach());
    flow.draw(cx);
}

#[gpui::test]
fn the_status_bar_shows_no_view_mode(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open(SMALL_TEXT, cx);
    // ⌘E goes through all 4 modes.
    let mut modes = Vec::new();
    for _ in 0..4 {
        modes.push(flow.mode(cx));
        assert!(!flow.shows("view-mode", cx), "{:?}", flow.mode(cx));
        assert!(!flow.shows("status-diff", cx), "{:?}", flow.mode(cx));
        flow.keys("cmd-e", cx);
    }
    for mode in [
        ViewMode::Read,
        ViewMode::SplitVertical,
        ViewMode::SplitHorizontal,
        ViewMode::Source,
    ] {
        assert!(modes.contains(&mode), "{mode:?}");
    }
}

#[gpui::test]
fn a_click_on_the_word_count_shows_the_file_size(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open(SMALL_TEXT, cx);
    let before = disk_state(&flow.root);
    let settings = fs::read(flow.settings_file()).unwrap();
    let values = split_status(&flow, cx);
    assert_eq!(values.words.as_deref(), Some("3 words"));
    assert_eq!(values.file_size.as_deref(), Some("20 B"));
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Words);

    click(&flow, "word-count", cx);
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Size);
    click(&flow, "word-count", cx);
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Words);

    // The click is not written to `settings.json` (F-11).
    assert_eq!(fs::read(flow.settings_file()).unwrap(), settings);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn the_file_size_changes_as_the_user_types(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open_with_settings(
        SMALL_TEXT,
        r#"{ "ui": { "word_count_item": "size" } }"#,
        cx,
    );
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Size);
    flow.keys("cmd-e", cx);
    let document = flow.document(cx);
    let editor = cx
        .read(|cx| document.read(cx).editor().cloned())
        .expect("the editor exists");
    flow.visual(cx).update(|window, cx| {
        editor.update(cx, |editor, cx| {
            use gpui::EntityInputHandler as _;
            editor.replace_text_in_range(Some(0..0), "more ", window, cx);
        });
    });
    flow.draw(cx);
    assert_eq!(split_status(&flow, cx).file_size.as_deref(), Some("25 B"));
}

#[gpui::test]
fn a_crlf_file_with_a_bom_shows_its_size_on_disk(cx: &mut TestAppContext) {
    let bytes = b"\xEF\xBB\xBF# Title\r\n\r\nalpha beta\r\n";
    let flow = split_flow_tests::open_named("doc.md", bytes, "{}", cx);
    assert_eq!(
        split_status(&flow, cx).file_size,
        Some(sprig_ui::strings::file_size(bytes.len() as u64))
    );
}

#[gpui::test]
fn a_file_that_is_not_markdown_shows_its_size_and_a_click_does_nothing(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open_named("main.rs", b"fn main() {}\n", "{}", cx);
    let values = split_status(&flow, cx);
    assert!(!values.has_word_count);
    assert_eq!(values.file_size.as_deref(), Some("13 B"));
    assert!(flow.shows("word-count", cx));
    click(&flow, "word-count", cx);
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Words);
}

#[gpui::test]
fn settings_hide_the_zoom_and_word_count_items(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open_with_settings(
        SMALL_TEXT,
        r#"{ "ui": { "show_zoom": false, "show_word_count": false } }"#,
        cx,
    );
    flow.keys("cmd-=", cx);
    assert!(!flow.shows("zoom", cx));
    assert!(!flow.shows("word-count", cx));
}

#[gpui::test]
fn a_settings_change_applies_to_open_windows(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open(SMALL_TEXT, cx);
    flow.keys("cmd-=", cx);
    assert!(flow.shows("zoom", cx));
    assert!(flow.shows("word-count", cx));

    change_settings(
        &flow,
        r#"{ "ui": { "show_zoom": false, "show_word_count": false } }"#,
        cx,
    );
    assert!(!flow.shows("zoom", cx));
    assert!(!flow.shows("word-count", cx));

    // `word_count_item` sets the item of the window.
    change_settings(&flow, r#"{ "ui": { "word_count_item": "size" } }"#, cx);
    assert!(flow.shows("word-count", cx));
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Size);
}

#[gpui::test]
fn a_click_choice_stays_after_another_settings_change(cx: &mut TestAppContext) {
    let flow = split_flow_tests::open(SMALL_TEXT, cx);
    click(&flow, "word-count", cx);
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Size);
    // `ui.word_count_item` does not change: the window keeps its choice.
    change_settings(&flow, r#"{ "ui": { "show_zoom": false } }"#, cx);
    assert_eq!(word_count_item(&flow, cx), WordCountItem::Size);
}

#[gpui::test]
fn a_read_only_file_shows_its_size_on_disk(cx: &mut TestAppContext) {
    // Windows-1252 (F-10): "é" is 1 byte on disk, 2 in the UTF-8 text.
    let bytes = b"# Caf\xe9\n";
    let flow = split_flow_tests::open_named("doc.md", bytes, "{}", cx);
    let document = flow.document(cx);
    assert!(cx.read(|cx| document.read(cx).is_read_only()));
    assert_eq!(
        split_status(&flow, cx).file_size,
        Some(sprig_ui::strings::file_size(bytes.len() as u64))
    );
}

#[gpui::test]
fn a_reload_shows_the_new_size(cx: &mut TestAppContext) {
    // A file with no parse: only the reload can change its size.
    let flow = split_flow_tests::open_named("main.rs", b"fn main() {}\n", "{}", cx);
    assert_eq!(split_status(&flow, cx).file_size.as_deref(), Some("13 B"));
    // Another app changes the file. The status bar draws while the reload
    // runs (after the loading indicator delay): it reads the old document.
    fs::write(flow.root.join("main.rs"), "fn main() { run(); }\n").unwrap();
    cx.update(|cx| cx.set_global(LoadingIndicatorDelay(Duration::ZERO)));
    let document = flow.document(cx);
    cx.update(|cx| document.update(cx, |document, cx| document.reload(cx)));
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    let _ = split_status(&flow, cx);
    // A load that ends after the delay waits for a display frame, which a
    // test window does not get: the fallback timer shows it.
    cx.executor().advance_clock(LOADED_SHOW_FALLBACK);
    flow.draw(cx);
    let document = flow.document(cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).document().map(|d| d.text().to_string())),
        Some("fn main() { run(); }\n".to_string())
    );
    assert_eq!(split_status(&flow, cx).file_size.as_deref(), Some("21 B"));
}
