//! The block model (TDD §6.2).
//!
//! All ranges are byte ranges in the source text that was parsed. They are
//! inside the text, on char boundaries, and in source order (sibling ranges
//! do not overlap; a child range is inside its parent range).

use std::collections::BTreeMap;
use std::ops::Range;

use crate::LineIndex;
pub use crate::autolink::Kind as AutolinkKind;

/// A parsed Markdown document.
#[derive(Debug, Clone)]
pub struct MdDoc {
    /// The document version that was parsed. The caller drops a result
    /// with an old version (TDD §6.3).
    pub version: u64,
    /// Front matter at the start of the file (M-10).
    pub front_matter: Option<FrontMatter>,
    /// Top-level blocks, in order.
    pub blocks: Vec<Block>,
    /// Byte offset ↔ line.
    pub line_index: LineIndex,
    /// All headings, in order, with their anchors (M-6).
    pub headings: Vec<HeadingRef>,
    /// Footnote definitions by label. Sorted, so output is stable.
    pub footnotes: BTreeMap<String, BlockId>,
}

/// Id of a block, unique in one [`MdDoc`]. Ids count up in source order
/// (parents before children), from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

/// Front matter block (M-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatter {
    /// YAML (`---`) or TOML (`+++`).
    pub kind: FrontMatterKind,
    /// The whole block, with its delimiter lines.
    pub range: Range<usize>,
    /// The text between the delimiter lines.
    pub content: Range<usize>,
}

/// Front matter language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontMatterKind {
    /// `---` delimiters.
    Yaml,
    /// `+++` delimiters.
    Toml,
}

/// One block with its source range, child blocks and inline content.
#[derive(Debug, Clone)]
pub struct Block {
    /// Unique id in the document.
    pub id: BlockId,
    /// What block this is.
    pub kind: BlockKind,
    /// Source bytes.
    pub range: Range<usize>,
    /// Source lines (`first..last + 1`).
    pub lines: Range<u32>,
    /// Child blocks (list items, quote content, table rows, ...).
    pub children: Vec<Block>,
    /// Inline content. A code block holds its code as `Text`; an HTML block
    /// holds its source as `Html`.
    pub inlines: Vec<Inline>,
}

/// Block kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    /// Paragraph.
    Paragraph,
    /// ATX or setext heading, level 1 to 6.
    Heading {
        /// Heading level.
        level: u8,
    },
    /// Indented or fenced code block.
    Code {
        /// First word of the info string of a fenced block (`rust`).
        lang: Option<String>,
        /// The whole info string, if not empty.
        info: Option<String>,
        /// Fenced (```` ``` ```` or `~~~`), not indented.
        fenced: bool,
    },
    /// Bullet or ordered list. Children are `Item`s.
    List {
        /// Start number of an ordered list; `None` for a bullet list.
        start: Option<u64>,
        /// No item holds a `Paragraph` block (the text sits in the item).
        tight: bool,
    },
    /// List item.
    Item {
        /// GFM task item: `Some(checked)`.
        task: Option<bool>,
    },
    /// Block quote, with a GFM alert kind (M-3).
    Quote {
        /// `> [!NOTE]` and the other alert kinds.
        alert: Option<AlertKind>,
    },
    /// GFM table. Children: one `TableHead`, then `TableRow`s.
    Table {
        /// Alignment of each column.
        align: Vec<Align>,
    },
    /// Header row of a table. Children are `TableCell`s.
    TableHead,
    /// Body row of a table. Children are `TableCell`s.
    TableRow,
    /// Table cell.
    TableCell,
    /// Raw HTML block.
    Html,
    /// Footnote definition `[^label]: ...`.
    FootnoteDef {
        /// The label, as written.
        label: String,
    },
    /// Thematic break (`---`).
    Rule,
}

/// GFM alert kinds (M-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    /// `[!NOTE]`
    Note,
    /// `[!TIP]`
    Tip,
    /// `[!IMPORTANT]`
    Important,
    /// `[!WARNING]`
    Warning,
    /// `[!CAUTION]`
    Caution,
}

/// Column alignment of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// No `:` in the delimiter row.
    None,
    /// `:--`
    Left,
    /// `:-:`
    Center,
    /// `--:`
    Right,
}

/// One inline element with its source range and children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    /// What inline this is.
    pub kind: InlineKind,
    /// Source bytes.
    pub range: Range<usize>,
    /// Children of `Emphasis`, `Strong`, `Strikethrough`, `Link` and
    /// `Image` (the alt text). Empty for the other kinds.
    pub children: Vec<Inline>,
}

/// Inline kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineKind {
    /// Text, with escapes and entities resolved (`&amp;` is `&`).
    /// Back-to-back text is one `Text`.
    Text(String),
    /// Code span, without the backticks.
    Code(String),
    /// Inline HTML (or HTML block source), as written.
    Html(String),
    /// Soft line break.
    SoftBreak,
    /// Hard line break.
    HardBreak,
    /// `*emphasis*`
    Emphasis,
    /// `**strong**`
    Strong,
    /// `~~strikethrough~~`
    Strikethrough,
    /// Link. Children are the link text.
    Link {
        /// Link target.
        dest: String,
        /// Link title, maybe empty.
        title: String,
        /// How the link was written.
        kind: LinkKind,
    },
    /// Image. Children are the alt text.
    Image {
        /// Image source.
        dest: String,
        /// Image title, maybe empty.
        title: String,
    },
    /// Footnote reference `[^label]`.
    FootnoteRef(String),
}

/// How a link was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](dest)`
    Inline,
    /// `[text][ref]`, `[text][]`, `[text]` with a definition.
    Reference,
    /// CommonMark `<https://...>`.
    Angle,
    /// CommonMark `<a@b.c>`. `dest` has no `mailto:`.
    AngleEmail,
    /// GFM extended autolink (C-10): bare `www.`, URL or e-mail.
    Autolink(AutolinkKind),
}

/// A heading, for anchors (M-6) and the outline (v1.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingRef {
    /// The heading block.
    pub block: BlockId,
    /// Heading level, 1 to 6.
    pub level: u8,
    /// Plain text of the heading (text and code spans; a line break is a
    /// space).
    pub text: String,
    /// Unique anchor with the GitHub rules (`#slug`).
    pub slug: String,
    /// Source bytes of the heading block.
    pub range: Range<usize>,
}

impl MdDoc {
    /// The number of words in the rendered text (status bar, PRD §6): text
    /// and code spans of all blocks. Not counted: markup, front matter,
    /// code blocks, HTML and the alt text of images. A word is a run of
    /// characters between white space.
    pub fn word_count(&self) -> usize {
        let mut text = String::new();
        self.blocks.iter().map(|b| b.word_count(&mut text)).sum()
    }
}

impl Block {
    /// Words of this block and its children; `buf` is scratch space.
    fn word_count(&self, buf: &mut String) -> usize {
        if matches!(self.kind, BlockKind::Code { .. } | BlockKind::Html) {
            return 0;
        }
        // All inlines of the block as one text, so `**a**b` is one word.
        buf.clear();
        for inline in &self.inlines {
            inline.plain_text(buf);
        }
        buf.split_whitespace().count()
            + self
                .children
                .iter()
                .map(|c| c.word_count(buf))
                .sum::<usize>()
    }

    /// This block and all blocks under it, parents first.
    pub fn walk(&self) -> Vec<&Block> {
        let mut out = vec![self];
        for c in &self.children {
            out.extend(c.walk());
        }
        out
    }
}

impl Inline {
    /// Plain text of this inline and its children (text and code; a line
    /// break is `\n`).
    pub fn plain_text(&self, out: &mut String) {
        match &self.kind {
            InlineKind::Text(t) | InlineKind::Code(t) => out.push_str(t),
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push('\n'),
            // GitHub uses the text content: alt text of images is not in it.
            InlineKind::Image { .. } => {}
            _ => self.children.iter().for_each(|c| c.plain_text(out)),
        }
    }
}
