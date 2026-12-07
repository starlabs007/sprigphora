//! What a file is, from its name (F-3, TDD §7.3): Markdown, code in a
//! language of the [`crate::code`] registry, or plain text.
//!
//! Only the name counts: no shebang or content check in v1.0. A file that
//! is not text at all is found when it loads (`sprig_document::is_binary`).

use std::path::Path;

use crate::{code, preview::is_markdown, strings};

/// The registry name of the Markdown grammar, which the alias map gives
/// for `.md` and `.mdx`: those files are Markdown, not code.
const MARKDOWN_LANGUAGE: &str = "markdown";

/// How a file shows in a tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FileKind {
    /// A Markdown file, or an untitled document: all view modes.
    #[default]
    Markdown,
    /// Code in a language of the registry (its registry name): Source mode
    /// only, with colors.
    Code(&'static str),
    /// Any other text: Source mode only, no colors.
    PlainText,
}

impl FileKind {
    /// The kind of the file at `path`: its exact name first (`Dockerfile`,
    /// `.zshrc`, ...), then its extension through the alias map of the
    /// code fences. No match is plain text, and so is `.txt`.
    pub fn of(path: &Path) -> Self {
        if is_markdown(path) {
            return FileKind::Markdown;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return FileKind::PlainText;
        };
        let language = file_name_language(name).or_else(|| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .and_then(extension_language)
        });
        match language {
            Some(MARKDOWN_LANGUAGE) => FileKind::Markdown,
            Some(language) => FileKind::Code(language),
            None => FileKind::PlainText,
        }
    }

    /// Whether the file shows in Source mode only: no preview, no other
    /// mode (F-3).
    pub fn source_only(self) -> bool {
        self != FileKind::Markdown
    }

    /// The language name of the status bar. `None` for Markdown, which
    /// shows its view mode and word count there instead.
    pub fn label(self) -> Option<&'static str> {
        match self {
            FileKind::Markdown => None,
            FileKind::Code(language) => Some(strings::language_label(language)),
            FileKind::PlainText => Some(strings::PLAIN_TEXT),
        }
    }
}

/// The language of a file with this exact name (any case), for files
/// that have no extension or whose extension does not tell the language.
fn file_name_language(name: &str) -> Option<&'static str> {
    let language = match name.to_lowercase().as_str() {
        "dockerfile" | "containerfile" => "dockerfile",
        "makefile" | "gnumakefile" => "make",
        "cmakelists.txt" => "cmake",
        "gemfile" | "rakefile" | "podfile" | "vagrantfile" | "brewfile" => "ruby",
        ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zprofile"
        | ".zshenv" => "bash",
        ".gitconfig" | ".editorconfig" => "ini",
        _ => return None,
    };
    Some(language)
}

/// The language of a file extension: the few extensions that are not
/// fence names, then the alias map of the code fences.
fn extension_language(ext: &str) -> Option<&'static str> {
    let ext = ext.to_lowercase();
    let alias = match ext.as_str() {
        "pyi" | "pyw" => "py",
        "psm1" | "psd1" => "ps1",
        "hxx" | "h++" => "cpp",
        "sc" => "scala",
        other => other,
    };
    code::fence_language(alias)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str) -> FileKind {
        FileKind::of(Path::new("/w").join(name).as_path())
    }

    #[test]
    fn extensions_map_to_registry_languages() {
        let cases = [
            ("main.rs", "rust"),
            ("app.JS", "javascript"),
            ("types.ts", "typescript"),
            ("view.tsx", "tsx"),
            ("script.py", "python"),
            ("stubs.pyi", "python"),
            ("config.yml", "yaml"),
            ("Cargo.toml", "toml"),
            ("settings.json", "json"),
            ("data.jsonc", "json"),
            ("a.h", "c"),
            ("a.hpp", "cpp"),
            ("a.hxx", "cpp"),
            ("run.sh", "bash"),
            ("page.html", "html"),
            ("icon.svg", "xml"),
            ("Info.plist", "xml"),
            ("tool.psm1", "powershell"),
            ("build.sc", "scala"),
            ("fix.patch", "diff"),
        ];
        for (name, language) in cases {
            assert_eq!(kind(name), FileKind::Code(language), "{name}");
        }
    }

    #[test]
    fn exact_file_names_map_to_languages() {
        let cases = [
            ("Dockerfile", "dockerfile"),
            ("Containerfile", "dockerfile"),
            ("Makefile", "make"),
            ("GNUmakefile", "make"),
            ("CMakeLists.txt", "cmake"),
            ("Gemfile", "ruby"),
            (".zshrc", "bash"),
            (".bashrc", "bash"),
            (".gitconfig", "ini"),
            (".editorconfig", "ini"),
        ];
        for (name, language) in cases {
            assert_eq!(kind(name), FileKind::Code(language), "{name}");
        }
    }

    #[test]
    fn markdown_files_are_markdown() {
        for name in ["a.md", "b.MARKDOWN", "c.mdown", "d.mkd", "e.mdx"] {
            assert_eq!(kind(name), FileKind::Markdown, "{name}");
        }
    }

    #[test]
    fn no_match_is_plain_text() {
        for name in [
            "notes.txt",
            "LICENSE",
            ".gitignore",
            "a.log",
            "a.unknown",
            "x",
        ] {
            assert_eq!(kind(name), FileKind::PlainText, "{name}");
        }
    }

    #[test]
    fn only_markdown_shows_all_modes() {
        assert!(!FileKind::Markdown.source_only());
        assert!(FileKind::Code("rust").source_only());
        assert!(FileKind::PlainText.source_only());
    }

    #[test]
    fn every_language_has_a_label() {
        for language in code::LANGUAGES {
            let label = FileKind::Code(language).label().unwrap();
            assert!(!label.is_empty() && label != language, "{language}");
        }
        assert_eq!(FileKind::PlainText.label(), Some(strings::PLAIN_TEXT));
        assert_eq!(FileKind::Markdown.label(), None);
    }
}
