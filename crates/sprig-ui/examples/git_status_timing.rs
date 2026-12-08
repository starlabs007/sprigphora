//! Measures the git status refresh on a large repository (P-7, #123).
//!
//! A temp repository with 100,000 committed files (100 folders of 1,000
//! files). Then, for a clean work tree, 100 changed files and 10,000
//! changed files: the time of `git status` and of the badges and dots
//! ([`RepoMarks`]), which both run on the background executor, and of the
//! work the UI thread does (swap the new status in, look up the badges of
//! the visible rows). Also the walk that finds nested repositories (once
//! per workspace, and after a `.git` comes or goes).
//!
//! ```text
//! cargo run --release -p sprig-ui --example git_status_timing
//! ```

use std::{
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use sprig_git::{CliGitBackend, FindOptions, GitBackend, RepoId, RepoStatus, find_git};
use sprig_ui::git_store::RepoMarks;
use sprig_workspace::find_repo_roots;

/// Folders in the repository.
const FOLDERS: usize = 100;
/// Files in each folder.
const FILES_PER_FOLDER: usize = 1_000;
/// Changed files in the middle case.
const FEW_CHANGES: usize = 100;
/// Changed files in the large case.
const MANY_CHANGES: usize = 10_000;
/// Rows that the tree draws in one frame: a tall sidebar.
const VISIBLE_ROWS: usize = 60;
/// More than the 1 s time resolution that git uses for "racily clean"
/// files.
const RACY_WAIT: Duration = Duration::from_millis(1_100);
/// Runs of each case; the report shows the median.
const RUNS: usize = 5;

fn main() {
    let git = find_git(&FindOptions::new(None)).expect("a git to measure with");
    println!("git {} ({})", git.version, git.path.display());
    let dir = tempfile::tempdir().expect("temp folder");
    let root = fs::canonicalize(dir.path()).expect("canonical root");
    print!(
        "Making a repository with {} files… ",
        FOLDERS * FILES_PER_FOLDER
    );
    let files = make_repo(&root, &git.path);
    println!("done.");
    let backend = CliGitBackend::new(git);
    let repo = RepoId::new(&root);

    let walk = median(|| {
        let start = Instant::now();
        black_box(find_repo_roots(&root));
        start.elapsed()
    });
    println!("Find nested repositories (background): {}", ms(walk));
    println!();
    println!("| Changed files | git status | Badges and dots | UI thread |");
    println!("| --- | --- | --- | --- |");
    let mut changed = 0;
    for target in [0, FEW_CHANGES, MANY_CHANGES] {
        for file in &files[changed..target] {
            fs::write(file, "changed\n").expect("change a file");
        }
        changed = target;
        let (status, marks, ui) = measure(&backend, &repo, &root, &files);
        println!("| {target} | {} | {} | {} |", ms(status), ms(marks), ms(ui));
    }
}

/// Make the repository: the files, one commit. The paths, in order.
fn make_repo(root: &Path, git: &Path) -> Vec<PathBuf> {
    let mut files = Vec::with_capacity(FOLDERS * FILES_PER_FOLDER);
    for folder in 0..FOLDERS {
        let folder = root.join(format!("d{folder}"));
        fs::create_dir(&folder).expect("folder");
        for file in 0..FILES_PER_FOLDER {
            let path = folder.join(format!("f{file}.md"));
            fs::write(&path, format!("{file}\n")).expect("file");
            files.push(path);
        }
    }
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=timing",
            "-c",
            "user.email=timing@example.invalid",
            "commit",
            "-qm",
            "files",
        ],
    ] {
        let ok = Command::new(git)
            .args(args)
            .current_dir(root)
            .status()
            .expect("git runs")
            .success();
        assert!(ok, "git {args:?} failed");
    }
    // The files were written in the same second as the index, so git
    // would read each one again ("racily clean") on every status: the app
    // never writes the index (F-11). The user's own git refreshes it;
    // here a plain `git status` after a second does that.
    std::thread::sleep(RACY_WAIT);
    let ok = Command::new(git)
        .args(["status", "--porcelain"])
        .current_dir(root)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("git runs")
        .success();
    assert!(ok, "git status failed");
    files
}

/// The median times of the status, of the marks and of the UI-thread
/// work, in that order.
fn measure(
    backend: &CliGitBackend,
    repo: &RepoId,
    root: &Path,
    files: &[PathBuf],
) -> (Duration, Duration, Duration) {
    let mut status: Option<RepoStatus> = None;
    let status_time = median(|| {
        let start = Instant::now();
        status = Some(backend.status(repo).expect("status"));
        start.elapsed()
    });
    let status = status.expect("a status");
    let mut marks: Option<RepoMarks> = None;
    let marks_time = median(|| {
        let start = Instant::now();
        marks = Some(RepoMarks::new(root, &status, root, &[]));
        start.elapsed()
    });
    let marks = Arc::new(marks.expect("marks"));
    let status = Arc::new(status);
    let ui_time = median(|| {
        // The UI thread swaps the new values in (as `status_done`), which
        // drops the old ones (here as large as the new ones), and the next
        // frame looks up the visible rows.
        let old = (
            Arc::new((*status).clone()),
            Arc::new(RepoMarks::new(root, &status, root, &[])),
        );
        let start = Instant::now();
        let slot = black_box((status.clone(), marks.clone()));
        drop(black_box(old));
        for file in files.iter().take(VISIBLE_ROWS) {
            black_box(slot.1.badge(file));
            black_box(file.parent().is_some_and(|f| slot.1.has_dot(f)));
        }
        black_box(&slot);
        start.elapsed()
    });
    (status_time, marks_time, ui_time)
}

fn median(mut run: impl FnMut() -> Duration) -> Duration {
    let mut times: Vec<Duration> = (0..RUNS).map(|_| run()).collect();
    times.sort();
    times[RUNS / 2]
}

fn ms(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1_000.)
}
