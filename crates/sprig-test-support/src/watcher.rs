//! A fake [`Watcher`] (TDD §8.2): tests send each batch by hand.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

use sprig_workspace::{BatchSink, FsEvent, Recursion, WatchHandle, Watcher};

struct Watch {
    path: PathBuf,
    recursion: Recursion,
    sink: BatchSink,
    /// Alive while the [`WatchHandle`] is.
    alive: Weak<()>,
}

/// A watcher that gives the batches of [`FakeWatcher::send`] to the
/// watches whose folder holds the paths. Clones share their watches.
#[derive(Clone, Default)]
pub struct FakeWatcher {
    watches: Arc<Mutex<Vec<Watch>>>,
}

impl FakeWatcher {
    /// A fake watcher with no watches.
    pub fn new() -> Self {
        Self::default()
    }

    /// The folders that are watched now, in the order the watches started.
    pub fn watched(&self) -> Vec<(PathBuf, Recursion)> {
        let mut watches = self.watches.lock().unwrap_or_else(|e| e.into_inner());
        watches.retain(|watch| watch.alive.strong_count() > 0);
        watches
            .iter()
            .map(|watch| (watch.path.clone(), watch.recursion))
            .collect()
    }

    /// Give `batch` to each watch that covers one of its paths, as the
    /// real watcher would after its debounce window. Each watch gets only
    /// its own events.
    pub fn send(&self, batch: Vec<FsEvent>) {
        let sinks: Vec<(BatchSink, Vec<FsEvent>)> = {
            let mut watches = self.watches.lock().unwrap_or_else(|e| e.into_inner());
            watches.retain(|watch| watch.alive.strong_count() > 0);
            watches
                .iter()
                .map(|watch| {
                    let events = batch
                        .iter()
                        .filter(|event| event.paths().any(|path| watch.covers(path)))
                        .cloned()
                        .collect();
                    (watch.sink.clone(), events)
                })
                .collect()
        };
        // Outside the lock: a sink may start or stop a watch.
        for (sink, events) in sinks {
            if !events.is_empty() {
                sink(events);
            }
        }
    }
}

impl Watch {
    fn covers(&self, path: &Path) -> bool {
        match self.recursion {
            Recursion::Recursive => path.starts_with(&self.path),
            Recursion::NonRecursive => {
                path == self.path || path.parent() == Some(self.path.as_path())
            }
        }
    }
}

impl Watcher for FakeWatcher {
    fn watch(&self, path: &Path, recursion: Recursion, sink: BatchSink) -> io::Result<WatchHandle> {
        let alive = Arc::new(());
        self.watches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Watch {
                path: path.to_path_buf(),
                recursion,
                sink,
                alive: Arc::downgrade(&alive),
            });
        Ok(WatchHandle::new(alive))
    }
}
