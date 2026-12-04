//! Spike S-05 (issue #6): how many code-fence languages can the
//! gpui-component 0.12 tree-sitter highlighter color (PRD M-8 needs 40)?
//!
//! Usage:
//!   s05-lang-count            table: every language, query check, spans
//!   s05-lang-count aliases    fence info strings -> language
//!   s05-lang-count threads    highlight all samples on worker threads
//!
//! Features: `bundled` (gpui-component `tree-sitter-languages`), `extras`
//! (grammars we register ourselves). Both on by default.

mod extras;
mod samples;

use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{Arc, Mutex},
    time::Instant,
};

use gpui_kit::HighlightStyle;
use gpui_base::input::HighlightStyleResolver;
use gpui_component::highlighter::{HighlightTheme, LanguageRegistry, SyntaxHighlighter};
use ropey::Rope;

/// Resolves names like the real theme (41 names, dotted prefix fallback),
/// and records each name it was asked for.
struct Recorder {
    theme: Arc<HighlightTheme>,
    asked: Mutex<BTreeSet<String>>,
}

impl HighlightStyleResolver for Recorder {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        self.asked.lock().unwrap().insert(name.to_string());
        self.theme.style.syntax.style(name)
    }
}

struct Report {
    language: String,
    query_error: Option<String>,
    has_query: bool,
    spans: usize,
    names: usize,
    micros: u128,
    micros2: u128,
    micros3: u128,
}

fn check(language: &str, sample: &str) -> Report {
    let registry = LanguageRegistry::singleton();
    let config = registry.language(language);
    let mut query_error = None;
    let mut has_query = false;
    if let Some(config) = &config {
        has_query = !config.highlights.trim().is_empty();
        if let Some(grammar) = &config.language {
            let source = format!("{}{}{}", config.injections, config.locals, config.highlights);
            if let Err(err) = tree_sitter::Query::new(grammar, &source) {
                query_error = Some(format!("{err}").lines().next().unwrap_or("").to_string());
            }
        }
    } else {
        query_error = Some("not registered".into());
    }

    let recorder = Recorder {
        theme: HighlightTheme::default_dark(),
        asked: Mutex::default(),
    };
    let rope = Rope::from(sample);
    let start = Instant::now();
    let mut hl = SyntaxHighlighter::new(language);
    hl.update(None, &rope, None);
    let styles = hl.styles(&(0..rope.len()), &recorder);
    let micros = start.elapsed().as_micros();
    let spans = styles.iter().filter(|(r, _): &&(Range<usize>, _)| !r.is_empty()).count();
    let names = recorder.asked.lock().unwrap().len();
    // A second highlighter for the same language: is the query cached?
    let start = Instant::now();
    let mut hl2 = SyntaxHighlighter::new(language);
    hl2.update(None, &rope, None);
    let _ = hl2.styles(&(0..rope.len()), &recorder);
    let micros2 = start.elapsed().as_micros();
    // Reuse: the same highlighter, given new text (a different fence).
    let other = Rope::from(format!("{sample}\n{sample}").as_str());
    let start = Instant::now();
    hl2.update(None, &other, None);
    let _ = hl2.styles(&(0..other.len()), &recorder);
    let micros3 = start.elapsed().as_micros();
    Report {
        language: language.to_string(),
        query_error,
        has_query,
        spans,
        names,
        micros,
        micros2,
        micros3,
    }
}

fn table() {
    extras::register();
    let mut ok = 0;
    let mut rows = Vec::new();
    for (language, sample) in samples::all() {
        let r = check(language, sample);
        let pass = r.query_error.is_none() && r.has_query && r.spans >= 3;
        if pass {
            ok += 1;
        }
        rows.push((r, pass));
    }
    println!("| Language | Source | Query | Styled spans | Names asked | 1st highlighter | 2nd highlighter | Reused, new text | Result |");
    println!("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- |");
    for (r, pass) in &rows {
        let source = if extras::NAMES.contains(&r.language.as_str()) {
            "ours"
        } else {
            "bundled"
        };
        let query = match (&r.query_error, r.has_query) {
            (Some(e), _) => format!("error: {e}"),
            (None, false) => "empty".to_string(),
            (None, true) => "ok".to_string(),
        };
        println!(
            "| {} | {} | {} | {} | {} | {} µs | {} µs | {} µs | {} |",
            r.language,
            source,
            query,
            r.spans,
            r.names,
            r.micros,
            r.micros2,
            r.micros3,
            if *pass { "yes" } else { "NO" }
        );
    }
    println!();
    println!("Languages with working highlights: {ok} of {}", rows.len());
    let mut names = LanguageRegistry::singleton().languages();
    names.sort();
    println!("Registry has {} names: {}", names.len(), names.join(", "));
}

fn aliases() {
    extras::register();
    let registry = LanguageRegistry::singleton();
    println!("| Info string | gpui-component lookup | Our alias map |");
    println!("| --- | --- | --- |");
    for alias in samples::ALIASES {
        let theirs = registry
            .language(alias)
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| "-".into());
        let ours_name = extras::fence_language(alias);
        let ours = registry
            .language(&ours_name)
            .map(|c| c.name.to_string())
            .unwrap_or_else(|| "-".into());
        println!("| `{alias}` | {theirs} | {ours} |");
    }
}

/// The preview highlights on the background executor. Check that the
/// highlighter is `Send` and gives the same result off the main thread.
fn threads() {
    fn assert_send<T: Send>() {}
    assert_send::<SyntaxHighlighter>();
    extras::register();
    let start = Instant::now();
    let handles: Vec<_> = samples::all()
        .into_iter()
        .map(|(language, sample)| {
            std::thread::spawn(move || (language, check(language, sample).spans))
        })
        .collect();
    let mut total = 0;
    for h in handles {
        let (language, spans) = h.join().unwrap();
        let main = check(language, samples::get(language)).spans;
        assert_eq!(spans, main, "{language}: thread result differs");
        total += spans;
    }
    println!(
        "{} languages highlighted on worker threads, {total} spans, same as main thread, {:?}",
        samples::all().len(),
        start.elapsed()
    );
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("aliases") => aliases(),
        Some("threads") => threads(),
        _ => table(),
    }
}
