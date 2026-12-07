//! UI flows of Quick Open (issue #55, T-6, TDD §13.2 flow 8, Quick Open
//! part): ⌘P, type, ⏎ opens the file in a tab with no write to disk; ↑ ↓
//! and Esc; ignored and never-shown files do not show; a new file from the
//! watcher shows at once.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_test_support::FakeWatcher;
use sprig_ui::{FileWatcher, WorkspaceView};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
}

/// A git workspace:
///
/// ```text
/// .git/HEAD, .gitignore (ignores `target/`), .DS_Store
/// README.md, notes.md, docs/guide.md, docs/notes.md, target/guide.md
/// ```
fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for folder in [".git", "docs", "target"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    for (file, text) in [
        (".git/HEAD", "ref: refs/heads/main\n"),
        (".gitignore", "target/\n"),
        (".DS_Store", ""),
        ("README.md", "# Read me\n"),
        ("notes.md", "# Notes\n"),
        ("docs/guide.md", "# Guide\n"),
        ("docs/notes.md", "# Doc notes\n"),
        ("target/guide.md", "# Built\n"),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let watcher = FakeWatcher::new();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: None,
    };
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
    flow
}

impl Flow {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        self.draw(cx);
    }

    fn panel_shows(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| self.view.read(cx).quick_open_panel().is_some())
    }

    /// The result paths and the selected row of the panel.
    fn results(&self, cx: &TestAppContext) -> (Vec<String>, Option<usize>) {
        cx.read(|cx| {
            let panel = self
                .view
                .read(cx)
                .quick_open_panel()
                .expect("the panel shows");
            let panel = panel.read(cx);
            let paths = panel
                .result_paths()
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            (paths, panel.selected())
        })
    }

    /// The paths of the open tabs, in order.
    fn tab_paths(&self, cx: &TestAppContext) -> Vec<PathBuf> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_documents(cx)
                .iter()
                .filter_map(|d| d.read(cx).path().map(Path::to_path_buf))
                .collect()
        })
    }
}

/// Bytes and modification time of every file below `root`.
fn disk_state(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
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

#[gpui::test]
fn type_and_enter_open_the_file_in_a_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = disk_state(&flow.root);
    flow.keys("cmd-p", cx);
    assert!(flow.panel_shows(cx));
    // An empty query shows no files (#55 Q2).
    assert_eq!(flow.results(cx), (vec![], None));
    flow.type_text("guide", cx);
    // `target/` is ignored.
    assert_eq!(
        flow.results(cx),
        (vec!["docs/guide.md".to_owned()], Some(0))
    );
    flow.keys("enter", cx);
    assert!(!flow.panel_shows(cx));
    assert_eq!(flow.tab_paths(cx), [flow.root.join("docs/guide.md")]);
    // Again: the tab that shows the file becomes active, no new tab.
    flow.keys("cmd-p", cx);
    flow.type_text("guide", cx);
    flow.keys("enter", cx);
    assert_eq!(flow.tab_paths(cx).len(), 1);
    assert_eq!(disk_state(&flow.root), before);
}

#[gpui::test]
fn arrows_select_and_escape_closes(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-p", cx);
    flow.type_text("notes", cx);
    // Same tier (name starts with the query): the shorter path first.
    let paths = vec!["notes.md".to_owned(), "docs/notes.md".to_owned()];
    assert_eq!(flow.results(cx), (paths.clone(), Some(0)));
    flow.keys("down", cx);
    assert_eq!(flow.results(cx).1, Some(1));
    // The last row stays selected.
    flow.keys("down", cx);
    assert_eq!(flow.results(cx).1, Some(1));
    flow.keys("up", cx);
    assert_eq!(flow.results(cx).1, Some(0));
    flow.keys("down enter", cx);
    assert_eq!(flow.tab_paths(cx), [flow.root.join("docs/notes.md")]);
    // Esc closes the panel and opens nothing.
    flow.keys("cmd-p", cx);
    flow.type_text("readme", cx);
    flow.keys("escape", cx);
    assert!(!flow.panel_shows(cx));
    assert_eq!(flow.tab_paths(cx), [flow.root.join("docs/notes.md")]);
}

#[gpui::test]
fn never_shown_files_do_not_show(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-p", cx);
    flow.type_text("DS_Store", cx);
    assert_eq!(flow.results(cx), (vec![], None));
    // A dot file that is not ignored shows.
    flow.keys("cmd-a", cx);
    flow.type_text(".gitignore", cx);
    assert_eq!(flow.results(cx).0, [".gitignore"]);
}

#[gpui::test]
fn a_new_file_from_the_watcher_shows(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-p", cx);
    flow.type_text("plan", cx);
    assert_eq!(flow.results(cx), (vec![], None));
    fs::write(flow.root.join("docs/plan.md"), "# Plan\n").unwrap();
    flow.watcher
        .send(vec![FsEvent::Created(flow.root.join("docs/plan.md"))]);
    flow.draw(cx);
    assert_eq!(flow.results(cx), (vec!["docs/plan.md".to_owned()], Some(0)));
    // And a removed file goes away.
    fs::remove_file(flow.root.join("docs/plan.md")).unwrap();
    flow.watcher
        .send(vec![FsEvent::Removed(flow.root.join("docs/plan.md"))]);
    flow.draw(cx);
    assert_eq!(flow.results(cx), (vec![], None));
}
