//! Token runs: captures that overlap, cut into ranges that do not.

use std::ops::Range;

use sprig_theme::{MdToken, TokenStyle};

/// A range of the text and the tokens on it, lowest priority first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRun {
    /// Byte range in the text.
    pub range: Range<usize>,
    /// The tokens on the range. Each one at most once; a later token wins
    /// over an earlier one, field by field (see [`resolve`]).
    pub tokens: Vec<MdToken>,
}

/// A capture of a query: a byte range, its token and its priority. A
/// higher priority wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capture {
    pub start: usize,
    pub end: usize,
    pub priority: u32,
    pub token: MdToken,
}

/// Cut `captures` into runs that do not overlap, in text order. Ranges with
/// no capture have no run. Next runs with the same tokens become one run.
pub(crate) fn to_runs(mut captures: Vec<Capture>) -> Vec<TokenRun> {
    captures.retain(|c| c.start < c.end);
    let mut cuts: Vec<usize> = captures.iter().flat_map(|c| [c.start, c.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    captures.sort_by_key(|c| c.start);

    let mut runs: Vec<TokenRun> = Vec::new();
    let mut active: Vec<Capture> = Vec::new();
    let mut next = 0;
    for cut in cuts.windows(2) {
        let (from, to) = (cut[0], cut[1]);
        active.retain(|c| c.end > from);
        while let Some(capture) = captures.get(next).filter(|c| c.start <= from) {
            active.push(*capture);
            next += 1;
        }
        if active.is_empty() {
            continue;
        }
        let mut layers = active.clone();
        // Stable: same priority keeps the text order (outer first).
        layers.sort_by_key(|c| c.priority);
        let mut tokens: Vec<MdToken> = Vec::with_capacity(layers.len());
        for layer in layers {
            // Keep the last (highest) place of a token.
            tokens.retain(|&t| t != layer.token);
            tokens.push(layer.token);
        }
        match runs.last_mut() {
            Some(last) if last.range.end == from && last.tokens == tokens => last.range.end = to,
            _ => runs.push(TokenRun {
                range: from..to,
                tokens,
            }),
        }
    }
    runs
}

/// Lay `top` over `base`, field by field: a field that `top` sets wins.
pub fn merge_style(base: &mut TokenStyle, top: &TokenStyle) {
    base.fg = top.fg.or(base.fg);
    base.bg = top.bg.or(base.bg);
    base.weight = top.weight.or(base.weight);
    base.italic = top.italic.or(base.italic);
    base.underline = top.underline.or(base.underline);
    base.strikethrough = top.strikethrough.or(base.strikethrough);
}

/// The style of each run: the styles of its tokens, merged in order with
/// [`merge_style`]. `style` gives the style of a token, for example
/// `|token| theme.markdown(token)`. Runs with no style are left out.
pub fn resolve(
    runs: &[TokenRun],
    style: impl Fn(MdToken) -> TokenStyle,
) -> Vec<(Range<usize>, TokenStyle)> {
    runs.iter()
        .filter_map(|run| {
            let mut merged = TokenStyle::default();
            for &token in &run.tokens {
                merge_style(&mut merged, &style(token));
            }
            (merged != TokenStyle::default()).then(|| (run.range.clone(), merged))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprig_theme::Color;

    fn capture(range: Range<usize>, priority: u32, token: MdToken) -> Capture {
        Capture {
            start: range.start,
            end: range.end,
            priority,
            token,
        }
    }

    #[test]
    fn overlaps_cut_into_runs_in_priority_order() {
        // Strong (priority 5) in a heading (priority 1); the heading starts
        // later in the list but covers more.
        let runs = to_runs(vec![
            capture(4..8, 5, MdToken::Strong),
            capture(2..10, 1, MdToken::Heading1Text),
        ]);
        let want = [
            (2..4, vec![MdToken::Heading1Text]),
            (4..8, vec![MdToken::Heading1Text, MdToken::Strong]),
            (8..10, vec![MdToken::Heading1Text]),
        ];
        assert_eq!(
            runs.iter()
                .map(|r| (r.range.clone(), r.tokens.clone()))
                .collect::<Vec<_>>(),
            want
        );
    }

    #[test]
    fn gaps_have_no_run_and_equal_runs_join() {
        let runs = to_runs(vec![
            capture(0..2, 1, MdToken::Emphasis),
            capture(2..4, 1, MdToken::Emphasis),
            capture(6..7, 1, MdToken::Emphasis),
            capture(9..9, 1, MdToken::Strong),
        ]);
        let ranges: Vec<_> = runs.iter().map(|r| r.range.clone()).collect();
        assert_eq!(ranges, [0..4, 6..7]);
    }

    #[test]
    fn a_nested_token_is_listed_once() {
        let runs = to_runs(vec![
            capture(0..10, 2, MdToken::Emphasis),
            capture(3..5, 2, MdToken::Emphasis),
        ]);
        assert!(runs.iter().all(|r| r.tokens == [MdToken::Emphasis]));
    }

    #[test]
    fn resolve_merges_field_by_field() {
        let red = Color::rgb(255, 0, 0);
        let style = |token| match token {
            MdToken::Heading1Text => TokenStyle {
                fg: Some(red),
                weight: Some(700),
                ..TokenStyle::default()
            },
            MdToken::Emphasis => TokenStyle {
                italic: Some(true),
                ..TokenStyle::default()
            },
            _ => TokenStyle::default(),
        };
        let runs = [
            TokenRun {
                range: 0..3,
                tokens: vec![MdToken::Heading1Text, MdToken::Emphasis],
            },
            TokenRun {
                range: 3..4,
                tokens: vec![MdToken::Html],
            },
        ];
        let styles = resolve(&runs, style);
        assert_eq!(
            styles,
            [(
                0..3,
                TokenStyle {
                    fg: Some(red),
                    weight: Some(700),
                    italic: Some(true),
                    ..TokenStyle::default()
                }
            )]
        );
    }
}
