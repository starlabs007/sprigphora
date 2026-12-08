//! `CliGitBackend` against temp repositories made by the real `git` (TDD
//! §13.4, issue #121).

mod common;

use std::path::{Path, PathBuf};

use common::{Sandbox, backend};
use sprig_git::{
    AheadBehind, BlobRev, Change, Conflict, EntryKind, GitBackend, GitError, Head, RepoId,
    StatusEntry, SubmoduleState, Upstream,
};

/// No size limit for blob reads.
const NO_LIMIT: u64 = u64::MAX;

fn ordinary(path: &str, index: Change, worktree: Change) -> StatusEntry {
    StatusEntry {
        path: path.into(),
        kind: EntryKind::Ordinary {
            index,
            worktree,
            submodule: None,
        },
    }
}

fn untracked(path: &str) -> StatusEntry {
    StatusEntry {
        path: path.into(),
        kind: EntryKind::Untracked,
    }
}

#[test]
fn discover_gives_the_root_and_the_git_folder() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("docs/a.md", "a").commit_all("one");
    let git = backend();

    for path in ["w", "w/docs", "w/docs/a.md", "w/docs/not-yet.md"] {
        let info = git.discover(&sandbox.path(path)).unwrap().expect(path);
        assert_eq!(info.id.root(), repo.root, "{path}");
        assert_eq!(info.git_dir, repo.root.join(".git"), "{path}");
    }
    std::fs::create_dir(sandbox.path("plain")).unwrap();
    assert_eq!(git.discover(&sandbox.path("plain")).unwrap(), None);
    assert_eq!(git.discover(&sandbox.path("w/.git")).unwrap(), None);
    assert_eq!(git.discover(&sandbox.path("w/.git/objects")).unwrap(), None);
    assert!(matches!(
        git.discover(Path::new("docs/a.md")),
        Err(GitError::Path { .. })
    ));
}

#[test]
fn discover_results_are_cached_until_cleared() {
    let sandbox = Sandbox::new();
    std::fs::create_dir(sandbox.path("w")).unwrap();
    let git = backend();
    assert_eq!(git.discover(&sandbox.path("w")).unwrap(), None);

    sandbox.init("w");
    assert_eq!(git.discover(&sandbox.path("w")).unwrap(), None, "cached");
    git.clear_discovered();
    assert!(git.discover(&sandbox.path("w")).unwrap().is_some());
}

#[test]
fn a_bare_repository_has_no_work_tree() {
    let sandbox = Sandbox::new();
    let bare = sandbox.init_bare("origin.git");
    assert_eq!(backend().discover(&bare).unwrap(), None);
}

#[test]
fn nested_repo_and_submodule_are_repositories_of_their_own() {
    let sandbox = Sandbox::new();
    let lib = sandbox.init("lib");
    lib.write("lib.md", "lib").commit_all("lib");
    let outer = sandbox.init("w");
    outer.write("a.md", "a").commit_all("one");
    outer.git(
        ["submodule", "add", "-q"]
            .iter()
            .map(Path::new)
            .chain([lib.root.as_path(), Path::new("sub")]),
    );
    outer.commit_all("add sub");
    let inner = sandbox.init("w/inner");
    inner.write("x.md", "x").commit_all("inner");
    let git = backend();

    let found = |path: &str| git.discover(&sandbox.path(path)).unwrap().unwrap();
    assert_eq!(found("w/a.md").id, outer.id());
    let inner_info = found("w/inner/x.md");
    assert_eq!(inner_info.id, inner.id());
    assert_eq!(inner_info.git_dir, inner.root.join(".git"));
    let sub = found("w/sub/lib.md");
    assert_eq!(sub.id.root(), outer.root.join("sub"));
    assert_eq!(sub.git_dir, outer.root.join(".git/modules/sub"));

    // Changes in the submodule show in the outer status as one entry.
    std::fs::write(outer.root.join("sub/lib.md"), "changed").unwrap();
    std::fs::write(outer.root.join("sub/new.md"), "new").unwrap();
    let status = git.status(&outer.id()).unwrap();
    assert_eq!(
        status.entries,
        [
            StatusEntry {
                path: "sub".into(),
                kind: EntryKind::Ordinary {
                    index: Change::Unmodified,
                    worktree: Change::Modified,
                    submodule: Some(SubmoduleState {
                        commit_changed: false,
                        tracked_changes: true,
                        untracked_changes: true,
                    }),
                },
            },
            untracked("inner/"),
        ]
    );
    // The submodule's own status has the files.
    let sub_status = git.status(&sub.id).unwrap();
    assert_eq!(
        sub_status.entries,
        [
            ordinary("lib.md", Change::Unmodified, Change::Modified),
            untracked("new.md")
        ]
    );
}

#[test]
fn status_of_staged_unstaged_renamed_and_untracked_files() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("both.md", "1")
        .write("deleted.md", "d")
        .write("rm-staged.md", "r")
        .write("old name.md", "same content for the rename\n")
        .write("staged.md", "s")
        .write("type.md", "t")
        .write("unstaged.md", "u")
        .write("ünï/cødé 文件.md", "ü")
        .commit_all("one");

    repo.write("both.md", "2").git(["add", "both.md"]);
    repo.write("both.md", "3");
    repo.remove("deleted.md");
    repo.git(["rm", "-q", "rm-staged.md"]);
    repo.git(["mv", "old name.md", "new name.md"]);
    repo.write("staged.md", "s2").git(["add", "staged.md"]);
    repo.remove("type.md");
    std::os::unix::fs::symlink("staged.md", repo.root.join("type.md")).unwrap();
    repo.write("unstaged.md", "u2");
    repo.write("ünï/cødé 文件.md", "ü2");
    repo.write("added.md", "a").git(["add", "added.md"]);
    repo.write("new/deep/file.md", "n");
    repo.write("top.md", "t");

    let status = backend().status(&repo.id()).unwrap();
    assert_eq!(status.branch.head, Head::Branch("main".into()));
    assert_eq!(status.branch.upstream, None);
    assert_eq!(
        status.branch.oid.as_deref().map(str::len),
        Some(40),
        "full commit id"
    );
    // Tracked entries in path order, then untracked ones.
    assert_eq!(
        status.entries,
        [
            ordinary("added.md", Change::Added, Change::Unmodified),
            ordinary("both.md", Change::Modified, Change::Modified),
            ordinary("deleted.md", Change::Unmodified, Change::Deleted),
            StatusEntry {
                path: "new name.md".into(),
                kind: EntryKind::Renamed {
                    index: Change::Renamed,
                    worktree: Change::Unmodified,
                    from: "old name.md".into(),
                    score: 100,
                    submodule: None,
                },
            },
            ordinary("rm-staged.md", Change::Deleted, Change::Unmodified),
            ordinary("staged.md", Change::Modified, Change::Unmodified),
            ordinary("type.md", Change::Unmodified, Change::TypeChanged),
            ordinary("unstaged.md", Change::Unmodified, Change::Modified),
            ordinary("ünï/cødé 文件.md", Change::Unmodified, Change::Modified),
            untracked("new/deep/file.md"),
            untracked("top.md"),
        ]
    );
}

/// git 2.18 and later show a rename in the work tree for a file added with
/// `git add -N` (intent to add).
#[test]
fn status_of_a_work_tree_rename() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("old.md", "same content for the rename\n")
        .commit_all("one");
    std::fs::rename(repo.root.join("old.md"), repo.root.join("new.md")).unwrap();
    repo.git(["add", "-N", "new.md"]);
    let status = backend().status(&repo.id()).unwrap();
    assert_eq!(
        status.entries,
        [StatusEntry {
            path: "new.md".into(),
            kind: EntryKind::Renamed {
                index: Change::Unmodified,
                worktree: Change::Renamed,
                from: "old.md".into(),
                score: 100,
                submodule: None,
            },
        }]
    );
}

#[test]
fn status_of_merge_conflicts() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("both.md", "base\n")
        .write("theirs-deleted.md", "base\n")
        .commit_all("base");
    repo.git(["checkout", "-q", "-b", "other"]);
    repo.write("both.md", "other\n")
        .write("added.md", "other\n")
        .remove("theirs-deleted.md");
    repo.commit_all("other");
    repo.git(["checkout", "-q", "main"]);
    repo.write("both.md", "main\n")
        .write("added.md", "main\n")
        .write("theirs-deleted.md", "main\n");
    repo.commit_all("main");
    assert!(
        !repo.git_may_fail(["merge", "-q", "other"]),
        "merge must conflict"
    );

    let status = backend().status(&repo.id()).unwrap();
    let conflicts: Vec<_> = status
        .entries
        .iter()
        .map(|entry| match &entry.kind {
            EntryKind::Unmerged { conflict, .. } => (entry.path.clone(), *conflict),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        conflicts,
        [
            (PathBuf::from("added.md"), Conflict::BothAdded),
            (PathBuf::from("both.md"), Conflict::BothModified),
            (PathBuf::from("theirs-deleted.md"), Conflict::DeletedByThem),
        ]
    );
}

#[test]
fn branch_before_the_first_commit_and_detached() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("a.md", "a").git(["add", "a.md"]);
    let git = backend();

    let status = git.status(&repo.id()).unwrap();
    assert_eq!(status.branch.oid, None);
    assert_eq!(status.branch.head, Head::Branch("main".into()));
    assert_eq!(
        status.entries,
        [ordinary("a.md", Change::Added, Change::Unmodified)]
    );

    repo.commit_all("one");
    let oid = repo.git(["rev-parse", "HEAD"]).trim().to_owned();
    repo.git(["checkout", "-q", "--detach"]);
    let status = git.status(&repo.id()).unwrap();
    assert_eq!(status.branch.head, Head::Detached);
    assert_eq!(status.branch.oid, Some(oid));
    assert!(status.entries.is_empty());
}

#[test]
fn upstream_ahead_and_behind() {
    let sandbox = Sandbox::new();
    let origin = sandbox.init_bare("origin.git");
    let mine = sandbox.clone(&origin, "mine");
    mine.write("a.md", "a").commit_all("one");
    mine.git(["push", "-q", "-u", "origin", "main"]);
    let theirs = sandbox.clone(&origin, "theirs");
    theirs.write("b.md", "b").commit_all("theirs 1");
    theirs.write("c.md", "c").commit_all("theirs 2");
    theirs.git(["push", "-q"]);
    mine.write("d.md", "d").commit_all("mine");
    mine.git(["fetch", "-q"]);
    let git = backend();

    let upstream = git.status(&mine.id()).unwrap().branch.upstream;
    assert_eq!(
        upstream,
        Some(Upstream {
            name: "origin/main".into(),
            ahead_behind: Some(AheadBehind {
                ahead: 1,
                behind: 2
            }),
        })
    );

    // A branch with no upstream, then an upstream that is gone.
    mine.git(["checkout", "-q", "-b", "topic"]);
    assert_eq!(git.status(&mine.id()).unwrap().branch.upstream, None);
    mine.git(["push", "-q", "-u", "origin", "topic"]);
    mine.git(["push", "-q", "origin", "--delete", "topic"]);
    let upstream = git.status(&mine.id()).unwrap().branch.upstream;
    assert_eq!(
        upstream,
        Some(Upstream {
            name: "origin/topic".into(),
            ahead_behind: None,
        })
    );
}

#[test]
fn status_outside_a_repository_is_an_error() {
    let sandbox = Sandbox::new();
    std::fs::create_dir(sandbox.path("plain")).unwrap();
    let result = backend().status(&RepoId::new(sandbox.path("plain")));
    assert!(matches!(result, Err(GitError::Failed { .. })), "{result:?}");
}

#[test]
fn blobs_from_head_and_the_index() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    let git = backend();
    let blob = |rev, path: &str| {
        git.blob(&repo.id(), rev, Path::new(path), NO_LIMIT)
            .unwrap()
    };

    // No commit yet: HEAD has no files.
    repo.write("a.md", "head\n").git(["add", "a.md"]);
    assert_eq!(blob(BlobRev::Head, "a.md"), None);
    assert_eq!(
        blob(BlobRev::Index, "a.md").as_deref(),
        Some(&b"head\n"[..])
    );

    let binary: Vec<u8> = (0..=255).cycle().take(1 << 20).collect();
    repo.write("ünï/cødé 文件.md", "ü\n")
        .write("bin.dat", &binary)
        .write("1:odd.md", "odd\n")
        .commit_all("one");
    repo.write("a.md", "index\n").git(["add", "a.md"]);
    repo.write("a.md", "work tree\n");

    assert_eq!(blob(BlobRev::Head, "a.md").as_deref(), Some(&b"head\n"[..]));
    assert_eq!(
        blob(BlobRev::Index, "a.md").as_deref(),
        Some(&b"index\n"[..])
    );
    assert_eq!(
        blob(BlobRev::Head, "ünï/cødé 文件.md").as_deref(),
        Some("ü\n".as_bytes())
    );
    assert_eq!(
        blob(BlobRev::Index, "1:odd.md").as_deref(),
        Some(&b"odd\n"[..])
    );
    assert_eq!(blob(BlobRev::Head, "bin.dat"), Some(binary));
    // A folder, a file that is not there, an untracked file.
    assert_eq!(blob(BlobRev::Head, "ünï"), None);
    assert_eq!(blob(BlobRev::Head, "none.md"), None);
    repo.write("new.md", "new");
    assert_eq!(blob(BlobRev::Index, "new.md"), None);
    // The same process answers after a missing object.
    assert_eq!(blob(BlobRev::Head, "a.md").as_deref(), Some(&b"head\n"[..]));
}

/// `cat-file` keeps the index that it read first; `HEAD` it reads again.
#[test]
fn blobs_follow_new_commits_and_index_changes() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("a.md", "1\n").commit_all("one");
    let git = backend();
    let blob = |rev| {
        git.blob(&repo.id(), rev, Path::new("a.md"), NO_LIMIT)
            .unwrap()
    };
    assert_eq!(blob(BlobRev::Index).as_deref(), Some(&b"1\n"[..]));
    assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"1\n"[..]));

    repo.write("a.md", "2\n").git(["add", "a.md"]);
    assert_eq!(blob(BlobRev::Index).as_deref(), Some(&b"2\n"[..]));
    assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"1\n"[..]));

    repo.commit_all("two");
    assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"2\n"[..]));
    repo.git(["checkout", "-q", "-b", "other"]);
    repo.write("a.md", "3\n").commit_all("three");
    assert_eq!(blob(BlobRev::Head).as_deref(), Some(&b"3\n"[..]));
    assert_eq!(blob(BlobRev::Index).as_deref(), Some(&b"3\n"[..]));

    repo.git(["rm", "-q", "--cached", "a.md"]);
    assert_eq!(blob(BlobRev::Index), None);
}

#[test]
fn blobs_of_a_submodule_use_its_own_index() {
    let sandbox = Sandbox::new();
    let lib = sandbox.init("lib");
    lib.write("lib.md", "1\n").commit_all("lib");
    let outer = sandbox.init("w");
    outer.git(
        ["submodule", "add", "-q"]
            .iter()
            .map(Path::new)
            .chain([lib.root.as_path(), Path::new("sub")]),
    );
    let git = backend();
    let sub = git.discover(&outer.root.join("sub")).unwrap().unwrap().id;
    let blob = || {
        git.blob(&sub, BlobRev::Index, Path::new("lib.md"), NO_LIMIT)
            .unwrap()
    };
    assert_eq!(blob().as_deref(), Some(&b"1\n"[..]));
    std::fs::write(outer.root.join("sub/lib.md"), "2\n").unwrap();
    outer.git(["-C", "sub", "add", "lib.md"]);
    assert_eq!(blob().as_deref(), Some(&b"2\n"[..]));
}

/// A file over the limit is an error; the process stays in step, so the
/// next read works.
#[test]
fn blob_over_the_limit_is_too_large() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("big.md", "0123456789")
        .write("small.md", "ok")
        .commit_all("one");
    let git = backend();
    let limit = 9;
    match git.blob(&repo.id(), BlobRev::Head, Path::new("big.md"), limit) {
        Err(GitError::TooLarge {
            size, max_bytes, ..
        }) => assert_eq!((size, max_bytes), (10, limit)),
        other => panic!("{other:?}"),
    }
    let small = git.blob(&repo.id(), BlobRev::Head, Path::new("small.md"), limit);
    assert_eq!(small.unwrap().as_deref(), Some(&b"ok"[..]));
    let exact = git.blob(&repo.id(), BlobRev::Head, Path::new("big.md"), 10);
    assert_eq!(exact.unwrap().as_deref(), Some(&b"0123456789"[..]));
}

#[test]
fn blob_paths_that_git_cannot_take_are_errors() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    let git = backend();
    for path in ["/abs.md", "../up.md", "a\nb.md"] {
        let result = git.blob(&repo.id(), BlobRev::Head, Path::new(path), NO_LIMIT);
        assert!(matches!(result, Err(GitError::Path { .. })), "{path:?}");
    }
}

#[test]
fn blob_reads_from_many_threads() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    for n in 0..20 {
        repo.write(&format!("f{n}.md"), format!("{n}\n"));
    }
    repo.commit_all("one");
    let git = backend();
    let id = repo.id();
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let (git, id) = (&git, &id);
            scope.spawn(move || {
                for n in 0..20 {
                    let n = (n + thread * 5) % 20;
                    let blob =
                        git.blob(id, BlobRev::Head, Path::new(&format!("f{n}.md")), NO_LIMIT);
                    assert_eq!(blob.unwrap(), Some(format!("{n}\n").into_bytes()));
                }
            });
        }
    });
}

#[test]
fn forget_stops_the_process_and_a_later_blob_starts_one() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    repo.write("a.md", "a").commit_all("one");
    let git = backend();
    let read = || {
        git.blob(&repo.id(), BlobRev::Head, Path::new("a.md"), NO_LIMIT)
            .unwrap()
    };
    assert_eq!(read().as_deref(), Some(&b"a"[..]));
    git.forget(&repo.id());
    assert_eq!(read().as_deref(), Some(&b"a"[..]));
}

/// The bytes and the modification time of each file below `root`, `.git`
/// included, by path.
fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                folders.push(path);
            } else {
                let modified = meta.modified().unwrap();
                files.push((path.clone(), std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    files.sort();
    files
}

/// F-11 (#123): a status does not write, not even the index. A file whose
/// modification time changed but whose content did not makes a plain
/// `git status` write the index; with `GIT_OPTIONAL_LOCKS=0` it does not.
#[test]
fn status_writes_nothing() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("repo");
    repo.write("a.md", "a\n")
        .write("b.md", "b\n")
        .commit_all("first");
    repo.write("b.md", "changed\n").write("new.md", "new\n");
    // Same content, newer modification time: the index entry is stale.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    repo.write("a.md", "a\n");
    let before = snapshot(&repo.root);
    let git = backend();
    for _ in 0..3 {
        git.status(&repo.id()).unwrap();
    }
    assert_eq!(snapshot(&repo.root), before);
}
