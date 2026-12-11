//! The Git panel (issue #124, G-2, TDD §9.4): sections and groups, update
//! in place, open on click and ⏎, keys, messages for no repository and no
//! git, many repositories, and session restore. The fake git backend reads
//! nothing and runs nothing; no test writes to the work tree (F-11).

use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    BranchStatus, Change, Conflict, EntryKind, Head, RepoId, RepoStatus, StatusEntry,
    SubmoduleState,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    FileWatcher, Git, GitGroup, GitMessage, GitOff, GitPanel, GitPanelEvent, GitRow, SidebarPanel,
    WorkspaceView, actions::ShowGitPanel, layout,
};
use sprig_workspace::{DiffTarget, FsEvent, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders, open_workspace_window},
    session,
};

/// The files of the workspace. `nested/` is a repository of its own.
const FILES: [(&str, &str); 7] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("README.md", "# Read me\n"),
    ("docs/guide.md", "Guide\n"),
    ("docs/deep/new.md", "New\n"),
    ("merge.md", "<<<<<<<\n"),
    ("nested/.git/HEAD", "ref: refs/heads/topic\n"),
    ("nested/notes.md", "Notes\n"),
];

/// Untracked files of the long status, so that the list can scroll.
const LONG_UNTRACKED: usize = 80;

struct Flow {
    dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
}

fn entry(path: &str, kind: EntryKind) -> StatusEntry {
    StatusEntry {
        path: PathBuf::from(path),
        kind,
    }
}

fn ordinary(index: Change, worktree: Change) -> EntryKind {
    EntryKind::Ordinary {
        index,
        worktree,
        submodule: None,
    }
}

fn status(branch: &str, entries: Vec<StatusEntry>) -> RepoStatus {
    RepoStatus {
        branch: BranchStatus {
            oid: Some("0123456789abcdef0123456789abcdef01234567".into()),
            head: Head::Branch(branch.into()),
            upstream: None,
        },
        entries,
        operation: None,
    }
}

/// The status of the root repository: a conflict, a file staged and then
/// changed again, a deleted file, an untracked file. The nested repository
/// is in it too, as git lists it; the panel leaves it out.
fn root_status() -> RepoStatus {
    status(
        "main",
        vec![
            entry(
                "docs/guide.md",
                ordinary(Change::Modified, Change::Modified),
            ),
            entry("gone.md", ordinary(Change::Unmodified, Change::Deleted)),
            entry(
                "merge.md",
                EntryKind::Unmerged {
                    conflict: Conflict::BothModified,
                    submodule: None,
                },
            ),
            entry("docs/deep/new.md", EntryKind::Untracked),
            entry("nested", EntryKind::Untracked),
        ],
    )
}

fn files_in(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// The app with the fake watcher and `git`, and no session file.
fn start_app(git: &Arc<FakeGitBackend>, session: Option<PathBuf>, cx: &mut TestAppContext) {
    let watcher = FakeWatcher::new();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session,
    };
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher)));
        cx.set_global(Git(git.clone()));
    });
}

/// A workspace window on [`FILES`]. The root repository has
/// [`root_status`]; the nested one, on `topic`, has no changes.
fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    files_in(&root, &FILES);
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, root_status());
    let nested = git.add_repo(root.join("nested"));
    git.set_status(&nested, status("topic", Vec::new()));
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
        cx.set_global(Git(git.clone()));
    });
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    let flow = Flow {
        dir,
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

    fn panel(&self, cx: &TestAppContext) -> Entity<GitPanel> {
        cx.read(|cx| self.view.read(cx).git_panel().clone())
    }

    fn rows(&self, cx: &TestAppContext) -> Vec<String> {
        let panel = self.panel(cx);
        cx.read(|cx| {
            let panel = panel.read(cx);
            (0..panel.rows().len())
                .filter_map(|ix| panel.row_text(ix))
                .collect()
        })
    }

    fn selected_text(&self, cx: &TestAppContext) -> Option<String> {
        let panel = self.panel(cx);
        cx.read(|cx| {
            let panel = panel.read(cx);
            panel.selected().and_then(|ix| panel.row_text(ix))
        })
    }

    fn row_of(&self, text: &str, cx: &TestAppContext) -> usize {
        self.rows(cx)
            .iter()
            .position(|row| row == text)
            .unwrap_or_else(|| panic!("no row {text:?} in {:?}", self.rows(cx)))
    }

    fn message(&self, cx: &TestAppContext) -> Option<GitMessage> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).message(cx))
    }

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

    /// The diff tabs: file and target, in tab bar order.
    fn diff_tabs(&self, cx: &TestAppContext) -> Vec<(PathBuf, DiffTarget)> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_diffs(cx)
                .iter()
                .map(|d| (d.read(cx).path().to_path_buf(), d.read(cx).target()))
                .collect()
        })
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    /// The events of the panel from now on.
    fn panel_events(&self, cx: &mut TestAppContext) -> Rc<RefCell<Vec<GitPanelEvent>>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let panel = self.panel(cx);
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&panel, move |_, event: &GitPanelEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        events
    }

    fn click(&self, selector: &'static str, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.handle, cx);
        let bounds = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} shows"));
        visual.simulate_click(bounds.center(), Modifiers::none());
        self.draw(cx);
    }

    /// Click the row at `ix` of the list (not scrolled), at its left part.
    fn click_row(&self, ix: usize, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(self.handle, cx);
        let list = visual.debug_bounds("git-list").expect("the list shows");
        let y = list.origin.y + px(layout::GIT_ROW_HEIGHT * (ix as f32 + 0.5));
        let x = list.origin.x + px(layout::GIT_FILE_INDENT + layout::BAR_PADDING_X + 1.);
        visual.simulate_click(point(x, y), Modifiers::none());
        self.draw(cx);
    }

    fn show(&self, cx: &mut TestAppContext) {
        cx.dispatch_action(self.handle, ShowGitPanel);
        self.draw(cx);
    }

    fn list_focused(&self, cx: &mut TestAppContext) -> bool {
        let panel = self.panel(cx);
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| {
                    panel.read(cx).contains_focus(window, cx)
                })
                .unwrap()
        })
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        VisualTestContext::from_window(self.handle, cx)
            .debug_bounds(selector)
            .is_some()
    }

    fn set_root_status(&self, status: RepoStatus, cx: &mut TestAppContext) {
        self.git.set_status(&self.repo, status);
        self.watcher
            .send(vec![FsEvent::Modified(self.root.join(".git/index"))]);
        self.draw(cx);
    }
}

/// The rows of [`root_status`] and of the nested repository, in order.
fn expected_rows(root: &Path) -> Vec<String> {
    let name = root.file_name().unwrap().to_string_lossy().into_owned();
    vec![
        format!("{name} main"),
        "Merge Conflicts 1".into(),
        "! merge.md".into(),
        "Staged Changes 1".into(),
        "M guide.md docs".into(),
        "Changes 2".into(),
        "M guide.md docs".into(),
        "D gone.md".into(),
        "Untracked 1".into(),
        "U new.md docs/deep".into(),
        "nested topic".into(),
        "No changes".into(),
    ]
}

#[gpui::test]
fn ctrl_shift_g_shows_the_groups_and_focuses_the_list(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.view
        .update(cx, |view, cx| view.set_sidebar_visible(false, cx));
    flow.draw(cx);
    flow.keys("ctrl-shift-g", cx);
    cx.read(|cx| {
        let view = flow.view.read(cx);
        assert!(view.sidebar_visible());
        assert_eq!(view.sidebar_panel(), SidebarPanel::Git);
    });
    assert!(flow.list_focused(cx));
    assert!(flow.shows("git-panel", cx));
    assert!(flow.shows("git-panel-badge", cx));
    assert_eq!(flow.rows(cx), expected_rows(&flow.root));
    assert_eq!(flow.message(cx), None);
    // The first row is selected, so ↓ moves at once.
    assert_eq!(
        flow.selected_text(cx),
        Some(expected_rows(&flow.root)[0].clone())
    );
}

#[gpui::test]
fn a_status_change_updates_in_place_and_keeps_the_selection(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.show(cx);
    let untracked = flow.row_of("U new.md docs/deep", cx);
    let panel = flow.panel(cx);
    panel.update(cx, |panel, cx| panel.select(untracked, cx));
    // The conflict is solved and staged: two rows go above the selection.
    let mut next = root_status();
    next.entries.retain(|e| e.path != Path::new("merge.md"));
    next.entries.push(entry(
        "merge.md",
        ordinary(Change::Modified, Change::Unmodified),
    ));
    flow.set_root_status(next, cx);
    let rows = flow.rows(cx);
    assert!(!rows.contains(&"Merge Conflicts 1".to_owned()));
    assert!(rows.contains(&"Staged Changes 2".to_owned()), "{rows:?}");
    assert_eq!(
        flow.selected_text(cx).as_deref(),
        Some("U new.md docs/deep")
    );

    // The selected row goes away: the selection keeps its place (row 8),
    // which is now the title of the nested repository.
    assert_eq!(cx.read(|cx| panel.read(cx).selected()), Some(8));
    let mut next = root_status();
    next.entries
        .retain(|e| e.path != Path::new("docs/deep/new.md"));
    flow.set_root_status(next, cx);
    assert_eq!(cx.read(|cx| panel.read(cx).selected()), Some(8));
    assert_eq!(flow.selected_text(cx).as_deref(), Some("nested topic"));
}

#[gpui::test]
fn a_click_and_enter_open_the_diff_of_the_row(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.show(cx);
    let panel = flow.panel(cx);
    let events = flow.panel_events(cx);
    // A file row opens its diff (M3-06). The event names the group of the
    // row: the same file is in Staged Changes and in Changes, and each
    // group opens its own diff tab.
    let staged = flow.row_of("M guide.md docs", cx);
    flow.click_row(staged, cx);
    let path = flow.root.join("docs/guide.md");
    assert_eq!(
        flow.diff_tabs(cx),
        [(path.clone(), DiffTarget::HeadToIndex)]
    );
    assert!(flow.tab_paths(cx).is_empty());
    assert_eq!(cx.read(|cx| panel.read(cx).selected()), Some(staged));
    let changed = flow.rows(cx).iter().rposition(|r| r == "M guide.md docs");
    flow.show(cx);
    flow.click_row(changed.unwrap(), cx);
    assert_eq!(
        flow.diff_tabs(cx),
        [
            (path.clone(), DiffTarget::HeadToIndex),
            (path.clone(), DiffTarget::IndexToWorkingTree)
        ]
    );
    assert_eq!(
        *events.borrow(),
        [
            GitPanelEvent::OpenDiff {
                path: path.clone(),
                group: GitGroup::Staged
            },
            GitPanelEvent::OpenDiff {
                path,
                group: GitGroup::Changes
            },
        ]
    );

    // A deleted file opens its diff (the old text), but it has no file to
    // open: no button.
    flow.show(cx);
    let gone = flow.row_of("D gone.md", cx);
    flow.click_row(gone, cx);
    assert_eq!(flow.diff_tabs(cx).len(), 3);
    assert!(!flow.shows("git-open-file", cx));
    panel.update(cx, |panel, cx| panel.open_file(gone, cx));
    flow.draw(cx);
    assert_eq!(events.borrow().len(), 3);

    // The button of the selected row opens the file, and only that: the
    // click does not reach the row.
    let conflict = flow.row_of("! merge.md", cx);
    panel.update(cx, |panel, cx| panel.select(conflict, cx));
    flow.draw(cx);
    flow.click("git-open-file", cx);
    assert_eq!(flow.tab_paths(cx), [flow.root.join("merge.md")]);
    assert_eq!(
        events.borrow().last(),
        Some(&GitPanelEvent::OpenFile(flow.root.join("merge.md")))
    );
    assert_eq!(events.borrow().len(), 4);

    // A click on a conflict opens the file (no diff in M3).
    flow.show(cx);
    let conflict = flow.row_of("! merge.md", cx);
    flow.click_row(conflict, cx);
    assert_eq!(flow.tab_paths(cx), [flow.root.join("merge.md")]);
    assert_eq!(flow.diff_tabs(cx).len(), 3);

    // ⏎ on a file row opens its diff too: an untracked file against the
    // index (all lines added).
    flow.show(cx);
    let untracked = flow.row_of("U new.md docs/deep", cx);
    panel.update(cx, |panel, cx| panel.select(untracked, cx));
    flow.keys("enter", cx);
    assert!(flow.diff_tabs(cx).contains(&(
        flow.root.join("docs/deep/new.md"),
        DiffTarget::IndexToWorkingTree
    )));
}

#[gpui::test]
fn arrow_keys_move_collapse_and_expand(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.show(cx);
    let all = flow.rows(cx);
    flow.keys("down down", cx);
    assert_eq!(flow.selected_text(cx), Some(all[2].clone()));
    flow.keys("up", cx);
    assert_eq!(flow.selected_text(cx), Some(all[1].clone()));
    // ← goes to the section title, then collapses it.
    flow.keys("left left", cx);
    assert_eq!(flow.selected_text(cx), Some(all[0].clone()));
    let name = flow
        .root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        flow.rows(cx),
        [
            format!("{name} main"),
            "nested topic".into(),
            "No changes".into()
        ]
    );
    flow.keys("right", cx);
    assert_eq!(flow.rows(cx), all);
    // ⏎ on a section title collapses it too.
    flow.keys("enter", cx);
    assert_eq!(flow.rows(cx).len(), 3);
    // The last row stops ↓.
    flow.keys("down down down down", cx);
    assert_eq!(flow.selected_text(cx).as_deref(), Some("No changes"));
}

#[gpui::test]
fn messages_for_no_git_and_no_repository(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.show(cx);
    assert_eq!(flow.message(cx), None);
    // git features turn off (a bad `git.path`): the reason shows.
    let reason = "git was not found.";
    cx.update(|cx| {
        cx.remove_global::<Git>();
        cx.set_global(GitOff(reason.into()));
    });
    flow.draw(cx);
    assert_eq!(flow.message(cx), Some(GitMessage::Off(reason.into())));
    assert!(flow.shows("git-message", cx));
    assert!(flow.rows(cx).is_empty());
    // While the app looks for git there is no reason yet.
    cx.update(|cx| cx.remove_global::<GitOff>());
    flow.draw(cx);
    assert_eq!(flow.message(cx), Some(GitMessage::Looking));

    // git is back, but the folder is in no repository.
    let other = flow.dir.path().join("plain");
    fs::create_dir_all(&other).unwrap();
    let other = fs::canonicalize(other).unwrap();
    cx.update(|cx| cx.set_global(Git(Arc::new(FakeGitBackend::new()))));
    let (_, view) = cx
        .update(|cx| open_workspace_window(Some(other), cx))
        .expect("the window opens");
    // No forced frame: the panel must draw again by itself when the search
    // for repositories ends with none (#137 review).
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    assert_eq!(cx.read(|cx| panel.read(cx).message(cx)), None, "searching");
    let notified = Rc::new(Cell::new(false));
    let flag = notified.clone();
    cx.update(|cx| cx.observe(&panel, move |_, _| flag.set(true)).detach());
    cx.run_until_parked();
    assert!(notified.get(), "the panel draws again");
    assert_eq!(
        cx.read(|cx| panel.read(cx).message(cx)),
        Some(GitMessage::NoRepository)
    );
}

#[gpui::test]
fn more_than_five_repositories_start_collapsed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let git = Arc::new(FakeGitBackend::new());
    for n in 0..6 {
        let folder = root.join(format!("r{n}"));
        files_in(
            &folder,
            &[(".git/HEAD", "ref: refs/heads/main\n"), ("a.md", "A\n")],
        );
        let repo = git.add_repo(&folder);
        git.set_status(
            &repo,
            status("main", vec![entry("a.md", EntryKind::Untracked)]),
        );
    }
    start_app(&git, None, cx);
    let (handle, view) = cx
        .update(|cx| open_workspace_window(Some(root), cx))
        .expect("the window opens");
    cx.run_until_parked();
    cx.update(|cx| handle.update(cx, |_, window, cx| window.render_frame(cx)))
        .unwrap();
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    let rows = cx.read(|cx| panel.read(cx).rows().to_vec());
    assert_eq!(rows, (0..6).map(GitRow::Repo).collect::<Vec<_>>());
    panel.update(cx, |panel, cx| panel.set_collapsed(2, false, cx));
    assert_eq!(cx.read(|cx| panel.read(cx).rows().len()), 6 + 2);

    // A new git backend finds all repositories again: the sections keep
    // their state (#137 review).
    cx.update(|cx| cx.set_global(Git(git.clone())));
    draw_all(cx);
    assert_eq!(cx.read(|cx| panel.read(cx).repos().len()), 6);
    assert_eq!(cx.read(|cx| panel.read(cx).rows().len()), 6 + 2);
}

#[gpui::test]
fn a_sixth_repository_collapses_the_sections_the_user_did_not_set(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    let git = Arc::new(FakeGitBackend::new());
    let add = |folder: PathBuf| {
        files_in(
            &folder,
            &[(".git/HEAD", "ref: refs/heads/main\n"), ("a.md", "A\n")],
        );
        let repo = git.add_repo(&folder);
        git.set_status(
            &repo,
            status("main", vec![entry("a.md", EntryKind::Untracked)]),
        );
    };
    for n in 0..5 {
        add(root.join(format!("r{n}")));
    }
    let outside = base.join("outside");
    add(outside.clone());
    start_app(&git, None, cx);
    let (_, view) = cx
        .update(|cx| open_workspace_window(Some(root), cx))
        .expect("the window opens");
    draw_all(cx);
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    // Five sections: all expanded (title, group, file each).
    assert_eq!(cx.read(|cx| panel.read(cx).rows().len()), 5 * 3);
    // The user collapses and expands the first one again.
    panel.update(cx, |panel, cx| {
        panel.set_collapsed(0, true, cx);
        panel.set_collapsed(0, false, cx);
    });
    // A file of a sixth repository opens: the sections that the user did
    // not set collapse.
    view.update(cx, |view, cx| {
        view.open_file(outside.join("a.md"), None, cx)
    });
    draw_all(cx);
    assert_eq!(cx.read(|cx| panel.read(cx).repos().len()), 6);
    assert_eq!(cx.read(|cx| panel.read(cx).rows().len()), 3 + 5);
}

#[gpui::test]
fn a_status_that_fails_ends_the_restore(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (root, session_file, git) = long_setup(&dir);
    start_app(&git, Some(session_file.clone()), cx);
    cx.update(|cx| {
        session::restore(cx);
        open_folders(vec![root.clone()], cx);
    });
    draw_all(cx);
    let (handle, view) = cx.read(live_workspaces)[0].clone();
    cx.dispatch_action(handle, ShowGitPanel);
    draw_all(cx);
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    let last = cx.read(|cx| panel.read(cx).rows().len()) - 1;
    panel.update(cx, |panel, cx| panel.select(last, cx));
    draw_all(cx);
    assert!(cx.read(|cx| panel.read(cx).session(cx)).top.is_some());
    cx.quit();

    let mut cx = cx.new_app();
    git.fail_next_status("fatal: index file corrupt");
    start_app(&git, Some(session_file), &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    // The status failed: only the section title shows, and the restore
    // does not wait for a status that will not come.
    assert_eq!(
        cx.read(|cx| panel.read(cx).rows().to_vec()),
        [GitRow::Repo(0)]
    );
    assert!(!cx.read(|cx| panel.read(cx).is_restoring()));
    assert_eq!(cx.read(|cx| panel.read(cx).session(cx)).top, None);
}

/// A workspace whose root repository has [`LONG_UNTRACKED`] untracked
/// files, and a session file.
fn long_setup(dir: &TempDir) -> (PathBuf, PathBuf, Arc<FakeGitBackend>) {
    let root = dir.path().join("work");
    files_in(&root, &[(".git/HEAD", "ref: refs/heads/main\n")]);
    let root = fs::canonicalize(root).unwrap();
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    let entries = (0..LONG_UNTRACKED)
        .map(|n| entry(&format!("f{n:03}.md"), EntryKind::Untracked))
        .collect();
    git.set_status(&repo, status("main", entries));
    (root, dir.path().join("support").join("session.json"), git)
}

fn draw_all(cx: &mut TestAppContext) {
    cx.run_until_parked();
    for handle in cx.windows() {
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn quit_and_start_restore_the_panel_and_its_scroll_place(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (root, session_file, git) = long_setup(&dir);
    start_app(&git, Some(session_file.clone()), cx);
    cx.update(|cx| {
        session::restore(cx);
        open_folders(vec![root.clone()], cx);
    });
    draw_all(cx);
    let (handle, view) = cx.read(live_workspaces)[0].clone();
    cx.dispatch_action(handle, ShowGitPanel);
    draw_all(cx);
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    // Select a row far down: the list scrolls to it.
    let last = cx.read(|cx| panel.read(cx).rows().len()) - 1;
    panel.update(cx, |panel, cx| panel.select(last, cx));
    draw_all(cx);
    let state = cx.read(|cx| panel.read(cx).session(cx));
    let top = state.top.clone().expect("the list scrolled");
    assert_eq!(top.repo, root);
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].git, state);

    let mut cx = cx.new_app();
    start_app(&git, Some(session_file), &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    assert_eq!(
        cx.read(|cx| view.read(cx).sidebar_panel()),
        SidebarPanel::Git
    );
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
    // The status came and the list scrolled: the place is read from the
    // list, not from the session.
    assert!(!cx.read(|cx| panel.read(cx).is_restoring()));
    assert_eq!(cx.read(|cx| panel.read(cx).session(cx)), state);
}

/// Smoke 9.32 (#164): a submodule with a change (its `.git` is a file, its
/// git folder is in the parent's) is a section of its own, with its files.
#[gpui::test]
fn a_submodule_with_a_change_is_its_own_section(cx: &mut TestAppContext) {
    let flow = open(cx);
    let sub_root = flow.root.join("sub");
    files_in(
        &sub_root,
        &[
            (".git", "gitdir: ../.git/modules/sub\n"),
            ("lib.md", "Lib\n"),
        ],
    );
    let sub = flow.git.add_repo(&sub_root);
    flow.git
        .set_git_dir(&sub, flow.root.join(".git/modules/sub"));
    flow.git.set_status(
        &sub,
        status(
            "main",
            vec![entry(
                "lib.md",
                ordinary(Change::Unmodified, Change::Modified),
            )],
        ),
    );
    let mut parent = root_status();
    parent.entries.push(entry(
        "sub",
        EntryKind::Ordinary {
            index: Change::Unmodified,
            worktree: Change::Modified,
            submodule: Some(SubmoduleState {
                commit_changed: false,
                tracked_changes: true,
                untracked_changes: false,
            }),
        },
    ));
    flow.git.set_status(&flow.repo, parent);
    flow.watcher
        .send(vec![FsEvent::Created(sub_root.join(".git"))]);
    flow.draw(cx);
    // The parent lists no row for the submodule: its files are in its own
    // section, after the other repositories.
    let mut expected = expected_rows(&flow.root);
    expected.extend(["sub main".into(), "Changes 1".into(), "M lib.md".into()]);
    assert_eq!(flow.rows(cx), expected);
    assert!(flow.dir.path().exists());
}
