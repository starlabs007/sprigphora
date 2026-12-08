//! `FileTree` on a real folder (issue #24): lazy load, sort order, `.git`
//! hidden, update API, filter walk, and no writes to disk (F-11).

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use sprig_workspace::{
    FileTree, IgnoredFiles, MAX_RESTORED_FOLDERS, NodeId, NodeKind, TreeSession, Workspace,
    filter_files, find_repo_roots, read_folder, read_restored_folders, walk_files,
};
use tempfile::TempDir;

/// A workspace folder:
///
/// ```text
/// .git/HEAD, .git/objects/x
/// .DS_Store, ._a2.md   (never shown, #55)
/// .hidden.md
/// a10.md, a2.md, B.md, notes.md
/// docs/guide.md, docs/sub/deep.md
/// Zeta/          (empty folder)
/// ```
fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in [".git/objects", "docs/sub", "Zeta"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for file in [
        ".git/HEAD",
        ".git/objects/x",
        ".DS_Store",
        "._a2.md",
        ".hidden.md",
        "a10.md",
        "a2.md",
        "B.md",
        "notes.md",
        "docs/guide.md",
        "docs/sub/deep.md",
    ] {
        fs::write(root.join(file), file).unwrap();
    }
    dir
}

fn open(dir: &TempDir) -> Workspace {
    Workspace::open(dir.path()).unwrap()
}

fn names(tree: &FileTree, ids: &[NodeId]) -> Vec<String> {
    ids.iter()
        .map(|&id| tree.node(id).unwrap().name_lossy().into_owned())
        .collect()
}

fn children(tree: &FileTree, id: NodeId) -> Vec<String> {
    names(tree, tree.node(id).unwrap().children().unwrap())
}

/// Visible rows as "  name" (two spaces for each level).
fn rows(tree: &FileTree, expanded: &HashSet<NodeId>) -> Vec<String> {
    tree.visible_rows(|id| expanded.contains(&id))
        .iter()
        .map(|row| {
            let name = tree.node(row.id).unwrap().name_lossy();
            format!("{}{name}", "  ".repeat(row.depth))
        })
        .collect()
}

/// Bytes and modification time of every file below `root`.
fn disk_state(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let mtime = fs::metadata(&path).unwrap().modified().unwrap();
                out.push((path.clone(), fs::read(&path).unwrap(), mtime));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn open_makes_root_canonical() {
    let dir = fixture();
    let ws = Workspace::open(&dir.path().join("docs/..")).unwrap();
    assert_eq!(ws.root(), fs::canonicalize(dir.path()).unwrap());
    assert_eq!(ws.tree().root_path(), ws.root());
    assert!(Workspace::open(&dir.path().join("notes.md")).is_err());
    assert!(Workspace::open(&dir.path().join("missing")).is_err());
}

#[test]
fn folders_load_only_when_asked() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    let root = tree.root();
    assert!(tree.node(root).unwrap().children().is_none());
    assert_eq!(tree.len(), 1);

    tree.load_blocking(root).unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    assert!(tree.node(docs).unwrap().children().is_none(), "lazy load");
    assert!(tree.find(Path::new("docs/guide.md")).is_none());

    tree.load_blocking(docs).unwrap();
    assert_eq!(children(tree, docs), ["sub", "guide.md"]);
    let sub = tree.find(Path::new("docs/sub")).unwrap();
    assert!(tree.node(sub).unwrap().children().is_none());

    // An empty folder loads as an empty list, and is still a folder.
    let zeta = tree.find(Path::new("Zeta")).unwrap();
    tree.load_blocking(zeta).unwrap();
    assert_eq!(tree.node(zeta).unwrap().children(), Some(&[][..]));
    assert_eq!(tree.node(zeta).unwrap().kind(), NodeKind::Folder);
}

#[test]
fn sort_is_folders_first_then_finder_order() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    assert_eq!(
        children(tree, tree.root()),
        [
            "docs",
            "Zeta",
            ".hidden.md",
            "a2.md",
            "a10.md",
            "B.md",
            "notes.md"
        ]
    );
}

#[test]
fn git_folder_is_hidden() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    assert!(tree.find(Path::new(".git")).is_none());
    // macOS items are never shown either (#55).
    assert!(tree.find(Path::new(".DS_Store")).is_none());
    assert!(tree.find(Path::new("._a2.md")).is_none());
    assert!(tree.find(Path::new(".hidden.md")).is_some());
    assert!(
        !read_folder(dir.path())
            .unwrap()
            .iter()
            .any(|e| e.name == ".git")
    );
    // Also a `.git` file (git worktree or submodule).
    fs::write(dir.path().join("docs/.git"), "gitdir: x").unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    tree.load_blocking(docs).unwrap();
    assert_eq!(children(tree, docs), ["sub", "guide.md"]);
    // The update API ignores it too.
    assert!(
        tree.add_path(&dir.path().join("docs/.git"), NodeKind::Folder)
            .is_none()
    );
}

#[test]
fn visible_rows_follow_expansion() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    let mut expanded = HashSet::from([docs]);
    // Expanded but not loaded: no children yet.
    assert_eq!(rows(tree, &expanded)[..2], ["docs", "Zeta"]);

    tree.load_blocking(docs).unwrap();
    let sub = tree.find(Path::new("docs/sub")).unwrap();
    tree.load_blocking(sub).unwrap();
    expanded.insert(sub);
    assert_eq!(
        rows(tree, &expanded)[..5],
        ["docs", "  sub", "    deep.md", "  guide.md", "Zeta"]
    );
    expanded.remove(&docs);
    assert_eq!(rows(tree, &expanded)[..2], ["docs", "Zeta"]);
}

#[test]
fn reload_keeps_ids_and_loaded_children() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    let root = tree.root();
    tree.load_blocking(root).unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    let notes = tree.find(Path::new("notes.md")).unwrap();
    tree.load_blocking(docs).unwrap();

    fs::remove_file(dir.path().join("a2.md")).unwrap();
    fs::write(dir.path().join("a3.md"), "").unwrap();
    tree.load_blocking(root).unwrap();

    assert_eq!(tree.find(Path::new("docs")), Some(docs));
    assert_eq!(tree.find(Path::new("notes.md")), Some(notes));
    assert!(tree.node(docs).unwrap().children().is_some());
    assert!(tree.find(Path::new("a2.md")).is_none());
    assert!(tree.find(Path::new("a3.md")).is_some());
}

#[test]
fn update_api_changes_only_loaded_folders() {
    let dir = fixture();
    let root_path = fs::canonicalize(dir.path()).unwrap();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    let root = tree.root();
    tree.load_blocking(root).unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    tree.load_blocking(docs).unwrap();

    // Add in a loaded folder: inserted at its place in tree order.
    let new = tree
        .add_path(&root_path.join("a5.md"), NodeKind::File)
        .unwrap();
    assert_eq!(children(tree, root)[2..5], [".hidden.md", "a2.md", "a5.md"]);
    assert_eq!(tree.path(new).unwrap(), root_path.join("a5.md"));
    // Adding again gives the same node.
    assert_eq!(
        tree.add_path(&root_path.join("a5.md"), NodeKind::File),
        Some(new)
    );
    // Add in a folder that is not loaded: nothing changes.
    let count = tree.len();
    assert!(
        tree.add_path(&root_path.join("docs/sub/x.md"), NodeKind::File)
            .is_none()
    );
    // Add outside the workspace: nothing changes.
    assert!(
        tree.add_path(Path::new("/elsewhere/x.md"), NodeKind::File)
            .is_none()
    );
    assert_eq!(tree.len(), count);

    // Rename keeps the id and the loaded children, and sorts again.
    let renamed = tree
        .rename_path(&root_path.join("docs"), &root_path.join("Articles"))
        .unwrap();
    assert_eq!(renamed, docs);
    assert_eq!(children(tree, root)[..2], ["Articles", "Zeta"]);
    assert_eq!(children(tree, docs), ["sub", "guide.md"]);
    assert!(tree.find(&root_path.join("Articles/guide.md")).is_some());

    // Move into a folder that is not loaded: the node goes away.
    let zeta_sub = tree.find(Path::new("Articles/sub")).unwrap();
    assert!(
        tree.rename_path(
            &root_path.join("a5.md"),
            &root_path.join("Articles/sub/a5.md")
        )
        .is_none()
    );
    assert!(tree.node(new).is_none());
    assert!(tree.node(zeta_sub).unwrap().children().is_none());

    // Rename onto an existing name replaces that node.
    let b = tree.find(Path::new("B.md")).unwrap();
    let notes = tree.find(Path::new("notes.md")).unwrap();
    assert_eq!(
        tree.rename_path(&root_path.join("B.md"), &root_path.join("notes.md")),
        Some(b)
    );
    assert!(tree.node(notes).is_none());
    assert_eq!(tree.find(Path::new("notes.md")), Some(b));

    // A folder cannot move into itself.
    assert!(
        tree.rename_path(
            &root_path.join("Articles"),
            &root_path.join("Articles/sub/x")
        )
        .is_none()
    );
    assert_eq!(tree.find(Path::new("Articles")), Some(docs));

    // Remove takes the subtree away; the root cannot be removed.
    let guide = tree.find(Path::new("Articles/guide.md")).unwrap();
    assert!(tree.remove_path(&root_path.join("Articles")));
    assert!(tree.node(docs).is_none() && tree.node(guide).is_none());
    assert!(!tree.remove_path(&root_path.join("Articles")));
    assert!(!tree.remove_path(&root_path));
    assert_eq!(children(tree, root)[0], "Zeta");
}

#[test]
fn walk_lists_all_files_except_never_shown() {
    let dir = fixture();
    let mut files = walk_files(
        &fs::canonicalize(dir.path()).unwrap(),
        IgnoredFiles::Include,
    );
    files.sort();
    let files: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        files,
        [
            ".hidden.md",
            "B.md",
            "a10.md",
            "a2.md",
            "docs/guide.md",
            "docs/sub/deep.md",
            "notes.md",
        ]
    );
}

#[cfg(unix)]
#[test]
fn walk_skips_links_to_folders() {
    use std::os::unix::fs::symlink;

    let dir = fixture();
    let root = dir.path();
    symlink(root.join("docs"), root.join("folder-link")).unwrap();
    symlink(root.join("notes.md"), root.join("file-link")).unwrap();
    symlink(root.join("gone"), root.join("broken-link")).unwrap();
    let mut links = filter_files(&walk_files(root, IgnoredFiles::Include), "link");
    links.sort();
    assert_eq!(links, ["broken-link", "file-link"].map(PathBuf::from));
}

#[test]
fn filter_matches_file_names_without_case() {
    let dir = fixture();
    let files = walk_files(dir.path(), IgnoredFiles::Include);
    let found = |q: &str| filter_files(&files, q);
    assert_eq!(found("DEEP"), [PathBuf::from("docs/sub/deep.md")]);
    assert_eq!(found(" a1 "), [PathBuf::from("a10.md")]);
    // Results are in Finder order.
    assert_eq!(found("A"), ["a2.md", "a10.md"].map(PathBuf::from));
    assert_eq!(
        found(".md")[..3],
        [".hidden.md", "a2.md", "a10.md"].map(PathBuf::from)
    );
    // Names only, not folder names.
    assert!(found("docs").is_empty());
    assert!(found("").is_empty());
}

/// The expanded folders of `tree` (by `expanded`), as a restore of them
/// into a new tree of the same folder gives them back.
fn restore_into_new_tree(root: &Path, saved: &[PathBuf]) -> (FileTree, HashSet<NodeId>) {
    let mut tree = FileTree::new(root.canonicalize().unwrap());
    let folders = read_restored_folders(tree.root_path(), saved);
    let expanded = tree.apply_restored(folders).into_iter().collect();
    (tree, expanded)
}

#[test]
fn the_expanded_folders_round_trip() {
    let dir = fixture();
    fs::create_dir_all(dir.path().join("Zeta/inner")).unwrap();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    let mut expanded = HashSet::new();
    for path in ["docs", "docs/sub", "Zeta", "Zeta/inner"] {
        let id = tree.find(Path::new(path)).unwrap();
        tree.load_blocking(id).unwrap();
        expanded.insert(id);
    }
    // Docs collapsed: its expanded `sub` is kept, for the next expand.
    expanded.remove(&tree.find(Path::new("docs")).unwrap());
    let saved = tree.expanded_paths(|id| expanded.contains(&id), MAX_RESTORED_FOLDERS);
    assert_eq!(
        saved,
        ["Zeta", "docs/sub", "Zeta/inner"].map(PathBuf::from),
        "by depth, then tree order"
    );
    let before = rows(tree, &expanded);

    let (restored, restored_expanded) = restore_into_new_tree(dir.path(), &saved);
    assert_eq!(rows(&restored, &restored_expanded), before);
    // `docs` is loaded (the parent of `sub`), but not expanded.
    let docs = restored.find(Path::new("docs")).unwrap();
    assert!(!restored_expanded.contains(&docs));
    assert!(restored.node(docs).unwrap().children().is_some());

    // The limit: the first folders only.
    assert_eq!(
        tree.expanded_paths(|id| expanded.contains(&id), 1),
        [PathBuf::from("Zeta")]
    );
}

#[test]
fn a_restore_skips_folders_that_are_gone_or_became_files() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("was_folder")).unwrap();
    let saved: Vec<PathBuf> = [
        "docs",
        "gone",
        "gone/below",
        "was_folder",
        "notes.md",
        ".git",
        ".git/objects",
        "docs/sub",
    ]
    .map(PathBuf::from)
    .to_vec();
    fs::remove_dir(root.join("was_folder")).unwrap();
    fs::write(root.join("was_folder"), "now a file").unwrap();

    let (tree, expanded) = restore_into_new_tree(root, &saved);
    let mut paths: Vec<PathBuf> = expanded
        .iter()
        .map(|&id| tree.relative_path(id).unwrap())
        .collect();
    paths.sort();
    assert_eq!(paths, ["docs", "docs/sub"].map(PathBuf::from));
    assert_eq!(
        tree.find(Path::new("was_folder"))
            .map(|id| tree.node(id).unwrap().kind()),
        Some(NodeKind::File)
    );
    assert_eq!(tree.find(Path::new(".git")), None);
}

#[test]
fn a_restore_skips_a_folder_that_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = fixture();
    let locked = dir.path().join("docs/sub");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let saved = ["docs", "docs/sub"].map(PathBuf::from);
    let (tree, expanded) = restore_into_new_tree(dir.path(), &saved);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let sub = tree.find(Path::new("docs/sub")).unwrap();
    assert!(!expanded.contains(&sub), "stays collapsed");
    assert!(tree.node(sub).unwrap().children().is_none(), "not loaded");
    assert_eq!(expanded.len(), 1);
}

#[test]
fn a_bad_tree_entry_is_skipped_and_the_rest_restores() {
    let dir = fixture();
    let session = TreeSession {
        expanded: ["../outside", "/abs", "docs"].map(PathBuf::from).to_vec(),
        ..TreeSession::default()
    }
    .checked();
    let (tree, expanded) = restore_into_new_tree(dir.path(), &session.expanded);
    assert_eq!(expanded.len(), 1);
    assert_eq!(
        tree.relative_path(*expanded.iter().next().unwrap()),
        Some(PathBuf::from("docs"))
    );
}

#[test]
fn nearest_gives_the_node_or_its_nearest_parent() {
    let dir = fixture();
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    let docs = tree.find(Path::new("docs")).unwrap();
    tree.load_blocking(docs).unwrap();
    assert_eq!(
        tree.nearest(Path::new("docs/guide.md")),
        tree.find(Path::new("docs/guide.md"))
    );
    assert_eq!(tree.nearest(Path::new("docs/gone/x.md")), Some(docs));
    assert_eq!(tree.nearest(Path::new("gone/x.md")), None);
}

#[test]
fn tree_never_writes_to_disk() {
    let dir = fixture();
    let before = disk_state(dir.path());
    let mut ws = open(&dir);
    let tree = ws.tree_mut();
    tree.load_blocking(tree.root()).unwrap();
    for folder in ["docs", "docs/sub", "Zeta"] {
        let id = tree.find(Path::new(folder)).unwrap();
        tree.load_blocking(id).unwrap();
    }
    let root = tree.root_path().to_path_buf();
    tree.add_path(&root.join("new.md"), NodeKind::File);
    tree.rename_path(&root.join("notes.md"), &root.join("n.md"));
    tree.remove_path(&root.join("docs"));
    walk_files(&root, IgnoredFiles::Include);
    assert_eq!(disk_state(dir.path()), before);
    assert!(!root.join("new.md").exists());
}

#[test]
fn find_repo_roots_finds_nested_repositories_and_submodules() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for folder in [
        ".git",
        "nested/.git",
        "nested/inner/.git",
        "ignored/repo/.git",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    // A submodule has a `.git` file that points to the git folder.
    fs::create_dir_all(root.join("docs/sub")).unwrap();
    fs::write(
        root.join("docs/sub/.git"),
        "gitdir: ../../.git/modules/sub\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
    fs::create_dir_all(root.join("plain")).unwrap();
    assert_eq!(
        find_repo_roots(&root),
        [
            root.join("docs/sub"),
            root.join("nested"),
            root.join("nested/inner"),
        ]
    );
}
