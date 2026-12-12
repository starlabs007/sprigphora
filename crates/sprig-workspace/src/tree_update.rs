//! From watch events to file tree changes (W-7, TDD §8.2).
//!
//! [`resolve_tree_changes`] runs on a background thread: it drops the
//! events that the tree does not show (folders that are not loaded, items
//! that are never shown)
//! and reads the disk for the rest. The UI thread then only applies the
//! result with [`FileTree::apply_change`] (#54).
//!
//! [`FileTree::apply_change`]: crate::FileTree::apply_change

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::{
    tree::{NodeKind, kind_of},
    visibility::is_never_shown_path,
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
        path.parent().is_some_and(|parent| loaded.contains(parent))
            && !is_never_shown_path(path, root)
    };
    let mut renames: Vec<Option<Vec<TreeChange>>> = batch
        .iter()
        .map(|event| match event {
            FsEvent::Renamed { from, to } => Some(resolve_rename(from, to, shown)),
            _ => None,
        })
        .collect();
    let covered = covered_by_a_later_rename(batch);
    let held = held_for_a_later_folder_rename(batch, &renames, shown);
    let rescan_after: HashSet<usize> = held.iter().flatten().copied().collect();
    let mut changes = Vec::new();
    for (ix, event) in batch.iter().enumerate() {
        match event {
            FsEvent::Created(path) | FsEvent::Removed(path) | FsEvent::Modified(path) => {
                if shown(path) && !covered[ix] && held[ix].is_none() {
                    changes.push(state_of(path));
                }
            }
            FsEvent::Renamed { to, .. } => {
                changes.extend(renames[ix].take().unwrap_or_default());
                if rescan_after.contains(&ix) {
                    changes.push(TreeChange::Rescan(to.clone()));
                }
            }
            FsEvent::Rescan(folder) => {
                // The folder itself can be new or gone.
                if folder != root && shown(folder) {
                    changes.push(state_of(folder));
                }
                let any_loaded =
                    loaded.contains(folder) || loaded.iter().any(|path| path.starts_with(folder));
                if any_loaded && !is_never_shown_path(folder, root) {
                    changes.push(TreeChange::Rescan(folder.clone()));
                }
            }
        }
    }
    changes
}

/// The changes of one `Renamed` event, with the disk read.
fn resolve_rename(from: &Path, to: &Path, shown: impl Fn(&Path) -> bool) -> Vec<TreeChange> {
    match (shown(from), shown(to)) {
        (true, true) => match state_of(to) {
            TreeChange::Exists { kind, .. } if !exists(from) || same_item(from, to) => {
                vec![TreeChange::Renamed {
                    from: from.to_path_buf(),
                    to: to.to_path_buf(),
                    kind,
                }]
            }
            // Not a plain rename any more: give each path its state.
            to_state => vec![state_of(from), to_state],
        },
        (true, false) => vec![state_of(from)],
        (false, true) => vec![state_of(to)],
        (false, false) => vec![],
    }
}

/// Whether the changes of a `Renamed` event move the node (and, for a
/// folder, its loaded children) to the new path.
fn is_plain_rename(changes: &[TreeChange]) -> bool {
    matches!(changes, [TreeChange::Renamed { .. }])
}

/// For each event of `batch`: whether it is a `Created`, `Removed` or
/// `Modified` event of a path that a later `Renamed` of the batch starts
/// from or goes to (#196). The rename reads the disk state of each of its
/// paths that the tree shows, so such an event adds nothing, and it can
/// break the rename: FSEvents can give the old path of a rename the flags
/// of an earlier write too, and `notify` makes an event for each flag. A
/// `Modified(old)` before the rename would then remove the node (the old
/// path is gone from disk), and the rename would add a new node: the
/// selection would go. A change after the rename is not lost either:
/// `Batcher` can move its event before the rename, but the rename reads
/// the disk (for example a new file at the old path).
///
/// The paths below a renamed folder are not covered here (a `Removed` there
/// can be a real delete): see [`held_for_a_later_folder_rename`].
fn covered_by_a_later_rename(batch: &[FsEvent]) -> Vec<bool> {
    let mut later_renames: HashSet<&Path> = HashSet::new();
    let mut covered = vec![false; batch.len()];
    for (ix, event) in batch.iter().enumerate().rev() {
        match event {
            FsEvent::Renamed { from, to } => {
                later_renames.insert(from);
                later_renames.insert(to);
            }
            FsEvent::Created(path) | FsEvent::Removed(path) | FsEvent::Modified(path) => {
                covered[ix] = later_renames.contains(path.as_path());
            }
            FsEvent::Rescan(_) => {}
        }
    }
    covered
}

/// For each event of `batch`: the index of the nearest later `Renamed`
/// that moves a folder (a plain rename, `renames[ix]`) from a path above
/// it, if the event is a `Created`, `Removed` or `Modified` event of a path
/// that the tree shows (V1.0-15, #199). The same FSEvents flags as in
/// [`covered_by_a_later_rename`] can give `[Modified(old/x.md), Renamed {
/// old → new }]`: at its old path `x.md` is gone from disk, so it would be
/// removed, and it would not move with the folder. Such an event is held,
/// and the folder at its new place is read again after the rename
/// (`TreeChange::Rescan(new)`): a reload keeps the ids of the nodes that
/// still exist, a deleted file goes, and a new file shows.
fn held_for_a_later_folder_rename(
    batch: &[FsEvent],
    renames: &[Option<Vec<TreeChange>>],
    shown: impl Fn(&Path) -> bool,
) -> Vec<Option<usize>> {
    // The plain renames after the event, the nearest last.
    let mut later_renames: Vec<(usize, &Path)> = Vec::new();
    let mut held = vec![None; batch.len()];
    for (ix, event) in batch.iter().enumerate().rev() {
        match event {
            FsEvent::Renamed { from, .. } => {
                if renames[ix].as_deref().is_some_and(is_plain_rename) {
                    later_renames.push((ix, from));
                }
            }
            FsEvent::Created(path) | FsEvent::Removed(path) | FsEvent::Modified(path) => {
                if shown(path) {
                    held[ix] = later_renames
                        .iter()
                        .rev()
                        .find(|(_, from)| path != from && path.starts_with(from))
                        .map(|&(rename, _)| rename);
                }
            }
            FsEvent::Rescan(_) => {}
        }
    }
    held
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

    #[test]
    fn events_before_a_rename_of_their_path_are_covered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join("sub")).unwrap();
        // On disk the move is done: `a.md` is gone, `sub/a.md` exists.
        fs::write(root.join("sub/a.md"), "x").unwrap();
        fs::write(root.join("other.md"), "x").unwrap();
        let loaded = HashSet::from([root.clone(), root.join("sub")]);
        let batch = [
            FsEvent::Created(root.join("a.md")),
            FsEvent::Modified(root.join("other.md")),
            FsEvent::Created(root.join("sub/a.md")),
            FsEvent::Renamed {
                from: root.join("a.md"),
                to: root.join("sub/a.md"),
            },
            // After the rename: still a change of its path.
            FsEvent::Removed(root.join("a.md")),
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Exists {
                    path: root.join("other.md"),
                    kind: NodeKind::File
                },
                TreeChange::Renamed {
                    from: root.join("a.md"),
                    to: root.join("sub/a.md"),
                    kind: NodeKind::File
                },
                TreeChange::Gone(root.join("a.md")),
            ]
        );
    }

    /// A new file at the old path after the rename: `Batcher` keeps one
    /// entry per path at its first place, so `Created(a)` can come before
    /// the rename and is skipped. The rename reads the disk, so both paths
    /// still show (#196 review).
    #[test]
    fn a_new_file_at_the_old_path_moved_before_the_rename_still_shows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        // On disk: `a.md` was renamed to `b.md`, then a new `a.md` was made.
        fs::write(root.join("b.md"), "old").unwrap();
        fs::write(root.join("a.md"), "new").unwrap();
        let loaded = HashSet::from([root.clone()]);
        let batch = [
            FsEvent::Created(root.join("a.md")),
            FsEvent::Renamed {
                from: root.join("a.md"),
                to: root.join("b.md"),
            },
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Exists {
                    path: root.join("a.md"),
                    kind: NodeKind::File
                },
                TreeChange::Exists {
                    path: root.join("b.md"),
                    kind: NodeKind::File
                },
            ]
        );
    }

    #[test]
    fn covered_events_are_found_from_the_end() {
        let path = |name: &str| PathBuf::from("/w").join(name);
        let batch = [
            FsEvent::Modified(path("a")),
            FsEvent::Modified(path("b")),
            FsEvent::Rescan(path("a")),
            FsEvent::Renamed {
                from: path("a"),
                to: path("c"),
            },
            FsEvent::Created(path("a")),
            FsEvent::Created(path("c")),
            FsEvent::Renamed {
                from: path("c"),
                to: path("d"),
            },
        ];
        assert_eq!(
            covered_by_a_later_rename(&batch),
            [true, false, false, false, false, true, false]
        );
    }

    /// The disk after `docs/sub` moved to `other/sub` (with `b.md` in it),
    /// and the loaded folders from before the move.
    fn moved_folder() -> (tempfile::TempDir, PathBuf, HashSet<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("other/sub")).unwrap();
        fs::write(root.join("other/sub/b.md"), "x").unwrap();
        let loaded = HashSet::from([
            root.clone(),
            root.join("docs"),
            root.join("docs/sub"),
            root.join("other"),
        ]);
        (dir, root, loaded)
    }

    fn folder_move(root: &Path) -> FsEvent {
        FsEvent::Renamed {
            from: root.join("docs/sub"),
            to: root.join("other/sub"),
        }
    }

    fn folder_moved(root: &Path) -> TreeChange {
        TreeChange::Renamed {
            from: root.join("docs/sub"),
            to: root.join("other/sub"),
            kind: NodeKind::Folder,
        }
    }

    #[test]
    fn events_below_a_folder_before_its_move_are_held_for_a_rescan() {
        let (_dir, root, loaded) = moved_folder();
        for event in [
            FsEvent::Modified(root.join("docs/sub/b.md")),
            FsEvent::Removed(root.join("docs/sub/gone.md")),
            FsEvent::Created(root.join("docs/sub/c.md")),
        ] {
            let batch = [event.clone(), folder_move(&root)];
            assert_eq!(
                resolve_tree_changes(&batch, &root, &loaded),
                [
                    folder_moved(&root),
                    TreeChange::Rescan(root.join("other/sub"))
                ],
                "{event:?}"
            );
        }
    }

    #[test]
    fn many_held_events_give_one_rescan() {
        let (_dir, root, loaded) = moved_folder();
        let batch = [
            FsEvent::Modified(root.join("docs/sub/b.md")),
            FsEvent::Modified(root.join("docs/other.md")),
            FsEvent::Removed(root.join("docs/sub/gone.md")),
            folder_move(&root),
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Gone(root.join("docs/other.md")),
                folder_moved(&root),
                TreeChange::Rescan(root.join("other/sub")),
            ]
        );
    }

    #[test]
    fn a_folder_move_with_no_event_below_it_adds_no_rescan() {
        let (_dir, root, loaded) = moved_folder();
        fs::write(root.join("docs/other.md"), "x").unwrap();
        let batch = [
            // Shown, but not below the moved folder: not held.
            FsEvent::Modified(root.join("docs/other.md")),
            folder_move(&root),
            // After the move: not held.
            FsEvent::Modified(root.join("docs/sub/b.md")),
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Exists {
                    path: root.join("docs/other.md"),
                    kind: NodeKind::File
                },
                folder_moved(&root),
                TreeChange::Gone(root.join("docs/sub/b.md"))
            ]
        );
    }

    #[test]
    fn a_folder_moved_out_of_the_loaded_tree_holds_nothing() {
        let (_dir, root, mut loaded) = moved_folder();
        loaded.remove(&root.join("other"));
        let batch = [
            FsEvent::Modified(root.join("docs/sub/b.md")),
            folder_move(&root),
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [
                TreeChange::Gone(root.join("docs/sub/b.md")),
                TreeChange::Gone(root.join("docs/sub")),
            ]
        );
    }

    #[test]
    fn events_in_a_folder_that_is_not_loaded_are_not_held() {
        let (_dir, root, mut loaded) = moved_folder();
        loaded.remove(&root.join("docs/sub"));
        let batch = [
            FsEvent::Modified(root.join("docs/sub/b.md")),
            folder_move(&root),
        ];
        assert_eq!(
            resolve_tree_changes(&batch, &root, &loaded),
            [folder_moved(&root)]
        );
    }

    #[test]
    fn a_held_event_waits_for_the_nearest_folder_move() {
        // `docs/sub` moved to `docs/sub2`, then `docs` to `other/docs`. Both
        // count as plain renames here (no disk read).
        let root = PathBuf::from("/w");
        let loaded = HashSet::from([root.clone(), root.join("docs"), root.join("docs/sub")]);
        let batch = [
            FsEvent::Modified(root.join("docs/sub/b.md")),
            FsEvent::Renamed {
                from: root.join("docs/sub"),
                to: root.join("docs/sub2"),
            },
            FsEvent::Renamed {
                from: root.join("docs"),
                to: root.join("other/docs"),
            },
        ];
        let renames: Vec<_> = batch
            .iter()
            .map(|event| match event {
                FsEvent::Renamed { .. } => Some(vec![folder_moved(&root)]),
                _ => None,
            })
            .collect();
        let shown = |path: &Path| path.parent().is_some_and(|parent| loaded.contains(parent));
        assert_eq!(
            held_for_a_later_folder_rename(&batch, &renames, shown),
            [Some(1), None, None]
        );
    }
}
