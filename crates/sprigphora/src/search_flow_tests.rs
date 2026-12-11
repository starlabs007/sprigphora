//! UI flows of the Search panel (issue #106, S-1 to S-3, TDD §8.4):
//! ⌘⇧F shows and focuses the panel, a one-line selection fills the field,
//! results stream in grouped by file, the options and the filters change
//! them, errors show, keys move in the list, and the session keeps the
//! query. No test writes to disk (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui::{Focusable as _, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_search::SearchSummary;
use sprig_test_support::FakeWatcher;
use sprig_ui::{
    FileWatcher, FindOption, SearchPanel, SearchStatus, SidebarPanel, ViewMode, WorkspaceView,
    search_panel::{ResultRow, SEARCH_DEBOUNCE, SEARCH_RESULTS_INTERVAL},
    strings,
};
use sprig_workspace::{SearchSession, SessionPanel, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders, open_workspace_window},
    session,
};

/// How long a test sleeps between two looks at a search that runs on its
/// own threads.
pub(crate) const WAIT_STEP: Duration = Duration::from_millis(5);

/// Most looks before a test gives up on a search (10 s in all).
pub(crate) const MAX_WAIT_STEPS: usize = 2_000;

/// The files of the workspace. `target/` is ignored (`.gitignore`), so it
/// is not searched.
pub(crate) const FILES: [(&str, &str); 7] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    (".gitignore", "target/\n"),
    ("README.md", "# Read me\nAlpha beta\n"),
    ("notes.md", "alpha one\nALPHA two\nalphabet\n"),
    ("docs/guide.md", "Guide alpha\nfn alpha_beta()\n"),
    ("docs/other.md", "nothing here\n"),
    ("target/built.md", "alpha built\n"),
];

pub(crate) struct Flow {
    pub(crate) _dir: TempDir,
    pub(crate) handle: AnyWindowHandle,
    pub(crate) view: Entity<WorkspaceView>,
    pub(crate) root: PathBuf,
    /// Sends watch batches, as FSEvents would.
    pub(crate) watcher: FakeWatcher,
}

/// A workspace window with [`FILES`], with no session file.
fn open(cx: &mut TestAppContext) -> Flow {
    open_with(&FILES, cx)
}

/// A workspace window with `files` (name and text), with no session file.
pub(crate) fn open_with(files: &[(&str, &str)], cx: &mut TestAppContext) -> Flow {
    open_with_settings(files, None, cx)
}

/// [`open_with`], with a settings file (`settings.json` text) in the
/// temp folder, outside the workspace root.
pub(crate) fn open_with_settings(
    files: &[(&str, &str)],
    settings: Option<&str>,
    cx: &mut TestAppContext,
) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let mut root = fs::canonicalize(dir.path()).unwrap();
    if settings.is_some() {
        // The settings file is not in the workspace (no search result).
        root.push("workspace");
        fs::create_dir(&root).unwrap();
    }
    write(&root, files);
    let settings = settings.map(|text| {
        let path = dir.path().join("settings.json");
        fs::write(&path, text).unwrap();
        path
    });
    let paths = AppPaths {
        settings,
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
    flow
}

fn write_files(root: &Path) {
    write(root, &FILES);
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// The bytes and the modification time of each file, to show that nothing
/// was written (F-11).
fn disk(root: &Path) -> Vec<(Vec<u8>, SystemTime)> {
    disk_of(root, &FILES)
}

/// [`disk`] for `files`.
pub(crate) fn disk_of(root: &Path, files: &[(&str, &str)]) -> Vec<(Vec<u8>, SystemTime)> {
    files
        .iter()
        .map(|(name, _)| {
            let path = root.join(name);
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            (fs::read(path).unwrap(), modified)
        })
        .collect()
}

impl Flow {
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

    pub(crate) fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).simulate_input(text);
        self.draw(cx);
    }

    pub(crate) fn panel(&self, cx: &TestAppContext) -> Entity<SearchPanel> {
        cx.read(|cx| self.view.read(cx).search_panel().cloned())
            .expect("a folder is open")
    }

    pub(crate) fn update_panel(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut SearchPanel, &mut gpui::Window, &mut gpui::Context<SearchPanel>),
    ) {
        let panel = self.panel(cx);
        panel.update_in(&mut VisualTestContext::from_window(self.handle, cx), f);
        self.draw(cx);
    }

    /// Let the debounce pass and wait for the search threads to end.
    pub(crate) fn settle(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(SEARCH_DEBOUNCE);
        self.wait(cx);
    }

    /// Wait for the search threads to end, and let the panel take their
    /// results.
    pub(crate) fn wait(&self, cx: &mut TestAppContext) {
        let panel = self.panel(cx);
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

    /// ⌘⇧F, type `query`, and wait for the results.
    pub(crate) fn search(&self, query: &str, cx: &mut TestAppContext) {
        self.keys("cmd-shift-f", cx);
        self.type_text(query, cx);
        self.settle(cx);
    }

    /// Each file with results and its line numbers.
    pub(crate) fn results(&self, cx: &TestAppContext) -> Vec<(String, Vec<usize>)> {
        let panel = self.panel(cx);
        cx.read(|cx| {
            panel
                .read(cx)
                .results()
                .iter()
                .map(|file| {
                    let lines = file.lines.iter().map(|line| line.number).collect();
                    (file.path.to_string_lossy().into_owned(), lines)
                })
                .collect()
        })
    }

    pub(crate) fn status(&self, cx: &TestAppContext) -> SearchStatus {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).status().clone())
    }

    pub(crate) fn summary(&self, cx: &TestAppContext) -> Option<String> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).summary())
    }

    fn query_text(&self, cx: &TestAppContext) -> String {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).query_input().read(cx).value().to_string())
    }

    pub(crate) fn rows(&self, cx: &TestAppContext) -> (Vec<ResultRow>, Option<usize>) {
        let panel = self.panel(cx);
        cx.read(|cx| {
            let panel = panel.read(cx);
            (panel.rows().to_vec(), panel.selected())
        })
    }

    pub(crate) fn focused(
        &self,
        cx: &mut TestAppContext,
        f: impl Fn(&SearchPanel, &gpui::Window, &gpui::App) -> bool,
    ) -> bool {
        let panel = self.panel(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| f(panel.read(cx), window, cx))
                .unwrap()
        })
    }

    fn query_focused(&self, cx: &mut TestAppContext) -> bool {
        self.focused(cx, |panel, window, cx| {
            panel
                .query_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        })
    }

    fn results_focused(&self, cx: &mut TestAppContext) -> bool {
        self.focused(cx, |panel, window, _| panel.results_focused(window))
    }

    pub(crate) fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        VisualTestContext::from_window(self.handle, cx)
            .debug_bounds(selector)
            .is_some()
    }
}

fn result(path: &str, lines: &[usize]) -> (String, Vec<usize>) {
    (path.to_string(), lines.to_vec())
}

#[gpui::test]
fn search_workspace_shows_the_hidden_sidebar_and_focuses_the_field(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-b", cx);
    assert!(!cx.read(|cx| flow.view.read(cx).sidebar_visible()));
    assert!(!flow.shows("search-panel", cx));

    flow.keys("cmd-shift-f", cx);
    cx.read(|cx| {
        let view = flow.view.read(cx);
        assert!(view.sidebar_visible());
        assert_eq!(view.sidebar_panel(), SidebarPanel::Search);
    });
    assert!(flow.shows("search-panel", cx));
    assert!(flow.query_focused(cx));
    assert_eq!(flow.status(cx), SearchStatus::Idle);
}

#[gpui::test]
fn the_panel_switch_shows_files_and_search(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert!(!flow.shows("search-panel", cx));
    let click = |selector: &'static str, cx: &mut TestAppContext| {
        let mut vcx = VisualTestContext::from_window(flow.handle, cx);
        let bounds = vcx.debug_bounds(selector).expect("the button shows");
        vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
        flow.draw(cx);
    };
    click("panel-search", cx);
    assert!(flow.shows("search-panel", cx));
    click("panel-files", cx);
    assert!(!flow.shows("search-panel", cx));
    assert_eq!(
        cx.read(|cx| flow.view.read(cx).sidebar_panel()),
        SidebarPanel::Files
    );
}

#[gpui::test]
fn a_one_line_selection_fills_the_field(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.root.join("notes.md");
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    let select = |range: std::ops::Range<usize>, cx: &mut TestAppContext| {
        editor.update_in(
            &mut VisualTestContext::from_window(flow.handle, cx),
            |editor, window, cx| {
                editor.set_selected_range(range, cx);
                editor.focus(window, cx);
            },
        );
        flow.draw(cx);
    };

    // "alphabet" (line 3).
    select(20..28, cx);
    flow.keys("cmd-shift-f", cx);
    assert_eq!(flow.query_text(cx), "alphabet");
    assert!(flow.query_focused(cx));
    flow.settle(cx);
    assert_eq!(flow.results(cx), [result("notes.md", &[3])]);

    // A new selection replaces the query, also in regex mode.
    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::Regex, true, cx)
    });
    flow.settle(cx);
    select(10..19, cx);
    flow.keys("cmd-shift-f", cx);
    assert_eq!(flow.query_text(cx), "ALPHA two");
    flow.settle(cx);
    assert_eq!(flow.results(cx), [result("notes.md", &[2])]);

    // A selection on two lines is not a query: the field keeps its text.
    select(0..15, cx);
    flow.keys("cmd-shift-f", cx);
    assert_eq!(flow.query_text(cx), "ALPHA two");
}

#[gpui::test]
fn a_selection_replaces_a_restored_query_before_it_runs(cx: &mut TestAppContext) {
    let flow = open(cx);
    // A restored query does not run until the panel shows (#106 Q3).
    flow.update_panel(cx, |panel, window, cx| {
        let session = SearchSession {
            query: "guide".into(),
            ..SearchSession::default()
        };
        panel.restore(session, window, cx);
    });
    let path = flow.root.join("notes.md");
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    // "alphabet" (line 3).
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(20..28, cx);
            editor.focus(window, cx);
        },
    );
    flow.draw(cx);
    let panel = flow.panel(cx);
    assert_eq!(cx.read(|cx| panel.read(cx).searches_started()), 0);

    flow.keys("cmd-shift-f", cx);
    flow.settle(cx);
    assert_eq!(flow.query_text(cx), "alphabet");
    assert_eq!(flow.results(cx), [result("notes.md", &[3])]);
    assert_eq!(
        cx.read(|cx| panel.read(cx).searches_started()),
        1,
        "the restored query did not run first"
    );
}

#[gpui::test]
fn a_selection_with_regex_characters_is_escaped(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.root.join("docs/guide.md");
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    flow.keys("cmd-shift-f", cx);
    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::Regex, true, cx)
    });
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    // "alpha_beta()" in line 2.
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(15..27, cx);
            editor.focus(window, cx);
        },
    );
    flow.draw(cx);
    flow.keys("cmd-shift-f", cx);
    assert_eq!(flow.query_text(cx), r"alpha_beta\(\)");
    flow.settle(cx);
    assert_eq!(flow.results(cx), [result("docs/guide.md", &[2])]);
}

#[gpui::test]
fn results_come_grouped_by_file_in_index_order(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = disk(&flow.root);
    flow.search("alpha", cx);
    assert_eq!(
        flow.results(cx),
        [
            result("README.md", &[2]),
            result("docs/guide.md", &[1, 2]),
            result("notes.md", &[1, 2, 3]),
        ],
        "case folding; the ignored target/ is not searched"
    );
    assert!(matches!(
        flow.status(cx),
        SearchStatus::Done(SearchSummary {
            matches: 6,
            files_with_matches: 3,
            ..
        })
    ));
    assert_eq!(flow.summary(cx), Some(strings::search_results(6, 3)));
    // A file row, then its line rows.
    let (rows, selected) = flow.rows(cx);
    assert_eq!(
        rows[..3],
        [
            ResultRow::File(0),
            ResultRow::Line(0, 0),
            ResultRow::File(1)
        ]
    );
    assert_eq!(rows.len(), 9);
    assert_eq!(selected, None, "nothing is selected before ↓");
    assert!(flow.shows("search-results", cx));
    assert_eq!(disk(&flow.root), before, "F-11");
}

#[gpui::test]
fn the_search_waits_for_the_debounce(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-shift-f", cx);
    flow.type_text("alpha", cx);
    assert!(flow.results(cx).is_empty(), "no search before the debounce");
    let panel = flow.panel(cx);
    assert!(cx.read(|cx| panel.read(cx).is_busy()));
    // ⏎ starts it at once.
    flow.keys("enter", cx);
    flow.wait(cx);
    assert_eq!(flow.results(cx).len(), 3);
}

#[gpui::test]
fn each_option_changes_the_results(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.search("alpha", cx);
    assert_eq!(flow.results(cx).len(), 3);

    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::Case, true, cx)
    });
    flow.settle(cx);
    assert_eq!(
        flow.results(cx),
        [
            result("docs/guide.md", &[1, 2]),
            result("notes.md", &[1, 3])
        ]
    );

    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::Case, false, cx);
        panel.set_option(FindOption::WholeWord, true, cx);
    });
    flow.settle(cx);
    assert_eq!(
        flow.results(cx),
        [
            result("README.md", &[2]),
            result("docs/guide.md", &[1]),
            result("notes.md", &[1, 2]),
        ],
        "`alpha_beta` and `alphabet` are not whole words"
    );

    flow.update_panel(cx, |panel, window, cx| {
        panel.set_option(FindOption::WholeWord, false, cx);
        panel.set_option(FindOption::Regex, true, cx);
        // Selects the text: typing replaces it.
        panel.focus_query(window, cx);
    });
    flow.type_text(r"alpha\w+", cx);
    flow.settle(cx);
    assert_eq!(
        flow.results(cx),
        [result("docs/guide.md", &[2]), result("notes.md", &[3])]
    );
}

#[gpui::test]
fn a_bad_regex_and_a_bad_glob_show_an_error(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.search("alpha", cx);
    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::Regex, true, cx)
    });
    flow.type_text("(", cx);
    flow.settle(cx);
    assert!(matches!(
        flow.status(cx),
        SearchStatus::Error { glob: false, .. }
    ));
    assert!(flow.results(cx).is_empty(), "the old results go");
    assert!(
        flow.summary(cx)
            .is_some_and(|s| s.starts_with(strings::FIND_BAD_REGEX))
    );

    flow.keys("backspace", cx);
    flow.settle(cx);
    assert_eq!(flow.results(cx).len(), 3);

    flow.update_panel(cx, |panel, window, cx| {
        panel.set_filters_shown(true, cx);
        panel
            .include_input()
            .update(cx, |input, cx| input.focus(window, cx));
    });
    assert!(flow.shows("search-include", cx));
    flow.type_text("[", cx);
    flow.settle(cx);
    assert!(matches!(
        flow.status(cx),
        SearchStatus::Error { glob: true, .. }
    ));
    assert!(
        flow.summary(cx)
            .is_some_and(|s| s.starts_with(strings::SEARCH_BAD_GLOB))
    );
}

#[gpui::test]
fn the_filters_limit_the_files_and_say_so_when_hidden(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.search("alpha", cx);
    flow.update_panel(cx, |panel, window, cx| {
        panel.set_filters_shown(true, cx);
        panel
            .include_input()
            .update(cx, |input, cx| input.focus(window, cx));
    });
    flow.type_text("docs/", cx);
    flow.settle(cx);
    assert_eq!(flow.results(cx), [result("docs/guide.md", &[1, 2])]);

    flow.update_panel(cx, |panel, window, cx| {
        panel
            .exclude_input()
            .update(cx, |input, cx| input.focus(window, cx));
    });
    flow.type_text("guide.md", cx);
    flow.settle(cx);
    assert_eq!(
        flow.summary(cx).as_deref(),
        Some(strings::SEARCH_NO_RESULTS)
    );

    // Hidden filters still apply, and the summary says so (#106 Q2).
    flow.update_panel(cx, |panel, _, cx| panel.set_filters_shown(false, cx));
    assert!(!flow.shows("search-include", cx));
    flow.update_panel(cx, |panel, _, cx| panel.start_search(cx));
    flow.settle(cx);
    assert!(flow.results(cx).is_empty());
}

#[gpui::test]
fn a_new_query_drops_the_old_results(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.search("alpha", cx);
    assert_eq!(flow.results(cx).len(), 3);
    flow.keys("cmd-a", cx);
    flow.type_text("guide", cx);
    flow.settle(cx);
    assert_eq!(flow.results(cx), [result("docs/guide.md", &[1])]);

    // An empty query clears the list.
    flow.keys("cmd-a backspace", cx);
    flow.settle(cx);
    assert!(flow.results(cx).is_empty());
    assert_eq!(flow.status(cx), SearchStatus::Idle);
    assert_eq!(flow.summary(cx), None);
}

#[gpui::test]
fn a_dirty_tab_is_searched_from_its_text(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.root.join("docs/other.md");
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(0..0, cx);
            editor.focus(window, cx);
        },
    );
    flow.type_text("alpha unsaved\n", cx);
    assert!(cx.read(|cx| document.read(cx).is_dirty()));
    let before = disk(&flow.root);
    flow.search("unsaved", cx);
    assert_eq!(flow.results(cx), [result("docs/other.md", &[1])]);
    assert_eq!(disk(&flow.root), before, "F-11");
}

#[gpui::test]
fn keys_move_collapse_and_expand_in_the_list(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.search("alpha", cx);

    // ↓ from the field to the list: the first row.
    flow.keys("down", cx);
    assert!(flow.results_focused(cx));
    assert_eq!(flow.rows(cx).1, Some(0));
    // ↑ does not wrap.
    flow.keys("up", cx);
    assert_eq!(flow.rows(cx).1, Some(0));
    flow.keys("down down", cx);
    assert_eq!(flow.rows(cx).1, Some(2), "the file row of docs/guide.md");

    // ← collapses the file, → expands it.
    flow.keys("left", cx);
    let (rows, selected) = flow.rows(cx);
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[2], ResultRow::File(1));
    assert_eq!(rows[3], ResultRow::File(2));
    assert_eq!(selected, Some(2));
    flow.keys("right", cx);
    assert_eq!(flow.rows(cx).0.len(), 9);

    // ← on a line goes to its file row; ⏎ on a file row collapses it.
    flow.keys("down left", cx);
    assert_eq!(flow.rows(cx).1, Some(2));
    flow.keys("enter", cx);
    assert_eq!(flow.rows(cx).0.len(), 7);

    // ↓ does not wrap at the end.
    flow.keys("down down down down down down down down", cx);
    assert_eq!(flow.rows(cx).1, Some(6));

    // Esc goes back to the field.
    flow.keys("escape", cx);
    assert!(flow.query_focused(cx));
}

#[gpui::test]
fn enter_on_a_line_opens_its_file_with_no_write(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = disk(&flow.root);
    flow.search("alpha", cx);
    // ↓ from the field selects the first row.
    flow.keys("down down down down", cx);
    assert_eq!(flow.rows(cx).1, Some(3), "line 1 of docs/guide.md");
    flow.keys("enter", cx);
    let names: Vec<String> = cx.read(|cx| {
        flow.view
            .read(cx)
            .tab_documents(cx)
            .iter()
            .map(|d| d.read(cx).name())
            .collect()
    });
    assert_eq!(names, ["guide.md"]);
    assert_eq!(disk(&flow.root), before, "F-11");
}

#[gpui::test]
fn session_restore_shows_the_search_panel_and_runs_the_query(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(&root).unwrap();
    let root = fs::canonicalize(root).unwrap();
    write_files(&root);
    let session_file = dir.path().join("support").join("session.json");
    let start = |cx: &mut TestAppContext| {
        let paths = AppPaths {
            settings: None,
            default_settings: None,
            session: Some(session_file.clone()),
        };
        let watcher = FakeWatcher::new();
        cx.update(|cx| {
            init_with(paths, cx);
            cx.set_global(FileWatcher(Arc::new(watcher.clone())));
            session::restore(cx);
            if cx.windows().is_empty() {
                open_workspace_window(None, cx);
            }
        });
        cx.run_until_parked();
        let windows = cx.read(live_workspaces);
        assert_eq!(windows.len(), 1);
        let (handle, view) = windows[0].clone();
        Flow {
            _dir: tempfile::tempdir().unwrap(),
            handle,
            view,
            root: root.clone(),
            watcher,
        }
    };

    let flow = start(cx);
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    flow.draw(cx);
    let flow = Flow {
        view: cx.read(live_workspaces)[0].1.clone(),
        ..flow
    };
    flow.search("alpha", cx);
    flow.update_panel(cx, |panel, _, cx| {
        panel.set_option(FindOption::WholeWord, true, cx);
        panel.set_filters_shown(true, cx);
    });
    flow.settle(cx);
    let results = flow.results(cx);
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].sidebar_panel, SessionPanel::Search);
    assert_eq!(
        saved.windows[0].search,
        SearchSession {
            query: "alpha".into(),
            whole_word: true,
            filters_shown: true,
            ..SearchSession::default()
        }
    );

    let mut cx = cx.new_app();
    let flow = start(&mut cx);
    flow.settle(&mut cx);
    cx.read(|cx| {
        assert_eq!(flow.view.read(cx).sidebar_panel(), SidebarPanel::Search);
    });
    assert!(flow.shows("search-panel", &cx));
    assert_eq!(flow.query_text(&cx), "alpha");
    assert!(flow.shows("search-include", &cx));
    assert_eq!(flow.results(&cx), results, "the query runs again");
}

/// Smoke 8.3 (#164): the pointer on an option button or on the "…" button
/// shows its tooltip.
#[gpui::test]
fn the_option_and_filter_buttons_show_tooltips(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-shift-f", cx);
    for (selector, text) in [
        ("search-case", strings::FIND_MATCH_CASE),
        ("search-whole-word", strings::FIND_WHOLE_WORD),
        ("search-regex", strings::FIND_REGEX),
        ("search-filters", strings::SEARCH_TOGGLE_FILTERS),
    ] {
        let button = VisualTestContext::from_window(flow.handle, cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        assert!(
            crate::tab_flow_tests::tooltip_shows(flow.handle, button.center(), text, cx),
            "the tooltip of {selector} shows"
        );
    }
}
