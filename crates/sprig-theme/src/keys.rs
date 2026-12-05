//! The keys of a theme file.
//!
//! `colors` and `highlight` are the gpui-component theme format (A-3). Their
//! key lists here are the keys that a base theme (Default Light, Default
//! Dark) must set. gpui-component knows more `colors` keys; it derives them
//! from these. Our own keys are in the `"sprigphora"` object: `markdown`
//! ([`MdToken`]), `diff` ([`DiffColor`]) and `git` ([`GitColor`]).

/// Makes a key enum: each variant has one theme file key.
macro_rules! theme_keys {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $key:literal, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $( $(#[$vmeta])* $variant, )*
        }

        impl $name {
            /// All keys, in file order.
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            /// The key in the theme file.
            pub fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key,)*
                }
            }

            /// The key for a theme file key, if there is one.
            pub fn from_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

theme_keys! {
    /// A Markdown token with its own style (A-3a). The source highlighter
    /// (M-7) and the preview use these keys. Key group: `sprigphora.markdown`.
    pub enum MdToken {
        /// `#` marker of a level 1 heading.
        Heading1Marker => "heading.1.marker",
        /// Text of a level 1 heading.
        Heading1Text => "heading.1.text",
        /// `##` marker of a level 2 heading.
        Heading2Marker => "heading.2.marker",
        /// Text of a level 2 heading.
        Heading2Text => "heading.2.text",
        /// Marker of a level 3 heading.
        Heading3Marker => "heading.3.marker",
        /// Text of a level 3 heading.
        Heading3Text => "heading.3.text",
        /// Marker of a level 4 heading.
        Heading4Marker => "heading.4.marker",
        /// Text of a level 4 heading.
        Heading4Text => "heading.4.text",
        /// Marker of a level 5 heading.
        Heading5Marker => "heading.5.marker",
        /// Text of a level 5 heading.
        Heading5Text => "heading.5.text",
        /// Marker of a level 6 heading.
        Heading6Marker => "heading.6.marker",
        /// Text of a level 6 heading.
        Heading6Text => "heading.6.text",
        /// `*emphasis*`.
        Emphasis => "emphasis",
        /// `**strong**`.
        Strong => "strong",
        /// `~~strikethrough~~`.
        Strikethrough => "strikethrough",
        /// `` `inline code` ``.
        CodeInline => "code.inline",
        /// Text of a link.
        LinkText => "link.text",
        /// URL of a link.
        LinkUrl => "link.url",
        /// Title of a link.
        LinkTitle => "link.title",
        /// An image (`![alt](url)`).
        Image => "image",
        /// Alt text of an image.
        ImageAlt => "image.alt",
        /// List marker (`-`, `*`, `1.`).
        ListMarker => "list.marker",
        /// Open task marker (`[ ]`).
        TaskOpen => "task.open",
        /// Done task marker (`[x]`).
        TaskDone => "task.done",
        /// Text in a block quote.
        Quote => "quote",
        /// Block quote marker (`>`).
        QuoteMarker => "quote.marker",
        /// Table pipes (`|`).
        TablePipe => "table.pipe",
        /// Table header cells.
        TableHeader => "table.header",
        /// Table delimiter row (`|---|`).
        TableDelimiter => "table.delimiter",
        /// Raw HTML.
        Html => "html",
        /// Footnote reference and label (`[^1]`).
        Footnote => "footnote",
        /// GitHub alert label (`[!NOTE]`).
        AlertLabel => "alert.label",
        /// Front matter (YAML or TOML).
        FrontMatter => "front_matter",
        /// Backslash escape (`\*`).
        Escape => "escape",
        /// Fenced or indented code block.
        CodeBlock => "code.block",
        /// Info string of a code fence (the language).
        CodeInfo => "code.info",
        /// Other syntax markers (`*`, `_`, `` ` ``, `[`, `]`, fences, rules).
        SyntaxMarker => "syntax.marker",
    }
}

theme_keys! {
    /// A diff view color (G-7, G-8). Key group: `sprigphora.diff`.
    pub enum DiffColor {
        /// Background of an added line.
        Added => "added.background",
        /// Background of an added word in a changed line.
        AddedWord => "added.word.background",
        /// Background of a removed line.
        Removed => "removed.background",
        /// Background of a removed word in a changed line.
        RemovedWord => "removed.word.background",
        /// Background of the filler rows that align the two sides.
        Filler => "filler.background",
    }
}

theme_keys! {
    /// A git status color: file badges (G-2, G-3) and gutter marks (G-4).
    /// Key group: `sprigphora.git`.
    pub enum GitColor {
        /// Added (staged new) file.
        Added => "added",
        /// Modified file.
        Modified => "modified",
        /// Deleted file.
        Deleted => "deleted",
        /// Renamed file.
        Renamed => "renamed",
        /// File that git does not track.
        Untracked => "untracked",
        /// File that git ignores.
        Ignored => "ignored",
        /// File with a merge conflict.
        Conflict => "conflict",
        /// Gutter mark of added lines.
        GutterAdded => "gutter.added",
        /// Gutter mark of modified lines.
        GutterModified => "gutter.modified",
        /// Gutter mark of deleted lines.
        GutterDeleted => "gutter.deleted",
    }
}

/// The gpui-component UI color keys (`colors`) that a base theme sets. These
/// are the keys of gpui-component's own default themes (where those use old
/// names that gpui-component ignores, for example `drag_border`, this list
/// has the current name, `drag.border`). gpui-component's other keys (for
/// example `button.*`) fall back to these.
pub const UI_COLOR_KEYS: &[&str] = &[
    "accent.background",
    "accent.foreground",
    "accordion.background",
    "background",
    "base.blue",
    "base.blue.light",
    "base.cyan",
    "base.cyan.light",
    "base.green",
    "base.green.light",
    "base.magenta",
    "base.magenta.light",
    "base.red",
    "base.red.light",
    "base.yellow",
    "base.yellow.light",
    "border",
    "caret",
    "chart.1",
    "chart.2",
    "chart.3",
    "chart.4",
    "chart.5",
    "chart.bearish",
    "chart.bullish",
    "chart.grid",
    "danger.background",
    "danger.foreground",
    "description_list.label.background",
    "description_list.label.foreground",
    "drag.border",
    "drop_target.background",
    "foreground",
    "group_box.background",
    "group_box.foreground",
    "info.background",
    "info.foreground",
    "input.border",
    "link",
    "link.active",
    "link.hover",
    "list.active.background",
    "list.active.border",
    "list.background",
    "list.even.background",
    "list.head.background",
    "list.highlight.foreground",
    "list.hover.background",
    "muted.background",
    "muted.foreground",
    "overlay",
    "popover.background",
    "popover.foreground",
    "primary.active.background",
    "primary.background",
    "primary.foreground",
    "primary.hover.background",
    "progress.bar.background",
    "ring",
    "scrollbar.background",
    "scrollbar.thumb.background",
    "scrollbar.thumb.hover.background",
    "secondary.active.background",
    "secondary.background",
    "secondary.foreground",
    "secondary.hover.background",
    "selection.background",
    "sidebar.accent.background",
    "sidebar.accent.foreground",
    "sidebar.background",
    "sidebar.border",
    "sidebar.foreground",
    "sidebar.primary.background",
    "sidebar.primary.foreground",
    "skeleton.background",
    "slider.background",
    "slider.thumb.background",
    "status_bar.background",
    "status_bar.border",
    "success.background",
    "success.foreground",
    "switch.background",
    "tab.active.background",
    "tab.active.foreground",
    "tab.background",
    "tab.foreground",
    "tab_bar.background",
    "tab_bar.segmented.background",
    "table.active.background",
    "table.active.border",
    "table.background",
    "table.even.background",
    "table.head.background",
    "table.head.foreground",
    "table.hover.background",
    "table.row.border",
    "title_bar.background",
    "title_bar.border",
    "warning.background",
    "warning.foreground",
    "window.border",
];

/// The gpui-component editor and status color keys (`highlight`, apart from
/// `syntax`) that a base theme sets.
pub const EDITOR_COLOR_KEYS: &[&str] = &[
    "editor.background",
    "editor.foreground",
    "editor.active_line.background",
    "editor.line_number",
    "editor.active_line_number",
    "editor.invisible",
    "editor.gutter.background",
    "error",
    "error.background",
    "error.border",
    "warning",
    "warning.background",
    "warning.border",
    "info",
    "info.background",
    "info.border",
    "success",
    "success.background",
    "success.border",
    "hint",
    "hint.background",
    "hint.border",
    "created",
    "modified",
    "deleted",
];

/// The code highlight capture names (`highlight.syntax`) that a base theme
/// sets: all names that the gpui-component highlighter knows.
pub const SYNTAX_KEYS: &[&str] = &[
    "attribute",
    "boolean",
    "comment",
    // gpui-component reads `comment_doc` (not `comment.doc`) from a file.
    "comment_doc",
    "constant",
    "constructor",
    "embedded",
    "emphasis",
    "emphasis.strong",
    "enum",
    "function",
    "hint",
    "keyword",
    "label",
    "link_text",
    "link_uri",
    "number",
    "operator",
    "predictive",
    "preproc",
    "primary",
    "property",
    "punctuation",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.list_marker",
    "punctuation.special",
    "string",
    "string.escape",
    "string.regex",
    "string.special",
    "string.special.symbol",
    "tag",
    "tag.doctype",
    "text.code.span",
    "text.literal",
    "title",
    "type",
    "variable",
    "variable.special",
    "variant",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_are_unique() {
        fn check<T: Copy + PartialEq + std::fmt::Debug>(
            all: &[T],
            key: impl Fn(T) -> &'static str,
            from_key: impl Fn(&str) -> Option<T>,
        ) {
            let mut keys: Vec<_> = all.iter().map(|&k| key(k)).collect();
            for &k in all {
                assert_eq!(from_key(key(k)), Some(k));
            }
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all.len());
        }
        check(MdToken::ALL, MdToken::key, MdToken::from_key);
        check(DiffColor::ALL, DiffColor::key, DiffColor::from_key);
        check(GitColor::ALL, GitColor::key, GitColor::from_key);
        assert_eq!(MdToken::from_key("nope"), None);
    }

    #[test]
    fn string_key_lists_are_unique() {
        for list in [UI_COLOR_KEYS, EDITOR_COLOR_KEYS, SYNTAX_KEYS] {
            let mut keys = list.to_vec();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), list.len());
        }
    }
}
