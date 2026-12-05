//! Markdown source highlighting at 100 KB and 1 MB (TDD §7.2, §11.5, issue
//! #49).
//!
//! Two texts, each repeated up to the size:
//!
//! - `normal`: `docs/TDD.md`, `docs/PRD.md` and `README.md`, a real
//!   document with headings.
//! - `dense`: the fixture corpus `fixtures/markdown/`. Very small blocks and
//!   almost no headings: the worst case. In tree-sitter-md, an edit builds
//!   again every child of the parent node, so a document or section with
//!   thousands of blocks makes each keystroke cost almost a full parse.
//!
//! Criterion benchmarks:
//!
//! - `parse`: full block parse (the first parse of a file).
//! - `tokens_screen`: the token runs of one screen in the middle of the
//!   file, with an empty inline cache (the worst case of a paint).
//! - `keystroke`: in a paragraph in the middle of the file, type one
//!   character, then delete it, one edit per iteration (so the line does
//!   not grow): tree edit and incremental block parse.
//!
//! Before criterion runs, a table of keystroke times at 1 MB is printed:
//! the first keystroke after the full parse, the first one after a reparse
//! with no edit (the "warm" parse that the editor runs in the background
//! after the first parse), p50, p95 and max of the next ones, and the time
//! on the UI thread with the time budget (option A on #49: when the budget
//! is over, the parse goes to the background).
//!
//! Run: `cargo bench -p sprig-highlight --bench highlight`.

#![allow(missing_docs)] // criterion macros make undocumented items.

use std::{
    cell::RefCell,
    hint::black_box,
    path::PathBuf,
    time::{Duration, Instant},
};

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use ropey::Rope;
use sprig_highlight::{BlockParser, BlockTree, Highlighter, InputEdit, Point};

const KB: usize = 1024;
const MB: usize = 1024 * KB;
/// The sizes TDD §11.5 asks for.
const SIZES: [(&str, usize); 2] = [("100KB", 100 * KB), ("1MB", MB)];
/// Bytes of one screen: about 60 lines of 70 characters.
const SCREEN_BYTES: usize = 4 * KB;
/// Keystrokes for the percentiles (after the first one).
const KEYSTROKES: usize = 200;
/// The parse budget on the UI thread for each edit (TDD §7.2, about 2 ms).
const UI_BUDGET: Duration = Duration::from_millis(2);
/// The typed text: letters with a space now and then, as in S-01.
const TYPED: &[u8] = b"abcdef ";

/// The two texts: name and files (relative to the repository root).
fn corpora() -> [(&'static str, Vec<PathBuf>); 2] {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let normal = ["docs/TDD.md", "docs/PRD.md", "README.md"]
        .iter()
        .map(|f| root.join(f))
        .collect();
    let dir = root.join("fixtures/markdown");
    let mut dense: Vec<_> = std::fs::read_dir(dir)
        .expect("fixtures/markdown exists")
        .map(|e| e.expect("readable folder entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    dense.sort();
    [("normal", normal), ("dense", dense)]
}

/// The files, repeated and cut at a line end to at most `size`.
fn input(files: &[PathBuf], size: usize) -> String {
    let mut corpus = String::new();
    for f in files {
        corpus.push_str(&std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{f:?}: {e}")));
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

/// Where typing goes: after the first letter of the first line after the
/// middle of the file that starts with a letter (a paragraph line), and
/// its row.
#[derive(Clone, Copy)]
struct Place {
    byte: usize,
    row: usize,
}

impl Place {
    fn in_paragraph(source: &str) -> Self {
        let mut line_start = source[..source.len() / 2].rfind('\n').map_or(0, |i| i + 1);
        while !source.as_bytes()[line_start].is_ascii_alphabetic() {
            line_start += source[line_start..].find('\n').expect("a later line") + 1;
        }
        let row = source.as_bytes()[..line_start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        Self {
            byte: line_start + 1,
            row,
        }
    }
}

/// The state of a text that is being typed into.
struct Typing {
    parser: BlockParser,
    tree: BlockTree,
    place: Place,
    /// Characters typed so far.
    typed: usize,
}

impl Typing {
    fn new(tree: BlockTree, place: Place) -> Self {
        Self {
            parser: BlockParser::new(),
            tree,
            place,
            typed: 0,
        }
    }

    /// Type one character: edit the tree, parse again with `budget`.
    /// Returns the parse time. When the budget is over, parse again without
    /// one (as the background parse does) so typing goes on.
    fn keystroke(&mut self, budget: Option<Duration>) -> Duration {
        let column = 1 + self.typed;
        let byte = self.place.byte + self.typed;
        let ch = TYPED[self.typed % TYPED.len()];
        let mut text = self.tree.text().clone();
        text.insert(byte, std::str::from_utf8(&[ch]).expect("ASCII"));
        self.typed += 1;
        self.edit_and_parse(text, byte, byte, byte + 1, column, budget)
    }

    /// Delete the last typed character (as Backspace).
    fn backspace(&mut self) -> Duration {
        self.typed -= 1;
        let column = 1 + self.typed;
        let byte = self.place.byte + self.typed;
        let mut text = self.tree.text().clone();
        text.remove(byte..byte + 1);
        self.edit_and_parse(text, byte, byte + 1, byte, column, None)
    }

    fn edit_and_parse(
        &mut self,
        text: Rope,
        start: usize,
        old_end: usize,
        new_end: usize,
        column: usize,
        budget: Option<Duration>,
    ) -> Duration {
        let point = |byte: usize| Point::new(self.place.row, column + byte - start);
        self.tree.edit(
            &InputEdit {
                start_byte: start,
                old_end_byte: old_end,
                new_end_byte: new_end,
                start_position: point(start),
                old_end_position: point(old_end),
                new_end_position: point(new_end),
            },
            &text,
        );
        let start = Instant::now();
        let tree = self.parser.parse(&text, Some(&self.tree), budget);
        let elapsed = start.elapsed();
        self.tree = tree.unwrap_or_else(|| {
            self.parser
                .parse(&text, Some(&self.tree), None)
                .expect("no budget: always a tree")
        });
        elapsed
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

/// p50, p95 and max of `times`, in ms.
fn percentiles(mut times: Vec<Duration>) -> (f64, f64, f64) {
    times.sort();
    let at = |p: f64| ms(times[((times.len() - 1) as f64 * p).round() as usize]);
    (at(0.5), at(0.95), at(1.))
}

fn print_keystroke_table() {
    println!(
        "| Text (1 MB) | First keystroke | First after warm parse | p50 | p95 | max | UI thread p95 (budget {} ms) |",
        UI_BUDGET.as_millis()
    );
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for (name, files) in corpora() {
        let source = input(&files, MB);
        let text = Rope::from(source.as_str());
        let place = Place::in_paragraph(&source);
        let mut parser = BlockParser::new();
        let tree = parser.parse(&text, None, None).expect("no budget");

        let first = Typing::new(tree.clone(), place).keystroke(None);
        let warm = parser.parse(&text, Some(&tree), None).expect("no budget");
        let mut typing = Typing::new(warm, place);
        let first_warm = typing.keystroke(None);
        let times = (0..KEYSTROKES).map(|_| typing.keystroke(None)).collect();
        let (p50, p95, max) = percentiles(times);

        let mut typing = Typing::new(
            parser.parse(&text, Some(&tree), None).expect("no budget"),
            place,
        );
        let ui = (0..KEYSTROKES)
            .map(|_| typing.keystroke(Some(UI_BUDGET)))
            .collect();
        let (_, ui_p95, _) = percentiles(ui);
        println!(
            "| {name} | {:.2} ms | {:.2} ms | {p50:.3} ms | {p95:.3} ms | {max:.2} ms | {ui_p95:.2} ms |",
            ms(first),
            ms(first_warm)
        );
    }
}

fn bench(c: &mut Criterion) {
    print_keystroke_table();
    let mut group = c.benchmark_group("highlight");
    for (corpus, files) in corpora() {
        for (size_name, size) in SIZES {
            let name = format!("{corpus}/{size_name}");
            let source = input(&files, size);
            let text = Rope::from(source.as_str());
            group.throughput(Throughput::Bytes(source.len() as u64));
            let mut parser = BlockParser::new();
            group.bench_with_input(BenchmarkId::new("parse", &name), &text, |b, text| {
                b.iter(|| parser.parse(black_box(text), None, None))
            });

            let tree = parser.parse(&text, None, None).expect("no budget");
            let place = Place::in_paragraph(&source);
            let screen = place.byte..(place.byte + SCREEN_BYTES).min(source.len());
            let mut highlighter = Highlighter::new();
            group.bench_with_input(
                BenchmarkId::new("tokens_screen", &name),
                &tree,
                |b, tree| {
                    // The cache clear is in the time; it is very small next to
                    // the inline parse.
                    b.iter(|| {
                        highlighter.clear_cache();
                        highlighter.tokens(black_box(tree), screen.clone(), true)
                    })
                },
            );

            // Steady typing: a warm tree, then one character per iteration.
            let warm = parser.parse(&text, Some(&tree), None).expect("no budget");
            let typing = RefCell::new(Typing::new(warm, place));
            typing.borrow_mut().keystroke(None);
            typing.borrow_mut().backspace();
            group.bench_function(BenchmarkId::new("keystroke", &name), |b| {
                b.iter(|| {
                    let mut typing = typing.borrow_mut();
                    if typing.typed == 0 {
                        typing.keystroke(None)
                    } else {
                        typing.backspace()
                    }
                })
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
