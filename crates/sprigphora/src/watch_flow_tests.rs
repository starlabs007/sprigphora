//! UI flows of the file watcher (issue #54, W-7, F-5, TDD §8.3, §13.2
//! flows 3 and 4), with the fake watcher of `sprig-test-support`: a change
//! on disk reloads a clean tab and keeps the cursor line; a dirty tab shows
//! a bar; our own save and a `touch` change nothing; a deleted file shows
//! in the tab; the tree follows; files outside the workspace are watched.
//! Compare in the bar (#127) opens a diff of the disk and the tab text; the
//! folder has no git repository.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_test_support::FakeWatcher;
use sprig_ui::{
    DiffContent, DiffView, DiskNotice, DocumentView, FileWatcher, WorkspaceView,
    diff_view::DIFF_UPDATE_DEBOUNCE, strings,
};
use sprig_workspace::{DiffTarget, FsEvent, Recursion, TreeSession};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// The text of `doc.md` at the start.
const TEXT: &str = "line0\nline1\nline2\nline3\n";

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
}

/// Open a workspace with `doc.md` and `docs/a.md`, watched by a fake
/// watcher, and open `doc.md` in a split (so the editor exists).
fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), TEXT).unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs/a.md"), "a").unwrap();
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
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let root = fs::canonicalize(dir.path()).unwrap();
    let flow = Flow {
        _dir: dir,
        handle,
        view,
        root,
        watcher,
    };
    flow.open_file(flow.path(), cx);
    flow.keys("cmd-e", cx);
    flow
}

impl Flow {
    fn path(&self) -> PathBuf {
        self.root.join("doc.md")
    }

    fn open_file(&self, path: PathBuf, cx: &mut TestAppContext) {
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
    }

    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    /// The fake watcher reports `events`, as FSEvents would.
    fn send(&self, events: Vec<FsEvent>, cx: &mut TestAppContext) {
        self.watcher.send(events);
        self.draw(cx);
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let bounds = self
            .visual(cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        self.visual(cx)
            .simulate_click(bounds.center(), gpui::Modifiers::none());
        self.draw(cx);
    }

    fn answer(&self, button: &str, cx: &mut TestAppContext) {
        cx.simulate_prompt_answer(button);
        self.draw(cx);
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        self.visual(cx).simulate_input(text);
        self.draw(cx);
    }

    fn editor_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    fn cursor(&self, cx: &TestAppContext) -> usize {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).selected_range().start
        })
    }

    fn set_cursor(&self, offset: usize, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(offset..offset, cx)
        });
        self.draw(cx);
    }

    fn dirty(&self, cx: &TestAppContext) -> bool {
        self.document(cx).read_with(cx, |d, _| d.is_dirty())
    }

    fn notice(&self, cx: &TestAppContext) -> Option<DiskNotice> {
        self.document(cx).read_with(cx, |d, _| d.disk_notice())
    }

    fn version(&self, cx: &TestAppContext) -> u64 {
        self.document(cx).read_with(cx, |d, _| d.version())
    }

    /// The diff view of the active tab.
    fn diff(&self, cx: &TestAppContext) -> Entity<DiffView> {
        cx.read(|cx| self.view.read(cx).diff().cloned())
            .expect("a diff tab is active")
    }

    /// The first changed line of the diff of the active tab: the old (left)
    /// and new (right) text of the first row.
    fn diff_first_lines(&self, cx: &TestAppContext) -> (String, String) {
        self.diff(cx).read_with(cx, |diff, _| {
            let model = diff.model().expect("a diff shows");
            (model.old_line(0).to_owned(), model.new_line(0).to_owned())
        })
    }

    fn mtime(&self) -> SystemTime {
        fs::metadata(self.path()).unwrap().modified().unwrap()
    }

    /// The visible tree rows, as paths relative to the root.
    fn tree_rows(&self, cx: &TestAppContext) -> Vec<PathBuf> {
        cx.read(|cx| {
            let tree = self.view.read(cx).file_tree().unwrap().read(cx);
            let model = tree.workspace().read(cx).tree();
            tree.rows()
                .iter()
                .filter_map(|row| model.relative_path(row.id))
                .collect()
        })
    }
}

/// Flow 3: another app changes the file of a clean tab. The tab reloads,
/// the cursor stays on its line, and nothing is written (F-11).
#[gpui::test]
fn clean_tab_reloads_and_keeps_the_cursor_line(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor("line0\nline1\nlin".len(), cx);
    let new = "NEW0\nline1\nline2 changed\nline3\nline4\n";
    fs::write(flow.path(), new).unwrap();
    let mtime = flow.mtime();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);

    assert_eq!(flow.editor_text(cx), new);
    assert_eq!(
        flow.cursor(cx),
        "NEW0\nline1\nlin".len(),
        "same line and column"
    );
    assert!(!flow.dirty(cx));
    assert_eq!(flow.notice(cx), None);
    assert!(!flow.shows("disk-bar", cx));
    assert_eq!(flow.mtime(), mtime, "a reload does not write");
    assert_eq!(fs::read_to_string(flow.path()).unwrap(), new);
}

/// The cursor is clamped when its line is gone after the reload.
#[gpui::test]
fn reload_clamps_the_cursor(cx: &mut TestAppContext) {
    let flow = open(cx);
    // Line 3, column 2. The new text has one line, and its "é" is two
    // bytes long: the cursor goes to line 0, column 2 (after "é").
    flow.set_cursor("line0\nline1\nline2\nli".len(), cx);
    fs::write(flow.path(), "é").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.editor_text(cx), "é");
    assert_eq!(flow.cursor(cx), "é".len());

    // Column 1 is inside "é": the cursor goes back to its start.
    flow.set_cursor(0, cx);
    fs::write(
        flow.path(),
        "x
ab
",
    )
    .unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    flow.set_cursor(1, cx);
    fs::write(
        flow.path(),
        "é
",
    )
    .unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.cursor(cx), 0);
}

/// Flow 4: the tab has unsaved changes. A bar asks; Reload asks again
/// (the changes cannot come back), then takes the file.
#[gpui::test]
fn dirty_tab_shows_the_bar_and_reload_takes_the_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    assert!(flow.dirty(cx));
    fs::write(flow.path(), "theirs\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);

    assert!(matches!(flow.notice(cx), Some(DiskNotice::Changed(_))));
    assert!(flow.shows("disk-bar", cx));
    assert_eq!(
        flow.editor_text(cx),
        format!("mine {TEXT}"),
        "no reload yet"
    );

    // Cancel keeps the text and the bar.
    flow.click("disk-reload", cx);
    assert_eq!(
        cx.pending_prompt().expect("the dialog shows").0,
        strings::discard_changes("doc.md")
    );
    flow.answer(strings::CANCEL, cx);
    assert_eq!(flow.editor_text(cx), format!("mine {TEXT}"));
    assert!(flow.shows("disk-bar", cx));

    flow.click("disk-reload", cx);
    flow.answer(strings::DISCARD, cx);
    assert_eq!(flow.editor_text(cx), "theirs\n");
    assert!(!flow.dirty(cx));
    assert!(!flow.shows("disk-bar", cx));
}

/// Flow 4: Keep Mine keeps the text, and a save then overwrites the file
/// with no alert.
#[gpui::test]
fn keep_mine_keeps_the_text_and_save_overwrites(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    fs::write(flow.path(), "theirs\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);

    flow.click("disk-keep-mine", cx);
    assert!(!flow.shows("disk-bar", cx));
    assert!(flow.dirty(cx));
    assert_eq!(fs::read_to_string(flow.path()).unwrap(), "theirs\n");
    // The same change again (another event) shows no bar.
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.notice(cx), None);

    flow.keys("cmd-s", cx);
    assert!(!cx.has_pending_prompt(), "no save-conflict alert");
    assert_eq!(
        fs::read_to_string(flow.path()).unwrap(),
        format!("mine {TEXT}")
    );
    assert!(!flow.dirty(cx));
}

/// Our own save gives watch events too: they change nothing.
#[gpui::test]
fn own_save_shows_no_bar_and_does_not_reload(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("x", cx);
    flow.keys("cmd-s", cx);
    let version = flow.version(cx);
    flow.send(
        vec![
            FsEvent::Created(flow.root.join(".doc.md.sprig-0123456789abcdef")),
            FsEvent::Renamed {
                from: flow.root.join(".doc.md.sprig-0123456789abcdef"),
                to: flow.path(),
            },
        ],
        cx,
    );
    assert_eq!(flow.version(cx), version, "no reload");
    assert_eq!(flow.notice(cx), None);
    assert_eq!(flow.cursor(cx), 1);
}

/// A `touch` (same bytes, new mtime) is not a change: no reload. The new
/// mtime is recorded, so the next event costs only a `stat`.
#[gpui::test]
fn touch_changes_nothing(cx: &mut TestAppContext) {
    let flow = open(cx);
    let version = flow.version(cx);
    let later = flow.mtime() + Duration::from_secs(5);
    fs::File::options()
        .write(true)
        .open(flow.path())
        .unwrap()
        .set_modified(later)
        .unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.version(cx), version, "no reload");
    assert_eq!(flow.notice(cx), None);
    let document = flow.document(cx);
    let known = cx.read(|cx| document.read(cx).document().unwrap().disk().unwrap().mtime);
    assert_eq!(known, later);
}

/// A deleted file: the tab shows it, keeps the text, and Save creates the
/// file again (TDD §8.3 step 6).
#[gpui::test]
fn deleted_file_shows_in_the_tab_and_save_creates_it(cx: &mut TestAppContext) {
    let flow = open(cx);
    fs::remove_file(flow.path()).unwrap();
    flow.send(vec![FsEvent::Removed(flow.path())], cx);
    assert_eq!(flow.notice(cx), Some(DiskNotice::Deleted));
    assert!(flow.shows("disk-bar", cx));
    assert!(flow.shows("tab-deleted-0", cx));
    assert_eq!(flow.editor_text(cx), TEXT, "the text stays");
    assert!(!flow.dirty(cx));
    assert!(flow.shows("save-button", cx), "Save creates the file again");
    assert!(!flow.shows("disk-save", cx), "only the title bar has Save");

    flow.click("save-button", cx);
    assert_eq!(fs::read_to_string(flow.path()).unwrap(), TEXT);
    assert_eq!(flow.notice(cx), None);
    assert!(!flow.shows("tab-deleted-0", cx));
    assert!(!flow.shows("save-button", cx));
}

/// A file that comes back with the same bytes clears the deleted state.
#[gpui::test]
fn file_that_comes_back_clears_the_deleted_state(cx: &mut TestAppContext) {
    let flow = open(cx);
    let bytes = fs::read(flow.path()).unwrap();
    fs::remove_file(flow.path()).unwrap();
    flow.send(vec![FsEvent::Removed(flow.path())], cx);
    fs::write(flow.path(), &bytes).unwrap();
    flow.send(vec![FsEvent::Created(flow.path())], cx);
    assert_eq!(flow.notice(cx), None);
    assert_eq!(flow.editor_text(cx), TEXT);
}

/// The tree follows changes by other apps (W-7); an expanded folder stays
/// expanded and the selection stays.
#[gpui::test]
fn tree_follows_changes_and_keeps_expansion(cx: &mut TestAppContext) {
    let flow = open(cx);
    let tree = cx.read(|cx| flow.view.read(cx).file_tree().cloned().unwrap());
    let docs = cx.read(|cx| {
        tree.read(cx)
            .workspace()
            .read(cx)
            .tree()
            .find(Path::new("docs"))
            .unwrap()
    });
    tree.update(cx, |tree, cx| tree.expand(docs, cx));
    flow.draw(cx);
    assert!(flow.tree_rows(cx).contains(&PathBuf::from("docs/a.md")));

    fs::write(flow.root.join("new.md"), "n").unwrap();
    fs::rename(flow.root.join("docs/a.md"), flow.root.join("docs/b.md")).unwrap();
    flow.send(
        vec![
            FsEvent::Created(flow.root.join("new.md")),
            FsEvent::Renamed {
                from: flow.root.join("docs/a.md"),
                to: flow.root.join("docs/b.md"),
            },
        ],
        cx,
    );
    let rows = flow.tree_rows(cx);
    assert!(rows.contains(&PathBuf::from("new.md")));
    assert!(
        rows.contains(&PathBuf::from("docs/b.md")),
        "docs stays expanded"
    );
    assert!(!rows.contains(&PathBuf::from("docs/a.md")));

    // A burst becomes a rescan: the folder is read again.
    fs::write(flow.root.join("docs/c.md"), "c").unwrap();
    flow.send(vec![FsEvent::Rescan(flow.root.join("docs"))], cx);
    assert!(flow.tree_rows(cx).contains(&PathBuf::from("docs/c.md")));
    assert!(tree.read_with(cx, |tree, _| tree.is_expanded(docs)));
}

/// A file outside the workspace: its folder is watched (not recursive)
/// while a tab shows the file (#54 Q2), and a change reloads it.
#[gpui::test]
fn file_outside_the_workspace_is_watched(cx: &mut TestAppContext) {
    let flow = open(cx);
    let other = tempfile::tempdir().unwrap();
    let folder = fs::canonicalize(other.path()).unwrap();
    let outside = folder.join("outside.md");
    fs::write(&outside, "old\n").unwrap();
    assert_eq!(
        flow.watcher.watched(),
        [(flow.root.clone(), Recursion::Recursive)]
    );

    flow.open_file(outside.clone(), cx);
    assert_eq!(
        flow.watcher.watched(),
        [
            (flow.root.clone(), Recursion::Recursive),
            (folder.clone(), Recursion::NonRecursive),
        ]
    );
    fs::write(&outside, "new text\n").unwrap();
    flow.send(vec![FsEvent::Modified(outside.clone())], cx);
    let document = flow.document(cx);
    let text = cx.read(|cx| document.read(cx).document().unwrap().text().to_string());
    assert_eq!(text, "new text\n");

    flow.keys("cmd-w", cx);
    assert_eq!(
        flow.watcher.watched(),
        [(flow.root.clone(), Recursion::Recursive)]
    );
}

/// An event that comes while a reload runs is not lost: the load can have
/// read the file before that change (#84 review).
#[gpui::test]
fn change_during_a_reload_is_not_lost(cx: &mut TestAppContext) {
    let flow = open(cx);
    fs::write(flow.path(), "second\n").unwrap();
    let document = flow.document(cx);
    document.update(cx, |document, cx| document.reload(cx));
    // Only the background work runs: the load reads "second", but does not
    // show it yet.
    while cx.dispatcher.tick(true) {}
    fs::write(flow.path(), "third version\n").unwrap();
    document.update(cx, |document, cx| document.check_disk(cx));
    flow.draw(cx);
    assert_eq!(flow.editor_text(cx), "third version\n");
    assert_eq!(flow.notice(cx), None);
}

/// The other app takes its change back while the bar shows: the bar goes
/// away, and the unsaved changes stay (#84 review).
#[gpui::test]
fn change_taken_back_removes_the_bar(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    let before = fs::read(flow.path()).unwrap();
    let mtime = flow.mtime();
    fs::write(flow.path(), "theirs\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert!(flow.shows("disk-bar", cx));

    fs::write(flow.path(), &before).unwrap();
    fs::File::options()
        .write(true)
        .open(flow.path())
        .unwrap()
        .set_modified(mtime + Duration::from_secs(5))
        .unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.notice(cx), None);
    assert!(!flow.shows("disk-bar", cx));
    assert!(flow.dirty(cx));
    assert_eq!(flow.editor_text(cx), format!("mine {TEXT}"));
}

/// A read-only document (not UTF-8, F-10) that was deleted cannot be
/// saved: no Save button (#84 review).
#[gpui::test]
fn deleted_read_only_file_has_no_save_button(cx: &mut TestAppContext) {
    let flow = open(cx);
    let latin1 = flow.root.join("latin1.md");
    fs::write(&latin1, b"caf\xe9 cr\xe8me br\xfbl\xe9e\n").unwrap();
    flow.open_file(latin1.clone(), cx);
    assert!(flow.document(cx).read_with(cx, |d, _| d.is_read_only()));
    fs::remove_file(&latin1).unwrap();
    flow.send(vec![FsEvent::Removed(latin1)], cx);
    assert_eq!(flow.notice(cx), Some(DiskNotice::Deleted));
    assert!(!flow.shows("save-button", cx));
    assert!(flow.shows("disk-bar", cx));
}

/// A batch waits for the rescan reads of the batch before it, so an older
/// listing does not remove a newer file (#84 review). The test scheduler
/// ends the read first also without the wait, so this test checks the
/// result, not the race.
#[gpui::test]
fn rescan_read_does_not_remove_a_newer_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    let tree = cx.read(|cx| flow.view.read(cx).file_tree().cloned().unwrap());
    let docs = cx.read(|cx| {
        let model = tree.read(cx).workspace().read(cx).tree();
        model.find(Path::new("docs")).unwrap()
    });
    tree.update(cx, |tree, cx| tree.expand(docs, cx));
    flow.draw(cx);

    tree.update(cx, |tree, cx| {
        tree.apply_batch(vec![FsEvent::Rescan(flow.root.join("docs"))], cx)
    });
    // Run until the rescan read runs, then let it read: no "x.md" yet.
    while !tree.read_with(cx, |tree, _| tree.is_reading(docs)) {
        assert!(cx.dispatcher.tick(false), "the rescan starts");
    }
    while cx.dispatcher.tick(true) {}
    fs::write(flow.root.join("docs/x.md"), "x").unwrap();
    tree.update(cx, |tree, cx| {
        tree.apply_batch(vec![FsEvent::Created(flow.root.join("docs/x.md"))], cx)
    });
    flow.draw(cx);
    assert!(flow.tree_rows(cx).contains(&PathBuf::from("docs/x.md")));
}

/// A file created while a folder is first read (an expand) shows: the
/// folder is read again (#84 review).
#[gpui::test]
fn file_created_during_an_expand_shows(cx: &mut TestAppContext) {
    let flow = open(cx);
    let tree = cx.read(|cx| flow.view.read(cx).file_tree().cloned().unwrap());
    let docs = cx.read(|cx| {
        let model = tree.read(cx).workspace().read(cx).tree();
        model.find(Path::new("docs")).unwrap()
    });
    tree.update(cx, |tree, cx| tree.expand(docs, cx));
    // The read of the folder runs, but its result is not set yet.
    while cx.dispatcher.tick(true) {}
    assert!(tree.read_with(cx, |tree, _| tree.is_reading(docs)));
    fs::write(flow.root.join("docs/y.md"), "y").unwrap();
    tree.update(cx, |tree, cx| {
        tree.apply_batch(vec![FsEvent::Created(flow.root.join("docs/y.md"))], cx)
    });
    flow.draw(cx);
    assert!(flow.tree_rows(cx).contains(&PathBuf::from("docs/y.md")));
}

/// A file created while a tree restore reads its folders shows: the
/// folder is read again when the restore is applied (#88).
#[gpui::test]
fn file_created_during_a_tree_restore_shows(cx: &mut TestAppContext) {
    let flow = open(cx);
    let tree = cx.read(|cx| flow.view.read(cx).file_tree().cloned().unwrap());
    tree.update(cx, |tree, cx| {
        tree.restore(
            TreeSession {
                expanded: vec![PathBuf::from("docs")],
                ..TreeSession::default()
            },
            cx,
        )
    });
    // The restore read runs, but its result is not set yet.
    while cx.dispatcher.tick(true) {}
    assert!(tree.read_with(cx, |tree, _| tree.is_restoring()));
    fs::write(flow.root.join("docs/y.md"), "y").unwrap();
    tree.update(cx, |tree, cx| {
        tree.apply_batch(vec![FsEvent::Created(flow.root.join("docs/y.md"))], cx)
    });
    flow.draw(cx);
    assert!(!tree.read_with(cx, |tree, _| tree.is_restoring()));
    let rows = flow.tree_rows(cx);
    assert!(rows.contains(&PathBuf::from("docs/a.md")), "{rows:?}");
    assert!(rows.contains(&PathBuf::from("docs/y.md")), "{rows:?}");
}

/// The tab has unsaved changes and the file changed on disk: the bar's
/// Compare opens a diff of the disk (left) and the tab text (right), with
/// no git repository. The bar stays, and nothing is written (F-11).
#[gpui::test]
fn compare_opens_the_diff_of_the_disk_and_the_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    fs::write(flow.path(), "theirs\n").unwrap();
    let mtime = flow.mtime();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    let document = flow.document(cx);

    flow.click("disk-compare", cx);
    let diff = flow.diff(cx);
    assert_eq!(
        diff.read_with(cx, |diff, _| diff.target()),
        DiffTarget::DiskToWorkingTree
    );
    assert_eq!(
        flow.diff_first_lines(cx),
        ("theirs".to_owned(), "mine line0".to_owned())
    );
    // A second Compare shows the same tab.
    let tabs = cx.read(|cx| flow.view.read(cx).tab_diffs(cx).len());
    flow.open_file(flow.path(), cx);
    flow.click("disk-compare", cx);
    assert_eq!(cx.read(|cx| flow.view.read(cx).tab_diffs(cx).len()), tabs);

    // The bar stays until Reload or Keep Mine.
    assert!(matches!(
        document.read_with(cx, |d, _| d.disk_notice()),
        Some(DiskNotice::Changed(_))
    ));
    assert!(document.read_with(cx, |d, _| d.is_dirty()));
    assert_eq!(flow.mtime(), mtime, "Compare does not write");
    assert_eq!(fs::read_to_string(flow.path()).unwrap(), "theirs\n");
    // The session does not keep the tab: its right side is unsaved text.
    // With the Compare tab active, the document tab is the active one.
    flow.open_file(flow.path(), cx);
    flow.click("disk-compare", cx);
    let session = cx.read(|cx| flow.view.read(cx).session(cx));
    assert!(session.tabs.iter().all(|tab| tab.diff.is_none()));
    assert_eq!(
        session.active_tab.map(|ix| session.tabs[ix].path.clone()),
        Some(flow.path())
    );
    // No line endings or encoding note: the disk and the tab are LF UTF-8.
    assert!(!flow.shows("diff-format-note", cx));

    // A closed Compare tab does not go on the ⌘⇧T stack.
    flow.keys("cmd-w", cx);
    assert!(cx.read(|cx| flow.view.read(cx).tab_diffs(cx).is_empty()));
    flow.keys("cmd-shift-t", cx);
    assert!(cx.read(|cx| flow.view.read(cx).tab_diffs(cx).is_empty()));
}

/// Compare shows a note when the file on disk has other line endings
/// than the tab: the diff of the decoded text cannot show them.
#[gpui::test]
fn compare_notes_other_line_endings_on_disk(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    fs::write(flow.path(), format!("mine {TEXT}").replace('\n', "\r\n")).unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    flow.click("disk-compare", cx);

    let diff = flow.diff(cx);
    assert!(matches!(
        diff.read_with(cx, |diff, _| diff.content().clone()),
        DiffContent::NoChanges
    ));
    let note = diff.read_with(cx, |diff, _| diff.format_note().cloned());
    assert!(note.is_some_and(|note| note.contains(strings::LINE_ENDING_CRLF)));
    assert!(flow.shows("diff-format-note", cx));
}

/// The diff follows a second change on disk and an edit in the tab. After
/// Reload, the two sides are the same.
#[gpui::test]
fn compare_follows_the_disk_and_the_tab(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.set_cursor(0, cx);
    flow.type_text("mine ", cx);
    fs::write(flow.path(), "theirs\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    flow.click("disk-compare", cx);
    let diff = flow.diff(cx);

    // A second change on disk: the left side follows.
    fs::write(flow.path(), "theirs again\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(
        flow.diff_first_lines(cx),
        ("theirs again".to_owned(), "mine line0".to_owned())
    );

    // An edit in the tab: the right side follows after the debounce.
    flow.open_file(flow.path(), cx);
    flow.set_cursor(0, cx);
    flow.type_text("more ", cx);
    cx.executor().advance_clock(DIFF_UPDATE_DEBOUNCE);
    flow.draw(cx);
    let new_line = diff.read_with(cx, |diff, _| {
        diff.model().expect("a diff shows").new_line(0).to_owned()
    });
    assert_eq!(new_line, "more mine line0");

    // Reload takes the file: disk and tab are the same.
    flow.click("disk-reload", cx);
    flow.answer(strings::DISCARD, cx);
    assert!(!flow.shows("disk-bar", cx));
    assert!(matches!(
        diff.read_with(cx, |diff, _| diff.content().clone()),
        DiffContent::NoChanges
    ));
}

/// A reload puts the text in the focused editor with no `Change` event,
/// but gpui-base starts the cursor blink again: "Idle" goes, as the blink
/// comes back (#174 review).
#[gpui::test]
fn a_reload_removes_idle(cx: &mut TestAppContext) {
    use sprig_ui::idle::CURSOR_BLINK_IDLE_TIMEOUT;

    let flow = open(cx);
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, _| window.activate_window())
    })
    .unwrap();
    let document = flow.document(cx);
    document.update_in(&mut flow.visual(cx), |document, window, cx| {
        document.focus(window, cx)
    });
    flow.set_cursor(0, cx);
    cx.executor().advance_clock(CURSOR_BLINK_IDLE_TIMEOUT);
    flow.draw(cx);
    assert!(flow.shows("status-idle", cx));

    // The cursor stays at 0: no cursor move starts the time again.
    fs::write(flow.path(), "new text\n").unwrap();
    flow.send(vec![FsEvent::Modified(flow.path())], cx);
    assert_eq!(flow.cursor(cx), 0);
    assert!(!flow.shows("status-idle", cx));
    cx.executor().advance_clock(CURSOR_BLINK_IDLE_TIMEOUT);
    flow.draw(cx);
    assert!(flow.shows("status-idle", cx));
}
