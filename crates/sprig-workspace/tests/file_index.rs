//! The file index of Quick Open (#55, TDD §8.1): visibility classes,
//! `.gitignore`, and updates from watch batches.

use std::{
    fs,
    path::{Path, PathBuf},
};

use sprig_workspace::{FileIndex, FsEvent};
use tempfile::TempDir;

/// A git workspace:
///
/// ```text
/// .git/HEAD, .git/info/exclude   (excludes `local.md`)
/// .gitignore                     (ignores `target/` and `*.log`)
/// .DS_Store, docs/._guide.md     (never shown)
/// .github/ci.yml                 (dot folder: shown)
/// README.md, local.md, build.log
/// docs/guide.md, docs/.gitignore (ignores `draft.md`), docs/draft.md
/// target/out.md
/// ```
fn fixture() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    for folder in [".git/info", ".github", "docs", "target"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for (file, text) in [
        (".git/HEAD", "ref: refs/heads/main\n"),
        (".git/info/exclude", "local.md\n"),
        (".gitignore", "target/\n*.log\n"),
        (".DS_Store", ""),
        ("docs/._guide.md", ""),
        (".github/ci.yml", ""),
        ("README.md", ""),
        ("local.md", ""),
        ("build.log", ""),
        ("docs/guide.md", ""),
        ("docs/.gitignore", "draft.md\n"),
        ("docs/draft.md", ""),
        ("target/out.md", ""),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    (dir, root)
}

fn files(index: &FileIndex) -> Vec<String> {
    index
        .files()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

const START: [&str; 5] = [
    ".github/ci.yml",
    ".gitignore",
    "README.md",
    "docs/.gitignore",
    "docs/guide.md",
];

#[test]
fn index_leaves_out_never_shown_and_ignored_files() {
    let (_dir, root) = fixture();
    assert_eq!(files(&FileIndex::build(&root)), START);
}

#[test]
fn gitignore_counts_only_in_a_git_repository() {
    let (_dir, root) = fixture();
    fs::remove_dir_all(root.join(".git")).unwrap();
    let all = files(&FileIndex::build(&root));
    assert!(all.contains(&"target/out.md".to_owned()));
    assert!(all.contains(&"local.md".to_owned()));
    assert!(!all.contains(&".DS_Store".to_owned()));
}

#[test]
fn batches_add_and_remove_files() {
    let (_dir, root) = fixture();
    let index = FileIndex::build(&root);
    fs::create_dir(root.join("new")).unwrap();
    fs::write(root.join("new/a.md"), "").unwrap();
    fs::write(root.join("target/b.md"), "").unwrap();
    fs::write(root.join("new/.DS_Store"), "").unwrap();
    fs::remove_file(root.join("README.md")).unwrap();
    let batch = [
        FsEvent::Created(root.join("new")),
        FsEvent::Created(root.join("new/a.md")),
        FsEvent::Created(root.join("target/b.md")),
        FsEvent::Created(root.join("new/.DS_Store")),
        FsEvent::Removed(root.join("README.md")),
    ];
    let index = index.updated(&batch, &root).unwrap();
    assert_eq!(
        files(&index),
        [
            ".github/ci.yml",
            ".gitignore",
            "docs/.gitignore",
            "docs/guide.md",
            "new/a.md",
        ]
    );
    // A folder renamed: its files move.
    fs::rename(root.join("new"), root.join("moved")).unwrap();
    let batch = [FsEvent::Renamed {
        from: root.join("new"),
        to: root.join("moved"),
    }];
    let index = index.updated(&batch, &root).unwrap();
    assert!(files(&index).contains(&"moved/a.md".to_owned()));
    assert!(!files(&index).contains(&"new/a.md".to_owned()));
}

#[test]
fn batches_that_change_nothing_give_no_index() {
    let (_dir, root) = fixture();
    let index = FileIndex::build(&root);
    fs::write(root.join("README.md"), "changed").unwrap();
    let batch = [
        FsEvent::Modified(root.join("README.md")),
        FsEvent::Modified(root.join(".git/index")),
        FsEvent::Created(root.join(".DS_Store")),
        FsEvent::Created(PathBuf::from("/elsewhere/x.md")),
    ];
    assert!(index.updated(&batch, &root).is_none());
}

#[test]
fn ignore_file_changes_walk_their_folder_again() {
    let (_dir, root) = fixture();
    let index = FileIndex::build(&root);
    fs::write(root.join("docs/.gitignore"), "guide.md\n").unwrap();
    let batch = [FsEvent::Modified(root.join("docs/.gitignore"))];
    let index = index.updated(&batch, &root).unwrap();
    assert_eq!(
        files(&index),
        [
            ".github/ci.yml",
            ".gitignore",
            "README.md",
            "docs/.gitignore",
            "docs/draft.md",
        ]
    );
    // The exclude file of the repository changes the whole index.
    fs::write(root.join(".git/info/exclude"), "").unwrap();
    let batch = [FsEvent::Modified(root.join(".git/info/exclude"))];
    let index = index.updated(&batch, &root).unwrap();
    assert!(files(&index).contains(&"local.md".to_owned()));
}

#[test]
fn an_ignored_folder_stays_out_after_a_batch() {
    let (_dir, root) = fixture();
    let index = FileIndex::build(&root);
    fs::create_dir(root.join("target/deep")).unwrap();
    fs::write(root.join("target/deep/x.md"), "").unwrap();
    let batch = [FsEvent::Rescan(root.join("target"))];
    assert!(index.updated(&batch, &root).is_none());
    // Same for a file in a folder below: the rules of the folders above
    // it count.
    let batch = [FsEvent::Created(root.join("target/deep/x.md"))];
    assert!(index.updated(&batch, &root).is_none());
    assert!(Path::new(&root.join("target/deep/x.md")).exists());
}
