//! The rules for each git command (TDD §10.3).

use std::{
    ffi::{OsStr, OsString},
    io::{self, Read as _, Write as _},
    panic::{self, AssertUnwindSafe},
    path::Path,
    process::{Child, Command, ExitStatus, Output, Stdio},
};

use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

use crate::{
    CancelHandle, GitError, GitProgress, Refusal,
    cancel::SpawnError,
    progress::{ProgressReader, parse_line},
    remote::remote_refusal,
    write::refusal,
};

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
pub(crate) const ADD: &str = "add";
pub(crate) const RESET: &str = "reset";
pub(crate) const RESTORE: &str = "restore";
pub(crate) const COMMIT: &str = "commit";
pub(crate) const LOG: &str = "log";
pub(crate) const FOR_EACH_REF: &str = "for-each-ref";
pub(crate) const SWITCH: &str = "switch";
pub(crate) const BRANCH: &str = "branch";
pub(crate) const FETCH: &str = "fetch";
pub(crate) const PULL: &str = "pull";
pub(crate) const PUSH: &str = "push";
pub(crate) const CONFIG: &str = "config";
pub(crate) const REMOTE: &str = "remote";
pub(crate) const SYMBOLIC_REF: &str = "symbolic-ref";
pub(crate) const MERGE: &str = "merge";
pub(crate) const REBASE: &str = "rebase";

/// The size of each read of the stderr of a remote command.
const STDERR_CHUNK: usize = 8 * 1024;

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

/// Environment of write commands only (TDD §10.3): paths are literal (a
/// file named `*.md` or `:(glob)x` is not a pattern), and no command opens
/// an editor (`:` is the shell's "do nothing" command; the app has no
/// terminal).
const WRITE_ENV: &[(&str, &str)] = &[("GIT_LITERAL_PATHSPECS", "1"), ("GIT_EDITOR", ":")];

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

/// A write command: as [`read_command`], but without
/// `GIT_OPTIONAL_LOCKS=0` (a write takes the locks it needs) and with
/// [`WRITE_ENV`]. Stdin is empty unless [`run_write`] gets an input.
pub(crate) fn write_command<I, S>(git: &Path, dir: &Path, args: I) -> Command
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
        .envs(WRITE_ENV.iter().copied())
        .stdin(Stdio::null());
    command
}

/// Add `env` (extra variables of the backend) to `command`.
pub(crate) fn with_env(mut command: Command, env: &[(OsString, OsString)]) -> Command {
    command.envs(env.iter().map(|(name, value)| (name, value)));
    command
}

/// Run the write `command` to its end, with `input` on its stdin (then
/// closed), and give its stdout. A known failure is
/// [`GitError::Refused`]; another one is [`GitError::Failed`].
pub(crate) fn run_write(
    name: &'static str,
    mut command: Command,
    input: Option<&[u8]>,
) -> Result<Vec<u8>, GitError> {
    let io_error = |source| GitError::Io {
        command: name,
        source,
    };
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io_error)?;
    let stdin = child.stdin.take();
    // Write the input on another thread: git can fill its output pipes
    // before it reads all of it.
    let Output {
        status,
        stdout,
        stderr,
    } = std::thread::scope(|scope| {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            scope.spawn(move || {
                // A git that stops early closes the pipe: its exit status
                // and stderr tell why.
                let _ = stdin.write_all(input);
            });
        }
        child.wait_with_output()
    })
    .map_err(io_error)?;
    if status.success() {
        return Ok(stdout);
    }
    let stdout = String::from_utf8_lossy(&stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&stderr).trim().to_owned();
    match refusal(name, status.code(), &stdout, &stderr) {
        Some(reason) => Err(refused(name, reason, &stderr, &stdout)),
        None => Err(GitError::Failed {
            command: name,
            status: status.to_string(),
            stderr: if stderr.is_empty() { stdout } else { stderr },
        }),
    }
}

/// Run the remote `command` (`fetch`, `pull`, `push`) to its end, or until
/// `cancel` stops it (TDD §10.3, issue #147). It runs in a process group of
/// its own (see [`CancelHandle`]). Stdin is empty. Each stderr line goes to
/// `progress` on the calling thread, as a phase or as text; the text lines
/// (not the phases) and stdout are the message of an error. Gives stdout.
pub(crate) fn run_remote(
    name: &'static str,
    mut command: Command,
    progress: &mut dyn FnMut(GitProgress),
    cancel: &CancelHandle,
) -> Result<String, GitError> {
    let io_error = |source| GitError::Io {
        command: name,
        source,
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cancel.spawn(&mut command) {
        Ok(child) => child,
        Err(SpawnError::Cancelled) => return Err(GitError::Cancelled),
        Err(SpawnError::Io(source)) => return Err(io_error(source)),
    };
    let mut text = Vec::new();
    let (stdout, read) = {
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        // stdout on another thread: git can fill one pipe while this
        // thread waits on the other.
        std::thread::scope(|scope| {
            let stdout = scope.spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut stdout) = stdout {
                    stdout.read_to_end(&mut bytes)?;
                }
                io::Result::Ok(bytes)
            });
            // A panic of the callback: kill git before the scope waits for
            // the stdout thread (git could wait for a reader of stderr),
            // then reap it, then go on with the panic (#155 review).
            let read = panic::catch_unwind(AssertUnwindSafe(|| {
                stderr.map_or(Ok(()), |stderr| {
                    read_progress(stderr, &mut |line| {
                        if let Some(line) = parse_line(line) {
                            if let GitProgress::Text(text_line) = &line {
                                text.push(text_line.clone());
                            }
                            progress(line);
                        }
                    })
                })
            }));
            if read.is_err() {
                cancel.kill();
            }
            (stdout.join().unwrap_or_else(|_| Ok(Vec::new())), read)
        })
    };
    let status = wait_remote(&mut child, cancel);
    let read = read.unwrap_or_else(|payload| panic::resume_unwind(payload));
    let status = status.map_err(io_error)?;
    if status.success() {
        let stdout = stdout.map_err(io_error)?;
        read.map_err(io_error)?;
        return Ok(String::from_utf8_lossy(&stdout).trim().to_owned());
    }
    if cancel.is_cancelled() {
        return Err(GitError::Cancelled);
    }
    let stdout = String::from_utf8_lossy(&stdout.map_err(io_error)?)
        .trim()
        .to_owned();
    let stderr = text.join("\n");
    match remote_refusal(name, &stdout, &stderr) {
        Some(reason) => Err(refused(name, reason, &stderr, &stdout)),
        None => Err(GitError::Failed {
            command: name,
            status: status.to_string(),
            stderr: if stderr.is_empty() { stdout } else { stderr },
        }),
    }
}

/// Read `stderr` to its end and give each line to `line`.
fn read_progress(mut stderr: impl io::Read, line: &mut impl FnMut(&str)) -> io::Result<()> {
    let mut reader = ProgressReader::default();
    let mut chunk = vec![0; STDERR_CHUNK];
    loop {
        match stderr.read(&mut chunk) {
            Ok(0) => break,
            Ok(len) => reader.push(&chunk[..len], line),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => {
                reader.finish(line);
                return Err(err);
            }
        }
    }
    reader.finish(line);
    Ok(())
}

/// Wait for the main process of a remote command. First a wait that does
/// not reap it: until it is reaped no other process gets its id, so the
/// cancel handle can still signal its group. Then tell the handle, then
/// reap.
fn wait_remote(child: &mut Child, cancel: &CancelHandle) -> io::Result<ExitStatus> {
    let pid = Pid::from_child(child);
    loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        ) {
            Err(rustix::io::Errno::INTR) => {}
            Ok(_) => break,
            // Should not happen; `child.wait` still reaps the process.
            Err(err) => {
                tracing::warn!(%err, "waitid for a remote git command");
                break;
            }
        }
    }
    cancel.ended();
    child.wait()
}

/// A [`GitError::Refused`] with git's text: stderr, then stdout.
pub(crate) fn refused(name: &'static str, reason: Refusal, stderr: &str, stdout: &str) -> GitError {
    let message = [stderr, stdout]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    GitError::Refused {
        command: name,
        reason,
        message,
    }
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

/// Run `command` as [`run`], but exit status `missing` (`git config --get`
/// of a key that is not set, `symbolic-ref -q` of a detached `HEAD`) is
/// `None`. Their fatal errors end with another status (128). stderr is not
/// checked: a wrapper such as Apple's `/usr/bin/git` can write a warning
/// there.
pub(crate) fn run_optional(
    name: &'static str,
    mut command: Command,
    missing: i32,
) -> Result<Option<Vec<u8>>, GitError> {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().map_err(|source| GitError::Io {
        command: name,
        source,
    })?;
    if status.success() {
        Ok(Some(stdout))
    } else if status.code() == Some(missing) {
        Ok(None)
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

    #[test]
    fn write_commands_take_locks_use_literal_paths_and_open_no_editor() {
        let command = write_command(Path::new("git"), Path::new("/w"), [ADD]);
        let envs: Vec<_> = command.get_envs().collect();
        for name in REPO_LOCAL_ENV {
            assert!(
                envs.contains(&(OsStr::new(name), None)),
                "{name} not removed"
            );
        }
        assert!(!envs.iter().any(|(name, _)| *name == "GIT_OPTIONAL_LOCKS"));
        for (name, value) in WRITE_ENV.iter().chain(ENV) {
            assert!(envs.contains(&(OsStr::new(name), Some(OsStr::new(value)))));
        }
    }
}
