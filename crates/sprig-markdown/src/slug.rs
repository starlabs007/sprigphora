//! Heading anchors with the GitHub slug rules (M-6).
//!
//! Same rules as `github-slugger` (what github.com uses for heading ids):
//!
//! 1. Lowercase.
//! 2. Remove every char that is not a letter, a number, a combining mark,
//!    `_`, `-` or a space.
//! 3. Change each space to `-` (no merge of runs, no trim).
//! 4. Duplicates: the first `a` is `a`, the next `a-1`, then `a-2`. If a
//!    slug is already used (also by a heading written as `a-1`), the count
//!    goes up until the slug is free.

use std::collections::HashMap;

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory as _};

/// Separator between a slug and its duplicate count, and the replacement
/// for a space.
const SEP: char = '-';

/// Slug of one heading text, without the duplicate count.
pub fn slugify(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some(SEP),
            '_' | '-' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            c if c.general_category_group() == GeneralCategoryGroup::Mark => Some(c),
            _ => None,
        })
        .collect()
}

/// Gives unique slugs for the headings of one document, in order.
#[derive(Debug, Default)]
pub struct Slugger {
    /// Slugs used so far, with the last duplicate count of each base slug.
    seen: HashMap<String, u32>,
}

impl Slugger {
    /// A slugger with no slugs used.
    pub fn new() -> Self {
        Self::default()
    }

    /// The unique slug for the next heading with text `text`.
    pub fn slug(&mut self, text: &str) -> String {
        let base = slugify(text);
        let mut slug = base.clone();
        while self.seen.contains_key(&slug) {
            let n = self.seen.get_mut(&base).expect("base slug is in the map");
            *n += 1;
            slug = format!("{base}{SEP}{n}");
        }
        self.seen.insert(slug.clone(), 0);
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  two  spaces "), "--two--spaces-");
        assert_eq!(slugify("snake_case & kebab-case"), "snake_case--kebab-case");
        assert_eq!(slugify("`code` and *emph*"), "code-and-emph");
        assert_eq!(slugify("Ünïcödé Straße 日本語"), "ünïcödé-straße-日本語");
        assert_eq!(slugify("e\u{301}t\u{e9}"), "e\u{301}t\u{e9}");
        assert_eq!(slugify("emoji 🎉 here"), "emoji--here");
        assert_eq!(slugify("1.2.3"), "123");
        assert_eq!(slugify(""), "");
    }

    #[test]
    fn duplicates() {
        let mut s = Slugger::new();
        assert_eq!(s.slug("a"), "a");
        assert_eq!(s.slug("A"), "a-1");
        assert_eq!(s.slug("a"), "a-2");
        assert_eq!(s.slug("b"), "b");
    }

    #[test]
    fn duplicates_with_written_count() {
        let mut s = Slugger::new();
        assert_eq!(s.slug("a"), "a");
        assert_eq!(s.slug("a-1"), "a-1");
        assert_eq!(s.slug("a"), "a-2");
        assert_eq!(s.slug("a-1"), "a-1-1");
    }
}
