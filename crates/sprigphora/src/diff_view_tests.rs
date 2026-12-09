//! Diff tabs (issue #126, G-7, G-8, G-10, TDD §9.5): the versions of each
//! target, close and ⌘⇧T, the session, and File ▸ Compare with HEAD. The
//! fake git backend reads nothing and runs nothing; no test writes to the
//! work tree (F-11).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{BlobRev, BranchStatus, Change, EntryKind, Head, RepoId, RepoStatus, StatusEntry};
use sprig_settings::DiffLayout;
use sprig_test_support::{FakeGitBackend, FakeWatcher};
use sprig_ui::{
    DiffContent, DiffView, FileWatcher, Git, WorkspaceView,
    actions::{CompareWithHead, ReopenClosedTab},
};
use sprig_workspace::{DiffTarget, read_session};
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, live_workspaces, open_folders},
    session,
};

/// The file of the tests, in `HEAD`, in the index and on disk.
const FILE: &str = "notes.md";
const HEAD_TEXT: &str = "title\nhead line\nend\n";
const INDEX_TEXT: &str = "title\nindex line\nend\n";
const DISK_TEXT: &str = "title\ndisk line\nend\n";

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    session_file: PathBuf,
}

/// A repository with [`FILE`] staged and changed again.
fn setup(dir: &TempDir) -> (PathBuf, Arc<FakeGitBackend>) {
    let root = dir.path().join("work");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(root.join(FILE), DISK_TEXT).unwrap();
    let root = fs::canonicalize(root).unwrap();
    let git = Arc::new(FakeGitBackend::new());
    let repo: RepoId = git.add_repo(&root);
    git.set_status(
        &repo,
        RepoStatus {
            branch: BranchStatus {
                oid: None,
                head: Head::Branch("main".into()),
                upstream: None,
            },
            entries: vec![StatusEntry {
                path: PathBuf::from(FILE),
                kind: EntryKind::Ordinary {
                    index: Change::Modified,
                    worktree: Change::Modified,
                    submodule: None,
                },
            }],
        },
    );
    git.set_blob(&repo, BlobRev::Head, FILE, Some(HEAD_TEXT.as_bytes()));
    git.set_blob(&repo, BlobRev::Index, FILE, Some(INDEX_TEXT.as_bytes()));
    (root, git)
}

fn start_app(git: &Arc<FakeGitBackend>, session_file: &Path, cx: &mut TestAppContext) {
    cx.update(|cx| {
        init_with(
            AppPaths {
                settings: None,
                default_settings: None,
                session: Some(session_file.to_path_buf()),
            },
            cx,
        );
        cx.set_global(FileWatcher(Arc::new(FakeWatcher::new())));
        cx.set_global(Git(git.clone()));
    });
}

fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let (root, git) = setup(&dir);
    let session_file = dir.path().join("support/session.json");
    start_app(&git, &session_file, cx);
    cx.update(|cx| open_folders(vec![root.clone()], cx));
    draw_all(cx);
    let (handle, view) = cx.read(live_workspaces)[0].clone();
    Flow {
        _dir: dir,
        handle,
        view,
        root,
        session_file,
    }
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

impl Flow {
    fn file(&self) -> PathBuf {
        self.root.join(FILE)
    }

    fn open_diff(&self, target: DiffTarget, cx: &mut TestAppContext) -> Entity<DiffView> {
        let path = self.file();
        self.view
            .update(cx, |view, cx| view.open_diff(path, target, cx));
        draw_all(cx);
        self.active_diff(cx).expect("a diff tab is active")
    }

    fn active_diff(&self, cx: &TestAppContext) -> Option<Entity<DiffView>> {
        cx.read(|cx| self.view.read(cx).diff().cloned())
    }

    fn diff_tabs(&self, cx: &TestAppContext) -> Vec<(DiffTarget, DiffLayout)> {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tab_diffs(cx)
                .iter()
                .map(|d| (d.read(cx).target(), d.read(cx).layout()))
                .collect()
        })
    }
}

/// The changed line pair of a diff: old and new text.
fn changed_pair(diff: &Entity<DiffView>, cx: &TestAppContext) -> (String, String) {
    cx.read(|cx| {
        let diff = diff.read(cx);
        let Some(model) = diff.model() else {
            panic!("no diff: {:?}", diff.content());
        };
        let rows = model.side_rows();
        let changed = rows
            .iter()
            .find_map(|row| match *row {
                sprig_diff::SideRow::Changed { old, new } => Some((old, new)),
                _ => None,
            })
            .expect("a changed pair");
        (
            model.old_line(changed.0).to_owned(),
            model.new_line(changed.1).to_owned(),
        )
    })
}

#[gpui::test]
fn each_target_shows_its_two_versions(cx: &mut TestAppContext) {
    let flow = open(cx);
    let pairs = [
        (DiffTarget::IndexToWorkingTree, ("index line", "disk line")),
        (DiffTarget::HeadToIndex, ("head line", "index line")),
        (DiffTarget::HeadToWorkingTree, ("head line", "disk line")),
    ];
    for (target, (old, new)) in pairs {
        let diff = flow.open_diff(target, cx);
        assert_eq!(
            changed_pair(&diff, cx),
            (old.to_owned(), new.to_owned()),
            "{target:?}"
        );
    }
    // One tab per target; the same target goes to its open tab.
    flow.open_diff(DiffTarget::HeadToIndex, cx);
    assert_eq!(flow.diff_tabs(cx).len(), 3);
    // The tab bar, the breadcrumb and the status bar name the diff.
    cx.read(|cx| {
        let view = flow.view.read(cx);
        assert_eq!(
            view.breadcrumb_parts(cx),
            ["work", "notes.md (HEAD ↔ Index)"]
        );
        assert!(view.status_values(cx).diff);
    });
}

#[gpui::test]
fn a_closed_diff_tab_reopens_with_its_target_and_layout(cx: &mut TestAppContext) {
    let flow = open(cx);
    let diff = flow.open_diff(DiffTarget::HeadToIndex, cx);
    diff.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    let id = cx.read(|cx| {
        let view = flow.view.read(cx);
        view.workspace()
            .unwrap()
            .read(cx)
            .state()
            .active_tab()
            .unwrap()
            .id
    });
    flow.handle
        .update(cx, |_, window, cx| {
            flow.view
                .update(cx, |view, cx| view.close_tab_id(id, window, cx));
        })
        .unwrap();
    draw_all(cx);
    assert!(flow.diff_tabs(cx).is_empty());
    cx.dispatch_action(flow.handle, ReopenClosedTab);
    draw_all(cx);
    assert_eq!(
        flow.diff_tabs(cx),
        [(DiffTarget::HeadToIndex, DiffLayout::Inline)]
    );
}

#[gpui::test]
fn compare_with_head_opens_the_diff_of_the_active_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    let path = flow.file();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    draw_all(cx);
    cx.dispatch_action(flow.handle, CompareWithHead);
    draw_all(cx);
    let diff = flow.active_diff(cx).expect("a diff tab opens");
    assert_eq!(
        cx.read(|cx| diff.read(cx).target()),
        DiffTarget::HeadToWorkingTree
    );
    assert_eq!(
        changed_pair(&diff, cx),
        ("head line".to_owned(), "disk line".to_owned())
    );
}

#[gpui::test]
fn quit_and_start_restore_the_diff_tabs(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.open_diff(DiffTarget::IndexToWorkingTree, cx);
    let staged = flow.open_diff(DiffTarget::HeadToIndex, cx);
    staged.update(cx, |diff, cx| diff.set_layout(DiffLayout::Inline, cx));
    draw_all(cx);
    let (root, session_file) = (flow.root.clone(), flow.session_file.clone());
    cx.quit();
    let saved = read_session(&session_file).unwrap().unwrap();
    assert_eq!(saved.windows[0].tabs.len(), 2);

    let mut cx = cx.new_app();
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_blob(&repo, BlobRev::Head, FILE, Some(HEAD_TEXT.as_bytes()));
    git.set_blob(&repo, BlobRev::Index, FILE, Some(INDEX_TEXT.as_bytes()));
    git.set_status(&repo, RepoStatus::default());
    start_app(&git, &session_file, &mut cx);
    cx.update(session::restore);
    draw_all(&mut cx);
    let (_, view) = cx.read(live_workspaces)[0].clone();
    let tabs: Vec<_> = cx.read(|cx| {
        view.read(cx)
            .tab_diffs(cx)
            .iter()
            .map(|d| (d.read(cx).target(), d.read(cx).layout()))
            .collect()
    });
    assert_eq!(
        tabs,
        [
            (DiffTarget::IndexToWorkingTree, DiffLayout::SideBySide),
            (DiffTarget::HeadToIndex, DiffLayout::Inline),
        ]
    );
    // The active tab of the session is active again, and it has its diff.
    let active = cx.read(|cx| view.read(cx).diff().cloned()).unwrap();
    assert!(matches!(
        cx.read(|cx| active.read(cx).content().clone()),
        DiffContent::Diff(_)
    ));
    assert_eq!(
        cx.read(|cx| active.read(cx).target()),
        DiffTarget::HeadToIndex
    );
}
