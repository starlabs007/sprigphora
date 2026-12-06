//! File watching (W-7, F-5, TDD §8.2).
//!
//! A [`Watcher`] watches a folder and gives each change to a [`BatchSink`]
//! as one batch of [`FsEvent`]s. The real watcher is [`NotifyWatcher`]
//! (FSEvents); tests use the fake watcher of `sprig-test-support`.
//!
//! [`Batcher`] collects the events of one debounce window: one entry per
//! path, and above [`MAX_BATCH_PATHS`] paths a [`FsEvent::Rescan`] of their
//! folders instead (#54). The batch costs the UI thread little, also in a
//! large burst (`git checkout`, a build).
//!
//! [`NotifyWatcher`]: crate::NotifyWatcher

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The debounce window (TDD §8.2). The first event of a burst starts a
/// window; at its end all events of the window go out as one batch. During
/// a long burst there is a batch each window, not one at the end (#54).
pub const DEBOUNCE_WINDOW: Duration = Duration::from_millis(100);

/// Most paths in one batch. A batch with more paths gives a
/// [`FsEvent::Rescan`] of their folders instead (#54). Measured with
/// `examples/watch_timing.rs` (release): one tree update of a path costs
/// about 3.6 µs of the UI thread, one entry of a folder rescan about
/// 0.2 µs. So 200 paths cost at most about 0.7 ms.
pub const MAX_BATCH_PATHS: usize = 200;

/// One change on disk.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FsEvent {
    /// A file or folder was created.
    Created(PathBuf),
    /// A file or folder was removed.
    Removed(PathBuf),
    /// The content or metadata of a file or folder changed.
    Modified(PathBuf),
    /// A file or folder was renamed or moved.
    Renamed {
        /// The old path.
        from: PathBuf,
        /// The new path.
        to: PathBuf,
    },
    /// Events were lost, or there were too many: read this folder and all
    /// below it again.
    Rescan(PathBuf),
}

impl FsEvent {
    /// The paths of the event (two for a rename).
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let (first, second) = match self {
            Self::Created(path)
            | Self::Removed(path)
            | Self::Modified(path)
            | Self::Rescan(path) => (path.as_path(), None),
            Self::Renamed { from, to } => (from.as_path(), Some(to.as_path())),
        };
        std::iter::once(first).chain(second)
    }

    /// Whether the event can change the file at `path`.
    pub fn touches(&self, path: &Path) -> bool {
        match self {
            Self::Rescan(folder) => path.starts_with(folder),
            _ => self.paths().any(|p| p == path),
        }
    }
}

/// Watch a folder and its subfolders, or only the folder.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Recursion {
    /// The folder and all folders below it (a workspace root).
    Recursive,
    /// Only the items in the folder (the folder of an open file outside the
    /// workspace, #54 Q2).
    NonRecursive,
}

/// Gets each batch of events. Called on a background thread.
pub type BatchSink = Arc<dyn Fn(Vec<FsEvent>) + Send + Sync>;

/// Watches folders (TDD §8.2).
pub trait Watcher: Send + Sync {
    /// Watch `path` until the returned handle is dropped. Each batch goes
    /// to `sink`.
    fn watch(&self, path: &Path, recursion: Recursion, sink: BatchSink) -> io::Result<WatchHandle>;
}

/// A running watch. Dropping it stops the watch.
pub struct WatchHandle {
    _inner: Box<dyn Send>,
}

impl WatchHandle {
    /// A handle that stops the watch when `inner` is dropped.
    pub fn new(inner: impl Send + 'static) -> Self {
        Self {
            _inner: Box::new(inner),
        }
    }
}

impl std::fmt::Debug for WatchHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WatchHandle")
    }
}

/// Collects the events of one debounce window into a batch.
#[derive(Debug)]
pub struct Batcher {
    /// The watched folder: a [`FsEvent::Rescan`] never goes above it.
    root: PathBuf,
    events: Vec<FsEvent>,
    /// Index in `events` of the entry of each path (not for renames).
    by_path: HashMap<PathBuf, usize>,
    /// The renames in `events`, to drop a second copy at once.
    renames: HashSet<(PathBuf, PathBuf)>,
}

impl Batcher {
    /// An empty batch for a watch of `root`.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            events: Vec::new(),
            by_path: HashMap::new(),
            renames: HashSet::new(),
        }
    }

    /// Whether no event is in the batch.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Add an event. A later event for a path replaces the earlier one: the
    /// receiver reads the disk anyway, so only "this path changed" counts.
    pub fn push(&mut self, event: FsEvent) {
        match &event {
            FsEvent::Created(path)
            | FsEvent::Removed(path)
            | FsEvent::Modified(path)
            | FsEvent::Rescan(path) => match self.by_path.get(path) {
                // A rescan of a folder stays a rescan.
                Some(&ix) if matches!(self.events[ix], FsEvent::Rescan(_)) => {}
                Some(&ix) => self.events[ix] = event,
                None => {
                    self.by_path.insert(path.clone(), self.events.len());
                    self.events.push(event);
                }
            },
            FsEvent::Renamed { from, to } => {
                if self.renames.insert((from.clone(), to.clone())) {
                    self.events.push(event);
                }
            }
        }
    }

    /// The batch. Events below a rescanned folder are dropped. While the
    /// batch has more than [`MAX_BATCH_PATHS`] entries, the deepest paths
    /// become a rescan of their folder, one level at a time. So a burst in
    /// one folder becomes a rescan of that folder, and other events stay. At
    /// most it becomes one rescan of the root.
    pub fn finish(self) -> Vec<FsEvent> {
        let root_depth = self.root.components().count();
        let depth = |event: &FsEvent| {
            event
                .paths()
                .map(|path| path.components().count())
                .max()
                .unwrap_or(root_depth)
        };
        let mut events = drop_below_rescans(self.events);
        while events.len() > MAX_BATCH_PATHS {
            let deepest = events.iter().map(depth).max().unwrap_or(root_depth);
            if deepest <= root_depth {
                return vec![FsEvent::Rescan(self.root)];
            }
            let mut up = Batcher::new(self.root.clone());
            for event in events {
                if depth(&event) < deepest {
                    up.push(event);
                    continue;
                }
                for path in event.paths() {
                    let folder = path
                        .parent()
                        .filter(|folder| folder.starts_with(&self.root))
                        .unwrap_or(&self.root);
                    up.push(FsEvent::Rescan(folder.to_path_buf()));
                }
            }
            events = drop_below_rescans(up.events);
        }
        events
    }
}

/// Remove the events that a rescan in the batch covers.
fn drop_below_rescans(events: Vec<FsEvent>) -> Vec<FsEvent> {
    let mut rescans: Vec<PathBuf> = events
        .iter()
        .filter_map(|event| match event {
            FsEvent::Rescan(path) => Some(path.clone()),
            _ => None,
        })
        .collect();
    if rescans.is_empty() {
        return events;
    }
    // Shorter paths first, so that a folder comes before the folders in it.
    rescans.sort_by_key(|path| path.components().count());
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in rescans {
        if !kept.iter().any(|top| path.starts_with(top)) {
            kept.push(path);
        }
    }
    let covered = |path: &Path, own: bool| {
        kept.iter()
            .any(|top| path.starts_with(top) && !(own && path == top))
    };
    let mut seen = HashSet::new();
    events
        .into_iter()
        .filter(|event| match event {
            FsEvent::Rescan(path) => kept.contains(path) && seen.insert(path.clone()),
            _ => !event.paths().all(|path| covered(path, false)),
        })
        .collect()
}

/// Whether `path` is inside a `.git` folder below `root` (or is it).
pub fn in_git_dir(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        relative
            .components()
            .any(|c| c.as_os_str() == crate::GIT_DIR_NAME)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn one_entry_per_path() {
        let mut batcher = Batcher::new(p("/r"));
        batcher.push(FsEvent::Created(p("/r/a")));
        batcher.push(FsEvent::Modified(p("/r/a")));
        batcher.push(FsEvent::Modified(p("/r/a")));
        batcher.push(FsEvent::Removed(p("/r/b")));
        assert_eq!(
            batcher.finish(),
            [FsEvent::Modified(p("/r/a")), FsEvent::Removed(p("/r/b"))]
        );
    }

    #[test]
    fn rescan_covers_the_events_below_it() {
        let mut batcher = Batcher::new(p("/r"));
        batcher.push(FsEvent::Created(p("/r/x/a")));
        batcher.push(FsEvent::Rescan(p("/r/x/deep")));
        batcher.push(FsEvent::Rescan(p("/r/x")));
        batcher.push(FsEvent::Modified(p("/r/x/deep/b")));
        batcher.push(FsEvent::Modified(p("/r/y")));
        batcher.push(FsEvent::Modified(p("/r/x")));
        // A rename out of the folder still counts for its other path.
        batcher.push(FsEvent::Renamed {
            from: p("/r/x/c"),
            to: p("/r/z"),
        });
        assert_eq!(
            batcher.finish(),
            [
                FsEvent::Rescan(p("/r/x")),
                FsEvent::Modified(p("/r/y")),
                FsEvent::Renamed {
                    from: p("/r/x/c"),
                    to: p("/r/z")
                },
            ]
        );
    }

    #[test]
    fn a_large_batch_becomes_folder_rescans() {
        let mut batcher = Batcher::new(p("/r"));
        batcher.push(FsEvent::Modified(p("/r/small")));
        for i in 0..MAX_BATCH_PATHS * 3 {
            batcher.push(FsEvent::Created(p(&format!("/r/big/f{i}"))));
        }
        // The event in the root folder stays: no rescan of the root.
        assert_eq!(
            batcher.finish(),
            [
                FsEvent::Modified(p("/r/small")),
                FsEvent::Rescan(p("/r/big"))
            ]
        );
    }

    #[test]
    fn many_folders_go_up_one_level_at_a_time() {
        let mut batcher = Batcher::new(p("/r"));
        // 2,000 new folders with 3 files each, in 4 parent folders.
        for i in 0..2_000 {
            for f in 0..3 {
                batcher.push(FsEvent::Created(p(&format!("/r/n/p{}/d{i}/f{f}", i % 4))));
            }
        }
        let batch = batcher.finish();
        assert!(batch.len() <= MAX_BATCH_PATHS);
        assert_eq!(
            batch,
            (0..4)
                .map(|i| FsEvent::Rescan(p(&format!("/r/n/p{i}"))))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn rescan_never_goes_above_the_root() {
        let mut batcher = Batcher::new(p("/r"));
        for i in 0..MAX_BATCH_PATHS + 1 {
            batcher.push(FsEvent::Created(p(&format!("/r/f{i}"))));
        }
        assert_eq!(batcher.finish(), [FsEvent::Rescan(p("/r"))]);
    }

    #[test]
    fn touches() {
        assert!(FsEvent::Rescan(p("/r/x")).touches(&p("/r/x/a.md")));
        assert!(!FsEvent::Rescan(p("/r/x")).touches(&p("/r/y.md")));
        let rename = FsEvent::Renamed {
            from: p("/r/a"),
            to: p("/r/b"),
        };
        assert!(rename.touches(&p("/r/a")) && rename.touches(&p("/r/b")));
        assert!(!FsEvent::Modified(p("/r/a")).touches(&p("/r/a/b")));
    }

    #[test]
    fn git_dir() {
        assert!(in_git_dir(&p("/r/.git/index"), &p("/r")));
        assert!(in_git_dir(&p("/r/sub/.git"), &p("/r")));
        assert!(!in_git_dir(&p("/r/a.git"), &p("/r")));
        assert!(!in_git_dir(&p("/.git/r/a"), &p("/r")));
    }
}
