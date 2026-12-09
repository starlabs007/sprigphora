//! The remote commands (TDD §10.3, issue #147): their arguments, the
//! remote of a first push, and the known reasons of their errors.

use crate::{
    Refusal,
    command::{CONFIG, FETCH, PULL, PUSH, REMOTE, SYMBOLIC_REF},
    progress::REMOTE_PREFIX,
    write::OPTION_PREFIX,
};

/// Fetch from the remote that git chooses; the user's `fetch.prune`
/// applies.
pub(crate) const FETCH_ARGS: &[&str] = &[FETCH, "--progress"];
/// Pull: the user's config chooses merge or rebase. `--no-edit`: a merge
/// commit gets git's message (the app has no editor).
pub(crate) const PULL_ARGS: &[&str] = &[PULL, "--progress", "--no-edit"];
/// Push the current branch to its upstream. No force push (#147 OQ-3).
pub(crate) const PUSH_ARGS: &[&str] = &[PUSH, "--progress"];
/// Set the upstream of the branch on its first push.
pub(crate) const SET_UPSTREAM: &str = "-u";
/// The refspec of a first push: the current branch, to the same name.
pub(crate) const PUSH_HEAD: &str = "HEAD";

/// The full name of the ref that `HEAD` points to. Exit status 1 and no
/// output when `HEAD` is detached.
pub(crate) const HEAD_REF: &[&str] = &[SYMBOLIC_REF, "-q", "HEAD"];
/// The start of a local branch ref.
pub(crate) const BRANCH_REF_PREFIX: &str = "refs/heads/";
/// Read one config value. Exit status [`CONFIG_MISSING`] when it is not
/// set.
pub(crate) const CONFIG_GET: &[&str] = &[CONFIG, "--get"];
/// Exit status of `git config --get` (and of `symbolic-ref -q`) when there
/// is no value.
pub(crate) const CONFIG_MISSING: i32 = 1;
/// The names of the remotes, one per line.
pub(crate) const REMOTES: &[&str] = &[REMOTE];
/// The remote of a first push when there are several and none is chosen
/// in the config (#147 OQ-2).
pub(crate) const DEFAULT_REMOTE: &str = "origin";

/// The config section of a branch: `branch.<name>.<key>`.
const BRANCH_SECTION: &str = "branch";
/// The key of the upstream branch: set when the branch has an upstream
/// (what `git push` uses).
const UPSTREAM_KEY: &str = "merge";
/// The key of the push remote of one branch.
const PUSH_REMOTE_KEY: &str = "pushRemote";

/// The config key `key` of `branch` (git's syntax: section, subsection
/// and key joined by dots; the subsection may have dots of its own).
fn branch_key(branch: &str, key: &str) -> String {
    format!("{BRANCH_SECTION}.{branch}.{key}")
}

/// The config key of the upstream branch of `branch`.
pub(crate) fn upstream_key(branch: &str) -> String {
    branch_key(branch, UPSTREAM_KEY)
}

/// The config key of the push remote of `branch`.
pub(crate) fn push_remote_key(branch: &str) -> String {
    branch_key(branch, PUSH_REMOTE_KEY)
}

/// The config key of the push remote of all branches.
pub(crate) const PUSH_DEFAULT_KEY: &str = "remote.pushDefault";

/// The remote for the first push of a branch with no upstream (#147
/// OQ-2): `branch.<name>.pushRemote`, then `remote.pushDefault`, then the
/// only remote, then `origin`. `Err` with a message that names the remotes
/// when none of these gives one.
pub(crate) fn push_remote(
    branch_push_remote: Option<String>,
    push_default: Option<String>,
    remotes: &[String],
) -> Result<String, String> {
    if let Some(remote) = branch_push_remote.or(push_default) {
        // git would read it as an option.
        if remote.starts_with(OPTION_PREFIX) {
            return Err(format!("'{remote}' is not a valid remote name"));
        }
        return Ok(remote);
    }
    match remotes {
        [] => Err("this repository has no remote to push to".to_owned()),
        [only] => Ok(only.clone()),
        _ if remotes.iter().any(|remote| remote == DEFAULT_REMOTE) => Ok(DEFAULT_REMOTE.to_owned()),
        _ => Err(format!(
            "the branch has no upstream and there is more than one remote ({}): \
             set remote.pushDefault or branch.<name>.pushRemote",
            remotes.join(", ")
        )),
    }
}

/// ssh's warning when the host key of a known host changed: maybe an
/// attack. No hint then: the user must not accept the new key without a
/// check, so git's text alone shows (#155 review). The warning also ends
/// with "Host key verification failed.".
const HOST_KEY_CHANGED: &str = "REMOTE HOST IDENTIFICATION HAS CHANGED";

/// Parts of git's messages (with `LC_ALL=C`), and of ssh's, for each
/// [`Refusal`] of a remote command, and the commands that can give it.
/// Each part is in the messages of git 2.30 to the latest git. Looked for
/// in the text lines of stderr (not the progress lines) that the other
/// side did not write (not "remote: ": a server hook can print any text),
/// and for [`Refusal::Conflicts`] also in stdout. The first row that
/// matches wins.
const REMOTE_REFUSALS: &[(Refusal, &[&str], &[&str])] = &[
    // "Unable to create '<git dir>/index.lock': File exists.", and for a
    // ref "cannot lock ref ...".
    (
        Refusal::Locked,
        &[FETCH, PULL, PUSH],
        &[".lock': File exists"],
    ),
    // ssh with no terminal: "No ED25519 host key is known for <host> and
    // you have requested strict checking.", then "Host key verification
    // failed."; with a terminal: "The authenticity of host '<host>' can't
    // be established.". Not "Host key verification failed." alone: a
    // changed key ends with it too.
    (
        Refusal::HostKeyUnknown,
        &[FETCH, PULL, PUSH],
        &["host key is known for", "The authenticity of host"],
    ),
    // ssh: "<user>@<host>: Permission denied (publickey)."; HTTPS: "fatal:
    // Authentication failed for '<url>'", and with no credential helper
    // "fatal: could not read Username for '<url>': terminal prompts
    // disabled" (`GIT_TERMINAL_PROMPT=0`).
    (
        Refusal::AuthFailed,
        &[FETCH, PULL, PUSH],
        &[
            "Permission denied (",
            "Authentication failed",
            "terminal prompts disabled",
            "could not read Username",
            "could not read Password",
        ],
    ),
    // A path or a remote name: "fatal: '<x>' does not appear to be a git
    // repository"; HTTPS: "fatal: repository '<url>' not found"; GitHub
    // over ssh: "ERROR: Repository not found.".
    (
        Refusal::RemoteNotFound,
        &[FETCH, PULL, PUSH],
        &[
            "does not appear to be a git repository",
            "fatal: repository '",
            "Repository not found",
        ],
    ),
    // " ! [rejected]        main -> main (non-fast-forward)", or "(fetch
    // first)": pull first helps. Not other rejections, such as a tag that
    // "(already exists)" (#155 review).
    (
        Refusal::PushRejected,
        &[PUSH],
        &["(non-fast-forward)", "(fetch first)"],
    ),
    // stdout of the merge or rebase: "CONFLICT (content): Merge conflict in
    // <path>".
    (Refusal::Conflicts, &[PULL], &["CONFLICT ("]),
    // "error: Your local changes to the following files would be
    // overwritten by merge:", "The following untracked working tree files
    // would be overwritten by merge:", "error: cannot pull with rebase: You
    // have unstaged changes.".
    (
        Refusal::LocalChanges,
        &[PULL],
        &["would be overwritten by merge", "cannot pull with rebase"],
    ),
    // git 2.33 and later with no `pull.rebase`: "fatal: Need to specify how
    // to reconcile divergent branches."; `pull.ff=only`: "fatal: Not
    // possible to fast-forward, aborting.".
    (
        Refusal::Diverged,
        &[PULL],
        &[
            "Need to specify how to reconcile divergent branches",
            "Not possible to fast-forward",
        ],
    ),
    // "There is no tracking information for the current branch."
    (
        Refusal::NoUpstream,
        &[PULL],
        &["There is no tracking information for the current branch"],
    ),
];

/// The known reason of a failed remote `command`, from its stdout and the
/// text lines of its stderr. `None`: an error that the UI shows with git's
/// text only.
pub(crate) fn remote_refusal(command: &'static str, stdout: &str, stderr: &str) -> Option<Refusal> {
    let local: Vec<&str> = stderr
        .lines()
        .filter(|line| !line.starts_with(REMOTE_PREFIX))
        .collect();
    if local.iter().any(|line| line.contains(HOST_KEY_CHANGED)) {
        return None;
    }
    REMOTE_REFUSALS
        .iter()
        .filter(|(_, commands, _)| commands.contains(&command))
        .find(|(reason, _, parts)| {
            parts.iter().any(|part| {
                local.iter().any(|line| line.contains(part))
                    || (*reason == Refusal::Conflicts && stdout.contains(part))
            })
        })
        .map(|(reason, _, _)| *reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remotes(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_first_push_remote_follows_the_config_then_the_remotes() {
        let some = |name: &str| Some(name.to_owned());
        let two = remotes(&["fork", "upstream"]);
        assert_eq!(
            push_remote(some("fork"), some("upstream"), &two),
            Ok("fork".into())
        );
        assert_eq!(
            push_remote(None, some("upstream"), &two),
            Ok("upstream".into())
        );
        assert_eq!(
            push_remote(None, None, &remotes(&["only"])),
            Ok("only".into())
        );
        assert_eq!(
            push_remote(None, None, &remotes(&["fork", "origin"])),
            Ok("origin".into())
        );
        let err = push_remote(None, None, &two).unwrap_err();
        assert!(err.contains("fork, upstream"), "{err}");
        assert!(push_remote(None, None, &[]).is_err());
        assert!(push_remote(some("--receive-pack=x"), None, &two).is_err());
    }

    #[test]
    fn known_remote_errors() {
        let cases = [
            (
                FETCH,
                "",
                "fatal: Unable to create '/r/.git/index.lock': File exists.",
                Refusal::Locked,
            ),
            (
                PULL,
                "",
                "No ED25519 host key is known for example.com and you have requested strict checking.\nHost key verification failed.\nfatal: Could not read from remote repository.",
                Refusal::HostKeyUnknown,
            ),
            (
                PUSH,
                "",
                "git@example.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                Refusal::AuthFailed,
            ),
            (
                FETCH,
                "",
                "fatal: could not read Username for 'https://example.com': terminal prompts disabled",
                Refusal::AuthFailed,
            ),
            (
                FETCH,
                "",
                "fatal: Authentication failed for 'https://example.com/r.git/'",
                Refusal::AuthFailed,
            ),
            (
                FETCH,
                "",
                "fatal: '/tmp/gone' does not appear to be a git repository\nfatal: Could not read from remote repository.",
                Refusal::RemoteNotFound,
            ),
            (
                FETCH,
                "",
                "fatal: repository 'https://example.com/r.git/' not found",
                Refusal::RemoteNotFound,
            ),
            (
                PUSH,
                "",
                "ERROR: Repository not found.\nfatal: Could not read from remote repository.",
                Refusal::RemoteNotFound,
            ),
            (
                PUSH,
                "",
                "To /tmp/origin\n ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs to '/tmp/origin'",
                Refusal::PushRejected,
            ),
            (
                PULL,
                "Auto-merging a.md\nCONFLICT (content): Merge conflict in a.md\nAutomatic merge failed; fix conflicts and then commit the result.",
                "",
                Refusal::Conflicts,
            ),
            (
                PULL,
                "",
                "error: Your local changes to the following files would be overwritten by merge:\n\ta.md",
                Refusal::LocalChanges,
            ),
            (
                PULL,
                "",
                "error: cannot pull with rebase: You have unstaged changes.",
                Refusal::LocalChanges,
            ),
            (
                PULL,
                "",
                "fatal: Need to specify how to reconcile divergent branches.",
                Refusal::Diverged,
            ),
            (
                PULL,
                "",
                "fatal: Not possible to fast-forward, aborting.",
                Refusal::Diverged,
            ),
            (
                PULL,
                "",
                "There is no tracking information for the current branch.",
                Refusal::NoUpstream,
            ),
        ];
        for (command, stdout, stderr, reason) in cases {
            assert_eq!(
                remote_refusal(command, stdout, stderr),
                Some(reason),
                "{stderr}{stdout}"
            );
        }
    }

    #[test]
    fn reasons_only_come_from_their_commands_and_outputs() {
        // A pre-push hook that prints a merge conflict, or a fetch with a
        // rejected ref: not reasons of these commands.
        assert_eq!(remote_refusal(PUSH, "", "CONFLICT (content): x"), None);
        assert_eq!(remote_refusal(FETCH, "", " ! [rejected]  x -> x"), None);
        // Only a conflict is read from stdout.
        assert_eq!(
            remote_refusal(
                PULL,
                "There is no tracking information for the current branch",
                ""
            ),
            None
        );
        assert_eq!(remote_refusal(PUSH, "", "error: some other failure"), None);
        // Text of a server hook, after "remote: ".
        assert_eq!(
            remote_refusal(
                PUSH,
                "",
                "remote: branch 'x' not found\nremote: Permission denied (policy)\n \
                 ! [remote rejected] main -> main (pre-receive hook declined)"
            ),
            None
        );
        // A tag that exists: pulling does not help.
        assert_eq!(
            remote_refusal(PUSH, "", " ! [rejected]        v1 -> v1 (already exists)"),
            None
        );
        // A changed host key: no hint to accept it.
        assert_eq!(
            remote_refusal(
                FETCH,
                "",
                "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
                 @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
                 Host key for example.com has changed and you have requested strict checking.\n\
                 Host key verification failed."
            ),
            None
        );
    }
}
