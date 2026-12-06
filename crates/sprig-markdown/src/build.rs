//! Build the block model from pulldown-cmark events.

use std::collections::BTreeMap;
use std::ops::Range;

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, LinkType, MetadataBlockKind, Parser, Tag,
    TagEnd,
};

use crate::autolink::{self, Kind};
use crate::{
    AlertKind, Align, Block, BlockId, BlockKind, FrontMatter, FrontMatterKind, HeadingRef, Inline,
    InlineKind, LineIndex, LinkKind, MdDoc, Slugger, front_matter_options, options,
};

/// Parse `src` into the block model. `version` is the document version the
/// text comes from (TDD §6.3); it is copied into the result.
///
/// Front matter counts only at the start of `src` (M-10, #73): the text
/// after it is parsed with no metadata block options.
pub fn parse(src: &str, version: u64) -> MdDoc {
    let (front_matter, body_start) = front_matter_events(src);
    let body = &src[body_start..];
    let events = Parser::new_ext(body, options())
        .into_offset_iter()
        .collect();
    let (events, autolinks) = autolink::with_autolinks(body, events);
    let mut b = Builder {
        src,
        line_index: LineIndex::new(src),
        stack: Vec::new(),
        blocks: Vec::new(),
        front_matter: None,
        headings: Vec::new(),
        footnotes: BTreeMap::new(),
        slugger: Slugger::new(),
        next_id: 0,
    };
    for (ev, range) in front_matter {
        b.event(ev, range, None);
    }
    let mut autolinks = autolinks.into_iter().peekable();
    for (ix, (ev, range)) in events.into_iter().enumerate() {
        let kind = autolinks.next_if(|&(at, _)| at == ix).map(|(_, k)| k);
        // Body ranges are in `body`; the model has ranges in `src`.
        b.event(ev, range.start + body_start..range.end + body_start, kind);
    }
    MdDoc {
        version,
        front_matter: b.front_matter,
        blocks: b.blocks,
        line_index: b.line_index,
        headings: b.headings,
        footnotes: b.footnotes,
    }
}

/// The UTF-8 byte order mark, if a text still has one.
const BOM: &str = "\u{feff}";

/// The events of the front matter at the start of `src` (after a BOM),
/// and the byte offset where the body starts after it. No front matter:
/// no events, and the body starts at 0.
///
/// pulldown-cmark decides what a metadata block is, but it only gets the
/// text up to the first line that can close one. So a block later in the
/// file cannot be front matter, and the cost does not grow with the file.
fn front_matter_events(src: &str) -> (autolink::Events<'_>, usize) {
    let start = if src.starts_with(BOM) { BOM.len() } else { 0 };
    let Some(head_end) = front_matter_head_end(&src[start..]) else {
        return (Vec::new(), 0);
    };
    // pulldown-cmark does not skip a BOM: give it the text after it.
    let head = &src[start..start + head_end];
    let mut events: autolink::Events<'_> = Parser::new_ext(head, front_matter_options())
        .into_offset_iter()
        .collect();
    let Some((Event::Start(Tag::MetadataBlock(_)), _)) = events.first() else {
        return (Vec::new(), 0);
    };
    let Some(end) = events
        .iter()
        .position(|(ev, _)| matches!(ev, Event::End(TagEnd::MetadataBlock(_))))
    else {
        return (Vec::new(), 0);
    };
    events.truncate(end + 1);
    for (_, range) in &mut events {
        *range = range.start + start..range.end + start;
    }
    let body_start = events[end].1.end;
    (events, body_start)
}

/// If `text` starts with a line of `---` or `+++` (spaces after it are
/// allowed), the end of the first later line that can close it (`---` or
/// `...` for YAML, `+++` for TOML, with the line end). Else `None`.
fn front_matter_head_end(text: &str) -> Option<usize> {
    let mut lines = text.split_inclusive('\n');
    let open = lines.next()?.trim_end();
    let closes: &[&str] = match open {
        "---" => &["---", "..."],
        "+++" => &["+++"],
        _ => return None,
    };
    let mut end = text.find('\n')? + 1;
    for line in lines {
        end += line.len();
        if closes.contains(&line.trim_end_matches(['\r', '\n']).trim_end_matches(' ')) {
            return Some(end);
        }
    }
    None
}

/// An open element.
enum Frame {
    Block(Block),
    Inline(Inline),
    /// Front matter: its text is not content.
    FrontMatter(FrontMatter),
    /// A tag the §6.1 options do not turn on; its content goes to the parent.
    Transparent,
}

struct Builder<'s> {
    src: &'s str,
    line_index: LineIndex,
    stack: Vec<Frame>,
    blocks: Vec<Block>,
    front_matter: Option<FrontMatter>,
    headings: Vec<HeadingRef>,
    footnotes: BTreeMap<String, BlockId>,
    slugger: Slugger,
    next_id: u32,
}

impl Builder<'_> {
    fn event(&mut self, ev: Event<'_>, range: Range<usize>, autolink: Option<Kind>) {
        match ev {
            Event::Start(tag) => {
                let frame = self.open(tag, range, autolink);
                self.stack.push(frame);
            }
            Event::End(_) => {
                let frame = self.stack.pop().expect("pulldown-cmark balances tags");
                self.close(frame);
            }
            Event::Text(t) => {
                if let Some(Frame::FrontMatter(fm)) = self.stack.last_mut() {
                    fm.content = range;
                } else {
                    self.leaf(InlineKind::Text(t.into_string()), range);
                }
            }
            Event::Code(t) => self.leaf(InlineKind::Code(t.into_string()), range),
            Event::Html(t) | Event::InlineHtml(t) => {
                self.leaf(InlineKind::Html(t.into_string()), range)
            }
            Event::FootnoteReference(l) => {
                self.leaf(InlineKind::FootnoteRef(l.into_string()), range)
            }
            Event::SoftBreak => self.leaf(InlineKind::SoftBreak, range),
            Event::HardBreak => self.leaf(InlineKind::HardBreak, range),
            Event::Rule => {
                let block = self.new_block(BlockKind::Rule, range);
                self.push_block(block);
            }
            Event::TaskListMarker(checked) => {
                // In a loose list the marker is inside the item's paragraph,
                // so search down for the item.
                if let Some(task) = self.stack.iter_mut().rev().find_map(|f| match f {
                    Frame::Block(Block {
                        kind: BlockKind::Item { task },
                        ..
                    }) => Some(task),
                    _ => None,
                }) {
                    *task = Some(checked);
                }
            }
            // Math is not in the §6.1 options. Keep its source as text.
            Event::InlineMath(t) | Event::DisplayMath(t) => {
                self.leaf(InlineKind::Text(t.into_string()), range)
            }
        }
    }

    fn open(&mut self, tag: Tag<'_>, range: Range<usize>, autolink: Option<Kind>) -> Frame {
        let block = |b: &mut Self, kind| Frame::Block(b.new_block(kind, range.clone()));
        let inline = |kind| {
            Frame::Inline(Inline {
                kind,
                range: range.clone(),
                children: Vec::new(),
            })
        };
        match tag {
            Tag::Paragraph => block(self, BlockKind::Paragraph),
            Tag::Heading { level, .. } => block(self, BlockKind::Heading { level: level as u8 }),
            Tag::BlockQuote(kind) => block(
                self,
                BlockKind::Quote {
                    alert: kind.map(alert_kind),
                },
            ),
            Tag::CodeBlock(kind) => {
                let (info, fenced) = match kind {
                    CodeBlockKind::Fenced(info) => (non_empty(info.trim()), true),
                    CodeBlockKind::Indented => (None, false),
                };
                let lang = info
                    .as_deref()
                    .and_then(|i| i.split_whitespace().next())
                    .map(str::to_owned);
                block(self, BlockKind::Code { lang, info, fenced })
            }
            Tag::HtmlBlock => block(self, BlockKind::Html),
            Tag::List(start) => block(self, BlockKind::List { start, tight: true }),
            Tag::Item => block(self, BlockKind::Item { task: None }),
            Tag::FootnoteDefinition(label) => block(
                self,
                BlockKind::FootnoteDef {
                    label: label.into_string(),
                },
            ),
            Tag::Table(align) => block(
                self,
                BlockKind::Table {
                    align: align.into_iter().map(align_kind).collect(),
                },
            ),
            Tag::TableHead => block(self, BlockKind::TableHead),
            Tag::TableRow => block(self, BlockKind::TableRow),
            Tag::TableCell => block(self, BlockKind::TableCell),
            Tag::Emphasis => inline(InlineKind::Emphasis),
            Tag::Strong => inline(InlineKind::Strong),
            Tag::Strikethrough => inline(InlineKind::Strikethrough),
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => inline(InlineKind::Link {
                dest: dest_url.into_string(),
                title: title.into_string(),
                kind: match autolink {
                    Some(k) => LinkKind::Autolink(k),
                    None => link_kind(link_type),
                },
            }),
            Tag::Image {
                dest_url, title, ..
            } => inline(InlineKind::Image {
                dest: dest_url.into_string(),
                title: title.into_string(),
            }),
            Tag::MetadataBlock(kind) => Frame::FrontMatter(FrontMatter {
                kind: match kind {
                    MetadataBlockKind::YamlStyle => FrontMatterKind::Yaml,
                    MetadataBlockKind::PlusesStyle => FrontMatterKind::Toml,
                },
                // An empty block has no text event: content is empty.
                content: range.end..range.end,
                range,
            }),
            // Not in the §6.1 options.
            Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript => Frame::Transparent,
        }
    }

    fn close(&mut self, frame: Frame) {
        match frame {
            Frame::Block(mut block) => {
                match &mut block.kind {
                    BlockKind::Heading { level } => {
                        let mut text = String::new();
                        block.inlines.iter().for_each(|i| i.plain_text(&mut text));
                        // GitHub removes a line break from the anchor, but
                        // the words stay apart in the text.
                        let slug = self.slugger.slug(&text);
                        let text = text.replace('\n', " ");
                        self.headings.push(HeadingRef {
                            block: block.id,
                            level: *level,
                            slug,
                            text,
                            range: block.range.clone(),
                        });
                    }
                    BlockKind::List { tight, .. } => {
                        *tight = !block.children.iter().any(|item| {
                            item.children.iter().any(|c| c.kind == BlockKind::Paragraph)
                        });
                    }
                    BlockKind::FootnoteDef { label } => {
                        self.footnotes.insert(label.clone(), block.id);
                    }
                    _ => {}
                }
                self.push_block(block);
            }
            Frame::Inline(inline) => self.push_inline(inline),
            Frame::FrontMatter(fm) => self.front_matter = Some(fm),
            Frame::Transparent => {}
        }
    }

    fn new_block(&mut self, kind: BlockKind, range: Range<usize>) -> Block {
        let id = BlockId(self.next_id);
        self.next_id += 1;
        Block {
            id,
            kind,
            lines: self.line_index.lines_of(&range),
            range,
            children: Vec::new(),
            inlines: Vec::new(),
        }
    }

    fn push_block(&mut self, mut block: Block) {
        let line_index = &self.line_index;
        let siblings = match self.stack.iter_mut().rev().find_map(|f| match f {
            Frame::Block(b) => Some(&mut b.children),
            _ => None,
        }) {
            Some(children) => children,
            None => &mut self.blocks,
        };
        // pulldown-cmark can start a block on the `\n` before it, which is
        // the last byte of the block before (for example a nested list after
        // a footnote definition in an item). Keep siblings in order.
        if let Some(prev) = siblings.last() {
            clamp_start(&mut block, prev.range.end, line_index);
        }
        siblings.push(block);
    }

    fn leaf(&mut self, kind: InlineKind, range: Range<usize>) {
        self.push_inline(Inline {
            kind,
            range,
            children: Vec::new(),
        });
    }

    /// Add an inline to the open inline or block. Back-to-back text (also
    /// over a `\` escape) and back-to-back HTML merge into one inline.
    fn push_inline(&mut self, inline: Inline) {
        let src = self.src;
        let list = match self.stack.iter_mut().rev().find_map(|f| match f {
            Frame::Block(b) => Some(&mut b.inlines),
            Frame::Inline(i) => Some(&mut i.children),
            _ => None,
        }) {
            Some(list) => list,
            // Inline content outside any block: pulldown-cmark does not make
            // this with the §6.1 options. Drop it rather than fail.
            None => return,
        };
        if let Some(last) = list.last_mut() {
            let joins = last.range.end == inline.range.start
                || (last.range.end + 1 == inline.range.start
                    && src.as_bytes()[last.range.end] == b'\\');
            if joins {
                match (&mut last.kind, &inline.kind) {
                    (InlineKind::Text(a), InlineKind::Text(b))
                    | (InlineKind::Html(a), InlineKind::Html(b)) => {
                        a.push_str(b);
                        last.range.end = inline.range.end;
                        return;
                    }
                    _ => {}
                }
            }
        }
        list.push(inline);
    }
}

/// Move the start of `block` (and of its children and inlines) to at least
/// `min`, and update its lines.
fn clamp_start(block: &mut Block, min: usize, line_index: &LineIndex) {
    if block.range.start >= min {
        return;
    }
    block.range.start = min.min(block.range.end);
    block.lines = line_index.lines_of(&block.range);
    let min = block.range.start;
    for c in &mut block.children {
        clamp_start(c, min, line_index);
    }
    for i in &mut block.inlines {
        clamp_inline_start(i, min);
    }
}

fn clamp_inline_start(inline: &mut Inline, min: usize) {
    if inline.range.start >= min {
        return;
    }
    inline.range.start = min.min(inline.range.end);
    for c in &mut inline.children {
        clamp_inline_start(c, inline.range.start);
    }
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

fn alert_kind(k: BlockQuoteKind) -> AlertKind {
    match k {
        BlockQuoteKind::Note => AlertKind::Note,
        BlockQuoteKind::Tip => AlertKind::Tip,
        BlockQuoteKind::Important => AlertKind::Important,
        BlockQuoteKind::Warning => AlertKind::Warning,
        BlockQuoteKind::Caution => AlertKind::Caution,
    }
}

fn align_kind(a: Alignment) -> Align {
    match a {
        Alignment::None => Align::None,
        Alignment::Left => Align::Left,
        Alignment::Center => Align::Center,
        Alignment::Right => Align::Right,
    }
}

fn link_kind(t: LinkType) -> LinkKind {
    match t {
        LinkType::Autolink => LinkKind::Angle,
        LinkType::Email => LinkKind::AngleEmail,
        LinkType::Inline => LinkKind::Inline,
        LinkType::Reference
        | LinkType::ReferenceUnknown
        | LinkType::Collapsed
        | LinkType::CollapsedUnknown
        | LinkType::Shortcut
        | LinkType::ShortcutUnknown
        | LinkType::WikiLink { .. } => LinkKind::Reference,
    }
}
