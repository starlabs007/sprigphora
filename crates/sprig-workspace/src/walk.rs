//! File walks: the file list of the tree filter (W-4) and of the file
//! index (Quick Open, TDD §8.1).
//!
//! Both walks use the classes of [`crate::visibility`]: never-shown items
//! are left out; ignored items only with [`IgnoredFiles::Exclude`].

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    sort::natural_cmp,
    tree::{NodeKind, kind_of},
    visibility::{GIT_DIR_NAME, IgnoredFiles, is_never_shown},
};

/// All files below `root`, as paths relative to `root`, in no fixed
/// order. Never-shown items are left out, and ignored items if `ignored`
/// is [`IgnoredFiles::Exclude`]. The walk does not follow links, so a link
/// loop cannot make it run forever. A link to a folder is a folder, as in
/// the tree, so it is not in the list. Items that cannot be read are
/// skipped.
///
/// The list is not sorted: with many files, a sort in Finder order costs
/// more than the walk. [`filter_files`] sorts only the files that match.
///
/// This does blocking file I/O: call it on a background thread.
pub fn walk_files(root: &Path, ignored: IgnoredFiles) -> Vec<PathBuf> {
    walk(root, ignored, None)
}

/// As [`walk_files`], but only the files at or below one of `targets`
/// (full paths below `root`). The walk starts at `root` and enters only
/// the folders on the way to a target, so the ignore files of the folders
/// above a target count, as in a full walk. The file index uses it for the
/// paths of a watch batch.
pub(crate) fn walk_targets(
    root: &Path,
    targets: Vec<PathBuf>,
    ignored: IgnoredFiles,
) -> Vec<PathBuf> {
    if targets.is_empty() {
        return Vec::new();
    }
    walk(root, ignored, Some(Arc::new(targets)))
}

fn walk(root: &Path, ignored: IgnoredFiles, targets: Option<Arc<Vec<PathBuf>>>) -> Vec<PathBuf> {
    let mut builder = ignore::WalkBuilder::new(root);
    builder.standard_filters(false);
    if ignored == IgnoredFiles::Exclude {
        // The same rules as git and ripgrep: `.gitignore` counts only in a
        // git repository; ignore files in folders above `root` count too.
        builder
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .ignore(true)
            .parents(true);
    }
    builder.filter_entry(move |entry| {
        if is_never_shown(entry.file_name()) {
            return false;
        }
        let path = entry.path();
        targets.as_ref().is_none_or(|targets| {
            targets
                .iter()
                .any(|target| path.starts_with(target) || target.starts_with(path))
        })
    });
    let walker = builder.build();
    walker
        .flatten()
        .filter(|entry| {
            entry.file_type().is_some_and(|t| {
                !t.is_dir() && !(t.is_symlink() && kind_of(entry.path()) == NodeKind::Folder)
            })
        })
        .filter_map(|entry| Some(entry.path().strip_prefix(root).ok()?.to_path_buf()))
        .collect()
}

/// The folders below `root` (not `root` itself) that hold a `.git` item:
/// the roots of nested repositories and submodules (G-1), sorted. The walk
/// uses the ignore rules, as the file index does, so a repository in an
/// ignored folder (for example in `node_modules/`) is not found. It goes
/// into nested repositories too (a submodule of a submodule).
///
/// This does blocking file I/O: call it on a background thread.
pub fn find_repo_roots(root: &Path) -> Vec<PathBuf> {
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .standard_filters(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .filter_entry(|entry| {
            // Only folders can hold a repository.
            !is_never_shown(entry.file_name()) && entry.file_type().is_some_and(|t| t.is_dir())
        });
    let mut roots: Vec<PathBuf> = builder
        .build()
        .flatten()
        .filter(|entry| entry.depth() > 0)
        .map(ignore::DirEntry::into_path)
        .filter(|folder| folder.join(GIT_DIR_NAME).symlink_metadata().is_ok())
        .collect();
    roots.sort_unstable();
    roots
}

/// The files whose name contains `query`, without case, in path order
/// (Finder order of each path). An empty query (after trimming spaces)
/// matches nothing: the tree shows all files then.
pub fn filter_files(files: &[PathBuf], query: &str) -> Vec<PathBuf> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<PathBuf> = files
        .iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().to_lowercase().contains(&query))
        })
        .cloned()
        .collect();
    found.sort_by(|a, b| {
        natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
    });
    found
}
