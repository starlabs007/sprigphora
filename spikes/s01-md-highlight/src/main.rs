//! Spike S-01 (issue #2): Markdown source highlighting (M-7) in the
//! gpui-component code editor.
//!
//! Usage:
//!   s01-md-highlight [FILE [--injections]]   demo window (design B, or A)
//!   s01-md-highlight check                   validate the queries
//!   s01-md-highlight dump FILE [DESIGN]      print the winning token per span
//!   s01-md-highlight bench FILE MB [DESIGN]  time parse, keystroke, scroll
//!
//! DESIGN: `lazy` (B, default) or a registered language name for design A:
//! `sprig-md` (combined inline layer), `sprig-md-separate`,
//! `sprig-md-blockonly`, or gpui-component's own `markdown`.

mod lazy;
mod md;

/// Both spike designs, for headless dump and bench.
enum Hl {
    /// Design A: gpui-component injection layers.
    Injections(MdHighlighter),
    /// Design B: block parse per edit, lazy cached inline/code.
    Lazy(lazy::LazyMdHighlighter),
}

impl Hl {
    fn new(language: &str, styles: Arc<MdStyles>) -> Self {
        if language == "lazy" {
            Hl::Lazy(lazy::LazyMdHighlighter::new(styles))
        } else {
            Hl::Injections(MdHighlighter::with_language(language, styles))
        }
    }
    fn update(&mut self, edit: Option<tree_sitter::InputEdit>, text: &Rope) {
        match self {
            Hl::Injections(h) => {
                h.inner_mut().update(edit, text, None);
            }
            Hl::Lazy(h) => h.update_text(edit, text),
        }
    }
    fn styles_with(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        match self {
            Hl::Injections(h) => h.styles_with(range, resolver),
            Hl::Lazy(h) => h.styles_with(range, resolver),
        }
    }
}

use std::{
    ops::Range,
    sync::{Arc, Mutex},
    time::Instant,
};

use gpui_base::input::HighlightStyleResolver;
use gpui_component::{
    ActiveTheme as _, Theme, ThemeMode,
    highlighter::HighlightTheme,
    input::{Editor, EditorState},
};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, HighlightStyle, IntoElement, ParentElement as _,
    Render, Styled as _, Window, WindowBounds, WindowOptions, div, hsla, px, size,
};
use ropey::Rope;

use md::{MdHighlighter, MdStyles};

const DEFAULT_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/all-tokens.md");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => check(),
        Some("dump") => dump(
            args.get(1).map(String::as_str).unwrap_or(DEFAULT_FILE),
            args.get(2).map(String::as_str).unwrap_or("lazy"),
        ),
        Some("bench") => bench(
            args.get(1).map(String::as_str).unwrap_or(DEFAULT_FILE),
            args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0),
            args.get(3).map(String::as_str).unwrap_or("lazy"),
        ),
        other => gui(
            other.unwrap_or(DEFAULT_FILE).to_string(),
            args.get(1).map(String::as_str) != Some("--injections"),
        ),
    }
}

/// Compile our queries against the grammars and report errors.
fn check() {
    let block: tree_sitter::Language = tree_sitter_md::LANGUAGE.into();
    let inline: tree_sitter::Language = tree_sitter_md::INLINE_LANGUAGE.into();
    for (name, lang, src) in [
        (
            "block_highlights",
            &block,
            include_str!("../queries/block_highlights.scm"),
        ),
        (
            "block_injections",
            &block,
            include_str!("../queries/block_injections.scm"),
        ),
        (
            "inline_highlights",
            &inline,
            include_str!("../queries/inline_highlights.scm"),
        ),
    ] {
        match tree_sitter::Query::new(lang, src) {
            Ok(q) => println!("{name}: OK, {} patterns", q.pattern_count()),
            Err(e) => println!("{name}: ERROR {e}"),
        }
    }
}

/// A resolver that gives each name a unique color, so the dump can tell
/// which token won on each span.
struct NameResolver {
    names: Mutex<Vec<String>>,
}

impl HighlightStyleResolver for NameResolver {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let mut names = self.names.lock().unwrap();
        let ix = names.iter().position(|n| n == name).unwrap_or_else(|| {
            names.push(name.to_string());
            names.len() - 1
        });
        Some(HighlightStyle {
            color: Some(hsla(ix as f32 / 1000., 1., 0.5, 1.)),
            ..Default::default()
        })
    }
}

fn dump(path: &str, language: &str) {
    md::register_languages();
    let text = Rope::from(std::fs::read_to_string(path).expect("read file").as_str());
    let styles = Arc::new(MdStyles::dark(HighlightTheme::default_dark()));
    let mut hl = Hl::new(language, styles);
    hl.update(None, &text);
    let resolver = NameResolver {
        names: Mutex::new(Vec::new()),
    };
    let spans = hl.styles_with(&(0..text.len()), &resolver);
    let names = resolver.names.lock().unwrap().clone();
    let mut seen = std::collections::BTreeSet::new();
    for (range, style) in spans {
        let Some(color) = style.color else { continue };
        let name = &names[(color.h * 1000.).round() as usize];
        seen.insert(name.clone());
        let snippet: String = text.slice(range.clone()).to_string();
        println!("{:>5}..{:<5} {:<22} {:?}", range.start, range.end, name, snippet);
    }
    println!("\nTokens seen: {}", seen.into_iter().collect::<Vec<_>>().join(" "));
}

fn bench(path: &str, megabytes: f64, language: &str) {
    md::register_languages();
    let unit = std::fs::read_to_string(path).expect("read file");
    let target = (megabytes * 1024. * 1024.) as usize;
    let mut source = String::with_capacity(target + unit.len());
    // Keep the front matter only once, at the start.
    let body = unit.splitn(3, "---\n").nth(2).unwrap_or(&unit);
    source.push_str(&unit);
    while source.len() < target {
        source.push_str(body);
    }
    let mut text = Rope::from(source.as_str());
    println!("text: {} bytes, {} lines", text.len(), text.len_lines(ropey::LineType::LF));

    let styles = Arc::new(MdStyles::dark(HighlightTheme::default_dark()));
    let mut hl = Hl::new(language, styles.clone());
    println!("design: {language}");

    let t = Instant::now();
    hl.update(None, &text);
    println!("initial parse: {:?}", t.elapsed());

    // Coverage: which tokens show in the last ~4 KB (inline limits?).
    let tail = text.len().saturating_sub(4096)..text.len();
    let resolver = NameResolver { names: Mutex::new(Vec::new()) };
    let _ = hl.styles_with(&tail, &resolver);
    let mut tail_names = resolver.names.lock().unwrap().clone();
    tail_names.sort();
    let inline_ok = tail_names.iter().any(|n| n == "md.strong");
    println!("inline tokens at end of file: {}", if inline_ok { "yes" } else { "NO" });

    // Type 200 characters, one at a time, in the middle of the document.
    // Each step: incremental reparse + styles for a visible window (~60 lines).
    let mut pos = text.len() / 2;
    // Move to the start of a line so the edit is inside a paragraph.
    pos = text.line_to_byte_idx(text.byte_to_line_idx(pos, ropey::LineType::LF), ropey::LineType::LF);
    let mut updates = Vec::new();
    let mut visible = Vec::new();
    for i in 0..200 {
        let ch = if i % 7 == 6 { " " } else { "a" };
        let line = text.byte_to_line_idx(pos, ropey::LineType::LF);
        let col = pos - text.line_to_byte_idx(line, ropey::LineType::LF);
        text.insert(pos, ch);
        let edit = tree_sitter::InputEdit {
            start_byte: pos,
            old_end_byte: pos,
            new_end_byte: pos + 1,
            start_position: tree_sitter::Point::new(line, col),
            old_end_position: tree_sitter::Point::new(line, col),
            new_end_position: tree_sitter::Point::new(line, col + 1),
        };
        let t = Instant::now();
        hl.update(Some(edit), &text);
        updates.push(t.elapsed());

        let start_line = line.saturating_sub(30);
        let end_line = (line + 30).min(text.len_lines(ropey::LineType::LF) - 1);
        let range: Range<usize> = text.line_to_byte_idx(start_line, ropey::LineType::LF)
            ..text.line_to_byte_idx(end_line, ropey::LineType::LF);
        let t = Instant::now();
        let _ = hl.styles_with(&range, &*styles);
        visible.push(t.elapsed());
        pos += 1;
    }
    println!("{}", md::report("keystroke update", &updates));
    println!("{}", md::report("visible styles", &visible));

    // Scroll: styles for 60-line windows through the whole file (cold cache).
    let lines = text.len_lines(ropey::LineType::LF);
    let mut scroll = Vec::new();
    let mut line = 0;
    while line + 60 < lines {
        let range = text.line_to_byte_idx(line, ropey::LineType::LF)
            ..text.line_to_byte_idx(line + 60, ropey::LineType::LF);
        let t = Instant::now();
        let _ = hl.styles_with(&range, &*styles);
        scroll.push(t.elapsed());
        line += 60;
    }
    println!("{}", md::report("scroll window styles", &scroll));
}

struct Spike {
    editor: Entity<EditorState>,
}

impl Spike {
    fn new(path: String, lazy: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = std::fs::read_to_string(&path).expect("read file");
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(md::LANG)
                .line_number(true)
                .soft_wrap(true)
                .default_value(text)
        });
        let styles = Arc::new(MdStyles::dark(cx.theme().highlight_theme.clone()));
        editor.update(cx, |state, cx| {
            let factory = if lazy {
                lazy::LazyMdHighlighter::factory(styles)
            } else {
                MdHighlighter::factory(styles)
            };
            state.set_highlighter_factory(factory, cx);
        });
        Self { editor }
    }
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .child(Editor::new(&self.editor).h_full())
    }
}

fn gui(path: String, lazy: bool) {
    eprintln!("design: {}", if lazy { "lazy" } else { "injections" });
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        md::register_languages();
        let bounds = Bounds::centered(None, size(px(1000.), px(900.)), cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Spike::new(path, lazy, window, cx)),
        )
        .expect("open window");
        cx.activate(true);
    });
}
