//! The file tree follows watch events (W-7, #54): with the fake watcher of
//! `sprig-test-support`, and once with the real `notify` watcher.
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
