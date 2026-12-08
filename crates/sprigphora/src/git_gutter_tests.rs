//! Git gutter marks in the editor (issue #125, G-4, TDD §9.6): marks after
//! open, after typing and the debounce, a base change (stage, commit),
//! the base is the index (else `HEAD`), and no marks or strip for an
//! untracked file, an ignored file, a file in no repository, or Read mode.
//! The fake git backend reads nothing and runs nothing; no test writes to
//! the work tree (F-11).

use std::{fs, ops::Range, path::PathBuf, sync::Arc};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_diff::MarkKind;
use sprig_git::{BlobRev, Change, EntryKind, RepoId, RepoStatus, StatusEntry};
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    DocumentView, FileWatcher, Git, SettingsStore, WorkspaceView,
    git_gutter::{GUTTER_DIFF_DEBOUNCE, GitGutter},
};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, open_folders, open_workspace_window},
    search_flow_tests::disk_of,
};

/// The files of the workspace.
const FILES: [(&str, &str); 5] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("doc.md", "one\nTWO\nthree\n"),
    ("head.md", "alpha\nbeta\n"),
    ("new.md", "New\n"),
    ("ignored.md", "Ignored\n"),
];

/// `doc.md` in the index: line 2 is `two`.
const DOC_INDEX: &str = "one\ntwo\nthree\n";

/// `doc.md` in `HEAD`: not the base while the index has the file.
const DOC_HEAD: &str = "one\n";

/// The settings file name in [`Flow::settings`].
const SETTINGS_FILE: &str = "settings.json";

/// `head.md` in `HEAD` (the index does not have it).
const HEAD_ONLY: &str = "alpha\n";

struct Flow {
    _dir: TempDir,
    /// The folder of `settings.json` (outside the workspace).
    settings: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: Option<RepoId>,
}

fn modified() -> StatusEntry {
    StatusEntry {
        path: PathBuf::from("doc.md"),
        kind: EntryKind::Ordinary {
            index: Change::Unmodified,
            worktree: Change::Modified,
            submodule: None,
        },
    }
}

fn untracked() -> StatusEntry {
    StatusEntry {
        path: PathBuf::from("new.md"),
        kind: EntryKind::Untracked,
    }
}

/// A workspace on [`FILES`]. With `repo`, the workspace is a repository
/// with a modified `doc.md` and an untracked `new.md`; else no repository
/// holds it.
fn open(repo: bool, cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let git = Arc::new(FakeGitBackend::new());
    let repo = repo.then(|| {
        let id = git.add_repo(&root);
        git.set_status(
            &id,
            RepoStatus {
                entries: vec![modified(), untracked()],
                ..RepoStatus::default()
            },
        );
        git.set_blob(&id, BlobRev::Index, "doc.md", Some(DOC_INDEX.as_bytes()));
        git.set_blob(&id, BlobRev::Head, "doc.md", Some(DOC_HEAD.as_bytes()));
        git.set_blob(&id, BlobRev::Head, "head.md", Some(HEAD_ONLY.as_bytes()));
        id
    });
    let settings = tempfile::tempdir().unwrap();
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: Some(settings.path().join(SETTINGS_FILE)),
                default_settings: None,
                session: None,
            },
            cx,
        );
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(git.clone()));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    let flow = Flow {
        _dir: dir,
        settings,
        handle,
        view,
        root,
        watcher,
        git,
        repo,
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

    /// Open `name` in its tab (Read mode).
    fn open_file(&self, name: &str, cx: &mut TestAppContext) {
        let path = self.root.join(name);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
    }

    /// Open `name` and show the editor (Read → Split).
    fn open_in_editor(&self, name: &str, cx: &mut TestAppContext) {
        self.open_file(name, cx);
        self.keys("cmd-e", cx);
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        self.draw(cx);
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn gutter(&self, cx: &TestAppContext) -> Entity<GitGutter> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).git_gutter().cloned())
            .expect("the window gives the document its git store")
    }

    fn marks(&self, cx: &TestAppContext) -> Vec<(MarkKind, Range<usize>)> {
        let gutter = self.gutter(cx);
        cx.read(|cx| gutter.read(cx).marks().to_vec())
    }

    fn editor_ranges(&self, cx: &TestAppContext) -> Vec<Range<usize>> {
        let gutter = self.gutter(cx);
        cx.read(|cx| gutter.read(cx).editor_ranges(cx))
    }

    fn has_collections(&self, cx: &TestAppContext) -> bool {
        let gutter = self.gutter(cx);
        cx.read(|cx| gutter.read(cx).has_collections())
    }

    fn diffs(&self, cx: &TestAppContext) -> usize {
        let gutter = self.gutter(cx);
        cx.read(|cx| gutter.read(cx).diffs_applied())
    }

    fn text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    fn repo(&self) -> &RepoId {
        self.repo.as_ref().expect("the workspace is a repository")
    }

    /// Write `settings.json` and load it.
    fn write_settings(&self, text: &str, cx: &mut TestAppContext) {
        fs::write(self.settings.path().join(SETTINGS_FILE), text).unwrap();
        cx.update(SettingsStore::reload).detach();
        self.draw(cx);
    }

    fn blobs(&self) -> usize {
        self.git.blob_calls()
    }

    /// Set the index version of `doc.md`.
    fn set_doc_index(&self, text: &str) {
        self.git
            .set_blob(self.repo(), BlobRev::Index, "doc.md", Some(text.as_bytes()));
    }

    /// The index changed: the watcher sees `.git/index`.
    fn index_changed(&self, cx: &mut TestAppContext) {
        self.watcher
            .send(vec![FsEvent::Modified(self.root.join(".git/index"))]);
        self.draw(cx);
    }
}

#[gpui::test]
fn marks_show_after_open(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    assert!(flow.has_collections(cx));
    // `TWO` (bytes 4..8) against the index, not against `HEAD`.
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    assert_eq!(flow.editor_ranges(cx), vec![4..8]);
    let gutter = flow.gutter(cx);
    assert_eq!(cx.read(|cx| gutter.read(cx).ruler_len(cx)), 1);
}

#[gpui::test]
fn marks_follow_typing_after_the_debounce(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let diffs = flow.diffs(cx);
    flow.type_text("new\n", cx);
    assert_eq!(flow.text(cx), "new\none\nTWO\nthree\n");
    // Before the debounce: no diff, but the editor moved the mark.
    assert_eq!(flow.diffs(cx), diffs, "the debounce runs");
    assert_eq!(flow.editor_ranges(cx), vec![8..12]);

    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(flow.diffs(cx), diffs + 1);
    assert_eq!(
        flow.marks(cx),
        vec![(MarkKind::Added, 0..4), (MarkKind::Modified, 8..12)]
    );
}

#[gpui::test]
fn a_diff_of_an_older_text_is_dropped(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let diffs = flow.diffs(cx);
    flow.type_text("a", cx);
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE / 2);
    flow.draw(cx);
    flow.type_text("\n", cx);
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE / 2);
    flow.draw(cx);
    assert_eq!(flow.diffs(cx), diffs, "the first diff did not run");
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
    flow.draw(cx);
    // One diff, of the last text: `a\n` is a new line.
    assert_eq!(flow.diffs(cx), diffs + 1);
    assert_eq!(
        flow.marks(cx),
        vec![(MarkKind::Added, 0..2), (MarkKind::Modified, 6..10)]
    );
}

#[gpui::test]
fn a_new_base_updates_the_marks(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    // `git add doc.md`: the index has the file as it is, the status has
    // a staged change.
    let repo = flow.repo().clone();
    flow.git
        .set_blob(&repo, BlobRev::Index, "doc.md", Some(FILES[1].1.as_bytes()));
    let mut staged = modified();
    staged.kind = EntryKind::Ordinary {
        index: Change::Modified,
        worktree: Change::Unmodified,
        submodule: None,
    };
    flow.git.set_status(
        &repo,
        RepoStatus {
            entries: vec![staged, untracked()],
            ..RepoStatus::default()
        },
    );
    flow.index_changed(cx);
    assert!(flow.marks(cx).is_empty(), "staged lines have no marks");
    assert!(flow.has_collections(cx), "the strip stays");
}

#[gpui::test]
fn a_new_index_with_an_equal_status_updates_the_marks(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    // `git add -p` of a file that stays `MM`: the status does not change,
    // the index does (#138 review).
    flow.set_doc_index(FILES[1].1);
    let jobs = flow.git.status_calls();
    flow.index_changed(cx);
    assert!(flow.git.status_calls() > jobs, "the status ran");
    assert!(flow.marks(cx).is_empty());
}

#[gpui::test]
fn an_equal_base_does_not_diff_again(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let (blobs, diffs) = (flow.blobs(), flow.diffs(cx));
    flow.index_changed(cx);
    assert!(flow.blobs() > blobs, "the base is read again");
    assert_eq!(flow.diffs(cx), diffs);
}

#[gpui::test]
fn a_failed_read_keeps_the_marks_and_reads_again(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    flow.set_doc_index(FILES[1].1);
    flow.git.fail_next_blob("fatal: index.lock");
    flow.index_changed(cx);
    assert!(flow.has_collections(cx), "the strip stays");
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    // The next change of the git folder reads again.
    flow.index_changed(cx);
    assert!(flow.marks(cx).is_empty());
}

#[gpui::test]
fn a_hidden_editor_reads_nothing_and_updates_when_it_shows(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    // Split V → Split H → Source → Read.
    flow.keys("cmd-e cmd-e cmd-e", cx);
    let document = flow.document(cx);
    assert!(cx.read(|cx| !document.read(cx).mode().shows_editor()));
    flow.set_doc_index(FILES[1].1);
    let (blobs, diffs) = (flow.blobs(), flow.diffs(cx));
    flow.index_changed(cx);
    assert_eq!(flow.blobs(), blobs, "no base read in Read mode");
    assert_eq!(flow.diffs(cx), diffs);
    // Read → Split V.
    flow.keys("cmd-e", cx);
    assert!(flow.blobs() > blobs);
    assert!(flow.marks(cx).is_empty(), "the new base shows");
}

#[gpui::test]
fn a_reload_diffs_the_new_text(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let path = flow.root.join("doc.md");
    fs::write(
        &path,
        "one
two
three
four
",
    )
    .unwrap();
    flow.watcher.send(vec![FsEvent::Modified(path)]);
    flow.draw(cx);
    assert_eq!(
        flow.text(cx),
        "one
two
three
four
",
        "the tab reloaded"
    );
    assert_eq!(flow.marks(cx), vec![(MarkKind::Added, 14..19)]);
    assert_eq!(flow.editor_ranges(cx), vec![14..19]);
}

#[gpui::test]
fn save_as_to_a_file_with_no_base_removes_the_strip(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    assert!(flow.has_collections(cx));
    flow.keys("cmd-shift-s", cx);
    assert!(cx.did_prompt_for_new_path());
    let copy = flow.root.join("copy.md");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    flow.draw(cx);
    assert!(
        !flow.has_collections(cx),
        "copy.md is in neither the index nor HEAD"
    );
}

#[gpui::test]
fn only_a_new_size_limit_reads_the_base_again(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let blobs = flow.blobs();
    flow.write_settings(r#"{ "editor": { "font_size": 15 } }"#, cx);
    assert_eq!(flow.blobs(), blobs, "another setting reads nothing");
    flow.write_settings(r#"{ "large_files": { "plain_source_mb": 2 } }"#, cx);
    assert!(flow.blobs() > blobs);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
}

#[gpui::test]
fn the_base_is_head_when_the_index_has_no_file(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("head.md", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Added, 6..11)]);
}

#[gpui::test]
fn an_untracked_file_has_no_strip(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("new.md", cx);
    assert!(!flow.has_collections(cx));
    assert_eq!(flow.git.blob_calls(), 0, "the status says untracked");
}

#[gpui::test]
fn an_ignored_file_has_no_strip(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // Not in the status, the index or `HEAD`.
    flow.open_in_editor("ignored.md", cx);
    assert!(!flow.has_collections(cx));
}

#[gpui::test]
fn a_file_in_no_repository_has_no_strip(cx: &mut TestAppContext) {
    let flow = open(false, cx);
    flow.open_in_editor("doc.md", cx);
    assert!(!flow.has_collections(cx), "no repository");
    assert!(flow.marks(cx).is_empty());
}

#[gpui::test]
fn read_mode_has_no_marks(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_file("doc.md", cx);
    let document = flow.document(cx);
    assert!(cx.read(|cx| document.read(cx).editor().is_none()));
    assert!(!flow.has_collections(cx));
    assert_eq!(flow.git.blob_calls(), 0, "no base read with no editor");
}

#[gpui::test]
fn the_gutter_writes_nothing(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    let before = disk_of(&flow.root, &FILES);
    flow.open_in_editor("doc.md", cx);
    flow.type_text("x", cx);
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
    flow.index_changed(cx);
    assert_eq!(disk_of(&flow.root, &FILES), before, "F-11");
}
