//! S-04 spike: find and replace for the gpui-component editor (PRD E-8).
//!
//! `find` is the candidate matcher for our own find bar in `sprig-ui`
//! (TDD §7.1). It searches a rope snapshot and gives UTF-8 byte ranges,
//! the same offsets `EditorState` uses. The editor tests are in
//! `tests/editor.rs`.

pub mod find {
    use regex::{Regex, RegexBuilder};
    use ropey::Rope;
    use std::ops::Range;

    /// The find bar options (E-8).
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Query {
        pub text: String,
        pub case_sensitive: bool,
        pub whole_word: bool,
        pub regex: bool,
    }

    impl Query {
        pub fn new(text: &str) -> Self {
            Self {
                text: text.into(),
                ..Self::default()
            }
        }
        pub fn case(mut self) -> Self {
            self.case_sensitive = true;
            self
        }
        pub fn word(mut self) -> Self {
            self.whole_word = true;
            self
        }
        pub fn regex(mut self) -> Self {
            self.regex = true;
            self
        }
    }

    /// A compiled query.
    #[derive(Debug, Clone)]
    pub struct Matcher {
        re: Regex,
        query: Query,
    }

    impl Matcher {
        /// `Ok(None)` for an empty query. `Err` for a bad regex: the find
        /// bar shows the message and no matches.
        pub fn new(query: &Query) -> Result<Option<Self>, regex::Error> {
            if query.text.is_empty() {
                return Ok(None);
            }
            let pattern = if query.regex {
                query.text.clone()
            } else {
                regex::escape(&query.text)
            };
            let re = RegexBuilder::new(&pattern)
                // Unicode-aware, unlike the built-in ASCII-only folding.
                .case_insensitive(!query.case_sensitive)
                // `^` and `$` match at line start and end, as in editors.
                .multi_line(true)
                // Guard against huge compiled programs from user input.
                .size_limit(1 << 22)
                .build()?;
            Ok(Some(Self {
                re,
                query: query.clone(),
            }))
        }

        /// All non-empty, non-overlapping matches, in order.
        pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
            self.re
                .find_iter(text)
                .map(|m| m.range())
                .filter(|r| !r.is_empty())
                .filter(|r| !self.query.whole_word || is_whole_word(text, r))
                .collect()
        }

        /// Search a rope snapshot. One contiguous copy (`regex` needs a
        /// `&str`); the built-in search does the same copy.
        pub fn find_all_rope(&self, rope: &Rope) -> Vec<Range<usize>> {
            self.find_all(&rope.to_string())
        }

        /// The text that replaces `range`. In regex mode `$1`, `${name}`
        /// expand from the match; else the replacement is literal.
        pub fn replacement_for(&self, text: &str, range: &Range<usize>, replacement: &str) -> String {
            if !self.query.regex {
                return replacement.to_string();
            }
            let mut out = String::new();
            if let Some(caps) = self.re.captures_at(text, range.start)
                && caps.get(0).map(|m| m.range()) == Some(range.clone())
            {
                caps.expand(replacement, &mut out);
            } else {
                out.push_str(replacement);
            }
            out
        }

        /// Replace-all as ONE edit: the range from the first match start to
        /// the last match end, and the new text for that range. Text outside
        /// the range does not change, so the highlighter re-parses only that
        /// part and the undo entry holds only that part.
        pub fn replace_all_edit(
            &self,
            text: &str,
            ranges: &[Range<usize>],
            replacement: &str,
        ) -> Option<(Range<usize>, String)> {
            let first = ranges.first()?.start;
            let last = ranges.last()?.end;
            let mut out = String::with_capacity(last - first);
            let mut at = first;
            for r in ranges {
                out.push_str(&text[at..r.start]);
                out.push_str(&self.replacement_for(text, r, replacement));
                at = r.end;
            }
            Some((first..last, out))
        }
    }

    fn is_word_char(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    /// The match does not start or end inside a word.
    fn is_whole_word(text: &str, r: &Range<usize>) -> bool {
        let before = text[..r.start].chars().next_back();
        let after = text[r.end..].chars().next();
        let first = text[r.clone()].chars().next();
        let last = text[r.clone()].chars().next_back();
        let open = !(before.is_some_and(is_word_char) && first.is_some_and(is_word_char));
        let close = !(after.is_some_and(is_word_char) && last.is_some_and(is_word_char));
        open && close
    }

    /// Index of the first match at or after `offset` (wraps to 0).
    pub fn first_at_or_after(ranges: &[Range<usize>], offset: usize) -> Option<usize> {
        if ranges.is_empty() {
            return None;
        }
        Some(ranges.partition_point(|r| r.start < offset) % ranges.len())
    }

    /// Next and previous index with wrap.
    pub fn next_ix(len: usize, ix: usize) -> usize {
        (ix + 1) % len
    }
    pub fn prev_ix(len: usize, ix: usize) -> usize {
        (ix + len - 1) % len
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn find(q: Query, text: &str) -> Vec<&str> {
            let m = Matcher::new(&q).unwrap().unwrap();
            m.find_all(text).into_iter().map(|r| &text[r]).collect()
        }

        #[test]
        fn literal_case_insensitive_is_unicode_aware() {
            let t = "Foo foo FOO Ärger ärger";
            assert_eq!(find(Query::new("foo"), t), ["Foo", "foo", "FOO"]);
            assert_eq!(find(Query::new("ärger"), t), ["Ärger", "ärger"]);
            assert_eq!(find(Query::new("foo").case(), t), ["foo"]);
        }

        #[test]
        fn literal_escapes_regex_chars() {
            assert_eq!(find(Query::new("a.b"), "a.b axb"), ["a.b"]);
            assert_eq!(find(Query::new("[x]"), "[x] x"), ["[x]"]);
        }

        #[test]
        fn whole_word() {
            let t = "cat concat cat_x cat. (cat) catty";
            assert_eq!(find(Query::new("cat").word(), t), ["cat", "cat", "cat"]);
            // Query edges that are not word chars do not need a boundary.
            assert_eq!(find(Query::new("(cat)").word(), t), ["(cat)"]);
            assert_eq!(find(Query::new("café").word(), "café cafés"), ["café"]);
        }

        #[test]
        fn regex_and_line_anchors() {
            let t = "# One\ntext\n## Two\n";
            assert_eq!(find(Query::new(r"^#+ \w+$").regex(), t), ["# One", "## Two"]);
            assert_eq!(find(Query::new(r"\d+").regex(), "a1 b22"), ["1", "22"]);
            // Empty matches are skipped (they would loop the find bar).
            assert!(find(Query::new("x*").regex(), "abc").is_empty());
        }

        #[test]
        fn bad_regex_is_an_error() {
            assert!(Matcher::new(&Query::new("(").regex()).is_err());
            assert!(Matcher::new(&Query::new("(")).unwrap().is_some());
            assert!(Matcher::new(&Query::new("")).unwrap().is_none());
        }

        #[test]
        fn replace_all_edit_with_captures() {
            let t = "x [a](u1) y [b](u2) z";
            let m = Matcher::new(&Query::new(r"\[(\w)\]\((\w+)\)").regex()).unwrap().unwrap();
            let ranges = m.find_all(t);
            let (range, new) = m.replace_all_edit(t, &ranges, "<$2|$1>").unwrap();
            assert_eq!(range, 2..19);
            let mut out = t.to_string();
            out.replace_range(range, &new);
            assert_eq!(out, "x <u1|a> y <u2|b> z");
        }

        #[test]
        fn literal_replacement_is_not_expanded() {
            let t = "a a";
            let m = Matcher::new(&Query::new("a")).unwrap().unwrap();
            let r = m.find_all(t);
            assert_eq!(m.replace_all_edit(t, &r, "$1").unwrap().1, "$1 $1");
        }

        #[test]
        fn navigation_wraps() {
            let r = vec![2..3, 5..6, 9..10];
            assert_eq!(first_at_or_after(&r, 0), Some(0));
            assert_eq!(first_at_or_after(&r, 4), Some(1));
            assert_eq!(first_at_or_after(&r, 50), Some(0));
            assert_eq!(next_ix(3, 2), 0);
            assert_eq!(prev_ix(3, 0), 2);
        }
    }
}
