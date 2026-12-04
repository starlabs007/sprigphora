//! Grammars we register ourselves through `LanguageRegistry::register`,
//! and our fence info-string alias map.

#[cfg(feature = "extras")]
use gpui_component::highlighter::{LanguageConfig, LanguageRegistry};

/// Names we register: new languages, and five bundled names that we
/// re-register because gpui-component 0.12 gives them an empty query.
pub const NAMES: &[&str] = &[
    "haskell", "ocaml", "r", "objc", "dart", "powershell", "xml", "nix", "julia",
    "dockerfile", "ini", "scss", "erlang", "elm", "fsharp", "solidity",
    // Bundled grammar, our query (bundled query is empty).
    "swift", "csharp", "cmake", "proto",
    // Bundled grammar, fuller query (base language query added).
    "cpp", "tsx",
];

#[cfg(not(feature = "extras"))]
pub fn register() {}

#[cfg(feature = "extras")]
pub fn register() {
    let reg = LanguageRegistry::singleton();
    let add = |name: &str, language: tree_sitter::Language, highlights: &str| {
        reg.register(name, &LanguageConfig::new(name, language, vec![], highlights, "", ""));
    };
    add("haskell", tree_sitter_haskell::LANGUAGE.into(), tree_sitter_haskell::HIGHLIGHTS_QUERY);
    #[cfg(feature = "heavy")]
    add("ocaml", tree_sitter_ocaml::LANGUAGE_OCAML.into(), tree_sitter_ocaml::HIGHLIGHTS_QUERY);
    add("r", tree_sitter_r::LANGUAGE.into(), tree_sitter_r::HIGHLIGHTS_QUERY);
    add("objc", tree_sitter_objc::LANGUAGE.into(), tree_sitter_objc::HIGHLIGHTS_QUERY);
    add("dart", tree_sitter_dart::LANGUAGE.into(), tree_sitter_dart::HIGHLIGHTS_QUERY);
    add(
        "powershell",
        tree_sitter_powershell::LANGUAGE.into(),
        tree_sitter_powershell::HIGHLIGHTS_QUERY,
    );
    add("xml", tree_sitter_xml::LANGUAGE_XML.into(), tree_sitter_xml::XML_HIGHLIGHT_QUERY);
    add("nix", tree_sitter_nix::LANGUAGE.into(), tree_sitter_nix::HIGHLIGHTS_QUERY);
    #[cfg(feature = "heavy")]
    add(
        "julia",
        tree_sitter_julia::LANGUAGE.into(),
        include_str!("../queries/julia/highlights.scm"),
    );
    add(
        "dockerfile",
        tree_sitter_dockerfile_updated::language(),
        include_str!("../queries/dockerfile-updated/highlights.scm"),
    );
    add("ini", tree_sitter_ini::LANGUAGE.into(), tree_sitter_ini::HIGHLIGHTS_QUERY);
    add("scss", tree_sitter_scss::language(), tree_sitter_scss::HIGHLIGHTS_QUERY);
    add("erlang", tree_sitter_erlang::LANGUAGE.into(), tree_sitter_erlang::HIGHLIGHTS_QUERY);
    add("elm", tree_sitter_elm::LANGUAGE.into(), tree_sitter_elm::HIGHLIGHTS_QUERY);
    #[cfg(feature = "heavy")]
    add("fsharp", tree_sitter_fsharp::LANGUAGE_FSHARP.into(), tree_sitter_fsharp::HIGHLIGHTS_QUERY);
    add("solidity", tree_sitter_solidity::LANGUAGE.into(), tree_sitter_solidity::HIGHLIGHT_QUERY);
    add("swift", tree_sitter_swift::LANGUAGE.into(), tree_sitter_swift::HIGHLIGHTS_QUERY);
    add("csharp", tree_sitter_c_sharp::LANGUAGE.into(), tree_sitter_c_sharp::HIGHLIGHTS_QUERY);
    add("cmake", tree_sitter_cmake::LANGUAGE.into(), tree_sitter_cmake::HIGHLIGHTS_QUERY);
    add(
        "proto",
        tree_sitter_proto::LANGUAGE.into(),
        include_str!("../queries/proto/highlights.scm"),
    );
    let cpp = format!("{}\n{}", tree_sitter_cpp::HIGHLIGHT_QUERY, tree_sitter_c::HIGHLIGHT_QUERY);
    add("cpp", tree_sitter_cpp::LANGUAGE.into(), &cpp);
    let tsx = format!(
        "{}\n{}\n{}",
        tree_sitter_typescript::HIGHLIGHTS_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
        tree_sitter_javascript::HIGHLIGHT_QUERY,
    );
    add("tsx", tree_sitter_typescript::LANGUAGE_TSX.into(), &tsx);
}

/// Our map from a fence info string (first word, any case) to a registry
/// name. gpui-component's own alias list is small and only lower case.
pub fn fence_language(info: &str) -> String {
    let word = info.split_whitespace().next().unwrap_or("");
    let word = word.trim_start_matches('{').trim_start_matches('.').to_lowercase();
    let name = match word.as_str() {
        "js" | "jsx" | "mjs" | "cjs" | "node" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "sh" | "shell" | "zsh" | "console" | "shellsession" | "bash" => "bash",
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
        "ml" | "mli" => "ocaml",
        "hs" => "haskell",
        "ex" | "exs" => "elixir",
        "erl" | "hrl" => "erlang",
        "fs" | "fsx" | "f#" => "fsharp",
        "jl" => "julia",
        "pl" | "pm" => "perl",
        "objective-c" | "objectivec" | "obj-c" | "m" => "objc",
        "sol" => "solidity",
        "cfg" | "conf" | "editorconfig" | "gitconfig" => "ini",
        "mk" | "makefile" | "gnumakefile" => "make",
        "patch" => "diff",
        "protobuf" => "proto",
        "postgres" | "postgresql" | "mysql" | "sqlite" | "plsql" => "sql",
        "swift" => "swift",
        "zig" => "zig",
        "lua" => "lua",
        "php" => "php",
        "tf" | "hcl" | "terraform" => "hcl",
        other => return other.to_string(),
    };
    name.to_string()
}
