//! The 11 "Autolinks (extension)" examples from the GitHub Flavored
//! Markdown spec, version 0.29-gfm (github/cmark-gfm `test/spec.txt`).
//!
//! The example inputs and outputs below are copied from the spec. The spec
//! text is licensed under CC-BY-SA 4.0
//! (<https://creativecommons.org/licenses/by-sa/4.0/>), © John MacFarlane
//! and GitHub. Changes: we only keep the examples as Rust string pairs. This
//! file is test data; it is not built into the app. All other fixtures are
//! our own (see `fixtures/README.md`).

mod common;

use common::{links_in, links_in_html};
use sprig_markdown::parse;

/// The version passed to `parse`; not used by these checks.
const VERSION: u64 = 0;

/// `(markdown, expected HTML)` pairs, in spec order.
const EXAMPLES: &[(&str, &str)] = &[
    (
        "www.commonmark.org\n",
        "<p><a href=\"http://www.commonmark.org\">www.commonmark.org</a></p>\n",
    ),
    (
        "Visit www.commonmark.org/help for more information.\n",
        "<p>Visit <a href=\"http://www.commonmark.org/help\">www.commonmark.org/help</a> for more information.</p>\n",
    ),
    (
        "Visit www.commonmark.org.\n\nVisit www.commonmark.org/a.b.\n",
        "<p>Visit <a href=\"http://www.commonmark.org\">www.commonmark.org</a>.</p>\n<p>Visit <a href=\"http://www.commonmark.org/a.b\">www.commonmark.org/a.b</a>.</p>\n",
    ),
    (
        "www.google.com/search?q=Markup+(business)\n\nwww.google.com/search?q=Markup+(business)))\n\n(www.google.com/search?q=Markup+(business))\n\n(www.google.com/search?q=Markup+(business)\n",
        "<p><a href=\"http://www.google.com/search?q=Markup+(business)\">www.google.com/search?q=Markup+(business)</a></p>\n<p><a href=\"http://www.google.com/search?q=Markup+(business)\">www.google.com/search?q=Markup+(business)</a>))</p>\n<p>(<a href=\"http://www.google.com/search?q=Markup+(business)\">www.google.com/search?q=Markup+(business)</a>)</p>\n<p>(<a href=\"http://www.google.com/search?q=Markup+(business)\">www.google.com/search?q=Markup+(business)</a></p>\n",
    ),
    (
        "www.google.com/search?q=(business))+ok\n",
        "<p><a href=\"http://www.google.com/search?q=(business))+ok\">www.google.com/search?q=(business))+ok</a></p>\n",
    ),
    (
        "www.google.com/search?q=commonmark&hl=en\n\nwww.google.com/search?q=commonmark&hl;\n",
        "<p><a href=\"http://www.google.com/search?q=commonmark&amp;hl=en\">www.google.com/search?q=commonmark&amp;hl=en</a></p>\n<p><a href=\"http://www.google.com/search?q=commonmark\">www.google.com/search?q=commonmark</a>&amp;hl;</p>\n",
    ),
    (
        "www.commonmark.org/he<lp\n",
        "<p><a href=\"http://www.commonmark.org/he\">www.commonmark.org/he</a>&lt;lp</p>\n",
    ),
    (
        "http://commonmark.org\n\n(Visit https://encrypted.google.com/search?q=Markup+(business))\n\nAnonymous FTP is available at ftp://foo.bar.baz.\n",
        "<p><a href=\"http://commonmark.org\">http://commonmark.org</a></p>\n<p>(Visit <a href=\"https://encrypted.google.com/search?q=Markup+(business)\">https://encrypted.google.com/search?q=Markup+(business)</a>)</p>\n<p>Anonymous FTP is available at <a href=\"ftp://foo.bar.baz\">ftp://foo.bar.baz</a>.</p>\n",
    ),
    (
        "foo@bar.baz\n",
        "<p><a href=\"mailto:foo@bar.baz\">foo@bar.baz</a></p>\n",
    ),
    (
        "hello@mail+xyz.example isn't valid, but hello+xyz@mail.example is.\n",
        "<p>hello@mail+xyz.example isn't valid, but <a href=\"mailto:hello+xyz@mail.example\">hello+xyz@mail.example</a> is.</p>\n",
    ),
    (
        "a.b-c_d@a.b\n\na.b-c_d@a.b.\n\na.b-c_d@a.b-\n\na.b-c_d@a.b_\n",
        "<p><a href=\"mailto:a.b-c_d@a.b\">a.b-c_d@a.b</a></p>\n<p><a href=\"mailto:a.b-c_d@a.b\">a.b-c_d@a.b</a>.</p>\n<p>a.b-c_d@a.b-</p>\n<p>a.b-c_d@a.b_</p>\n",
    ),
];

/// For each example, the model has exactly the links of the expected HTML,
/// with the same `href` and link text, in order. All links in these
/// examples are extended autolinks.
#[test]
fn all_spec_examples_pass() {
    let mut failed = Vec::new();
    for (n, (md, html)) in EXAMPLES.iter().enumerate() {
        let doc = parse(md, VERSION);
        let got = links_in(md, &doc)
            .into_iter()
            .map(|l| (l.dest, l.text))
            .collect::<Vec<_>>();
        let want = links_in_html(html);
        if got != want {
            eprintln!("--- example {}\n{md}got:  {got:?}\nwant: {want:?}", n + 1);
            failed.push(n + 1);
        }
    }
    assert_eq!(EXAMPLES.len(), 11);
    assert!(failed.is_empty(), "failed examples: {failed:?}");
}
