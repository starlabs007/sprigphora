//! Git gutter marks in the editor (issue #125, G-4, TDD §9.6): marks after
//! open, after typing and the debounce, a base change (stage, commit),
//! the base is the index (else `HEAD`), and no marks or strip for an
//! untracked file, an ignored file, a file in no repository, or Read mode.
//! Revert of a hunk (issue #152, G-14): from the popover of a mark and from
//! Edit ▸ Revert Change at Cursor, one undo step, nothing written before ⌘S,
//! and CRLF kept.
//! The fake git backend reads nothing and runs nothing; no test writes to
//! the work tree (F-11).

use std::{fs, ops::Range, path::PathBuf, sync::Arc};

use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use gpui_base::input::{GutterColumn, InputHit, InputHitArea};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_diff::MarkKind;
use sprig_git::{BlobRev, Change, EntryKind, RepoId, RepoStatus, StatusEntry};
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    DocumentView, FileWatcher, Git, SettingsStore, WorkspaceView,
    actions::RevertHunk,
    git_gutter::{GUTTER_DIFF_DEBOUNCE, GitGutter},
    hunk_popover::{POPOVER_SELECTOR, REVERT_SELECTOR},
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

/// Smoke 9.20 (#164): when the last mark goes (`git add`), the strip keeps
/// its width, so the text does not move left.
#[gpui::test]
fn the_text_does_not_move_when_the_last_mark_goes(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    assert!(!flow.marks(cx).is_empty());
    let before = flow.text_left(0, cx);
    let repo = flow.repo().clone();
    flow.git
        .set_blob(&repo, BlobRev::Index, "doc.md", Some(FILES[1].1.as_bytes()));
    flow.index_changed(cx);
    flow.draw(cx);
    assert!(flow.marks(cx).is_empty(), "the last mark is gone");
    assert_eq!(flow.text_left(0, cx), before, "the text does not move");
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

impl Flow {
    /// gpui sends focus events (the editor's Blur) only in an active window.
    fn activate(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, _| window.activate_window())
                .unwrap()
        });
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    /// Open `doc.md` in the editor with `index` as its base.
    fn open_doc_with_index(&self, index: &str, cx: &mut TestAppContext) {
        self.set_doc_index(index);
        self.open_in_editor("doc.md", cx);
    }

    /// A window point on the git mark strip, beside editor line `line`.
    fn mark_point(&self, line: usize, cx: &TestAppContext) -> gpui::Point<gpui::Pixels> {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document
                .read(cx)
                .editor()
                .expect("the editor exists")
                .read(cx);
            let row = editor.row_bounds(line).expect("the line shows");
            let y = row.center().y;
            // The strip is a few pixels wide, somewhere in the gutter.
            (0..(row.size.width / px(1.)) as i32)
                .map(|x| point(row.origin.x + px(x as f32), y))
                .find(|at| {
                    matches!(
                        editor.hit_test(*at),
                        Some(InputHit {
                            area: InputHitArea::Gutter {
                                column: Some(GutterColumn::Decorations),
                                ..
                            },
                            ..
                        })
                    )
                })
                .expect("the strip shows")
        })
    }

    /// The x of the left edge of the text of editor line `line`: the first
    /// point of its row where a click hits the text.
    fn text_left(&self, line: usize, cx: &TestAppContext) -> gpui::Pixels {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document
                .read(cx)
                .editor()
                .expect("the editor exists")
                .read(cx);
            let row = editor.row_bounds(line).expect("the line shows");
            let y = row.center().y;
            (0..(row.size.width / px(1.)) as i32)
                .map(|x| row.origin.x + px(x as f32))
                .find(|x| {
                    matches!(
                        editor.hit_test(point(*x, y)),
                        Some(InputHit {
                            area: InputHitArea::Text { .. },
                            ..
                        })
                    )
                })
                .expect("the text shows")
        })
    }

    /// A window point in gutter column `column`, beside editor line `line`.
    fn gutter_point(
        &self,
        line: usize,
        column: GutterColumn,
        cx: &TestAppContext,
    ) -> gpui::Point<gpui::Pixels> {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document
                .read(cx)
                .editor()
                .expect("the editor exists")
                .read(cx);
            let row = editor.row_bounds(line).expect("the line shows");
            (0..(row.size.width / px(1.)) as i32)
                .map(|x| point(row.origin.x + px(x as f32), row.center().y))
                .find(|at| {
                    matches!(
                        editor.hit_test(*at),
                        Some(InputHit {
                            area: InputHitArea::Gutter { column: Some(found), .. },
                            ..
                        }) if found == column
                    )
                })
                .expect("the column shows")
        })
    }

    fn click_at(&self, at: gpui::Point<gpui::Pixels>, cx: &mut TestAppContext) {
        self.visual(cx).simulate_click(at, Modifiers::none());
        self.draw(cx);
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let bounds = self
            .visual(cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        self.click_at(bounds.center(), cx);
    }

    fn popover_shows(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        let open = cx.read(|cx| document.read(cx).hunk_popover().is_some());
        assert_eq!(
            open,
            self.visual(cx).debug_bounds(POPOVER_SELECTOR).is_some()
        );
        open
    }

    /// Put the cursor at the start of editor line `line`.
    fn cursor_to_line(&self, line: usize, cx: &mut TestAppContext) {
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned().unwrap());
        editor.update(cx, |editor, cx| {
            let offset = editor.text().line_to_byte_idx(line, ropey::LineType::LF);
            editor.set_selected_range(offset..offset, cx);
        });
        self.draw(cx);
    }

    fn revert_at_cursor(&self, cx: &mut TestAppContext) {
        cx.dispatch_action(self.handle, RevertHunk);
        self.draw(cx);
    }

    fn is_dirty(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).is_dirty())
    }

    fn doc_on_disk(&self) -> Vec<u8> {
        fs::read(self.root.join("doc.md")).unwrap()
    }
}

#[gpui::test]
fn a_click_on_a_mark_shows_the_base_lines_and_revert_puts_them_back(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // Active: a click on Revert must not blur the editor and close the
    // popover first.
    flow.activate(cx);
    flow.open_in_editor("doc.md", cx);
    assert!(!flow.popover_shows(cx));
    flow.click_at(flow.mark_point(1, cx), cx);
    assert!(flow.popover_shows(cx));
    let document = flow.document(cx);
    let hunk = cx.read(|cx| document.read(cx).hunk_popover().unwrap().hunk().clone());
    assert_eq!(hunk.kind, MarkKind::Modified);
    assert_eq!(hunk.old_text, "two\n");

    flow.click(REVERT_SELECTOR, cx);
    assert!(!flow.popover_shows(cx));
    assert_eq!(flow.text(cx), DOC_INDEX);
    assert!(flow.is_dirty(cx), "the tab is dirty (#152 OQ-2)");
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
    flow.draw(cx);
    assert!(flow.marks(cx).is_empty());
}

#[gpui::test]
fn a_click_on_text_or_esc_closes_the_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    flow.click_at(flow.mark_point(1, cx), cx);
    assert!(flow.popover_shows(cx));
    flow.keys("escape", cx);
    assert!(!flow.popover_shows(cx));

    flow.click_at(flow.mark_point(1, cx), cx);
    assert!(flow.popover_shows(cx));
    let document = flow.document(cx);
    let text_point = cx.read(|cx| {
        let editor = document.read(cx).editor().unwrap().read(cx);
        editor.text_bounds().unwrap().origin + point(px(1.), px(1.))
    });
    flow.click_at(text_point, cx);
    assert!(!flow.popover_shows(cx));
    assert_eq!(flow.text(cx), FILES[1].1, "no revert");
}

#[gpui::test]
fn a_scroll_closes_the_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // Long enough to scroll.
    let tail = "more\n".repeat(200);
    fs::write(flow.root.join("doc.md"), format!("{}{tail}", FILES[1].1)).unwrap();
    flow.open_doc_with_index(&format!("{DOC_INDEX}{tail}"), cx);
    flow.click_at(flow.mark_point(1, cx), cx);
    assert!(flow.popover_shows(cx));
    let pane = flow.visual(cx).debug_bounds("editor-pane").unwrap();
    flow.visual(cx).simulate_event(gpui::ScrollEvent {
        position: pane.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..gpui::ScrollEvent::default()
    });
    flow.draw(cx);
    assert!(!flow.popover_shows(cx));
    assert_eq!(flow.text(cx), format!("{}{tail}", FILES[1].1), "no revert");
}

#[gpui::test]
fn a_click_on_an_equal_line_shows_no_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    // Line 0 has no mark, but the strip is there.
    let at = flow.mark_point(0, cx);
    flow.click_at(at, cx);
    assert!(!flow.popover_shows(cx));
}

#[gpui::test]
fn revert_at_cursor_removes_an_added_hunk(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_doc_with_index("one\nTWO\n", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Added, 8..14)]);
    flow.cursor_to_line(2, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nTWO\n");
}

#[gpui::test]
fn revert_at_cursor_puts_back_deleted_lines(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // `zero` was removed above `TWO`, `four` below the last line.
    flow.open_doc_with_index("one\nzero\nTWO\nthree\nfour\n", cx);
    assert_eq!(
        flow.marks(cx),
        vec![(MarkKind::Deleted, 4..4), (MarkKind::Deleted, 14..14)]
    );
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nzero\nTWO\nthree\n");
    // The line below the last line.
    flow.cursor_to_line(4, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nzero\nTWO\nthree\nfour\n");
}

#[gpui::test]
fn revert_at_cursor_off_a_hunk_does_nothing(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    flow.cursor_to_line(0, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), FILES[1].1);
    assert!(!flow.is_dirty(cx));
}

#[gpui::test]
fn a_revert_in_the_debounce_uses_the_text_of_now(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let diffs = flow.diffs(cx);
    flow.type_text("new\n", cx);
    // `TWO` is now line 2; the last diff had it on line 1.
    flow.cursor_to_line(2, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.diffs(cx), diffs, "in the debounce");
    assert_eq!(flow.text(cx), "new\none\ntwo\nthree\n");
}

#[gpui::test]
fn one_undo_gives_the_old_buffer_back(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_doc_with_index("one\nzero\ntwo\nthree\nfour\n", cx);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nzero\ntwo\nthree\n");
    flow.keys("cmd-z", cx);
    assert_eq!(flow.text(cx), FILES[1].1);
}

#[gpui::test]
fn nothing_is_written_until_save(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    let before = disk_of(&flow.root, &FILES);
    flow.open_in_editor("doc.md", cx);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), DOC_INDEX);
    assert_eq!(disk_of(&flow.root, &FILES), before, "F-11");
    assert!(flow.git.write_calls().is_empty(), "no git write");
    flow.keys("cmd-s", cx);
    assert_eq!(flow.doc_on_disk(), DOC_INDEX.as_bytes());
    assert!(!flow.is_dirty(cx));
}

#[gpui::test]
fn a_crlf_file_keeps_crlf_in_the_reverted_lines(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    fs::write(flow.root.join("doc.md"), "one\r\nTWO\r\nthree\r\n").unwrap();
    flow.open_doc_with_index("one\r\ntwo\r\nthree\r\n", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    flow.keys("cmd-s", cx);
    assert_eq!(flow.doc_on_disk(), b"one\r\ntwo\r\nthree\r\n");
}

#[gpui::test]
fn a_crlf_file_with_an_lf_base_keeps_crlf(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // `core.autocrlf`: the index has LF, the work tree CRLF.
    fs::write(flow.root.join("doc.md"), "one\r\nTWO\r\nthree\r\n").unwrap();
    flow.open_doc_with_index(DOC_INDEX, cx);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    flow.keys("cmd-s", cx);
    assert_eq!(flow.doc_on_disk(), b"one\r\ntwo\r\nthree\r\n");
}

#[gpui::test]
fn revert_hunk_is_enabled_only_with_marks(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    let available = |flow: &Flow, cx: &mut TestAppContext| {
        cx.update(|cx| {
            flow.handle
                .update(cx, |_, window, cx| {
                    window.is_action_available(&RevertHunk, cx)
                })
                .unwrap()
        })
    };
    flow.open_in_editor("doc.md", cx);
    assert!(available(&flow, cx));
    flow.open_in_editor("new.md", cx);
    assert!(!available(&flow, cx), "untracked: no marks");
}

#[gpui::test]
fn a_revert_just_after_a_new_base_uses_the_new_base(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    // Before the base changes: this runs the executor.
    flow.cursor_to_line(1, cx);
    let diffs = flow.diffs(cx);
    // `zero` comes in above `one` in the index: the old hunk (base line 1)
    // is now line 2 of the base (#162 review).
    let index = "zero\none\ntwo\nthree\n";
    flow.set_doc_index(index);
    flow.watcher
        .send(vec![FsEvent::Modified(flow.root.join(".git/index"))]);
    let gutter = flow.gutter(cx);
    // Step until the new base is set, before its diff ends.
    while cx.read(|cx| gutter.read(cx).base() != Some(index)) {
        assert!(cx.executor().tick(), "the base is read");
    }
    assert_eq!(
        flow.diffs(cx),
        diffs,
        "the diff of the new base did not end"
    );
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), DOC_INDEX);
}

#[gpui::test]
fn the_find_bar_takes_the_focus_and_closes_the_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.activate(cx);
    flow.open_in_editor("doc.md", cx);
    flow.click_at(flow.mark_point(1, cx), cx);
    assert!(flow.popover_shows(cx));
    flow.keys("cmd-f", cx);
    assert!(!flow.popover_shows(cx));
}

#[gpui::test]
fn a_second_click_on_the_same_pixel_keeps_the_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    let at = flow.mark_point(1, cx);
    flow.click_at(at, cx);
    assert!(flow.popover_shows(cx));
    flow.click_at(at, cx);
    assert!(
        flow.popover_shows(cx),
        "the new popover stays (#162 review)"
    );
}

#[gpui::test]
fn a_revert_at_the_last_line_gives_the_final_newline_of_the_base(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    // The buffer has no final newline; the base has one more line. A line
    // with its "\n" and one without are not equal lines, so the last line
    // is a modified hunk, not a deleted one (#162 review).
    fs::write(flow.root.join("doc.md"), "one\nTWO").unwrap();
    flow.open_doc_with_index("one\nTWO\nthree\n", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..7)]);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nTWO\nthree\n");
}

#[gpui::test]
fn a_revert_at_the_last_line_removes_a_final_newline_that_the_base_has_not(
    cx: &mut TestAppContext,
) {
    let flow = open(true, cx);
    fs::write(flow.root.join("doc.md"), "one\nTWO\n").unwrap();
    flow.open_doc_with_index("one\nTWO", cx);
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 4..8)]);
    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "one\nTWO");
}

#[gpui::test]
fn a_click_on_the_line_number_of_a_marked_line_opens_the_popover(cx: &mut TestAppContext) {
    let flow = open(true, cx);
    flow.open_in_editor("doc.md", cx);
    flow.click_at(flow.gutter_point(1, GutterColumn::LineNumbers, cx), cx);
    assert!(flow.popover_shows(cx));
    // A line with no mark: the click only moves the cursor.
    flow.keys("escape", cx);
    flow.click_at(flow.gutter_point(0, GutterColumn::LineNumbers, cx), cx);
    assert!(!flow.popover_shows(cx));
}

/// Run git in `dir` with `args`; panic with its stderr on a failure.
fn run_git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// Smoke step 10.29 with the real git CLI: a committed CRLF file, a change
/// of line 2, a revert and ⌘S give the committed bytes back, and
/// `git diff` shows no change.
#[gpui::test]
fn a_reverted_crlf_file_saves_the_committed_bytes_with_real_git(cx: &mut TestAppContext) {
    const CRLF: &[u8] = b"a\r\nb\r\n";
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let hooks = root.join("no-hooks");
    fs::create_dir_all(&hooks).unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&work, &["init", "-q", "-b", "main"]);
    // The user's own config must not change the test: identity, no
    // signing, no hooks, no line ending conversion.
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", hooks.to_str().unwrap()),
        ("core.autocrlf", "false"),
    ] {
        run_git(&work, &["config", key, value]);
    }
    let file = work.join("crlf.md");
    fs::write(&file, CRLF).unwrap();
    run_git(&work, &["add", "crlf.md"]);
    run_git(&work, &["commit", "-q", "-m", "crlf"]);

    let git_path = sprig_git::find_git(&sprig_git::FindOptions::new(None)).expect("git");
    let watcher = FakeWatcher::new();
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: None,
                default_settings: None,
                session: None,
            },
            cx,
        );
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(Arc::new(sprig_git::CliGitBackend::new(git_path))));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![work.clone()], cx));
    let flow = Flow {
        _dir: dir,
        settings: tempfile::tempdir().unwrap(),
        handle,
        view,
        root: work.clone(),
        watcher,
        git: Arc::new(FakeGitBackend::new()),
        repo: None,
    };
    flow.draw(cx);
    flow.open_in_editor("crlf.md", cx);

    // Change line 2 (`b` → `bX`), then save it, so the status and the
    // marks see the change on disk too.
    flow.cursor_to_line(1, cx);
    flow.keys("end", cx);
    flow.type_text("X", cx);
    flow.keys("cmd-s", cx);
    flow.watcher.send(vec![FsEvent::Modified(file.clone())]);
    cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(fs::read(&file).unwrap(), b"a\r\nbX\r\n", "saved with CRLF");
    assert_eq!(flow.marks(cx), vec![(MarkKind::Modified, 2..5)]);

    flow.cursor_to_line(1, cx);
    flow.revert_at_cursor(cx);
    assert_eq!(flow.text(cx), "a\nb\n");
    flow.keys("cmd-s", cx);
    assert_eq!(fs::read(&file).unwrap(), CRLF);
    let diff = run_git(&work, &["diff", "--stat", "--", "crlf.md"]);
    assert!(
        diff.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&diff.stdout)
    );
}
