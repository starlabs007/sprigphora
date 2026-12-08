//! File tree model (W-4, TDD §8.1).
//!
//! The tree loads a folder only when the UI asks for it (lazy load). The
//! UI reads the folder with [`read_folder`] on the background executor and
//! gives the result to [`FileTree::set_children`] on the UI thread.
//!
//! [`FileTree::add_path`], [`FileTree::remove_path`] and
//! [`FileTree::rename_path`] change only the loaded part of the tree. The
//! watcher (M1, W-7) uses them. A node keeps its [`NodeId`] while it exists,
//! also after a rename or a reload, so the UI keeps expansion and selection.
//!
//! The tree never writes to disk (F-11).

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs, io,
    path::{Component, Path, PathBuf},
};

use crate::{sort::compare_entries, tree_update::TreeChange, visibility::is_never_shown};

/// Id of a node in a [`FileTree`]. Ids are not used again after their node
/// is removed, so an old id never points to a different node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct NodeId(usize);

/// The type of a node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NodeKind {
    /// A file, or a link that does not point to a folder.
    File,
    /// A folder, or a link to a folder.
    Folder,
}

/// One node of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    name: OsString,
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Option<Vec<NodeId>>,
}

impl Node {
    /// The file or folder name (the last part of the path).
    pub fn name(&self) -> &OsStr {
        &self.name
    }

    /// The name as text, for display.
    pub fn name_lossy(&self) -> Cow<'_, str> {
        self.name.to_string_lossy()
    }

    /// File or folder.
    pub fn kind(&self) -> NodeKind {
        self.kind
    }

    /// Whether this node is a folder.
    pub fn is_folder(&self) -> bool {
        self.kind == NodeKind::Folder
    }

    /// The parent folder. `None` for the root.
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// The children, in tree order. `None` if the folder is not loaded yet
    /// (and always for a file).
    pub fn children(&self) -> Option<&[NodeId]> {
        self.children.as_deref()
    }
}

/// One entry of a folder listing, from [`read_folder`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    /// The file or folder name.
    pub name: OsString,
    /// File or folder.
    pub kind: NodeKind,
}

/// A visible row of the tree: a node and its depth (0 for the children of
/// the root).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    /// The node of the row.
    pub id: NodeId,
    /// Depth below the root.
    pub depth: usize,
}

/// Read one folder: its entries, without the hidden ones, in tree order.
/// This does blocking file I/O: call it on a background thread.
pub fn read_folder(path: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        // An entry that cannot be read (for example removed during the read)
        // is not shown.
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        if is_never_shown(&name) {
            continue;
        }
        entries.push(Entry {
            kind: kind_of(&entry.path()),
            name,
        });
    }
    entries.sort_by(|a, b| compare_entries((a.kind, &a.name), (b.kind, &b.name)));
    Ok(entries)
}

/// A folder that a restore read (#88): its path below the workspace folder,
/// its listing, and whether it was expanded. Folders that are only the
/// parents of an expanded folder are read too, with `expanded: false`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RestoredFolder {
    /// The path below the workspace folder; empty for the root.
    pub path: PathBuf,
    /// The listing, as [`read_folder`] gives it.
    pub entries: Vec<Entry>,
    /// Whether the folder was expanded.
    pub expanded: bool,
}

/// Read the folders of a restored tree (#88): the root, each folder of
/// `expanded` (paths below `root`) and their parents, parents first. This
/// does blocking file I/O: call it on a background thread.
///
/// A folder is read only if its parent's listing has a folder of that name.
/// So a folder that was deleted, that became a file or that is never shown
/// (`.git`) is skipped, with all folders below it. A folder that cannot be
/// read is skipped too (log only), as a failed expand.
pub fn read_restored_folders(root: &Path, expanded: &[PathBuf]) -> Vec<RestoredFolder> {
    let wanted: HashSet<&Path> = expanded.iter().map(PathBuf::as_path).collect();
    // All folders to read: each expanded folder and its parents.
    let mut paths: Vec<&Path> = vec![Path::new("")];
    let mut seen: HashSet<&Path> = paths.iter().copied().collect();
    for path in expanded {
        let mut ancestors: Vec<&Path> = path.ancestors().filter(|p| seen.insert(p)).collect();
        ancestors.reverse();
        paths.extend(ancestors);
    }
    // Parents first: by depth, and the order of the list in each depth.
    paths.sort_by_key(|p| p.components().count());

    let mut listings: HashMap<&Path, Vec<Entry>> = HashMap::new();
    let mut folders = Vec::new();
    for path in paths {
        if let Some((parent, name)) = path.parent().zip(path.file_name()) {
            let is_listed_folder = listings.get(parent).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|e| e.kind == NodeKind::Folder && e.name == name)
            });
            if !is_listed_folder {
                continue;
            }
        }
        match read_folder(&root.join(path)) {
            Ok(entries) => {
                listings.insert(path, entries.clone());
                folders.push(RestoredFolder {
                    path: path.to_path_buf(),
                    entries,
                    expanded: wanted.contains(path),
                });
            }
            Err(err) => {
                tracing::debug!(path = %path.display(), "cannot read a restored folder: {err}");
            }
        }
    }
    folders
}

/// The kind of the item at `path`. Links are followed, so a link to a
/// folder is a folder. A broken link is a file.
pub fn kind_of(path: &Path) -> NodeKind {
    match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => NodeKind::Folder,
        _ => NodeKind::File,
    }
}

/// The file tree of one workspace.
#[derive(Clone, Debug)]
pub struct FileTree {
    root_path: PathBuf,
    /// All nodes. A removed node leaves `None`, so that ids stay valid.
    nodes: Vec<Option<Node>>,
}

const ROOT: NodeId = NodeId(0);

impl FileTree {
    /// A tree for the folder `root_path`, with nothing loaded yet. The path
    /// must be canonical (see [`crate::Workspace::open`]).
    pub fn new(root_path: PathBuf) -> Self {
        let name = root_path
            .file_name()
            .unwrap_or(root_path.as_os_str())
            .to_os_string();
        let root = Node {
            name,
            kind: NodeKind::Folder,
            parent: None,
            children: None,
        };
        Self {
            root_path,
            nodes: vec![Some(root)],
        }
    }

    /// The root node (the workspace folder). The UI does not show it as a row.
    pub fn root(&self) -> NodeId {
        ROOT
    }

    /// The path of the workspace folder.
    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// The node with this id, if it still exists.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0)?.as_ref()
    }

    fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id.0)?.as_mut()
    }

    /// The number of nodes in the tree, with the root.
    pub fn len(&self) -> usize {
        self.nodes.iter().flatten().count()
    }

    /// Always false: the tree always has its root.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The path of a node, below the workspace folder.
    pub fn relative_path(&self, id: NodeId) -> Option<PathBuf> {
        let mut names = Vec::new();
        let mut node = self.node(id)?;
        while let Some(parent) = node.parent {
            names.push(node.name.as_os_str());
            node = self.node(parent)?;
        }
        Some(names.into_iter().rev().collect())
    }

    /// The full path of a node.
    pub fn path(&self, id: NodeId) -> Option<PathBuf> {
        Some(self.root_path.join(self.relative_path(id)?))
    }

    /// The node at `path` (full, or relative to the root), if it is in the
    /// loaded part of the tree.
    pub fn find(&self, path: &Path) -> Option<NodeId> {
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.root_path).ok()?
        } else {
            path
        };
        let mut id = ROOT;
        for component in relative.components() {
            match component {
                Component::Normal(name) => id = self.child_named(id, name)?,
                Component::CurDir => {}
                _ => return None,
            }
        }
        Some(id)
    }

    /// The child of `parent` with this name. The children are in tree
    /// order, so this is a binary search for each kind: a folder can hold
    /// many thousands of entries, and each watch event looks up its path.
    fn child_named(&self, parent: NodeId, name: &OsStr) -> Option<NodeId> {
        let children = self.node(parent)?.children.as_ref()?;
        [NodeKind::Folder, NodeKind::File]
            .into_iter()
            .find_map(|kind| {
                let ix = children
                    .binary_search_by(|&child| match self.node(child) {
                        Some(n) => compare_entries((n.kind, &n.name), (kind, name)),
                        None => Ordering::Less,
                    })
                    .ok()?;
                Some(children[ix])
            })
    }

    /// Set the children of a loaded or not loaded folder from a listing
    /// ([`read_folder`]), which must be in tree order. A child that has the same name and kind as before
    /// keeps its id and its loaded children; other old children are removed.
    /// Returns false if `id` is not a folder of this tree.
    pub fn set_children(&mut self, id: NodeId, entries: Vec<Entry>) -> bool {
        let Some(node) = self.node_mut(id).filter(|n| n.is_folder()) else {
            return false;
        };
        let old = node.children.take().unwrap_or_default();
        // Old children by name and kind. A map, because a folder can hold
        // many thousands of entries.
        let mut reusable: HashMap<(OsString, NodeKind), NodeId> = old
            .iter()
            .filter_map(|&child| {
                let n = self.node(child)?;
                Some(((n.name.clone(), n.kind), child))
            })
            .collect();
        let mut children = Vec::with_capacity(entries.len());
        for entry in entries {
            if is_never_shown(&entry.name) {
                continue;
            }
            let key = (entry.name, entry.kind);
            let child = match reusable.remove(&key) {
                Some(child) => child,
                None => self.push_node(key.0, key.1, id),
            };
            children.push(child);
        }
        for child in reusable.into_values() {
            self.free(child);
        }
        // The listing is in tree order already. A check in release builds
        // would cost 2 ms for 11,000 entries on the UI thread (#54).
        debug_assert!(
            children.is_sorted_by(|&a, &b| self.cmp_nodes(a, b).is_le()),
            "set_children needs entries in tree order (read_folder)"
        );
        if let Some(node) = self.node_mut(id) {
            node.children = Some(children);
        }
        true
    }

    /// Load a folder now, on this thread (blocking I/O). For tests and
    /// tools; the UI uses [`read_folder`] on the background executor.
    pub fn load_blocking(&mut self, id: NodeId) -> io::Result<()> {
        let path = self.path(id).ok_or(io::ErrorKind::NotFound)?;
        let entries = read_folder(&path)?;
        self.set_children(id, entries);
        Ok(())
    }

    /// Set the listings of a restore (#88), from [`read_restored_folders`],
    /// parents first. A folder that is not in the tree (any more) is
    /// skipped. Returns the ids of the folders that were expanded.
    pub fn apply_restored(&mut self, folders: Vec<RestoredFolder>) -> Vec<NodeId> {
        let mut expanded = Vec::new();
        for folder in folders {
            let Some(id) = self
                .find(&folder.path)
                .filter(|&id| self.node(id).is_some_and(Node::is_folder))
            else {
                continue;
            };
            self.set_children(id, folder.entries);
            if folder.expanded && id != ROOT {
                expanded.push(id);
            }
        }
        expanded
    }

    /// The paths below the root of the loaded folders for which
    /// `is_expanded` is true, by depth and then in tree order, at most
    /// `max` (#88). Expanded folders inside a collapsed folder count too:
    /// they show again when it expands.
    pub fn expanded_paths(&self, is_expanded: impl Fn(NodeId) -> bool, max: usize) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let mut queue = std::collections::VecDeque::from([(ROOT, PathBuf::new())]);
        while let Some((id, path)) = queue.pop_front() {
            let Some(children) = self.node(id).and_then(|n| n.children.as_ref()) else {
                continue;
            };
            for &child in children {
                let Some(node) = self.node(child).filter(|n| n.is_folder()) else {
                    continue;
                };
                if is_expanded(child) {
                    if paths.len() == max {
                        return paths;
                    }
                    let child_path = path.join(&node.name);
                    paths.push(child_path.clone());
                    queue.push_back((child, child_path));
                } else if node.children.is_some() {
                    queue.push_back((child, path.join(&node.name)));
                }
            }
        }
        paths
    }

    /// The node at `path` (relative to the root), or else its nearest
    /// parent in the loaded tree. `None` if no part of the path is there.
    pub fn nearest(&self, path: &Path) -> Option<NodeId> {
        let mut id = ROOT;
        for component in path.components() {
            let Component::Normal(name) = component else {
                break;
            };
            match self.child_named(id, name) {
                Some(child) => id = child,
                None => break,
            }
        }
        (id != ROOT).then_some(id)
    }

    /// The visible rows: the children of the root, and the children of each
    /// loaded folder for which `is_expanded` is true, in tree order.
    pub fn visible_rows(&self, is_expanded: impl Fn(NodeId) -> bool) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut stack: Vec<Row> = Vec::new();
        let push_children = |stack: &mut Vec<Row>, id: NodeId, depth: usize| {
            if let Some(children) = self.node(id).and_then(|n| n.children.as_ref()) {
                stack.extend(children.iter().rev().map(|&id| Row { id, depth }));
            }
        };
        push_children(&mut stack, ROOT, 0);
        while let Some(row) = stack.pop() {
            rows.push(row);
            if is_expanded(row.id) {
                push_children(&mut stack, row.id, row.depth + 1);
            }
        }
        rows
    }

    /// A file or folder was created at `path`. If its parent folder is
    /// loaded, add a node (or return the node that is there already).
    /// Returns `None` if the parent is not loaded, or the path is hidden or
    /// not in the workspace.
    pub fn add_path(&mut self, path: &Path, kind: NodeKind) -> Option<NodeId> {
        let name = path.file_name()?;
        if is_never_shown(name) {
            return None;
        }
        let parent = self.find(path.parent()?)?;
        let parent_node = self.node(parent)?;
        if !parent_node.is_folder() || parent_node.children.is_none() {
            return None;
        }
        if let Some(existing) = self.child_named(parent, name) {
            if self.node(existing).is_some_and(|n| n.kind == kind) {
                return Some(existing);
            }
            self.detach(existing);
            self.free(existing);
        }
        let id = self.push_node(name.to_os_string(), kind, parent);
        self.insert_child(parent, id);
        Some(id)
    }

    /// The file or folder at `path` was removed. Remove its node and all
    /// nodes below it. Returns false if it was not in the loaded tree.
    pub fn remove_path(&mut self, path: &Path) -> bool {
        match self.find(path) {
            Some(id) if id != ROOT => {
                self.detach(id);
                self.free(id);
                true
            }
            _ => false,
        }
    }

    /// The file or folder at `from` was renamed or moved to `to`. The node
    /// keeps its id and its loaded children. If the new parent is not loaded
    /// (or `to` is hidden or outside the workspace), the node is removed.
    ///
    /// Returns the id at `to`, or `None` if `from` is not in the loaded
    /// tree; then call [`Self::add_path`] for `to`.
    pub fn rename_path(&mut self, from: &Path, to: &Path) -> Option<NodeId> {
        let id = self.find(from).filter(|&id| id != ROOT)?;
        if to == from {
            return Some(id);
        }
        if to.starts_with(from) {
            // A folder cannot move into itself.
            return None;
        }
        let target = to.file_name().zip(to.parent()).and_then(|(name, parent)| {
            let parent = self.find(parent)?;
            let loaded = self
                .node(parent)
                .is_some_and(|n| n.is_folder() && n.children.is_some());
            (loaded && !is_never_shown(name)).then(|| (parent, name.to_os_string()))
        });
        self.detach(id);
        let Some((parent, name)) = target else {
            self.free(id);
            return None;
        };
        if let Some(existing) = self.child_named(parent, &name) {
            // The rename replaced an item.
            self.detach(existing);
            self.free(existing);
        }
        let node = self.node_mut(id)?;
        node.name = name;
        node.parent = Some(parent);
        self.insert_child(parent, id);
        Some(id)
    }

    /// The full paths of all loaded folders, the root included. The watcher
    /// uses them to drop the events that the tree does not show (#54).
    pub fn loaded_folders(&self) -> HashSet<PathBuf> {
        let mut folders = HashSet::new();
        let mut stack = vec![(ROOT, self.root_path.clone())];
        while let Some((id, path)) = stack.pop() {
            let Some(children) = self.node(id).and_then(|n| n.children.as_ref()) else {
                continue;
            };
            for &child in children {
                if let Some(node) = self.node(child).filter(|n| n.is_folder()) {
                    stack.push((child, path.join(&node.name)));
                }
            }
            folders.insert(path);
        }
        folders
    }

    /// The loaded folders at `path` and below it, parents first. A rescan
    /// (W-7) reads them again.
    pub fn loaded_folders_at(&self, path: &Path) -> Vec<NodeId> {
        let Some(start) = self.find(path) else {
            return Vec::new();
        };
        let mut folders = Vec::new();
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(id) = queue.pop_front() {
            let Some(children) = self.node(id).and_then(|n| n.children.as_ref()) else {
                continue;
            };
            folders.push(id);
            queue.extend(
                children
                    .iter()
                    .copied()
                    .filter(|&child| self.node(child).is_some_and(Node::is_folder)),
            );
        }
        folders
    }

    /// Apply one change from the watcher (W-7). Returns the loaded folders
    /// to read again (for [`TreeChange::Rescan`]), parents first.
    pub fn apply_change(&mut self, change: &TreeChange) -> Vec<NodeId> {
        match change {
            TreeChange::Exists { path, kind } => {
                self.add_path(path, *kind);
            }
            TreeChange::Gone(path) => {
                self.remove_path(path);
            }
            TreeChange::Renamed { from, to, kind } => {
                // An item at `to` that the tree shows keeps its node (and
                // the selection): for example a file that an app saved with
                // a temp file and a rename.
                let to_shown = self
                    .find(to)
                    .is_some_and(|id| self.node(id).is_some_and(|n| n.kind == *kind));
                if to_shown {
                    self.remove_path(from);
                } else if self.rename_path(from, to).is_none() {
                    self.add_path(to, *kind);
                }
            }
            TreeChange::Rescan(path) => return self.loaded_folders_at(path),
        }
        Vec::new()
    }

    fn push_node(&mut self, name: OsString, kind: NodeKind, parent: NodeId) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(Some(Node {
            name,
            kind,
            parent: Some(parent),
            children: None,
        }));
        id
    }

    /// Insert `id` in the children of `parent`, at its place in tree order.
    fn insert_child(&mut self, parent: NodeId, id: NodeId) {
        let Some(children) = self.node(parent).and_then(|n| n.children.as_ref()) else {
            return;
        };
        let at = children
            .binary_search_by(|&other| self.cmp_nodes(other, id))
            .unwrap_or_else(|at| at);
        if let Some(children) = self.node_mut(parent).and_then(|n| n.children.as_mut()) {
            children.insert(at, id);
        }
    }

    /// Take `id` out of the children of its parent.
    fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.node(id).and_then(|n| n.parent) else {
            return;
        };
        if let Some(children) = self.node_mut(parent).and_then(|n| n.children.as_mut()) {
            children.retain(|&child| child != id);
        }
    }

    /// Remove `id` and all nodes below it. Call [`Self::detach`] first.
    fn free(&mut self, id: NodeId) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if let Some(node) = self.nodes.get_mut(id.0).and_then(Option::take) {
                stack.extend(node.children.into_iter().flatten());
            }
        }
    }

    fn cmp_nodes(&self, a: NodeId, b: NodeId) -> Ordering {
        match (self.node(a), self.node(b)) {
            (Some(a), Some(b)) => compare_entries((a.kind, &a.name), (b.kind, &b.name)),
            _ => a.cmp(&b),
        }
    }
}
