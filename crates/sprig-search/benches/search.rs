//! Workspace search on a 10,000-file workspace (issue #105, P-6: first
//! result under 100 ms, release build).
//!
//! The fixture is made in a temp folder: made-up Markdown text, folders 4
//! deep, as in `quick_open.rs`. The files are in the page cache after the
//! first run (a warm search, as a second search in the app).
//!
//! Two times per query: to the first result, and to the end.
//!
//! Run: `cargo bench -p sprig-search --bench search`.

#![allow(missing_docs)] // criterion macros make undocumented items.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use criterion::{Criterion, criterion_group, criterion_main};
use sprig_document::find::FindQuery;
use sprig_search::{SearchEvent, SearchQuery, SearchRequest, search};
use sprig_workspace::FileIndex;

/// The workspace size of the issue.
const FILES: usize = 10_000;
/// The P-6 budget for the first result.
const FIRST_RESULT_BUDGET_MS: f64 = 100.0;
/// Paragraphs per file: about 2 KB of text, a short note.
const PARAGRAPHS: usize = 6;
/// Each file has this word once, so a search for it finds all files and
/// stays under the match limit.
const IN_ALL_FILES: &str = "sprigword";
/// Words of the made-up text.
const WORDS: &[&str] = &[
    "the", "garden", "note", "Markdown", "link", "table", "café", "list", "code", "river", "plan",
    "meeting", "draft", "idea", "review", "summary",
];

fn queries() -> Vec<(&'static str, FindQuery)> {
    vec![
        ("in all files", FindQuery::new(IN_ALL_FILES)),
        ("common word", FindQuery::new("garden")),
        ("no match", FindQuery::new("zzz-none")),
        (
            "regex",
            FindQuery {
                regex: true,
                ..FindQuery::new(r"meet\w+ \w+")
            },
        ),
        (
            "whole word, case",
            FindQuery {
                whole_word: true,
                case_sensitive: true,
                ..FindQuery::new("Markdown")
            },
        ),
    ]
}

fn make_workspace(root: &Path) {
    let folders = ["docs", "notes", "src", "journal", "assets", "Archive"];
    for i in 0..FILES {
        let mut path = root.to_path_buf();
        for depth in 0..(i % 4) {
            path.push(format!(
                "{}{}",
                folders[(i / (depth + 1)) % folders.len()],
                depth
            ));
        }
        fs::create_dir_all(&path).unwrap();
        path.push(format!("note-{i}.md"));
        let mut text = format!("# Note {i}\n\n");
        for paragraph in 0..PARAGRAPHS {
            for word in 0..50 {
                text.push_str(WORDS[(i * 7 + paragraph * 13 + word * 3) % WORDS.len()]);
                text.push(if word % 12 == 11 { '\n' } else { ' ' });
            }
            if paragraph == PARAGRAPHS / 2 {
                text.push_str(IN_ALL_FILES);
            }
            text.push_str("\n\n");
        }
        fs::write(path, text).unwrap();
    }
}

/// One search: (time to the first result, time to the end, matches).
fn run(root: &Path, files: &Arc<Vec<PathBuf>>, find: &FindQuery) -> (Duration, Duration, usize) {
    let request = SearchRequest {
        root: root.to_path_buf(),
        files: files.clone(),
        open_texts: Default::default(),
        query: SearchQuery {
            find: find.clone(),
            ..SearchQuery::default()
        },
    };
    let (sender, receiver) = mpsc::channel();
    let start = Instant::now();
    let handle = search(request, move |event| {
        let _ = sender.send((event, Instant::now()));
    })
    .unwrap();
    let mut first = None;
    loop {
        let (event, at) = receiver.recv().unwrap();
        match event {
            SearchEvent::File(_) => {
                first.get_or_insert(at - start);
            }
            SearchEvent::Skipped { .. } => {}
            SearchEvent::Done(summary) => {
                handle.wait();
                let end = at - start;
                return (first.unwrap_or(end), end, summary.matches);
            }
        }
    }
}

fn bench(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    make_workspace(dir.path());
    let files = FileIndex::build(dir.path()).files().clone();
    assert_eq!(files.len(), FILES);
    let queries = queries();
    // Warm the page cache.
    run(dir.path(), &files, &queries[0].1);
    println!("Workspace search, {FILES} files, first result budget {FIRST_RESULT_BUDGET_MS} ms:");
    for (name, find) in &queries {
        let (first, end, matches) = run(dir.path(), &files, find);
        println!(
            "  {name:>16}: first {:7.2} ms, end {:7.2} ms, {matches} matches",
            first.as_secs_f64() * 1000.0,
            end.as_secs_f64() * 1000.0,
        );
    }
    let mut group = c.benchmark_group("search_10k");
    group.sample_size(10);
    for (name, find) in &queries {
        group.bench_function(format!("{name}: first result"), |b| {
            b.iter_custom(|iterations| {
                (0..iterations)
                    .map(|_| run(dir.path(), &files, find).0)
                    .sum()
            })
        });
        group.bench_function(format!("{name}: end"), |b| {
            b.iter_custom(|iterations| {
                (0..iterations)
                    .map(|_| run(dir.path(), &files, find).1)
                    .sum()
            })
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
