//! Measures the watcher cost of a large burst on a large workspace (#54).
//!
//! A temp folder with 100,000 files (100 folders of 1,000 files), all
//! folders loaded in the tree. Then bursts of new files: the time of the
//! batch (debounce thread), of the resolve (background) and of the tree
//! update (UI thread). Goal: UI-thread time per batch < 2 ms.
//!
//! ```text
//! cargo run --release -p sprig-workspace --example watch_timing
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sprig_workspace::{Batcher, FsEvent, Workspace, read_folder, resolve_tree_changes};

/// Folders in the workspace.
const FOLDERS: usize = 100;
/// Files in each folder.
const FILES_PER_FOLDER: usize = 1_000;
/// New files in the large burst (#54).
const BURST_FILES: usize = 10_000;
/// New files in the middle burst: over `MAX_BATCH_PATHS`, so a rescan.
const MIDDLE_BURST_FILES: usize = 900;
/// New files in the small burst: at `MAX_BATCH_PATHS`, so each file is its
/// own tree update.
const SMALL_BURST_FILES: usize = sprig_workspace::MAX_BATCH_PATHS;
/// Runs of each case; the report shows the median.
const RUNS: usize = 5;

fn main() {
    let dir = tempfile::tempdir().expect("temp folder");
    let root = fs::canonicalize(dir.path()).expect("canonical root");
    print!("Making {} files… ", FOLDERS * FILES_PER_FOLDER);
    for folder in 0..FOLDERS {
        let folder = root.join(format!("d{folder}"));
        fs::create_dir(&folder).expect("folder");
        for file in 0..FILES_PER_FOLDER {
            fs::write(folder.join(format!("f{file}.md")), "").expect("file");
        }
    }
    println!("done.");

    let mut rows = Vec::new();
    for (name, burst_folder, files) in [
        ("10,000 new files, loaded folder", "d0", BURST_FILES),
        ("10,000 new files, folder not loaded", "new", BURST_FILES),
        ("900 new files, loaded folder", "d1", MIDDLE_BURST_FILES),
        ("200 new files, loaded folder", "d2", SMALL_BURST_FILES),
    ] {
        let mut runs = Vec::new();
        for run in 0..RUNS {
            runs.push(measure(&root, burst_folder, files, run));
        }
        runs.sort_by_key(|times| times.ui);
        rows.push((name, runs[RUNS / 2]));
    }
    println!();
    println!("| Case | Batch | Resolve (bg) | Folder read (bg) | UI thread |");
    println!("| --- | --- | --- | --- | --- |");
    for (name, t) in rows {
        println!(
            "| {name} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms |",
            ms(t.batch),
            ms(t.resolve),
            ms(t.read),
            ms(t.ui)
        );
    }
}

#[derive(Clone, Copy)]
struct Times {
    batch: Duration,
    resolve: Duration,
    read: Duration,
    ui: Duration,
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

/// Load the tree, make the burst files, and time each step of their batch.
fn measure(root: &Path, burst_folder: &str, files: usize, run: usize) -> Times {
    let mut workspace = Workspace::open(root).expect("workspace");
    let tree = workspace.tree_mut();
    tree.load_blocking(tree.root()).expect("root");
    for folder in 0..FOLDERS {
        let id = tree.find(Path::new(&format!("d{folder}"))).expect("folder");
        tree.load_blocking(id).expect("load");
    }
    let folder = root.join(burst_folder);
    fs::create_dir_all(&folder).expect("burst folder");
    let paths: Vec<PathBuf> = (0..files)
        .map(|i| folder.join(format!("burst{run}-{i}.md")))
        .collect();
    for path in &paths {
        fs::write(path, "").expect("burst file");
    }

    let start = Instant::now();
    let mut batcher = Batcher::new(root.to_path_buf());
    for path in &paths {
        batcher.push(FsEvent::Created(path.clone()));
    }
    let batch = batcher.finish();
    let batch_time = start.elapsed();

    let start = Instant::now();
    let loaded = workspace.tree().loaded_folders();
    let loaded_time = start.elapsed();
    let start = Instant::now();
    let changes = resolve_tree_changes(&batch, root, &loaded);
    let resolve = start.elapsed();

    // UI thread: apply the changes; a rescan reads its folders in the
    // background, then sets them on the UI thread.
    let start = Instant::now();
    let tree = workspace.tree_mut();
    let rescans: Vec<_> = changes
        .iter()
        .flat_map(|change| tree.apply_change(change))
        .collect();
    let mut ui = start.elapsed() + loaded_time;
    let mut read = Duration::ZERO;
    for id in rescans {
        let path = tree.path(id).expect("path");
        let start = Instant::now();
        let entries = read_folder(&path).expect("read");
        read += start.elapsed();
        let start = Instant::now();
        tree.set_children(id, entries);
        ui += start.elapsed();
    }

    for path in &paths {
        fs::remove_file(path).expect("clean up");
    }
    Times {
        batch: batch_time,
        resolve,
        read,
        ui,
    }
}
