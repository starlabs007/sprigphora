//! Which items of the workspace folder show (#55).
//!
//! Every item is in one of three classes:
//!
//! 1. **Never shown**: git internals and items that macOS makes
//!    ([`is_never_shown`]). No view shows them: not the tree, not the tree
//!    filter, not Quick Open, not search.
//! 2. **Ignored**: items that `.gitignore`, `.ignore` or the global git
//!    excludes ignore (for example `target/`). The tree and its filter show
//!    them; Quick Open and search (S-2) do not ([`IgnoredFiles`]).
//! 3. **Shown**: all other items, also dot files that are not ignored (for
//!    example `.github/`): they are often the user's content.
//!
//! W-5 (v1.1) adds settings to hide class 2 and the dot files of class 3.

use std::{
    ffi::OsStr,
    path::{Component, Path},
};

/// Name of the git folder. In a git worktree or a submodule, `.git` is a
/// file; it is never shown either.
pub const GIT_DIR_NAME: &str = ".git";

/// Names that are never shown: the git folder, and items that macOS makes
/// in folders and on volumes.
pub const NEVER_SHOWN_NAMES: &[&str] = &[
    GIT_DIR_NAME,
    ".DS_Store",
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
    ".DocumentRevisions-V100",
    // The custom folder icon of Finder. The name ends with a carriage
    // return.
    "Icon\r",
];

/// Start of the names of AppleDouble files (`._name`): macOS writes them
/// on volumes that cannot keep extended attributes.
pub const APPLE_DOUBLE_PREFIX: &str = "._";

/// Whether an item with this name is never shown (class 1).
pub fn is_never_shown(name: &OsStr) -> bool {
    NEVER_SHOWN_NAMES.iter().any(|never| name == *never)
        || name
            .as_encoded_bytes()
            .starts_with(APPLE_DOUBLE_PREFIX.as_bytes())
}

/// Whether the item at `path` (below `root`) is never shown: its name or
/// the name of a folder above it (up to `root`) is never shown. A path
/// that is not below `root` is not checked here.
pub fn is_never_shown_path(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        relative
            .components()
            .any(|c| matches!(c, Component::Normal(name) if is_never_shown(name)))
    })
}

/// Whether a file walk lists ignored items (class 2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IgnoredFiles {
    /// List them, as the tree shows them (the tree filter).
    Include,
    /// Leave them out (the file index of Quick Open, search).
    Exclude,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn never_shown_names() {
        for name in [".git", ".DS_Store", "._notes.md", "Icon\r", ".Trashes"] {
            assert!(is_never_shown(OsStr::new(name)), "{name:?}");
        }
        for name in [
            ".github",
            ".gitignore",
            ".env",
            "Icon",
            "notes.md",
            "_x",
            ".",
        ] {
            assert!(!is_never_shown(OsStr::new(name)), "{name:?}");
        }
    }

    #[test]
    fn never_shown_paths() {
        let root = PathBuf::from("/w");
        assert!(is_never_shown_path(&root.join(".git/HEAD"), &root));
        assert!(is_never_shown_path(&root.join("docs/.DS_Store"), &root));
        assert!(!is_never_shown_path(&root.join(".github/ci.yml"), &root));
        assert!(!is_never_shown_path(&root, &root));
        // Only the part below the root counts.
        let root = PathBuf::from("/.git/w");
        assert!(!is_never_shown_path(&root.join("a.md"), &root));
    }
}
