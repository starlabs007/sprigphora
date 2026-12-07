//! UI flow of the file tree (issue #24, TDD §13.2 flow 1, the tree part):
//! open workspace → tree loads → expand a folder → keyboard navigation →
//! filter → open a file, with no write to disk (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{Focusable as _, TestAppContext};
use gpui_kit::component::input::InputEvent;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{FileTreeView, WorkspaceView, actions::SelectNext};
use sprig_workspace::NodeKind;
use tempfile::TempDir;

use crate::app::{init, open_folders, open_workspace_window};

/// A workspace folder: `.git/HEAD`, `docs/a2.md`, `docs/a10.md`,
/// `docs/sub/deep.md`, `notes.md`, `README.md`.
fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for folder in [".git", "docs/sub"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for file in [
        ".git/HEAD",
        "docs/a2.md",
        "docs/a10.md",
        "docs/sub/deep.md",
        "notes.md",
        "README.md",
    ] {
        fs::write(dir.path().join(file), file).unwrap();
    }
    dir
}

struct Flow {
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    tree: Entity<FileTreeView>,
    root: PathBuf,
}

fn open(dir: &TempDir, cx: &mut TestAppContext) -> Flow {
    cx.update(init);
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let tree = cx
        .read(|cx| view.read(cx).file_tree().cloned())
        .expect("the tree exists");
    let root = fs::canonicalize(dir.path()).unwrap();
    Flow {
        handle,
        view,
        tree,
        root,
    }
}

impl Flow {
    /// Visible rows as "  name" (two spaces for each level).
    fn rows(&self, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let view = self.tree.read(cx);
            let tree = view.workspace().read(cx).tree();
            view.rows()
                .iter()
                .map(|row| {
                    let name = tree.node(row.id).unwrap().name_lossy();
                    format!("{}{name}", "  ".repeat(row.depth))
                })
                .collect()
        })
    }

    fn selected(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| {
            let view = self.tree.read(cx);
            let tree = view.workspace().read(cx).tree();
            Some(tree.node(view.selected()?)?.name_lossy().into_owned())
        })
    }

    fn active_file(&self, cx: &TestAppContext) -> Option<PathBuf> {
        cx.read(|cx| {
            let ws = self.view.read(cx).workspace()?.read(cx);
            ws.state().active_file().map(Path::to_path_buf)
        })
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        cx.run_until_parked();
    }

    fn focus_list(&self, cx: &mut TestAppContext) {
        let tree = self.tree.clone();
        cx.update(|cx| {
            self.handle.update(cx, |_, window, cx| {
                let focus = tree.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            })
        })
        .unwrap();
    }

    fn focus_filter(&self, cx: &mut TestAppContext) {
        let input = cx.read(|cx| self.tree.read(cx).filter_input().clone());
        cx.update(|cx| {
            self.handle.update(cx, |_, window, cx| {
                input.update(cx, |input, cx| input.focus(window, cx));
            })
        })
        .unwrap();
    }
}

/// Bytes of every file below `root`, with the paths.
fn disk_bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    sprig_workspace::walk_files(root, sprig_workspace::IgnoredFiles::Include)
        .into_iter()
        .chain([PathBuf::from(".git/HEAD")])
        .map(|p| {
            let bytes = fs::read(root.join(&p)).unwrap();
            (p, bytes)
        })
        .collect()
}

#[gpui::test]
fn open_load_expand_navigate_filter_open(cx: &mut TestAppContext) {
    let dir = fixture();
    let before = disk_bytes(dir.path());
    let flow = open(&dir, cx);

    // The tree loads: folders first, Finder order, no `.git`.
    assert_eq!(flow.rows(cx), ["docs", "notes.md", "README.md"]);
    assert_eq!(flow.selected(cx), None);

    // ↓ selects the first row; → expands the folder (lazy load).
    flow.focus_list(cx);
    flow.keys("down", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("docs"));
    flow.keys("right", cx);
    assert_eq!(
        flow.rows(cx),
        [
            "docs",
            "  sub",
            "  a2.md",
            "  a10.md",
            "notes.md",
            "README.md"
        ]
    );

    // → on an open folder goes to its first child; ↓ ↑ move.
    flow.keys("right", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("sub"));
    flow.keys("down down", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("a10.md"));
    flow.keys("up", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("a2.md"));

    // ← on a file goes to the parent; ← on an open folder collapses it.
    flow.keys("left", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("docs"));
    flow.keys("left", cx);
    assert_eq!(flow.rows(cx), ["docs", "notes.md", "README.md"]);

    // ⏎ on a folder expands it; ⏎ on a file opens it.
    flow.keys("enter", cx);
    assert_eq!(flow.rows(cx).len(), 6);
    flow.keys("down down down down", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("notes.md"));
    assert_eq!(flow.active_file(cx), None);
    flow.keys("enter", cx);
    assert_eq!(flow.active_file(cx), Some(flow.root.join("notes.md")));

    // Filter: matches files in folders that are not loaded.
    flow.focus_filter(cx);
    cx.simulate_input(flow.handle, "DEEP");
    cx.run_until_parked();
    let results = cx.read(|cx| flow.tree.read(cx).filter_results().map(<[_]>::to_vec));
    assert_eq!(results, Some(vec![PathBuf::from("docs/sub/deep.md")]));

    // ⏎ in the filter goes to the results; ⏎ there opens the file.
    flow.keys("enter", cx);
    flow.keys("enter", cx);
    assert_eq!(
        flow.active_file(cx),
        Some(flow.root.join("docs/sub/deep.md"))
    );

    // Clear the filter: the tree comes back with its expansion.
    flow.focus_filter(cx);
    flow.keys("cmd-a backspace", cx);
    let results = cx.read(|cx| flow.tree.read(cx).filter_results().map(<[_]>::len));
    assert_eq!(results, None);
    assert_eq!(flow.rows(cx).len(), 6);

    // The tree did not write to disk (F-11).
    assert_eq!(disk_bytes(dir.path()), before);
}

#[gpui::test]
fn tree_update_keeps_expansion_and_selection(cx: &mut TestAppContext) {
    let dir = fixture();
    let flow = open(&dir, cx);
    flow.focus_list(cx);
    // One call each: the folder loads between the two →.
    flow.keys("down right", cx);
    flow.keys("right down", cx);
    assert_eq!(flow.selected(cx).as_deref(), Some("a2.md"));

    // Changes as the watcher (M1) will send them.
    let workspace = cx.read(|cx| flow.view.read(cx).workspace().cloned().unwrap());
    let root = flow.root.clone();
    let update = |f: &dyn Fn(&mut sprig_workspace::FileTree), cx: &mut TestAppContext| {
        workspace.update(cx, |ws, cx| {
            f(ws.tree_mut());
            cx.notify();
        });
        cx.run_until_parked();
    };
    update(
        &|tree| {
            tree.add_path(&root.join("docs/a1.md"), NodeKind::File);
        },
        cx,
    );
    update(
        &|tree| {
            tree.rename_path(&root.join("docs"), &root.join("Articles"));
        },
        cx,
    );
    assert_eq!(
        flow.rows(cx),
        [
            "Articles",
            "  sub",
            "  a1.md",
            "  a2.md",
            "  a10.md",
            "notes.md",
            "README.md"
        ]
    );
    assert_eq!(flow.selected(cx).as_deref(), Some("a2.md"));

    // The selected file goes away: the row at its place is selected.
    update(
        &|tree| {
            tree.remove_path(&root.join("Articles/a2.md"));
        },
        cx,
    );
    assert_eq!(flow.selected(cx).as_deref(), Some("a10.md"));
}

#[gpui::test]
fn filter_typed_key_by_key_finds_new_files(cx: &mut TestAppContext) {
    let dir = fixture();
    let flow = open(&dir, cx);
    let status = |cx: &TestAppContext| cx.read(|cx| flow.tree.read(cx).filter_status());
    let results =
        |cx: &TestAppContext| cx.read(|cx| flow.tree.read(cx).filter_results().map(<[_]>::to_vec));

    // Key by key, as a person types. (The test runs all tasks after each
    // key, so "Searching…" does not show here.)
    flow.focus_filter(cx);
    flow.keys("d e", cx);
    assert_eq!(status(cx), None);
    assert_eq!(results(cx), Some(vec![PathBuf::from("docs/sub/deep.md")]));

    flow.keys("x", cx);
    assert_eq!(status(cx), Some(sprig_ui::strings::FILTER_NO_MATCHES));

    // A new filter walks again and sees new files.
    flow.keys("cmd-a backspace", cx);
    fs::write(dir.path().join("docs/delta.md"), "").unwrap();
    flow.keys("d e", cx);
    assert_eq!(
        results(cx),
        Some(vec![
            PathBuf::from("docs/delta.md"),
            PathBuf::from("docs/sub/deep.md")
        ])
    );
}

/// Change the filter text and send ⏎, before the match can run.
fn type_and_enter(flow: &Flow, query: &'static str, cx: &mut TestAppContext) {
    let input = cx.read(|cx| flow.tree.read(cx).filter_input().clone());
    cx.update(|cx| {
        flow.handle.update(cx, |_, window, cx| {
            input.update(cx, |input, cx| {
                input.set_value(query, window, cx);
                cx.emit(InputEvent::Change);
                cx.emit(InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                });
            });
        })
    })
    .unwrap();
}

fn selected_result(flow: &Flow, cx: &TestAppContext) -> Option<PathBuf> {
    cx.read(|cx| {
        let tree = flow.tree.read(cx);
        tree.selected_filter_result().map(Path::to_path_buf)
    })
}

#[gpui::test]
fn enter_does_not_select_results_of_an_old_query(cx: &mut TestAppContext) {
    let dir = fixture();
    let flow = open(&dir, cx);
    flow.focus_filter(cx);
    cx.simulate_input(flow.handle, "deep");
    cx.run_until_parked();

    type_and_enter(&flow, "notes", cx);
    assert_eq!(selected_result(&flow, cx), None);
    cx.run_until_parked();
    assert_eq!(selected_result(&flow, cx), Some("notes.md".into()));
}

// Many iterations: each one runs the walk and the match in a different order.
#[gpui::test(iterations = 20)]
fn new_walk_keeps_the_selected_result(cx: &mut TestAppContext) {
    let dir = fixture();
    let flow = open(&dir, cx);
    flow.focus_filter(cx);
    cx.simulate_input(flow.handle, "md");
    cx.run_until_parked();
    flow.keys("cmd-a backspace", cx);

    // A new file that sorts first, so the rows move after the new walk.
    fs::write(dir.path().join("0.md"), "").unwrap();
    type_and_enter(&flow, "md", cx);
    while selected_result(&flow, cx).is_none() {
        assert!(cx.executor().tick(), "no result was selected");
    }
    cx.update(|cx| {
        flow.handle.update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(SelectNext), cx);
        })
    })
    .unwrap();
    let chosen = selected_result(&flow, cx);
    cx.run_until_parked();
    assert_eq!(selected_result(&flow, cx), chosen);
}

#[cfg(unix)]
#[gpui::test]
fn failed_folder_read_can_be_tried_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = fixture();
    let flow = open(&dir, cx);
    let docs = dir.path().join("docs");
    let set_mode = |mode| fs::set_permissions(&docs, fs::Permissions::from_mode(mode)).unwrap();

    set_mode(0o000);
    flow.focus_list(cx);
    flow.keys("down right", cx);
    set_mode(0o755);
    assert_eq!(flow.rows(cx), ["docs", "notes.md", "README.md"]);

    flow.keys("right", cx);
    assert_eq!(flow.rows(cx).len(), 6);
}
