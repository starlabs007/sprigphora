//! The real [`Watcher`]: `notify` with FSEvents on macOS (TDD §8.2).
//!
//! FSEvents needs one watch for a whole folder tree, not one per folder,
//! so a large workspace costs nothing to watch (#54). A thread per watch
//! collects the events of each [`DEBOUNCE_WINDOW`] into one batch.

use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Instant,
};

use notify::{EventKind, RecursiveMode, Watcher as _, event::ModifyKind};

use crate::tree_update::same_item;
use crate::watch::{BatchSink, Batcher, DEBOUNCE_WINDOW, FsEvent, Recursion, WatchHandle, Watcher};

/// Name of the folder in `.git` that holds the objects. Its events never
/// matter: the tree hides `.git`, and git refreshes (M3) use only
/// `index`, `HEAD` and `refs` (TDD §8.2).
const GIT_OBJECTS_DIR: &str = "objects";

/// Name of the folder in `.git` that holds the git folders of submodules
/// (`.git/modules/<name>`, each with its own `objects`).
const GIT_MODULES_DIR: &str = "modules";

/// Name of the debounce threads, for debuggers and crash logs.
const THREAD_NAME: &str = "sprig-watch";

/// Watches with `notify` (FSEvents on macOS).
#[derive(Clone, Copy, Default, Debug)]
pub struct NotifyWatcher;

impl Watcher for NotifyWatcher {
    fn watch(&self, path: &Path, recursion: Recursion, sink: BatchSink) -> io::Result<WatchHandle> {
        let root = path.to_path_buf();
        let (sender, receiver) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(sender).map_err(io::Error::other)?;
        let mode = match recursion {
            Recursion::Recursive => RecursiveMode::Recursive,
            Recursion::NonRecursive => RecursiveMode::NonRecursive,
        };
        watcher.watch(path, mode).map_err(io::Error::other)?;
        // The thread ends when the watcher (and with it the sender) is
        // dropped.
        thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || debounce(receiver, root, recursion, sink))?;
        Ok(WatchHandle::new(watcher))
    }
}

/// Collect raw events into batches until the channel closes.
fn debounce(
    receiver: mpsc::Receiver<notify::Result<notify::Event>>,
    root: PathBuf,
    recursion: Recursion,
    sink: BatchSink,
) {
    // Wait for the first event of a window.
    while let Ok(first) = receiver.recv() {
        let deadline = Instant::now() + DEBOUNCE_WINDOW;
        let mut window = Window::new(root.clone(), recursion);
        window.add(first);
        let mut open = true;
        while open {
            let left = deadline.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(left) {
                Ok(event) => window.add(event),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        }
        let batch = window.finish();
        if !batch.is_empty() {
            sink(batch);
        }
        if !open {
            return;
        }
    }
}

/// The events of one debounce window.
struct Window {
    root: PathBuf,
    recursion: Recursion,
    batcher: Batcher,
    /// The path of the last rename event, not paired yet. FSEvents gives
    /// each side of a rename as its own event: a path that is gone, then a
    /// path that exists, is taken as one rename.
    rename_from: Option<PathBuf>,
}

impl Window {
    fn new(root: PathBuf, recursion: Recursion) -> Self {
        Self {
            batcher: Batcher::new(root.clone()),
            root,
            recursion,
            rename_from: None,
        }
    }

    fn add(&mut self, event: notify::Result<notify::Event>) {
        let event = match event {
            Ok(event) => event,
            Err(err) => {
                // An error can mean lost events: read all again.
                tracing::warn!("file watch error: {err}");
                self.batcher.push(FsEvent::Rescan(self.root.clone()));
                return;
            }
        };
        if event.need_rescan() {
            let folder = event.paths.first().cloned().unwrap_or(self.root.clone());
            self.batcher.push(FsEvent::Rescan(folder));
            return;
        }
        for path in event.paths {
            if self.ignored(&path) {
                continue;
            }
            match event.kind {
                EventKind::Create(_) => self.batcher.push(FsEvent::Created(path)),
                EventKind::Remove(_) => self.batcher.push(FsEvent::Removed(path)),
                // With `RenameMode::Both`, the paths are old, then new.
                EventKind::Modify(ModifyKind::Name(_)) => self.rename(path),
                EventKind::Access(_) => {}
                _ => self.batcher.push(FsEvent::Modified(path)),
            }
        }
    }

    /// One side of a rename.
    fn rename(&mut self, path: PathBuf) {
        match self.rename_from.take() {
            // A case-only rename: the old path still names the item.
            Some(from)
                if from != path && exists(&path) && (!exists(&from) || same_item(&from, &path)) =>
            {
                self.batcher.push(FsEvent::Renamed { from, to: path });
            }
            Some(from) => {
                self.batcher.push(FsEvent::Modified(from));
                self.rename_from = Some(path);
            }
            None => self.rename_from = Some(path),
        }
    }

    /// Events of git objects, and events outside a folder that is watched
    /// without its subfolders.
    fn ignored(&self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        let depth = relative.components().count();
        let too_deep = self.recursion == Recursion::NonRecursive && depth > 1;
        // The full path: a watch of a git folder itself (a repository whose
        // `.git` is outside the workspace, M3) has `.git` above its root.
        in_git_objects(path) || too_deep
    }

    fn finish(mut self) -> Vec<FsEvent> {
        if let Some(from) = self.rename_from.take() {
            self.batcher.push(FsEvent::Modified(from));
        }
        self.batcher.finish()
    }
}

/// Whether `path` is in the objects folder of a git folder:
/// `.git/objects`, or `.git/modules/<name>/objects` of a submodule (also
/// of a submodule in a submodule).
fn in_git_objects(path: &Path) -> bool {
    let names: Vec<_> = path.components().map(|c| c.as_os_str()).collect();
    names
        .iter()
        .enumerate()
        .filter(|(_, name)| **name == crate::GIT_DIR_NAME)
        .any(|(ix, _)| {
            let mut next = ix + 1;
            while names.get(next).is_some_and(|name| *name == GIT_MODULES_DIR) {
                // Skip `modules/<name>`.
                next += 2;
            }
            names.get(next).is_some_and(|name| *name == GIT_OBJECTS_DIR)
        })
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

#[cfg(test)]
mod tests {
    use notify::event::{CreateKind, DataChange, Flag, RemoveKind, RenameMode};

    use super::*;

    fn event(kind: EventKind, path: &Path) -> notify::Result<notify::Event> {
        Ok(notify::Event::new(kind).add_path(path.to_path_buf()))
    }

    #[test]
    fn rename_sides_pair_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("new.md"), "x").unwrap();
        let name = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
        let mut window = Window::new(root.clone(), Recursion::Recursive);
        window.add(event(name, &root.join("old.md")));
        window.add(event(name, &root.join("new.md")));
        // A rename side with no partner is a change of that path.
        window.add(event(name, &root.join("lonely.md")));
        assert_eq!(
            window.finish(),
            [
                FsEvent::Renamed {
                    from: root.join("old.md"),
                    to: root.join("new.md")
                },
                FsEvent::Modified(root.join("lonely.md")),
            ]
        );
    }

    /// On a volume that ignores case (the macOS default), a case-only
    /// rename is still one rename.
    #[test]
    fn case_only_rename_pairs_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.md"), "x").unwrap();
        if !exists(&root.join("A.md")) {
            // A volume that knows case: nothing to test.
            return;
        }
        std::fs::rename(root.join("a.md"), root.join("A.md")).unwrap();
        let name = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
        let mut window = Window::new(root.clone(), Recursion::Recursive);
        window.add(event(name, &root.join("a.md")));
        window.add(event(name, &root.join("A.md")));
        assert_eq!(
            window.finish(),
            [FsEvent::Renamed {
                from: root.join("a.md"),
                to: root.join("A.md")
            }]
        );
    }

    #[test]
    fn kinds_and_filters() {
        let root = PathBuf::from("/r");
        let mut window = Window::new(root.clone(), Recursion::Recursive);
        window.add(event(EventKind::Create(CreateKind::File), &root.join("a")));
        window.add(event(EventKind::Remove(RemoveKind::Any), &root.join("b")));
        window.add(event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &root.join("c"),
        ));
        window.add(event(
            EventKind::Create(CreateKind::File),
            &root.join(".git/objects/ab/cd"),
        ));
        window.add(event(
            EventKind::Create(CreateKind::File),
            &root.join(".git/modules/sub/objects/ab/cd"),
        ));
        window.add(event(
            EventKind::Modify(ModifyKind::Any),
            &root.join(".git/index"),
        ));
        window.add(event(
            EventKind::Modify(ModifyKind::Any),
            &root.join(".git/refs/heads/objects"),
        ));
        window.add(Ok(notify::Event::new(EventKind::Other)
            .set_flag(Flag::Rescan)
            .add_path(root.join("d"))));
        assert_eq!(
            window.finish(),
            [
                FsEvent::Created(root.join("a")),
                FsEvent::Removed(root.join("b")),
                FsEvent::Modified(root.join("c")),
                FsEvent::Modified(root.join(".git/index")),
                FsEvent::Modified(root.join(".git/refs/heads/objects")),
                FsEvent::Rescan(root.join("d")),
            ]
        );
    }

    #[test]
    fn a_watch_of_a_git_folder_drops_its_objects() {
        let root = PathBuf::from("/repo/.git");
        let mut window = Window::new(root.clone(), Recursion::Recursive);
        window.add(event(
            EventKind::Create(CreateKind::File),
            &root.join("objects/ab/cd"),
        ));
        window.add(event(
            EventKind::Modify(ModifyKind::Any),
            &root.join("HEAD"),
        ));
        assert_eq!(window.finish(), [FsEvent::Modified(root.join("HEAD"))]);
    }

    #[test]
    fn non_recursive_watch_drops_deeper_paths() {
        let root = PathBuf::from("/r");
        let mut window = Window::new(root.clone(), Recursion::NonRecursive);
        window.add(event(EventKind::Create(CreateKind::File), &root.join("a")));
        window.add(event(
            EventKind::Create(CreateKind::File),
            &root.join("x/b"),
        ));
        assert_eq!(window.finish(), [FsEvent::Created(root.join("a"))]);
    }
}
