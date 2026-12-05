//! File list for the tree filter (W-4).
//!
//! In M0 the filter walks the whole workspace once, on the background
//! executor. The file index of M1 (TDD §8.1, Quick Open) replaces this walk.

use std::path::{Path, PathBuf};

use crate::{
    sort::natural_cmp,
    tree::{NodeKind, is_hidden_name, kind_of},
};

/// All files below `root`, as paths relative to `root`, in no fixed
/// order. The walk shows the same items as the tree: all files, also hidden
/// and git-ignored ones, but nothing in `.git`. It does not follow links, so
/// a link loop cannot make it run forever. A link to a folder is a folder,
/// as in the tree, so it is not in the list. Items that cannot be read are
/// skipped.
///
/// The list is not sorted: with many files, a sort in Finder order costs
/// more than the walk. [`filter_files`] sorts only the files that match.
///
/// This does blocking file I/O: call it on a background thread.
pub fn walk_files(root: &Path) -> Vec<PathBuf> {
    let walker = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .filter_entry(|entry| !is_hidden_name(entry.file_name()))
        .build();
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
