//! The Quick Open matcher (T-6, issue #55).
//!
//! A substring match, not a fuzzy match (owner decision on #55):
//!
//! - The query is split at spaces into words. Each word must occur in the
//!   relative path as one unit.
//! - Smart case: a query with no uppercase letter ignores case; a query
//!   with one must match the case.
//! - Ranking: [`MatchTier`] first (file name same as the query, file name
//!   starts with it, file name contains all words, only the path contains
//!   them), then shorter paths, then Finder order.

use std::{
    borrow::Cow,
    ops::Range,
    path::{Path, PathBuf},
};

use sprig_workspace::natural_cmp;

/// Most results of one query. The panel shows about a dozen rows; a user
/// who does not see the file types more letters. Fewer results also keep
/// the sort and the bold ranges cheap.
pub const MAX_RESULTS: usize = 200;

/// The path separator in a relative path (macOS only, PRD §8).
const SEPARATOR: char = '/';

/// How well a path matches. A lower tier ranks higher.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum MatchTier {
    /// The file name is the same as the query.
    ExactName,
    /// The file name starts with the query.
    NamePrefix,
    /// The file name contains all words of the query.
    Name,
    /// Only the path contains all words.
    Path,
}

/// One result of [`match_paths`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PathMatch {
    /// The index of the path in the list given to [`match_paths`].
    pub index: usize,
    /// How well it matches.
    pub tier: MatchTier,
    /// The matched text, as sorted byte ranges of the path text
    /// (`to_string_lossy`) that do not overlap. The UI shows them in bold.
    pub highlights: Vec<Range<usize>>,
}

/// The paths (relative to the workspace root) that match `query`, best
/// first, at most `limit`. An empty query (only spaces) matches nothing.
pub fn match_paths(paths: &[PathBuf], query: &str, limit: usize) -> Vec<PathMatch> {
    let Some(query) = Query::new(query) else {
        return Vec::new();
    };
    let mut found: Vec<(usize, MatchTier, Cow<'_, str>)> = Vec::new();
    let mut folded = String::new();
    for (index, path) in paths.iter().enumerate() {
        let text = path.to_string_lossy();
        let hay = if query.case_sensitive {
            text.as_ref()
        } else {
            folded.clear();
            fold_into(&text, &mut folded, None);
            folded.as_str()
        };
        if let Some(tier) = query.tier(hay) {
            found.push((index, tier, text));
        }
    }
    let order = |a: &(usize, MatchTier, Cow<'_, str>), b: &(usize, MatchTier, Cow<'_, str>)| {
        a.1.cmp(&b.1)
            .then_with(|| a.2.chars().count().cmp(&b.2.chars().count()))
            .then_with(|| natural_cmp(&a.2, &b.2))
            .then_with(|| a.0.cmp(&b.0))
    };
    if found.len() > limit {
        if limit == 0 {
            return Vec::new();
        }
        found.select_nth_unstable_by(limit - 1, order);
        found.truncate(limit);
    }
    found.sort_unstable_by(order);
    found
        .into_iter()
        .map(|(index, tier, text)| PathMatch {
            index,
            tier,
            highlights: query.highlights(&text),
        })
        .collect()
}

/// A parsed query.
struct Query {
    /// The whole query (trimmed), folded if not case sensitive.
    whole: String,
    /// The words, folded if not case sensitive.
    words: Vec<String>,
    case_sensitive: bool,
}

impl Query {
    fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let case_sensitive = query.chars().any(char::is_uppercase);
        let fold = |text: &str| {
            if case_sensitive {
                text.to_owned()
            } else {
                let mut out = String::new();
                fold_into(text, &mut out, None);
                out
            }
        };
        Some(Self {
            whole: fold(query),
            words: query.split_whitespace().map(fold).collect(),
            case_sensitive,
        })
    }

    /// The tier of `hay` (the path text, folded like the query), or `None`
    /// if a word does not occur in it.
    fn tier(&self, hay: &str) -> Option<MatchTier> {
        if !self.words.iter().all(|word| hay.contains(word.as_str())) {
            return None;
        }
        let name = &hay[name_start(hay)..];
        Some(if name == self.whole {
            MatchTier::ExactName
        } else if name.starts_with(&self.whole) {
            MatchTier::NamePrefix
        } else if self.words.iter().all(|word| name.contains(word.as_str())) {
            MatchTier::Name
        } else {
            MatchTier::Path
        })
    }

    /// The bold ranges of `text` (the path text, not folded). Each word
    /// shows at its first place in the file name, else at its first place
    /// in the path.
    fn highlights(&self, text: &str) -> Vec<Range<usize>> {
        let mut hay = String::new();
        // `starts[i]`: the byte of `text` where the char of folded byte `i`
        // starts; one more entry for the end.
        let mut starts = Vec::new();
        let (hay, starts) = if self.case_sensitive {
            (text, None)
        } else {
            fold_into(text, &mut hay, Some(&mut starts));
            (hay.as_str(), Some(starts))
        };
        let to_text = |ix: usize| starts.as_ref().map_or(ix, |starts| starts[ix]);
        let name_start = name_start(hay);
        let mut ranges: Vec<Range<usize>> = self
            .words
            .iter()
            .filter_map(|word| {
                let start = hay[name_start..]
                    .find(word.as_str())
                    .map(|ix| ix + name_start)
                    .or_else(|| hay.find(word.as_str()))?;
                Some(to_text(start)..to_text(start + word.len()))
            })
            .collect();
        ranges.sort_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        merged
    }
}

/// The byte where the file name starts in a relative path text.
fn name_start(path: &str) -> usize {
    path.rfind(SEPARATOR)
        .map_or(0, |ix| ix + SEPARATOR.len_utf8())
}

/// Append `text` in lowercase to `out`, char by char (so that each folded
/// char comes from one char of `text`). With `starts`, record for each
/// byte of the folded text the byte of `text` where its char starts, and
/// then the length of `text`.
fn fold_into(text: &str, out: &mut String, mut starts: Option<&mut Vec<usize>>) {
    for (ix, ch) in text.char_indices() {
        let before = out.len();
        out.extend(ch.to_lowercase());
        if let Some(starts) = starts.as_deref_mut() {
            starts.extend(std::iter::repeat_n(ix, out.len() - before));
        }
    }
    if let Some(starts) = starts {
        starts.push(text.len());
    }
}

/// The byte where the file name starts in the text of a relative path
/// (`to_string_lossy`). The UI shows the name and the folder apart.
pub fn file_name_start(path: &Path) -> usize {
    name_start(&path.to_string_lossy())
}

// One-range lists are the expected bold ranges, not a range of numbers.
#[allow(clippy::single_range_in_vec_init)]
#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    /// The matched paths, best first.
    fn found(list: &[&str], query: &str) -> Vec<String> {
        let paths = paths(list);
        match_paths(&paths, query, MAX_RESULTS)
            .into_iter()
            .map(|m| paths[m.index].to_string_lossy().into_owned())
            .collect()
    }

    fn tiers(list: &[&str], query: &str) -> Vec<MatchTier> {
        match_paths(&paths(list), query, MAX_RESULTS)
            .into_iter()
            .map(|m| m.tier)
            .collect()
    }

    #[test]
    fn exact_name_then_prefix_then_name_then_path() {
        let list = [
            "notes/readme/index.md",
            "docs/my-readme.md",
            "docs/readme.md.bak",
            "a/b/readme.md",
        ];
        assert_eq!(
            found(&list, "readme.md"),
            [
                "a/b/readme.md",
                "docs/readme.md.bak",
                "docs/my-readme.md",
                // Path only: the name does not contain the query.
            ]
        );
        assert_eq!(
            tiers(&list, "readme"),
            [
                MatchTier::NamePrefix,
                MatchTier::NamePrefix,
                MatchTier::Name,
                MatchTier::Path
            ]
        );
        assert_eq!(
            found(&list, "readme"),
            [
                "a/b/readme.md",
                "docs/readme.md.bak",
                "docs/my-readme.md",
                "notes/readme/index.md",
            ]
        );
    }

    #[test]
    fn same_tier_shorter_path_first_then_finder_order() {
        let list = ["docs/sub/a10.md", "a10.md", "x/a2.md", "a2.md"];
        assert_eq!(
            found(&list, "a"),
            ["a2.md", "a10.md", "x/a2.md", "docs/sub/a10.md"]
        );
    }

    #[test]
    fn smart_case() {
        let list = ["README.md", "readme.txt", "docs/ReadMe.md"];
        // Lowercase: any case.
        assert_eq!(found(&list, "readme").len(), 3);
        // An uppercase letter: the case must match.
        assert_eq!(found(&list, "README"), ["README.md"]);
        assert_eq!(found(&list, "ReadMe"), ["docs/ReadMe.md"]);
        // Unicode case folding.
        assert_eq!(found(&["Ärger.md"], "ärger"), ["Ärger.md"]);
    }

    #[test]
    fn substring_not_fuzzy() {
        assert!(found(&["README.md"], "rdme").is_empty());
        assert_eq!(found(&["README.md"], "eadm"), ["README.md"]);
    }

    #[test]
    fn words_match_in_any_order() {
        let list = ["docs/TDD.md", "docs/PRD.md", "tdd/notes.md"];
        assert_eq!(found(&list, "tdd docs"), ["docs/TDD.md"]);
        assert_eq!(found(&list, "  docs   tdd "), ["docs/TDD.md"]);
        // Both words in the name: tier Name.
        assert_eq!(tiers(&["x/tdd-docs.md"], "docs tdd"), [MatchTier::Name]);
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(found(&["a.md"], "").is_empty());
        assert!(found(&["a.md"], "   ").is_empty());
    }

    #[test]
    fn limit_keeps_the_best() {
        let list: Vec<String> = (0..50).map(|i| format!("dir/f{i}.md")).collect();
        let mut list: Vec<&str> = list.iter().map(String::as_str).collect();
        list.push("f.md");
        let paths = paths(&list);
        let top = match_paths(&paths, "f", 3);
        assert_eq!(top.len(), 3);
        assert_eq!(paths[top[0].index], PathBuf::from("f.md"));
        assert!(match_paths(&paths, "f", 0).is_empty());
    }

    #[test]
    fn highlights_prefer_the_file_name() {
        let paths = paths(&["docs/docs.md", "Ärger/über.md"]);
        let m = &match_paths(&paths, "docs", MAX_RESULTS)[0];
        assert_eq!(m.highlights, [5..9]);
        // Folded text maps back to the bytes of the path text.
        let m = &match_paths(&paths, "über ärg", MAX_RESULTS)[0];
        let text = "Ärger/über.md";
        let bold: Vec<&str> = m.highlights.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(bold, ["Ärg", "über"]);
    }

    #[test]
    fn overlapping_highlights_merge() {
        let paths = paths(&["abcdef.md"]);
        let m = &match_paths(&paths, "abc bcd", MAX_RESULTS)[0];
        assert_eq!(m.highlights, [0..4]);
    }

    #[test]
    fn name_start_of_paths() {
        assert_eq!(file_name_start(Path::new("a.md")), 0);
        assert_eq!(file_name_start(Path::new("docs/a.md")), 5);
    }
}
