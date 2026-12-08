//! File index for Quick Open (T-6, TDD §8.1).
//!
//! A flat list of all files of the workspace, without never-shown and
//! ignored items ([`crate::visibility`]). The UI builds it on the
//! background executor after the first frame, and keeps it current with
//! each watch batch ([`FileIndex::updated`], also on the background
//! executor). The UI thread only swaps the index.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    visibility::{GIT_DIR_NAME, IgnoredFiles, is_never_shown_path},
    walk::{walk_files, walk_targets},
    watch::FsEvent,
};

/// Ignore files in the workspace: a change to one changes which files of
/// its folder are ignored.
pub const IGNORE_FILE_NAMES: &[&str] = &[".gitignore", ".ignore"];

/// The exclude file of a git repository, relative to the workspace root. A
/// change to it can change the whole index.
const GIT_EXCLUDE_PATH: &[&str] = &[GIT_DIR_NAME, "info", "exclude"];

/// The files of a workspace, as paths relative to the root, sorted by
/// path. Cheap to clone: the list is shared.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FileIndex {
    files: Arc<Vec<PathBuf>>,
}

impl FileIndex {
    /// Walk all files below `root`. This does blocking file I/O: call it on
    /// a background thread.
    pub fn build(root: &Path) -> Self {
        let mut files = walk_files(root, IgnoredFiles::Exclude);
        files.sort_unstable();
        Self {
            files: Arc::new(files),
        }
    }

    /// The files, sorted by path.
    pub fn files(&self) -> &Arc<Vec<PathBuf>> {
        &self.files
    }

    /// The number of files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the index has no files.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The index after the watch `batch`, or `None` if the batch changes
    /// nothing. Each path of the batch is walked again with the ignore
    /// rules; a changed ignore file walks its folder again, and a changed
    /// `.git/info/exclude` (or a new or removed `.git`) the whole
    /// workspace. This does blocking file I/O: call it on a background
    /// thread.
    pub fn updated(&self, batch: &[FsEvent], root: &Path) -> Option<Self> {
        let targets = targets(batch, root);
        if targets.is_empty() {
            return None;
        }
        let updated = if targets.iter().any(|target| target == root) {
            Self::build(root)
        } else {
            let relative: Vec<PathBuf> = targets
                .iter()
                .filter_map(|target| Some(target.strip_prefix(root).ok()?.to_path_buf()))
                .collect();
            let mut walked = walk_targets(root, targets, IgnoredFiles::Exclude);
            walked.sort_unstable();
            Self {
                files: Arc::new(merge(&self.files, &relative, walked)),
            }
        };
        (updated != *self).then_some(updated)
    }
}

/// The paths whose files `batch` can change, the paths that the index walks
/// again: full paths of files and folders below `root`, or only `root` if
/// the batch can change any file (a changed `.git/info/exclude`, a root
/// ignore file). A changed ignore file gives its folder. Never-shown paths
/// are left out. Empty if the batch changes nothing in the workspace.
/// Workspace search uses it to search the changed files again (S-3).
pub fn changed_targets(batch: &[FsEvent], root: &Path) -> Vec<PathBuf> {
    targets(batch, root)
}

/// The paths to walk again for `batch`: full paths below `root` (or `root`
/// itself for a full walk).
fn targets(batch: &[FsEvent], root: &Path) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    for event in batch {
        for path in event.paths() {
            let Ok(relative) = path.strip_prefix(root) else {
                // A folder of an open file outside the workspace.
                continue;
            };
            let is = |names: &[&str]| relative.iter().eq(names.iter().map(OsStr::new));
            let git_changed = is(&[GIT_DIR_NAME])
                && matches!(
                    event,
                    FsEvent::Created(_) | FsEvent::Removed(_) | FsEvent::Renamed { .. }
                );
            if relative.as_os_str().is_empty() || git_changed || is(GIT_EXCLUDE_PATH) {
                return vec![root.to_path_buf()];
            }
            if is_never_shown_path(path, root) {
                continue;
            }
            let is_ignore_file = path
                .file_name()
                .is_some_and(|name| IGNORE_FILE_NAMES.iter().any(|n| name == *n));
            let target = match path.parent() {
                Some(folder) if is_ignore_file => folder,
                _ => path,
            };
            if target == root {
                return vec![root.to_path_buf()];
            }
            targets.push(target.to_path_buf());
        }
    }
    targets
}

/// The files of `old` that are not at or below one of `removed`, merged
/// with `added` (sorted). All paths are relative and `old` is sorted, so
/// the files below a path are one run in `old`.
fn merge(old: &[PathBuf], removed: &[PathBuf], added: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut skip = vec![false; old.len()];
    for prefix in removed {
        let start = old.partition_point(|file| file < prefix);
        for (ix, file) in old.iter().enumerate().skip(start) {
            if !file.starts_with(prefix) {
                break;
            }
            skip[ix] = true;
        }
    }
    let kept = old
        .iter()
        .zip(skip)
        .filter(|(_, skip)| !skip)
        .map(|(file, _)| file);
    let mut merged = Vec::with_capacity(old.len() + added.len());
    let mut added = added.into_iter().peekable();
    for file in kept {
        while let Some(new) = added.next_if(|new| new < file) {
            merged.push(new);
        }
        if added.peek() != Some(file) {
            merged.push(file.clone());
        }
    }
    merged.extend(added);
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn merge_removes_runs_and_adds_in_order() {
        let old = paths(&["a.md", "b/c.md", "b/d/e.md", "b.md", "z.md"]);
        let merged = merge(&old, &paths(&["b"]), paths(&["b/n.md", "c.md"]));
        assert_eq!(merged, paths(&["a.md", "b/n.md", "b.md", "c.md", "z.md"]));
        // A path that is in both lists shows once.
        let merged = merge(&old, &[], paths(&["a.md"]));
        assert_eq!(merged, old);
    }

    #[test]
    fn targets_of_a_batch() {
        let root = PathBuf::from("/w");
        let batch = [
            FsEvent::Created(root.join("a.md")),
            FsEvent::Modified(root.join(".git/index")),
            FsEvent::Created(root.join("docs/.DS_Store")),
            FsEvent::Modified(root.join("docs/.gitignore")),
            FsEvent::Created(PathBuf::from("/other/x.md")),
            FsEvent::Renamed {
                from: root.join("old.md"),
                to: root.join("new.md"),
            },
        ];
        assert_eq!(
            targets(&batch, &root),
            [
                root.join("a.md"),
                root.join("docs"),
                root.join("old.md"),
                root.join("new.md")
            ]
        );
        for event in [
            FsEvent::Modified(root.join(".git/info/exclude")),
            FsEvent::Created(root.join(".git")),
            FsEvent::Modified(root.join(".gitignore")),
            FsEvent::Rescan(root.clone()),
        ] {
            assert_eq!(targets(&[event], &root), std::slice::from_ref(&root));
        }
        assert!(targets(&[FsEvent::Modified(root.join(".git"))], &root).is_empty());
    }
}
