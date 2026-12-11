//! UI flows of tabs (issue #47, T-1, T-2, TDD §13.2 flow 1): open files in
//! tabs with no write to disk, one tab per file, close and reopen, next,
//! previous and numbered tabs, state per tab, the tab bar, the breadcrumb,
//! the status bar and Save As onto a file that another tab shows.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_document::find::FindQuery;
use sprig_ui::{
    DocumentView, MAX_CLOSED_TABS, MatchTarget, SettingsStore, SplitLayout, ViewMode,
    WorkspaceView, strings, tooltips,
};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// The name of the settings file of a flow with settings.
const SETTINGS_FILE: &str = "settings.json";

/// A document with many blocks, so that the preview can scroll.
fn long_text(title: &str) -> String {
    let mut text = format!("# {title}\n\nFirst paragraph.\n\n");
    for n in 0..60 {
        text.push_str(&format!("## Part {n}\n\nText {n}, line one.\n\n"));
    }
    text
}

/// Bytes and modification time of every file below `root`.
pub(crate) fn disk_state(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut files: Vec<_> =
        sprig_workspace::walk_files(root, sprig_workspace::IgnoredFiles::Include)
            .into_iter()
            .map(|p| {
                let path = root.join(&p);
                let mtime = fs::metadata(&path).unwrap().modified().unwrap();
                (p, fs::read(&path).unwrap(), mtime)
            })
            .collect();
    files.sort();
    files
}

pub(crate) struct Flow {
    _dir: TempDir,
    /// The folder of the settings file, if the flow has one.
    settings_dir: Option<TempDir>,
    pub(crate) handle: AnyWindowHandle,
    pub(crate) view: Entity<WorkspaceView>,
    pub(crate) root: PathBuf,
}

/// Open a workspace with `files` (name, text).
pub(crate) fn open(files: &[(&str, &str)], cx: &mut TestAppContext) -> Flow {
    open_with_settings(files, None, cx)
}

/// [`open`], with a settings file of `settings` if one is given.
fn open_with_settings(
    files: &[(&str, &str)],
    settings: Option<&str>,
    cx: &mut TestAppContext,
) -> Flow {
    let settings_dir = settings.map(|text| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SETTINGS_FILE), text).unwrap();
        dir
    });
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let paths = AppPaths {
        settings: settings_dir
            .as_ref()
            .map(|dir| dir.path().join(SETTINGS_FILE)),
        default_settings: None,
        session: None,
    };
    cx.update(|cx| init_with(paths, cx));
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let root = fs::canonicalize(dir.path()).unwrap();
    let flow = Flow {
        _dir: dir,
        settings_dir,
        handle,
        view,
        root,
    };
    flow.draw(cx);
    flow
}

impl Flow {
    /// Open `name` (a file in the workspace folder) as the tree does.
    pub(crate) fn open_file(&self, name: &str, cx: &mut TestAppContext) {
        let path = self.root.join(name);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
    }

    /// Write `text` to the settings file and load it, as a save of the
    /// file does.
    fn change_settings(&self, text: &str, cx: &mut TestAppContext) {
        let dir = self.settings_dir.as_ref().expect("the flow has settings");
        fs::write(dir.path().join(SETTINGS_FILE), text).unwrap();
        cx.update(|cx| SettingsStore::reload(cx).detach());
        self.draw(cx);
    }

    pub(crate) fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    pub(crate) fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    pub(crate) fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    /// The file names of the tabs, in bar order ("-" for untitled).
    pub(crate) fn tabs(&self, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_documents(cx)
                .iter()
                .map(|d| {
                    let d = d.read(cx);
                    d.path().map_or("-".into(), |_| d.name())
                })
                .collect()
        })
    }

    pub(crate) fn active(&self, cx: &TestAppContext) -> Option<usize> {
        cx.read(|cx| self.view.read(cx).active_tab_index(cx))
    }

    pub(crate) fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open")
    }

    pub(crate) fn active_name(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).name())
    }

    pub(crate) fn mode(&self, cx: &TestAppContext) -> ViewMode {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).mode())
    }

    pub(crate) fn preview_top(&self, cx: &TestAppContext) -> usize {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).preview().read(cx).scroll_top().item_ix)
    }

    pub(crate) fn scroll_preview_to(&self, item_ix: usize, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let preview = cx.read(|cx| document.read(cx).preview().clone());
        preview.update(cx, |preview, cx| preview.scroll_to_item(item_ix, cx));
        self.draw(cx);
    }

    pub(crate) fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    pub(crate) fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        if !self.mode(cx).is_split() {
            self.keys("cmd-e", cx);
        }
        self.visual(cx).simulate_input(text);
        self.draw(cx);
    }

    pub(crate) fn dirty(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).is_dirty())
    }
}

#[gpui::test]
fn open_three_files_in_three_tabs_and_write_nothing(cx: &mut TestAppContext) {
    let flow = open(
        &[("a.md", "# A\n"), ("b.md", "# B\n"), ("c.md", "# C\n")],
        cx,
    );
    let before = disk_state(&flow.root);
    assert!(!flow.shows("tab-bar", cx), "no tab bar with no tab");

    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    assert_eq!(flow.tabs(cx), ["a.md", "b.md", "c.md"]);
    assert_eq!(flow.active(cx), Some(2));
    assert!(flow.shows("tab-bar", cx));
    for selector in ["tab-0", "tab-1", "tab-2"] {
        assert!(flow.shows(selector, cx), "{selector} shows");
    }

    // A click on a tab makes it active.
    let mut visual = flow.visual(cx);
    let tab = visual.debug_bounds("tab-0").unwrap();
    visual.simulate_click(tab.center(), Modifiers::none());
    flow.draw(cx);
    assert_eq!(flow.active(cx), Some(0));

    assert_eq!(disk_state(&flow.root), before, "F-11: no write to disk");
}

#[gpui::test]
fn the_same_file_opens_in_one_tab(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "# A\n"), ("b.md", "# B\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.open_file("a.md", cx);
    assert_eq!(flow.tabs(cx), ["a.md", "b.md"]);
    assert_eq!(flow.active(cx), Some(0));

    // A new tab opens after the active tab.
    fs::write(flow.root.join("c.md"), "# C\n").unwrap();
    flow.open_file("c.md", cx);
    assert_eq!(flow.tabs(cx), ["a.md", "c.md", "b.md"]);
}

#[gpui::test]
fn command_click_on_a_link_opens_a_tab_at_the_anchor(cx: &mut TestAppContext) {
    let long = long_text("Long");
    let flow = open(
        &[
            ("links.md", "[Go to part 30](long.md#part-30)\n"),
            ("long.md", &long),
        ],
        cx,
    );
    flow.open_file("links.md", cx);
    let click_link = |cx: &mut TestAppContext| {
        let mut visual = flow.visual(cx);
        let bounds = visual
            .debug_bounds("preview-block-0")
            .expect("the first block is drawn");
        visual.simulate_click(bounds.origin + point(px(4.), px(4.)), Modifiers::command());
        flow.draw(cx);
    };
    click_link(cx);
    assert_eq!(flow.tabs(cx), ["links.md", "long.md"]);
    assert_eq!(flow.active(cx), Some(1));
    let document = flow.document(cx);
    let anchor = cx.read(|cx| document.read(cx).preview().read(cx).document().anchors["part-30"]);
    assert_eq!(flow.preview_top(cx), anchor);

    // The file is open: the link goes to its tab, at the anchor again.
    flow.scroll_preview_to(0, cx);
    flow.keys("cmd-1", cx);
    assert_eq!(flow.active(cx), Some(0), "keys work after a ⌘-click");
    click_link(cx);
    assert_eq!(flow.tabs(cx), ["links.md", "long.md"]);
    assert_eq!(flow.active(cx), Some(1));
    assert_eq!(flow.preview_top(cx), anchor);
}

#[gpui::test]
fn close_and_reopen_bring_back_mode_layout_cursor_and_scroll(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open(&[("a.md", &a), ("b.md", "# B\n"), ("c.md", "# C\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    flow.keys("cmd-1", cx);
    flow.keys("cmd-e", cx);
    let document = flow.document(cx);
    document.update(cx, |d, cx| d.resize_split(0.6, px(800.), cx));
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update(cx, |editor, cx| editor.set_selected_range(12..12, cx));
    flow.scroll_preview_to(20, cx);
    let top = flow.preview_top(cx);
    let editor_scroll = cx.read(|cx| editor.read(cx).scroll_y_f64());
    assert!(top > 0);

    // ⌘W: the tab on the right becomes active.
    flow.keys("cmd-w", cx);
    assert_eq!(flow.tabs(cx), ["b.md", "c.md"]);
    assert_eq!(flow.active_name(cx), "b.md");
    flow.keys("cmd-w", cx);
    assert_eq!(flow.tabs(cx), ["c.md"]);
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), 2);

    // ⌘⇧T: the last closed tab first.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["c.md", "b.md"]);
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["c.md", "b.md", "a.md"]);
    assert_eq!(flow.active_name(cx), "a.md");
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    let document = flow.document(cx);
    let fraction = cx.read(|cx| document.read(cx).vertical_layout().editor_fraction);
    assert!((fraction - 0.6).abs() < f32::EPSILON, "fraction {fraction}");
    assert_eq!(flow.preview_top(cx), top);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    assert_eq!(cx.read(|cx| editor.read(cx).selected_range()), 12..12);
    assert_eq!(cx.read(|cx| editor.read(cx).scroll_y_f64()), editor_scroll);
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), 0);

    // Nothing more to reopen.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx).len(), 3);
}

#[gpui::test]
fn closing_all_tabs_and_the_closed_tab_limit(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..MAX_CLOSED_TABS + 2)
        .map(|n| format!("{n}.md"))
        .collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    let flow = open(&files, cx);
    for name in &names {
        flow.open_file(name, cx);
    }
    for _ in &names {
        flow.keys("cmd-w", cx);
    }
    assert!(flow.tabs(cx).is_empty());
    assert!(!flow.shows("tab-bar", cx));
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).closed_tab_count()),
        MAX_CLOSED_TABS
    );
    // ⌘W with no tab does nothing; ⌘⇧T still works (the window has focus).
    flow.keys("cmd-w", cx);
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx).len(), 1);
}

#[gpui::test]
fn next_previous_and_numbered_tabs(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    flow.keys("cmd-shift-]", cx);
    assert_eq!(flow.active(cx), Some(0), "after the last comes the first");
    flow.keys("cmd-shift-[", cx);
    assert_eq!(flow.active(cx), Some(2));
    flow.keys("cmd-shift-[", cx);
    assert_eq!(flow.active(cx), Some(1));
    flow.keys("cmd-shift-]", cx);
    assert_eq!(flow.active(cx), Some(2));
    flow.keys("cmd-{", cx);
    assert_eq!(flow.active(cx), Some(1));
    flow.keys("cmd-}", cx);
    assert_eq!(flow.active(cx), Some(2));
    flow.keys("cmd-1", cx);
    assert_eq!(flow.active(cx), Some(0));
    flow.keys("cmd-2", cx);
    assert_eq!(flow.active(cx), Some(1));
    // No fourth tab: nothing happens. ⌘9 is the last tab.
    flow.keys("cmd-4", cx);
    assert_eq!(flow.active(cx), Some(1));
    flow.keys("cmd-9", cx);
    assert_eq!(flow.active(cx), Some(2));

    // The keys work from the editor too.
    flow.keys("cmd-e", cx);
    flow.keys("cmd-1", cx);
    assert_eq!(flow.active(cx), Some(0));
}

#[gpui::test]
fn ctrl_tab_taps_swap_the_last_two_tabs(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    // ⌃ is not reported down: each ⌃Tab is a tap (POL-05).
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "b.md");
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "c.md");
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "b.md");
    // A ⌃⇧Tab tap goes to the tab on the left.
    flow.keys("ctrl-shift-tab", cx);
    assert_eq!(flow.active_name(cx), "a.md");
    // Another activation counts as a use: ⌃Tab goes back to a.
    flow.keys("cmd-3", cx);
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "a.md");
    // The keys work from the editor too.
    flow.keys("cmd-e", cx);
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "c.md");
}

#[gpui::test]
fn ctrl_tab_with_ctrl_held_goes_to_the_last_used_tab_then_right(cx: &mut TestAppContext) {
    let flow = open(
        &[
            ("a.md", "a\n"),
            ("b.md", "b\n"),
            ("c.md", "c\n"),
            ("d.md", "d\n"),
        ],
        cx,
    );
    for name in ["a.md", "b.md", "c.md", "d.md"] {
        flow.open_file(name, cx);
    }
    // Start on b; the last used tab is d.
    flow.keys("cmd-2", cx);
    let mut visual = flow.visual(cx);
    visual.simulate_modifiers_change(Modifiers::control());
    // First Tab: the last used tab. Then right, with wrap.
    for expected in ["d.md", "a.md", "b.md", "c.md"] {
        flow.keys("ctrl-tab", cx);
        assert_eq!(flow.active_name(cx), expected);
    }
    // ⌃⇧Tab goes left in the same switch.
    flow.keys("ctrl-shift-tab", cx);
    assert_eq!(flow.active_name(cx), "b.md");
    flow.keys("ctrl-shift-tab", cx);
    assert_eq!(flow.active_name(cx), "a.md");
    // ⌃ up: a is the most recent tab, b (the start) the last used.
    visual.simulate_modifiers_change(Modifiers::none());
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "b.md");
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "a.md");
}

#[gpui::test]
fn closing_a_tab_during_a_ctrl_tab_switch_ends_the_switch(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    let mut visual = flow.visual(cx);
    visual.simulate_modifiers_change(Modifiers::control());
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "b.md");
    // ⌘W closes b: the switch ends with b first, then b leaves the order.
    // c (on its right) becomes active and most recent.
    flow.keys("cmd-w", cx);
    assert_eq!(flow.tabs(cx), ["a.md", "c.md"]);
    assert_eq!(flow.active_name(cx), "c.md");
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).recent_tab_indices(cx)),
        [1, 0]
    );
    visual.simulate_modifiers_change(Modifiers::none());
    flow.keys("ctrl-tab", cx);
    assert_eq!(flow.active_name(cx), "a.md");
}

#[gpui::test]
fn the_ctrl_release_ends_the_switch_with_the_focus_in_quick_open(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    let mut visual = flow.visual(cx);
    visual.simulate_modifiers_change(Modifiers::control());
    // Last used tab (b), then right: c, then a (wrap).
    for _ in 0..3 {
        flow.keys("ctrl-tab", cx);
    }
    assert_eq!(flow.active_name(cx), "a.md");
    flow.keys("cmd-p", cx);
    assert!(cx.read(|cx| flow.view.read(cx).quick_open_panel().is_some()));
    visual.simulate_modifiers_change(Modifiers::none());
    // The release reached the window root: a is the most recent tab.
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).recent_tab_indices(cx)),
        [0, 2, 1]
    );
}

#[gpui::test]
fn ctrl_tab_switch_ends_when_the_window_is_not_active(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    flow.draw(cx);
    let mut visual = flow.visual(cx);
    visual.simulate_modifiers_change(Modifiers::control());
    // Last used tab (b), then right: c, then a (wrap).
    for _ in 0..3 {
        flow.keys("ctrl-tab", cx);
    }
    assert_eq!(flow.active_name(cx), "a.md");
    // The ⌃ release goes to another window: the switch ends here anyway.
    visual.deactivate_window();
    cx.run_until_parked();
    let recent = cx.read(|cx| flow.view.read(cx).recent_tab_indices(cx));
    assert_eq!(recent, [0, 2, 1], "a, then c and b");
    assert_eq!(flow.active_name(cx), "a.md");
}

#[gpui::test]
fn each_tab_keeps_its_mode_split_and_scroll(cx: &mut TestAppContext) {
    let (a, b) = (long_text("A"), long_text("B"));
    let flow = open(&[("a.md", &a), ("b.md", &b)], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);

    flow.keys("cmd-1", cx);
    flow.keys("cmd-e", cx);
    let document = flow.document(cx);
    document.update(cx, |d, cx| d.resize_split(0.7, px(800.), cx));
    flow.scroll_preview_to(10, cx);
    let a_top = flow.preview_top(cx);

    flow.keys("cmd-2", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read, "a new tab is in Read mode");
    flow.keys("cmd-e", cx);
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitHorizontal);
    flow.scroll_preview_to(30, cx);
    let b_top = flow.preview_top(cx);

    flow.keys("cmd-1", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    let document = flow.document(cx);
    let fraction = cx.read(|cx| document.read(cx).vertical_layout().editor_fraction);
    assert!((fraction - 0.7).abs() < f32::EPSILON, "fraction {fraction}");
    assert_eq!(flow.preview_top(cx), a_top);
    assert!(flow.shows("editor-pane", cx));

    flow.keys("cmd-2", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitHorizontal);
    assert_eq!(flow.preview_top(cx), b_top);
}

#[gpui::test]
fn tab_close_button_closes_its_tab(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    let mut visual = flow.visual(cx);
    let close = visual
        .debug_bounds("tab-close-1")
        .expect("the button shows");
    visual.simulate_click(close.center(), Modifiers::none());
    flow.draw(cx);
    assert_eq!(flow.tabs(cx), ["a.md"]);
}

#[gpui::test]
fn many_tabs_shrink_then_scroll_to_the_active_tab(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..30).map(|n| format!("file-{n}.md")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    let flow = open(&files, cx);
    flow.open_file(&names[0], cx);
    flow.open_file(&names[1], cx);
    let wide = flow.visual(cx).debug_bounds("tab-0").unwrap().size.width;
    assert_eq!(wide, px(sprig_ui::layout::TAB_MAX_WIDTH));
    for name in &names[2..] {
        flow.open_file(name, cx);
    }
    flow.draw(cx);
    let mut visual = flow.visual(cx);
    let bar = visual.debug_bounds("tab-bar").unwrap();
    let first = visual.debug_bounds("tab-0").unwrap();
    assert_eq!(first.size.width, px(sprig_ui::layout::TAB_MIN_WIDTH));
    // The active (last) tab is scrolled into view.
    let last = visual.debug_bounds("tab-29").unwrap();
    assert!(last.right() <= bar.right() + px(1.), "{last:?} in {bar:?}");
    assert!(last.left() >= bar.left());
    // ⌘1: the first tab comes into view.
    flow.keys("cmd-1", cx);
    let mut visual = flow.visual(cx);
    let first = visual.debug_bounds("tab-0").unwrap();
    assert!(first.left() >= bar.left() - px(1.), "{first:?} in {bar:?}");
}

#[gpui::test]
fn same_names_show_a_folder_and_the_breadcrumb_follows(cx: &mut TestAppContext) {
    let flow = open(
        &[
            ("README.md", "# Top\n"),
            ("docs/guide/README.md", "# Docs\n"),
        ],
        cx,
    );
    flow.open_file("README.md", cx);
    let name = sprig_ui::workspace_name(&flow.root);
    let crumbs = |cx: &TestAppContext| cx.read(|cx| flow.view.read(cx).breadcrumb_parts(cx));
    assert_eq!(crumbs(cx), [name.clone(), "README.md".into()]);
    flow.open_file("docs/guide/README.md", cx);
    assert_eq!(
        crumbs(cx),
        [
            name.clone(),
            "docs".into(),
            "guide".into(),
            "README.md".into()
        ]
    );
    let details = cx.read(|cx| {
        let view = flow.view.read(cx);
        let paths: Vec<_> = view
            .tab_documents(cx)
            .iter()
            .map(|d| d.read(cx).path().map(Path::to_path_buf))
            .collect();
        let paths: Vec<_> = paths.iter().map(|p| p.as_deref()).collect();
        sprig_workspace::tab_details(&paths)
    });
    assert_eq!(details, [Some(name.clone()), Some("guide".into())]);
    flow.keys("cmd-n", cx);
    assert_eq!(crumbs(cx), [name, strings::UNTITLED.into()]);
}

#[gpui::test]
fn status_bar_shows_the_active_tab(cx: &mut TestAppContext) {
    let flow = open(
        &[
            ("lf.md", "# Title\n\nOne two three.\n"),
            ("crlf.md", "\u{FEFF}Four five\r\n"),
        ],
        cx,
    );
    flow.open_file("lf.md", cx);
    let status = |cx: &TestAppContext| {
        let document = flow.document(cx);
        cx.read(|cx| {
            let d = document.read(cx);
            (d.word_count(cx), d.line_ending_label(), d.encoding_label())
        })
    };
    assert_eq!(
        status(cx),
        (
            Some(4),
            Some(strings::LINE_ENDING_LF),
            Some(strings::ENCODING_UTF8.into())
        )
    );
    assert!(flow.shows("word-count", cx));
    flow.open_file("crlf.md", cx);
    assert_eq!(
        status(cx),
        (
            Some(2),
            Some(strings::LINE_ENDING_CRLF),
            Some(strings::ENCODING_UTF8_BOM.into())
        )
    );
}

#[gpui::test]
fn save_as_onto_a_file_in_another_tab(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.type_text("B", cx);
    let a = flow.root.join("a.md");

    // Cancel: nothing is written, both tabs stay.
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| Some(a.clone()));
    flow.draw(cx);
    let (message, detail) = cx.pending_prompt().expect("the alert shows");
    assert_eq!(message, strings::replace_open_tab("a.md"));
    assert_eq!(detail, strings::REPLACE_OPEN_TAB_DETAIL);
    cx.simulate_prompt_answer(strings::CANCEL);
    flow.draw(cx);
    assert_eq!(fs::read(&a).unwrap(), b"a\n");
    assert_eq!(flow.tabs(cx), ["a.md", "b.md"]);

    // Replace: the file is written and the other tab closes.
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| Some(a.clone()));
    flow.draw(cx);
    cx.simulate_prompt_answer(strings::REPLACE);
    flow.draw(cx);
    assert_eq!(fs::read(&a).unwrap(), b"Bb\n");
    assert_eq!(flow.tabs(cx), ["a.md"]);
    assert!(!flow.dirty(cx));
    assert_eq!(fs::read(flow.root.join("b.md")).unwrap(), b"b\n");
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).closed_tab_count()),
        0,
        "a replaced tab does not reopen"
    );
}

#[gpui::test]
fn save_as_does_not_replace_a_dirty_tab(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.keys("cmd-1", cx);
    flow.type_text("A", cx);
    flow.keys("cmd-2", cx);
    flow.type_text("B", cx);
    let a = flow.root.join("a.md");
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| Some(a.clone()));
    flow.draw(cx);
    let (message, _) = cx.pending_prompt().expect("the alert shows");
    assert_eq!(message, strings::replace_dirty_tab("a.md"));
    cx.simulate_prompt_answer(strings::OK);
    flow.draw(cx);
    assert_eq!(fs::read(&a).unwrap(), b"a\n");
    assert_eq!(flow.tabs(cx), ["a.md", "b.md"]);
    assert!(flow.dirty(cx));
}

#[gpui::test]
fn save_as_finds_the_same_file_by_another_path(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n")], cx);
    let link = flow.root.join("link.md");
    std::os::unix::fs::symlink(flow.root.join("a.md"), &link).unwrap();
    flow.open_file("a.md", cx);
    flow.open_file("link.md", cx);
    assert_eq!(flow.tabs(cx), ["a.md"]);
    flow.open_file("b.md", cx);
    flow.keys("cmd-1", cx);
    flow.type_text("A", cx);
    flow.keys("cmd-2", cx);
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| Some(link.clone()));
    flow.draw(cx);
    let (message, _) = cx.pending_prompt().expect("the alert shows");
    assert_eq!(message, strings::replace_dirty_tab("link.md"));
}

#[gpui::test]
fn close_during_a_load_keeps_the_restored_view(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open(&[("a.md", &a)], cx);
    flow.open_file("a.md", cx);
    flow.scroll_preview_to(20, cx);
    let top = flow.preview_top(cx);
    flow.keys("cmd-w", cx);
    // Reopen and close again with no wait for the load: the executor does
    // not run between these updates.
    dispatch(&flow, Box::new(sprig_ui::actions::ReopenClosedTab), cx);
    dispatch(&flow, Box::new(sprig_ui::actions::CloseTab), cx);
    flow.draw(cx);
    assert!(flow.tabs(cx).is_empty());
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.preview_top(cx), top);
}

/// Draw a frame and run `action`, with no run of background tasks.
fn dispatch(flow: &Flow, action: Box<dyn gpui::Action>, cx: &mut TestAppContext) {
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.dispatch_action(action, cx))
            .unwrap()
    });
}

#[gpui::test]
fn a_reopened_read_tab_syncs_a_new_editor_to_the_preview(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open(&[("a.md", &a)], cx);
    flow.open_file("a.md", cx);
    // Split, Source, then back to Read.
    for _ in 0..4 {
        flow.keys("cmd-e", cx);
    }
    assert_eq!(flow.mode(cx), ViewMode::Read);
    flow.keys("cmd-w", cx);
    flow.keys("cmd-shift-t", cx);
    flow.scroll_preview_to(40, cx);
    flow.keys("cmd-e", cx);
    flow.draw(cx);
    let document = flow.document(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let scroll = cx.read(|cx| editor.read(cx).scroll_y_f64());
    assert!(scroll < 0., "editor scroll {scroll}");
    assert_eq!(flow.preview_top(cx), 40);
}

/// Whether `action` is enabled in the window of `flow` (the menu check).
fn available(flow: &Flow, action: &dyn gpui::Action, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| window.is_action_available(action, cx))
            .unwrap()
    })
}

#[gpui::test]
fn close_all_tabs_then_reopen_one_at_a_time(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n"), ("b.md", "b\n"), ("c.md", "c\n")], cx);
    for name in ["a.md", "b.md", "c.md"] {
        flow.open_file(name, cx);
    }
    flow.keys("alt-cmd-w", cx);
    assert!(flow.tabs(cx).is_empty());
    assert_eq!(cx.read(|cx| flow.view.read(cx).closed_tab_count()), 3);

    // ⌘⇧T opens the last tab first.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["c.md"]);
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["c.md", "b.md"]);
}

#[gpui::test]
fn close_all_tabs_is_disabled_with_no_tab(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "a\n")], cx);
    assert!(!available(&flow, &sprig_ui::actions::CloseAllTabs, cx));
    flow.open_file("a.md", cx);
    assert!(available(&flow, &sprig_ui::actions::CloseAllTabs, cx));
    flow.keys("alt-cmd-w", cx);
    assert!(!available(&flow, &sprig_ui::actions::CloseAllTabs, cx));
}

#[gpui::test]
fn close_all_tabs_keeps_the_last_closed_tabs_up_to_the_limit(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..MAX_CLOSED_TABS + 2)
        .map(|n| format!("{n}.md"))
        .collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    let flow = open(&files, cx);
    for name in &names {
        flow.open_file(name, cx);
    }
    flow.keys("alt-cmd-w", cx);
    assert!(flow.tabs(cx).is_empty());
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).closed_tab_count()),
        MAX_CLOSED_TABS
    );
    // The stack keeps the last tabs: ⌘⇧T opens the last tab first.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), [names.last().unwrap().as_str()]);
}

/// The editor part of the vertical split that [`set_view_state`] sets: not
/// the default (50 %).
const EDITOR_FRACTION: f32 = 0.6;
/// The width of the split that [`set_view_state`] resizes.
const SPLIT_WIDTH: f32 = 800.;
/// The cursor offset that [`set_view_state`] sets: inside the first
/// paragraph of [`long_text`], not at the start.
const CURSOR: usize = 12;
/// The preview block that [`set_view_state`] scrolls to: far from the top
/// of [`long_text`].
const PREVIEW_ITEM: usize = 20;

/// The settings text with `view.restore_view_state` set to `on`.
fn restore_view_state(on: bool) -> String {
    format!(r#"{{"view": {{"restore_view_state": {on}}}}}"#)
}

/// Make the active tab Split V with the editor at [`EDITOR_FRACTION`], the
/// cursor at [`CURSOR`], and the preview at [`PREVIEW_ITEM`]. Returns the preview top and the
/// editor scroll.
fn set_view_state(flow: &Flow, cx: &mut TestAppContext) -> (usize, f64) {
    flow.keys("cmd-e", cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    let document = flow.document(cx);
    document.update(cx, |d, cx| {
        d.resize_split(EDITOR_FRACTION, px(SPLIT_WIDTH), cx)
    });
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(CURSOR..CURSOR, cx)
    });
    flow.scroll_preview_to(PREVIEW_ITEM, cx);
    let top = flow.preview_top(cx);
    assert!(top > 0);
    (top, cx.read(|cx| editor.read(cx).scroll_y_f64()))
}

/// The active tab has the view state of [`set_view_state`].
fn assert_view_state(flow: &Flow, top: usize, scroll: f64, cx: &TestAppContext) {
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    let document = flow.document(cx);
    let fraction = cx.read(|cx| document.read(cx).vertical_layout().editor_fraction);
    assert!(
        (fraction - EDITOR_FRACTION).abs() < f32::EPSILON,
        "fraction {fraction}"
    );
    assert_eq!(flow.preview_top(cx), top);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    assert_eq!(
        cx.read(|cx| editor.read(cx).selected_range()),
        CURSOR..CURSOR
    );
    assert_eq!(cx.read(|cx| editor.read(cx).scroll_y_f64()), scroll);
}

/// The active tab opened as a new tab does: `view.open_file_mode` (Read),
/// the default split layout, the preview at the top.
fn assert_new_view(flow: &Flow, cx: &TestAppContext) {
    assert_eq!(flow.mode(cx), ViewMode::Read);
    let document = flow.document(cx);
    assert_eq!(
        cx.read(|cx| document.read(cx).vertical_layout()),
        SplitLayout::VERTICAL
    );
    assert_eq!(flow.preview_top(cx), 0);
}

fn closed_tab_count(flow: &Flow, cx: &TestAppContext) -> usize {
    cx.read(|cx| flow.view.read(cx).closed_tab_count())
}

#[gpui::test]
fn a_file_opened_again_from_the_tree_gets_its_view_state(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open(&[("a.md", &a), ("b.md", "# B\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("b.md", cx);
    flow.keys("cmd-1", cx);
    let (top, scroll) = set_view_state(&flow, cx);
    flow.keys("cmd-w", cx);
    assert_eq!(closed_tab_count(&flow, cx), 1);

    // As the file tree opens a file: the view state comes back, and the
    // entry leaves the ⌘⇧T stack (#182 OQ-2).
    flow.open_file("a.md", cx);
    assert_eq!(flow.active_name(cx), "a.md");
    assert_view_state(&flow, top, scroll, cx);
    assert_eq!(closed_tab_count(&flow, cx), 0);
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["b.md", "a.md"]);

    // A file that never closed opens as a new tab does.
    flow.keys("cmd-1", cx);
    flow.keys("cmd-w", cx);
    flow.open_file("b.md", cx);
    assert_eq!(flow.mode(cx), ViewMode::Read);
}

#[gpui::test]
fn a_search_result_of_a_closed_file_keeps_the_mode_and_goes_to_the_match(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open(&[("a.md", &a)], cx);
    flow.open_file("a.md", cx);
    set_view_state(&flow, cx);
    flow.keys("cmd-w", cx);
    let path = flow.root.join("a.md");
    // `long_text`: line 33 is "## Part 7"; "Part" is at bytes 3..7.
    let target = MatchTarget {
        line: 33,
        range: 3..7,
        query: FindQuery::new("Part"),
    };
    flow.view.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |view, window, cx| view.open_at_match(path, target, window, cx),
    );
    flow.draw(cx);
    assert_eq!(flow.mode(cx), ViewMode::SplitVertical);
    let document = flow.document(cx);
    let fraction = cx.read(|cx| document.read(cx).vertical_layout().editor_fraction);
    assert!(
        (fraction - EDITOR_FRACTION).abs() < f32::EPSILON,
        "fraction {fraction}"
    );
    // The match wins over the kept cursor.
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let text = cx.read(|cx| editor.read(cx).text().to_string());
    let start = text.find("## Part 7").unwrap() + 3;
    assert_eq!(
        cx.read(|cx| editor.read(cx).selected_range()),
        start..start + 4
    );
    assert_eq!(closed_tab_count(&flow, cx), 0);
}

#[gpui::test]
fn with_the_setting_off_files_open_as_new_tabs_do(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open_with_settings(&[("a.md", &a)], Some(&restore_view_state(false)), cx);
    flow.open_file("a.md", cx);
    set_view_state(&flow, cx);

    // ⌘⇧T: the last closed tab, as a new tab (#182 OQ-1).
    flow.keys("cmd-w", cx);
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["a.md"]);
    assert_new_view(&flow, cx);

    // Other opens too.
    set_view_state(&flow, cx);
    flow.keys("cmd-w", cx);
    flow.open_file("a.md", cx);
    assert_new_view(&flow, cx);
    assert_eq!(closed_tab_count(&flow, cx), 0);
}

#[gpui::test]
fn a_change_of_the_setting_applies_at_the_next_open(cx: &mut TestAppContext) {
    let a = long_text("A");
    let flow = open_with_settings(&[("a.md", &a)], Some(&restore_view_state(false)), cx);
    flow.open_file("a.md", cx);
    let (top, scroll) = set_view_state(&flow, cx);
    flow.keys("cmd-w", cx);
    // The close keeps the state also with the setting off.
    flow.change_settings(&restore_view_state(true), cx);
    flow.keys("cmd-shift-t", cx);
    assert_view_state(&flow, top, scroll, cx);

    flow.change_settings(&restore_view_state(false), cx);
    flow.keys("cmd-w", cx);
    flow.open_file("a.md", cx);
    assert_new_view(&flow, cx);
}

#[gpui::test]
fn reopen_of_a_file_that_a_tab_shows_uses_up_its_entry(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "# A\n"), ("c.md", "# C\n")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("c.md", cx);
    flow.keys("cmd-w", cx);
    let kept = |cx: &TestAppContext| cx.read(|cx| flow.view.read(cx).session(cx).view_states);
    assert_eq!(kept(cx).tabs().len(), 1);
    // Save As gives the tab of a.md the path of the closed c.md.
    let c = flow.root.join("c.md");
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| Some(c.clone()));
    flow.draw(cx);
    assert_eq!(flow.tabs(cx), ["c.md"]);

    // ⌘⇧T only makes that tab active; the entry and its kept state go.
    flow.keys("cmd-shift-t", cx);
    assert_eq!(flow.tabs(cx), ["c.md"]);
    assert_eq!(closed_tab_count(&flow, cx), 0);
    assert!(kept(cx).tabs().is_empty());
}

/// How long a test waits with the pointer still for a tooltip: past gpui's
/// tooltip delay (500 ms, private to gpui).
const TOOLTIP_WAIT: Duration = Duration::from_secs(1);

/// Move the pointer to `at` in `handle`, wait for the tooltip delay, and
/// say whether the tooltip with `text` shows (#164).
pub(crate) fn tooltip_shows(
    handle: AnyWindowHandle,
    at: Point<Pixels>,
    text: &str,
    cx: &mut TestAppContext,
) -> bool {
    let mut visual = VisualTestContext::from_window(handle, cx);
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
    visual.run_until_parked();
    cx.executor().advance_clock(TOOLTIP_WAIT);
    cx.run_until_parked();
    cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| window.render_frame(cx))
            .unwrap()
    });
    let selector: &'static str = Box::leak(tooltips::selector(text).into_boxed_str());
    VisualTestContext::from_window(handle, cx)
        .debug_bounds(selector)
        .is_some()
}

/// Smoke 6.1 (#164): the pointer on a tab shows the tooltip with the path,
/// also on the tab of a binary file (#170).
#[gpui::test]
fn a_tab_shows_its_path_in_a_tooltip(cx: &mut TestAppContext) {
    let flow = open(&[("a.md", "# A\n"), ("data.bin", "\0\0binary")], cx);
    flow.open_file("a.md", cx);
    flow.open_file("data.bin", cx);
    for (ix, name) in ["a.md", "data.bin"].into_iter().enumerate() {
        let selector: &'static str = Box::leak(format!("tab-{ix}").into_boxed_str());
        let tab = flow.visual(cx).debug_bounds(selector).unwrap();
        let path = flow.root.join(name).to_string_lossy().into_owned();
        assert!(!tooltip_shows_now(&flow, &path, cx), "no tooltip before");
        assert!(
            tooltip_shows(flow.handle, tab.center(), &path, cx),
            "the tooltip of {name} shows"
        );
    }
}

/// Whether the tooltip with `text` shows now, with no hover.
fn tooltip_shows_now(flow: &Flow, text: &str, cx: &TestAppContext) -> bool {
    let selector: &'static str = Box::leak(tooltips::selector(text).into_boxed_str());
    flow.visual(cx).debug_bounds(selector).is_some()
}
