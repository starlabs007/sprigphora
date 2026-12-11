//! The local write methods of `CliGitBackend` against temp repositories
//! made by the real `git` (TDD §13.4, issue #146).

mod common;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

use common::{Sandbox, TEST_EMAIL, TestRepo, git_exe};
use sprig_git::{
    BranchKind, Change, EntryKind, GitBackend, GitError, GitVersion, Head, Refusal, StatusEntry,
};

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

fn paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

fn entries(git: &impl GitBackend, repo: &TestRepo) -> Vec<StatusEntry> {
    git.status(&repo.id()).unwrap().entries
}

/// The bytes and modification time of each file of the work tree (not
/// `.git`).
fn work_tree(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            if path.file_name() == Some(".git".as_ref()) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                files.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    files
}

/// The refusal of a write, or a panic with the error.
fn refusal(result: Result<(), GitError>) -> Refusal {
    match result {
        Err(GitError::Refused { reason, .. }) => reason,
        other => panic!("expected a refusal: {other:?}"),
    }
}

/// The full message of the `HEAD` commit, as git stores it.
fn head_message(repo: &TestRepo) -> String {
    let commit = repo.git(["cat-file", "commit", "HEAD"]);
    commit.split_once("\n\n").unwrap().1.to_owned()
}

/// A repository with `a.md`, `b.md`, `*.md` and a unicode path committed.
fn committed(sandbox: &Sandbox) -> TestRepo {
    let repo = sandbox.init("w");
    repo.write("a.md", "a\n")
        .write("b.md", "b\n")
        .write("*.md", "star\n")
        .write("ä/日本.md", "ja\n")
        .commit_all("one");
    repo
}

#[test]
fn stage_and_unstage_change_only_the_index() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.write("a.md", "a2\n")
        .write("b.md", "b2\n")
        .write("*.md", "star2\n")
        .write("ä/日本.md", "ja2\n")
        .write("new.md", "new\n")
        .remove("a.md");
    let before = work_tree(&repo.root);

    // `*.md` is a file name, not a pattern: `b.md` stays as it is.
    git.stage(&repo.id(), &paths(&["*.md", "a.md", "ä/日本.md", "new.md"]))
        .unwrap();
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("*.md", Change::Modified, Change::Unmodified),
            ordinary("a.md", Change::Deleted, Change::Unmodified),
            ordinary("b.md", Change::Unmodified, Change::Modified),
            ordinary("new.md", Change::Added, Change::Unmodified),
            ordinary("ä/日本.md", Change::Modified, Change::Unmodified),
        ]
    );

    git.unstage(&repo.id(), &paths(&["*.md", "a.md", "ä/日本.md", "new.md"]))
        .unwrap();
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("*.md", Change::Unmodified, Change::Modified),
            ordinary("a.md", Change::Unmodified, Change::Deleted),
            ordinary("b.md", Change::Unmodified, Change::Modified),
            ordinary("ä/日本.md", Change::Unmodified, Change::Modified),
            untracked("new.md"),
        ]
    );
    // F-11: the work tree has the same bytes and times.
    assert_eq!(work_tree(&repo.root), before);
}

#[test]
fn an_empty_path_list_runs_nothing() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.write("a.md", "a2\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    // `git reset` with no paths would unstage all files.
    git.unstage(&repo.id(), &[]).unwrap();
    git.discard(&repo.id(), &[]).unwrap();
    assert_eq!(
        entries(&git, &repo),
        [ordinary("a.md", Change::Modified, Change::Unmodified)]
    );
}

#[test]
fn paths_outside_the_root_are_refused() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    for bad in ["../x.md", "/etc/hosts", ""] {
        assert!(
            matches!(
                git.stage(&repo.id(), &paths(&[bad])),
                Err(GitError::Path { .. })
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn unstage_before_the_first_commit_takes_files_out_of_the_index() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    let git = sandbox.backend();
    repo.write("a.md", "a\n").write("b.md", "b\n");
    git.stage(&repo.id(), &paths(&["a.md", "b.md"])).unwrap();
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("a.md", Change::Added, Change::Unmodified),
            ordinary("b.md", Change::Added, Change::Unmodified),
        ]
    );
    git.unstage(&repo.id(), &paths(&["a.md"])).unwrap();
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("b.md", Change::Added, Change::Unmodified),
            untracked("a.md"),
        ]
    );
}

#[test]
fn a_rename_is_staged_and_unstaged_with_both_paths() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.remove("a.md").write("c.md", "a\n");
    git.stage(&repo.id(), &paths(&["a.md", "c.md"])).unwrap();
    assert!(matches!(
        &entries(&git, &repo)[..],
        [StatusEntry { path, kind: EntryKind::Renamed { from, index: Change::Renamed, .. } }]
            if path == Path::new("c.md") && from == Path::new("a.md")
    ));
    git.unstage(&repo.id(), &paths(&["a.md", "c.md"])).unwrap();
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("a.md", Change::Unmodified, Change::Deleted),
            untracked("c.md"),
        ]
    );
}

#[test]
fn staging_a_conflicted_file_resolves_it() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.git(["switch", "-q", "-c", "other"]);
    repo.write("a.md", "other\n").commit_all("other");
    repo.git(["switch", "-q", "main"]);
    repo.write("a.md", "main\n").commit_all("main");
    assert!(!repo.git_may_fail(["merge", "-q", "other"]));
    assert!(matches!(
        &entries(&git, &repo)[..],
        [StatusEntry {
            kind: EntryKind::Unmerged { .. },
            ..
        }]
    ));

    repo.write("a.md", "both\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    assert_eq!(
        entries(&git, &repo),
        [ordinary("a.md", Change::Modified, Change::Unmodified)]
    );
}

#[test]
fn discard_gives_back_the_index_version_and_keeps_the_index() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.write("a.md", "staged\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    repo.write("a.md", "staged and more\n")
        .write("b.md", "b2\n")
        .remove("*.md")
        .write("ä/日本.md", "ja2\n");
    let other = std::fs::metadata(repo.root.join("ä/日本.md"))
        .unwrap()
        .modified()
        .unwrap();

    git.discard(&repo.id(), &paths(&["a.md", "b.md", "*.md"]))
        .unwrap();
    assert_eq!(std::fs::read(repo.root.join("a.md")).unwrap(), b"staged\n");
    assert_eq!(std::fs::read(repo.root.join("b.md")).unwrap(), b"b\n");
    assert_eq!(std::fs::read(repo.root.join("*.md")).unwrap(), b"star\n");
    assert_eq!(
        entries(&git, &repo),
        [
            ordinary("a.md", Change::Modified, Change::Unmodified),
            ordinary("ä/日本.md", Change::Unmodified, Change::Modified),
        ]
    );
    // F-11: a file that the command does not name keeps its bytes and time.
    let path = repo.root.join("ä/日本.md");
    assert_eq!(std::fs::read(&path).unwrap(), b"ja2\n");
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), other);
}

#[test]
fn commit_keeps_the_message_as_typed_and_amend_replaces_the_last_commit() {
    let sandbox = Sandbox::new();
    let repo = sandbox.init("w");
    let git = sandbox.backend();
    assert_eq!(git.last_commit_message(&repo.id()).unwrap(), None);
    assert_eq!(
        refusal(git.commit(&repo.id(), "x", true)),
        Refusal::NothingToAmend
    );

    repo.write("a.md", "a\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    let message = "Summary with ü\n\n# not a comment\nBody line.\n";
    git.commit(&repo.id(), message, false).unwrap();
    assert_eq!(head_message(&repo), message);
    assert_eq!(
        git.last_commit_message(&repo.id()).unwrap().as_deref(),
        Some(message)
    );
    assert_eq!(entries(&git, &repo), []);
    let status = git.status(&repo.id()).unwrap();
    let first = status.branch.oid.clone().unwrap();
    assert_eq!(status.branch.head, Head::Branch("main".into()));

    // Amend with nothing staged changes only the message.
    git.commit(&repo.id(), "New summary\n", true).unwrap();
    assert_eq!(head_message(&repo), "New summary\n");
    let amended = git.status(&repo.id()).unwrap().branch.oid.unwrap();
    assert_ne!(amended, first);
    assert_eq!(repo.git(["rev-list", "--count", "HEAD"]).trim(), "1");

    // Amend with a staged change puts it in the same commit.
    repo.write("b.md", "b\n");
    git.stage(&repo.id(), &paths(&["b.md"])).unwrap();
    git.commit(&repo.id(), "With b\n", true).unwrap();
    assert_eq!(repo.git(["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(repo.git(["ls-tree", "--name-only", "HEAD"]), "a.md\nb.md\n");
}

#[test]
fn commit_refuses_with_nothing_staged_and_with_an_empty_message() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    assert_eq!(
        refusal(git.commit(&repo.id(), "x", false)),
        Refusal::NothingToCommit
    );
    repo.write("a.md", "a2\n").write("new.md", "new\n");
    assert_eq!(
        refusal(git.commit(&repo.id(), "x", false)),
        Refusal::NothingToCommit
    );
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    assert_eq!(
        refusal(git.commit(&repo.id(), "", false)),
        Refusal::EmptyMessage
    );
}

#[test]
fn a_failing_hook_stops_the_commit_and_gives_its_output() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.write(
        ".git/hooks/pre-commit",
        // Hook text that looks like git's own messages is still the hook's
        // (#154 review).
        "#!/bin/sh\necho 'lint: 2 errors' >&2\necho \"lint: Unable to create 'x.lock': File exists.\" >&2\necho \"lint: a branch named 'x' already exists\"\nexit 1\n",
    );
    let hook = repo.root.join(".git/hooks/pre-commit");
    let mut permissions = std::fs::metadata(&hook).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&hook, permissions).unwrap();
    repo.write("a.md", "a2\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();

    match git.commit(&repo.id(), "x", false) {
        Err(GitError::Refused {
            reason: Refusal::HookFailed,
            message,
            ..
        }) => assert!(message.contains("lint: 2 errors"), "{message}"),
        other => panic!("expected a hook failure: {other:?}"),
    }
    // The change stays staged.
    assert_eq!(
        entries(&git, &repo),
        [ordinary("a.md", Change::Modified, Change::Unmodified)]
    );
}

#[test]
fn commit_with_no_identity_is_refused() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    // No name or email anywhere, and no guess from the system.
    repo.git(["config", "user.useConfigOnly", "true"]);
    let git = sandbox.backend_without_identity();
    repo.write("a.md", "a2\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    assert_eq!(
        refusal(git.commit(&repo.id(), "x", false)),
        Refusal::NoIdentity
    );
}

#[test]
fn a_held_index_lock_is_refused() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    repo.write("a.md", "a2\n").write(".git/index.lock", "");
    assert_eq!(
        refusal(git.stage(&repo.id(), &paths(&["a.md"]))),
        Refusal::Locked
    );
    // Reads still work (no optional locks).
    assert_eq!(
        entries(&git, &repo),
        [ordinary("a.md", Change::Unmodified, Change::Modified)]
    );
    repo.remove(".git/index.lock");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
}

#[test]
fn branches_are_created_listed_switched_and_deleted() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    let id = repo.id();

    git.create_branch(&id, "feature/x").unwrap();
    assert_eq!(
        git.status(&id).unwrap().branch.head,
        Head::Branch("feature/x".into())
    );
    let list = git.branches(&id).unwrap();
    let names: Vec<_> = list
        .iter()
        .map(|branch| (branch.name.as_str(), branch.kind, branch.current))
        .collect();
    assert_eq!(
        names,
        [
            ("feature/x", BranchKind::Local, true),
            ("main", BranchKind::Local, false),
        ]
    );
    assert_eq!(list[0].oid, list[1].oid);
    assert!(list[0].date > 0);

    assert_eq!(
        refusal(git.create_branch(&id, "main")),
        Refusal::BranchExists
    );
    assert_eq!(
        refusal(git.create_branch(&id, "a..b")),
        Refusal::InvalidName
    );
    assert_eq!(refusal(git.create_branch(&id, "-x")), Refusal::InvalidName);

    // A commit on the branch: not merged into `main`.
    repo.write("a.md", "x\n").commit_all("x");
    git.switch_branch(&id, "main", BranchKind::Local).unwrap();
    assert_eq!(std::fs::read(repo.root.join("a.md")).unwrap(), b"a\n");
    assert_eq!(
        refusal(git.delete_branch(&id, "feature/x", false)),
        Refusal::NotMerged
    );
    git.delete_branch(&id, "feature/x", true).unwrap();
    assert_eq!(git.branches(&id).unwrap().len(), 1);

    // A merged branch goes with no force.
    git.create_branch(&id, "done").unwrap();
    git.switch_branch(&id, "main", BranchKind::Local).unwrap();
    git.delete_branch(&id, "done", false).unwrap();
}

#[test]
fn a_switch_that_would_overwrite_local_changes_is_refused() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    let id = repo.id();
    git.create_branch(&id, "other").unwrap();
    repo.write("a.md", "other\n").commit_all("other");
    git.switch_branch(&id, "main", BranchKind::Local).unwrap();
    repo.write("a.md", "local\n");
    assert_eq!(
        refusal(git.switch_branch(&id, "other", BranchKind::Local)),
        Refusal::LocalChanges
    );
    assert_eq!(
        git.status(&id).unwrap().branch.head,
        Head::Branch("main".into())
    );
    assert_eq!(std::fs::read(repo.root.join("a.md")).unwrap(), b"local\n");
}

#[test]
fn a_remote_branch_switch_makes_a_tracking_branch() {
    let sandbox = Sandbox::new();
    let origin = sandbox.init_bare("origin.git");
    let first = sandbox.clone(&origin, "first");
    first.write("a.md", "a\n").commit_all("one");
    first.git(["push", "-q", "origin", "main"]);
    first.git(["switch", "-q", "-c", "feature"]);
    first.write("b.md", "b\n").commit_all("two");
    first.git(["push", "-q", "origin", "feature"]);

    let repo = sandbox.clone(&origin, "w");
    let git = sandbox.backend();
    let id = repo.id();
    let remote: Vec<_> = git
        .branches(&id)
        .unwrap()
        .into_iter()
        .filter(|branch| branch.kind == BranchKind::Remote)
        .map(|branch| branch.name)
        .collect();
    // No `origin/HEAD`.
    assert_eq!(remote, ["origin/feature", "origin/main"]);

    git.switch_branch(&id, "origin/feature", BranchKind::Remote)
        .unwrap();
    let local = git
        .branches(&id)
        .unwrap()
        .into_iter()
        .find(|branch| branch.name == "feature")
        .unwrap();
    assert!(local.current);
    assert_eq!(local.upstream.as_deref(), Some("origin/feature"));
    assert!(repo.root.join("b.md").exists());
}

#[test]
fn the_last_message_is_utf8_whatever_the_log_config_says() {
    let sandbox = Sandbox::new();
    let repo = committed(&sandbox);
    let git = sandbox.backend();
    // A commit message stored in Latin-1, and log output asked in Latin-1:
    // amend must still get the text right (#154 review).
    repo.write("msg.txt", b"Caf\xe9\n").write("a.md", "a2\n");
    repo.git(["add", "a.md"]);
    repo.git([
        "-c",
        "i18n.commitEncoding=ISO-8859-1",
        "commit",
        "-q",
        "-F",
        "msg.txt",
    ]);
    repo.git(["config", "i18n.logOutputEncoding", "ISO-8859-1"]);
    repo.git(["config", "log.showSignature", "true"]);
    assert_eq!(
        git.last_commit_message(&repo.id()).unwrap().as_deref(),
        Some("Café\n")
    );
}

/// The first git that signs commits with an SSH key (`gpg.format ssh`).
const SSH_SIGNING_VERSION: GitVersion = GitVersion {
    major: 2,
    minor: 34,
    patch: 0,
};

/// The name of the signing key file in the sandbox home.
const SIGNING_KEY: &str = "signing-key";

/// The text of a good SSH signature in `git log --show-signature`.
const GOOD_SIGNATURE: &str = "Good \"git\" signature";

/// An SSH key with no passphrase in the sandbox home: its private key
/// path, and its public key line. `None` (with a message) if there is no
/// `ssh-keygen`.
fn ssh_signing_key(sandbox: &Sandbox) -> Option<(PathBuf, String)> {
    let key = sandbox.home().join(SIGNING_KEY);
    let made = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
        .arg(&key)
        .status()
        .is_ok_and(|status| status.success());
    if !made {
        println!("skipped: no ssh-keygen to make a signing key");
        return None;
    }
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    Some((key, public.trim().to_owned()))
}

/// Smoke 10.10 (#164): a commit in a repository that signs commits (an SSH
/// key) is signed, and `git log --show-signature` shows a good signature.
/// A signing key that does not exist gives git's signing error, and no
/// commit. On a git with no SSH signing (before 2.34) the test is skipped.
#[test]
fn a_signed_commit_is_good_and_a_bad_key_gives_the_signing_error() {
    let version = git_exe().version;
    if version < SSH_SIGNING_VERSION {
        println!("skipped: git {version} cannot sign with an SSH key");
        return;
    }
    let sandbox = Sandbox::new();
    let Some((key, public)) = ssh_signing_key(&sandbox) else {
        return;
    };
    let repo = sandbox.init("w");
    let signers = sandbox.home().join("allowed-signers");
    // The committer must be the principal of the key, or git reports "No
    // principal matched" in place of a good signature.
    std::fs::write(&signers, format!("{TEST_EMAIL} {public}\n")).unwrap();
    repo.git(["config", "commit.gpgSign", "true"]);
    repo.git(["config", "gpg.format", "ssh"]);
    repo.git(["config", "user.signingKey", key.to_str().unwrap()]);
    repo.git([
        "config",
        "gpg.ssh.allowedSignersFile",
        signers.to_str().unwrap(),
    ]);
    let git = sandbox.backend();

    repo.write("a.md", "a\n");
    git.stage(&repo.id(), &paths(&["a.md"])).unwrap();
    git.commit(&repo.id(), "Signed\n", false).unwrap();
    let log = repo.git(["log", "--show-signature", "-1"]);
    assert!(log.contains(GOOD_SIGNATURE), "{log}");

    let missing = sandbox.home().join("no-such-key");
    repo.git(["config", "user.signingKey", missing.to_str().unwrap()]);
    repo.write("b.md", "b\n");
    git.stage(&repo.id(), &paths(&["b.md"])).unwrap();
    match git.commit(&repo.id(), "Not signed\n", false) {
        Err(GitError::Failed { stderr, .. }) => {
            assert!(!stderr.is_empty(), "git's signing error");
        }
        other => panic!("expected the signing error: {other:?}"),
    }
    assert_eq!(repo.git(["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(
        entries(&git, &repo),
        [ordinary("b.md", Change::Added, Change::Unmodified)],
        "the file stays staged"
    );
}
