//! The rules for each git command (TDD §10.3).

use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Output, Stdio},
};

use crate::GitError;

/// Options before the subcommand of every git command: no pager, no
/// colors, and paths as raw bytes (no quotes, no octal escapes).
const GLOBAL_ARGS: &[&str] = &[
    "--no-pager",
    "-c",
    "color.ui=false",
    "-c",
    "core.quotepath=false",
];

/// The git subcommands that the backend runs, also the names in errors.
pub(crate) const REV_PARSE: &str = "rev-parse";
pub(crate) const STATUS: &str = "status";
pub(crate) const CAT_FILE: &str = "cat-file";

/// English messages in a stable form, for the parsers and the error
/// checks.
pub(crate) const LOCALE_ENV: (&str, &str) = ("LC_ALL", "C");

/// Environment of every git command: [`LOCALE_ENV`], and never a prompt
/// for a user name or password (the app has no terminal).
const ENV: &[(&str, &str)] = &[LOCALE_ENV, ("GIT_TERMINAL_PROMPT", "0")];

/// Environment of read commands only: `status` does not take
/// `index.lock` to refresh the index, so it does not fight with a git
/// command that the user runs at the same time.
const READ_ENV: &[(&str, &str)] = &[("GIT_OPTIONAL_LOCKS", "0")];

/// Variables that choose a repository, an index or an object store, or
/// pass config from a parent git: the union of `git rev-parse
/// --local-env-vars` of git 2.30.0 to 2.56.1. git sets them for hooks and
/// aliases; if the app or a test starts from one, they would win over
/// `-C <repo>`. So every command removes them (`GIT_CONFIG_COUNT` also
/// turns off `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>`).
pub const REPO_LOCAL_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// A read command: `git -C <dir> <global args> <args>`, with the
/// environment of TDD §10.3, and without [`REPO_LOCAL_ENV`]. The rest of
/// the environment is inherited (SSH agent, credential helpers). Stdin is
/// empty.
pub(crate) fn read_command<I, S>(git: &Path, dir: &Path, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(git);
    for name in REPO_LOCAL_ENV {
        command.env_remove(name);
    }
    command
        .arg("-C")
        .arg(dir)
        .args(GLOBAL_ARGS)
        .args(args)
        .envs(ENV.iter().copied())
        .envs(READ_ENV.iter().copied())
        .stdin(Stdio::null());
    command
}

/// Run `command` to its end and give its stdout. An exit status other
/// than 0 is [`GitError::Failed`] with the stderr text.
pub(crate) fn run(name: &'static str, mut command: Command) -> Result<Vec<u8>, GitError> {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().map_err(|source| GitError::Io {
        command: name,
        source,
    })?;
    if status.success() {
        Ok(stdout)
    } else {
        Err(GitError::Failed {
            command: name,
            status: status.to_string(),
            stderr: String::from_utf8_lossy(&stderr).trim().to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn read_commands_remove_the_repository_variables() {
        let command = read_command(Path::new("git"), Path::new("/w"), [STATUS]);
        let envs: Vec<_> = command.get_envs().collect();
        for name in REPO_LOCAL_ENV {
            assert!(
                envs.contains(&(OsStr::new(name), None)),
                "{name} not removed"
            );
        }
        assert!(envs.contains(&(OsStr::new("GIT_OPTIONAL_LOCKS"), Some(OsStr::new("0")))));
    }
}
