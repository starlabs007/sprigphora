//! `insta` snapshots of the block model for the corpus in
//! `fixtures/markdown/` (issue #25). Each inline shows its source slice, so a
//! reviewer can check the ranges by eye.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use sprig_markdown::{
    AutolinkKind, Block, BlockKind, FrontMatterKind, Inline, InlineKind, LinkKind, MdDoc, parse,
};

/// The version passed to `parse`; any value works, it is copied through.
const VERSION: u64 = 1;
/// Indent per tree level in the dump.
const INDENT: &str = "  ";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/markdown")
}

fn dump(src: &str, doc: &MdDoc) -> String {
    let mut out = String::new();
    if let Some(fm) = &doc.front_matter {
        writeln!(
            out,
            "front_matter: {:?} {:?} content {:?} {:?}",
            fm.kind,
            fm.range,
            fm.content,
            &src[fm.content.clone()]
        )
        .unwrap();
    }
    out.push_str("blocks:\n");
    for b in &doc.blocks {
        dump_block(src, b, 1, &mut out);
    }
    out.push_str("headings:\n");
    for h in &doc.headings {
        writeln!(
            out,
            "{INDENT}#{} h{} {:?} -> {:?} {:?}",
            h.block.0, h.level, h.text, h.slug, h.range
        )
        .unwrap();
    }
    out.push_str("footnotes:\n");
    for (label, id) in &doc.footnotes {
        writeln!(out, "{INDENT}{label:?} -> #{}", id.0).unwrap();
    }
    out
}

fn dump_block(src: &str, b: &Block, depth: usize, out: &mut String) {
    let pad = INDENT.repeat(depth);
    writeln!(
        out,
        "{pad}#{} {:?} {:?} L{:?}",
        b.id.0, b.kind, b.range, b.lines
    )
    .unwrap();
    for i in &b.inlines {
        dump_inline(src, i, depth + 1, out);
    }
    for c in &b.children {
        dump_block(src, c, depth + 1, out);
    }
}

fn dump_inline(src: &str, i: &Inline, depth: usize, out: &mut String) {
    let pad = INDENT.repeat(depth);
    writeln!(
        out,
        "{pad}{:?} {:?} {:?}",
        i.kind,
        i.range,
        &src[i.range.clone()]
    )
    .unwrap();
    for c in &i.children {
        dump_inline(src, c, depth + 1, out);
    }
}

fn corpus_files() -> Vec<PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(fixtures())
        .expect("fixtures/markdown exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    files
}

#[test]
fn corpus() {
    for path in corpus_files() {
        let src = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let doc = parse(&src, VERSION);
        assert_eq!(doc.version, VERSION);
        insta::assert_snapshot!(name, dump(&src, &doc));
    }
}

/// Name of a block kind, without its fields. The `match` has no `_` arm,
/// so a new kind does not build until it is listed here (and then the
/// coverage test asks for a fixture).
fn block_name(k: &BlockKind) -> &'static str {
    match k {
        BlockKind::Paragraph => "Paragraph",
        BlockKind::Heading { .. } => "Heading",
        BlockKind::Code { fenced: true, .. } => "Code fenced",
        BlockKind::Code { fenced: false, .. } => "Code indented",
        BlockKind::List { start: None, .. } => "List bullet",
        BlockKind::List { start: Some(_), .. } => "List ordered",
        BlockKind::Item { task: None } => "Item",
        BlockKind::Item { task: Some(_) } => "Item task",
        BlockKind::Quote { alert: None } => "Quote",
        BlockKind::Quote { alert: Some(_) } => "Quote alert",
        BlockKind::Table { .. } => "Table",
        BlockKind::TableHead => "TableHead",
        BlockKind::TableRow => "TableRow",
        BlockKind::TableCell => "TableCell",
        BlockKind::Html => "Html",
        BlockKind::FootnoteDef { .. } => "FootnoteDef",
        BlockKind::Rule => "Rule",
    }
}

fn inline_name(k: &InlineKind) -> &'static str {
    match k {
        InlineKind::Text(_) => "Text",
        InlineKind::Code(_) => "Code",
        InlineKind::Html(_) => "Html",
        InlineKind::SoftBreak => "SoftBreak",
        InlineKind::HardBreak => "HardBreak",
        InlineKind::Emphasis => "Emphasis",
        InlineKind::Strong => "Strong",
        InlineKind::Strikethrough => "Strikethrough",
        InlineKind::Link { kind, .. } => match kind {
            LinkKind::Inline => "Link inline",
            LinkKind::Reference => "Link reference",
            LinkKind::Angle => "Link angle",
            LinkKind::AngleEmail => "Link angle email",
            LinkKind::Autolink(AutolinkKind::Www) => "Autolink www",
            LinkKind::Autolink(AutolinkKind::Url) => "Autolink url",
            LinkKind::Autolink(AutolinkKind::Email) => "Autolink email",
        },
        InlineKind::Image { .. } => "Image",
        InlineKind::FootnoteRef(_) => "FootnoteRef",
    }
}

fn inline_names(i: &Inline, out: &mut BTreeSet<&'static str>) {
    out.insert(inline_name(&i.kind));
    i.children.iter().for_each(|c| inline_names(c, out));
}

/// The corpus holds every block kind, inline kind and front matter kind.
#[test]
fn corpus_covers_every_kind() {
    const BLOCKS: &[&str] = &[
        "Paragraph",
        "Heading",
        "Code fenced",
        "Code indented",
        "List bullet",
        "List ordered",
        "Item",
        "Item task",
        "Quote",
        "Quote alert",
        "Table",
        "TableHead",
        "TableRow",
        "TableCell",
        "Html",
        "FootnoteDef",
        "Rule",
    ];
    const INLINES: &[&str] = &[
        "Text",
        "Code",
        "Html",
        "SoftBreak",
        "HardBreak",
        "Emphasis",
        "Strong",
        "Strikethrough",
        "Link inline",
        "Link reference",
        "Link angle",
        "Link angle email",
        "Autolink www",
        "Autolink url",
        "Autolink email",
        "Image",
        "FootnoteRef",
    ];
    let mut blocks = BTreeSet::new();
    let mut inlines = BTreeSet::new();
    let mut front_matter = BTreeSet::new();
    for path in corpus_files() {
        let src = std::fs::read_to_string(&path).unwrap();
        let doc = parse(&src, VERSION);
        if let Some(fm) = &doc.front_matter {
            front_matter.insert(match fm.kind {
                FrontMatterKind::Yaml => "Yaml",
                FrontMatterKind::Toml => "Toml",
            });
        }
        for b in doc.blocks.iter().flat_map(Block::walk) {
            blocks.insert(block_name(&b.kind));
            b.inlines.iter().for_each(|i| inline_names(i, &mut inlines));
        }
    }
    assert_eq!(blocks, BLOCKS.iter().copied().collect());
    assert_eq!(inlines, INLINES.iter().copied().collect());
    assert_eq!(front_matter, ["Toml", "Yaml"].into_iter().collect());
}
