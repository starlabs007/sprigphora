//! Quick Open query time on a 10,000-file index (issue #55, "Done when":
//! under 16 ms, one frame).
//!
//! The paths are made up: folders 4 deep with Markdown and code file
//! names, so that a short query matches many paths (the worst case of the
//! sort).
//!
//! Run: `cargo bench -p sprig-search --bench quick_open`.

#![allow(missing_docs)] // criterion macros make undocumented items.

use std::{hint::black_box, path::PathBuf, time::Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use sprig_search::{MAX_RESULTS, match_paths};

/// The index size of the issue.
const FILES: usize = 10_000;
/// The frame budget of the issue.
const BUDGET_MS: f64 = 16.0;
const QUERIES: &[&str] = &["e", "md", "readme", "docs guide", "Notes", "zzz-none"];

fn paths() -> Vec<PathBuf> {
    let folders = ["docs", "notes", "src", "crates", "assets", "Archive"];
    let names = ["readme", "guide", "main", "lib", "Notes", "todo", "index"];
    let extensions = ["md", "rs", "txt", "json"];
    (0..FILES)
        .map(|i| {
            let mut path = PathBuf::new();
            for depth in 0..(i % 4) {
                path.push(format!(
                    "{}{}",
                    folders[(i / (depth + 1)) % folders.len()],
                    depth
                ));
            }
            path.push(format!(
                "{}-{i}.{}",
                names[i % names.len()],
                extensions[i % extensions.len()]
            ));
            path
        })
        .collect()
}

fn bench(c: &mut Criterion) {
    let paths = paths();
    println!("Quick Open, {FILES} files, budget {BUDGET_MS} ms:");
    for query in QUERIES {
        let start = Instant::now();
        let found = match_paths(&paths, query, MAX_RESULTS).len();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!("  {query:>12}: {ms:6.2} ms, {found} results");
    }
    let mut group = c.benchmark_group("quick_open_10k");
    for query in QUERIES {
        group.bench_function(*query, |b| {
            b.iter(|| match_paths(black_box(&paths), black_box(query), MAX_RESULTS))
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
