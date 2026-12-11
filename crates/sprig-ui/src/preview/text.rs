//! The preview text model (V1.0-06, TDD §9.1): the text that the preview
//! shows, for find in the preview (E-8).
//!
//! The preview does not show the source text: it has no Markdown markers,
//! a link shows only its label, and `\*` shows as `*`. So find in Read
//! mode searches [`PreviewText`], not the source.
//!
//! Each text element that the renderer draws is one *piece*: a heading, the
//! text of a paragraph, a table cell, a code block, an HTML block, the
//! front matter. [`for_each_piece`] gives the pieces of a node in the order
//! that `render.rs` draws them, so the renderer finds the marks of a piece
//! by its number in the item. All pieces are in one string, with
//! [`PIECE_SEPARATOR`] between them, so one scan finds all matches; a match
//! that crosses from one piece to the next is left out.
//!
//! Text that does not show as text is not in the model (#81 OQ-3): the alt
//! text of an image in a paragraph, list markers, alert titles and
//! footnote labels. The front matter is in it, but find leaves it out while
//! it is collapsed ([`PreviewText::find_all`]).

use std::ops::Range;

use sprig_document::find::Matcher;

use super::model::{Item, ListItem, Node, PreviewDoc, RichText, Segment, SourceRun};

/// Between two pieces in [`PreviewText::text`]. A line break: `^` and `$`
/// match at the edges of a piece, and a piece edge is a word edge.
pub const PIECE_SEPARATOR: char = '\n';

/// The text of all pieces of a preview, in order.
#[derive(Debug, Default)]
pub struct PreviewText {
    text: String,
    pieces: Vec<Piece>,
    /// The index of the first piece of each item, and the piece count at
    /// the end: the pieces of item `i` are `first_piece[i]..first_piece[i
    /// + 1]`.
    first_piece: Vec<usize>,
    /// The bytes of the front matter piece, if the document has one.
    front_matter: Option<Range<usize>>,
}

/// One text element of the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The item (top-level block) that holds it.
    pub item: usize,
    /// Its bytes in [`PreviewText::text`].
    pub range: Range<usize>,
    /// Source text (a code block, an HTML block, the front matter): a
    /// triple-click selects one line of it, not all of it (#166).
    pub code: bool,
}

/// A piece, as a node holds it.
#[derive(Debug, Clone, Copy)]
pub struct PieceRef<'a> {
    /// The shown text.
    pub text: &'a str,
    /// Where it comes from in the source. A run can be longer than `text`
    /// (the front matter shows without its last line breaks).
    pub source: &'a [SourceRun],
    /// Source text: see [`Piece::code`].
    pub code: bool,
}

impl<'a> PieceRef<'a> {
    fn rich(text: &'a RichText) -> Self {
        Self {
            text: &text.text,
            source: &text.source,
            code: false,
        }
    }

    fn code(text: &'a str, source: &'a [SourceRun]) -> Self {
        Self {
            text,
            source,
            code: true,
        }
    }
}

/// The pieces of `node`, in the order that the renderer draws them.
///
/// Keep it in step with `render.rs`: each function there that draws a
/// piece takes the next number ([`super::render::Ctx`] checks the length in
/// debug builds).
pub fn for_each_piece<'a>(node: &'a Node, f: &mut impl FnMut(PieceRef<'a>)) {
    match node {
        // The renderer draws the text without its last line breaks, also
        // when the box is collapsed (then nothing shows, but the number is
        // the same).
        Node::FrontMatter { text, source, .. } => {
            f(PieceRef::code(text.trim_end_matches('\n'), source));
        }
        Node::Heading { text, .. } => f(PieceRef::rich(text)),
        Node::Paragraph(segments) => {
            for segment in segments {
                if let Segment::Text(text) = segment {
                    f(PieceRef::rich(text));
                }
            }
        }
        Node::Code { code, source, .. } => f(PieceRef::code(code, source)),
        Node::List(items) => {
            for ListItem { children, .. } in items {
                children.iter().for_each(|child| for_each_piece(child, f));
            }
        }
        Node::Quote { children, .. } | Node::FootnoteDef { children, .. } => {
            children.iter().for_each(|child| for_each_piece(child, f));
        }
        Node::Table { align, head, rows } => {
            // As the renderer: each row has a cell for each column, empty
            // if the row has fewer cells.
            let columns = table_columns(align.len());
            for row in std::iter::once(head).chain(rows) {
                for col in 0..columns {
                    f(row.get(col).map_or(EMPTY, PieceRef::rich));
                }
            }
        }
        Node::Html { html, source } => f(PieceRef::code(html, source)),
        Node::Rule => {}
    }
}

/// The piece of an empty table cell.
const EMPTY: PieceRef<'static> = PieceRef {
    text: "",
    source: &[],
    code: false,
};

/// The number of columns that the renderer draws for a table with
/// `align_len` alignments: at least one.
pub fn table_columns(align_len: usize) -> usize {
    align_len.max(1)
}

impl PreviewText {
    /// The text of the pieces of `items`.
    pub fn new(items: &[Item]) -> Self {
        let mut model = Self {
            first_piece: Vec::with_capacity(items.len() + 1),
            ..Self::default()
        };
        for (ix, item) in items.iter().enumerate() {
            model.first_piece.push(model.pieces.len());
            for_each_piece(&item.node, &mut |piece| {
                if !model.pieces.is_empty() {
                    model.text.push(PIECE_SEPARATOR);
                }
                let start = model.text.len();
                model.text.push_str(piece.text);
                model.pieces.push(Piece {
                    item: ix,
                    range: start..model.text.len(),
                    code: piece.code,
                });
            });
            if matches!(item.node, Node::FrontMatter { .. }) {
                model.front_matter = model.pieces.last().map(|piece| piece.range.clone());
            }
        }
        model.first_piece.push(model.pieces.len());
        model
    }

    /// All pieces, with [`PIECE_SEPARATOR`] between them.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The length of [`Self::text`] in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Whether the preview shows no text.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// All pieces, in order.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// The bytes of piece number `n` of the item at `item`.
    pub fn piece_range(&self, item: usize, n: usize) -> Option<Range<usize>> {
        let pieces = self.item_pieces(item);
        let ix = pieces.start + n;
        (ix < pieces.end).then(|| self.pieces[ix].range.clone())
    }

    /// The indices of the pieces of the item at `item`.
    fn item_pieces(&self, item: usize) -> Range<usize> {
        match (self.first_piece.get(item), self.first_piece.get(item + 1)) {
            (Some(&start), Some(&end)) => start..end,
            _ => 0..0,
        }
    }

    /// The byte where the text of the item at `item` starts: its first
    /// piece, or for an item with no text (an image, a rule) the next
    /// piece after it.
    /// A text with no items (`PreviewText::default`, before the first
    /// parse) gives 0.
    pub fn item_offset(&self, item: usize) -> usize {
        let Some(last) = self.first_piece.len().checked_sub(1) else {
            return 0;
        };
        let Some(&first) = self.first_piece.get(item.min(last)) else {
            return 0;
        };
        self.pieces
            .get(first)
            .map_or(self.text.len(), |piece| piece.range.start)
    }

    /// The place `at` (a byte of this text) in `new`, a newer text of the
    /// same document: the same distance from the start of the text of its
    /// item, in the item `new_item` gives for it (clamped to the text of
    /// that item). Find goes on from there after an edit (review of #167).
    pub fn place_in(
        &self,
        at: usize,
        new: &PreviewText,
        new_item: impl FnOnce(usize) -> usize,
    ) -> Option<usize> {
        let item = self.pieces[self.piece_at(at)?].item;
        let offset = at - self.item_offset(item);
        let item = new_item(item);
        let start = new.item_offset(item);
        // The end of the item's own text, not the start of the next item
        // (review of #167): a place there would be in the next block.
        let end = new
            .item_pieces(item)
            .last()
            .map_or(start, |last| new.pieces[last].range.end)
            .max(start);
        Some((start + offset).min(end))
    }

    /// The index of the piece that holds byte `offset` (the end of a piece
    /// is in it too).
    pub fn piece_at(&self, offset: usize) -> Option<usize> {
        let ix = self
            .pieces
            .partition_point(|piece| piece.range.start <= offset)
            .checked_sub(1)?;
        (offset <= self.pieces[ix].range.end).then_some(ix)
    }

    /// The bytes of the front matter piece, if the document has one.
    pub fn front_matter(&self) -> Option<Range<usize>> {
        self.front_matter.clone()
    }

    /// All matches of `matcher`, in order. A match that crosses a piece
    /// edge, or that is in `hidden` (collapsed front matter), is left out.
    pub fn find_all(&self, matcher: &Matcher, hidden: Option<&Range<usize>>) -> Vec<Range<usize>> {
        matcher
            .find_iter(&self.text)
            .filter(|found| {
                self.piece_at(found.start)
                    .is_some_and(|ix| found.end <= self.pieces[ix].range.end)
            })
            .filter(|found| hidden.is_none_or(|hidden| !overlaps(found, hidden)))
            .collect()
    }
}

impl PreviewDoc {
    /// The shown bytes (in [`PreviewText::text`]) of the source bytes
    /// `source` (OQ-5 of #81: open at match). `None` if no shown text comes
    /// from them, for example a link URL.
    ///
    /// The bytes are in the first piece of the item that holds
    /// `source.start` that has some of them. A run that is not exact maps
    /// as a whole ([`SourceRun`]).
    pub fn text_of_source(&self, source: &Range<usize>) -> Option<Range<usize>> {
        self.texts_of_sources(std::slice::from_ref(source))
            .pop()
            .flatten()
    }

    /// [`Self::text_of_source`] for each of `sources`, which are in order
    /// and do not overlap (the matches of a find). One pass over the
    /// pieces of each item that holds some of them, so many matches in one
    /// big block (a long table) cost one walk of it, not one each.
    pub fn texts_of_sources(&self, sources: &[Range<usize>]) -> Vec<Option<Range<usize>>> {
        let mut shown = vec![None; sources.len()];
        let mut first = 0;
        while first < sources.len() {
            let start = sources[first].start;
            let Some(item) = self
                .items
                .partition_point(|item| item.start <= start)
                .checked_sub(1)
            else {
                first += 1;
                continue;
            };
            let next = self.items.get(item + 1).map(|item| item.start);
            let end = first
                + sources[first..]
                    .partition_point(|source| next.is_none_or(|next| source.start < next));
            self.texts_of_item_sources(item, &sources[first..end], &mut shown[first..end]);
            first = end;
        }
        shown
    }

    /// The shown bytes of `sources`, all from the item `item`, into `shown`.
    fn texts_of_item_sources(
        &self,
        item: usize,
        sources: &[Range<usize>],
        shown: &mut [Option<Range<usize>>],
    ) {
        let base = self.items[item].start;
        let relative: Vec<Range<usize>> = sources
            .iter()
            .map(|source| source.start - base..source.end.max(source.start) - base)
            .collect();
        let mut n = 0;
        let mut hits: Vec<(usize, Range<usize>)> = Vec::new();
        for_each_piece(&self.items[item].node, &mut |piece| {
            let this = n;
            n += 1;
            let len = piece.text.len();
            hits.clear();
            for run in piece.source {
                // The sources are in order and do not overlap, so their
                // ends are in order too: the ones that can touch this run
                // are one stretch.
                let lo = relative.partition_point(|source| source.end < run.source.start);
                for (ix, source) in relative.iter().enumerate().skip(lo) {
                    // `SourceRun::text_of` needs `source.start` before the
                    // run end, also for an empty source.
                    if source.start >= run.source.end {
                        break;
                    }
                    if let Some(range) = run.text_of(source) {
                        hits.push((ix, range.start.min(len)..range.end.min(len)));
                    }
                }
            }
            hits.sort_by_key(|(ix, _)| *ix);
            // The union of the hits of each source; the first piece that
            // has some of a source's bytes gives its shown bytes.
            let mut at = 0;
            while at < hits.len() {
                let ix = hits[at].0;
                let mut union = hits[at].1.clone();
                at += 1;
                while at < hits.len() && hits[at].0 == ix {
                    union = union.start.min(hits[at].1.start)..union.end.max(hits[at].1.end);
                    at += 1;
                }
                if shown[ix].is_none()
                    && let Some(piece) = self.text.piece_range(item, this)
                {
                    shown[ix] = Some(piece.start + union.start..piece.start + union.end);
                }
            }
        });
    }
}

/// The index of the first of `matches` that has some of the bytes `range`
/// (or holds its place, if it is empty).
pub fn match_at(matches: &[Range<usize>], range: &Range<usize>) -> Option<usize> {
    let ix = matches.partition_point(|found| found.end <= range.start);
    let found = matches.get(ix)?;
    let hit = if range.is_empty() {
        found.start <= range.start
    } else {
        found.start < range.end
    };
    hit.then_some(ix)
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sprig_document::find::FindQuery;

    use super::*;

    fn preview(src: &str) -> PreviewDoc {
        let doc = sprig_markdown::parse(src, 1);
        PreviewDoc::new(&doc, src, Path::new("/w"), None)
    }

    /// The pieces of `src` as strings.
    fn pieces(src: &str) -> Vec<String> {
        let doc = preview(src);
        doc.text
            .pieces()
            .iter()
            .map(|piece| doc.text.text()[piece.range.clone()].to_owned())
            .collect()
    }

    fn find(doc: &PreviewDoc, query: &str) -> Vec<String> {
        let matcher = Matcher::new(&FindQuery::new(query)).unwrap().unwrap();
        doc.text
            .find_all(&matcher, None)
            .into_iter()
            .map(|range| doc.text.text()[range].to_owned())
            .collect()
    }

    #[test]
    fn a_paragraph_is_its_shown_text() {
        assert_eq!(
            pieces("Some **bold**, *it*, `code` and [a link](https://e.com).\n"),
            ["Some bold, it, code and a link."]
        );
        // A soft break is a space; an escape shows its character.
        assert_eq!(pieces("a\nb \\*c\\*\n"), ["a b *c*"]);
    }

    #[test]
    fn each_block_kind_has_its_pieces() {
        let src = "---\ntitle: T\n---\n# Head\n\n- one\n- two\n  > quote\n\n\
                   | A | B |\n|---|---|\n| 1 |\n\n```rust\nfn x() {}\n```\n\n\
                   <div>html</div>\n\n> [!NOTE]\n> alert\n\n---\n\nx[^n]\n\n[^n]: note\n";
        assert_eq!(
            pieces(src),
            [
                "title: T",
                "Head",
                "one",
                "two",
                "quote",
                "A",
                "B",
                "1",
                "",
                "fn x() {}",
                "<div>html</div>",
                "alert",
                "x[n]",
                "note",
            ]
        );
    }

    #[test]
    fn paragraph_images_are_not_text_but_heading_images_are() {
        assert_eq!(pieces("before ![alt](i.png) after\n"), ["before", "after"]);
        assert_eq!(pieces("# A ![alt](i.png)\n"), ["A alt"]);
    }

    #[test]
    fn find_matches_over_styles_but_not_over_pieces() {
        let doc = preview("**bo**ld\n\n| ab | cd |\n|---|---|\n");
        assert_eq!(find(&doc, "bold"), ["bold"]);
        assert_eq!(find(&doc, "ab"), ["ab"]);
        // "ab" and "cd" are two cells: no match crosses them.
        assert!(find(&doc, "b\ncd").is_empty());
        let regex = Matcher::new(&FindQuery {
            regex: true,
            ..FindQuery::new(r"^\w+$")
        })
        .unwrap()
        .unwrap();
        let all = doc.text.find_all(&regex, None);
        assert_eq!(all.len(), 3, "each piece is a line");
    }

    #[test]
    fn hidden_front_matter_is_left_out() {
        let doc = preview("---\nkey: word\n---\nword\n");
        let matcher = Matcher::new(&FindQuery::new("word")).unwrap().unwrap();
        assert_eq!(doc.text.find_all(&matcher, None).len(), 2);
        let hidden = doc.text.front_matter().unwrap();
        assert_eq!(&doc.text.text()[hidden.clone()], "key: word");
        assert_eq!(doc.text.find_all(&matcher, Some(&hidden)).len(), 1);
    }

    #[test]
    fn items_and_pieces_by_offset() {
        let doc = preview("# A\n\n![i](x.png)\n\nbc\n");
        assert_eq!(doc.text.text(), "A\nbc");
        assert_eq!(doc.text.item_offset(0), 0);
        // The image has no text: the next text.
        assert_eq!(doc.text.item_offset(1), 2);
        assert_eq!(doc.text.item_offset(2), 2);
        assert_eq!(doc.text.piece_at(1), Some(0));
        assert_eq!(doc.text.piece_at(3), Some(1));
        assert_eq!(doc.text.piece_range(2, 0), Some(2..4));
        assert_eq!(doc.text.piece_range(1, 0), None);
    }

    #[test]
    fn a_place_keeps_its_distance_in_its_item() {
        let old = preview("# Head\n\nab foo cd foo\n");
        let new = preview("# Head\n\nNew.\n\nab foo cd foo\n");
        let second = old.text.text().rfind("foo").unwrap();
        // Item 1 is item 2 now: the same match.
        let at = old.text.place_in(second, &new.text, |item| item + 1);
        assert_eq!(at, new.text.text().rfind("foo"));
        // Clamped to the text of the item.
        let short = preview("# Head\n\nab\n");
        assert_eq!(
            old.text.place_in(second, &short.text, |item| item),
            Some(short.text.len())
        );
        assert_eq!(
            old.text.place_in(old.text.len() + 1, &new.text, |i| i),
            None
        );
        // A shorter block: the end of its text, not the next block.
        let shorter = preview("# Head\n\nab\n\nfoo next\n");
        let at = old.text.place_in(second, &shorter.text, |item| item);
        assert_eq!(at, shorter.text.text().find("ab").map(|ab| ab + 2));
    }

    /// The mapping of one source as it was before the one-pass mapping:
    /// the reference for it.
    fn text_of_source_each(doc: &PreviewDoc, source: &Range<usize>) -> Option<Range<usize>> {
        let item = doc
            .items
            .partition_point(|item| item.start <= source.start)
            .checked_sub(1)?;
        let base = doc.items[item].start;
        let relative = source.start - base..source.end.max(source.start) - base;
        let mut n = 0;
        let mut found = None;
        for_each_piece(&doc.items[item].node, &mut |piece| {
            let this = n;
            n += 1;
            if found.is_some() {
                return;
            }
            let len = piece.text.len();
            let union = piece
                .source
                .iter()
                .filter_map(|run| run.text_of(&relative))
                .map(|range| range.start.min(len)..range.end.min(len))
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end));
            found = union.map(|range| (this, range));
        });
        let (n, range) = found?;
        let piece = doc.text.piece_range(item, n)?;
        Some(piece.start + range.start..piece.start + range.end)
    }

    #[test]
    fn all_sources_map_as_each_one_does() {
        // Review of #167: the one-pass mapping of many matches gives what
        // the mapping of each match gives.
        let src = "# foo Head\n\na **fo**o [foo](https://foo.e) `foo` a\\*foo\n\n\
                   | foo | b foo |\n|---|---|\n| foo | |\n\n```\nfoo\n```\n\n- foo\n- x foo\n";
        let doc = preview(src);
        let mut sources: Vec<Range<usize>> =
            src.match_indices("foo").map(|(at, _)| at..at + 3).collect();
        // An empty source, and one over the style markers.
        let empty = src.find("a ").unwrap();
        sources.push(empty..empty);
        let over = src.find("fo**o").unwrap();
        sources.push(over..over + 5);
        sources.sort_by_key(|source| source.start);
        sources.dedup_by(|a, b| a.start < b.end);
        let each: Vec<_> = sources
            .iter()
            .map(|s| text_of_source_each(&doc, s))
            .collect();
        assert_eq!(doc.texts_of_sources(&sources), each);
        assert!(each.iter().flatten().count() >= 9, "{each:?}");
        assert!(each.contains(&None), "the URL shows nothing");
    }

    #[test]
    fn an_empty_text_has_offset_zero() {
        // Review of #167: the preview before its first parse.
        let text = PreviewText::default();
        assert_eq!(text.item_offset(0), 0);
        assert_eq!(text.item_offset(5), 0);
        assert_eq!(PreviewText::new(&[]).item_offset(3), 0);
        assert_eq!(PreviewDoc::default().text.item_offset(0), 0);
    }

    /// The shown text of the source text `needle` (its first place).
    fn shown_of(src: &str, needle: &str) -> Option<String> {
        let doc = preview(src);
        let start = src.find(needle).unwrap();
        let range = doc.text_of_source(&(start..start + needle.len()))?;
        Some(doc.text.text()[range].to_owned())
    }

    #[test]
    fn source_maps_to_shown_text() {
        // Plain text and inline code are exact.
        assert_eq!(shown_of("a **bold** b\n", "bol").as_deref(), Some("bol"));
        assert_eq!(shown_of("x `code` y\n", "od").as_deref(), Some("od"));
        // Over a style marker: the text on both sides.
        assert_eq!(shown_of("**bo**ld\n", "bo**ld").as_deref(), Some("bold"));
        // A link label maps; its URL shows nothing.
        assert_eq!(
            shown_of("[label](https://e.com)\n", "abe").as_deref(),
            Some("abe")
        );
        assert_eq!(shown_of("[label](https://e.com)\n", "e.com"), None);
        // A later block, a table cell and a code fence.
        let src = "# Head\n\n| a | cell |\n|---|---|\n\n```\nlet code;\n```\n";
        assert_eq!(shown_of(src, "ell").as_deref(), Some("ell"));
        assert_eq!(shown_of(src, "code").as_deref(), Some("code"));
        // Text with an escape maps as a whole run.
        assert_eq!(shown_of("a\\*b\n", "b").as_deref(), Some("a*b"));
    }

    #[test]
    fn a_moved_block_keeps_its_runs() {
        let old = preview("# A\n\nsome *text*\n");
        let new = preview("new line\n\n# A\n\nsome *text*\n");
        assert_eq!(old.items[1].node, new.items[2].node);
    }

    #[test]
    fn match_at_finds_the_overlapping_match() {
        let matches = [2..4, 6..9];
        assert_eq!(match_at(&matches, &(3..5)), Some(0));
        assert_eq!(match_at(&matches, &(4..6)), None);
        assert_eq!(match_at(&matches, &(0..7)), Some(0));
        assert_eq!(match_at(&matches, &(8..8)), Some(1));
        assert_eq!(match_at(&matches, &(10..12)), None);
    }
}
