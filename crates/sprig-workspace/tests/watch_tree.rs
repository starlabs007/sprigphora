//! The file tree follows watch events (W-7, #54): with the fake watcher of
//! `sprig-test-support`, and with the real `notify` watcher for the file
//! and git operations of the manual smoke steps (#164).
//!
//! Node ids stand for expansion and selection: the UI keeps both by id.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use sprig_test_support::FakeWatcher;
use sprig_workspace::{
    FileTree, FsEvent, NodeId, NodeKind, NotifyWatcher, Recursion, WatchHandle, Watcher, Workspace,
    resolve_tree_changes,
};
use tempfile::TempDir;

/// Longest wait for the real watcher. FSEvents is usually much faster.
const REAL_WATCH_TIMEOUT: Duration = Duration::from_secs(10);

/// A workspace with `docs/a.md`, `docs/sub/b.md`, `other/` and `top.md`,
/// with all folders loaded, watched by a fake watcher.
struct Flow {
    _dir: TempDir,
    root: PathBuf,
    workspace: Workspace,
    watcher: FakeWatcher,
    batches: Arc<Mutex<Vec<Vec<FsEvent>>>>,
    _handle: WatchHandle,
}

impl Flow {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["docs/sub", "other"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        for file in ["docs/a.md", "docs/sub/b.md", "top.md"] {
            fs::write(dir.path().join(file), file).unwrap();
        }
        let mut workspace = Workspace::open(dir.path()).unwrap();
        let root = workspace.root().to_path_buf();
        let tree = workspace.tree_mut();
        tree.load_blocking(tree.root()).unwrap();
        for folder in ["docs", "docs/sub", "other"] {
            let id = tree.find(Path::new(folder)).unwrap();
            tree.load_blocking(id).unwrap();
        }
        let watcher = FakeWatcher::new();
        let batches = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let batches = batches.clone();
            Arc::new(move |batch| batches.lock().unwrap().push(batch))
        };
        let handle = watcher.watch(&root, Recursion::Recursive, sink).unwrap();
        Self {
            _dir: dir,
            root,
            workspace,
            watcher,
            batches,
            _handle: handle,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn tree(&self) -> &FileTree {
        self.workspace.tree()
    }

    fn id(&self, relative: &str) -> Option<NodeId> {
        self.tree().find(Path::new(relative))
    }

    /// Send a batch and apply what the sink got, as the UI does: resolve,
    /// apply, then read the rescanned folders again.
    fn send(&mut self, batch: Vec<FsEvent>) {
        self.watcher.send(batch);
        let batches = std::mem::take(&mut *self.batches.lock().unwrap());
        for batch in batches {
            let loaded = self.tree().loaded_folders();
            let changes = resolve_tree_changes(&batch, &self.root, &loaded);
            let tree = self.workspace.tree_mut();
            for change in &changes {
                for folder in tree.apply_change(change) {
                    tree.load_blocking(folder).unwrap();
                }
            }
        }
    }
}

#[test]
fn create_and_remove() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    fs::write(flow.path("docs/new.md"), "x").unwrap();
    fs::create_dir(flow.path("other/folder")).unwrap();
    fs::remove_file(flow.path("top.md")).unwrap();
    flow.send(vec![
        FsEvent::Created(flow.path("docs/new.md")),
        FsEvent::Created(flow.path("other/folder")),
        FsEvent::Removed(flow.path("top.md")),
    ]);
    assert!(flow.id("docs/new.md").is_some());
    let folder = flow.id("other/folder").unwrap();
    assert_eq!(flow.tree().node(folder).unwrap().kind(), NodeKind::Folder);
    assert_eq!(flow.id("top.md"), None);
    assert_eq!(flow.id("docs/a.md"), Some(a), "other nodes keep their ids");
}

#[test]
fn rename_and_move_keep_the_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    let sub = flow.id("docs/sub").unwrap();
    let b = flow.id("docs/sub/b.md").unwrap();
    fs::rename(flow.path("docs/a.md"), flow.path("docs/renamed.md")).unwrap();
    fs::rename(flow.path("docs/sub"), flow.path("other/sub")).unwrap();
    flow.send(vec![
        FsEvent::Renamed {
            from: flow.path("docs/a.md"),
            to: flow.path("docs/renamed.md"),
        },
        FsEvent::Renamed {
            from: flow.path("docs/sub"),
            to: flow.path("other/sub"),
        },
    ]);
    assert_eq!(flow.id("docs/renamed.md"), Some(a));
    // The moved folder keeps its id and its loaded children.
    assert_eq!(flow.id("other/sub"), Some(sub));
    assert_eq!(flow.id("other/sub/b.md"), Some(b));
    assert_eq!(flow.id("docs/sub"), None);
}

#[test]
fn a_save_with_temp_file_and_rename_keeps_the_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    // The temp file shows in one batch, and is renamed over the file in
    // the next one (as other editors save).
    let temp = flow.path("docs/.a.md.tmp");
    fs::write(&temp, "new").unwrap();
    flow.send(vec![FsEvent::Created(temp.clone())]);
    assert!(flow.id("docs/.a.md.tmp").is_some());
    fs::rename(&temp, flow.path("docs/a.md")).unwrap();
    flow.send(vec![FsEvent::Renamed {
        from: temp,
        to: flow.path("docs/a.md"),
    }]);
    assert_eq!(flow.id("docs/a.md"), Some(a));
    assert_eq!(flow.id("docs/.a.md.tmp"), None);
}

/// A case-only rename on a volume that ignores case (the macOS default):
/// one node, with the new name and the same id (#84 review).
#[test]
fn case_only_rename_keeps_one_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    if !flow.path("docs/A.md").exists() {
        // A volume that knows case: nothing to test.
        return;
    }
    fs::rename(flow.path("docs/a.md"), flow.path("docs/A.md")).unwrap();
    flow.send(vec![FsEvent::Renamed {
        from: flow.path("docs/a.md"),
        to: flow.path("docs/A.md"),
    }]);
    let docs = flow.id("docs").unwrap();
    let names: Vec<String> = flow
        .tree()
        .node(docs)
        .unwrap()
        .children()
        .unwrap()
        .iter()
        .map(|&id| flow.tree().node(id).unwrap().name_lossy().into_owned())
        .collect();
    assert_eq!(names, ["sub", "A.md"]);
    assert_eq!(flow.id("docs/A.md"), Some(a));
}

/// The batch of a real move just after a write (#196): FSEvents gives the
/// old path the flags of the write too, so `Modified(old)` comes before the
/// rename. The node is kept.
#[test]
fn a_write_event_before_a_move_keeps_the_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    fs::rename(flow.path("docs/a.md"), flow.path("docs/sub/a.md")).unwrap();
    flow.send(vec![
        FsEvent::Modified(flow.path("docs/a.md")),
        FsEvent::Renamed {
            from: flow.path("docs/a.md"),
            to: flow.path("docs/sub/a.md"),
        },
    ]);
    assert_eq!(flow.id("docs/sub/a.md"), Some(a), "the node is kept");
    assert_eq!(flow.id("docs/a.md"), None);
}

/// The same for the new path: a `Created(new)` before the rename does not
/// add a node that the rename then keeps (#196).
#[test]
fn a_create_event_of_the_new_path_before_a_rename_keeps_the_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    fs::rename(flow.path("docs/a.md"), flow.path("docs/renamed.md")).unwrap();
    flow.send(vec![
        FsEvent::Created(flow.path("docs/renamed.md")),
        FsEvent::Modified(flow.path("docs/a.md")),
        FsEvent::Renamed {
            from: flow.path("docs/a.md"),
            to: flow.path("docs/renamed.md"),
        },
    ]);
    assert_eq!(flow.id("docs/renamed.md"), Some(a), "the node is kept");
    assert_eq!(flow.id("docs/a.md"), None);
}

/// A save through a temp file in one batch, with an event of the file
/// before the rename: the file keeps its node, and the temp file does not
/// show (#196).
#[test]
fn a_save_with_temp_file_in_one_batch_keeps_the_node() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    let temp = flow.path("docs/a.md.tmp");
    fs::write(&temp, "new").unwrap();
    fs::rename(&temp, flow.path("docs/a.md")).unwrap();
    flow.send(vec![
        FsEvent::Created(temp.clone()),
        FsEvent::Modified(flow.path("docs/a.md")),
        FsEvent::Renamed {
            from: temp,
            to: flow.path("docs/a.md"),
        },
    ]);
    assert_eq!(flow.id("docs/a.md"), Some(a), "the node is kept");
    assert_eq!(flow.id("docs/a.md.tmp"), None);
}

/// A new file at the old path after the rename shows, and the renamed file
/// keeps its node: only the events before a rename are covered by it.
#[test]
fn a_new_file_at_the_old_path_after_a_rename_shows() {
    let mut flow = Flow::new();
    let a = flow.id("docs/a.md").unwrap();
    fs::rename(flow.path("docs/a.md"), flow.path("docs/b.md")).unwrap();
    fs::write(flow.path("docs/a.md"), "new").unwrap();
    flow.send(vec![
        FsEvent::Renamed {
            from: flow.path("docs/a.md"),
            to: flow.path("docs/b.md"),
        },
        FsEvent::Created(flow.path("docs/a.md")),
    ]);
    assert!(flow.id("docs/a.md").is_some());
    assert!(flow.id("docs/b.md").is_some());
    assert!(
        [flow.id("docs/a.md"), flow.id("docs/b.md")].contains(&Some(a)),
        "one of the two keeps the old node"
    );
}

/// The batches of a real folder move just after a change in it (#199):
/// FSEvents can give the path in the folder the flags of the change, so
/// its event comes before the move, at its old path. The folder is read
/// again at its new place after the move.
#[test]
fn a_write_in_a_folder_before_its_move_keeps_the_node() {
    let mut flow = Flow::new();
    let sub = flow.id("docs/sub").unwrap();
    let b = flow.id("docs/sub/b.md").unwrap();
    fs::write(flow.path("docs/sub/b.md"), "changed").unwrap();
    fs::rename(flow.path("docs/sub"), flow.path("other/sub")).unwrap();
    flow.send(vec![
        FsEvent::Modified(flow.path("docs/sub/b.md")),
        FsEvent::Renamed {
            from: flow.path("docs/sub"),
            to: flow.path("other/sub"),
        },
    ]);
    assert_eq!(flow.id("other/sub"), Some(sub), "the folder keeps its node");
    assert_eq!(
        flow.id("other/sub/b.md"),
        Some(b),
        "the file keeps its node"
    );
    assert_eq!(flow.id("docs/sub"), None);
}

#[test]
fn a_delete_in_a_folder_before_its_move_does_not_show() {
    let mut flow = Flow::new();
    fs::remove_file(flow.path("docs/sub/b.md")).unwrap();
    fs::rename(flow.path("docs/sub"), flow.path("other/sub")).unwrap();
    flow.send(vec![
        FsEvent::Removed(flow.path("docs/sub/b.md")),
        FsEvent::Renamed {
            from: flow.path("docs/sub"),
            to: flow.path("other/sub"),
        },
    ]);
    assert!(flow.id("other/sub").is_some());
    assert_eq!(flow.id("other/sub/b.md"), None, "a deleted file goes");
}

#[test]
fn a_new_file_in_a_folder_before_its_move_shows() {
    let mut flow = Flow::new();
    let b = flow.id("docs/sub/b.md").unwrap();
    fs::write(flow.path("docs/sub/c.md"), "new").unwrap();
    fs::rename(flow.path("docs/sub"), flow.path("other/sub")).unwrap();
    flow.send(vec![
        FsEvent::Created(flow.path("docs/sub/c.md")),
        FsEvent::Renamed {
            from: flow.path("docs/sub"),
            to: flow.path("other/sub"),
        },
    ]);
    assert!(flow.id("other/sub/c.md").is_some(), "the new file shows");
    assert_eq!(flow.id("other/sub/b.md"), Some(b));
}

/// A folder moved out of the workspace: the events in it change nothing
/// that shows, and nothing of it is left. This also passes without the
/// rule of #199 (a move out is not a plain rename, so nothing is held): it
/// guards that the rule does not hold events for such a move.
#[test]
fn a_write_in_a_folder_before_its_move_out_of_the_workspace() {
    let mut flow = Flow::new();
    let away = tempfile::tempdir().unwrap();
    fs::write(flow.path("docs/sub/b.md"), "changed").unwrap();
    fs::rename(flow.path("docs/sub"), away.path().join("sub")).unwrap();
    flow.send(vec![
        FsEvent::Modified(flow.path("docs/sub/b.md")),
        FsEvent::Renamed {
            from: flow.path("docs/sub"),
            to: away.path().join("sub"),
        },
    ]);
    assert_eq!(flow.id("docs/sub"), None);
    assert_eq!(flow.id("docs/sub/b.md"), None);
}

#[test]
fn rescan_reads_loaded_folders_again() {
    let mut flow = Flow::new();
    let sub = flow.id("docs/sub").unwrap();
    let b = flow.id("docs/sub/b.md").unwrap();
    fs::remove_file(flow.path("docs/a.md")).unwrap();
    fs::write(flow.path("docs/sub/c.md"), "x").unwrap();
    flow.send(vec![FsEvent::Rescan(flow.path("docs"))]);
    assert_eq!(flow.id("docs/a.md"), None);
    assert!(flow.id("docs/sub/c.md").is_some(), "a loaded subfolder too");
    assert_eq!(flow.id("docs/sub"), Some(sub));
    assert_eq!(flow.id("docs/sub/b.md"), Some(b));
}

#[test]
fn events_in_folders_that_are_not_loaded_change_nothing() {
    let mut flow = Flow::new();
    fs::create_dir_all(flow.path("new/deep")).unwrap();
    fs::write(flow.path("new/deep/x.md"), "x").unwrap();
    flow.send(vec![
        FsEvent::Created(flow.path("new")),
        FsEvent::Created(flow.path("new/deep")),
        FsEvent::Created(flow.path("new/deep/x.md")),
    ]);
    let new = flow.id("new").unwrap();
    assert_eq!(flow.tree().node(new).unwrap().children(), None);
}

#[test]
fn git_events_do_not_show() {
    let mut flow = Flow::new();
    let before = flow.tree().len();
    fs::create_dir_all(flow.path(".git")).unwrap();
    fs::write(flow.path(".git/index"), "x").unwrap();
    flow.send(vec![
        FsEvent::Created(flow.path(".git")),
        FsEvent::Modified(flow.path(".git/index")),
    ]);
    assert_eq!(flow.tree().len(), before);
}

/// The real `notify` watcher on a temp folder: a new file gives a batch
/// with its path (macOS: FSEvents).
#[test]
fn real_watcher_reports_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let (sender, receiver) = mpsc::channel();
    let sender = Mutex::new(sender);
    let sink = Arc::new(move |batch| {
        let _ = sender.lock().unwrap().send(batch);
    });
    let _handle = NotifyWatcher
        .watch(&root, Recursion::Recursive, sink)
        .unwrap();
    // FSEvents can miss changes made at once after the stream starts.
    std::thread::sleep(Duration::from_millis(200));
    let file = root.join("new.md");
    fs::write(&file, "x").unwrap();
    let deadline = std::time::Instant::now() + REAL_WATCH_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let batch: Vec<FsEvent> = receiver
            .recv_timeout(left)
            .expect("the watcher reports the new file");
        if batch.iter().any(|event| event.touches(&file)) {
            break;
        }
    }
}

// Real-watcher tests (V1.0-05 #164, smoke 1.1–1.4, 1.7, 1.8, 9.2, 9.3,
// 9.27). The UI logic for each batch is tested with `FakeWatcher`; these
// tests check that the real watcher (FSEvents on macOS) gives the batches
// that those tests send: the tree changes as in the tests above, and the
// paths that the tab and the git store look for are in a batch (#164 OQ-1).

/// The name prefix of the files that [`Real::sync`] writes in the workspace
/// root. Each write uses a new file (`.sprig-test-sync-<n>`). The event of
/// the last file comes after the events of all earlier changes, so when it
/// shows, no late batch of an earlier step is left.
///
/// A new file for each write (#198): `notify` 9 starts the FSEvents stream
/// at a fixed event id, so FSEvents first sends a history replay and then
/// the live events. Events from just before the stream start (the setup)
/// and the first marker event can come two times: in the replay, and again
/// live, about one `DEBOUNCE_WINDOW` later. A late event of an older marker
/// write must not end the sync, so the sync waits for the last file only.
///
/// The marker files stay in the workspace (and in the tree) until the test
/// ends; a retry adds one more. A test that lists the root or reads its git
/// status must skip the names that start with this prefix.
const SYNC_MARKER: &str = ".sprig-test-sync";

/// How long [`Real::sync`] waits for the marker event before it writes the
/// marker again: a new FSEvents stream can miss the changes made just
/// after it starts.
const SYNC_RETRY: Duration = Duration::from_millis(200);

/// The files that the build writes in the ignored folder (smoke 9.27: a
/// `cargo build` writes many files).
const BUILD_FILES: usize = 300;

/// The fixed author, time and config of the test git commands: no user or
/// system config (no signing, no hooks), and the same branch name on each
/// git version.
const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("LC_ALL", "C"),
];
const GIT_CONFIG: &[&str] = &[
    "-c",
    "init.defaultBranch=main",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "core.hooksPath=",
];

/// The workspace of [`Flow`] (`docs/a.md`, `docs/sub/b.md`, `other/`,
/// `top.md`), with all folders loaded, watched by the real watcher. Each
/// batch is applied to the tree as the UI does, and kept.
struct Real {
    /// Kept so the folder lives as long as the test.
    _dir: TempDir,
    root: PathBuf,
    workspace: Workspace,
    receiver: mpsc::Receiver<Vec<FsEvent>>,
    /// All events of the batches of the step.
    events: Vec<FsEvent>,
    _handle: Option<WatchHandle>,
    /// How many marker files [`Real::sync`] wrote; also the number in the
    /// name of the last one.
    syncs: usize,
}

impl Real {
    /// The files, and a git repository first if `setup` makes one.
    fn new(setup: impl FnOnce(&Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        for folder in ["docs/sub", "other"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["docs/a.md", "docs/sub/b.md", "top.md"] {
            fs::write(root.join(file), file).unwrap();
        }
        setup(&root);
        let mut workspace = Workspace::open(&root).unwrap();
        let tree = workspace.tree_mut();
        tree.load_blocking(tree.root()).unwrap();
        for folder in ["docs", "docs/sub", "other"] {
            let id = tree.find(Path::new(folder)).unwrap();
            tree.load_blocking(id).unwrap();
        }
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let sink = Arc::new(move |batch| {
            let _ = sender.lock().unwrap().send(batch);
        });
        let handle = NotifyWatcher
            .watch(&root, Recursion::Recursive, sink)
            .unwrap();
        let mut real = Self {
            _dir: dir,
            root,
            workspace,
            receiver,
            events: Vec::new(),
            _handle: Some(handle),
            syncs: 0,
        };
        // The stream runs, and the late batches of the setup are taken.
        // Two syncs (#198): the first can stop at the replay copy of its
        // marker. The second marker is written after the replay, so its
        // event comes after the live copies of the setup events.
        real.sync();
        real.sync();
        real
    }

    /// Write a new [`SYNC_MARKER`] file (a new one again after each
    /// [`SYNC_RETRY`]) until the event of the last file shows, then forget
    /// the events so far. Events of older marker files do not end the sync,
    /// and a `Rescan` does not either: it touches every path below its
    /// folder, so a `Rescan` of the root is not a sign of the marker event.
    fn sync(&mut self) {
        let deadline = std::time::Instant::now() + REAL_WATCH_TIMEOUT;
        loop {
            self.syncs += 1;
            let marker = self.path(&format!("{SYNC_MARKER}-{}", self.syncs));
            fs::write(&marker, self.syncs.to_string()).unwrap();
            let retry = std::time::Instant::now() + SYNC_RETRY;
            while std::time::Instant::now() < retry {
                let left = retry.saturating_duration_since(std::time::Instant::now());
                let Ok(batch) = self.receiver.recv_timeout(left) else {
                    break;
                };
                self.apply(&batch);
                if batch
                    .iter()
                    .any(|event| !matches!(event, FsEvent::Rescan(_)) && event.touches(&marker))
                {
                    self.events.clear();
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the watcher reports no event of {}",
                marker.display()
            );
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn id(&self, relative: &str) -> Option<NodeId> {
        self.workspace.tree().find(Path::new(relative))
    }

    /// Apply a batch to the tree, as the UI does, and keep its events.
    fn apply(&mut self, batch: &[FsEvent]) {
        let loaded = self.workspace.tree().loaded_folders();
        let changes = resolve_tree_changes(batch, &self.root, &loaded);
        let tree = self.workspace.tree_mut();
        for change in &changes {
            for folder in tree.apply_change(change) {
                tree.load_blocking(folder).unwrap();
            }
        }
        self.events.extend(batch.iter().cloned());
    }

    /// Take batches until `done` holds for the flow, or panic after
    /// [`REAL_WATCH_TIMEOUT`] with `what`.
    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = std::time::Instant::now() + REAL_WATCH_TIMEOUT;
        while !done(self) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let batch = self
                .receiver
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("{what}; events: {:#?}", self.events));
            self.apply(&batch);
        }
    }

    /// Whether an event of the step touches `relative`.
    fn touched(&self, relative: &str) -> bool {
        let path = self.path(relative);
        self.events.iter().any(|event| event.touches(&path))
    }

    /// Start a new step: take the late batches of the step before (see
    /// [`Real::sync`]), and forget the events so far.
    fn step(&mut self) {
        self.sync();
    }

    /// Run `git` in the workspace, with [`GIT_ENV`] and [`GIT_CONFIG`].
    fn git(&self, args: &[&str]) {
        git(&self.root, args);
    }
}

fn git(root: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .envs(GIT_ENV.iter().copied())
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .args(GIT_CONFIG)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository with all files committed on `main`, and a branch `other`
/// where `docs/a.md` has other text.
fn two_branches(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "first"]);
    git(root, &["checkout", "-q", "-b", "other"]);
    fs::write(root.join("docs/a.md"), "other branch").unwrap();
    git(root, &["commit", "-q", "-am", "other"]);
    git(root, &["checkout", "-q", "main"]);
}

/// Smoke 1.1 and 1.2: a new file shows; a rename of an open file moves its
/// node and the tab sees its old path go.
#[test]
fn real_watcher_create_and_rename() {
    let mut real = Real::new(|_| {});
    fs::write(real.path("docs/new.md"), "x").unwrap();
    real.wait("the new file shows", |real| {
        real.id("docs/new.md").is_some()
    });

    real.step();
    let a = real.id("docs/a.md").unwrap();
    fs::rename(real.path("docs/a.md"), real.path("docs/renamed.md")).unwrap();
    real.wait("the rename shows", |real| {
        real.id("docs/renamed.md").is_some() && real.id("docs/a.md").is_none()
    });
    assert_eq!(real.id("docs/renamed.md"), Some(a), "the node is kept");
    assert!(real.touched("docs/a.md"), "the tab of the old path sees it");
}

/// Smoke 1.3: a move to a subfolder.
#[test]
fn real_watcher_move_to_a_subfolder() {
    let mut real = Real::new(|_| {});
    let a = real.id("docs/a.md").unwrap();
    fs::rename(real.path("docs/a.md"), real.path("docs/sub/a.md")).unwrap();
    real.wait("the move shows", |real| {
        real.id("docs/sub/a.md").is_some() && real.id("docs/a.md").is_none()
    });
    assert_eq!(real.id("docs/sub/a.md"), Some(a), "the node is kept");
}

/// Smoke 1.4: a move out of the folder, as to the Trash.
#[test]
fn real_watcher_move_out_of_the_folder() {
    let mut real = Real::new(|_| {});
    let trash = tempfile::tempdir().unwrap();
    fs::rename(real.path("docs/a.md"), trash.path().join("a.md")).unwrap();
    real.wait("the file goes", |real| real.id("docs/a.md").is_none());
    assert!(real.touched("docs/a.md"), "the tab sees the file go");
}

/// A write in a loaded folder, then at once a move of the folder (#199,
/// OQ-3): the file moves with the folder and keeps its node.
#[test]
fn real_watcher_write_then_move_the_folder() {
    let mut real = Real::new(|_| {});
    let sub = real.id("docs/sub").unwrap();
    let b = real.id("docs/sub/b.md").unwrap();
    fs::write(real.path("docs/sub/b.md"), "changed").unwrap();
    fs::rename(real.path("docs/sub"), real.path("other/sub")).unwrap();
    real.wait("the folder moves with its file", |real| {
        real.id("docs/sub").is_none() && real.id("other/sub/b.md").is_some()
    });
    assert_eq!(real.id("other/sub"), Some(sub), "the folder keeps its node");
    assert_eq!(
        real.id("other/sub/b.md"),
        Some(b),
        "the file keeps its node"
    );
}

/// A safe save (a temp file renamed over the file, as TextEdit saves) and
/// a save in place (as VS Code saves): the tab sees each, and the tree
/// keeps the node with no temp file.
#[test]
fn real_watcher_safe_save_and_save_in_place() {
    let mut real = Real::new(|_| {});
    let a = real.id("docs/a.md").unwrap();
    let temp = real.path("docs/.a.md.sb-tmp");
    fs::write(&temp, "safe save").unwrap();
    fs::rename(&temp, real.path("docs/a.md")).unwrap();
    real.wait("the safe save shows", |real| real.touched("docs/a.md"));
    real.wait("the temp file goes", |real| {
        real.id("docs/.a.md.sb-tmp").is_none()
    });
    assert_eq!(real.id("docs/a.md"), Some(a), "the node is kept");

    real.step();
    fs::write(real.path("docs/a.md"), "save in place").unwrap();
    real.wait("the save in place shows", |real| real.touched("docs/a.md"));
    assert_eq!(real.id("docs/a.md"), Some(a));
}

/// Smoke 1.7, 1.8 and 9.3: `git checkout` of another branch, then
/// `git checkout --detach`. The tab sees its file change, and the git
/// store sees `HEAD` change each time.
#[test]
fn real_watcher_git_checkout() {
    let mut real = Real::new(two_branches);
    real.git(&["checkout", "-q", "other"]);
    real.wait("the checkout shows", |real| {
        real.touched(".git/HEAD") && real.touched("docs/a.md")
    });

    real.step();
    real.git(&["checkout", "-q", "--detach"]);
    real.wait("the detach shows", |real| real.touched(".git/HEAD"));
    let head = fs::read_to_string(real.path(".git/HEAD")).unwrap();
    assert!(!head.starts_with("ref:"), "HEAD is detached: {head}");
}

/// Smoke 9.2: `git add`, then `git commit`. The git store sees the index
/// change, then the branch ref.
#[test]
fn real_watcher_git_add_and_commit() {
    let mut real = Real::new(two_branches);
    fs::write(real.path("docs/a.md"), "changed").unwrap();
    real.wait("the change shows", |real| real.touched("docs/a.md"));

    real.step();
    real.git(&["add", "docs/a.md"]);
    real.wait("git add shows", |real| real.touched(".git/index"));

    real.step();
    real.git(&["commit", "-q", "-m", "change"]);
    real.wait("git commit shows", |real| {
        real.touched(".git/refs/heads/main") && real.touched(".git/index")
    });
}

/// Smoke 9.27: many writes only in an ignored folder (as `cargo build`)
/// give only events in that folder (the git store skips them, #132), and
/// no event in `.git/objects`. A save after it shows.
#[test]
fn real_watcher_writes_in_an_ignored_folder_stay_there() {
    let mut real = Real::new(|root| {
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        fs::create_dir(root.join("target")).unwrap();
        two_branches(root);
    });
    let target = real.path("target");
    for ix in 0..BUILD_FILES {
        let folder = target.join(format!("debug/build/crate-{}", ix % 10));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{ix}.o")), "obj").unwrap();
    }
    // A save after the build: its batch ends the step.
    fs::write(real.path("docs/a.md"), "saved").unwrap();
    real.wait("the save shows", |real| real.touched("docs/a.md"));
    let a = real.path("docs/a.md");
    // Each path of each event is checked: an event with the save and a
    // path outside `target/` is a fail too.
    let outside: Vec<&FsEvent> = real
        .events
        .iter()
        .filter(|event| match event {
            // The git store skips a rescan of the ignored folder.
            FsEvent::Rescan(folder) => !folder.starts_with(&target),
            // A rule for folders matches the paths below the folder.
            _ => event
                .paths()
                .filter(|path| *path != a)
                .any(|path| !path.starts_with(&target) || path == target),
        })
        .collect();
    assert!(outside.is_empty(), "events outside target/: {outside:#?}");
}
