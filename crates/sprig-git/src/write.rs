//! The local write commands (TDD §10.3, issue #146): their arguments, the
//! checks of their input, and the known reasons of their errors.

use std::{
    os::unix::ffi::OsStrExt,
    path::{Component, PathBuf},
};

use crate::{
    GitError, Refusal,
    command::{
        ADD, BRANCH, COMMIT, LOG, MERGE, REBASE, RESET, RESTORE, REV_PARSE, SWITCH, refused,
    },
};

/// Read the paths from stdin, each one ended by NUL: no limit on the
/// number of paths (a long command line can fail), and any byte in a path.
/// git 2.26 or later.
const PATHSPEC_STDIN: &[&str] = &["--pathspec-from-file=-", "--pathspec-file-nul"];

/// Stage: `git add` also stages a deleted file and resolves a conflict.
pub(crate) const STAGE: &[&str] = &[ADD];
/// Unstage: `git reset -- <paths>` gives the index the `HEAD` version back;
/// with no `HEAD` (before the first commit) the paths leave the index.
/// (`git restore --staged` needs a `HEAD`.)
pub(crate) const UNSTAGE: &[&str] = &[RESET, "-q"];
/// Discard: the work tree gets the index version back.
pub(crate) const DISCARD: &[&str] = &[RESTORE, "--worktree"];
/// Commit with the message on stdin, as typed (`commit.cleanup` of the
/// user applies).
pub(crate) const COMMIT_ARGS: &[&str] = &[COMMIT, "-F", "-"];
/// Replace the last commit.
pub(crate) const AMEND: &str = "--amend";
/// Exit status 1, and no output, when there is no `HEAD` commit.
pub(crate) const HAS_HEAD: &[&str] = &[REV_PARSE, "-q", "--verify", "HEAD^{commit}"];
/// The message of the `HEAD` commit (`format:` adds no line break at the
/// end). In UTF-8 whatever `i18n.logOutputEncoding` says, and with no
/// signature lines before it whatever `log.showSignature` says (#154
/// review): amend puts this text in the new commit.
pub(crate) const LAST_MESSAGE: &[&str] = &[
    LOG,
    "-1",
    "--no-show-signature",
    "--encoding=UTF-8",
    "--pretty=format:%B",
    "HEAD",
    "--",
];
/// Make a branch at `HEAD` and switch to it.
pub(crate) const CREATE_BRANCH: &[&str] = &[SWITCH, "-c"];
/// Switch to a local branch.
pub(crate) const SWITCH_LOCAL: &[&str] = &[SWITCH];
/// Make a local branch that tracks a remote-tracking branch, and switch to
/// it.
pub(crate) const SWITCH_REMOTE: &[&str] = &[SWITCH, "--track"];
/// Delete a merged branch.
pub(crate) const DELETE_BRANCH: &[&str] = &[BRANCH, "-d"];
/// Delete a branch also when it is not merged.
pub(crate) const FORCE_DELETE_BRANCH: &[&str] = &[BRANCH, "-D"];
/// Stop the merge in progress: the branch, the index and the work tree get
/// their state before it back (#151).
pub(crate) const ABORT_MERGE: &[&str] = &[MERGE, "--abort"];
/// Stop the rebase in progress: the branch gets its commits before it back
/// (#151).
pub(crate) const ABORT_REBASE: &[&str] = &[REBASE, "--abort"];

/// The arguments of a command that reads its paths from stdin.
pub(crate) fn with_paths_on_stdin(args: &[&'static str]) -> Vec<&'static str> {
    [args, PATHSPEC_STDIN].concat()
}

/// The stdin of a command that reads `paths`: each one ended by NUL. Each
/// path must be relative to the root, with no `.` or `..` parts.
pub(crate) fn pathspec_input(paths: &[PathBuf]) -> Result<Vec<u8>, GitError> {
    let mut input = Vec::new();
    for path in paths {
        if path.as_os_str().is_empty()
            || !path
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return Err(GitError::Path {
                path: path.clone(),
                reason: "not a plain path relative to the repository root",
            });
        }
        input.extend_from_slice(path.as_os_str().as_bytes());
        input.push(0);
    }
    Ok(input)
}

/// The first character of a command line option.
pub(crate) const OPTION_PREFIX: char = '-';

/// Refuse a branch name that git would read as an option. git checks the
/// other rules ([`Refusal::InvalidName`] from its message).
pub(crate) fn check_branch_name(command: &'static str, name: &str) -> Result<(), GitError> {
    if name.is_empty() || name.starts_with(OPTION_PREFIX) {
        return Err(refused(
            command,
            Refusal::InvalidName,
            &format!("'{name}' is not a valid branch name"),
            "",
        ));
    }
    Ok(())
}

/// Parts of git's messages (with `LC_ALL=C`) for each [`Refusal`], and
/// the commands that can give it. Each part is in the messages of git
/// 2.30 to the latest git. A reason is looked for only in the output of
/// its commands, so text of a hook (a commit that ends with
/// [`COMMIT_STOPPED`]) never gives one of these (#154 review).
const REFUSALS: &[(Refusal, &[&str], &[&str])] = &[
    // "fatal: Unable to create '<git dir>/index.lock': File exists.", and
    // for a ref "cannot lock ref ...: Unable to create '<ref>.lock': File
    // exists.".
    (
        Refusal::Locked,
        &[ADD, RESET, RESTORE, COMMIT, SWITCH, BRANCH, MERGE, REBASE],
        &[".lock': File exists"],
    ),
    // "*** Please tell me who you are." (no name, or no email and
    // `user.useConfigOnly`); "fatal: empty ident name ... not allowed";
    // "fatal: unable to auto-detect email address".
    (
        Refusal::NoIdentity,
        &[COMMIT],
        &[
            "Please tell me who you are",
            "empty ident name",
            "unable to auto-detect email address",
        ],
    ),
    (
        Refusal::NothingToAmend,
        &[COMMIT],
        &["You have nothing to amend"],
    ),
    // "Your local changes to the following files would be overwritten by
    // checkout", "The following untracked working tree files would be
    // overwritten by checkout".
    (
        Refusal::LocalChanges,
        &[SWITCH],
        &["would be overwritten by checkout"],
    ),
    // "error: The branch 'x' is not fully merged."
    (Refusal::NotMerged, &[BRANCH], &["is not fully merged"]),
    // "fatal: A branch named 'x' already exists." (git 2.30; later git:
    // "a branch named").
    (Refusal::BranchExists, &[SWITCH], &["branch named '"]),
    (
        Refusal::InvalidName,
        &[SWITCH, BRANCH],
        &["is not a valid branch name"],
    ),
];

/// git's line when the commit message is empty (exit status
/// [`COMMIT_STOPPED`]). The whole line must match: a hook that fails also
/// ends with that status, and its text is not git's.
const EMPTY_MESSAGE_LINE: &str = "Aborting commit due to empty commit message.";

/// Parts of the stdout of `git commit` when nothing is staged: "nothing to
/// commit", "nothing added to commit but untracked files present", "no
/// changes added to commit". The output of a hook goes to stderr, so
/// these come from git.
const NOTHING_TO_COMMIT: &[&str] = &[
    "nothing to commit",
    "nothing added to commit",
    "no changes added to commit",
];

/// The exit status of `git commit` when it stops for a reason of its own,
/// not a fatal error (128): nothing staged, an empty message, or a hook
/// that failed.
const COMMIT_STOPPED: i32 = 1;

/// The known reason of a failed write, from its exit status and output.
/// `None`: an error that the UI shows with git's text only.
pub(crate) fn refusal(
    command: &'static str,
    code: Option<i32>,
    stdout: &str,
    stderr: &str,
) -> Option<Refusal> {
    if command == COMMIT && code == Some(COMMIT_STOPPED) {
        // The reasons of git that end with this status; else a hook stopped
        // the commit (git writes no text of its own then, the output is the
        // hook's).
        return Some(if stderr.lines().any(|line| line == EMPTY_MESSAGE_LINE) {
            Refusal::EmptyMessage
        } else if NOTHING_TO_COMMIT.iter().any(|part| stdout.contains(part)) {
            Refusal::NothingToCommit
        } else {
            Refusal::HookFailed
        });
    }
    REFUSALS
        .iter()
        .filter(|(_, commands, _)| commands.contains(&command))
        .find(|(_, _, parts)| parts.iter().any(|part| stderr.contains(part)))
        .map(|(reason, _, _)| *reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_go_to_stdin_ended_by_nul() {
        let paths = [PathBuf::from("a b.md"), PathBuf::from("docs/*.md")];
        assert_eq!(pathspec_input(&paths).unwrap(), b"a b.md\0docs/*.md\0");
        for bad in ["", "/abs.md", "../up.md", "a/../b.md", "./a.md"] {
            assert!(
                matches!(
                    pathspec_input(&[PathBuf::from(bad)]),
                    Err(GitError::Path { .. })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn branch_names_that_look_like_options_are_refused() {
        assert!(check_branch_name(SWITCH, "feature/x").is_ok());
        for bad in ["", "-d", "--force"] {
            assert!(matches!(
                check_branch_name(SWITCH, bad),
                Err(GitError::Refused {
                    reason: Refusal::InvalidName,
                    ..
                })
            ));
        }
    }

    #[test]
    fn known_messages_give_their_refusal() {
        let cases = [
            (
                ADD,
                128,
                "",
                "fatal: Unable to create '/w/.git/index.lock': File exists.",
                Some(Refusal::Locked),
            ),
            (
                COMMIT,
                128,
                "",
                "Author identity unknown\n\n*** Please tell me who you are.",
                Some(Refusal::NoIdentity),
            ),
            (
                COMMIT,
                1,
                "On branch main\nnothing to commit, working tree clean",
                "",
                Some(Refusal::NothingToCommit),
            ),
            (
                COMMIT,
                1,
                "",
                "Aborting commit due to empty commit message.",
                Some(Refusal::EmptyMessage),
            ),
            (COMMIT, 1, "", "lint: 2 errors", Some(Refusal::HookFailed)),
            // A hook's text that looks like a message of git is still the
            // hook's.
            (
                COMMIT,
                1,
                "",
                "lint: branch named 'x' is not fully merged\nUnable to create 'a.lock': File exists",
                Some(Refusal::HookFailed),
            ),
            (
                COMMIT,
                1,
                "",
                "lint: Aborting commit due to empty commit message. (not really)",
                Some(Refusal::HookFailed),
            ),
            // A reason of another command is not looked for.
            (
                ADD,
                1,
                "",
                "error: The branch 'x' is not fully merged.",
                None,
            ),
            (
                COMMIT,
                128,
                "",
                "fatal: You have nothing to amend.",
                Some(Refusal::NothingToAmend),
            ),
            (
                SWITCH,
                1,
                "",
                "error: Your local changes to the following files would be overwritten by checkout:\n\ta.md",
                Some(Refusal::LocalChanges),
            ),
            (
                BRANCH,
                1,
                "",
                "error: The branch 'x' is not fully merged.",
                Some(Refusal::NotMerged),
            ),
            (
                SWITCH,
                128,
                "",
                "fatal: A branch named 'x' already exists.",
                Some(Refusal::BranchExists),
            ),
            (
                SWITCH,
                128,
                "",
                "fatal: 'a..b' is not a valid branch name",
                Some(Refusal::InvalidName),
            ),
            // A signing error is fatal (128): no known reason.
            (
                COMMIT,
                128,
                "",
                "error: gpg failed to sign the data\nfatal: failed to write commit object",
                None,
            ),
            // Exit status 1 of another command is not a hook.
            (ADD, 1, "", "error: something else", None),
        ];
        for (command, code, stdout, stderr, expected) in cases {
            assert_eq!(
                refusal(command, Some(code), stdout, stderr),
                expected,
                "{stderr:?}"
            );
        }
    }
}
