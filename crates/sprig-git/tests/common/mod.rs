//! Temp repositories made by the real `git` (TDD §13.4).
//!
//! The git on `PATH` makes the repositories and is the git under test. The
//! CI job for git 2.30 puts that git first on `PATH`.

#![allow(dead_code)]

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use sprig_git::{CliGitBackend, GitExe, REPO_LOCAL_ENV, RepoId};
use tempfile::TempDir;

/// The email of the author and committer of all test commits (for
/// example, the principal of a test signing key).
pub const TEST_EMAIL: &str = "test@example.invalid";

/// The fixed author and committer of all test commits.
const IDENTITY: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", TEST_EMAIL),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", TEST_EMAIL),
];

/// The fixed time of all test commits (with [`IDENTITY`], commit ids are
/// the same on each run), no system config, and English messages.
const ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
    // No system or user config: the same repositories on each machine.
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("LC_ALL", "C"),
];

/// Config for each setup command: the default branch name (the default
/// changed between git versions), no signing, and local submodule URLs
/// (refused by default since git 2.38.1).
const CONFIG: &[&str] = &[
    "-c",
    "init.defaultBranch=main",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "protocol.file.allow=always",
];

/// The git on `PATH` (looked up once).
pub fn git_exe() -> GitExe {
    static GIT: OnceLock<GitExe> = OnceLock::new();
    GIT.get_or_init(find_on_path).clone()
}

fn find_on_path() -> GitExe {
    let path = std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("git"))
                .find(|git| git.is_file())
        })
        .expect("git on PATH");
    GitExe::probe(&path).expect("git --version")
}

/// A temp folder for repositories. Its path has symbolic links resolved,
/// as git gives paths (`/var` is a link to `/private/var` on macOS).
pub struct Sandbox {
    dir: TempDir,
    root: PathBuf,
    /// The fake home folder: no user config.
    home: PathBuf,
}

impl Sandbox {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        std::fs::create_dir(&home).unwrap();
        Self { dir, root, home }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// The fake home folder of the git commands.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The backend under test, with the environment of the setup commands:
    /// the sandbox's home folder (no user config), no system config, the
    /// fixed author and time.
    pub fn backend(&self) -> CliGitBackend {
        IDENTITY
            .iter()
            .fold(self.backend_without_identity(), |backend, (name, value)| {
                backend.with_env(name, value)
            })
    }

    /// As [`backend`](Self::backend), but with no author or committer.
    pub fn backend_without_identity(&self) -> CliGitBackend {
        ENV.iter()
            .fold(CliGitBackend::new(git_exe()), |backend, (name, value)| {
                backend.with_env(name, value)
            })
            .with_env("HOME", &self.home)
            .with_env("XDG_CONFIG_HOME", &self.home)
    }

    /// `git init` a new repository at `relative`.
    pub fn init(&self, relative: &str) -> TestRepo {
        let root = self.path(relative);
        std::fs::create_dir_all(&root).unwrap();
        let repo = TestRepo {
            root,
            home: self.home.clone(),
        };
        repo.git(["init", "-q"]);
        repo
    }

    /// `git init --bare` at `relative`.
    pub fn init_bare(&self, relative: &str) -> PathBuf {
        let path = self.path(relative);
        self.git_in(
            &self.root,
            ["init", "-q", "--bare"]
                .map(OsStr::new)
                .into_iter()
                .chain([path.as_os_str()]),
        );
        path
    }

    /// `git clone <from> <relative>`.
    pub fn clone(&self, from: &Path, relative: &str) -> TestRepo {
        let root = self.path(relative);
        self.git_in(
            &self.root,
            ["clone", "-q"]
                .map(OsStr::new)
                .into_iter()
                .chain([from.as_os_str(), root.as_os_str()]),
        );
        TestRepo {
            root,
            home: self.home.clone(),
        }
    }

    fn git_in<I, S>(&self, dir: &Path, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(&self.home, dir, args);
    }
}

/// A repository made for a test.
pub struct TestRepo {
    pub root: PathBuf,
    home: PathBuf,
}

impl TestRepo {
    pub fn id(&self) -> RepoId {
        RepoId::new(&self.root)
    }

    /// Write `content` to `relative` (folders made as needed).
    pub fn write(&self, relative: &str, content: impl AsRef<[u8]>) -> &Self {
        let path = self.root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
        self
    }

    pub fn remove(&self, relative: &str) -> &Self {
        std::fs::remove_file(self.root.join(relative)).unwrap();
        self
    }

    /// Run git in the repository; panics if it fails. Gives stdout.
    pub fn git<I, S>(&self, args: I) -> String
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        run_git(&self.home, &self.root, args)
    }

    /// Run git in the repository; gives whether it succeeded (for a merge
    /// with conflicts).
    pub fn git_may_fail<I, S>(&self, args: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        command(&self.home, &self.root, args)
            .output()
            .unwrap()
            .status
            .success()
    }

    /// `git add -A` and `git commit -m <message>`.
    pub fn commit_all(&self, message: &str) -> &Self {
        self.git(["add", "-A"]);
        self.git(["commit", "-q", "-m", message]);
        self
    }
}

fn command<I, S>(home: &Path, dir: &Path, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(git_exe().path);
    // As the backend: a git hook that runs the tests must not choose the
    // repository.
    for name in REPO_LOCAL_ENV {
        command.env_remove(name);
    }
    command
        .arg("-C")
        .arg(dir)
        .args(CONFIG)
        .args(args)
        .envs(IDENTITY.iter().copied())
        .envs(ENV.iter().copied())
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home);
    command
}

fn run_git<I, S>(home: &Path, dir: &Path, args: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = command(home, dir, args).output().unwrap();
    assert!(
        output.status.success(),
        "git failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The backend under test.
pub fn backend() -> CliGitBackend {
    CliGitBackend::new(git_exe())
}
