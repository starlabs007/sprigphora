//! Parse and block model build for 100 KB and 1 MB (TDD §11.5, issue #25).
//!
//! Input: the fixture corpus in `fixtures/markdown/`, repeated up to the
//! size. Run: `cargo bench -p sprig-markdown`.

#![allow(missing_docs)] // criterion macros make undocumented items.

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use pulldown_cmark::Parser;

const KB: usize = 1024;
const MB: usize = 1024 * KB;
/// The sizes TDD §11.5 asks for.
const SIZES: [(&str, usize); 2] = [("100KB", 100 * KB), ("1MB", MB)];

/// The fixture corpus, repeated and cut at a line end to at most `size`.
fn input(size: usize) -> String {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/markdown");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("fixtures/markdown exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    let mut corpus = String::new();
    for f in files {
        corpus.push_str(&std::fs::read_to_string(f).unwrap());
        corpus.push('\n');
    }
    let mut out = String::with_capacity(size + corpus.len());
    while out.len() < size {
        out.push_str(&corpus);
    }
    let cut = out[..size].rfind('\n').map_or(size, |i| i + 1);
    out.truncate(cut);
    out
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("markdown");
    for (name, size) in SIZES {
        let src = input(size);
        group.throughput(Throughput::Bytes(src.len() as u64));
        // pulldown-cmark alone, for comparison.
        group.bench_with_input(BenchmarkId::new("pulldown_only", name), &src, |b, src| {
            b.iter(|| {
                Parser::new_ext(black_box(src), sprig_markdown::options())
                    .into_offset_iter()
                    .count()
            })
        });
        // What the app runs: parse, autolinks, block model.
        group.bench_with_input(BenchmarkId::new("parse_and_build", name), &src, |b, src| {
            b.iter(|| sprig_markdown::parse(black_box(src), 0))
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
