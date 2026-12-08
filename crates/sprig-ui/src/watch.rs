//! File watching in the UI (W-7, F-5, TDD §8.2).
//!
//! The app sets the [`FileWatcher`] global (FSEvents); tests set the fake
//! watcher of `sprig-test-support`. With no global, nothing is watched.
//!
//! [`WindowWatches`] holds the watches of one window: the workspace folder
//! (recursive), the folder of each open file outside it (not recursive,
//! #54 Q2), and the git folders outside the workspace (recursive, M3).
//! The batches of all of them come to the window on
//! the UI thread, in order.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use futures_channel::mpsc;
use gpui::{App, Context, Global, Task};
use sprig_workspace::{BatchSink, FsEvent, NotifyWatcher, Recursion, WatchHandle, Watcher};

/// The watcher of the app.
#[derive(Clone)]
pub struct FileWatcher(pub Arc<dyn Watcher>);

impl Global for FileWatcher {}

impl FileWatcher {
    /// The real watcher (FSEvents on macOS).
    pub fn system() -> Self {
        Self(Arc::new(NotifyWatcher))
    }

    /// The watcher, if the app set one.
    pub fn get(cx: &App) -> Option<Arc<dyn Watcher>> {
        cx.try_global::<Self>().map(|watcher| watcher.0.clone())
    }
}

/// A watched folder outside the workspace.
struct FolderWatch {
    /// The canonical path: the watcher reports canonical paths.
    canonical: PathBuf,
    _handle: WatchHandle,
}

/// The watches of one window.
pub struct WindowWatches {
    sink: BatchSink,
    root: Option<WatchHandle>,
    /// By the folder path as the tabs have it.
    folders: HashMap<PathBuf, FolderWatch>,
    /// Git folders outside the workspace (recursive, M3): a commit or a
    /// branch switch there refreshes the git status (TDD §9.4).
    git_dirs: HashMap<PathBuf, WatchHandle>,
    _receive: Task<()>,
}

impl WindowWatches {
    /// Watches whose batches go to `on_batch` of the view, on the UI thread.
    pub fn new<T: 'static>(
        cx: &mut Context<T>,
        on_batch: fn(&mut T, Vec<FsEvent>, &mut Context<T>),
    ) -> Self {
        let (sender, mut receiver) = mpsc::unbounded::<Vec<FsEvent>>();
        let receive = cx.spawn(async move |this, cx| {
            while let Ok(batch) = receiver.recv().await {
                if this
                    .update(cx, |this, cx| on_batch(this, batch, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            // The receiver is gone only when the window is: then the batch
            // is not needed.
            sink: Arc::new(move |batch| {
                let _ = sender.unbounded_send(batch);
            }),
            root: None,
            folders: HashMap::new(),
            git_dirs: HashMap::new(),
            _receive: receive,
        }
    }

    /// Watch the workspace folder `root` (canonical) and all below it.
    pub fn watch_root(&mut self, root: &Path, cx: &App) {
        self.root = start(root, Recursion::Recursive, &self.sink, cx);
    }

    /// Watch exactly these folders of open files outside the workspace.
    /// Watches of other folders stop (the last tab of that folder closed).
    pub fn set_folders(&mut self, folders: HashSet<PathBuf>, cx: &App) {
        self.folders.retain(|folder, _| folders.contains(folder));
        for folder in folders {
            if self.folders.contains_key(&folder) {
                continue;
            }
            let canonical = fs::canonicalize(&folder).unwrap_or_else(|_| folder.clone());
            if let Some(handle) = start(&canonical, Recursion::NonRecursive, &self.sink, cx) {
                self.folders.insert(
                    folder,
                    FolderWatch {
                        canonical,
                        _handle: handle,
                    },
                );
            }
        }
    }

    /// Watch exactly these git folders (and all below them). Watches of
    /// other git folders stop.
    pub fn set_git_dirs(&mut self, dirs: HashSet<PathBuf>, cx: &App) {
        self.git_dirs.retain(|dir, _| dirs.contains(dir));
        for dir in dirs {
            if self.git_dirs.contains_key(&dir) {
                continue;
            }
            if let Some(handle) = start(&dir, Recursion::Recursive, &self.sink, cx) {
                self.git_dirs.insert(dir, handle);
            }
        }
    }

    /// The path that watch events use for the file at `path`: in a watched
    /// outside folder, the canonical folder path with the file name.
    pub fn event_path(&self, path: &Path) -> PathBuf {
        path.parent()
            .zip(path.file_name())
            .and_then(|(folder, name)| Some(self.folders.get(folder)?.canonical.join(name)))
            .unwrap_or_else(|| path.to_path_buf())
    }
}

fn start(path: &Path, recursion: Recursion, sink: &BatchSink, cx: &App) -> Option<WatchHandle> {
    let watcher = FileWatcher::get(cx)?;
    match watcher.watch(path, recursion, sink.clone()) {
        Ok(handle) => Some(handle),
        Err(err) => {
            // The app still works; the tree and the tabs do not follow
            // changes by other apps.
            tracing::warn!(path = %path.display(), "cannot watch the folder: {err}");
            None
        }
    }
}
