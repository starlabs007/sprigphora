//! Option B: the `linkify` crate (MIT OR Apache-2.0) on the same Text runs.
//! We check how many GFM spec cases it gets right as the link finder.

use linkify::{LinkFinder, LinkKind};

/// (input, links GFM wants)
const CASES: &[(&str, &[&str])] = &[
    ("www.commonmark.org", &["www.commonmark.org"]),
    ("Visit www.commonmark.org/help for more information.", &["www.commonmark.org/help"]),
    ("Visit www.commonmark.org.", &["www.commonmark.org"]),
    ("Visit www.commonmark.org/a.b.", &["www.commonmark.org/a.b"]),
    ("www.google.com/search?q=Markup+(business)", &["www.google.com/search?q=Markup+(business)"]),
    ("www.google.com/search?q=Markup+(business)))", &["www.google.com/search?q=Markup+(business)"]),
    ("(www.google.com/search?q=Markup+(business))", &["www.google.com/search?q=Markup+(business)"]),
    ("(www.google.com/search?q=Markup+(business)", &["www.google.com/search?q=Markup+(business)"]),
    ("www.google.com/search?q=(business))+ok", &["www.google.com/search?q=(business))+ok"]),
    ("www.google.com/search?q=commonmark&hl=en", &["www.google.com/search?q=commonmark&hl=en"]),
    ("www.google.com/search?q=commonmark&hl;", &["www.google.com/search?q=commonmark"]),
    ("www.commonmark.org/he<lp", &["www.commonmark.org/he"]),
    ("http://commonmark.org", &["http://commonmark.org"]),
    ("(Visit https://encrypted.google.com/search?q=Markup+(business))", &["https://encrypted.google.com/search?q=Markup+(business)"]),
    ("Anonymous FTP is available at ftp://foo.bar.baz.", &["ftp://foo.bar.baz"]),
    ("foo@bar.baz", &["foo@bar.baz"]),
    ("hello@mail+xyz.example isn't valid, but hello+xyz@mail.example is.", &["hello+xyz@mail.example"]),
    ("a.b-c_d@a.b", &["a.b-c_d@a.b"]),
    ("a.b-c_d@a.b.", &["a.b-c_d@a.b"]),
    ("a.b-c_d@a.b-", &[]),
    ("a.b-c_d@a.b_", &[]),
    // Not links in GFM.
    ("example.com", &[]),
    ("foo://bar.baz", &[]),
    ("xwww.a.com", &[]),
];

#[test]
fn linkify_vs_gfm() {
    let mut f = LinkFinder::new();
    f.url_must_have_scheme(false);
    f.kinds(&[LinkKind::Url, LinkKind::Email]);
    let mut bad = 0;
    for (input, want) in CASES {
        let got: Vec<&str> = f.links(input).map(|l| l.as_str()).collect();
        if got != *want {
            bad += 1;
            eprintln!("linkify {input:?}: got {got:?}, want {want:?}");
        }
    }
    eprintln!("linkify wrong on {bad}/{} cases", CASES.len());
    // Recorded result: linkify does not follow the GFM rules.
    assert!(bad > 0);
}
