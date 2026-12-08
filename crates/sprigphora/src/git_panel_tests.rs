//! The Git panel (issue #124, G-2, TDD §9.4): sections and groups, update
//! in place, open on click and ⏎, keys, messages for no repository and no
//! git, many repositories, and session restore. The fake git backend reads
//! nothing and runs nothing; no test writes to the work tree (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{BranchStatus, Change, Conflict, EntryKind, Head, RepoId, RepoStatus, StatusEntry};
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    FileWatcher, Git, GitMessage, GitOff, GitPanel, GitRow, SidebarPanel, WorkspaceView,
    actions::ShowGitPanel,
};
use sprig_workspace::{FsEvent, read_session};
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

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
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

    // The selected row goes away: the selection keeps its place.
    let ix = cx.read(|cx| panel.read(cx).selected()).unwrap();
    let mut next = root_status();
    next.entries
        .retain(|e| e.path != Path::new("docs/deep/new.md"));
    flow.set_root_status(next, cx);
    let selected = cx.read(|cx| panel.read(cx).selected());
    assert_eq!(selected, Some(ix.min(flow.rows(cx).len() - 1)));
}

#[gpui::test]
fn a_click_and_enter_open_the_file_of_the_row(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.show(cx);
    let panel = flow.panel(cx);
    // Until the diff view (M3-06), a file row opens the file.
    let staged = flow.row_of("M guide.md docs", cx);
    panel.update(cx, |panel, cx| panel.activate(staged, cx));
    flow.draw(cx);
    assert_eq!(flow.tab_paths(cx), [flow.root.join("docs/guide.md")]);

    // A deleted file has nothing to open.
    let gone = flow.row_of("D gone.md", cx);
    panel.update(cx, |panel, cx| {
        panel.activate(gone, cx);
        panel.open_file(gone, cx);
    });
    flow.draw(cx);
    assert_eq!(flow.tab_paths(cx).len(), 1);

    // The row button opens the file.
    let conflict = flow.row_of("! merge.md", cx);
    panel.update(cx, |panel, cx| panel.open_file(conflict, cx));
    flow.draw(cx);
    assert_eq!(
        flow.tab_paths(cx),
        [flow.root.join("docs/guide.md"), flow.root.join("merge.md")]
    );

    // ⏎ on a file row opens it too.
    flow.show(cx);
    let untracked = flow.row_of("U new.md docs/deep", cx);
    panel.update(cx, |panel, cx| panel.select(untracked, cx));
    flow.keys("enter", cx);
    assert!(
        flow.tab_paths(cx)
            .contains(&flow.root.join("docs/deep/new.md"))
    );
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
    let (handle, view) = cx
        .update(|cx| open_workspace_window(Some(other), cx))
        .expect("the window opens");
    cx.run_until_parked();
    cx.update(|cx| handle.update(cx, |_, window, cx| window.render_frame(cx)))
        .unwrap();
    let panel = cx.read(|cx| view.read(cx).git_panel().clone());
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
    let state = cx.read(|cx| panel.read(cx).session());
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
    assert_eq!(cx.read(|cx| panel.read(cx).session()), state);
}
