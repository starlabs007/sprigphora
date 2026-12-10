//! Snapshot of what the preview shows for the Read mode fixture (issue
//! #26): the block kinds, texts, styles and link targets, not pixels.

use std::{fmt::Write as _, path::Path};

use sprig_ui::preview::{ImageRef, ListItem, Marker, Node, PreviewDoc, RichText, Segment};

const FIXTURE: &str = include_str!("../../../fixtures/preview/read-mode.md");

/// The document folder. A fixed path, so the snapshot is the same on each
/// machine.
const DIR: &str = "/fixture";

fn outline(doc: &PreviewDoc) -> String {
    let mut out = String::new();
    for (ix, item) in doc.items.iter().enumerate() {
        writeln!(out, "#{ix} L{}..{}", item.lines.start, item.lines.end).unwrap();
        node(&mut out, &item.node, 1);
    }
    let mut anchors: Vec<_> = doc.anchors.iter().collect();
    anchors.sort();
    writeln!(out, "anchors: {anchors:?}").unwrap();
    let mut footnotes: Vec<_> = doc.footnotes.iter().collect();
    footnotes.sort();
    writeln!(out, "footnotes: {footnotes:?}").unwrap();
    out
}

fn line(out: &mut String, depth: usize, text: impl AsRef<str>) {
    writeln!(out, "{}{}", "  ".repeat(depth), text.as_ref()).unwrap();
}

fn rich(out: &mut String, depth: usize, label: &str, text: &RichText) {
    line(out, depth, format!("{label} {:?}", text.text));
    for span in &text.spans {
        let part = &text.text[span.range.clone()];
        line(out, depth + 1, format!("style {part:?} {:?}", span.tokens));
    }
    for link in &text.links {
        let part = &text.text[link.range.clone()];
        line(
            out,
            depth + 1,
            format!("link {part:?} -> {:?}", link.target),
        );
    }
}

fn node(out: &mut String, node_: &Node, depth: usize) {
    match node_ {
        Node::FrontMatter { kind, text, .. } => {
            line(out, depth, format!("FrontMatter {kind:?} {text:?}"))
        }
        Node::Heading { level, text } => rich(out, depth, &format!("Heading {level}"), text),
        Node::Paragraph(segments) => {
            line(out, depth, "Paragraph");
            for segment in segments {
                match segment {
                    Segment::Text(text) => rich(out, depth + 1, "Text", text),
                    Segment::Image(ImageRef { source, alt, link }) => line(
                        out,
                        depth + 1,
                        format!("Image {source:?} alt={alt:?} link={link:?}"),
                    ),
                }
            }
        }
        Node::Code { lang, code, .. } => line(out, depth, format!("Code {lang:?} {code:?}")),
        Node::List(items) => {
            line(out, depth, "List");
            for ListItem { marker, children } in items {
                let marker = match marker {
                    Marker::Bullet(d) => format!("bullet depth {d}"),
                    Marker::Number(n) => format!("number {n}"),
                    Marker::Task { done, number: None } => format!("task done={done}"),
                    Marker::Task {
                        done,
                        number: Some(n),
                    } => format!("task done={done} number {n}"),
                };
                line(out, depth + 1, format!("Item ({marker})"));
                children.iter().for_each(|c| node(out, c, depth + 2));
            }
        }
        Node::Quote { alert, children } => {
            line(out, depth, format!("Quote alert={alert:?}"));
            children.iter().for_each(|c| node(out, c, depth + 1));
        }
        Node::Table { align, head, rows } => {
            line(out, depth, format!("Table {align:?}"));
            head.iter()
                .for_each(|cell| rich(out, depth + 1, "Head", cell));
            for row in rows {
                line(out, depth + 1, "Row");
                row.iter()
                    .for_each(|cell| rich(out, depth + 2, "Cell", cell));
            }
        }
        Node::Html { html, .. } => line(out, depth, format!("Html {html:?}")),
        Node::FootnoteDef { label, children } => {
            line(out, depth, format!("FootnoteDef {label:?}"));
            children.iter().for_each(|c| node(out, c, depth + 1));
        }
        Node::Rule => line(out, depth, "Rule"),
    }
}

#[test]
fn read_mode_fixture() {
    let md = sprig_markdown::parse(FIXTURE, 1);
    let doc = PreviewDoc::new(&md, FIXTURE, Path::new(DIR), Some(Path::new(DIR)));
    insta::assert_snapshot!(outline(&doc));
}
