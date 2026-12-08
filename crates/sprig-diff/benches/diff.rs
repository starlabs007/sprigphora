//! Diff cost on 1 MB and 5 MB of Markdown-like text with many changes
//! (issue #122, P-4; numbers in TDD §9.5). Release build.
//!
//! The made-up text has lines of 4 to 17 words and a blank line in about
//! one line of 4, as Markdown paragraphs. One line in [`CHANGE_EVERY`] is
//! changed: replaced, added after, or removed, in turn.
//!
//! Run: `cargo bench -p sprig-diff --bench diff`.

#![allow(missing_docs)] // criterion macros make undocumented items.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use sprig_diff::{LineDiff, WORD_DIFF_MAX_LINE_CHARS, WordDiffs};

/// Text sizes of the issue, in MB.
const SIZES_MB: &[usize] = &[1, 5];
const BYTES_PER_MB: usize = 1 << 20;
/// One changed line per this many lines: 5,000 changes on 5 MB, as the S-03
/// spike measured.
const CHANGE_EVERY: usize = 20;
/// The line of each block of [`CHANGE_EVERY`] lines that changes: the
/// middle one, so changes are not next to each other.
const CHANGED_LINE: usize = CHANGE_EVERY / 2;
/// Kinds of change in turn: replace, add a line after, remove.
const CHANGE_KINDS: usize = 3;
/// One line in this many is blank.
const BLANK_EVERY: usize = 4;
/// Words per line: at least this many, plus up to [`EXTRA_WORDS`].
const MIN_WORDS: usize = 4;
const EXTRA_WORDS: usize = 14;
/// Fixed seed, so each run diffs the same text.
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
/// Criterion samples per case: enough for a stable mean of a 5 MB diff,
/// and the run stays under a minute.
const SAMPLES: usize = 10;
/// No text size limit, so the word diffs run on all sizes.
const NO_TEXT_LIMIT: usize = usize::MAX;
/// Worst case of the word diff budget: this many changed pairs of long
/// lines that are almost all different (#130 review). About 6 MB a side.
const WORST_PAIRS: usize = 3_000;
/// One-letter words of a worst-case line: just under the word diff line
/// limit (a word and a space per 2 chars).
const WORST_LINE_WORDS: usize = WORD_DIFF_MAX_LINE_CHARS / 2 - 1;
const WORST_WORDS: &[&str] = &["a", "b", "c", "d"];

const WORDS: &[&str] = &[
    "the", "garden", "note", "Markdown", "link", "table", "café", "list", "code", "river", "plan",
    "meeting", "draft", "idea", "review", "summary",
];

/// A small xorshift generator: no `rand` dependency for made-up text.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // The xorshift64 shifts (Marsaglia 2003).
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn line(rng: &mut Rng) -> String {
    if rng.below(BLANK_EVERY) == 0 {
        return "\n".into();
    }
    let words = MIN_WORDS + rng.below(EXTRA_WORDS);
    let mut line = (0..words)
        .map(|_| WORDS[rng.below(WORDS.len())])
        .collect::<Vec<_>>()
        .join(" ");
    line.push('\n');
    line
}

/// An old text of about `bytes` and a new text with one change per
/// [`CHANGE_EVERY`] lines.
fn texts(bytes: usize) -> (String, String) {
    let mut rng = Rng(SEED);
    let mut old = Vec::new();
    let mut size = 0;
    while size < bytes {
        let line = line(&mut rng);
        size += line.len();
        old.push(line);
    }
    let mut new = Vec::with_capacity(old.len());
    for (ix, old_line) in old.iter().enumerate() {
        if ix % CHANGE_EVERY != CHANGED_LINE {
            new.push(old_line.clone());
            continue;
        }
        match (ix / CHANGE_EVERY) % CHANGE_KINDS {
            0 => {
                // Replace one word, so the pair has a word diff.
                let mut changed = old_line.replacen("the", "a", 1);
                if changed == *old_line {
                    changed = line(&mut rng);
                }
                new.push(changed);
            }
            1 => {
                new.push(old_line.clone());
                new.push(line(&mut rng));
            }
            _ => {}
        }
    }
    (old.concat(), new.concat())
}

/// Two texts of [`WORST_PAIRS`] long lines of random one-letter words: one
/// hunk where each pair is almost all different.
fn worst_texts() -> (String, String) {
    let mut rng = Rng(SEED);
    let mut text = || {
        (0..WORST_PAIRS)
            .map(|_| {
                let words: Vec<&str> = (0..WORST_LINE_WORDS)
                    .map(|_| WORST_WORDS[rng.below(WORST_WORDS.len())])
                    .collect();
                words.join(" ") + "\n"
            })
            .collect::<String>()
    };
    (text(), text())
}

fn bench(c: &mut Criterion) {
    let (old, new) = worst_texts();
    let diff = LineDiff::new(&old, &new);
    let mut group = c.benchmark_group("worst case");
    group.sample_size(SAMPLES);
    group.bench_function("word diffs, stopped by the budget", |b| {
        b.iter(|| WordDiffs::new(black_box(&diff), &old, &new, NO_TEXT_LIMIT))
    });
    group.finish();
    println!(
        "worst case: {} of {} pairs have a word diff",
        WordDiffs::new(&diff, &old, &new, NO_TEXT_LIMIT).len(),
        diff.changed_pairs().count()
    );

    for &mb in SIZES_MB {
        let (old, new) = texts(mb * BYTES_PER_MB);
        let diff = LineDiff::new(&old, &new);
        let mut group = c.benchmark_group(format!("{mb} MB"));
        group.sample_size(SAMPLES);
        group.bench_function("line diff", |b| {
            b.iter(|| LineDiff::new(black_box(&old), black_box(&new)))
        });
        group.bench_function("gutter marks", |b| {
            b.iter(|| black_box(&diff).gutter_marks())
        });
        group.bench_function("side-by-side rows", |b| {
            b.iter(|| black_box(&diff).side_by_side())
        });
        group.bench_function("inline rows", |b| b.iter(|| black_box(&diff).inline()));
        group.bench_function("word diffs", |b| {
            b.iter(|| WordDiffs::new(black_box(&diff), &old, &new, NO_TEXT_LIMIT))
        });
        group.bench_function("diff view (all of the above but marks)", |b| {
            b.iter(|| {
                let diff = LineDiff::new(black_box(&old), black_box(&new));
                let rows = diff.side_by_side();
                let words = WordDiffs::new(&diff, &old, &new, NO_TEXT_LIMIT);
                (rows, words)
            })
        });
        group.finish();
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
