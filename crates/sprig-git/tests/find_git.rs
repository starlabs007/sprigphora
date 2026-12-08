//! `find_git` with fake programs: a missing git, a git below 2.30, the
//! `git.path` setting, the login shell and the Command Line Tools check
//! (TDD §10.2, issue #121).

use std::{
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use sprig_git::{FindOptions, GitUnavailable, GitVersion, MIN_GIT_VERSION, find_git};
use tempfile::TempDir;

/// Tests write programs and run them. On Linux, a program that is run
/// while another thread has it open for writing (a fork in between) fails
/// with "text file busy", so these tests run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

/// The login shell timeout of the tests: short, so the slow-shell test is
/// fast.
const TEST_SHELL_TIMEOUT: Duration = Duration::from_millis(300);
/// How long the slow shell sleeps: well over the timeout.
const SLOW_SHELL_SECS: u32 = 5;

struct Fakes {
    dir: TempDir,
}

impl Fakes {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A program `name` that runs `body` with `/bin/sh`.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A git that prints `git version <version>`.
    fn git(&self, name: &str, version: &str) -> PathBuf {
        self.script(name, &format!("echo 'git version {version}'"))
    }

    /// Options with no shell, no known paths, and a macOS git and
    /// `xcode-select` that do not exist.
    fn options(&self) -> FindOptions {
        FindOptions {
            setting: None,
            shell: None,
            shell_timeout: TEST_SHELL_TIMEOUT,
            known_paths: Vec::new(),
            system_git: self.path("usr-bin/git"),
            xcode_select: self.path("usr-bin/xcode-select"),
        }
    }
}

fn version(text: &str) -> GitVersion {
    GitVersion::parse(&format!("git version {text}")).unwrap()
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|err| err.into_inner())
}

#[test]
fn no_git_anywhere() {
    let _serial = lock();
    let fakes = Fakes::new();
    let mut options = fakes.options();
    options.known_paths = vec![fakes.path("none/git")];
    assert!(matches!(find_git(&options), Err(GitUnavailable::NotFound)));
}

#[test]
fn first_known_path_that_works_wins() {
    let _serial = lock();
    let fakes = Fakes::new();
    let broken = fakes.script("broken/git", "exit 1");
    let good = fakes.git("brew/git", "2.43.0");
    let later = fakes.git("local/git", "2.50.0");
    let mut options = fakes.options();
    options.known_paths = vec![fakes.path("none/git"), broken, good.clone(), later];
    let exe = find_git(&options).unwrap();
    assert_eq!(exe.path, good);
    assert_eq!(exe.version, version("2.43.0"));
}

#[test]
fn a_git_below_2_30_is_skipped_for_a_newer_one() {
    let _serial = lock();
    let fakes = Fakes::new();
    let old = fakes.git("old/git", "2.29.2");
    let new = fakes.git("new/git", "2.30.0");
    let mut options = fakes.options();
    options.known_paths = vec![old, new.clone()];
    let exe = find_git(&options).unwrap();
    assert_eq!(exe.path, new);
    assert_eq!(exe.version, MIN_GIT_VERSION);
}

#[test]
fn only_gits_below_2_30_give_too_old_with_the_first() {
    let _serial = lock();
    let fakes = Fakes::new();
    let first = fakes.git("first/git", "2.4.0");
    let second = fakes.git("second/git", "2.29.9");
    let mut options = fakes.options();
    options.known_paths = vec![first.clone(), second];
    match find_git(&options) {
        Err(GitUnavailable::TooOld { exe }) => {
            assert_eq!(exe.path, first);
            assert_eq!(exe.version, version("2.4.0"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_setting_overrides_all_and_has_no_fallback() {
    let _serial = lock();
    let fakes = Fakes::new();
    let known = fakes.git("known/git", "2.43.0");
    let chosen = fakes.git("chosen/git", "2.40.1");
    let mut options = fakes.options();
    options.known_paths = vec![known];

    options.setting = Some(chosen.clone());
    assert_eq!(find_git(&options).unwrap().path, chosen);

    options.setting = Some(fakes.git("old/git", "2.20.0"));
    assert!(matches!(
        find_git(&options),
        Err(GitUnavailable::TooOld { .. })
    ));

    let missing = fakes.path("missing/git");
    options.setting = Some(missing.clone());
    match find_git(&options) {
        Err(err @ GitUnavailable::Setting { .. }) => {
            assert!(err.to_string().contains("git.path"), "{err}");
            assert!(
                err.to_string().contains(&*missing.to_string_lossy()),
                "{err}"
            );
        }
        other => panic!("{other:?}"),
    }

    options.setting = Some(fakes.script("not-git", "echo 'hub version 2.14.2'"));
    assert!(matches!(
        find_git(&options),
        Err(GitUnavailable::Setting { .. })
    ));
}

#[test]
fn login_shell_path_comes_first() {
    let _serial = lock();
    let fakes = Fakes::new();
    let from_shell = fakes.git("shell-path/git", "2.45.0");
    let known = fakes.git("known/git", "2.43.0");
    // A profile that prints other lines first, and an alias line.
    let shell = fakes.script(
        "shell",
        &format!(
            "[ \"$1\" = -l ] && [ \"$2\" = -c ] || exit 9\n\
             echo 'Welcome!'\necho 'alias git=hub'\necho '{}'",
            from_shell.display()
        ),
    );
    let mut options = fakes.options();
    options.shell = Some(shell);
    options.known_paths = vec![known];
    assert_eq!(find_git(&options).unwrap().path, from_shell);
}

#[test]
fn a_slow_login_shell_is_stopped_at_the_timeout() {
    let _serial = lock();
    let fakes = Fakes::new();
    let from_shell = fakes.git("shell-path/git", "2.45.0");
    let known = fakes.git("known/git", "2.43.0");
    let shell = fakes.script(
        "slow-shell",
        &format!("sleep {SLOW_SHELL_SECS}\necho '{}'", from_shell.display()),
    );
    let mut options = fakes.options();
    options.shell = Some(shell);
    options.known_paths = vec![known.clone()];
    let start = Instant::now();
    assert_eq!(find_git(&options).unwrap().path, known);
    assert!(
        start.elapsed() < Duration::from_secs(SLOW_SHELL_SECS.into()),
        "{:?}",
        start.elapsed()
    );
}

/// A profile that starts a background job, which keeps the output open
/// after the shell ends: the path still counts, with no wait for the
/// timeout.
#[test]
fn a_background_job_of_the_profile_does_not_hide_the_path() {
    let _serial = lock();
    let fakes = Fakes::new();
    let from_shell = fakes.git("shell-path/git", "2.45.0");
    let shell = fakes.script(
        "shell",
        &format!("sleep {SLOW_SHELL_SECS} &\necho '{}'", from_shell.display()),
    );
    let mut options = fakes.options();
    options.shell = Some(shell);
    options.shell_timeout = Duration::from_secs(SLOW_SHELL_SECS.into());
    let start = Instant::now();
    assert_eq!(find_git(&options).unwrap().path, from_shell);
    assert!(
        start.elapsed() < Duration::from_secs(SLOW_SHELL_SECS.into()),
        "{:?}",
        start.elapsed()
    );
}

/// tcsh takes `-l` only as its only flag, and csh has no `command -v`.
#[test]
fn c_shells_are_skipped() {
    let _serial = lock();
    let fakes = Fakes::new();
    let from_shell = fakes.git("shell-path/git", "2.45.0");
    let known = fakes.git("known/git", "2.43.0");
    let tcsh = fakes.script("bin/tcsh", &format!("echo '{}'", from_shell.display()));
    let mut options = fakes.options();
    options.shell = Some(tcsh);
    options.known_paths = vec![known.clone()];
    assert_eq!(find_git(&options).unwrap().path, known);
}

#[test]
fn a_login_shell_that_does_not_start_is_skipped() {
    let _serial = lock();
    let fakes = Fakes::new();
    let known = fakes.git("known/git", "2.43.0");
    let mut options = fakes.options();
    options.shell = Some(fakes.path("no-such-shell"));
    options.known_paths = vec![known.clone()];
    assert_eq!(find_git(&options).unwrap().path, known);
}

/// The macOS git opens the install dialog without the Command Line Tools,
/// so it must not run then: the fake one writes a mark file when it runs.
#[test]
fn macos_git_runs_only_with_the_command_line_tools() {
    let _serial = lock();
    let fakes = Fakes::new();
    let ran = fakes.path("system-git-ran");
    let system_git = fakes.script(
        "usr-bin/git",
        &format!(
            "touch '{}'\necho 'git version 2.39.5 (Apple Git-154)'",
            ran.display()
        ),
    );
    let mut options = fakes.options();
    options.system_git = system_git.clone();

    // No xcode-select, or one that fails.
    assert!(matches!(
        find_git(&options),
        Err(GitUnavailable::NoCommandLineTools)
    ));
    fakes.script("usr-bin/xcode-select", "exit 2");
    assert!(matches!(
        find_git(&options),
        Err(GitUnavailable::NoCommandLineTools)
    ));
    assert!(!ran.exists(), "the macOS git ran");

    // The login shell can also give /usr/bin/git: same rule.
    options.shell = Some(fakes.script("shell", &format!("echo '{}'", system_git.display())));
    assert!(matches!(
        find_git(&options),
        Err(GitUnavailable::NoCommandLineTools)
    ));
    assert!(!ran.exists(), "the macOS git ran");

    fakes.script(
        "usr-bin/xcode-select",
        "echo /Library/Developer/CommandLineTools",
    );
    let exe = find_git(&options).unwrap();
    assert_eq!(exe.path, system_git);
    assert_eq!(exe.version, version("2.39.5"));
    assert!(ran.exists());
}
