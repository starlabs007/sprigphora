//! Cases outside the spec examples: source ranges, places where no link may
//! start, and how the pass splits pulldown-cmark's Text events.

use pulldown_cmark::{Event, Parser};
use s06_autolinks::{Kind, find_autolinks, options, parse_with_autolinks, to_html};

fn links(src: &str) -> Vec<(&str, String, Kind)> {
    let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
    find_autolinks(src, &events)
        .into_iter()
        .map(|l| (&src[l.range.clone()], l.href, l.kind))
        .collect()
}

fn texts(src: &str) -> Vec<&str> {
    links(src).into_iter().map(|l| l.0).collect()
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
    assert_eq!(texts("http://localhost:8080/x\n"), ["http://localhost:8080/x"]);
    assert_eq!(texts("http://ä.de\n"), ["http://ä.de"]);
}

#[test]
fn entities_and_escapes() {
    // Entity inside: the text event is "&" but the source is "&amp;".
    let src = "www.a.com/?x=1&amp;y=2 end\n";
    assert_eq!(texts(src), ["www.a.com/?x=1&amp;y=2"]);
    assert_eq!(
        to_html(src, true),
        "<p><a href=\"http://www.a.com/?x=1&amp;amp;y=2\">www.a.com/?x=1&amp;y=2</a> end</p>\n"
    );
    // Trailing entity-like text is cut.
    assert_eq!(texts("www.a.com/&amp;\n"), ["www.a.com/"]);
    // Backslash escape inside.
    assert_eq!(texts("www.a.com/a\\_b\n"), ["www.a.com/a\\_b"]);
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
    assert_eq!(texts("see www.a.com\r\nand b@c.de\r\n"), ["www.a.com", "b@c.de"]);
}

/// Every Text and Link event the pass makes has the right source range,
/// and the event stream stays balanced.
#[test]
fn events_keep_ranges() {
    let src = "a www.x.com/p_q b&amp;c http://y.z/(1) d e@f.gh\n\n*www.e.org*\n";
    let events = parse_with_autolinks(src);
    let mut depth = 0i32;
    let mut link_text = String::new();
    for (ev, r) in &events {
        match ev {
            Event::Text(t) if t.as_ref() != "&" => assert_eq!(t.as_ref(), &src[r.clone()]),
            Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) => {
                depth += 1;
                link_text.push_str(&src[r.clone()]);
                link_text.push('|');
                assert!(dest_url.ends_with(&src[r.clone()]));
            }
            Event::End(pulldown_cmark::TagEnd::Link) => depth -= 1,
            _ => {}
        }
        assert!(depth == 0 || depth == 1);
    }
    assert_eq!(depth, 0);
    assert_eq!(link_text, "www.x.com/p_q|http://y.z/(1)|e@f.gh|www.e.org|");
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
}
