//! Autolink cases outside the spec examples (ported from spike S-06):
//! source ranges, places where no link may start, entities and escapes.

mod common;

use common::{Link, links_in};
use pulldown_cmark::Parser;
use sprig_markdown::autolink::{Kind, find_autolinks};
use sprig_markdown::{LinkKind, front_matter_options, parse};

/// The version passed to `parse`; not used by these checks.
const VERSION: u64 = 0;

/// `(source text, href, kind)` of each autolink, from the scanner. With
/// the metadata block options, so a front matter at the start is one.
fn links(src: &str) -> Vec<(&str, String, Kind)> {
    let events: Vec<_> = Parser::new_ext(src, front_matter_options())
        .into_offset_iter()
        .collect();
    find_autolinks(src, &events)
        .into_iter()
        .map(|l| (&src[l.range.clone()], l.href, l.kind))
        .collect()
}

fn texts(src: &str) -> Vec<&str> {
    links(src).into_iter().map(|l| l.0).collect()
}

/// The extended autolinks in the block model.
fn model_autolinks(src: &str) -> Vec<Link> {
    links_in(src, &parse(src, VERSION))
        .into_iter()
        .filter(|l| matches!(l.kind, LinkKind::Autolink(_)))
        .collect()
}

#[test]
fn ranges_are_source_bytes() {
    let src = "Sé **bold** see www.exämple.com/ä and mail me@x.org.\n";
    let l = links(src);
    assert_eq!(l[0].0, "www.exämple.com/ä");
    assert_eq!(l[0].1, "http://www.exämple.com/ä");
    assert_eq!(l[1].0, "me@x.org");
    assert_eq!(l[1].2, Kind::Email);
}

#[test]
fn not_in_code_links_html() {
    assert!(texts("`www.a.com` and ``http://x.y``\n").is_empty());
    assert!(texts("    http://indented.code\n").is_empty());
    assert!(texts("```\nhttp://fenced.code\n```\n").is_empty());
    assert!(texts("[www.a.com](http://b.c)\n").is_empty());
    assert!(texts("[x](www.a.com)\n").is_empty());
    assert!(texts("![www.a.com](i.png)\n").is_empty());
    // CommonMark autolink: pulldown-cmark already gives a Link.
    assert!(texts("<http://a.b>\n").is_empty());
    assert!(texts("<div>\nhttp://a.b\n</div>\n").is_empty());
    assert!(texts("<span title=\"http://a.b\">x</span>\n").is_empty());
    assert!(texts("---\nurl: http://a.b\n---\n").is_empty());
    assert!(model_autolinks("---\nurl: http://a.b\n---\n").is_empty());
}

#[test]
fn left_boundary() {
    assert!(texts("xwww.a.com\n").is_empty());
    assert_eq!(texts("*www.a.com*\n"), ["www.a.com"]);
    assert_eq!(texts("~~www.a.com~~\n"), ["www.a.com"]);
    assert_eq!(texts("(www.a.com)\n"), ["www.a.com"]);
    assert_eq!(texts("> www.a.com\n"), ["www.a.com"]);
    assert_eq!(texts(">www.a.com\n"), ["www.a.com"]);
    assert_eq!(texts("- www.a.com\n"), ["www.a.com"]);
    assert_eq!(texts("# www.a.com\n"), ["www.a.com"]);
    assert_eq!(texts("|a|\n|-|\n|www.a.com|\n"), ["www.a.com"]);
    assert_eq!(texts("a\nwww.a.com\n"), ["www.a.com"]);
    // url: no left check, the scheme is the whole run of letters.
    assert_eq!(texts("1http://a.b\n"), ["http://a.b"]);
    assert!(texts("xhttp://a.b\n").is_empty());
    assert_eq!(texts("HTTPS://A.B\n"), ["HTTPS://A.B"]);
    assert!(texts("mailto://a.b\n").is_empty());
}

#[test]
fn domains() {
    assert!(texts("www.a_b.com\n").is_empty());
    assert!(texts("www.x.a_b\n").is_empty());
    assert_eq!(texts("www._x.a.b\n"), ["www._x.a.b"]);
    assert!(texts("www.\n").is_empty());
    assert_eq!(
        texts("http://localhost:8080/x\n"),
        ["http://localhost:8080/x"]
    );
    assert_eq!(texts("http://ä.de\n"), ["http://ä.de"]);
}

#[test]
fn entities_and_escapes() {
    // Entity inside: the text is "&" but the source is "&amp;". The href
    // keeps the source bytes, as in cmark-gfm.
    let src = "www.a.com/?x=1&amp;y=2 end\n";
    assert_eq!(texts(src), ["www.a.com/?x=1&amp;y=2"]);
    let m = model_autolinks(src);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].dest, "http://www.a.com/?x=1&amp;y=2");
    assert_eq!(m[0].text, "www.a.com/?x=1&y=2");
    assert_eq!(m[0].source, "www.a.com/?x=1&amp;y=2");
    // Trailing entity-like text is cut.
    assert_eq!(texts("www.a.com/&amp;\n"), ["www.a.com/"]);
    // Backslash escape inside.
    assert_eq!(texts("www.a.com/a\\_b\n"), ["www.a.com/a\\_b"]);
    assert_eq!(
        model_autolinks("www.a.com/a\\_b\n")[0].text,
        "www.a.com/a_b"
    );
}

#[test]
fn email_forms() {
    assert_eq!(links("mailto:foo@bar.baz\n")[0].1, "mailto:foo@bar.baz");
    assert_eq!(links("xmpp:foo@bar.baz/txt\n")[0].1, "xmpp:foo@bar.baz/txt");
    assert_eq!(texts("a@b@c.d\n"), ["b@c.d"]);
    assert!(texts("@x.y\n").is_empty());
    assert!(texts("a@x\n").is_empty());
}

#[test]
fn crlf() {
    assert_eq!(
        texts("see www.a.com\r\nand b@c.de\r\n"),
        ["www.a.com", "b@c.de"]
    );
}

/// The model has the same links as the scanner, each link's text is its
/// source (no entity here), and the href ends with that text.
#[test]
fn model_keeps_ranges() {
    let src = "a www.x.com/p_q b&amp;c http://y.z/(1) d e@f.gh\n\n*www.e.org*\n";
    let m = model_autolinks(src);
    let got: Vec<_> = m.iter().map(|l| l.source.as_str()).collect();
    assert_eq!(got, texts(src));
    assert_eq!(
        got,
        ["www.x.com/p_q", "http://y.z/(1)", "e@f.gh", "www.e.org"]
    );
    for l in &m {
        assert_eq!(l.text, l.source);
        assert!(l.dest.ends_with(&l.source));
    }
    assert_eq!(
        m.iter().map(|l| l.kind).collect::<Vec<_>>(),
        [
            LinkKind::Autolink(Kind::Www),
            LinkKind::Autolink(Kind::Url),
            LinkKind::Autolink(Kind::Email),
            LinkKind::Autolink(Kind::Www),
        ]
    );
}

/// Known differences from cmark-gfm (GitHub). cmark-gfm finds www/url links
/// while it parses inlines, so a link can eat later `*`, `` ` `` and `[`.
/// pulldown-cmark has parsed those first, so we stop at them.
#[test]
fn known_differences() {
    // cmark-gfm: link "www.a.com/*b" then "*". Ours: emphasis wins.
    assert_eq!(texts("www.a.com/*b*\n"), ["www.a.com/"]);
    // cmark-gfm: no link inside an open "[" (in_bracket). Ours: link.
    assert_eq!(texts("[see www.a.com\n"), ["www.a.com"]);
}

#[test]
fn escaped_email() {
    let l = links("<foo\\+@bar.example.com>\n");
    assert_eq!(l[0].0, "foo\\+@bar.example.com");
    assert_eq!(l[0].1, "mailto:foo+@bar.example.com");
    let m = model_autolinks("<foo\\+@bar.example.com>\n");
    assert_eq!(m[0].dest, "mailto:foo+@bar.example.com");
    assert_eq!(m[0].text, "foo+@bar.example.com");
}
