//! F-11 end-to-end test (issues #60, #109, #128; TDD §13.3 "UI level"): one
//! gpui test runs flows 1–10 of TDD §13.2 on a copy of the round-trip
//! corpus (`fixtures/roundtrip/`) in a real git repository, with the real
//! git CLI (as the app runs it). The corpus files are only opened, shown
//! in each mode, scrolled, searched, opened at a match, diffed and
//! restored, never edited. At the end every corpus file must have the same
//! bytes as the source fixture and the same modification time as after the
//! copy, and the git index must be the same. The edits of flows 2–5 go to
//! a scratch file next to the corpus. Flow 9 is the Git flow: the read
//! part (status, badges, Git panel, gutter marks, diffs) and the write
//! part (stage, unstage, commit, branch switch), which changes only the
//! scratch file and the repository.
//!
//! The test compares the full bytes, not a hash: that is a stronger check
//! with the same result.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

use gpui::{
    Action, Modifiers, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{CliGitBackend, FindOptions, RepoId, find_git};
use sprig_test_support::FakeWatcher;
use sprig_ui::{
    Badge, DiffContent, DiskNotice, DocumentView, Git, SearchPanel, SearchStatus, SplitLayout,
    ViewMode, WorkspaceView,
    actions::{CompareWithHead, ShowGitPanel, StageFile, UnstageFile},
    document_view::SCROLL_DRIVER_HOLD,
    git_gutter::{GUTTER_DIFF_DEBOUNCE, GitGutter},
    layout,
    search_panel::{ResultRow, SEARCH_DEBOUNCE, SEARCH_RESULTS_INTERVAL},
    strings,
};
use sprig_workspace::{DiffTarget, FsEvent};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders, open_workspace_window},
    search_flow_tests::{MAX_WAIT_STEPS, WAIT_STEP},
    session,
    split_flow_tests::long_text,
    tab_flow_tests::disk_state,
};

/// The folder of the corpus copy in the workspace.
const CORPUS: &str = "corpus";
/// The file that flows 2–5 edit. It is not part of the corpus.
const NOTES: &str = "notes.md";
/// The long file of flows 6 and 7. It is not part of the corpus.
const LONG: &str = "long.md";
/// The first text of [`NOTES`].
const NOTES_TEXT: &str = "line0\nline1\nline2\n";
/// Corpus files that must open read-only (TDD §13.3).
const READ_ONLY_DIR: &str = "read-only";
/// How far the test drags the split divider, in points.
const DRAG: f32 = 100.;
/// The Quick Open query of flow 8: a part of one corpus file name.
const QUICK_OPEN_QUERY: &str = "unaligned";
/// The file that [`QUICK_OPEN_QUERY`] finds, relative to the corpus.
const QUICK_OPEN_FILE: &str = "unaligned-table.md";
/// The search query of flow 8. It is the last line of the "Round trip"
/// corpus files (LF, CRLF, BOM, no final newline, many final newlines).
const SEARCH_QUERY: &str = "Last line";
/// The line (from 1) of [`SEARCH_QUERY`] in each of [`SEARCH_FILES`].
const SEARCH_LINE: usize = 8;
/// The corpus files that have [`SEARCH_QUERY`], relative to the corpus.
const SEARCH_FILES: [&str; 7] = [
    "bom-crlf.md",
    "bom-lf.md",
    "crlf-no-final-newline.md",
    "crlf.md",
    "lf.md",
    "many-final-newlines.md",
    "no-final-newline.md",
];
/// The result that flow 8 opens at its match: BOM and CRLF, so the match
/// offsets go through both. Flow 9 diffs it against `HEAD` too.
const MATCH_FILE: &str = "bom-crlf.md";
/// The branch of the test repository.
const BRANCH: &str = "main";
/// The second branch of the test repository (flow 9, #153 OQ-1): the
/// setup commits [`OTHER_NOTES_TEXT`] as the scratch file there.
const OTHER_BRANCH: &str = "other";
/// The scratch file on [`OTHER_BRANCH`].
const OTHER_NOTES_TEXT: &str = "other0\nother1\n";
/// The summary of the commit that flow 9 makes in the app.
const COMMIT_SUMMARY: &str = "Flow 9: commit the scratch file";
/// An empty hooks folder below the setup's home: the commit of the app
/// runs no hook of the user (`core.hooksPath`).
const NO_HOOKS: &str = "no-hooks";
/// Git attributes of the test repository: no line ending conversion, so a
/// user's `core.autocrlf` cannot change the corpus in the index (as the
/// `.gitattributes` of this repository does for `fixtures/roundtrip/`).
const GIT_ATTRIBUTES: &str = "* -text\n";
/// Fixed author, committer and time of the test commit, and no system
/// config: the same repository on each machine (as `sprig-git` tests).
const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("LC_ALL", "C"),
];

/// The source corpus in the repository.
fn corpus_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/roundtrip")
}

/// Copy the files below `from` to `to`, byte for byte.
fn copy_tree(from: &Path, to: &Path) {
    for relative in sprig_workspace::walk_files(from, sprig_workspace::IgnoredFiles::Include) {
        let target = to.join(&relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(from.join(&relative), target).unwrap();
    }
}

/// The workspace folder (canonical), a git repository with the corpus copy
/// and the scratch files in one commit, and the session file.
struct Setup {
    _dir: TempDir,
    root: PathBuf,
    session: PathBuf,
    /// The home folder of the setup git commands: no user config.
    home: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        copy_tree(&corpus_source(), &root.join(CORPUS));
        fs::write(root.join(NOTES), NOTES_TEXT).unwrap();
        fs::write(root.join(LONG), long_text()).unwrap();
        fs::write(root.join(".gitattributes"), GIT_ATTRIBUTES).unwrap();
        let home = dir.path().join("home");
        fs::create_dir(&home).unwrap();
        let setup = Setup {
            root: fs::canonicalize(&root).unwrap(),
            session: dir.path().join("support").join("session.json"),
            home,
            _dir: dir,
        };
        setup.git(&["init", "--quiet"]);
        // The app's commit (flow 9) reads the repository config, and the
        // user's own config has the rest: a fixed identity, no signing and
        // no hooks, as the setup commits have.
        let hooks = setup.home.join(NO_HOOKS);
        fs::create_dir(&hooks).unwrap();
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgSign", "false"),
            ("core.hooksPath", hooks.to_str().unwrap()),
        ] {
            setup.git(&["config", key, value]);
        }
        setup.git(&["add", "--all"]);
        setup.git(&["commit", "--quiet", "--message", "Corpus"]);
        // The branch of the switch in flow 9 (#153 OQ-1): git, not the
        // app, gives the scratch file other text there.
        setup.git(&["checkout", "--quiet", "-b", OTHER_BRANCH]);
        fs::write(setup.notes(), OTHER_NOTES_TEXT).unwrap();
        setup.git(&["commit", "--quiet", "--all", "--message", "Other"]);
        setup.git(&["checkout", "--quiet", BRANCH]);
        assert_eq!(fs::read_to_string(setup.notes()).unwrap(), NOTES_TEXT);
        setup
    }

    /// Run the git on `PATH` in the workspace (setup only: the app runs its
    /// own commands).
    fn git(&self, args: &[&str]) {
        self.git_output(args);
    }

    /// [`Setup::git`] that gives the standard output.
    fn git_output(&self, args: &[&str]) -> Vec<u8> {
        let output = Command::new("git")
            .current_dir(&self.root)
            .envs(GIT_ENV.iter().copied())
            .env("HOME", &self.home)
            .args(["-c", &format!("init.defaultBranch={BRANCH}")])
            .args(["-c", "commit.gpgSign=false"])
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    /// The bytes and modification time of the git index.
    fn index_state(&self) -> (Vec<u8>, SystemTime) {
        let index = self.root.join(".git").join("index");
        (
            fs::read(&index).unwrap(),
            fs::metadata(&index).unwrap().modified().unwrap(),
        )
    }

    fn corpus(&self) -> PathBuf {
        self.root.join(CORPUS)
    }

    fn notes(&self) -> PathBuf {
        self.root.join(NOTES)
    }

    /// The corpus files, relative to the corpus folder, in a fixed order.
    fn corpus_files(&self) -> Vec<PathBuf> {
        let mut files =
            sprig_workspace::walk_files(&self.corpus(), sprig_workspace::IgnoredFiles::Include);
        files.sort();
        files
    }
}

/// The app window of the test, with a fake watcher.
struct App {
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    watcher: FakeWatcher,
}

/// Start the app as `main` does (init, restore the session, one empty
/// window if none opened), with a fake watcher.
fn start(setup: &Setup, cx: &mut TestAppContext) -> App {
    let watcher = FakeWatcher::new();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: Some(setup.session.clone()),
    };
    // The real git, as `main` finds it (`init_system_git`), but before the
    // window opens: the test does not wait for the search.
    let git = find_git(&FindOptions::new(None)).expect("git is installed");
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(sprig_ui::FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(Arc::new(CliGitBackend::new(git))));
        session::restore(cx);
        if cx.windows().is_empty() {
            open_workspace_window(None, cx);
        }
    });
    cx.run_until_parked();
    let windows = cx.read(live_workspaces);
    assert_eq!(windows.len(), 1, "one window");
    let (handle, view) = windows[0].clone();
    let app = App {
        handle,
        view,
        watcher,
    };
    app.draw(cx);
    app
}

impl App {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    fn open(&self, path: PathBuf, cx: &mut TestAppContext) {
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        self.visual(cx).simulate_input(text);
        self.draw(cx);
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
            .simulate_click(bounds.center(), Modifiers::none());
        self.draw(cx);
    }

    /// Answer the open dialog with `button`.
    fn answer(&self, button: &str, cx: &mut TestAppContext) {
        cx.simulate_prompt_answer(button);
        self.draw(cx);
    }

    /// The fake watcher reports `events`, as FSEvents would.
    fn send(&self, events: Vec<FsEvent>, cx: &mut TestAppContext) {
        self.watcher.send(events);
        self.draw(cx);
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a tab is open")
    }

    fn mode(&self, cx: &TestAppContext) -> ViewMode {
        self.document(cx).read_with(cx, |d, _| d.mode())
    }

    fn dirty(&self, cx: &TestAppContext) -> bool {
        self.document(cx).read_with(cx, |d, _| d.is_dirty())
    }

    fn tabs(&self, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_documents(cx)
                .iter()
                .map(|d| d.read(cx).name())
                .collect()
        })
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

    fn cursor_to_end(&self, cx: &mut TestAppContext) {
        let end = self.editor_text(cx).len();
        self.set_cursor(end, cx);
    }

    /// The top-level rows of the file tree, as paths relative to the root.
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

    fn layout(&self, cx: &TestAppContext) -> SplitLayout {
        self.document(cx).read_with(cx, |d, _| match d.mode() {
            ViewMode::SplitHorizontal => d.horizontal_layout(),
            _ => d.vertical_layout(),
        })
    }

    fn divider(&self, cx: &TestAppContext) -> gpui::Bounds<gpui::Pixels> {
        self.visual(cx)
            .debug_bounds("split-divider")
            .expect("the divider shows")
    }

    fn search_panel(&self, cx: &TestAppContext) -> Entity<SearchPanel> {
        cx.read(|cx| self.view.read(cx).search_panel().cloned())
            .expect("a folder is open")
    }

    fn search_status(&self, cx: &TestAppContext) -> SearchStatus {
        let panel = self.search_panel(cx);
        cx.read(|cx| panel.read(cx).status().clone())
    }

    /// Wait for the search threads to end, and let the panel take their
    /// results.
    fn wait_for_search(&self, cx: &mut TestAppContext) {
        let panel = self.search_panel(cx);
        for _ in 0..MAX_WAIT_STEPS {
            cx.executor().advance_clock(SEARCH_RESULTS_INTERVAL);
            self.draw(cx);
            if !cx.read(|cx| panel.read(cx).is_busy()) {
                return;
            }
            std::thread::sleep(WAIT_STEP);
        }
        panic!("the search did not end");
    }

    /// Each file with search results (relative to the root) and its line
    /// numbers.
    fn search_results(&self, cx: &TestAppContext) -> Vec<(PathBuf, Vec<usize>)> {
        let panel = self.search_panel(cx);
        cx.read(|cx| {
            panel
                .read(cx)
                .results()
                .iter()
                .map(|file| {
                    let lines = file.lines.iter().map(|line| line.number).collect();
                    (file.path.clone(), lines)
                })
                .collect()
        })
    }

    /// The selected text of the editor of the active tab.
    fn selected_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            let editor = editor.read(cx);
            editor.text().to_string()[editor.selected_range()].to_owned()
        })
    }

    /// The query of the find bar of the active tab, if the bar is open.
    fn find_query(&self, cx: &TestAppContext) -> Option<String> {
        let document = self.document(cx);
        cx.read(|cx| {
            let bar = document.read(cx).find_bar()?;
            Some(bar.read(cx).query().text.clone())
        })
    }
}

impl App {
    /// Draw until the git store has no job (real git runs on the
    /// background executor).
    fn wait_for_git(&self, cx: &mut TestAppContext) {
        let store = cx.read(|cx| self.view.read(cx).git().clone());
        for _ in 0..MAX_WAIT_STEPS {
            self.draw(cx);
            let idle = cx.read(|cx| {
                let store = store.read(cx);
                !store.is_busy() && !store.is_discovering()
            });
            if idle {
                return;
            }
            std::thread::sleep(WAIT_STEP);
        }
        panic!("git did not end");
    }

    fn badge(&self, path: &Path, cx: &TestAppContext) -> Option<Badge> {
        cx.read(|cx| self.view.read(cx).git().read(cx).badge(path))
    }

    /// The rows of the Git panel, as their text.
    fn git_rows(&self, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let panel = self.view.read(cx).git_panel().read(cx);
            (0..panel.rows().len())
                .filter_map(|ix| panel.row_text(ix))
                .collect()
        })
    }

    /// Click the row at `ix` of the Git panel list (not scrolled).
    fn click_git_row(&self, ix: usize, cx: &mut TestAppContext) {
        let mut visual = self.visual(cx);
        let list = visual.debug_bounds("git-list").expect("the list shows");
        let y = list.origin.y + px(layout::GIT_ROW_HEIGHT * (ix as f32 + 0.5));
        let x = list.origin.x + px(layout::GIT_FILE_INDENT + layout::BAR_PADDING_X + 1.);
        visual.simulate_click(point(x, y), Modifiers::none());
        self.draw(cx);
    }

    /// The diff view of the active tab, after its load.
    fn active_diff_content(&self, cx: &mut TestAppContext) -> (DiffTarget, DiffContent) {
        let diff = cx
            .read(|cx| self.view.read(cx).diff().cloned())
            .expect("a diff tab is active");
        for _ in 0..MAX_WAIT_STEPS {
            self.draw(cx);
            if !diff.read_with(cx, |d, _| {
                d.is_loading() || matches!(d.content(), DiffContent::Loading)
            }) {
                break;
            }
            std::thread::sleep(WAIT_STEP);
        }
        diff.read_with(cx, |d, _| (d.target(), d.content().clone()))
    }

    /// The gutter of the active document.
    fn gutter(&self, cx: &TestAppContext) -> Entity<GitGutter> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).git_gutter().cloned())
            .expect("the document has the git store")
    }

    /// Move the clock past the gutter debounce and draw until `done` holds
    /// for the gutter of the active document.
    fn wait_for_gutter(&self, done: impl Fn(&GitGutter) -> bool, cx: &mut TestAppContext) {
        let gutter = self.gutter(cx);
        for _ in 0..MAX_WAIT_STEPS {
            cx.executor().advance_clock(GUTTER_DIFF_DEBOUNCE);
            self.draw(cx);
            if cx.read(|cx| done(gutter.read(cx))) {
                return;
            }
            std::thread::sleep(WAIT_STEP);
        }
        panic!("the gutter did not update");
    }

    /// Draw until the writes of `repo` and the status after them end.
    fn wait_for_write(&self, repo: &RepoId, cx: &mut TestAppContext) {
        let store = cx.read(|cx| self.view.read(cx).git().clone());
        for _ in 0..MAX_WAIT_STEPS {
            self.draw(cx);
            if !cx.read(|cx| store.read(cx).is_writing(repo)) {
                self.wait_for_git(cx);
                return;
            }
            std::thread::sleep(WAIT_STEP);
        }
        panic!("the git write did not end");
    }

    /// Select the row `text` of the Git panel (the first one).
    fn select_git_row(&self, text: &str, cx: &mut TestAppContext) {
        let rows = self.git_rows(cx);
        let ix = rows
            .iter()
            .position(|r| r == text)
            .unwrap_or_else(|| panic!("no row {text:?} in {rows:?}"));
        let panel = cx.read(|cx| self.view.read(cx).git_panel().clone());
        panel.update(cx, |panel, cx| panel.select(ix, cx));
        self.draw(cx);
    }

    /// Whether the window can run `action` now (an enabled menu item).
    fn available(&self, action: &dyn Action, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.is_action_available(action, cx))
                .unwrap()
        })
    }

    fn status_branch(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).status_branch(cx))
    }

    /// Switch to `branch` with the branch picker (⌃⇧B), then send the
    /// watcher event of the scratch file, which git changed.
    fn switch_branch(&self, branch: &str, setup: &Setup, cx: &mut TestAppContext) {
        let repo = self.repo_of(&setup.notes(), cx);
        self.keys("ctrl-shift-b", cx);
        self.type_text(branch, cx);
        self.keys("enter", cx);
        self.wait_for_write(&repo, cx);
        assert!(!cx.has_pending_prompt(), "no error alert");
        self.send(vec![FsEvent::Modified(setup.notes())], cx);
        self.wait_for_git(cx);
    }

    /// The repository of the file at `path`.
    fn repo_of(&self, path: &Path, cx: &TestAppContext) -> RepoId {
        cx.read(|cx| self.view.read(cx).git().read(cx).repo_path(path))
            .expect("the file is in the repository")
            .0
    }
}

/// Flow 1: open the workspace, the tree loads, every corpus file opens in a
/// tab. The files in `read-only/` open read-only.
fn flow_1_open(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    cx.update(|cx| open_folders(vec![setup.root.clone()], cx));
    app.draw(cx);
    let rows = app.tree_rows(cx);
    for name in [CORPUS, LONG, NOTES] {
        assert!(rows.contains(&PathBuf::from(name)), "the tree shows {name}");
    }

    let files = setup.corpus_files();
    for relative in &files {
        app.open(setup.corpus().join(relative), cx);
        let document = app.document(cx);
        let read_only = relative.starts_with(READ_ONLY_DIR);
        assert_eq!(
            document.read_with(cx, |d, _| d.is_read_only()),
            read_only,
            "{} read-only",
            relative.display()
        );
    }
    assert_eq!(app.tabs(cx).len(), files.len(), "one tab per corpus file");

    // Typing and ⌘S in a read-only file change nothing.
    let read_only = files
        .iter()
        .find(|f| f.starts_with(READ_ONLY_DIR))
        .expect("the corpus has a read-only file");
    app.open(setup.corpus().join(read_only), cx);
    app.keys("cmd-e", cx);
    let text = app.editor_text(cx);
    app.cursor_to_end(cx);
    app.type_text("x", cx);
    app.keys("cmd-s", cx);
    assert_eq!(app.editor_text(cx), text);
    assert!(!app.dirty(cx));
    // Back to Read for the mode cycle of flow 6.
    app.keys("cmd-e cmd-e cmd-e", cx);
    assert_eq!(app.mode(cx), ViewMode::Read);
}

/// Flow 2: type → dirty → ⌘S → the bytes on disk equal the buffer → clean.
fn flow_2_save(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    app.open(setup.notes(), cx);
    app.keys("cmd-e", cx);
    app.cursor_to_end(cx);
    app.type_text("line3\n", cx);
    assert!(app.dirty(cx));
    app.keys("cmd-s", cx);
    assert!(!app.dirty(cx));
    assert_eq!(
        fs::read_to_string(setup.notes()).unwrap(),
        app.editor_text(cx)
    );
}

/// Flow 3: another app changes the clean file: the tab reloads and the
/// cursor stays on its line.
fn flow_3_reload(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    app.set_cursor("line0\nli".len(), cx);
    let new = "NEW0\nline1 changed\n";
    fs::write(setup.notes(), new).unwrap();
    app.send(vec![FsEvent::Modified(setup.notes())], cx);
    assert_eq!(app.editor_text(cx), new);
    assert_eq!(app.cursor(cx), "NEW0\nli".len(), "same line and column");
    assert!(!app.dirty(cx));
    assert!(!app.shows("disk-bar", cx));
}

/// Flow 4: another app changes the dirty file: the bar shows. Reload (with
/// Discard) takes the file; Keep Mine and ⌘S write our text.
fn flow_4_conflict(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    app.set_cursor(0, cx);
    app.type_text("mine ", cx);
    fs::write(setup.notes(), "theirs\n").unwrap();
    app.send(vec![FsEvent::Modified(setup.notes())], cx);
    assert!(matches!(
        app.document(cx).read_with(cx, |d, _| d.disk_notice()),
        Some(DiskNotice::Changed(_))
    ));
    assert!(app.shows("disk-bar", cx));
    app.click("disk-reload", cx);
    app.answer(strings::DISCARD, cx);
    assert_eq!(app.editor_text(cx), "theirs\n");
    assert!(!app.dirty(cx));

    app.set_cursor(0, cx);
    app.type_text("mine ", cx);
    fs::write(setup.notes(), "theirs again\n").unwrap();
    app.send(vec![FsEvent::Modified(setup.notes())], cx);
    app.click("disk-keep-mine", cx);
    assert!(!app.shows("disk-bar", cx));
    app.keys("cmd-s", cx);
    assert!(!cx.has_pending_prompt(), "no save-conflict alert");
    assert_eq!(fs::read_to_string(setup.notes()).unwrap(), "mine theirs\n");
    assert!(!app.dirty(cx));
}

/// Flow 5: close the dirty tab: the guard asks. Cancel keeps the tab; Don't
/// Save closes it and the file stays as it is.
fn flow_5_guard(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    let on_disk = fs::read(setup.notes()).unwrap();
    app.type_text("unsaved", cx);
    app.keys("cmd-w", cx);
    assert_eq!(
        cx.pending_prompt().expect("the dialog shows").0,
        strings::save_changes(NOTES)
    );
    app.answer(strings::CANCEL, cx);
    assert!(app.dirty(cx));
    assert!(app.tabs(cx).contains(&NOTES.to_owned()));

    app.keys("cmd-w", cx);
    app.answer(strings::DONT_SAVE, cx);
    assert!(!app.tabs(cx).contains(&NOTES.to_owned()));
    assert_eq!(fs::read(setup.notes()).unwrap(), on_disk);
}

/// Flow 6: every corpus tab goes through all modes (⌘E) and the swap
/// (⌥⌘E). On the long file: divider drag and the double-click reset.
fn flow_6_modes(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    for relative in setup.corpus_files() {
        app.open(setup.corpus().join(&relative), cx);
        assert_eq!(app.mode(cx), ViewMode::Read, "{}", relative.display());
        app.keys("cmd-e", cx);
        assert_eq!(app.mode(cx), ViewMode::SplitVertical);
        app.keys("alt-cmd-e alt-cmd-e cmd-e", cx);
        assert_eq!(app.mode(cx), ViewMode::SplitHorizontal);
        app.keys("cmd-e", cx);
        assert_eq!(app.mode(cx), ViewMode::Source);
        app.keys("cmd-e", cx);
        assert_eq!(app.mode(cx), ViewMode::Read);
    }

    app.open(setup.root.join(LONG), cx);
    app.keys("cmd-e", cx);
    assert_eq!(app.layout(cx), SplitLayout::VERTICAL);
    let start = app.divider(cx).center();
    let mut visual = app.visual(cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    // The first move starts the drag; the next moves resize.
    for x in [start.x + px(DRAG / 2.), start.x + px(DRAG)] {
        visual.simulate_mouse_move(point(x, start.y), MouseButton::Left, Modifiers::none());
    }
    visual.simulate_mouse_up(
        point(start.x + px(DRAG), start.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    app.draw(cx);
    assert_ne!(app.layout(cx), SplitLayout::VERTICAL, "the drag resized");

    let center = app.divider(cx).center();
    app.visual(cx).simulate_event(MouseDownEvent {
        position: center,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    app.visual(cx)
        .simulate_mouse_up(center, MouseButton::Left, Modifiers::none());
    app.draw(cx);
    assert_eq!(app.layout(cx), SplitLayout::VERTICAL, "double-click resets");
}

/// Flow 7: scroll sync both ways in the split of the long file.
fn flow_7_scroll_sync(app: &App, cx: &mut TestAppContext) {
    let document = app.document(cx);
    let preview = cx.read(|cx| document.read(cx).preview().clone());
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let anchor =
        |name: &str, cx: &TestAppContext| cx.read(|cx| preview.read(cx).document().anchors[name]);
    let line_of = |item: usize, cx: &TestAppContext| {
        cx.read(|cx| preview.read(cx).document().items[item].lines.start)
    };

    // Preview → editor.
    let part_20 = anchor("part-20", cx);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    app.draw(cx);
    app.draw(cx);
    let top_line = cx.read(|cx| {
        let editor = editor.read(cx);
        let line_height = f64::from(f32::from(editor.line_height().unwrap()));
        let row = (-editor.scroll_y_f64() / line_height).round() as usize;
        editor.display_map().display_row_to_buffer_line(row) as u32
    });
    assert_eq!(top_line, line_of(part_20, cx));

    // Editor → preview, after the hold time of the preview as driver.
    cx.executor().advance_clock(SCROLL_DRIVER_HOLD);
    cx.run_until_parked();
    let part_40 = anchor("part-40", cx);
    let line = line_of(part_40, cx);
    let distance = cx.read(|cx| {
        let editor = editor.read(cx);
        let line_height = f64::from(f32::from(editor.line_height().unwrap()));
        let row = editor
            .display_map()
            .buffer_line_to_display_row(line as usize);
        row as f64 * line_height + editor.scroll_y_f64()
    });
    let pane = app.visual(cx).debug_bounds("editor-pane").unwrap();
    app.visual(cx).simulate_event(ScrollEvent {
        position: pane.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-(distance as f32)))),
        ..ScrollEvent::default()
    });
    app.draw(cx);
    app.draw(cx);
    assert_eq!(cx.read(|cx| preview.read(cx).scroll_top()).item_ix, part_40);
}

/// Flow 8: Quick Open activates the tab of a corpus file. A workspace
/// search streams its results in (the panel takes them from the search
/// threads in batches), and a result opens at its match: the editor
/// selects the match and the find bar has the query.
fn flow_8_search(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    // Quick Open: the file has a tab since flow 1, so no new tab opens.
    let tab_count = app.tabs(cx).len();
    app.keys("cmd-p", cx);
    app.type_text(QUICK_OPEN_QUERY, cx);
    let found = cx.read(|cx| {
        let panel = app
            .view
            .read(cx)
            .quick_open_panel()
            .expect("the panel shows");
        panel
            .read(cx)
            .result_paths()
            .iter()
            .map(|p| p.to_path_buf())
            .collect::<Vec<_>>()
    });
    let quick_open_file = Path::new(CORPUS).join(QUICK_OPEN_FILE);
    assert_eq!(found, [quick_open_file]);
    app.keys("enter", cx);
    assert_eq!(app.tabs(cx).len(), tab_count, "no new tab");
    assert_eq!(
        app.document(cx).read_with(cx, |d, _| d.name()),
        QUICK_OPEN_FILE
    );

    // The match file shows the editor, so the find bar opens on it.
    app.open(setup.corpus().join(MATCH_FILE), cx);
    app.keys("cmd-e", cx);
    assert_eq!(app.mode(cx), ViewMode::SplitVertical);

    // Search: after the debounce the search runs, and its results come in
    // only at the next take of the panel.
    app.keys("cmd-shift-f", cx);
    app.type_text(SEARCH_QUERY, cx);
    cx.executor().advance_clock(SEARCH_DEBOUNCE);
    cx.run_until_parked();
    assert!(matches!(app.search_status(cx), SearchStatus::Running));
    assert!(
        app.search_results(cx).is_empty(),
        "no results before a take"
    );
    app.wait_for_search(cx);
    assert!(matches!(app.search_status(cx), SearchStatus::Done(_)));
    let mut results = app.search_results(cx);
    results.sort();
    let expected: Vec<_> = SEARCH_FILES
        .iter()
        .map(|file| (Path::new(CORPUS).join(file), vec![SEARCH_LINE]))
        .collect();
    assert_eq!(results, expected, "one match per Round trip file");

    // Open at match: ↓ from the field selects row 0, then the rows in order.
    let match_path = Path::new(CORPUS).join(MATCH_FILE);
    let panel = app.search_panel(cx);
    let row = cx.read(|cx| {
        let panel = panel.read(cx);
        let files = panel.results();
        panel.rows().iter().position(
            |row| matches!(row, ResultRow::Line(file, _) if files[*file].path == match_path),
        )
    });
    let row = row.expect("a line row of the match file");
    app.keys("cmd-shift-f", cx);
    for _ in 0..=row {
        app.keys("down", cx);
    }
    app.keys("enter", cx);
    // The place applies after the layout of the panes.
    app.draw(cx);
    assert_eq!(app.document(cx).read_with(cx, |d, _| d.name()), MATCH_FILE);
    assert_eq!(
        app.mode(cx),
        ViewMode::SplitVertical,
        "the tab keeps its mode"
    );
    assert_eq!(app.selected_text(cx), SEARCH_QUERY);
    assert_eq!(app.find_query(cx).as_deref(), Some(SEARCH_QUERY));
    assert!(!app.dirty(cx));

    // Back to Read for flow 10 (Split V → Split H → Source → Read).
    app.keys("cmd-e cmd-e cmd-e", cx);
    assert_eq!(app.mode(cx), ViewMode::Read);
}

/// Put some corpus tabs in other modes for flow 10. Returns the tab names
/// and modes before the quit.
fn set_modes_for_restore(
    setup: &Setup,
    app: &App,
    cx: &mut TestAppContext,
) -> Vec<(String, ViewMode)> {
    let files = setup.corpus_files();
    // Split, Source and Read (each file keeps its own mode).
    for (relative, keys) in files.iter().zip(["cmd-e", "cmd-e cmd-e cmd-e", ""]) {
        app.open(setup.corpus().join(relative), cx);
        if !keys.is_empty() {
            app.keys(keys, cx);
        }
    }
    let states = cx.read(|cx| {
        app.view
            .read(cx)
            .tab_documents(cx)
            .iter()
            .map(|d| (d.read(cx).name(), d.read(cx).mode()))
            .collect::<Vec<_>>()
    });
    assert!(states.iter().any(|(_, m)| *m == ViewMode::SplitVertical));
    assert!(states.iter().any(|(_, m)| *m == ViewMode::Source));
    states
}

/// Flow 9 (read part, M3): the status of the real repository shows as
/// badges and in the Git panel; a click on a row opens its diff; the
/// gutter shows marks for the changed file and none for a corpus file; a
/// corpus file (BOM and CRLF) diffs against `HEAD` with no changes. git
/// writes nothing: not the corpus, and not the index (F-11, TDD §10.3).
fn flow_9_git(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    let index = setup.index_state();
    // Flows 2–5 saved the scratch file: it differs from the commit.
    assert_ne!(fs::read_to_string(setup.notes()).unwrap(), NOTES_TEXT);
    app.send(vec![FsEvent::Modified(setup.notes())], cx);
    app.wait_for_git(cx);

    // Badges: the scratch file only. The branch shows.
    assert_eq!(app.badge(&setup.notes(), cx), Some(Badge::Modified));
    for relative in setup.corpus_files() {
        assert_eq!(app.badge(&setup.corpus().join(&relative), cx), None);
    }
    let branch = cx.read(|cx| {
        let git = app.view.read(cx).git().read(cx);
        git.branch(None).map(sprig_ui::git_store::branch_name_text)
    });
    assert_eq!(branch.as_deref(), Some(BRANCH));

    // The Git panel lists the scratch file; a click opens its diff.
    cx.dispatch_action(app.handle, ShowGitPanel);
    app.draw(cx);
    let row = format!("M {NOTES}");
    let rows = app.git_rows(cx);
    let ix = rows
        .iter()
        .position(|r| *r == row)
        .unwrap_or_else(|| panic!("no row {row:?} in {rows:?}"));
    assert!(
        rows.iter().all(|r| !r.contains(".md ") || r == &row),
        "no corpus file in the panel: {rows:?}"
    );
    app.click_git_row(ix, cx);
    let (target, content) = app.active_diff_content(cx);
    assert_eq!(target, DiffTarget::IndexToWorkingTree);
    let DiffContent::Diff(model) = content else {
        panic!("a diff of {NOTES}, not {content:?}");
    };
    assert_eq!(model.old_line(0), "line0");

    // Gutter marks: the scratch file has some, a corpus file none.
    app.open(setup.notes(), cx);
    if !app.mode(cx).shows_editor() {
        app.keys("cmd-e", cx);
    }
    app.wait_for_gutter(|gutter| !gutter.marks().is_empty(), cx);
    let corpus_file = setup.corpus().join(MATCH_FILE);
    app.open(corpus_file.clone(), cx);
    if !app.mode(cx).shows_editor() {
        app.keys("cmd-e", cx);
    }
    app.wait_for_gutter(|gutter| gutter.diffs_applied() > 0, cx);
    assert!(app.gutter(cx).read_with(cx, |g, _| g.marks().is_empty()));

    // Git ▸ Compare with HEAD on the BOM and CRLF file: no changes.
    cx.dispatch_action(app.handle, CompareWithHead);
    app.draw(cx);
    let (target, content) = app.active_diff_content(cx);
    assert_eq!(target, DiffTarget::HeadToWorkingTree);
    assert!(
        matches!(content, DiffContent::NoChanges),
        "{MATCH_FILE} has no changes, not {content:?}"
    );

    // One more status job, then the index is as before (F-11).
    app.send(vec![FsEvent::Modified(corpus_file)], cx);
    app.wait_for_git(cx);
    assert_eq!(setup.index_state(), index, "git status wrote the index");
}

/// Flow 9 (write part, M4, #153): the row button stages the scratch file,
/// Git ▸ Unstage File and Git ▸ Stage File (its tab active) unstage and
/// stage it again, and the commit box commits it: `HEAD` has its bytes.
/// Then the branch picker switches to `other` and back (#153 OQ-1): git
/// writes the scratch file, its clean tab shows git's text each time, and
/// the app writes no file. No corpus file changes (the caller checks).
fn flow_9_git_write(setup: &Setup, app: &App, cx: &mut TestAppContext) {
    let notes = fs::read(setup.notes()).unwrap();
    let repo = app.repo_of(&setup.notes(), cx);
    let row = format!("M {NOTES}");
    let staged = format!("{} 1", strings::GIT_GROUP_STAGED);
    let changes = format!("{} 1", strings::GIT_GROUP_CHANGES);
    let in_group = |group: &str, cx: &TestAppContext| {
        let rows = app.git_rows(cx);
        assert!(rows.contains(&row), "no row {row:?} in {rows:?}");
        rows.iter().any(|r| r == group)
    };

    // The row button: the row moves to Staged Changes.
    assert!(in_group(&changes, cx));
    app.select_git_row(&row, cx);
    app.click("git-stage", cx);
    app.wait_for_write(&repo, cx);
    assert!(in_group(&staged, cx) && !in_group(&changes, cx));

    // The Git menu items act on the active tab.
    app.open(setup.notes(), cx);
    assert!(!app.available(&StageFile, cx));
    cx.dispatch_action(app.handle, UnstageFile);
    app.wait_for_write(&repo, cx);
    assert!(in_group(&changes, cx) && !in_group(&staged, cx));
    cx.dispatch_action(app.handle, StageFile);
    app.wait_for_write(&repo, cx);
    assert!(in_group(&staged, cx));
    assert_eq!(
        fs::read(setup.notes()).unwrap(),
        notes,
        "stage wrote no file"
    );

    // The commit box: Summary, then ⌘↩.
    let commit_box = cx.read(|cx| app.view.read(cx).git_panel().read(cx).commit_box().clone());
    commit_box.update_in(&mut app.visual(cx), |commit_box, window, cx| {
        commit_box.focus_summary(window, cx)
    });
    app.type_text(COMMIT_SUMMARY, cx);
    assert_eq!(cx.read(|cx| commit_box.read(cx).commit_block(cx)), None);
    app.keys("cmd-enter", cx);
    app.wait_for_write(&repo, cx);
    assert!(!cx.has_pending_prompt(), "no error alert");
    assert_eq!(
        setup.git_output(&["log", "-1", "--format=%s"]),
        format!("{COMMIT_SUMMARY}\n").into_bytes()
    );
    assert_eq!(
        setup.git_output(&["show", &format!("HEAD:{NOTES}")]),
        notes,
        "the commit has the bytes of the scratch file"
    );
    assert_eq!(app.badge(&setup.notes(), cx), None);
    assert_eq!(app.git_rows(cx).iter().filter(|r| **r == row).count(), 0);

    // The branch picker: to `other`, then back. The tab is clean, so it
    // shows git's text each time.
    app.switch_branch(OTHER_BRANCH, setup, cx);
    assert_eq!(app.status_branch(cx).as_deref(), Some(OTHER_BRANCH));
    assert_eq!(fs::read_to_string(setup.notes()).unwrap(), OTHER_NOTES_TEXT);
    assert_eq!(app.document(cx).read_with(cx, |d, _| d.name()), NOTES);
    assert_eq!(
        app.editor_text(cx),
        OTHER_NOTES_TEXT,
        "the clean tab reloads"
    );
    assert!(!app.dirty(cx));

    app.switch_branch(BRANCH, setup, cx);
    assert_eq!(app.status_branch(cx).as_deref(), Some(BRANCH));
    assert_eq!(fs::read(setup.notes()).unwrap(), notes);
    assert_eq!(app.editor_text(cx).into_bytes(), notes);
    assert!(!app.dirty(cx));
    assert!(
        app.git_rows(cx).iter().all(|r| *r != row),
        "no change after the switches"
    );
}

/// Every corpus file has the bytes of its source fixture.
fn assert_corpus_matches_source(setup: &Setup) {
    let source = corpus_source();
    let files = setup.corpus_files();
    let mut expected = sprig_workspace::walk_files(&source, sprig_workspace::IgnoredFiles::Include);
    expected.sort();
    assert_eq!(files, expected, "the same corpus files");
    for relative in files {
        assert_eq!(
            fs::read(setup.corpus().join(&relative)).unwrap(),
            fs::read(source.join(&relative)).unwrap(),
            "{} has the bytes of the fixture",
            relative.display()
        );
    }
}

#[gpui::test]
fn flows_on_the_corpus_never_change_a_corpus_file(cx: &mut TestAppContext) {
    let setup = Setup::new();
    assert_corpus_matches_source(&setup);
    let before = disk_state(&setup.corpus());

    let app = start(&setup, cx);
    flow_1_open(&setup, &app, cx);
    flow_2_save(&setup, &app, cx);
    flow_3_reload(&setup, &app, cx);
    flow_4_conflict(&setup, &app, cx);
    flow_5_guard(&setup, &app, cx);
    flow_6_modes(&setup, &app, cx);
    flow_7_scroll_sync(&app, cx);
    flow_8_search(&setup, &app, cx);
    flow_9_git(&setup, &app, cx);
    flow_9_git_write(&setup, &app, cx);
    assert_eq!(
        disk_state(&setup.corpus()),
        before,
        "flows 1–9 wrote no corpus file"
    );

    // Flow 10: quit → start gives the same tabs and modes.
    let tabs = set_modes_for_restore(&setup, &app, cx);
    cx.quit();
    assert!(setup.session.exists(), "quit writes the session file");
    let mut cx = cx.new_app();
    let app = start(&setup, &mut cx);
    let restored = cx.read(|cx| {
        app.view
            .read(cx)
            .tab_documents(cx)
            .iter()
            .map(|d| (d.read(cx).name(), d.read(cx).mode()))
            .collect::<Vec<_>>()
    });
    assert_eq!(restored, tabs);

    // F-11: no corpus file changed in bytes or modification time.
    assert_eq!(disk_state(&setup.corpus()), before);
    assert_corpus_matches_source(&setup);
}
