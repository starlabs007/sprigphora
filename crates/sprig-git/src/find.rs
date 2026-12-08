//! Find the git program (TDD §10.2).
//!
//! macOS gives a GUI app a short `PATH`, so the app asks the login shell,
//! then tries the usual install places. `/usr/bin/git` runs only when the
//! Command Line Tools are installed: without them it opens the Apple
//! install dialog.

use crate::command::LOCALE_ENV;

use std::{
    fmt,
    fs::File,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

/// The oldest git that the parser supports (R-5). Older: git features off.
pub const MIN_GIT_VERSION: GitVersion = GitVersion {
    major: 2,
    minor: 30,
    patch: 0,
};

/// How long the login shell may take to print the git path. A slow shell
/// profile must not hold the git features back for long (TDD §10.2).
pub const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(2);

/// How often the app checks whether the login shell has ended: short
/// against the timeout, and a few checks for a fast shell.
const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Shells of the C shell family, by file name: they do not take the
/// arguments of the login shell step (TDD §10.2).
const C_SHELLS: &[&str] = &["csh", "tcsh"];

/// The name start of the login shell output file in the temp folder.
const SHELL_OUTPUT_PREFIX: &str = "sprigphora-git-path-";

/// The script that the login shell runs: the path of `git` on the user's
/// `PATH`.
const SHELL_SCRIPT: &str = "command -v git";

/// Install places to try after the login shell: Homebrew on Apple silicon,
/// then Homebrew on Intel and other installers.
const KNOWN_PATHS: &[&str] = &["/opt/homebrew/bin/git", "/usr/local/bin/git"];

/// The git of macOS. Without the Command Line Tools it is a stub that opens
/// the install dialog.
const SYSTEM_GIT: &str = "/usr/bin/git";

/// `xcode-select -p` fails when no developer tools are installed.
const XCODE_SELECT: &str = "/usr/bin/xcode-select";

/// The text before the version in the output of `git --version`.
const VERSION_PREFIX: &str = "git version ";

/// A git version: `2.43.0`. Extra parts (`.windows.1`, ` (Apple
/// Git-154)`) are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GitVersion {
    /// First number.
    pub major: u32,
    /// Second number.
    pub minor: u32,
    /// Third number; 0 when git gives only two.
    pub patch: u32,
}

impl GitVersion {
    /// The version in the output of `git --version`. `None` if the text
    /// has no version.
    pub fn parse(output: &str) -> Option<Self> {
        let rest = output.trim().strip_prefix(VERSION_PREFIX)?;
        let word = rest.split_whitespace().next()?;
        let mut numbers = word.split('.').map(leading_number);
        let major = numbers.next()??;
        let minor = numbers.next()??;
        let patch = numbers.next().flatten().unwrap_or(0);
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

/// The number at the start of `part` (`0-rc1` → 0). `None` if it does not
/// start with a digit.
fn leading_number(part: &str) -> Option<u32> {
    let end = part
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(part.len());
    part[..end].parse().ok()
}

impl fmt::Display for GitVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A git program and its version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitExe {
    /// The program.
    pub path: PathBuf,
    /// Its version, from `git --version`.
    pub version: GitVersion,
}

impl GitExe {
    /// Run `<path> --version` and read the version.
    pub fn probe(path: &Path) -> Result<Self, ProbeError> {
        let output = Command::new(path)
            .arg("--version")
            .env(LOCALE_ENV.0, LOCALE_ENV.1)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(ProbeError::Run)?;
        if !output.status.success() {
            return Err(ProbeError::Failed(output.status.to_string()));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        match GitVersion::parse(&text) {
            Some(version) => Ok(Self {
                path: path.to_path_buf(),
                version,
            }),
            None => Err(ProbeError::Version(text.trim().to_owned())),
        }
    }

    /// Whether the parser supports this version ([`MIN_GIT_VERSION`]).
    pub fn is_supported(&self) -> bool {
        self.version >= MIN_GIT_VERSION
    }
}

/// `git --version` did not give a version.
#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    /// The program did not start.
    #[error("cannot run it: {0}")]
    Run(io::Error),
    /// The program ended with an error.
    #[error("`--version` failed ({0})")]
    Failed(String),
    /// The output has no version.
    #[error("`--version` gave no version: {0:?}")]
    Version(String),
}

/// Why the git features are off. The Git panel shows it (issue #121 Q3).
#[derive(Debug, thiserror::Error)]
pub enum GitUnavailable {
    /// No git in the login shell `PATH` or in the usual places.
    #[error("git was not found. Install git, or set \"git.path\" in the settings.")]
    NotFound,
    /// The only git is the macOS one, and the Command Line Tools are not
    /// installed.
    #[error(
        "git needs the Xcode Command Line Tools. Install them with \
         `xcode-select --install`, or set \"git.path\" in the settings."
    )]
    NoCommandLineTools,
    /// The git of the `git.path` setting does not work.
    #[error("the git of the \"git.path\" setting ({}) {source}", path.display())]
    Setting {
        /// The value of the setting.
        path: PathBuf,
        /// What went wrong.
        source: ProbeError,
    },
    /// All gits found are older than [`MIN_GIT_VERSION`].
    #[error(
        "git {} ({}) is too old. Sprigphora needs git {MIN_GIT_VERSION} or later.",
        exe.version, exe.path.display()
    )]
    TooOld {
        /// The first git found.
        exe: GitExe,
    },
}

/// Where [`find_git`] looks. [`FindOptions::new`] gives the places of TDD
/// §10.2; tests change them.
#[derive(Clone, Debug)]
pub struct FindOptions {
    /// The `git.path` setting. When set, only this git is used.
    pub setting: Option<PathBuf>,
    /// The login shell (`$SHELL`). `None`: no shell step.
    pub shell: Option<PathBuf>,
    /// How long the login shell may take.
    pub shell_timeout: Duration,
    /// Places to try after the shell, in order.
    pub known_paths: Vec<PathBuf>,
    /// The macOS git, tried last and only when `xcode_select -p` succeeds.
    pub system_git: PathBuf,
    /// The `xcode-select` program.
    pub xcode_select: PathBuf,
}

impl FindOptions {
    /// The places of TDD §10.2, with the `git.path` setting.
    pub fn new(setting: Option<PathBuf>) -> Self {
        Self {
            setting,
            shell: std::env::var_os("SHELL").map(PathBuf::from),
            shell_timeout: LOGIN_SHELL_TIMEOUT,
            known_paths: KNOWN_PATHS.iter().map(PathBuf::from).collect(),
            system_git: PathBuf::from(SYSTEM_GIT),
            xcode_select: PathBuf::from(XCODE_SELECT),
        }
    }
}

/// Find a git that the app can use. This blocks (the login shell, up to
/// [`FindOptions::shell_timeout`]), so run it on the background executor.
///
/// With `git.path` set, only that git counts. Else the first git of
/// version [`MIN_GIT_VERSION`] or later wins, in this order: the login
/// shell's `command -v git`, the known paths, the macOS git. If all gits
/// found are older, the first one is the reason.
pub fn find_git(options: &FindOptions) -> Result<GitExe, GitUnavailable> {
    if let Some(path) = &options.setting {
        return match GitExe::probe(path) {
            Ok(exe) if exe.is_supported() => Ok(exe),
            Ok(exe) => Err(GitUnavailable::TooOld { exe }),
            Err(source) => Err(GitUnavailable::Setting {
                path: path.clone(),
                source,
            }),
        };
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(shell) = &options.shell {
        candidates.extend(shell_git(shell, options.shell_timeout));
    }
    candidates.extend(options.known_paths.iter().cloned());
    candidates.push(options.system_git.clone());

    let mut first_old: Option<GitExe> = None;
    let mut tools_missing = false;
    let mut tools_checked: Option<bool> = None;
    let mut tried: Vec<&Path> = Vec::new();
    for candidate in &candidates {
        if tried.contains(&candidate.as_path()) {
            continue;
        }
        tried.push(candidate);
        if !candidate.is_file() {
            continue;
        }
        if *candidate == options.system_git {
            let installed =
                *tools_checked.get_or_insert_with(|| tools_installed(&options.xcode_select));
            if !installed {
                tracing::info!(path = %candidate.display(), "no Command Line Tools: git not run");
                tools_missing = true;
                continue;
            }
        }
        match GitExe::probe(candidate) {
            Ok(exe) if exe.is_supported() => {
                tracing::info!(path = %exe.path.display(), version = %exe.version, "git found");
                return Ok(exe);
            }
            Ok(exe) => {
                tracing::info!(path = %exe.path.display(), version = %exe.version, "git too old");
                first_old.get_or_insert(exe);
            }
            Err(err) => tracing::info!(path = %candidate.display(), %err, "git does not run"),
        }
    }
    match first_old {
        Some(exe) => Err(GitUnavailable::TooOld { exe }),
        None if tools_missing => Err(GitUnavailable::NoCommandLineTools),
        None => Err(GitUnavailable::NotFound),
    }
}

/// The git path that the login shell prints, if the shell ends before the
/// timeout. Profile scripts may print other lines; the last absolute path
/// counts (an alias definition is not a path).
///
/// The shell writes to a temp file, not a pipe: a background job that the
/// profile starts keeps a pipe open after the shell ends, so the read would
/// wait for the timeout and lose the path.
fn shell_git(shell: &Path, timeout: Duration) -> Option<PathBuf> {
    let name = shell.file_name().and_then(|name| name.to_str());
    if name.is_some_and(|name| C_SHELLS.contains(&name)) {
        // `-l` must be the only flag of tcsh, and csh has no `command -v`.
        tracing::info!(shell = %shell.display(), "C shell: login shell step skipped");
        return None;
    }
    let output = ShellOutput::create()
        .inspect_err(|err| tracing::info!(%err, "no temp file for the login shell"))
        .ok()?;
    let mut child = Command::new(shell)
        .args(["-l", "-c", SHELL_SCRIPT])
        .stdin(Stdio::null())
        .stdout(output.file.try_clone().ok()?)
        .stderr(Stdio::null())
        .spawn()
        .inspect_err(
            |err| tracing::info!(shell = %shell.display(), %err, "login shell did not start"),
        )
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(SHELL_POLL_INTERVAL),
            Ok(None) => {
                tracing::info!(
                    timeout_ms = timeout.as_millis(),
                    "login shell too slow: skipped"
                );
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Err(err) => {
                tracing::info!(%err, "login shell wait failed");
                let _ = child.kill();
                return None;
            }
        }
    }
    let bytes = std::fs::read(&output.path)
        .inspect_err(|err| tracing::info!(%err, "login shell output not read"))
        .ok()?;
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .rfind(|line| line.starts_with('/'))
        .map(PathBuf::from)
}

/// The temp file of the login shell output. Dropping it deletes the file.
struct ShellOutput {
    path: PathBuf,
    file: File,
}

impl ShellOutput {
    /// A new file in the temp folder, with a name that no other process or
    /// call uses (process id and a counter).
    fn create() -> io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "{SHELL_OUTPUT_PREFIX}{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let file = File::options().write(true).create_new(true).open(&path)?;
        Ok(Self { path, file })
    }
}

impl Drop for ShellOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Whether `xcode-select -p` succeeds: the Command Line Tools (or Xcode)
/// are installed.
fn tools_installed(xcode_select: &Path) -> bool {
    Command::new(xcode_select)
        .arg("-p")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_of_known_builds() {
        let cases = [
            ("git version 2.43.0\n", (2, 43, 0)),
            ("git version 2.54.0 (Apple Git-157)\n", (2, 54, 0)),
            ("git version 2.41.0.windows.1", (2, 41, 0)),
            ("git version 2.45.0-rc1", (2, 45, 0)),
            ("git version 2.30", (2, 30, 0)),
            ("git version 2.4.0", (2, 4, 0)),
        ];
        for (text, (major, minor, patch)) in cases {
            assert_eq!(
                GitVersion::parse(text),
                Some(GitVersion {
                    major,
                    minor,
                    patch
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn text_with_no_version() {
        for text in ["", "git version", "hub version 2.14.2", "git version x.y"] {
            assert_eq!(GitVersion::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn version_order() {
        let v = |major, minor, patch| GitVersion {
            major,
            minor,
            patch,
        };
        assert!(v(2, 29, 9) < MIN_GIT_VERSION);
        assert!(v(2, 4, 0) < MIN_GIT_VERSION);
        assert!(v(2, 30, 0) >= MIN_GIT_VERSION);
        assert!(v(3, 0, 0) > MIN_GIT_VERSION);
    }
}
