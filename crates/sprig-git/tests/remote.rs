//! The remote methods of `CliGitBackend` (`fetch`, `pull`, `push`) with a
//! local bare repository as `origin`, no network (TDD §13.4, issue #147).
//! The ssh tests use a script as `GIT_SSH_COMMAND`.

mod common;

use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use common::{Sandbox, TestRepo};
use sprig_git::{
    CANCEL_GRACE, CancelHandle, CliGitBackend, EntryKind, GitBackend, GitError, GitProgress,
    GitVersion, Refusal, RepoOperation,
};

/// The first git that refuses a pull of diverged branches when the config
/// does not say to merge or rebase.
const DIVERGED_REFUSED_SINCE: GitVersion = GitVersion {
    major: 2,
    minor: 33,
    patch: 0,
};

/// How long a test waits for a process to start or to be gone. Long, as
/// CI machines can be slow; a pass takes much less.
const PROCESS_WAIT: Duration = Duration::from_secs(20);

/// How often a test looks again while it waits.
const POLL: Duration = Duration::from_millis(20);

/// `origin` (a bare repository), `a` (a clone that the test changes with
/// the git CLI, as another user) and `b` (the clone under test). `main`
/// has `a.md` with "one".
struct Remote {
    sandbox: Sandbox,
    origin: PathBuf,
    a: TestRepo,
    b: TestRepo,
}

impl Remote {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let origin = sandbox.init_bare("origin.git");
        let first = sandbox.init("first");
        first.write("a.md", "one\n").commit_all("one");
        first.git(["remote", "add", "origin", path(&origin)]);
        first.git(["push", "-q", "-u", "origin", "main"]);
        let a = sandbox.clone(&origin, "a");
        let b = sandbox.clone(&origin, "b");
        Self {
            sandbox,
            origin,
            a,
            b,
        }
    }

    fn git(&self) -> CliGitBackend {
        self.sandbox.backend()
    }

    /// `a` commits `content` to `file` and pushes it to `origin`.
    fn other_user_pushes(&self, file: &str, content: &str) -> String {
        self.a.write(file, content).commit_all("from a");
        self.a.git(["push", "-q"]);
        head(&self.a)
    }

    /// The commit of `branch` in `origin`, if it has the branch.
    fn origin_branch(&self, branch: &str) -> Option<String> {
        let line = self.a.git([
            "ls-remote",
            path(&self.origin),
            &format!("refs/heads/{branch}"),
        ]);
        line.split_whitespace().next().map(str::to_owned)
    }
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn head(repo: &TestRepo) -> String {
    rev(repo, "HEAD")
}

fn rev(repo: &TestRepo, name: &str) -> String {
    repo.git(["rev-parse", name]).trim().to_owned()
}

/// A progress callback that keeps each line.
fn keep(lines: &mut Vec<GitProgress>) -> impl FnMut(GitProgress) + '_ {
    |line| lines.push(line)
}

fn ignore(_: GitProgress) {}

fn refusal(result: Result<(), GitError>) -> Refusal {
    match result {
        Err(GitError::Refused { reason, .. }) => reason,
        other => panic!("expected a refusal: {other:?}"),
    }
}

/// A shell script at `relative` in the sandbox, for `GIT_SSH_COMMAND`.
fn script(sandbox: &Sandbox, relative: &str, body: &str) -> PathBuf {
    let path = sandbox.path(relative);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    // rwxr-xr-x: git runs the script.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Whether the process `pid` exists (`kill -0`).
fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Wait until `done` is true; panics after [`PROCESS_WAIT`].
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PROCESS_WAIT, "timed out: {what}");
        thread::sleep(POLL);
    }
}

#[test]
fn fetch_gets_new_commits_with_progress() {
    let remote = Remote::new();
    let pushed = remote.other_user_pushes("a.md", "two\n");
    let mut lines = Vec::new();
    remote
        .git()
        .fetch(&remote.b.id(), &mut keep(&mut lines), &CancelHandle::new())
        .unwrap();
    assert_eq!(rev(&remote.b, "origin/main"), pushed);
    assert!(
        lines.iter().any(|line| matches!(
            line,
            GitProgress::Phase {
                percent: Some(_),
                ..
            }
        )),
        "no phase with a percent: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| matches!(line, GitProgress::Text(text) if text.starts_with("From "))),
        "{lines:?}"
    );
}

#[test]
fn pull_fast_forwards() {
    let remote = Remote::new();
    let pushed = remote.other_user_pushes("a.md", "two\n");
    remote
        .git()
        .pull(&remote.b.id(), &mut ignore, &CancelHandle::new())
        .unwrap();
    assert_eq!(head(&remote.b), pushed);
    assert_eq!(
        std::fs::read_to_string(remote.b.root.join("a.md")).unwrap(),
        "two\n"
    );
}

#[test]
fn pull_merges_or_rebases_as_the_config_says() {
    // A merge has the pushed commit as its second parent; a rebase puts
    // the local commit on top of it.
    for (rebase, parents, pushed_at) in [("false", 2, "HEAD^2"), ("true", 1, "HEAD~1")] {
        let remote = Remote::new();
        let pushed = remote.other_user_pushes("a.md", "two\n");
        remote.b.write("b.md", "b\n").commit_all("from b");
        remote.b.git(["config", "pull.rebase", rebase]);
        remote
            .git()
            .pull(&remote.b.id(), &mut ignore, &CancelHandle::new())
            .unwrap();
        let line = remote.b.git(["rev-list", "--parents", "-1", "HEAD"]);
        assert_eq!(
            line.split_whitespace().count() - 1,
            parents,
            "pull.rebase={rebase}"
        );
        assert_eq!(rev(&remote.b, pushed_at), pushed, "pull.rebase={rebase}");
        assert!(remote.b.root.join("b.md").exists());
    }
}

#[test]
fn pull_with_diverged_branches_and_no_config() {
    let remote = Remote::new();
    remote.other_user_pushes("a.md", "two\n");
    remote.b.write("b.md", "b\n").commit_all("from b");
    let git = remote.git();
    let result = git.pull(&remote.b.id(), &mut ignore, &CancelHandle::new());
    if git.git().version >= DIVERGED_REFUSED_SINCE {
        assert_eq!(refusal(result), Refusal::Diverged);
    } else {
        // git 2.30 to 2.32 merge, with a warning.
        result.unwrap();
    }
}

#[test]
fn pull_stops_with_conflicts_and_abort_ends_the_merge_or_rebase() {
    for (rebase, operation) in [
        ("false", RepoOperation::Merge),
        ("true", RepoOperation::Rebase),
    ] {
        let remote = Remote::new();
        remote.other_user_pushes("a.md", "two\n");
        remote.b.write("a.md", "three\n").commit_all("from b");
        let before = head(&remote.b);
        remote.b.git(["config", "pull.rebase", rebase]);
        let git = remote.git();
        let id = remote.b.id();
        let result = git.pull(&id, &mut ignore, &CancelHandle::new());
        assert_eq!(refusal(result), Refusal::Conflicts, "pull.rebase={rebase}");
        let status = git.status(&id).unwrap();
        assert!(
            matches!(&status.entries[..], [entry] if matches!(entry.kind, EntryKind::Unmerged { .. })),
            "{status:?}"
        );
        assert_eq!(status.operation, Some(operation));

        match operation {
            RepoOperation::Merge => git.abort_merge(&id),
            RepoOperation::Rebase => git.abort_rebase(&id),
        }
        .unwrap();
        let status = git.status(&id).unwrap();
        assert_eq!(status.operation, None, "pull.rebase={rebase}");
        assert!(status.entries.is_empty(), "{status:?}");
        assert_eq!(head(&remote.b), before);
    }
}

#[test]
fn abort_with_no_merge_or_rebase_fails() {
    let remote = Remote::new();
    let git = remote.git();
    let id = remote.b.id();
    assert_eq!(git.status(&id).unwrap().operation, None);
    assert!(matches!(git.abort_merge(&id), Err(GitError::Failed { .. })));
    assert!(matches!(
        git.abort_rebase(&id),
        Err(GitError::Failed { .. })
    ));
}

#[test]
fn pull_refuses_to_overwrite_local_changes() {
    let remote = Remote::new();
    remote.other_user_pushes("a.md", "two\n");
    remote.b.write("a.md", "mine\n");
    let result = remote
        .git()
        .pull(&remote.b.id(), &mut ignore, &CancelHandle::new());
    assert_eq!(refusal(result), Refusal::LocalChanges);
    assert_eq!(
        std::fs::read_to_string(remote.b.root.join("a.md")).unwrap(),
        "mine\n"
    );
}

#[test]
fn pull_with_no_upstream() {
    let remote = Remote::new();
    remote.b.git(["switch", "-q", "-c", "topic"]);
    let result = remote
        .git()
        .pull(&remote.b.id(), &mut ignore, &CancelHandle::new());
    assert_eq!(refusal(result), Refusal::NoUpstream);
}

#[test]
fn push_sends_the_branch_with_progress() {
    let remote = Remote::new();
    remote.b.write("b.md", "b\n").commit_all("from b");
    let mut lines = Vec::new();
    remote
        .git()
        .push(&remote.b.id(), &mut keep(&mut lines), &CancelHandle::new())
        .unwrap();
    assert_eq!(remote.origin_branch("main"), Some(head(&remote.b)));
    assert!(
        lines.iter().any(|line| matches!(
            line,
            GitProgress::Phase {
                percent: Some(_),
                remote: false,
                ..
            }
        )),
        "no local phase with a percent: {lines:?}"
    );
}

#[test]
fn the_first_push_of_a_branch_sets_its_upstream() {
    let remote = Remote::new();
    remote.b.git(["switch", "-q", "-c", "topic"]);
    remote.b.write("b.md", "b\n").commit_all("from b");
    remote
        .git()
        .push(&remote.b.id(), &mut ignore, &CancelHandle::new())
        .unwrap();
    assert_eq!(remote.origin_branch("topic"), Some(head(&remote.b)));
    assert_eq!(
        remote
            .b
            .git(["rev-parse", "--abbrev-ref", "topic@{upstream}"])
            .trim(),
        "origin/topic"
    );
}

#[test]
fn the_first_push_remote_comes_from_the_config_or_is_refused() {
    let remote = Remote::new();
    let other = remote.sandbox.init_bare("other.git");
    remote.b.git(["remote", "rename", "origin", "upstream"]);
    remote.b.git(["remote", "add", "fork", path(&other)]);
    remote.b.git(["switch", "-q", "-c", "topic"]);
    remote.b.write("b.md", "b\n").commit_all("from b");
    let git = remote.git();

    // Two remotes, none named `origin`, no config: refused.
    match git.push(&remote.b.id(), &mut ignore, &CancelHandle::new()) {
        Err(GitError::Refused {
            reason: Refusal::NoPushRemote,
            message,
            ..
        }) => assert!(
            message.contains("fork") && message.contains("upstream"),
            "{message}"
        ),
        other => panic!("expected NoPushRemote: {other:?}"),
    }

    remote.b.git(["config", "remote.pushDefault", "fork"]);
    git.push(&remote.b.id(), &mut ignore, &CancelHandle::new())
        .unwrap();
    let line = remote
        .b
        .git(["ls-remote", path(&other), "refs/heads/topic"]);
    assert!(line.starts_with(&head(&remote.b)), "{line}");
    assert_eq!(remote.origin_branch("topic"), None);
}

#[test]
fn a_push_behind_the_remote_is_rejected() {
    let remote = Remote::new();
    let pushed = remote.other_user_pushes("a.md", "two\n");
    remote.b.write("b.md", "b\n").commit_all("from b");
    let result = remote
        .git()
        .push(&remote.b.id(), &mut ignore, &CancelHandle::new());
    assert_eq!(refusal(result), Refusal::PushRejected);
    assert_eq!(remote.origin_branch("main"), Some(pushed));
}

#[test]
fn a_remote_that_is_gone_is_not_found() {
    let remote = Remote::new();
    let gone = remote.sandbox.path("gone.git");
    remote.b.git(["remote", "set-url", "origin", path(&gone)]);
    let result = remote
        .git()
        .fetch(&remote.b.id(), &mut ignore, &CancelHandle::new());
    assert_eq!(refusal(result), Refusal::RemoteNotFound);
}

#[test]
fn ssh_auth_errors_fail_at_once_with_their_reason() {
    for (message, reason) in [
        (
            "git@example.invalid: Permission denied (publickey).",
            Refusal::AuthFailed,
        ),
        (
            "No ED25519 host key is known for example.invalid and you have requested strict checking.\nHost key verification failed.",
            Refusal::HostKeyUnknown,
        ),
    ] {
        let remote = Remote::new();
        let ssh = script(
            &remote.sandbox,
            "ssh",
            &format!("printf '%s\\n' '{message}' >&2\nexit 255"),
        );
        remote.b.git([
            "remote",
            "set-url",
            "origin",
            "ssh://git@example.invalid/r.git",
        ]);
        let git = remote.git().with_env("GIT_SSH_COMMAND", &ssh);
        let result = git.fetch(&remote.b.id(), &mut ignore, &CancelHandle::new());
        assert_eq!(refusal(result), reason, "{message}");
    }
}

/// An ssh (`GIT_SSH_COMMAND`) that never answers, with a child process of
/// its own. `prelude` runs first. Gives the backend and the file that gets
/// the child's process id when it started.
fn slow_ssh(remote: &Remote, prelude: &str) -> (CliGitBackend, PathBuf) {
    let pids = remote.sandbox.path("pids");
    std::fs::create_dir(&pids).unwrap();
    let ssh = script(
        &remote.sandbox,
        "ssh",
        &format!(
            "{prelude}\nsleep 600 &\necho $! > '{dir}/child.tmp'\nmv '{dir}/child.tmp' '{dir}/child'\nwait",
            dir = pids.display()
        ),
    );
    remote.b.git([
        "remote",
        "set-url",
        "origin",
        "ssh://git@example.invalid/r.git",
    ]);
    (
        remote.git().with_env("GIT_SSH_COMMAND", &ssh),
        pids.join("child"),
    )
}

/// Wait until the process whose id is in `file` is gone.
fn wait_gone(file: &Path) {
    let pid = std::fs::read_to_string(file).unwrap();
    wait_until("the child of ssh is gone", || !alive(pid.trim()));
}

#[test]
fn cancel_stops_git_and_the_processes_it_started() {
    let remote = Remote::new();
    let (git, child) = slow_ssh(&remote, "");
    let cancel = CancelHandle::new();

    let result = thread::scope(|scope| {
        let fetch = scope.spawn(|| git.fetch(&remote.b.id(), &mut ignore, &cancel));
        wait_until("the ssh script starts its child", || child.exists());
        let start = Instant::now();
        cancel.cancel();
        let result = fetch.join().unwrap();
        // SIGTERM is enough for git, sh and sleep: no wait for SIGKILL.
        assert!(start.elapsed() < CANCEL_GRACE, "{:?}", start.elapsed());
        result
    });
    assert!(matches!(result, Err(GitError::Cancelled)), "{result:?}");
    wait_gone(&child);
}

#[test]
fn cancel_kills_what_does_not_stop_on_sigterm() {
    let remote = Remote::new();
    // sh and its child ignore SIGTERM, and keep git's stderr open.
    let (git, child) = slow_ssh(&remote, "trap '' TERM");
    let cancel = CancelHandle::new();

    let result = thread::scope(|scope| {
        let fetch = scope.spawn(|| git.fetch(&remote.b.id(), &mut ignore, &cancel));
        wait_until("the ssh script starts its child", || child.exists());
        let start = Instant::now();
        cancel.cancel();
        let result = fetch.join().unwrap();
        assert!(start.elapsed() >= CANCEL_GRACE, "{:?}", start.elapsed());
        result
    });
    assert!(matches!(result, Err(GitError::Cancelled)), "{result:?}");
    wait_gone(&child);
}

#[test]
fn a_panic_in_the_progress_callback_stops_git() {
    let remote = Remote::new();
    // A text line for the callback, then no answer.
    let (git, child) = slow_ssh(&remote, "echo 'from ssh' >&2");
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        git.fetch(
            &remote.b.id(),
            &mut |_| {
                wait_until("the ssh script starts its child", || child.exists());
                panic!("callback");
            },
            &CancelHandle::new(),
        )
    }));
    assert!(panicked.is_err());
    wait_gone(&child);
    // The write queue of the repository is free again.
    remote
        .b
        .git(["remote", "set-url", "origin", path(&remote.origin)]);
    git.fetch(&remote.b.id(), &mut ignore, &CancelHandle::new())
        .unwrap();
}

#[test]
fn a_cancel_before_the_start_runs_nothing() {
    let remote = Remote::new();
    let before = head(&remote.b);
    remote.other_user_pushes("a.md", "two\n");
    let cancel = CancelHandle::new();
    cancel.cancel();
    let result = remote.git().pull(&remote.b.id(), &mut ignore, &cancel);
    assert!(matches!(result, Err(GitError::Cancelled)), "{result:?}");
    assert_eq!(head(&remote.b), before);
}

#[test]
fn git_never_asks_for_a_user_name_or_password() {
    let remote = Remote::new();
    // A remote helper (`git-remote-<scheme>`, run for `<scheme>::<url>`)
    // that asks git for HTTPS credentials, as `git-remote-https` does.
    // With no credential helper git would ask on the terminal.
    let bin = remote.sandbox.path("bin");
    std::fs::create_dir(&bin).unwrap();
    script(
        &remote.sandbox,
        "bin/git-remote-sprigtest",
        "printf 'protocol=https\\nhost=example.invalid\\n\\n' | git credential fill > /dev/null || exit 128",
    );
    remote
        .b
        .git(["remote", "set-url", "origin", "sprigtest::example.invalid"]);
    let path = std::env::join_paths(
        [bin]
            .into_iter()
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    // Empty: no askpass program from the environment of the test run
    // (an empty `GIT_ASKPASS` also hides `SSH_ASKPASS`).
    let git = remote
        .git()
        .with_env("PATH", path)
        .with_env("GIT_ASKPASS", "");
    let start = Instant::now();
    let result = git.fetch(&remote.b.id(), &mut ignore, &CancelHandle::new());
    assert_eq!(refusal(result), Refusal::AuthFailed);
    assert!(start.elapsed() < PROCESS_WAIT, "{:?}", start.elapsed());
}
