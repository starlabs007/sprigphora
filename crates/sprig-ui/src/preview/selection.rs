//! Text selection in the preview (V1.0-07, #166, E-14).
//!
//! gpui `StyledText` has no selection, so the preview has its own. A
//! selection is two places in the preview text model ([`PreviewText`]):
//! bytes of its text, not screen positions. The list is virtual, so a
//! block that is not on screen has no layout; ⌘A and copy read the model.
//!
//! Copy gives plain text, as browsers do for `text/plain`
//! ([`plain_text`]): the shown text with no Markdown markers, a blank line
//! between blocks, list markers, task boxes, tables with tabs and the alt
//! text of images. The model has only the shown text, so the copy walks
//! the nodes, in the order of [`for_each_piece`], and adds the rest.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::{
    model::{ListItem, Marker, Node, PreviewDoc, Segment},
    render::alert_label,
    text::{PreviewText, for_each_piece, table_columns},
};

/// A selection: the place where it started (`anchor`) and the place that
/// moves (`head`), in bytes of [`PreviewText::text`]. `head` can be before
/// `anchor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    /// Where the selection started.
    pub anchor: usize,
    /// The end that moves with the mouse.
    pub head: usize,
}

impl Selection {
    /// The bytes that the selection covers, in order.
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Whether the selection covers no text.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// What a press selects, by its click count: a place, a word, or a piece
/// (a paragraph, a heading, a table cell, or a line of source text). A drag
/// after it goes on in the same unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// One click: a place.
    Char,
    /// Double-click: a word.
    Word,
    /// Triple-click: a paragraph, or a line of code.
    Piece,
}

/// The click count of a single click (gpui counts the clicks of a press).
const SINGLE_CLICK: usize = 1;
/// The click count of a double-click.
const DOUBLE_CLICK: usize = 2;

impl Unit {
    /// The unit of a press with `click_count` clicks: a triple-click, or
    /// more clicks, selects a piece.
    pub fn from_clicks(click_count: usize) -> Self {
        match click_count {
            ..=SINGLE_CLICK => Self::Char,
            DOUBLE_CLICK => Self::Word,
            _ => Self::Piece,
        }
    }
}

/// The bytes of the unit `unit` at `at` in `text`. For [`Unit::Char`], the
/// empty range at `at`. A place outside all pieces gives the empty range.
pub fn unit_at(text: &PreviewText, at: usize, unit: Unit) -> Range<usize> {
    let Some(piece) = text.piece_at(at).map(|ix| &text.pieces()[ix]) else {
        return at..at;
    };
    let range = piece.range.clone();
    let local = at - range.start;
    let piece_text = &text.text()[range.clone()];
    let found = match unit {
        Unit::Char => return at..at,
        Unit::Word => word_at(piece_text, local),
        Unit::Piece if piece.code => line_at(piece_text, local),
        Unit::Piece => 0..piece_text.len(),
    };
    range.start + found.start..range.start + found.end
}

/// The word (or the run of spaces or the mark) at byte `at` of `text`: the
/// one that starts at or before `at`. At the end of the text, the last one.
fn word_at(text: &str, at: usize) -> Range<usize> {
    let mut last = at..at;
    for (start, word) in text.split_word_bound_indices() {
        let range = start..start + word.len();
        if range.contains(&at) {
            return range;
        }
        last = range;
    }
    // `at` is the end of the text: the last word, if it ends there.
    if last.end == at { last } else { at..at }
}

/// The line of `text` that holds byte `at`, without its line break.
fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |ix| ix + 1);
    let end = text[at..].find('\n').map_or(text.len(), |ix| at + ix);
    start..end
}

/// The marker of a bullet list item in copied text (OQ-2 of #166: as
/// Markdown, not the bullet glyph of the preview).
const BULLET: &str = "-";
/// The box of an open task in copied text (OQ-3 of #166).
const TASK_OPEN: &str = "[ ]";
/// The box of a done task in copied text (OQ-3 of #166).
const TASK_DONE: &str = "[x]";

/// The plain text of the bytes `range` of the text of `doc` (#166): what
/// copy puts on the clipboard. `hidden` is text that does not show (the
/// collapsed front matter): it is left out.
///
/// Text between two pieces (block breaks, list markers, the alt text of an
/// image) is in the copy when the selection covers the line break between
/// the pieces in [`PreviewText::text`]. Text before the first piece and
/// after the last is in it only when the selection is all the text (⌘A).
pub fn plain_text(doc: &PreviewDoc, range: Range<usize>, hidden: Option<Range<usize>>) -> String {
    let mut writer = Writer {
        text: &doc.text,
        all: range.start == 0 && range.end == doc.text.len(),
        range,
        hidden,
        next: 0,
        out: String::new(),
        pending: None,
        line_start: true,
        indent: String::new(),
    };
    for item in &doc.items {
        writer.brk(Break::Block);
        writer.node(&item.node);
    }
    debug_assert_eq!(
        writer.next,
        doc.text.pieces().len(),
        "the copy walks the pieces of the text model"
    );
    writer.out
}

/// A break between two parts of the copied text. A later break of more
/// weight wins over a break that is not written yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Break {
    /// Between two cells of a table row.
    Cell,
    /// Between two lines: table rows, list items, the parts of a block.
    Line,
    /// Between two blocks: a blank line.
    Block,
}

/// Writes the plain text of a selection, node by node.
struct Writer<'a> {
    text: &'a PreviewText,
    range: Range<usize>,
    hidden: Option<Range<usize>>,
    /// The selection is all the text.
    all: bool,
    /// The number of the next piece in the text model.
    next: usize,
    out: String,
    /// The break that the next text comes after.
    pending: Option<Break>,
    /// Whether the next text starts a line: it gets the indent.
    line_start: bool,
    /// The indent of the lines of a nested list item.
    indent: String,
}

impl Writer<'_> {
    /// Whether text that comes before the next piece (and after the one
    /// before it) is in the copy.
    fn gap_selected(&self) -> bool {
        let pieces = self.text.pieces();
        match self.next.checked_sub(1).and_then(|ix| pieces.get(ix)) {
            // The line break after the piece before, as the model has it.
            Some(before) if self.next < pieces.len() => {
                self.range.start <= before.range.end && before.range.end < self.range.end
            }
            _ => self.all,
        }
    }

    fn brk(&mut self, brk: Break) {
        if self.gap_selected() {
            self.pending = self.pending.max(Some(brk));
        }
    }

    /// Text that is not a piece (a marker, an alt text).
    fn literal(&mut self, text: &str) {
        if self.gap_selected() {
            self.write(text);
        }
    }

    /// The next piece: its selected bytes.
    fn piece(&mut self, text: &str) {
        let ix = self.next;
        self.next += 1;
        let Some(piece) = self.text.pieces().get(ix) else {
            return;
        };
        let piece = piece.range.clone();
        debug_assert_eq!(piece.len(), text.len(), "piece {ix} is not in step");
        let hidden = self
            .hidden
            .as_ref()
            .is_some_and(|hidden| hidden.start <= piece.start && piece.end <= hidden.end);
        let start = self.range.start.max(piece.start);
        let end = self.range.end.min(piece.end);
        if hidden || start >= end {
            return;
        }
        self.write(&self.text.text()[start..end]);
    }

    /// Write `text` after the pending break; each line gets the indent.
    fn write(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(brk) = self.pending.take()
            && !self.out.is_empty()
        {
            match brk {
                Break::Cell => self.out.push('\t'),
                Break::Line => self.out.push('\n'),
                Break::Block => self.out.push_str("\n\n"),
            }
            self.line_start = brk != Break::Cell;
        }
        for (ix, line) in text.split('\n').enumerate() {
            if ix > 0 {
                self.out.push('\n');
                self.line_start = true;
            }
            if line.is_empty() {
                continue;
            }
            // The copy does not start with an indent: the selection starts
            // inside the line.
            if self.line_start && !self.out.is_empty() {
                self.out.push_str(&self.indent);
            }
            self.line_start = false;
            self.out.push_str(line);
        }
    }

    /// Nodes under each other, with `brk` between them.
    fn nodes(&mut self, nodes: &[Node], brk: Break) {
        for (ix, node) in nodes.iter().enumerate() {
            if ix > 0 {
                self.brk(brk);
            }
            self.node(node);
        }
    }

    /// `node`, with its pieces in the order of [`for_each_piece`].
    fn node(&mut self, node: &Node) {
        match node {
            Node::Paragraph(segments) => {
                for (ix, segment) in segments.iter().enumerate() {
                    if ix > 0 {
                        self.brk(Break::Line);
                    }
                    match segment {
                        Segment::Text(text) => self.piece(&text.text),
                        // OQ-4 of #166: the alt text.
                        Segment::Image(image) => self.literal(&image.alt),
                    }
                }
            }
            Node::List(items) => {
                for (ix, item) in items.iter().enumerate() {
                    if ix > 0 {
                        self.brk(Break::Line);
                    }
                    self.list_item(item);
                }
            }
            Node::Quote { alert, children } => {
                if let Some(kind) = alert {
                    self.literal(alert_label(*kind).0);
                    self.brk(Break::Line);
                }
                self.nodes(children, Break::Block);
            }
            Node::FootnoteDef { label, children } => {
                self.literal(&format!("[{label}] "));
                self.nodes(children, Break::Block);
            }
            Node::Table { align, head, rows } => {
                let columns = table_columns(align.len());
                for (row_ix, row) in std::iter::once(head).chain(rows).enumerate() {
                    if row_ix > 0 {
                        self.brk(Break::Line);
                    }
                    for col in 0..columns {
                        if col > 0 {
                            self.brk(Break::Cell);
                        }
                        self.piece(row.get(col).map_or("", |cell| cell.text.as_str()));
                    }
                }
            }
            Node::Rule => {}
            // One piece each: the same text as the model has.
            Node::FrontMatter { .. }
            | Node::Heading { .. }
            | Node::Code { .. }
            | Node::Html { .. } => {
                for_each_piece(node, &mut |piece| self.piece(piece.text));
            }
        }
    }

    /// A list item: its marker, then its blocks, indented under the
    /// marker (OQ-2 and OQ-3 of #166).
    fn list_item(&mut self, item: &ListItem) {
        let marker = match item.marker {
            Marker::Bullet(_) => BULLET.to_owned(),
            Marker::Number(n) => format!("{n}."),
            Marker::Task { done, number } => {
                let task = if done { TASK_DONE } else { TASK_OPEN };
                match number {
                    Some(n) => format!("{n}. {task}"),
                    None => task.to_owned(),
                }
            }
        };
        self.literal(&format!("{marker} "));
        let outer = self.indent.len();
        self.indent
            .extend(std::iter::repeat_n(' ', marker.chars().count() + 1));
        self.nodes(&item.children, Break::Line);
        self.indent.truncate(outer);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn preview(src: &str) -> PreviewDoc {
        let doc = sprig_markdown::parse(src, 1);
        PreviewDoc::new(&doc, src, Path::new("/w"), None)
    }

    /// The copy of all the text of `src` (⌘A, ⌘C).
    fn copy_all(src: &str) -> String {
        let doc = preview(src);
        plain_text(&doc, 0..doc.text.len(), None)
    }

    /// The copy of the shown text from the first `from` to the end of the
    /// first `to` after it.
    fn copy(src: &str, from: &str, to: &str) -> String {
        let doc = preview(src);
        let text = doc.text.text();
        let start = text.find(from).unwrap();
        let end = start + text[start..].find(to).unwrap() + to.len();
        plain_text(&doc, start..end, None)
    }

    #[test]
    fn inline_styles_copy_as_their_text() {
        assert_eq!(
            copy_all("Some **bold**, *it*, `code` and [a link](https://e.com).\n"),
            "Some bold, it, code and a link."
        );
        // Start and end inside styled text.
        assert_eq!(copy("a **bold** and *it* b\n", "old", "i"), "old and i");
    }

    #[test]
    fn blocks_have_a_blank_line_between_them() {
        assert_eq!(
            copy_all("# Head\n\nOne\ntwo.\n\nThree.\n"),
            "Head\n\nOne two.\n\nThree."
        );
        // A hard break stays a line break.
        assert_eq!(copy_all("a  \nb\n"), "a\nb");
        assert_eq!(copy("# Head\n\nBody\n", "ad", "Bo"), "ad\n\nBo");
    }

    #[test]
    fn lists_keep_their_markers_and_indent() {
        assert_eq!(
            copy_all("- one\n- two\n  - nested\n\n1. first\n2. second\n"),
            "- one\n- two\n  - nested\n\n1. first\n2. second"
        );
        // A selection that starts in the item text has no marker.
        assert_eq!(copy("- one\n- two\n", "ne", "tw"), "ne\n- tw");
        assert_eq!(copy("- one\n- two\n", "one", "one"), "one");
    }

    #[test]
    fn tasks_have_their_box() {
        assert_eq!(
            copy_all("- [ ] open\n- [x] done\n\n1. [x] numbered\n"),
            "[ ] open\n[x] done\n\n1. [x] numbered"
        );
    }

    #[test]
    fn tables_have_tabs_and_line_breaks() {
        assert_eq!(
            copy_all("| A | B |\n|---|---|\n| 1 | **2** |\n| 3 |\n"),
            "A\tB\n1\t2\n3"
        );
    }

    #[test]
    fn code_keeps_its_lines() {
        assert_eq!(
            copy_all("Text `inline` here.\n\n```rust\nfn x() {\n    1\n}\n```\n"),
            "Text inline here.\n\nfn x() {\n    1\n}"
        );
        // Code in a list item: each line gets the indent.
        assert_eq!(copy_all("- a\n\n  ```\n  b\n  c\n  ```\n"), "- a\n  b\n  c");
    }

    #[test]
    fn images_copy_their_alt_text() {
        assert_eq!(
            copy_all("before ![the alt](i.png) after\n"),
            "before\nthe alt\nafter"
        );
        assert_eq!(copy_all("# A\n\n![alone](i.png)\n\nB\n"), "A\n\nalone\n\nB");
        // An image with no alt text gives nothing.
        assert_eq!(copy_all("A\n\n![](i.png)\n\nB\n"), "A\n\nB");
    }

    #[test]
    fn quotes_alerts_footnotes_and_html() {
        assert_eq!(copy_all("> a quote\n"), "a quote");
        assert_eq!(copy_all("> [!NOTE]\n> alert\n"), "Note\nalert");
        assert_eq!(copy_all("x[^n]\n\n[^n]: note\n"), "x[n]\n\n[n] note");
        assert_eq!(copy_all("<div>html</div>\n"), "<div>html</div>");
        assert_eq!(copy_all("a\n\n---\n\nb\n"), "a\n\nb");
    }

    #[test]
    fn collapsed_front_matter_is_left_out() {
        let doc = preview("---\ntitle: T\n---\nBody\n");
        let all = 0..doc.text.len();
        assert_eq!(plain_text(&doc, all.clone(), None), "title: T\n\nBody");
        let hidden = doc.text.front_matter();
        assert_eq!(plain_text(&doc, all, hidden), "Body");
    }

    #[test]
    fn units_at_a_place() {
        let doc = preview("Hello brave world.\n\n```\nlet a;\nlet b;\n```\n");
        let text = &doc.text;
        let at = text.text().find("rave").unwrap();
        let word = unit_at(text, at, Unit::Word);
        assert_eq!(&text.text()[word], "brave");
        assert_eq!(unit_at(text, at, Unit::Char), at..at);
        let para = unit_at(text, at, Unit::Piece);
        assert_eq!(&text.text()[para], "Hello brave world.");
        // In code, a triple-click selects one line.
        let at = text.text().find("b;").unwrap();
        let line = unit_at(text, at, Unit::Piece);
        assert_eq!(&text.text()[line], "let b;");
        // At the end of a piece: its last word.
        let end = text.pieces()[0].range.end;
        assert_eq!(&text.text()[unit_at(text, end, Unit::Word)], ".");
    }

    #[test]
    fn a_selection_has_its_bytes_in_order() {
        let selection = Selection { anchor: 7, head: 2 };
        assert_eq!(selection.range(), 2..7);
        assert!(!selection.is_empty());
        assert_eq!(Unit::from_clicks(1), Unit::Char);
        assert_eq!(Unit::from_clicks(2), Unit::Word);
        assert_eq!(Unit::from_clicks(3), Unit::Piece);
        assert_eq!(Unit::from_clicks(4), Unit::Piece);
    }
}
