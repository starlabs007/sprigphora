//! Helpers shared by the integration tests.

#![allow(dead_code)] // Each test file uses only some helpers.

use sprig_markdown::{Block, Inline, InlineKind, LinkKind, MdDoc};

/// A link found in the block model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Link target.
    pub dest: String,
    /// Plain text of the link content.
    pub text: String,
    /// The source slice of the link range.
    pub source: String,
    /// How the link was written.
    pub kind: LinkKind,
}

/// Every link in the document, in source order.
pub fn links_in(src: &str, doc: &MdDoc) -> Vec<Link> {
    let mut out = Vec::new();
    for b in doc.blocks.iter().flat_map(Block::walk) {
        for i in &b.inlines {
            collect(src, i, &mut out);
        }
    }
    out
}

fn collect(src: &str, i: &Inline, out: &mut Vec<Link>) {
    if let InlineKind::Link { dest, kind, .. } = &i.kind {
        let mut text = String::new();
        i.children.iter().for_each(|c| c.plain_text(&mut text));
        out.push(Link {
            dest: dest.clone(),
            text,
            source: src[i.range.clone()].to_owned(),
            kind: *kind,
        });
    }
    for c in &i.children {
        collect(src, c, out);
    }
}

/// `(href, text)` of each `<a href="...">...</a>` in rendered spec HTML,
/// with the HTML escapes of the spec output undone.
pub fn links_in_html(html: &str) -> Vec<(String, String)> {
    const OPEN: &str = "<a href=\"";
    const CLOSE: &str = "</a>";
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(OPEN) {
        rest = &rest[start + OPEN.len()..];
        let href_end = rest.find('"').expect("closing quote");
        let href = unescape(&rest[..href_end]);
        let text_start = rest.find('>').expect("end of start tag") + 1;
        let text_end = rest.find(CLOSE).expect("end tag");
        out.push((href, unescape(&rest[text_start..text_end])));
        rest = &rest[text_end + CLOSE.len()..];
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}
