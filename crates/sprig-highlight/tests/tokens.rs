//! Token runs of the Markdown source (issue #49, "Done when").

use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use ropey::Rope;
use sprig_highlight::{
    BLOCK_QUERY, BlockParser, BlockTree, CAPTURE_PREFIX, Highlighter, INLINE_QUERY, MdToken,
    TokenRun, TokenStyle, resolve, token_of_capture,
};
use sprig_theme::Color;

fn tree(text: &str) -> BlockTree {
    BlockParser::new()
        .parse(&Rope::from(text), None, None)
        .expect("no budget: always a tree")
}

fn runs(text: &str) -> Vec<TokenRun> {
    Highlighter::new().tokens(&tree(text), 0..text.len(), true)
}

/// The tokens on the first run that holds `needle` (the first match in
/// `text`) all through.
fn tokens_on(text: &str, needle: &str) -> Vec<MdToken> {
    let start = text.find(needle).expect("needle is in the text");
    let range = start..start + needle.len();
    let runs = runs(text);
    let mut on: Option<Vec<MdToken>> = None;
    for run in runs
        .iter()
        .filter(|r| r.range.start < range.end && r.range.end > range.start)
    {
        // Tokens on every run of the needle.
        on = Some(match on {
            None => run.tokens.clone(),
            Some(prev) => prev
                .into_iter()
                .filter(|t| run.tokens.contains(t))
                .collect(),
        });
    }
    let covered: usize = runs
        .iter()
        .map(|r| {
            r.range
                .end
                .min(range.end)
                .saturating_sub(r.range.start.max(range.start))
        })
        .sum();
    if covered < needle.len() {
        return Vec::new();
    }
    on.unwrap_or_default()
}

fn fixture() -> String {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/highlight/all-tokens.md");
    std::fs::read_to_string(path).expect("fixture exists")
}

/// One line per run: range, source text, tokens.
fn dump(text: &str, runs: &[TokenRun]) -> String {
    let mut out = String::new();
    for run in runs {
        let tokens: Vec<_> = run.tokens.iter().map(|t| t.key()).collect();
        writeln!(
            out,
            "{:?} {:?} {}",
            run.range,
            &text[run.range.clone()],
            tokens.join(" < ")
        )
        .unwrap();
    }
    out
}

#[test]
fn fixture_snapshot() {
    let text = fixture();
    insta::assert_snapshot!(dump(&text, &runs(&text)));
}

#[test]
fn fixture_has_every_token() {
    let text = fixture();
    let found: BTreeSet<MdToken> = runs(&text).into_iter().flat_map(|r| r.tokens).collect();
    let missing: Vec<_> = MdToken::ALL
        .iter()
        .filter(|t| !found.contains(t))
        .map(|t| t.key())
        .collect();
    assert!(missing.is_empty(), "tokens not in the fixture: {missing:?}");
}

#[test]
fn every_capture_name_is_a_token() {
    for query in [BLOCK_QUERY, INLINE_QUERY] {
        for line in query.lines().filter(|l| !l.trim_start().starts_with(';')) {
            for word in line.split(|c: char| c.is_whitespace() || c == ')' || c == '(') {
                let Some(name) = word.strip_prefix('@') else {
                    continue;
                };
                assert!(
                    name.starts_with(CAPTURE_PREFIX) && token_of_capture(name).is_some(),
                    "capture {name:?} is not {CAPTURE_PREFIX:?} + an MdToken key"
                );
            }
        }
    }
}

#[test]
fn emphasis_in_a_heading_keeps_the_heading_color_and_adds_the_style() {
    let text = "# A **strong** and *emphasis* heading\n";
    assert_eq!(
        tokens_on(text, "strong"),
        [MdToken::Heading1Text, MdToken::Strong]
    );
    assert_eq!(
        tokens_on(text, "emphasis"),
        [MdToken::Heading1Text, MdToken::Emphasis]
    );

    let red = Color::rgb(255, 0, 0);
    let style = |token| match token {
        MdToken::Heading1Text => TokenStyle {
            fg: Some(red),
            weight: Some(600),
            ..TokenStyle::default()
        },
        MdToken::Strong => TokenStyle {
            weight: Some(800),
            ..TokenStyle::default()
        },
        _ => TokenStyle::default(),
    };
    let start = text.find("strong").unwrap();
    let styles = resolve(&runs(text), style);
    let (_, strong) = styles
        .iter()
        .find(|(r, _)| r.contains(&start))
        .expect("strong text has a style");
    assert_eq!(strong.fg, Some(red));
    assert_eq!(strong.weight, Some(800));
}

#[test]
fn quote_markers_and_list_indents_are_not_inline_text() {
    // Strong across two lines of a quote: the `> ` of line 2 is a quote
    // marker, not strong text.
    let quote = "> **one\n> two**\n";
    let second_marker = quote.rfind("> ").unwrap();
    let on_marker = runs(quote)
        .into_iter()
        .find(|r| r.range.contains(&second_marker))
        .expect("the marker has a run")
        .tokens;
    assert!(on_marker.contains(&MdToken::QuoteMarker), "{on_marker:?}");
    assert!(!on_marker.contains(&MdToken::Strong), "{on_marker:?}");
    assert!(tokens_on(quote, "two").contains(&MdToken::Strong));

    // Emphasis across two lines of a list item: the indent is not emphasis.
    let list = "- *one\n  two*\n";
    let indent = list.find("\n  ").unwrap() + 1;
    assert!(
        runs(list)
            .iter()
            .filter(|r| r.range.contains(&indent))
            .all(|r| !r.tokens.contains(&MdToken::Emphasis))
    );
    assert!(tokens_on(list, "two").contains(&MdToken::Emphasis));
}

#[test]
fn footnote_refs_and_definitions() {
    let text = "Text[^note] and a [link].\n\n[^note]: The note.\n";
    assert!(tokens_on(text, "^note").contains(&MdToken::Footnote));
    let definition = text.rfind("[^note]").unwrap();
    let on_definition = runs(text)
        .into_iter()
        .find(|r| r.range.contains(&(definition + 1)))
        .unwrap()
        .tokens;
    assert!(
        on_definition.contains(&MdToken::Footnote),
        "{on_definition:?}"
    );
    assert!(!tokens_on(text, "link").contains(&MdToken::Footnote));
}

#[test]
fn alert_labels() {
    for label in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION", "note"] {
        let text = format!("> [!{label}]\n> Text.\n");
        assert!(
            tokens_on(&text, &format!("!{label}")).contains(&MdToken::AlertLabel),
            "{label}"
        );
    }
    let text = "> [!OTHER]\n> Text.\n";
    assert!(!tokens_on(text, "!OTHER").contains(&MdToken::AlertLabel));
}

#[test]
fn block_only_has_no_inline_tokens() {
    let text = "# A *heading*\n\nSome **strong** text.\n";
    let runs = Highlighter::new().tokens(&tree(text), 0..text.len(), false);
    let found: BTreeSet<_> = runs.into_iter().flat_map(|r| r.tokens).collect();
    assert!(found.contains(&MdToken::Heading1Text));
    assert!(!found.contains(&MdToken::Emphasis));
    assert!(!found.contains(&MdToken::Strong));
}

#[test]
fn highlighting_does_not_change_the_text() {
    // F-11: the highlighter reads a rope; the rope is the same after it.
    let text = fixture();
    let rope = Rope::from(text.as_str());
    let tree = BlockParser::new().parse(&rope, None, None).unwrap();
    let mut highlighter = Highlighter::new();
    highlighter.tokens(&tree, 0..rope.len(), true);
    sprig_highlight::embedded(&tree, 0..rope.len());
    assert_eq!(rope.to_string().as_bytes(), text.as_bytes());
    assert_eq!(tree.text().to_string().as_bytes(), text.as_bytes());
}
