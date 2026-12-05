//! The workspace of a window (W-1, TDD §8.1).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::tree::FileTree;

/// One workspace: a folder, its file tree and its tab and pane state.
///
/// v1.0 has one workspace for each window (W-1). v1.1 (W-2, W-3) puts a
/// list of workspaces in a window; the tab and pane state is in
/// [`WorkspaceState`] so that this change only adds the list.
#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
    tree: FileTree,
    state: WorkspaceState,
}

impl Workspace {
    /// Open the folder at `path` as a workspace. The root is the canonical
    /// path of the folder. Fails if `path` does not exist or is not a folder.
    pub fn open(path: &Path) -> io::Result<Self> {
        let root = fs::canonicalize(path)?;
        if !root.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Self::with_canonical_root(root))
    }

    /// A workspace for `root`, which must be a canonical folder path (the
    /// app makes it canonical when the user opens the folder).
    pub fn with_canonical_root(root: PathBuf) -> Self {
        Self {
            tree: FileTree::new(root.clone()),
            root,
            state: WorkspaceState::default(),
        }
    }

    /// The canonical path of the workspace folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The file tree.
    pub fn tree(&self) -> &FileTree {
        &self.tree
    }

    /// The file tree, to load folders or apply changes.
    pub fn tree_mut(&mut self) -> &mut FileTree {
        &mut self.tree
    }

    /// The tab and pane state.
    pub fn state(&self) -> &WorkspaceState {
        &self.state
    }

    /// The tab and pane state, to change it.
    pub fn state_mut(&mut self) -> &mut WorkspaceState {
        &mut self.state
    }
}

/// Tab and pane state of a workspace. M0 has one content area; tabs come in
/// M1 (T-1), so for now this is the list of opened files and the active one.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct WorkspaceState {
    open_files: Vec<PathBuf>,
    active: Option<usize>,
}

impl WorkspaceState {
    /// Open `path` and make it the active file. A file that is open
    /// already only becomes active.
    pub fn open_file(&mut self, path: PathBuf) {
        let ix = match self.open_files.iter().position(|p| *p == path) {
            Some(ix) => ix,
            None => {
                self.open_files.push(path);
                self.open_files.len() - 1
            }
        };
        self.active = Some(ix);
    }

    /// The open files, in the order they were opened.
    pub fn open_files(&self) -> &[PathBuf] {
        &self.open_files
    }

    /// The active file, if a file is open.
    pub fn active_file(&self) -> Option<&Path> {
        Some(self.open_files.get(self.active?)?.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_file_activates_without_duplicates() {
        let mut state = WorkspaceState::default();
        assert_eq!(state.active_file(), None);
        state.open_file("/w/a.md".into());
        state.open_file("/w/b.md".into());
        state.open_file("/w/a.md".into());
        assert_eq!(state.open_files().len(), 2);
        assert_eq!(state.active_file(), Some(Path::new("/w/a.md")));
    }
}
