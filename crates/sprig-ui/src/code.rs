//! Code fence colors (M-8, TDD §7.3, decision C-4 from spike S-05).
//!
//! The editor and the preview color a fence with the same gpui-component
//! highlighter and the same theme, through this module, so the colors are
//! the same in both views.
//!
//! - [`init`] registers the grammars that gpui-component does not bundle,
//!   and fixes the bundled ones with an empty or partial query.
//! - [`fence_language`] maps a fence info string to a registry name.
//! - [`cached`] gives the color runs of a fence if they are ready; else
//!   [`request`] makes them on the background executor. A highlighter is
//!   expensive to make (its query compiles: up to 150 ms), so each
//!   language keeps its highlighters in a pool and gives them new text.
//!
//! The runs only color the code. They never change the text (F-11).

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::{Arc, LazyLock, Mutex, Once},
};

use gpui::{AsyncApp, HighlightStyle};
use gpui_component::highlighter::{
    HighlightTheme, LanguageConfig, LanguageRegistry, SyntaxHighlighter,
};
use ropey::Rope;
use xxhash_rust::xxh3::{Xxh3, xxh3_64};

/// The registry names of the fence languages that give colors (46, spike
/// S-05). The bundled ones come from the gpui-component grammar features;
/// the others [`init`] registers. A test colors a sample of each.
pub const LANGUAGES: [&str; 46] = [
    // Bundled by gpui-component, with its query.
    "astro",
    "bash",
    "c",
    "css",
    "diff",
    "ejs",
    "elixir",
    "erb",
    "go",
    "html",
    "java",
    "javascript",
    "json",
    "kotlin",
    "lua",
    "make",
    "markdown",
    "php",
    "python",
    "ruby",
    "rust",
    "scala",
    "sql",
    "svelte",
    "toml",
    "typescript",
    "yaml",
    "zig",
    // Bundled grammar, our query (gpui-component's is empty or partial).
    "swift",
    "csharp",
    "cmake",
    "proto",
    "cpp",
    "tsx",
    // Our grammars.
    "haskell",
    "r",
    "objc",
    "dart",
    "powershell",
    "xml",
    "nix",
    "dockerfile",
    "ini",
    "scss",
    "erlang",
    "elm",
];

/// Most fence results in the cache. A result is small (the runs of one
/// fence); when the cache is full, it starts again empty, which costs one
/// background job per fence on screen.
pub const MAX_CACHE_ENTRIES: usize = 4096;

/// The highlight query of the Dockerfile grammar crate, which ships the
/// file but no Rust constant.
const DOCKERFILE_HIGHLIGHTS: &str = include_str!("../queries/dockerfile-updated/highlights.scm");
/// The highlight query of the Protocol Buffers grammar crate (as above).
const PROTO_HIGHLIGHTS: &str = include_str!("../queries/proto/highlights.scm");

static REGISTER: Once = Once::new();

/// Register our grammars with the gpui-component language registry. Call
/// it at start, before the first highlighter; later calls do nothing.
pub fn init() {
    REGISTER.call_once(register);
}

fn register() {
    let registry = LanguageRegistry::singleton();
    let add = |name: &str, language: tree_sitter::Language, highlights: &str| {
        registry.register(
            name,
            &LanguageConfig::new(name, language, vec![], highlights, "", ""),
        );
    };
    add(
        "haskell",
        tree_sitter_haskell::LANGUAGE.into(),
        tree_sitter_haskell::HIGHLIGHTS_QUERY,
    );
    add(
        "r",
        tree_sitter_r::LANGUAGE.into(),
        tree_sitter_r::HIGHLIGHTS_QUERY,
    );
    add(
        "objc",
        tree_sitter_objc::LANGUAGE.into(),
        tree_sitter_objc::HIGHLIGHTS_QUERY,
    );
    add(
        "dart",
        tree_sitter_dart::LANGUAGE.into(),
        tree_sitter_dart::HIGHLIGHTS_QUERY,
    );
    add(
        "powershell",
        tree_sitter_powershell::LANGUAGE.into(),
        tree_sitter_powershell::HIGHLIGHTS_QUERY,
    );
    add(
        "xml",
        tree_sitter_xml::LANGUAGE_XML.into(),
        tree_sitter_xml::XML_HIGHLIGHT_QUERY,
    );
    add(
        "nix",
        tree_sitter_nix::LANGUAGE.into(),
        tree_sitter_nix::HIGHLIGHTS_QUERY,
    );
    add(
        "dockerfile",
        tree_sitter_dockerfile_updated::language(),
        DOCKERFILE_HIGHLIGHTS,
    );
    add(
        "ini",
        tree_sitter_ini::LANGUAGE.into(),
        tree_sitter_ini::HIGHLIGHTS_QUERY,
    );
    add(
        "scss",
        tree_sitter_scss::language(),
        tree_sitter_scss::HIGHLIGHTS_QUERY,
    );
    add(
        "erlang",
        tree_sitter_erlang::LANGUAGE.into(),
        tree_sitter_erlang::HIGHLIGHTS_QUERY,
    );
    add(
        "elm",
        tree_sitter_elm::LANGUAGE.into(),
        tree_sitter_elm::HIGHLIGHTS_QUERY,
    );
    add(
        "swift",
        tree_sitter_swift::LANGUAGE.into(),
        tree_sitter_swift::HIGHLIGHTS_QUERY,
    );
    add(
        "csharp",
        tree_sitter_c_sharp::LANGUAGE.into(),
        tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
    );
    add(
        "cmake",
        tree_sitter_cmake::LANGUAGE.into(),
        tree_sitter_cmake::HIGHLIGHTS_QUERY,
    );
    add(
        "proto",
        tree_sitter_proto::LANGUAGE.into(),
        PROTO_HIGHLIGHTS,
    );
    let cpp = format!(
        "{}\n{}",
        tree_sitter_cpp::HIGHLIGHT_QUERY,
        tree_sitter_c::HIGHLIGHT_QUERY
    );
    add("cpp", tree_sitter_cpp::LANGUAGE.into(), &cpp);
    let tsx = format!(
        "{}\n{}\n{}",
        tree_sitter_typescript::HIGHLIGHTS_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
        tree_sitter_javascript::HIGHLIGHT_QUERY,
    );
    add("tsx", tree_sitter_typescript::LANGUAGE_TSX.into(), &tsx);
}

/// The registry name for a fence info string: its first word, in any case,
/// without a leading `{` and `.` (Pandoc `{.python}`), through our alias
/// map. `None` for an unknown language: the fence stays plain text.
pub fn fence_language(info: &str) -> Option<&'static str> {
    let word = info.split_whitespace().next()?;
    let word = word
        .trim_start_matches('{')
        .trim_start_matches('.')
        .trim_end_matches('}')
        .to_lowercase();
    let name = match word.as_str() {
        "js" | "jsx" | "mjs" | "cjs" | "node" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "sh" | "shell" | "zsh" | "console" | "shellsession" => "bash",
        "yml" => "yaml",
        "py" | "python3" | "py3" => "python",
        "rb" | "rake" | "gemspec" => "ruby",
        "rs" => "rust",
        "c++" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "h" => "c",
        "cs" | "c#" => "csharp",
        "kt" | "kts" => "kotlin",
        "golang" => "go",
        "md" | "mdx" => "markdown",
        "htm" | "xhtml" => "html",
        "svg" | "plist" | "xsd" | "xsl" | "rss" => "xml",
        "jsonc" | "json5" | "geojson" => "json",
        "ps1" | "pwsh" | "ps" => "powershell",
        "docker" | "containerfile" => "dockerfile",
        "hs" => "haskell",
        "ex" | "exs" => "elixir",
        "erl" | "hrl" => "erlang",
        "objective-c" | "objectivec" | "obj-c" | "m" => "objc",
        "cfg" | "conf" | "editorconfig" | "gitconfig" => "ini",
        "mk" | "makefile" | "gnumakefile" => "make",
        "patch" => "diff",
        "protobuf" => "proto",
        "postgres" | "postgresql" | "mysql" | "sqlite" | "plsql" => "sql",
        other => other,
    };
    LANGUAGES.iter().copied().find(|known| *known == name)
}

/// The color runs of one fence: byte ranges of its code (from 0) with
/// their styles, ordered, without overlaps. Text with no run is plain.
pub type CodeRuns = Arc<[(Range<usize>, HighlightStyle)]>;

/// What a fence result depends on: the language, the code and the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CodeKey {
    language: &'static str,
    code: u64,
    theme: u64,
}

impl CodeKey {
    /// The key of `code` (given in pieces, for example the chunks of a
    /// rope slice) in `language` with `theme`.
    pub fn new<'a>(
        language: &'static str,
        code: impl IntoIterator<Item = &'a str>,
        theme: &HighlightTheme,
    ) -> Self {
        let mut hasher = Xxh3::new();
        for piece in code {
            hasher.update(piece.as_bytes());
        }
        Self {
            language,
            code: hasher.digest(),
            theme: xxh3_64(theme.name.as_bytes()),
        }
    }
}

/// Fence results by key, for all views and windows.
static CACHE: LazyLock<Mutex<HashMap<CodeKey, CodeRuns>>> = LazyLock::new(Mutex::default);

/// Highlighters by language, ready for new text.
static POOL: LazyLock<Mutex<HashMap<&'static str, Vec<SyntaxHighlighter>>>> =
    LazyLock::new(Mutex::default);

/// The runs of `key` if they are ready.
pub fn cached(key: &CodeKey) -> Option<CodeRuns> {
    lock(&CACHE).get(key).cloned()
}

/// Color `code` in `language` with `theme` now, on this thread, and keep
/// the result for [`cached`]. Slow: [`request`] runs it in the background.
pub fn highlight(language: &'static str, code: &str, theme: &HighlightTheme) -> CodeRuns {
    init();
    let key = CodeKey::new(language, [code], theme);
    let mut highlighter = lock(&POOL)
        .get_mut(language)
        .and_then(Vec::pop)
        .unwrap_or_else(|| SyntaxHighlighter::new(language));
    highlighter.update(None, &Rope::from(code), None);
    let runs: CodeRuns = highlighter
        .styles(&(0..code.len()), theme)
        .into_iter()
        .filter(|(range, style)| !range.is_empty() && *style != HighlightStyle::default())
        .collect();
    // Do not keep the text and its tree in the pool.
    highlighter.update(None, &Rope::new(), None);
    lock(&POOL).entry(language).or_default().push(highlighter);
    let mut cache = lock(&CACHE);
    if cache.len() >= MAX_CACHE_ENTRIES {
        cache.clear();
    }
    cache.insert(key, runs.clone());
    runs
}

/// The keys that one view has asked for and that are not ready yet, so it
/// asks once per fence.
pub type Pending = Rc<RefCell<HashSet<CodeKey>>>;

/// Color `code` on the background executor, unless `pending` shows that
/// the view asked for `key` already. Then `done` runs on the UI thread, to
/// paint the view again.
pub fn request(
    key: CodeKey,
    code: String,
    theme: Arc<HighlightTheme>,
    pending: &Pending,
    cx: &AsyncApp,
    done: impl FnOnce(&mut AsyncApp) + 'static,
) {
    if !pending.borrow_mut().insert(key) {
        return;
    }
    let work = cx
        .background_executor()
        .spawn(async move { highlight(key.language, &code, &theme) });
    let pending = pending.clone();
    cx.spawn(async move |cx| {
        work.await;
        pending.borrow_mut().remove(&key);
        done(cx);
    })
    .detach();
}

/// Lock `mutex`, also after a panic in another thread: the data is a
/// cache, so it is still usable.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_map_to_registry_names() {
        let cases = [
            ("js", "javascript"),
            ("JSX", "javascript"),
            ("mjs", "javascript"),
            ("sh", "bash"),
            ("Shell", "bash"),
            ("zsh", "bash"),
            ("console", "bash"),
            ("yml", "yaml"),
            ("py", "python"),
            ("Python", "python"),
            ("h", "c"),
            ("cc", "cpp"),
            ("c++", "cpp"),
            ("cs", "csharp"),
            ("C#", "csharp"),
            ("golang", "go"),
            ("ps1", "powershell"),
            ("pwsh", "powershell"),
            ("docker", "dockerfile"),
            ("Dockerfile", "dockerfile"),
            ("containerfile", "dockerfile"),
            ("svg", "xml"),
            ("plist", "xml"),
            ("hs", "haskell"),
            ("rs", "rust"),
            ("JSON", "json"),
            ("tsx", "tsx"),
        ];
        for (info, name) in cases {
            assert_eq!(fence_language(info), Some(name), "{info}");
        }
    }

    #[test]
    fn the_info_string_is_its_first_word_without_pandoc_braces() {
        assert_eq!(fence_language("rust ignore"), Some("rust"));
        assert_eq!(fence_language("  python   title=\"x\""), Some("python"));
        assert_eq!(fence_language("{.python}"), Some("python"));
        assert_eq!(fence_language("{.js .numberLines}"), Some("javascript"));
    }

    #[test]
    fn unknown_languages_stay_plain() {
        for info in [
            "",
            "   ",
            "text",
            "plaintext",
            "perl",
            "ocaml",
            "fsharp",
            "julia",
            "graphql",
        ] {
            assert_eq!(fence_language(info), None, "{info:?}");
        }
    }

    #[test]
    fn every_language_maps_to_itself() {
        for name in LANGUAGES {
            assert_eq!(fence_language(name), Some(name));
        }
    }

    /// Least styled runs for a sample to count as colored (spike S-05).
    const MIN_RUNS: usize = 3;

    #[test]
    fn every_language_colors_its_sample() {
        init();
        let theme = HighlightTheme::default_dark();
        assert_eq!(
            crate::code_samples::SAMPLES.len(),
            LANGUAGES.len(),
            "one sample per language"
        );
        for name in LANGUAGES {
            let (_, sample) = crate::code_samples::SAMPLES
                .iter()
                .find(|(language, _)| *language == name)
                .unwrap_or_else(|| panic!("no sample for {name}"));
            let runs = highlight(name, sample, &theme);
            assert!(
                runs.len() >= MIN_RUNS,
                "{name}: {} colored runs, want {MIN_RUNS} or more",
                runs.len()
            );
            assert!(runs.iter().all(|(r, _)| r.end <= sample.len()));
            let key = CodeKey::new(name, [*sample], &theme);
            assert_eq!(cached(&key).as_deref(), Some(&*runs), "{name}: cached");
        }
    }

    #[test]
    fn a_key_does_not_depend_on_how_the_code_is_cut() {
        let theme = HighlightTheme::default_dark();
        assert_eq!(
            CodeKey::new("rust", ["fn main() {}"], &theme),
            CodeKey::new("rust", ["fn ma", "in() {}"], &theme)
        );
        assert_ne!(
            CodeKey::new("rust", ["fn main() {}"], &theme),
            CodeKey::new("rust", ["fn main() {}"], &HighlightTheme::default_light())
        );
    }
}
