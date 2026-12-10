//! What the preview shows, made from the block model (TDD §9.1).
//!
//! [`PreviewDoc::new`] turns an [`MdDoc`] into one [`Item`] for each list
//! item of the preview: the front matter, then one for each top-level block.
//! Inline styles are [`MdToken`]s and links are resolved targets. This model
//! has no colors, fonts or sizes: the renderer applies the theme and the
//! settings to it on each frame. So a theme change needs no new model, and a
//! test can check what the preview shows without pixels.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    ops::Range,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use sprig_markdown::{
    AlertKind, Align, Block, BlockKind, FrontMatterKind, Inline, InlineKind, LinkKind, MdDoc,
};
use sprig_theme::MdToken;

use super::text::PreviewText;

/// URL schemes that a link may open in another app (M-6). Other schemes
/// (for example `file:` or `javascript:`) do nothing.
const OPEN_SCHEMES: &[&str] = &["http", "https", "mailto", "ftp", "xmpp"];

/// Image sources that load over the network (M-5).
const REMOTE_IMAGE_SCHEMES: &[&str] = &["http", "https"];

/// Most remote images (different URLs) that one document loads (#59).
/// More show a placeholder, so one document cannot make very many
/// requests. A README with badges has a few dozen.
pub const MAX_REMOTE_IMAGES: usize = 200;

/// File extensions of Markdown files: a relative link to one of these opens
/// it in the app (M-6).
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd"];

/// The preview of one document.
#[derive(Debug, Clone, Default)]
pub struct PreviewDoc {
    /// The list items, in source order.
    pub items: Vec<Item>,
    /// Heading anchor (slug, without `#`) → index of the item that holds
    /// the heading.
    pub anchors: HashMap<String, usize>,
    /// Footnote label → index of the item that holds its definition.
    pub footnotes: HashMap<String, usize>,
    /// Words in the rendered text, for the status bar (PRD §6). Made with
    /// the parse, on the background executor.
    pub word_count: usize,
    /// The text that the preview shows, for find (E-8). Made with the
    /// parse, on the background executor.
    pub text: Arc<PreviewText>,
    /// A hash of the whole source text ([`source_hash`]). In a split mode
    /// the find bar of the editor marks its matches in the preview only
    /// if the editor has this text (not while a parse waits).
    pub source_hash: u64,
}

/// One item of the preview list: the front matter or one top-level block.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Source lines of the item (`first..last + 1`).
    pub lines: Range<u32>,
    /// The source byte where the item starts. The [`SourceRun`]s of the
    /// item count from it.
    pub start: usize,
    /// Hash of the source text of the item. With `lines`, the scroll anchor
    /// finds the same block in a new version of the document.
    pub source_hash: u64,
    /// What the item shows.
    pub node: Node,
}

/// A block as the preview shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// Front matter (M-10): a dim box that the user can collapse.
    FrontMatter {
        /// YAML or TOML.
        kind: FrontMatterKind,
        /// The text between the delimiter lines.
        text: String,
        /// Where `text` comes from in the source.
        source: Vec<SourceRun>,
    },
    /// Heading, level 1 to 6.
    Heading {
        /// Heading level.
        level: u8,
        /// The heading text.
        text: RichText,
    },
    /// Paragraph: text, with images on their own lines.
    Paragraph(Vec<Segment>),
    /// Code block, as plain monospace text in M0 (colors come in M1).
    Code {
        /// The language of a fenced block, if it has one.
        lang: Option<String>,
        /// The code, without the last line break.
        code: String,
        /// Where `code` comes from in the source.
        source: Vec<SourceRun>,
    },
    /// Bullet or ordered list.
    List(Vec<ListItem>),
    /// Block quote, or a GFM alert (M-3).
    Quote {
        /// The alert kind, if this is an alert.
        alert: Option<AlertKind>,
        /// The blocks in the quote.
        children: Vec<Node>,
    },
    /// GFM table.
    Table {
        /// Alignment of each column.
        align: Vec<Align>,
        /// The header cells.
        head: Vec<RichText>,
        /// The body rows.
        rows: Vec<Vec<RichText>>,
    },
    /// Raw HTML, shown as dim source text (no HTML rendering in v1.0).
    Html {
        /// The HTML source, without the last line break.
        html: String,
        /// Where `html` comes from in the source.
        source: Vec<SourceRun>,
    },
    /// Footnote definition.
    FootnoteDef {
        /// The label, as written.
        label: String,
        /// The blocks of the definition.
        children: Vec<Node>,
    },
    /// Thematic break.
    Rule,
}

/// One item of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// The marker in front of the item.
    pub marker: Marker,
    /// The item content.
    pub children: Vec<Node>,
}

/// The marker of a list item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    /// Bullet list item, with its list depth (0 for a top-level list).
    Bullet(usize),
    /// Ordered list item, with its number.
    Number(u64),
    /// Task item (read-only check glyph in v1.0).
    Task {
        /// Done or open.
        done: bool,
        /// The item number, if the task is in an ordered list.
        number: Option<u64>,
    },
}

/// A part of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    /// Text with inline styles.
    Text(RichText),
    /// An image (M-5).
    Image(ImageRef),
}

/// An image of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRef {
    /// Where the image comes from.
    pub source: ImageSource,
    /// The alt text.
    pub alt: String,
    /// The link around the image, if the image is in a link.
    pub link: Option<LinkTarget>,
}

/// Where an image comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    /// A local file, resolved from the document folder.
    Local(PathBuf),
    /// A remote URL (`http` or `https`).
    Remote(String),
    /// A remote URL after [`MAX_REMOTE_IMAGES`] others in the document: it
    /// does not load.
    RemoteOverLimit(String),
    /// A source that the preview does not load (for example `data:`).
    Unsupported(String),
}

/// Text with inline styles and links.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RichText {
    /// The text. A soft line break is a space; a hard line break is `\n`.
    pub text: String,
    /// Styled ranges of `text`, in order, not overlapping. Each has the
    /// tokens from the outermost to the innermost.
    pub spans: Vec<Span>,
    /// Link ranges of `text`, in order, not overlapping.
    pub links: Vec<Link>,
    /// Where `text` comes from in the source, in order (OQ-5 of #81: open
    /// at match maps a source match to the preview text).
    pub source: Vec<SourceRun>,
}

/// A part of a shown text and the source bytes that it comes from.
///
/// `source` counts from [`Item::start`], so a block that moves (an edit
/// above it) keeps the same runs, and the preview does not measure it
/// again ([`super::PreviewView::update_document`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRun {
    /// Bytes of the shown text.
    pub text: Range<usize>,
    /// Bytes of the source, from the item start.
    pub source: Range<usize>,
    /// Each byte of `text` is the byte at the same place in `source`.
    /// Else the run maps only as a whole: for example `\*` shows as `*`,
    /// and a soft line break shows as a space.
    pub exact: bool,
}

impl SourceRun {
    /// The run for `shown`, a text from the source bytes `source` of
    /// `text` (the whole document), which start `base` bytes into it. The
    /// run is exact if the source holds `shown` as it is (plain text, the
    /// code of a code span), else it maps as a whole.
    fn new(
        shown: Range<usize>,
        shown_text: &str,
        source: Range<usize>,
        text: &str,
        base: usize,
    ) -> Self {
        let relative = source.start - base..source.end - base;
        let found = text
            .get(source.clone())
            .and_then(|source_text| source_text.find(shown_text));
        match found {
            Some(at) if !shown_text.is_empty() => Self {
                text: shown,
                source: relative.start + at..relative.start + at + shown_text.len(),
                exact: true,
            },
            _ => Self {
                text: shown,
                source: relative,
                exact: false,
            },
        }
    }

    /// The source bytes (from the item start) of the shown bytes `text`,
    /// which must be in this run. The whole run if it is not exact.
    pub fn source_of(&self, text: Range<usize>) -> Range<usize> {
        if !self.exact {
            return self.source.clone();
        }
        let start = text.start.clamp(self.text.start, self.text.end) - self.text.start;
        let end = text.end.clamp(self.text.start, self.text.end) - self.text.start;
        self.source.start + start..self.source.start + end
    }

    /// The shown bytes of the source bytes `source` (from the item start),
    /// if the run has some of them. The whole run if it is not exact.
    pub fn text_of(&self, source: &Range<usize>) -> Option<Range<usize>> {
        let overlaps = source.start < self.source.end && self.source.start < source.end
            || source.is_empty() && self.source.contains(&source.start);
        if !overlaps {
            return None;
        }
        if !self.exact {
            return Some(self.text.clone());
        }
        let start = source.start.clamp(self.source.start, self.source.end) - self.source.start;
        let end = source.end.clamp(self.source.start, self.source.end) - self.source.start;
        Some(self.text.start + start..self.text.start + end)
    }

    /// The run cut to the shown bytes `keep`, which count from 0 after
    /// the cut. `None` if nothing of it is left.
    fn clip(&self, keep: &Range<usize>) -> Option<Self> {
        let start = self.text.start.clamp(keep.start, keep.end);
        let end = self.text.end.clamp(keep.start, keep.end);
        (start < end).then(|| Self {
            text: start - keep.start..end - keep.start,
            source: if self.exact {
                self.source_of(start..end)
            } else {
                self.source.clone()
            },
            exact: self.exact,
        })
    }
}

/// A styled range of a [`RichText`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Bytes of the text.
    pub range: Range<usize>,
    /// The token styles, outermost first. The innermost wins on a conflict.
    pub tokens: Vec<MdToken>,
}

/// A link range of a [`RichText`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Bytes of the text.
    pub range: Range<usize>,
    /// What a ⌘-click does.
    pub target: LinkTarget,
}

/// The target of a link (M-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// Open in the default app (browser, mail).
    Url(String),
    /// Scroll to the heading with this anchor (no `#`).
    Heading(String),
    /// Scroll to the definition of this footnote.
    Footnote(String),
    /// A local file. A Markdown file opens in the app, at the heading
    /// `anchor` if one is given.
    File {
        /// The file, resolved from the document folder (from the workspace
        /// folder if the link starts with `/`), without `.` and `..`.
        path: PathBuf,
        /// The heading anchor after `#`, if any.
        anchor: Option<String>,
    },
    /// A link that does nothing (an unknown scheme).
    None,
}

impl PreviewDoc {
    /// The preview of `doc`, parsed from `text`. `dir` is the folder of the
    /// document, for relative links and images. `root` is the workspace
    /// folder, for links and images that start with `/`, as on GitHub.
    /// Without it, such a path is a path of the file system.
    pub fn new(doc: &MdDoc, text: &str, dir: &Path, root: Option<&Path>) -> Self {
        let builder = Builder {
            dir,
            root,
            source: text,
            base: Cell::new(0),
            remote: RefCell::default(),
        };
        let mut items = Vec::with_capacity(doc.blocks.len() + 1);
        if let Some(front) = &doc.front_matter {
            let content = text[front.content.clone()].to_owned();
            let source = vec![SourceRun::new(
                0..content.len(),
                &content,
                front.content.clone(),
                text,
                front.range.start,
            )];
            items.push(Item {
                lines: doc.line_index.lines_of(&front.range),
                start: front.range.start,
                source_hash: source_hash(&text[front.range.clone()]),
                node: Node::FrontMatter {
                    kind: front.kind,
                    text: content,
                    source,
                },
            });
        }
        let first_block = items.len();
        items.extend(doc.blocks.iter().map(|block| {
            builder.base.set(block.range.start);
            Item {
                lines: block.lines.clone(),
                start: block.range.start,
                source_hash: source_hash(&text[block.range.clone()]),
                node: builder.node(block, 0),
            }
        }));
        // An id is in the item of the top-level block whose range has it.
        let item_of = |range: &Range<usize>| {
            let ix = doc
                .blocks
                .partition_point(|block| block.range.end <= range.start);
            first_block + ix.min(doc.blocks.len().saturating_sub(1))
        };
        let anchors = doc
            .headings
            .iter()
            .map(|heading| (heading.slug.clone(), item_of(&heading.range)))
            .collect();
        let footnotes = doc
            .blocks
            .iter()
            .flat_map(Block::walk)
            .filter_map(|block| match &block.kind {
                BlockKind::FootnoteDef { label } => Some((label.clone(), item_of(&block.range))),
                _ => None,
            })
            .collect();
        let preview_text = Arc::new(PreviewText::new(&items));
        Self {
            items,
            anchors,
            footnotes,
            word_count: doc.word_count(),
            text: preview_text,
            source_hash: source_hash(text),
        }
    }

    /// The index of the item that shows source line `line`: the last item
    /// that starts at or before it.
    pub fn item_at_line(&self, line: u32) -> usize {
        self.items
            .partition_point(|item| item.lines.start <= line)
            .saturating_sub(1)
    }

    /// Scroll sync (E-3, TDD §9.2): the item that shows source position
    /// `line` (a line number with a fraction for the part of the line), and
    /// how far into the item it is, from 0 to 1. A position in the blank
    /// lines after an item is at the end of that item. `None` if the
    /// document has no items.
    pub fn item_fraction_at_line(&self, line: f64) -> Option<(usize, f32)> {
        if self.items.is_empty() {
            return None;
        }
        let ix = self
            .items
            .partition_point(|item| f64::from(item.lines.start) <= line)
            .saturating_sub(1);
        let lines = &self.items[ix].lines;
        let len = f64::from(lines.end.saturating_sub(lines.start).max(1));
        let fraction = ((line - f64::from(lines.start)) / len).clamp(0., 1.);
        Some((ix, fraction as f32))
    }

    /// Scroll sync, the other way: the source position (a line number with
    /// a fraction) at `fraction` (0 to 1) of the item at `item_ix`.
    pub fn line_at_item_fraction(&self, item_ix: usize, fraction: f32) -> Option<f64> {
        let lines = &self.items.get(item_ix)?.lines;
        let len = f64::from(lines.end.saturating_sub(lines.start));
        Some(f64::from(lines.start) + len * f64::from(fraction.clamp(0., 1.)))
    }

    /// The item in this document that is the same block as `old` of an
    /// older version: the item with the same source text that starts
    /// nearest to the old line. If no item has the same text (the block
    /// was changed), the item at the old line. The `bool` says whether the
    /// block is the same.
    pub fn find_item(&self, old: &Item) -> (usize, bool) {
        let same = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.source_hash == old.source_hash)
            .min_by_key(|(_, item)| item.lines.start.abs_diff(old.lines.start));
        match same {
            Some((ix, _)) => (ix, true),
            None => (self.item_at_line(old.lines.start), false),
        }
    }
}

/// A hash of a source text: of a block (to find it again after an edit),
/// or of the whole document ([`PreviewDoc::source_hash`]).
pub(crate) fn source_hash(source: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

struct Builder<'a> {
    dir: &'a Path,
    root: Option<&'a Path>,
    /// The source text of the whole document.
    source: &'a str,
    /// The source byte where the item that is being made starts.
    base: Cell<usize>,
    /// The remote image URLs so far, for [`MAX_REMOTE_IMAGES`].
    remote: RefCell<HashSet<String>>,
}

impl Builder<'_> {
    /// The node of `block`. `depth` is the number of bullet lists around it.
    fn node(&self, block: &Block, depth: usize) -> Node {
        match &block.kind {
            BlockKind::Paragraph | BlockKind::TableCell => Node::Paragraph(self.segments(block)),
            BlockKind::Heading { level } => Node::Heading {
                level: *level,
                text: self.rich_text(&block.inlines),
            },
            BlockKind::Code { lang, .. } => {
                let (mut code, mut source) = self.plain(&block.inlines, Inline::plain_text);
                if code.ends_with('\n') {
                    code.pop();
                    clip_runs(&mut source, code.len());
                }
                Node::Code {
                    lang: lang.clone(),
                    code,
                    source,
                }
            }
            BlockKind::List { start, .. } => Node::List(
                block
                    .children
                    .iter()
                    .zip(0..)
                    .map(|(item, n)| self.list_item(item, *start, n, depth))
                    .collect(),
            ),
            // An item outside a list does not happen; show its content.
            BlockKind::Item { .. } => Node::Quote {
                alert: None,
                children: self.children(block, depth),
            },
            BlockKind::Quote { alert } => Node::Quote {
                alert: *alert,
                children: self.children(block, depth),
            },
            BlockKind::Table { align } => {
                let cells = |row: &Block| -> Vec<RichText> {
                    row.children
                        .iter()
                        .map(|cell| self.rich_text(&cell.inlines))
                        .collect()
                };
                let mut head = Vec::new();
                let mut rows = Vec::new();
                for row in &block.children {
                    match row.kind {
                        BlockKind::TableHead => head = cells(row),
                        _ => rows.push(cells(row)),
                    }
                }
                Node::Table {
                    align: align.clone(),
                    head,
                    rows,
                }
            }
            BlockKind::TableHead | BlockKind::TableRow => Node::Paragraph(
                block
                    .children
                    .iter()
                    .map(|cell| Segment::Text(self.rich_text(&cell.inlines)))
                    .collect(),
            ),
            BlockKind::Html => {
                let (mut html, mut source) = self.plain(&block.inlines, |inline, out| {
                    if let InlineKind::Html(html) = &inline.kind {
                        out.push_str(html);
                    }
                });
                html.truncate(html.trim_end_matches('\n').len());
                clip_runs(&mut source, html.len());
                Node::Html { html, source }
            }
            BlockKind::FootnoteDef { label } => Node::FootnoteDef {
                label: label.clone(),
                children: self.children(block, depth),
            },
            BlockKind::Rule => Node::Rule,
        }
    }

    /// The text of `inlines`, each one as `text_of` writes it, and a
    /// source run for each one.
    fn plain(
        &self,
        inlines: &[Inline],
        text_of: impl Fn(&Inline, &mut String),
    ) -> (String, Vec<SourceRun>) {
        let mut text = String::new();
        let mut source = Vec::with_capacity(inlines.len());
        for inline in inlines {
            let start = text.len();
            text_of(inline, &mut text);
            if start < text.len() {
                source.push(self.run(start..text.len(), &text[start..], &inline.range));
            }
        }
        (text, source)
    }

    /// The source run of the shown bytes `shown` (with the text
    /// `shown_text`) that come from the source bytes `source`.
    fn run(&self, shown: Range<usize>, shown_text: &str, source: &Range<usize>) -> SourceRun {
        SourceRun::new(
            shown,
            shown_text,
            source.clone(),
            self.source,
            self.base.get(),
        )
    }

    fn children(&self, block: &Block, depth: usize) -> Vec<Node> {
        block
            .children
            .iter()
            .map(|child| self.node(child, depth))
            .collect()
    }

    fn list_item(&self, item: &Block, start: Option<u64>, n: u64, depth: usize) -> ListItem {
        let task = match item.kind {
            BlockKind::Item { task } => task,
            _ => None,
        };
        let number = start.map(|start| start.saturating_add(n));
        let marker = match (task, number) {
            (Some(done), number) => Marker::Task { done, number },
            (None, Some(number)) => Marker::Number(number),
            (None, None) => Marker::Bullet(depth),
        };
        let child_depth = depth + usize::from(start.is_none());
        // A tight item holds its text itself (no paragraph block).
        let mut children = Vec::with_capacity(item.children.len() + 1);
        if !item.inlines.is_empty() {
            children.push(Node::Paragraph(self.segments(item)));
        }
        children.extend(item.children.iter().map(|c| self.node(c, child_depth)));
        ListItem { marker, children }
    }

    /// The segments of a block with inlines: text, with each image as a
    /// segment of its own.
    fn segments(&self, block: &Block) -> Vec<Segment> {
        let mut out = TextBuilder::new(self);
        out.inlines(&block.inlines);
        out.finish()
    }

    /// Text with no images: an image shows its alt text.
    fn rich_text(&self, inlines: &[Inline]) -> RichText {
        let mut out = TextBuilder::new(self);
        out.images_as_text = true;
        out.inlines(inlines);
        let mut segments = out.finish();
        match segments.pop() {
            Some(Segment::Text(text)) => text,
            _ => RichText::default(),
        }
    }

    fn link_target(&self, dest: &str, kind: LinkKind) -> LinkTarget {
        if kind == LinkKind::AngleEmail {
            return LinkTarget::Url(format!("mailto:{dest}"));
        }
        if let Some(anchor) = dest.strip_prefix('#') {
            return LinkTarget::Heading(percent_decode(anchor));
        }
        if let Some(scheme) = scheme(dest) {
            return if OPEN_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) {
                LinkTarget::Url(dest.to_owned())
            } else {
                LinkTarget::None
            };
        }
        let (path, anchor) = match dest.split_once('#') {
            Some((path, anchor)) => (path, Some(percent_decode(anchor))),
            None => (dest, None),
        };
        // A query (`?raw=true`) means nothing for a local file.
        let path = path.split('?').next().unwrap_or_default();
        // No path (`?x` or `?x#a`) is this document.
        if path.is_empty() {
            return anchor.map_or(LinkTarget::None, LinkTarget::Heading);
        }
        LinkTarget::File {
            path: self.resolve(path),
            anchor,
        }
    }

    /// The file that the link or image path `path` (with `%XX` escapes)
    /// means.
    fn resolve(&self, path: &str) -> PathBuf {
        let path = percent_decode(path);
        let joined = match self.root {
            Some(root) if path.starts_with('/') => root.join(path.trim_start_matches('/')),
            _ => self.dir.join(path),
        };
        normalize(&joined)
    }

    fn image_source(&self, dest: &str) -> ImageSource {
        match scheme(dest) {
            Some(scheme)
                if REMOTE_IMAGE_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) =>
            {
                let mut remote = self.remote.borrow_mut();
                if remote.contains(dest) || remote.len() < MAX_REMOTE_IMAGES {
                    remote.insert(dest.to_owned());
                    ImageSource::Remote(dest.to_owned())
                } else {
                    ImageSource::RemoteOverLimit(dest.to_owned())
                }
            }
            Some(_) => ImageSource::Unsupported(dest.to_owned()),
            None => {
                let path = dest.split(['?', '#']).next().unwrap_or_default();
                ImageSource::Local(self.resolve(path))
            }
        }
    }
}

/// Builds the segments of a paragraph: walks the inlines with a stack of
/// tokens and links.
struct TextBuilder<'a, 'b> {
    builder: &'b Builder<'a>,
    /// Show an image as its alt text (headings, table cells).
    images_as_text: bool,
    tokens: Vec<MdToken>,
    link: Option<(usize, LinkTarget)>,
    current: RichText,
    segments: Vec<Segment>,
}

impl<'a, 'b> TextBuilder<'a, 'b> {
    fn new(builder: &'b Builder<'a>) -> Self {
        Self {
            builder,
            images_as_text: false,
            tokens: Vec::new(),
            link: None,
            current: RichText::default(),
            segments: Vec::new(),
        }
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        inlines.iter().for_each(|inline| self.inline(inline));
    }

    /// Add `text`, which comes from the source bytes `source`.
    fn push_text(&mut self, text: &str, source: &Range<usize>) {
        if text.is_empty() {
            return;
        }
        let start = self.current.text.len();
        self.current.text.push_str(text);
        let range = start..self.current.text.len();
        self.current
            .source
            .push(self.builder.run(range.clone(), text, source));
        if self.tokens.is_empty() {
            return;
        }
        // Join with the span before if it has the same tokens.
        match self.current.spans.last_mut() {
            Some(last) if last.range.end == start && last.tokens == self.tokens => {
                last.range.end = range.end;
            }
            _ => self.current.spans.push(Span {
                range,
                tokens: self.tokens.clone(),
            }),
        }
    }

    fn styled(&mut self, token: MdToken, children: &[Inline]) {
        self.tokens.push(token);
        self.inlines(children);
        self.tokens.pop();
    }

    fn inline(&mut self, inline: &Inline) {
        match &inline.kind {
            InlineKind::Text(text) => self.push_text(text, &inline.range),
            InlineKind::Code(code) => {
                self.tokens.push(MdToken::CodeInline);
                self.push_text(code, &inline.range);
                self.tokens.pop();
            }
            InlineKind::Html(html) => {
                self.tokens.push(MdToken::Html);
                self.push_text(html, &inline.range);
                self.tokens.pop();
            }
            // A soft break shows as a space: not exact (the source has a
            // line break).
            InlineKind::SoftBreak => self.push_text(" ", &inline.range),
            InlineKind::HardBreak => self.push_text("\n", &inline.range),
            InlineKind::Emphasis => self.styled(MdToken::Emphasis, &inline.children),
            InlineKind::Strong => self.styled(MdToken::Strong, &inline.children),
            InlineKind::Strikethrough => self.styled(MdToken::Strikethrough, &inline.children),
            InlineKind::Link { dest, kind, .. } => {
                let target = self.builder.link_target(dest, *kind);
                self.start_link(target);
                self.styled(MdToken::LinkText, &inline.children);
                self.end_link();
            }
            InlineKind::Image { dest, .. } => {
                let alt = alt_text(inline);
                if self.images_as_text {
                    self.tokens.push(MdToken::ImageAlt);
                    self.push_text(&alt, &inline.range);
                    self.tokens.pop();
                    return;
                }
                let link = self.link.as_ref().map(|(_, target)| target.clone());
                self.break_segment();
                self.segments.push(Segment::Image(ImageRef {
                    source: self.builder.image_source(dest),
                    alt,
                    link,
                }));
            }
            InlineKind::FootnoteRef(label) => {
                self.start_link(LinkTarget::Footnote(label.clone()));
                self.tokens.push(MdToken::Footnote);
                self.push_text(&format!("[{label}]"), &inline.range);
                self.tokens.pop();
                self.end_link();
            }
        }
    }

    fn start_link(&mut self, target: LinkTarget) {
        self.link = Some((self.current.text.len(), target));
    }

    fn end_link(&mut self) {
        if let Some((start, target)) = self.link.take() {
            let end = self.current.text.len();
            if start < end {
                self.current.links.push(Link {
                    range: start..end,
                    target,
                });
            }
        }
    }

    /// End the text segment before an image. An open link goes on in the
    /// next segment.
    fn break_segment(&mut self) {
        let open_link = self.link.as_ref().map(|(_, target)| target.clone());
        self.end_link();
        let text = std::mem::take(&mut self.current);
        if let Some(text) = trim_breaks(text) {
            self.segments.push(Segment::Text(text));
        }
        if let Some(target) = open_link {
            self.start_link(target);
        }
    }

    fn finish(mut self) -> Vec<Segment> {
        self.end_link();
        let text = std::mem::take(&mut self.current);
        if self.images_as_text {
            return vec![Segment::Text(text)];
        }
        if let Some(text) = trim_breaks(text) {
            self.segments.push(Segment::Text(text));
        }
        self.segments
    }
}

/// `text` without the line breaks and spaces at its ends (they are left
/// over at an image), or `None` if nothing is left.
fn trim_breaks(mut text: RichText) -> Option<RichText> {
    let is_break = |c: char| c == ' ' || c == '\n';
    let end = text.text.trim_end_matches(is_break).len();
    let start = text.text.len() - text.text.trim_start_matches(is_break).len();
    if start >= end {
        return None;
    }
    let clip = |range: &Range<usize>| {
        let range = range.start.clamp(start, end) - start..range.end.clamp(start, end) - start;
        (!range.is_empty()).then_some(range)
    };
    text.spans = text
        .spans
        .iter()
        .filter_map(|span| {
            Some(Span {
                range: clip(&span.range)?,
                tokens: span.tokens.clone(),
            })
        })
        .collect();
    text.links = text
        .links
        .iter()
        .filter_map(|link| {
            Some(Link {
                range: clip(&link.range)?,
                target: link.target.clone(),
            })
        })
        .collect();
    text.source = text
        .source
        .iter()
        .filter_map(|run| run.clip(&(start..end)))
        .collect();
    text.text = text.text[start..end].to_owned();
    Some(text)
}

/// Cut the runs of a text that was cut to its first `len` bytes.
fn clip_runs(runs: &mut Vec<SourceRun>, len: usize) {
    *runs = runs.iter().filter_map(|run| run.clip(&(0..len))).collect();
}

/// The alt text of an image: the plain text of its children.
fn alt_text(image: &Inline) -> String {
    let mut alt = String::new();
    image.children.iter().for_each(|c| c.plain_text(&mut alt));
    alt
}

/// The URL scheme of `dest` (`https` in `https://x`), if it has one. A
/// Windows drive (`C:`) or a path with `:` after a `/` has none.
fn scheme(dest: &str) -> Option<&str> {
    let (scheme, _) = dest.split_once(':')?;
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    // One letter is a drive, not a scheme.
    (valid && scheme.len() > 1).then_some(scheme)
}

/// `path` without `.` and `..`, so that one file has one path. It works on
/// the text of the path, as a URL does: it does not read the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                // Nothing is above the root.
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(component),
            },
            _ => out.push(component),
        }
    }
    out
}

/// Decode `%XX` escapes (for example `%20` in a file name). A bad escape,
/// or bytes that are not UTF-8, stay as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            // Two hex digits make one byte (hi * 16 + lo), never over 255.
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(src: &str) -> PreviewDoc {
        let doc = sprig_markdown::parse(src, 1);
        PreviewDoc::new(&doc, src, Path::new("/w/docs"), Some(Path::new("/w")))
    }

    fn only_text(doc: &PreviewDoc) -> &RichText {
        match &doc.items[0].node {
            Node::Paragraph(segments) => match &segments[..] {
                [Segment::Text(text)] => text,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn scroll_sync_maps_lines_to_items_and_back() {
        // Lines: 0 "# A", 1 "", 2..=5 paragraph (4 lines), 6 "", 7 "b".
        let doc = preview("# A\n\nl1\nl2\nl3\nl4\n\nb\n");
        assert_eq!(doc.items.len(), 3);
        assert_eq!(doc.item_fraction_at_line(0.), Some((0, 0.)));
        assert_eq!(doc.item_fraction_at_line(3.), Some((1, 0.25)));
        // A blank line after an item is at its end.
        assert_eq!(doc.item_fraction_at_line(6.5), Some((1, 1.)));
        assert_eq!(doc.item_fraction_at_line(7.), Some((2, 0.)));
        assert_eq!(doc.line_at_item_fraction(1, 0.25), Some(3.));
        assert_eq!(doc.line_at_item_fraction(1, 1.), Some(6.));
        assert_eq!(doc.line_at_item_fraction(3, 0.), None);
        assert_eq!(PreviewDoc::default().item_fraction_at_line(0.), None);
    }

    #[test]
    fn scroll_sync_before_the_first_item_is_its_top() {
        let doc = preview("\n\n# A\n");
        assert_eq!(doc.item_fraction_at_line(0.), Some((0, 0.)));
    }

    #[test]
    fn inline_styles_nest() {
        let doc = preview("a **b *c*** `d`\n");
        let text = only_text(&doc);
        assert_eq!(text.text, "a b c d");
        let spans: Vec<_> = text
            .spans
            .iter()
            .map(|s| (&text.text[s.range.clone()], s.tokens.clone()))
            .collect();
        assert_eq!(
            spans,
            [
                ("b ", vec![MdToken::Strong]),
                ("c", vec![MdToken::Strong, MdToken::Emphasis]),
                ("d", vec![MdToken::CodeInline]),
            ]
        );
    }

    #[test]
    fn link_targets_resolve() {
        let doc = preview(
            "[a](#Some%20Head) [b](other.md#x) [c](https://e.com) [d](javascript:x) \
             <me@e.com> [e](../my%20file.md) [f](C:/x.md)\n",
        );
        let targets: Vec<_> = only_text(&doc)
            .links
            .iter()
            .map(|l| l.target.clone())
            .collect();
        assert_eq!(
            targets,
            [
                LinkTarget::Heading("Some Head".into()),
                LinkTarget::File {
                    path: "/w/docs/other.md".into(),
                    anchor: Some("x".into())
                },
                LinkTarget::Url("https://e.com".into()),
                LinkTarget::None,
                LinkTarget::Url("mailto:me@e.com".into()),
                LinkTarget::File {
                    path: "/w/my file.md".into(),
                    anchor: None
                },
                LinkTarget::File {
                    path: "/w/docs/C:/x.md".into(),
                    anchor: None
                },
            ]
        );
    }

    #[test]
    fn a_link_with_no_path_is_this_document() {
        let doc = preview("[a](?plain=1#usage) [b](?plain=1)\n");
        let targets: Vec<_> = only_text(&doc).links.iter().map(|l| &l.target).collect();
        assert_eq!(
            targets,
            [&LinkTarget::Heading("usage".into()), &LinkTarget::None]
        );
    }

    #[test]
    fn a_leading_slash_starts_at_the_workspace_folder() {
        let doc = preview("[a](/guide.md) ![b](/img/b.png)\n");
        let Node::Paragraph(segments) = &doc.items[0].node else {
            panic!()
        };
        assert!(matches!(
            &segments[0],
            Segment::Text(t) if t.links[0].target == LinkTarget::File {
                path: "/w/guide.md".into(),
                anchor: None
            }
        ));
        assert!(matches!(
            &segments[1],
            Segment::Image(ImageRef { source: ImageSource::Local(path), .. })
                if path == Path::new("/w/img/b.png")
        ));
    }

    #[test]
    fn paths_lose_dot_components() {
        for (path, want) in [
            ("/w/docs/../docs/./a.md", "/w/docs/a.md"),
            ("/../a.md", "/a.md"),
            ("a/../../b.md", "../b.md"),
        ] {
            assert_eq!(normalize(Path::new(path)), Path::new(want), "{path}");
        }
    }

    #[test]
    fn ordered_tasks_keep_their_numbers() {
        let doc = preview("3. [ ] a\n4. [x] b\n");
        let Node::List(items) = &doc.items[0].node else {
            panic!()
        };
        let markers: Vec<_> = items.iter().map(|i| i.marker).collect();
        assert_eq!(
            markers,
            [
                Marker::Task {
                    done: false,
                    number: Some(3)
                },
                Marker::Task {
                    done: true,
                    number: Some(4)
                },
            ]
        );
    }

    #[test]
    fn images_get_their_own_segment() {
        let doc = preview("Look:\n![a *b*](img/x%201.png) and [![l](https://e.com/i.png)](y.md)\n");
        let Node::Paragraph(segments) = &doc.items[0].node else {
            panic!()
        };
        assert_eq!(segments.len(), 4, "{segments:?}");
        assert!(matches!(&segments[0], Segment::Text(t) if t.text == "Look:"));
        assert_eq!(
            segments[1],
            Segment::Image(ImageRef {
                source: ImageSource::Local("/w/docs/img/x 1.png".into()),
                alt: "a b".into(),
                link: None,
            })
        );
        assert!(matches!(&segments[2], Segment::Text(t) if t.text == "and"));
        assert!(matches!(
            &segments[3],
            Segment::Image(ImageRef {
                source: ImageSource::Remote(_),
                link: Some(LinkTarget::File { .. }),
                ..
            })
        ));
    }

    #[test]
    fn remote_images_over_the_limit_do_not_load() {
        // The limit counts different URLs: the same URL again still loads.
        let mut src = String::from("![a](https://e.com/0.png)\n\n");
        for n in 0..=MAX_REMOTE_IMAGES {
            src.push_str(&format!("![a](https://e.com/{n}.png)\n\n"));
        }
        let doc = preview(&src);
        let sources: Vec<_> = doc
            .items
            .iter()
            .map(|item| match &item.node {
                Node::Paragraph(segments) => match &segments[..] {
                    [Segment::Image(image)] => image.source.clone(),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(sources.len(), MAX_REMOTE_IMAGES + 2);
        assert!(
            sources[..=MAX_REMOTE_IMAGES]
                .iter()
                .all(|s| matches!(s, ImageSource::Remote(_)))
        );
        assert_eq!(
            sources[MAX_REMOTE_IMAGES + 1],
            ImageSource::RemoteOverLimit(format!("https://e.com/{MAX_REMOTE_IMAGES}.png"))
        );
    }

    #[test]
    fn anchors_point_at_top_level_items() {
        let doc = preview("---\nt: 1\n---\n# A\n\n> ## B\n\nx[^n]\n\n[^n]: note\n");
        assert!(matches!(doc.items[0].node, Node::FrontMatter { .. }));
        assert_eq!(doc.anchors["a"], 1);
        assert_eq!(doc.anchors["b"], 2);
        assert_eq!(doc.footnotes["n"], 4);
        assert_eq!(doc.item_at_line(0), 0);
        assert_eq!(doc.item_at_line(4), 1);
        assert_eq!(doc.item_at_line(5), 2);
        assert_eq!(doc.item_at_line(100), doc.items.len() - 1);
    }

    #[test]
    fn find_item_follows_the_block_text() {
        let old = preview("# A\n\nx\n\n# B\n\nx\n");
        let new = preview("new\n\n# A\n\nx\n\n# B\n\nx\n");
        // "# B" moved down two lines.
        assert_eq!(new.find_item(&old.items[2]), (3, true));
        // Two "x" blocks: the one nearest to the old line.
        assert_eq!(new.find_item(&old.items[1]), (2, true));
        // A changed block: the item at the old line.
        let changed = preview("# A\n\ny\n\n# B\n\nz\n");
        assert_eq!(changed.find_item(&old.items[1]), (1, false));
    }

    #[test]
    fn list_markers() {
        let doc = preview("3. a\n4. b\n\n- [x] c\n- d\n  - e\n");
        let Node::List(items) = &doc.items[0].node else {
            panic!()
        };
        let markers: Vec<_> = items.iter().map(|i| i.marker).collect();
        assert_eq!(markers, [Marker::Number(3), Marker::Number(4)]);
        let Node::List(items) = &doc.items[1].node else {
            panic!()
        };
        assert_eq!(
            items[0].marker,
            Marker::Task {
                done: true,
                number: None
            }
        );
        assert_eq!(items[1].marker, Marker::Bullet(0));
        let Node::List(nested) = &items[1].children[1] else {
            panic!()
        };
        assert_eq!(nested[0].marker, Marker::Bullet(1));
    }

    #[test]
    fn schemes_and_percent_escapes() {
        assert_eq!(scheme("https://x"), Some("https"));
        assert_eq!(scheme("C:/x"), None);
        assert_eq!(scheme("a/b:c"), None);
        assert_eq!(scheme("x.md"), None);
        assert_eq!(percent_decode("a%20b%zz%"), "a b%zz%");
        assert_eq!(percent_decode("%C3%A9"), "é");
        assert_eq!(percent_decode("%FF"), "%FF");
    }
}
