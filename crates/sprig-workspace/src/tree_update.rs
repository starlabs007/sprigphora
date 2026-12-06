//! From watch events to file tree changes (W-7, TDD §8.2).
//!
//! [`resolve_tree_changes`] runs on a background thread: it drops the
//! events that the tree does not show (folders that are not loaded, `.git`)
//! and reads the disk for the rest. The UI thread then only applies the
//! result with [`FileTree::apply_change`] (#54).
//!
//! [`FileTree::apply_change`]: crate::FileTree::apply_change

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::{
    tree::{NodeKind, is_hidden_name, kind_of},
    watch::FsEvent,
};

/// One change of the tree, with the disk already read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TreeChange {
    /// The item at `path` exists: add it if the tree does not show it.
    Exists {
        /// The full path.
        path: PathBuf,
        /// File or folder.
        kind: NodeKind,
    },
    /// The item at this path is gone.
    Gone(PathBuf),
    /// The item at `from` is now at `to`. The node keeps its id, so a
    /// renamed folder stays expanded.
    Renamed {
        /// The old path.
        from: PathBuf,
        /// The new path.
        to: PathBuf,
        /// File or folder.
        kind: NodeKind,
    },
    /// Read this folder and the loaded folders below it again.
    Rescan(PathBuf),
}

/// The tree changes of a batch. `loaded` holds the full paths of the loaded
/// folders ([`crate::FileTree::loaded_folders`]): an event in a folder that
/// is not loaded changes nothing that shows. This reads the disk (one
/// `stat` per event): call it on a background thread.
pub fn resolve_tree_changes(
    batch: &[FsEvent],
    root: &Path,
    loaded: &HashSet<PathBuf>,
) -> Vec<TreeChange> {
    let shown = |path: &Path| {
        path.parent().is_some_and(|parent| loaded.contains(parent)) && !hidden(path, root)
    };
    let mut changes = Vec::new();
    for event in batch {
        match event {
            FsEvent::Created(path) | FsEvent::Removed(path) | FsEvent::Modified(path) => {
                if shown(path) {
                    changes.push(state_of(path));
                }
            }
            FsEvent::Renamed { from, to } => match (shown(from), shown(to)) {
                (true, true) => match state_of(to) {
                    TreeChange::Exists { kind, .. } if !exists(from) || same_item(from, to) => {
                        changes.push(TreeChange::Renamed {
                            from: from.clone(),
                            to: to.clone(),
                            kind,
                        });
                    }
                    // Not a plain rename any more: give each path its state.
                    to_state => {
                        changes.push(state_of(from));
                        changes.push(to_state);
                    }
                },
                (true, false) => changes.push(state_of(from)),
                (false, true) => changes.push(state_of(to)),
                (false, false) => {}
            },
            FsEvent::Rescan(folder) => {
                // The folder itself can be new or gone.
                if folder != root && shown(folder) {
                    changes.push(state_of(folder));
                }
                let any_loaded =
                    loaded.contains(folder) || loaded.iter().any(|path| path.starts_with(folder));
                if any_loaded && !hidden(folder, root) {
                    changes.push(TreeChange::Rescan(folder.clone()));
                }
            }
        }
    }
    changes
}

/// Whether the tree hides the item at `path` (in or at `.git`).
fn hidden(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root)
        .is_ok_and(|relative| relative.components().any(|c| is_hidden_name(c.as_os_str())))
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Whether two different paths name the same item on disk. On a volume
/// that ignores case (the macOS default), `a.md` still exists after a
/// rename to `A.md`: then both paths are the same item (#84 review).
pub(crate) fn same_item(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

fn state_of(path: &Path) -> TreeChange {
    if exists(path) {
        TreeChange::Exists {
            path: path.to_path_buf(),
            kind: kind_of(path),
        }
    } else {
        TreeChange::Gone(path.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn events_become_changes_of_loaded_folders_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join("open/sub")).unwrap();
        fs::create_dir_all(root.join("closed")).unwrap();
        fs::write(root.join("open/new.md"), "x").unwrap();
        fs::write(root.join("open/moved.md"), "x").unwrap();
        fs::write(root.join("closed/c.md"), "x").unwrap();
        let loaded = HashSet::from([root.clone(), root.join("open")]);
        let batch = [
            FsEvent::Created(root.join("open/new.md")),
            FsEvent::Created(root.join("open/sub")),
            FsEvent::Removed(root.join("open/gone.md")),
            FsEvent::Created(root.join("closed/c.md")),
            FsEvent::Modified(root.join(".git/index")),
            FsEvent::Renamed {
                from: root.join("open/old.md"),
                to: root.join("open/moved.md"),
            },
            // Moved out of the tree: only the old path counts.
            FsEvent::Renamed {
                from: root.join("open/out.md"),
                to: root.join("closed/out.md"),
            },
            FsEvent::Rescan(root.join("closed")),
            FsEvent::Rescan(root.join("open")),
        ];
        let closed = TreeChange::Exists {
            path: root.join("closed"),
            kind: NodeKind::Folder,
        };
        let open = TreeChange::Exists {
            path: root.join("open"),
            kind: NodeKind::Folder,
        };
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Exists {
                    path: root.join("open/new.md"),
                    kind: NodeKind::File
                },
                TreeChange::Exists {
                    path: root.join("open/sub"),
                    kind: NodeKind::Folder
                },
                TreeChange::Gone(root.join("open/gone.md")),
                TreeChange::Renamed {
                    from: root.join("open/old.md"),
                    to: root.join("open/moved.md"),
                    kind: NodeKind::File
                },
                TreeChange::Gone(root.join("open/out.md")),
                closed,
                open,
                TreeChange::Rescan(root.join("open")),
            ]
        );
    }
}
