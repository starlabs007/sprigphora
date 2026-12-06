//! Front matter only at the start of the file (M-10, issue #73).

use sprig_markdown::{BlockKind, FrontMatterKind, MdDoc, parse};

/// The version passed to `parse`; any value works.
const VERSION: u64 = 1;

/// The source text of the front matter content, if there is front matter.
fn front_matter(src: &str, doc: &MdDoc) -> Option<(FrontMatterKind, String)> {
    doc.front_matter
        .as_ref()
        .map(|fm| (fm.kind, src[fm.content.clone()].to_string()))
}

/// The source text of each heading.
fn headings(src: &str, doc: &MdDoc) -> Vec<String> {
    doc.headings
        .iter()
        .map(|h| src[h.range.clone()].to_string())
        .collect()
}

fn has_rule(doc: &MdDoc) -> bool {
    doc.blocks.iter().any(|b| b.kind == BlockKind::Rule)
}

#[test]
fn front_matter_at_the_start() {
    let src = "---\ntitle: A\n---\n\n# Hi\n";
    let doc = parse(src, VERSION);
    assert_eq!(
        front_matter(src, &doc),
        Some((FrontMatterKind::Yaml, "title: A\n".into()))
    );
    assert_eq!(
        &src[doc.front_matter.as_ref().unwrap().range.clone()],
        "---\ntitle: A\n---"
    );
    // The ranges after the front matter are source ranges.
    assert_eq!(headings(src, &doc), ["# Hi\n"]);
    assert_eq!(doc.line_index.line_of(doc.headings[0].range.start), 4);
    assert!(!has_rule(&doc));
}

#[test]
fn toml_front_matter_at_the_start() {
    let src = "+++\ntitle = \"A\"\n+++\nText.\n";
    let doc = parse(src, VERSION);
    assert_eq!(
        front_matter(src, &doc),
        Some((FrontMatterKind::Toml, "title = \"A\"\n".into()))
    );
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(&src[doc.blocks[0].range.clone()], "Text.\n");
}

#[test]
fn a_block_in_the_middle_is_not_front_matter() {
    // As on GitHub: a thematic break, then a setext heading.
    let src = "Text.\n\n---\ntitle: A\n---\n";
    let doc = parse(src, VERSION);
    assert_eq!(front_matter(src, &doc), None);
    assert!(has_rule(&doc));
    assert_eq!(headings(src, &doc), ["title: A\n---\n"]);

    let src = "Text.\n\n+++\ntitle = \"A\"\n+++\n";
    let doc = parse(src, VERSION);
    assert_eq!(front_matter(src, &doc), None);
    assert!(!doc.blocks.is_empty());
}

#[test]
fn only_the_first_block_is_front_matter() {
    let src = "---\na: 1\n---\n\nText.\n\n---\nb: 2\n---\n";
    let doc = parse(src, VERSION);
    assert_eq!(
        front_matter(src, &doc),
        Some((FrontMatterKind::Yaml, "a: 1\n".into()))
    );
    assert_eq!(headings(src, &doc), ["b: 2\n---\n"]);
}

#[test]
fn front_matter_after_a_bom() {
    let src = "\u{feff}---\ntitle: A\n---\nText.\n";
    let doc = parse(src, VERSION);
    assert_eq!(
        front_matter(src, &doc),
        Some((FrontMatterKind::Yaml, "title: A\n".into()))
    );
}

#[test]
fn front_matter_with_crlf_and_dots_close() {
    let src = "---\r\ntitle: A\r\n...\r\nText.\r\n";
    let doc = parse(src, VERSION);
    assert!(doc.front_matter.is_some());
    assert_eq!(&src[doc.blocks[0].range.clone()], "Text.\r\n");
}

#[test]
fn no_front_matter_without_a_valid_block() {
    for src in [
        // Not closed.
        "---\ntitle: A\n\nText.\n",
        // The first line is empty (pulldown-cmark rule).
        "---\n\ntitle: A\n---\n",
        // Not the first line.
        "\n---\ntitle: A\n---\n",
        // Indented.
        " ---\ntitle: A\n---\n",
        // Four dashes.
        "----\ntitle: A\n----\n",
    ] {
        let doc = parse(src, VERSION);
        assert_eq!(front_matter(src, &doc), None, "{src:?}");
        assert!(!doc.blocks.is_empty(), "{src:?}");
    }
}
