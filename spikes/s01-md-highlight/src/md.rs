//! Spike S-01: Markdown source highlighting through the public
//! gpui-component 0.12 seams, without a fork.
//!
//! - Our own tree-sitter queries with `md.*` capture names are registered in
//!   the gpui-component `LanguageRegistry` (TDD §7.2 path 1).
//! - Our own `InputHighlighter` wraps gpui-component's `SyntaxHighlighter`,
//!   so it can resolve `md.*` names with our own style table. The editor's
//!   built-in resolver (the gpui-component `HighlightTheme`) only knows 41
//!   fixed names.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit as BaseInputEdit, InputHighlighter,
    InputHighlighterFactory,
};
use gpui_component::highlighter::{LanguageConfig, LanguageRegistry, SyntaxHighlighter};
use gpui_kit::{
    Context, FontStyle, FontWeight, HighlightStyle, Hsla, SharedString, StrikethroughStyle,
    UnderlineStyle, Window, hsla, px,
};
use ropey::Rope;
use tree_sitter::{InputEdit, Point};

pub const LANG: &str = "sprig-md";
pub const LANG_INLINE: &str = "sprig-md-inline";
pub const LANG_SEPARATE: &str = "sprig-md-separate";

const BLOCK_HIGHLIGHTS: &str = include_str!("../queries/block_highlights.scm");
const BLOCK_INJECTIONS: &str = include_str!("../queries/block_injections.scm");
const INLINE_HIGHLIGHTS: &str = include_str!("../queries/inline_highlights.scm");

/// Register our two Markdown grammars with our own queries.
pub fn register_languages() {
    let registry = LanguageRegistry::singleton();
    registry.register(
        LANG_INLINE,
        &LanguageConfig::new(
            LANG_INLINE,
            tree_sitter_md::INLINE_LANGUAGE.into(),
            vec![],
            INLINE_HIGHLIGHTS,
            "",
            "",
        ),
    );
    registry.register(
        LANG,
        &LanguageConfig::new(
            LANG,
            tree_sitter_md::LANGUAGE.into(),
            vec![LANG_INLINE.into(), "yaml".into(), "toml".into()],
            BLOCK_HIGHLIGHTS,
            BLOCK_INJECTIONS,
            "",
        ),
    );
    // Variant for the spike benchmark: block grammar only, no injections.
    registry.register(
        "sprig-md-blockonly",
        &LanguageConfig::new(
            "sprig-md-blockonly",
            tree_sitter_md::LANGUAGE.into(),
            vec![],
            BLOCK_HIGHLIGHTS,
            "",
            "",
        ),
    );
    // Variant for the spike benchmark: inline layer not combined, so
    // gpui-component parses each inline node as its own (lazy) layer.
    registry.register(
        LANG_SEPARATE,
        &LanguageConfig::new(
            LANG_SEPARATE,
            tree_sitter_md::LANGUAGE.into(),
            vec![LANG_INLINE.into(), "yaml".into(), "toml".into()],
            BLOCK_HIGHLIGHTS,
            &BLOCK_INJECTIONS.replace("(#set! injection.combined)", ""),
            "",
        ),
    );
}

/// Our style table for `md.*` names. Other names (code inside fences,
/// YAML/TOML front matter) go to the fallback, the gpui-component theme.
pub struct MdStyles {
    map: HashMap<&'static str, HighlightStyle>,
    fallback: Arc<dyn HighlightStyleResolver>,
}

fn c(h: f32, s: f32, l: f32) -> Hsla {
    hsla(h / 360., s, l, 1.)
}

fn fg(color: Hsla) -> HighlightStyle {
    HighlightStyle {
        color: Some(color),
        ..Default::default()
    }
}

impl MdStyles {
    /// A dark palette. Each key can set color, background, weight, italic,
    /// underline and strikethrough (PRD A-3a).
    pub fn dark(fallback: Arc<dyn HighlightStyleResolver>) -> Self {
        let dim = c(220., 0.10, 0.48);
        let heading = [
            c(355., 0.80, 0.68),
            c(30., 0.85, 0.65),
            c(50., 0.85, 0.62),
            c(140., 0.50, 0.60),
            c(200., 0.70, 0.65),
            c(270., 0.60, 0.72),
        ];
        let link = c(210., 0.85, 0.68);
        let mut map: HashMap<&'static str, HighlightStyle> = HashMap::new();

        const TEXT: [&str; 6] = [
            "md.heading.text.1",
            "md.heading.text.2",
            "md.heading.text.3",
            "md.heading.text.4",
            "md.heading.text.5",
            "md.heading.text.6",
        ];
        const MARKER: [&str; 6] = [
            "md.heading.marker.1",
            "md.heading.marker.2",
            "md.heading.marker.3",
            "md.heading.marker.4",
            "md.heading.marker.5",
            "md.heading.marker.6",
        ];
        for level in 0..6 {
            map.insert(
                TEXT[level],
                HighlightStyle {
                    color: Some(heading[level]),
                    font_weight: Some(if level < 2 {
                        FontWeight::EXTRA_BOLD
                    } else {
                        FontWeight::BOLD
                    }),
                    ..Default::default()
                },
            );
            let mut marker = heading[level];
            marker.a = 0.55;
            map.insert(MARKER[level], fg(marker));
        }

        map.insert(
            "md.emphasis",
            HighlightStyle {
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
        );
        // Strong text is bold and also has its own color (A-3a example).
        map.insert(
            "md.strong",
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                color: Some(c(25., 0.90, 0.70)),
                ..Default::default()
            },
        );
        map.insert(
            "md.strike",
            HighlightStyle {
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                color: Some(c(0., 0., 0.60)),
                ..Default::default()
            },
        );
        map.insert(
            "md.code",
            HighlightStyle {
                color: Some(c(160., 0.55, 0.65)),
                background_color: Some(hsla(0., 0., 1., 0.07)),
                ..Default::default()
            },
        );
        map.insert(
            "md.code.block",
            HighlightStyle {
                color: Some(c(160., 0.30, 0.70)),
                background_color: Some(hsla(0., 0., 1., 0.04)),
                ..Default::default()
            },
        );
        map.insert("md.code.info", fg(c(40., 0.60, 0.60)));
        map.insert(
            "md.link.text",
            HighlightStyle {
                color: Some(link),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                ..Default::default()
            },
        );
        map.insert("md.link.url", fg(c(190., 0.45, 0.55)));
        map.insert(
            "md.link.title",
            HighlightStyle {
                color: Some(c(95., 0.45, 0.62)),
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
        );
        map.insert("md.image", fg(c(300., 0.45, 0.70)));
        map.insert(
            "md.image.alt",
            HighlightStyle {
                color: Some(c(300., 0.55, 0.75)),
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
        );
        map.insert("md.list.marker", fg(c(30., 0.85, 0.62)));
        map.insert("md.task.open", fg(c(45., 0.85, 0.62)));
        map.insert(
            "md.task.done",
            HighlightStyle {
                color: Some(c(130., 0.55, 0.55)),
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        );
        map.insert(
            "md.quote",
            HighlightStyle {
                color: Some(c(220., 0.15, 0.68)),
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
        );
        map.insert("md.quote.marker", fg(c(220., 0.40, 0.55)));
        map.insert(
            "md.table.header",
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        );
        map.insert("md.table.delimiter", fg(dim));
        map.insert("md.table.pipe", fg(c(30., 0.50, 0.55)));
        map.insert("md.html", fg(c(15., 0.50, 0.62)));
        map.insert(
            "md.footnote",
            HighlightStyle {
                color: Some(c(180., 0.50, 0.60)),
                font_weight: Some(FontWeight::MEDIUM),
                ..Default::default()
            },
        );
        map.insert(
            "md.front_matter",
            HighlightStyle {
                color: Some(c(220., 0.10, 0.55)),
                background_color: Some(hsla(0., 0., 1., 0.03)),
                ..Default::default()
            },
        );
        map.insert(
            "md.alert",
            HighlightStyle {
                color: Some(c(205., 0.80, 0.65)),
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        );
        map.insert("md.escape", fg(c(330., 0.50, 0.65)));
        map.insert("md.syntax", fg(dim));

        Self { map, fallback }
    }

    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self.map.keys().copied().collect();
        names.sort();
        names
    }
}

impl HighlightStyleResolver for MdStyles {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        if name.starts_with("md.") {
            self.map.get(name).copied()
        } else {
            self.fallback.style(name)
        }
    }
}

/// Timing of `update` calls, to check M-9 (never block typing).
#[derive(Default)]
pub struct Timings {
    pub update: Vec<Duration>,
    pub styles: Vec<Duration>,
}

pub static TIMINGS: Mutex<Timings> = Mutex::new(Timings {
    update: Vec::new(),
    styles: Vec::new(),
});

pub fn report(label: &str, samples: &[Duration]) -> String {
    if samples.is_empty() {
        return format!("{label}: no samples");
    }
    let mut s = samples.to_vec();
    s.sort();
    let pct = |p: f64| s[((s.len() as f64 - 1.) * p).round() as usize];
    format!(
        "{label}: n={} p50={:?} p95={:?} max={:?}",
        s.len(),
        pct(0.5),
        pct(0.95),
        s[s.len() - 1]
    )
}

/// Our `InputHighlighter`: gpui-component's tree-sitter highlighter with our
/// grammar config and our style resolver.
pub struct MdHighlighter {
    inner: SyntaxHighlighter,
    styles: Arc<MdStyles>,
}

impl MdHighlighter {
    pub fn new(styles: Arc<MdStyles>) -> Self {
        Self::with_language(LANG, styles)
    }

    pub fn with_language(language: &str, styles: Arc<MdStyles>) -> Self {
        Self {
            inner: SyntaxHighlighter::new(language),
            styles,
        }
    }

    pub fn factory(styles: Arc<MdStyles>) -> InputHighlighterFactory {
        std::rc::Rc::new(move |language: &str| {
            (language == LANG)
                .then(|| Box::new(MdHighlighter::new(styles.clone())) as Box<dyn InputHighlighter>)
        })
    }

    /// Headless use (bench and dump).
    pub fn inner_mut(&mut self) -> &mut SyntaxHighlighter {
        &mut self.inner
    }

    pub fn styles_with(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.inner.styles(range, resolver)
    }
}

pub fn to_ts_edit(edit: BaseInputEdit) -> InputEdit {
    InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: Point::new(edit.start_position.row, edit.start_position.column),
        old_end_position: Point::new(edit.old_end_position.row, edit.old_end_position.column),
        new_end_position: Point::new(edit.new_end_position.row, edit.new_end_position.column),
    }
}

impl InputHighlighter for MdHighlighter {
    fn language(&self) -> SharedString {
        LANG.into()
    }

    fn update(
        &mut self,
        edit: Option<BaseInputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        // Spike: parse on the UI thread with no timeout, and measure it.
        // The production version keeps a sync budget plus a background parse.
        let start = Instant::now();
        self.inner.update(edit.map(to_ts_edit), text, None);
        let elapsed = start.elapsed();
        let mut t = TIMINGS.lock().unwrap();
        t.update.push(elapsed);
        if t.update.len() % 50 == 0 {
            eprintln!("{}", report("update", &t.update));
            eprintln!("{}", report("styles", &t.styles));
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let start = Instant::now();
        let styles = self.inner.styles(range, &*self.styles);
        TIMINGS.lock().unwrap().styles.push(start.elapsed());
        styles
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}
