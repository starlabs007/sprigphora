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

/// Environment of every git command: English messages in a stable form,
/// and never a prompt for a user name or password (the app has no terminal).
const ENV: &[(&str, &str)] = &[("LC_ALL", "C"), ("GIT_TERMINAL_PROMPT", "0")];

/// Environment of read commands only: `status` does not take
/// `index.lock` to refresh the index, so it does not fight with a git
/// command that the user runs at the same time.
const READ_ENV: &[(&str, &str)] = &[("GIT_OPTIONAL_LOCKS", "0")];

/// A read command: `git -C <dir> <global args> <args>`, with the
/// environment of TDD §10.3. The rest of the environment is inherited (SSH
/// agent, credential helpers). Stdin is empty.
pub(crate) fn read_command<I, S>(git: &Path, dir: &Path, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(git);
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
