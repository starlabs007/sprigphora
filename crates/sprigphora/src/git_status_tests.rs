//! Git status in the window (issue #123, G-1 to G-3, TDD §9.4): tree
//! badges and folder dots, refresh on watch events, on window focus and on
//! save, at most two status jobs for a burst, branch in the status bar,
//! nested repositories and files outside the workspace; writes through
//! the store run in order and end with a new status (#146). The
//! fake git backend reads nothing and runs nothing; no test writes to the
//! work tree (F-11).

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_git::{
    AheadBehind, BranchStatus, Change, Conflict, EntryKind, GitBackend, GitError, Head, Refusal,
    RepoId, RepoStatus, StatusEntry, SubmoduleState, Upstream,
};
use sprig_test_support::{FakeGitBackend, FakeWatcher, WriteCall};
use sprig_ui::{Badge, FileWatcher, Git, GitStore, GitStoreEvent, WorkspaceView};
use sprig_workspace::FsEvent;
use tempfile::TempDir;

use crate::{
    app::{AppPaths, init_with, open_folders, open_workspace_window},
    search_flow_tests::disk_of,
};

/// The files of the workspace. `nested/` is a repository of its own.
const FILES: [(&str, &str); 6] = [
    (".git/HEAD", "ref: refs/heads/main\n"),
    ("README.md", "# Read me\n"),
    ("docs/guide.md", "Guide\n"),
    ("docs/deep/new.md", "New\n"),
    ("nested/.git/HEAD", "ref: refs/heads/topic\n"),
    ("nested/notes.md", "Notes\n"),
];

struct Flow {
    _dir: TempDir,
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
    watcher: FakeWatcher,
    git: Arc<FakeGitBackend>,
    repo: RepoId,
}

/// A workspace window on [`FILES`], with the fake git backend. The root
/// repository has a modified `docs/guide.md` and an untracked
/// `docs/deep/new.md`, on `main` one commit ahead of `origin/main`.
fn open(cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for (name, text) in FILES {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(&root);
    git.set_status(&repo, root_status(1));
    let nested = git.add_repo(root.join("nested"));
    git.set_status(
        &nested,
        status(
            "topic",
            None,
            vec![entry(
                "notes.md",
                modified(Change::Unmodified, Change::Modified),
            )],
        ),
    );
    let watcher = FakeWatcher::new();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: None,
    };
    cx.update(|cx| {
        init_with(paths, cx);
        cx.set_global(FileWatcher(Arc::new(watcher.clone())));
        cx.set_global(Git(git.clone()));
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
        git,
        repo,
    };
    flow.draw(cx);
    flow
}

fn entry(path: &str, kind: EntryKind) -> StatusEntry {
    StatusEntry {
        path: PathBuf::from(path),
        kind,
    }
}

fn modified(index: Change, worktree: Change) -> EntryKind {
    EntryKind::Ordinary {
        index,
        worktree,
        submodule: None,
    }
}

fn status(branch: &str, ahead_behind: Option<(u32, u32)>, entries: Vec<StatusEntry>) -> RepoStatus {
    RepoStatus {
        branch: BranchStatus {
            oid: Some("0123456789abcdef0123456789abcdef01234567".into()),
            head: Head::Branch(branch.into()),
            upstream: ahead_behind.map(|(ahead, behind)| Upstream {
                name: format!("origin/{branch}"),
                ahead_behind: Some(AheadBehind { ahead, behind }),
            }),
        },
        entries,
        operation: None,
    }
}

/// The status of the root repository, `ahead` commits ahead.
fn root_status(ahead: u32) -> RepoStatus {
    status(
        "main",
        Some((ahead, 0)),
        vec![
            entry(
                "docs/guide.md",
                modified(Change::Unmodified, Change::Modified),
            ),
            entry("docs/deep/new.md", EntryKind::Untracked),
        ],
    )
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

    fn store(&self, cx: &TestAppContext) -> Entity<GitStore> {
        cx.read(|cx| self.view.read(cx).git().clone())
    }

    fn jobs(&self, cx: &TestAppContext) -> usize {
        let store = self.store(cx);
        cx.read(|cx| store.read(cx).jobs_started())
    }

    fn badge(&self, name: &str, cx: &TestAppContext) -> Option<Badge> {
        let path = self.root.join(name);
        cx.read(|cx| {
            let tree = self.view.read(cx).file_tree().unwrap().read(cx);
            tree.badge(&path, cx)
        })
    }

    fn dot(&self, name: &str, cx: &TestAppContext) -> bool {
        let path = self.root.join(name);
        cx.read(|cx| {
            let tree = self.view.read(cx).file_tree().unwrap().read(cx);
            tree.has_dot(&path, cx)
        })
    }

    fn status_branch(&self, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).status_branch(cx))
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        VisualTestContext::from_window(self.handle, cx)
            .debug_bounds(selector)
            .is_some()
    }

    fn send(&self, events: Vec<FsEvent>, cx: &mut TestAppContext) {
        self.watcher.send(events);
        self.draw(cx);
    }

    /// Ask the store for the write `op` on the root repository. The slot
    /// gets the result when the write ends.
    #[allow(clippy::type_complexity)]
    fn write(
        &self,
        op: impl FnOnce(&dyn GitBackend) -> Result<(), GitError> + Send + 'static,
        cx: &mut TestAppContext,
    ) -> Rc<RefCell<Option<Result<(), GitError>>>> {
        let store = self.store(cx);
        let task = store
            .update(cx, |store, cx| store.write(&self.repo, op, cx))
            .expect("the root repository is in the window");
        let slot = Rc::new(RefCell::new(None));
        let sink = slot.clone();
        cx.update(|cx| {
            cx.spawn(async move |_| *sink.borrow_mut() = Some(task.await))
                .detach();
        });
        slot
    }

    /// The events of the store from now on.
    fn store_events(&self, cx: &mut TestAppContext) -> Rc<RefCell<Vec<GitStoreEvent>>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let store = self.store(cx);
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&store, move |_, event: &GitStoreEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        events
    }

    fn is_writing(&self, cx: &TestAppContext) -> bool {
        let store = self.store(cx);
        cx.read(|cx| store.read(cx).is_writing(&self.repo))
    }

    fn activate(&self, handle: AnyWindowHandle, cx: &mut TestAppContext) {
        cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
            .unwrap();
        self.draw(cx);
    }
}

#[gpui::test]
fn badges_and_folder_dots_show(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert_eq!(flow.badge("docs/guide.md", cx), Some(Badge::Modified));
    assert_eq!(flow.badge("docs/deep/new.md", cx), Some(Badge::Untracked));
    assert_eq!(flow.badge("README.md", cx), None);
    assert!(flow.dot("docs", cx));
    assert!(flow.dot("docs/deep", cx));
    // The nested repository has its own status; its folder gets a dot.
    assert_eq!(flow.badge("nested/notes.md", cx), Some(Badge::Modified));
    assert!(flow.dot("nested", cx));
    assert!(!flow.dot("README.md", cx));
    // The root rows show: `docs` and `nested` have a dot, no badge row is
    // visible until a folder opens.
    assert!(flow.shows("git-dot", cx));
    assert!(!flow.shows("git-badge", cx));
    let docs = cx.read(|cx| {
        let tree = flow.view.read(cx).file_tree().unwrap().read(cx);
        tree.workspace()
            .read(cx)
            .tree()
            .find(Path::new("docs"))
            .unwrap()
    });
    let tree = cx.read(|cx| flow.view.read(cx).file_tree().unwrap().clone());
    tree.update(cx, |tree, cx| tree.expand(docs, cx));
    flow.draw(cx);
    assert!(flow.shows("git-badge", cx));
}

#[gpui::test]
fn a_git_index_event_refreshes(cx: &mut TestAppContext) {
    let flow = open(cx);
    let jobs = flow.jobs(cx);
    let mut changed = root_status(1);
    changed.entries.push(entry(
        "README.md",
        EntryKind::Unmerged {
            conflict: Conflict::BothModified,
            submodule: None,
        },
    ));
    flow.git.set_status(&flow.repo, changed);
    flow.send(vec![FsEvent::Modified(flow.root.join(".git/index"))], cx);
    assert_eq!(flow.jobs(cx), jobs + 1);
    assert_eq!(flow.badge("README.md", cx), Some(Badge::Conflict));

    // git writes the index through `index.lock`.
    flow.git.set_status(&flow.repo, root_status(1));
    flow.send(
        vec![FsEvent::Renamed {
            from: flow.root.join(".git/index.lock"),
            to: flow.root.join(".git/index"),
        }],
        cx,
    );
    assert_eq!(flow.badge("README.md", cx), None);

    // Other files of the git folder change nothing.
    let jobs = flow.jobs(cx);
    flow.send(
        vec![
            FsEvent::Created(flow.root.join(".git/index.lock")),
            FsEvent::Modified(flow.root.join(".git/logs/HEAD")),
        ],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs);
}

#[gpui::test]
fn a_new_commit_updates_the_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑1"));
    flow.git.set_status(&flow.repo, root_status(2));
    flow.send(
        vec![FsEvent::Modified(flow.root.join(".git/refs/heads/main"))],
        cx,
    );
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑2"));
}

#[gpui::test]
fn a_burst_of_events_runs_at_most_two_jobs(cx: &mut TestAppContext) {
    let flow = open(cx);
    let jobs = flow.jobs(cx);
    for ix in 0..10 {
        // No run of the executor between the batches: the first job is
        // still running.
        flow.watcher.send(vec![FsEvent::Modified(
            flow.root.join(format!("docs/file-{ix}.md")),
        )]);
    }
    flow.draw(cx);
    assert_eq!(flow.jobs(cx), jobs + 2);
    // Each repository has its own job: an event in `nested/` runs only
    // its status.
    let jobs = flow.jobs(cx);
    flow.send(
        vec![FsEvent::Modified(flow.root.join("nested/notes.md"))],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs + 1);
}

#[gpui::test]
fn window_focus_refreshes(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.activate(flow.handle, cx);
    let (other, _) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    flow.activate(other, cx);
    let jobs = flow.jobs(cx);
    flow.git.set_status(&flow.repo, root_status(3));
    flow.activate(flow.handle, cx);
    // The workspace repository and the nested one.
    assert_eq!(flow.jobs(cx), jobs + 2);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑3"));
}

#[gpui::test]
fn an_equal_status_draws_nothing(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _observe = cx.update(|cx| {
        let notified = notified.clone();
        cx.observe(&store, move |_, _| {
            notified.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
    });
    // Idle: no job (P-8).
    let jobs = flow.jobs(cx);
    flow.draw(cx);
    assert_eq!(flow.jobs(cx), jobs);
    // A refresh that finds the same status does not draw.
    store.update(cx, |store, cx| store.refresh_all(cx));
    flow.draw(cx);
    assert_eq!(flow.jobs(cx), jobs + 2);
    assert_eq!(notified.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[gpui::test]
fn status_bar_shows_the_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("main ↑1"));
    assert!(flow.shows("git-branch", cx));

    // A file of the nested repository: the status bar shows its branch.
    cx.update(|cx| {
        flow.view.update(cx, |view, cx| {
            view.open_file(flow.root.join("nested/notes.md"), None, cx)
        })
    });
    flow.draw(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("topic"));

    // Detached HEAD: the short commit id. The active file is in the nested
    // repository, so go back to a file of the workspace repository first.
    cx.update(|cx| {
        flow.view.update(cx, |view, cx| {
            view.open_file(flow.root.join("README.md"), None, cx)
        })
    });
    let mut detached = root_status(0);
    detached.branch.head = Head::Detached;
    detached.branch.upstream = None;
    flow.git.set_status(&flow.repo, detached);
    flow.send(vec![FsEvent::Modified(flow.root.join(".git/HEAD"))], cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("0123456"));
}

#[gpui::test]
fn a_file_outside_the_workspace_shows_its_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    let outside = tempfile::tempdir().unwrap();
    let outside_root = fs::canonicalize(outside.path()).unwrap();
    let file = outside_root.join("other.md");
    fs::write(&file, "Other\n").unwrap();
    let other = flow.git.add_repo(&outside_root);
    flow.git
        .set_status(&other, status("release", Some((0, 4)), Vec::new()));
    cx.update(|cx| {
        flow.view
            .update(cx, |view, cx| view.open_file(file, None, cx))
    });
    flow.draw(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("release ↓4"));
    let store = flow.store(cx);
    assert!(cx.read(|cx| store.read(cx).repos().contains(&other)));
    // Its git folder is outside the workspace: the window watches it.
    let watched: Vec<PathBuf> = flow.watcher.watched().into_iter().map(|(p, _)| p).collect();
    assert!(watched.contains(&outside_root.join(".git")));

    // The tab closes: the repository goes.
    cx.update(|cx| {
        flow.handle
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(sprig_ui::actions::CloseTab), cx)
            })
            .unwrap()
    });
    flow.draw(cx);
    assert!(!cx.read(|cx| store.read(cx).repos().contains(&other)));
}

#[gpui::test]
fn a_new_git_folder_finds_the_repositories_again(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    let new_root = flow.root.join("docs/deep");
    fs::create_dir_all(new_root.join(".git")).unwrap();
    let new_repo = flow.git.add_repo(&new_root);
    flow.git.set_status(
        &new_repo,
        status("work", None, vec![entry("new.md", EntryKind::Untracked)]),
    );
    flow.send(vec![FsEvent::Created(new_root.join(".git"))], cx);
    assert!(cx.read(|cx| store.read(cx).repos().contains(&new_repo)));
    // The root status still lists `docs/deep/new.md`; the nested
    // repository's entry is the same badge.
    assert_eq!(flow.badge("docs/deep/new.md", cx), Some(Badge::Untracked));
}

#[gpui::test]
fn refreshes_write_nothing(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = disk_of(&flow.root, &FILES);
    flow.send(vec![FsEvent::Modified(flow.root.join(".git/index"))], cx);
    let store = flow.store(cx);
    store.update(cx, |store, cx| store.refresh_all(cx));
    flow.draw(cx);
    assert_eq!(disk_of(&flow.root, &FILES), before);
}

/// Two files outside the workspace, in two repositories.
fn outside_repos(flow: &Flow) -> (TempDir, Vec<(PathBuf, RepoId)>) {
    let outside = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(outside.path()).unwrap();
    let files = ["one", "two"]
        .map(|name| {
            let root = base.join(name);
            fs::create_dir_all(&root).unwrap();
            let file = root.join("file.md");
            fs::write(&file, "Text\n").unwrap();
            let id = flow.git.add_repo(&root);
            flow.git.set_status(&id, status(name, None, Vec::new()));
            (file, id)
        })
        .to_vec();
    (outside, files)
}

#[gpui::test]
fn two_outside_files_opened_together_find_both_repositories(cx: &mut TestAppContext) {
    let flow = open(cx);
    let (_outside, files) = outside_repos(&flow);
    // No run of the executor between the two: the second discovery starts
    // while the first one runs (#135).
    cx.update(|cx| {
        flow.view.update(cx, |view, cx| {
            for (file, _) in &files {
                view.open_file(file.clone(), None, cx);
            }
        })
    });
    flow.draw(cx);
    let store = flow.store(cx);
    let repos = cx.read(|cx| store.read(cx).repos());
    for (_, id) in &files {
        assert!(repos.contains(id), "{} is tracked", id.root().display());
    }
    assert_eq!(flow.status_branch(cx).as_deref(), Some("two"));
}

#[gpui::test]
fn an_outside_file_by_a_symlink_shows_its_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    let (outside, files) = outside_repos(&flow);
    let (file, id) = &files[0];
    // A folder link, as `/tmp` on macOS: git gives the real root (#135).
    let link = outside.path().join("link");
    std::os::unix::fs::symlink(file.parent().unwrap(), &link).unwrap();
    let linked_file = link.join(file.file_name().unwrap());
    cx.update(|cx| {
        flow.view
            .update(cx, |view, cx| view.open_file(linked_file.clone(), None, cx))
    });
    flow.draw(cx);
    assert_eq!(flow.status_branch(cx).as_deref(), Some("one"));
    // A save refreshes its repository.
    let jobs = flow.jobs(cx);
    let store = flow.store(cx);
    store.update(cx, |store, cx| store.refresh_path(&linked_file, cx));
    flow.draw(cx);
    assert_eq!(flow.jobs(cx), jobs + 1);
    assert!(cx.read(|cx| store.read(cx).repos().contains(id)));
}

#[gpui::test]
fn an_edit_in_a_submodule_refreshes_its_parent(cx: &mut TestAppContext) {
    let flow = open(cx);
    // A submodule: its `.git` is a file, its git folder is in the parent's.
    let sub_root = flow.root.join("sub");
    fs::create_dir_all(&sub_root).unwrap();
    fs::write(sub_root.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
    fs::write(sub_root.join("lib.md"), "Lib\n").unwrap();
    let sub = flow.git.add_repo(&sub_root);
    flow.git
        .set_git_dir(&sub, flow.root.join(".git/modules/sub"));
    let sub_changed = EntryKind::Ordinary {
        index: Change::Unmodified,
        worktree: Change::Modified,
        submodule: Some(SubmoduleState {
            commit_changed: false,
            tracked_changes: true,
            untracked_changes: false,
        }),
    };
    let mut parent = root_status(1);
    parent.entries.push(entry("sub", sub_changed));
    flow.git.set_status(&flow.repo, parent);
    flow.git.set_status(
        &sub,
        status(
            "main",
            None,
            vec![entry(
                "lib.md",
                modified(Change::Unmodified, Change::Modified),
            )],
        ),
    );
    flow.send(vec![FsEvent::Created(sub_root.join(".git"))], cx);
    assert!(flow.dot("sub", cx));

    // The edit is undone: both statuses are clean of it.
    flow.git.set_status(&flow.repo, root_status(1));
    flow.git.set_status(&sub, status("main", None, Vec::new()));
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Modified(sub_root.join("lib.md"))], cx);
    assert_eq!(flow.jobs(cx), jobs + 2);
    assert!(!flow.dot("sub", cx));
}

#[gpui::test]
fn no_git_stops_a_discovery_that_runs(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    // A discovery starts, and git goes before it ends (a bad `git.path`).
    cx.update(|cx| {
        store.update(cx, |store, cx| store.set_workspace(flow.root.clone(), cx));
        cx.remove_global::<Git>();
    });
    flow.draw(cx);
    // The discovery of the old git adds nothing back (#135).
    assert!(cx.read(|cx| store.read(cx).repos().is_empty()));
    assert_eq!(flow.status_branch(cx), None);
}

#[gpui::test]
fn a_removed_repository_folder_finds_the_repositories_again(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    let nested_root = flow.root.join("nested");
    let nested = RepoId::new(&nested_root);
    assert!(cx.read(|cx| store.read(cx).repos().contains(&nested)));
    fs::remove_dir_all(&nested_root).unwrap();
    flow.git.remove_repo(&nested);
    // The watcher reports only the folder, not its `.git` (#135).
    flow.send(vec![FsEvent::Removed(nested_root)], cx);
    assert!(!cx.read(|cx| store.read(cx).repos().contains(&nested)));
    assert!(cx.read(|cx| store.read(cx).repos().contains(&flow.repo)));
}

#[gpui::test]
fn an_outside_file_in_no_repository_shows_no_branch(cx: &mut TestAppContext) {
    let flow = open(cx);
    let outside = tempfile::tempdir().unwrap();
    let file = fs::canonicalize(outside.path()).unwrap().join("loose.md");
    fs::write(&file, "Loose\n").unwrap();
    cx.update(|cx| {
        flow.view
            .update(cx, |view, cx| view.open_file(file, None, cx))
    });
    flow.draw(cx);
    // Not the workspace branch: the file is not in that repository (#135).
    assert_eq!(flow.status_branch(cx), None);
    assert!(!flow.shows("git-branch", cx));
}

/// Write `rules` to `.gitignore` at the workspace root and send its event:
/// the store reads the rules again (#132).
fn set_gitignore(flow: &Flow, rules: &str, cx: &mut TestAppContext) {
    let path = flow.root.join(".gitignore");
    fs::write(&path, rules).unwrap();
    flow.send(vec![FsEvent::Modified(path)], cx);
}

#[gpui::test]
fn events_only_in_ignored_folders_start_no_status(cx: &mut TestAppContext) {
    let flow = open(cx);
    set_gitignore(&flow, "target/\n", cx);
    let jobs = flow.jobs(cx);
    flow.send(
        vec![
            FsEvent::Created(flow.root.join("target/debug/build/a.o")),
            FsEvent::Modified(flow.root.join("target/debug/sprig")),
            FsEvent::Removed(flow.root.join("target/debug/old.d")),
            FsEvent::Rescan(flow.root.join("target/debug")),
        ],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs, "ignored paths only");

    // An ignored path and a tracked path: one status.
    flow.send(
        vec![
            FsEvent::Modified(flow.root.join("target/debug/sprig")),
            FsEvent::Modified(flow.root.join("docs/guide.md")),
        ],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs + 1);

    // A `.gitignore` in an ignored folder (written by `npm install`) does
    // not count either.
    let jobs = flow.jobs(cx);
    flow.send(
        vec![FsEvent::Created(flow.root.join("target/pkg/.gitignore"))],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs);
}

#[gpui::test]
fn a_changed_gitignore_refreshes_and_applies_its_rules(cx: &mut TestAppContext) {
    let flow = open(cx);
    let jobs = flow.jobs(cx);
    // The new rule ignores `docs/deep/`: git no longer lists `new.md`.
    flow.git.set_status(
        &flow.repo,
        status(
            "main",
            Some((1, 0)),
            vec![entry(
                "docs/guide.md",
                modified(Change::Unmodified, Change::Modified),
            )],
        ),
    );
    set_gitignore(&flow, "deep/\n", cx);
    assert_eq!(flow.jobs(cx), jobs + 1, "the change refreshes");
    assert_eq!(flow.badge("docs/deep/new.md", cx), None);

    let jobs = flow.jobs(cx);
    flow.send(
        vec![FsEvent::Modified(flow.root.join("docs/deep/new.md"))],
        cx,
    );
    assert_eq!(flow.jobs(cx), jobs, "the new rule applies");

    // `info/exclude` counts too, and a change to it refreshes.
    fs::create_dir_all(flow.root.join(".git/info")).unwrap();
    let exclude = flow.root.join(".git/info/exclude");
    fs::write(&exclude, "*.tmp\n").unwrap();
    flow.send(vec![FsEvent::Modified(exclude)], cx);
    assert_eq!(flow.jobs(cx), jobs + 1);
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Created(flow.root.join("docs/a.tmp"))], cx);
    assert_eq!(flow.jobs(cx), jobs);
}

#[gpui::test]
fn a_gitignore_that_matches_its_own_name_still_reloads(cx: &mut TestAppContext) {
    let flow = open(cx);
    // `.*` matches `.gitignore` itself; git still reads the file.
    set_gitignore(&flow, ".*\ntarget/\n", cx);
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Modified(flow.root.join("target/a.o"))], cx);
    assert_eq!(flow.jobs(cx), jobs, "the rules apply");

    // The edit is not skipped: it refreshes, and the rules load again.
    set_gitignore(&flow, ".*\n", cx);
    assert_eq!(flow.jobs(cx), jobs + 1);
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Modified(flow.root.join("target/a.o"))], cx);
    assert_eq!(flow.jobs(cx), jobs + 1, "`target/` is no longer ignored");
}

#[gpui::test]
fn a_removed_gitignore_clears_its_rules(cx: &mut TestAppContext) {
    let flow = open(cx);
    set_gitignore(&flow, "target/\n", cx);
    let path = flow.root.join(".gitignore");
    fs::remove_file(&path).unwrap();
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Removed(path)], cx);
    assert_eq!(flow.jobs(cx), jobs + 1, "the removal refreshes");
    let jobs = flow.jobs(cx);
    flow.send(vec![FsEvent::Modified(flow.root.join("target/a.o"))], cx);
    assert_eq!(flow.jobs(cx), jobs + 1, "`target/` is no longer ignored");
}

#[gpui::test]
fn a_write_ends_with_a_new_status_and_a_base_event(cx: &mut TestAppContext) {
    let flow = open(cx);
    let jobs = flow.jobs(cx);
    let events = flow.store_events(cx);
    let paths = vec![PathBuf::from("docs/guide.md")];
    let repo = flow.repo.clone();
    let result = flow.write(move |git| git.stage(&repo, &paths), cx);
    assert!(flow.is_writing(cx));
    flow.draw(cx);
    assert!(matches!(*result.borrow(), Some(Ok(()))));
    assert!(!flow.is_writing(cx));
    let store = flow.store(cx);
    let (_, status) = cx
        .read(|cx| store.read(cx).file_status(&flow.root.join("docs/guide.md")))
        .unwrap();
    assert_eq!(
        status.entries[0],
        entry(
            "docs/guide.md",
            modified(Change::Modified, Change::Unmodified)
        )
    );
    // A status after the write, and the gutter reads its base again.
    assert_eq!(flow.jobs(cx), jobs + 1);
    let base_events = events
        .borrow()
        .iter()
        .filter(|event| **event == GitStoreEvent::BaseChanged(flow.repo.clone()))
        .count();
    assert_eq!(base_events, 1);
}

#[gpui::test]
fn writes_run_in_the_order_they_were_asked_for(cx: &mut TestAppContext) {
    let flow = open(cx);
    let order = Arc::new(Mutex::new(Vec::new()));
    let guide = vec![PathBuf::from("docs/guide.md")];
    let results: Vec<_> = [true, false, true]
        .into_iter()
        .enumerate()
        .map(|(number, stage)| {
            let (order, repo, paths) = (order.clone(), flow.repo.clone(), guide.clone());
            flow.write(
                move |git| {
                    order.lock().unwrap().push(number);
                    if stage {
                        git.stage(&repo, &paths)
                    } else {
                        git.unstage(&repo, &paths)
                    }
                },
                cx,
            )
        })
        .collect();
    flow.draw(cx);
    assert_eq!(*order.lock().unwrap(), [0, 1, 2]);
    assert!(
        results
            .iter()
            .all(|result| matches!(*result.borrow(), Some(Ok(()))))
    );
    let calls = flow.git.write_calls();
    assert!(matches!(
        &calls[..],
        [
            WriteCall::Stage { .. },
            WriteCall::Unstage { .. },
            WriteCall::Stage { .. }
        ]
    ));
    assert_eq!(
        flow.git.status(&flow.repo).unwrap().entries[0],
        entry(
            "docs/guide.md",
            modified(Change::Modified, Change::Unmodified)
        )
    );
}

#[gpui::test]
fn a_failed_write_gives_its_error_and_still_refreshes(cx: &mut TestAppContext) {
    let flow = open(cx);
    let jobs = flow.jobs(cx);
    flow.git.fail_next_write(GitError::Refused {
        command: "add",
        reason: Refusal::Locked,
        message: "index.lock': File exists".into(),
    });
    let (repo, paths) = (flow.repo.clone(), vec![PathBuf::from("docs/guide.md")]);
    let result = flow.write(move |git| git.stage(&repo, &paths), cx);
    flow.draw(cx);
    assert!(matches!(
        *result.borrow(),
        Some(Err(GitError::Refused {
            reason: Refusal::Locked,
            ..
        }))
    ));
    // git can change something before it fails: the status runs again.
    assert_eq!(flow.jobs(cx), jobs + 1);
    assert!(!flow.is_writing(cx));
}

#[gpui::test]
fn no_write_for_a_repository_that_is_not_in_the_window(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    let task = store.update(cx, |store, cx| {
        store.write(&RepoId::new("/elsewhere"), |_| Ok(()), cx)
    });
    assert!(task.is_none());
}

#[gpui::test]
fn a_write_runs_to_its_end_when_its_repository_leaves_the_window(cx: &mut TestAppContext) {
    let flow = open(cx);
    let store = flow.store(cx);
    let (_outside, files) = outside_repos(&flow);
    let (file, repo) = files[0].clone();
    store.update(cx, |store, cx| store.set_outside_files(&[file], cx));
    flow.draw(cx);
    assert!(cx.read(|cx| store.read(cx).repos().contains(&repo)));

    // The last tab of the outside file closes right after the write was
    // asked for, before it ran (#154 review).
    let paths = vec![PathBuf::from("file.md")];
    let task = store.update(cx, |store, cx| {
        let op_repo = repo.clone();
        let task = store
            .write(&repo, move |git| git.stage(&op_repo, &paths), cx)
            .unwrap();
        store.set_outside_files(&[], cx);
        task
    });
    assert!(!cx.read(|cx| store.read(cx).repos().contains(&repo)));
    let result = Rc::new(RefCell::new(None));
    let sink = result.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| *sink.borrow_mut() = Some(task.await))
            .detach();
    });
    flow.draw(cx);
    assert!(matches!(*result.borrow(), Some(Ok(()))));
    assert!(matches!(
        &flow.git.write_calls()[..],
        [WriteCall::Stage { repo: called, .. }] if *called == repo
    ));
    assert!(!cx.read(|cx| store.read(cx).is_writing(&repo)));
}
