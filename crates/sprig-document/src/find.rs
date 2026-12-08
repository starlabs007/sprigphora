//! Find and replace in one document (E-8, TDD §7.1, C-9).
//!
//! The find bar in `sprig-ui` uses [`Matcher`] on the document text. Ranges
//! are UTF-8 byte offsets, the same offsets as the editor uses. The design
//! comes from spike S-04 (`spikes/s04-find-replace/`).
//!
//! ```
//! use sprig_document::find::{FindQuery, Matcher};
//!
//! let query = FindQuery { whole_word: true, ..FindQuery::new("cat") };
//! let matcher = Matcher::new(&query).unwrap().unwrap();
//! let text = "cat concat Cat";
//! let found: Vec<_> = matcher.find_all(text).into_iter().map(|r| &text[r]).collect();
//! assert_eq!(found, ["cat", "Cat"]);
//! ```

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// The largest compiled regex, in bytes. A pattern from the user that needs
/// more gives an error, not a long wait. The same value as in spike S-04.
pub const REGEX_SIZE_LIMIT: usize = 1 << 22;

/// The text to find and the find bar options (E-8).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindQuery {
    /// The text or the pattern.
    pub text: String,
    /// Letter case must be the same. Off: Unicode case folding.
    pub case_sensitive: bool,
    /// A match must not start or end inside a word.
    pub whole_word: bool,
    /// `text` is a regular expression (`regex` crate syntax).
    pub regex: bool,
}

impl FindQuery {
    /// A query for `text` with all options off.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// A regular expression that does not compile. The find bar shows it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadPattern(pub String);

/// The query text that finds `text` as it is: in regex mode, the regex
/// characters are escaped. For a find query made from the selected text.
pub fn literal_query(text: &str, regex: bool) -> String {
    if regex {
        regex::escape(text)
    } else {
        text.to_string()
    }
}

/// A compiled [`FindQuery`].
#[derive(Debug, Clone)]
pub struct Matcher {
    re: Regex,
    whole_word: bool,
    regex: bool,
}

impl Matcher {
    /// `Ok(None)` for an empty query. `Err` for a bad regular expression.
    pub fn new(query: &FindQuery) -> Result<Option<Self>, BadPattern> {
        if query.text.is_empty() {
            return Ok(None);
        }
        let pattern = if query.regex {
            query.text.clone()
        } else {
            regex::escape(&query.text)
        };
        let re = RegexBuilder::new(&pattern)
            // Unicode case folding (the editor's own search is ASCII only).
            .case_insensitive(!query.case_sensitive)
            // `^` and `$` match at each line start and end, as in editors.
            .multi_line(true)
            .size_limit(REGEX_SIZE_LIMIT)
            .build()
            .map_err(|error| BadPattern(error.to_string()))?;
        Ok(Some(Self {
            re,
            whole_word: query.whole_word,
            regex: query.regex,
        }))
    }

    /// All matches in `text`, in order. They do not overlap. Empty matches
    /// are left out: "next" cannot move past them.
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.find_iter(text).collect()
    }

    /// The matches of [`Matcher::find_all`], one at a time. Workspace
    /// search (S-1) uses it to stop at its match limit.
    pub fn find_iter<'t>(&'t self, text: &'t str) -> impl Iterator<Item = Range<usize>> + 't {
        self.re
            .find_iter(text)
            .map(|found| found.range())
            .filter(|range| !range.is_empty())
            .filter(move |range| !self.whole_word || is_whole_word(text, range))
    }

    /// Whether `range` of `text` is a match: the match that starts there
    /// ends at `range.end`. Open at match (S-4) uses it to see if a search
    /// result is still in the text. A match that an earlier match overlaps
    /// is not one of [`Matcher::find_all`], but this returns `true` for it.
    pub fn is_match_at(&self, text: &str, range: &Range<usize>) -> bool {
        if range.is_empty()
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return false;
        }
        self.re
            .find_at(text, range.start)
            .is_some_and(|found| found.range() == *range)
            && (!self.whole_word || is_whole_word(text, range))
    }

    /// The text that replaces the match at `range` of `text`. In regex mode,
    /// `$1` and `${name}` get the text of their group; else `replacement` is
    /// used as it is.
    pub fn replacement_for(&self, text: &str, range: &Range<usize>, replacement: &str) -> String {
        if !self.regex {
            return replacement.to_string();
        }
        let mut out = String::new();
        match self.re.captures_at(text, range.start) {
            Some(captures) if captures.get(0).map(|m| m.range()) == Some(range.clone()) => {
                captures.expand(replacement, &mut out);
            }
            _ => out.push_str(replacement),
        }
        out
    }

    /// Replace all as one edit: the range from the first match start to the
    /// last match end, and its new text. The text outside that range does
    /// not change, so the undo step and the highlighter re-parse hold only
    /// that part. `None` if there are no matches.
    pub fn replace_all_edit(
        &self,
        text: &str,
        matches: &[Range<usize>],
        replacement: &str,
    ) -> Option<(Range<usize>, String)> {
        let first = matches.first()?.start;
        let last = matches.last()?.end;
        let mut out = String::with_capacity(last - first);
        let mut at = first;
        for range in matches {
            out.push_str(&text[at..range.start]);
            out.push_str(&self.replacement_for(text, range, replacement));
            at = range.end;
        }
        Some((first..last, out))
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The match does not start or end inside a word. An edge of the match that
/// is not a word character needs no word boundary there, so `(cat)` finds
/// `(cat)` with whole word on.
fn is_whole_word(text: &str, range: &Range<usize>) -> bool {
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    let first = text[range.clone()].chars().next();
    let last = text[range.clone()].chars().next_back();
    let open = !(before.is_some_and(is_word_char) && first.is_some_and(is_word_char));
    let close = !(after.is_some_and(is_word_char) && last.is_some_and(is_word_char));
    open && close
}

/// The index of the first match that starts at or after `offset`. After the
/// last match it wraps to the first. `None` if there are no matches.
pub fn first_at_or_after(matches: &[Range<usize>], offset: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(matches.partition_point(|range| range.start < offset) % matches.len())
}

/// The index of the last match that starts before `offset`. Before the
/// first match it wraps to the last. `None` if there are no matches.
pub fn last_before(matches: &[Range<usize>], offset: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let after = matches.partition_point(|range| range.start < offset);
    Some((after + matches.len() - 1) % matches.len())
}

/// The next index of `len` matches, with wrap.
pub fn next_index(len: usize, index: usize) -> usize {
    (index + 1) % len
}

/// The previous index of `len` matches, with wrap.
pub fn previous_index(len: usize, index: usize) -> usize {
    (index + len - 1) % len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> FindQuery {
        FindQuery::new(text)
    }

    fn find(query: FindQuery, text: &str) -> Vec<&str> {
        let matcher = Matcher::new(&query).unwrap().unwrap();
        matcher
            .find_all(text)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn case_options() {
        let text = "Foo foo FOO";
        assert_eq!(find(query("foo"), text), ["Foo", "foo", "FOO"]);
        let case = FindQuery {
            case_sensitive: true,
            ..query("foo")
        };
        assert_eq!(find(case, text), ["foo"]);
    }

    #[test]
    fn case_folding_is_unicode() {
        let text = "Ärger ärger ÄRGER Straße";
        assert_eq!(find(query("ärger"), text), ["Ärger", "ärger", "ÄRGER"]);
        assert_eq!(find(query("STRASSE"), text), Vec::<&str>::new());
        assert_eq!(find(query("straße"), text), ["Straße"]);
        assert_eq!(find(query("σ"), "Σ σ ς"), ["Σ", "σ", "ς"]);
    }

    #[test]
    fn literal_mode_escapes_regex_characters() {
        assert_eq!(find(query("a.b"), "a.b axb"), ["a.b"]);
        assert_eq!(find(query("[x]"), "[x] x"), ["[x]"]);
        assert_eq!(find(query("$1"), "cost $1"), ["$1"]);
    }

    #[test]
    fn literal_query_escapes_only_in_regex_mode() {
        assert_eq!(literal_query("a.b", false), "a.b");
        assert_eq!(literal_query("a.b", true), r"a\.b");
        let escaped = FindQuery {
            regex: true,
            ..query(&literal_query("(x)", true))
        };
        assert_eq!(find(escaped, "(x) x"), ["(x)"]);
    }

    #[test]
    fn whole_word() {
        let text = "cat concat cat_x cat. (cat) catty";
        let word = |text: &str| FindQuery {
            whole_word: true,
            ..query(text)
        };
        assert_eq!(find(word("cat"), text), ["cat", "cat", "cat"]);
        assert_eq!(find(word("(cat)"), text), ["(cat)"]);
        assert_eq!(find(word("café"), "café cafés"), ["café"]);
        let regex_word = FindQuery {
            regex: true,
            ..word(r"c\w+")
        };
        assert_eq!(find(regex_word, "cat concat xcat"), ["cat", "concat"]);
    }

    #[test]
    fn regex_and_line_anchors() {
        let regex = |text: &str| FindQuery {
            regex: true,
            ..query(text)
        };
        let text = "# One\ntext\n## Two\n";
        assert_eq!(find(regex(r"^#+ \w+$"), text), ["# One", "## Two"]);
        assert_eq!(find(regex(r"\d+"), "a1 b22"), ["1", "22"]);
        assert_eq!(find(regex("^"), text), Vec::<&str>::new());
    }

    #[test]
    fn empty_matches_are_left_out() {
        let regex = FindQuery {
            regex: true,
            ..query("x*")
        };
        assert_eq!(find(regex, "abxc"), ["x"]);
    }

    #[test]
    fn bad_regex_is_an_error_and_empty_query_is_none() {
        let bad = FindQuery {
            regex: true,
            ..query("(")
        };
        assert!(Matcher::new(&bad).is_err());
        assert!(Matcher::new(&query("(")).unwrap().is_some());
        assert!(Matcher::new(&query("")).unwrap().is_none());
    }

    #[test]
    fn regex_replace_expands_groups() {
        let text = "x [a](u1) y [b](u2) z";
        let regex = FindQuery {
            regex: true,
            ..query(r"\[(\w)\]\((?<url>\w+)\)")
        };
        let matcher = Matcher::new(&regex).unwrap().unwrap();
        let matches = matcher.find_all(text);
        assert_eq!(matcher.replacement_for(text, &matches[0], "$1"), "a");
        let (range, new) = matcher
            .replace_all_edit(text, &matches, "<${url}|$1>")
            .unwrap();
        assert_eq!(range, 2..19);
        let mut out = text.to_string();
        out.replace_range(range, &new);
        assert_eq!(out, "x <u1|a> y <u2|b> z");
    }

    #[test]
    fn literal_replace_is_not_expanded() {
        let text = "a a";
        let matcher = Matcher::new(&query("a")).unwrap().unwrap();
        let matches = matcher.find_all(text);
        assert_eq!(
            matcher.replace_all_edit(text, &matches, "$1").unwrap().1,
            "$1 $1"
        );
        assert_eq!(matcher.replace_all_edit(text, &[], "b"), None);
    }

    #[test]
    fn is_match_at_checks_the_range_and_the_options() {
        let text = "cat concat\nCat café";
        let matcher = Matcher::new(&query("cat")).unwrap().unwrap();
        assert!(matcher.is_match_at(text, &(0..3)));
        assert!(matcher.is_match_at(text, &(7..10)));
        assert!(matcher.is_match_at(text, &(11..14)));
        assert!(!matcher.is_match_at(text, &(1..4)), "not a match");
        assert!(!matcher.is_match_at(text, &(0..2)), "the match is longer");
        assert!(!matcher.is_match_at(text, &(0..0)), "empty");
        assert!(!matcher.is_match_at(text, &(18..21)), "after the end");
        assert!(!matcher.is_match_at(text, &(18..19)), "not a char boundary");
        let word = FindQuery {
            whole_word: true,
            ..query("cat")
        };
        let word = Matcher::new(&word).unwrap().unwrap();
        assert!(word.is_match_at(text, &(0..3)));
        assert!(!word.is_match_at(text, &(7..10)), "inside a word");
        let anchored = FindQuery {
            regex: true,
            ..query("^cat")
        };
        let anchored = Matcher::new(&anchored).unwrap().unwrap();
        assert!(anchored.is_match_at(text, &(11..14)), "line start");
        assert!(!anchored.is_match_at(text, &(7..10)));
    }

    #[test]
    fn navigation_wraps() {
        let matches = vec![2..3, 5..6, 9..10];
        assert_eq!(first_at_or_after(&matches, 0), Some(0));
        assert_eq!(first_at_or_after(&matches, 5), Some(1));
        assert_eq!(first_at_or_after(&matches, 50), Some(0));
        assert_eq!(last_before(&matches, 5), Some(0));
        assert_eq!(last_before(&matches, 2), Some(2));
        assert_eq!(first_at_or_after(&[], 0), None);
        assert_eq!(last_before(&[], 0), None);
        assert_eq!(next_index(3, 2), 0);
        assert_eq!(previous_index(3, 0), 2);
    }
}
