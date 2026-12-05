//! Sort order of the file tree: folders first, then names in Finder order
//! (W-4, issue #24).

use std::{cmp::Ordering, ffi::OsStr, iter::Peekable, str::Chars};

use crate::tree::NodeKind;

/// Compare two names in Finder order: letters without case, and runs of
/// digits as numbers ("a2" before "a10"). Two names that are equal in this
/// order (for example "a" and "A", or "1" and "01") compare as equal; use
/// [`compare_entries`] for a total order.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut a = a.chars().peekable();
    let mut b = b.chars().peekable();
    loop {
        let ord = match (a.peek(), b.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                cmp_numbers(&take_digits(&mut a), &take_digits(&mut b))
            }
            (Some(_), Some(_)) => {
                let (x, y) = (a.next().unwrap_or_default(), b.next().unwrap_or_default());
                x.to_lowercase().cmp(y.to_lowercase())
            }
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
}

/// Order of two tree entries: folders first, then [`natural_cmp`] of the
/// names. Names that are equal in Finder order compare by their bytes, so
/// that the order is total and the same on each load.
pub fn compare_entries(a: (NodeKind, &OsStr), b: (NodeKind, &OsStr)) -> Ordering {
    let folder_first = |kind: NodeKind| kind != NodeKind::Folder;
    folder_first(a.0)
        .cmp(&folder_first(b.0))
        .then_with(|| natural_cmp(&a.1.to_string_lossy(), &b.1.to_string_lossy()))
        .then_with(|| a.1.as_encoded_bytes().cmp(b.1.as_encoded_bytes()))
}

fn take_digits(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        digits.push(c);
    }
    digits
}

/// Compare two runs of ASCII digits by value, with no limit on the length.
fn cmp_numbers(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        names.sort_by(|a, b| {
            compare_entries(
                (NodeKind::File, OsStr::new(a)),
                (NodeKind::File, OsStr::new(b)),
            )
        });
        names
    }

    #[test]
    fn numbers_sort_by_value() {
        assert_eq!(
            sorted(&["a10.md", "a2.md", "a1.md", "a02.md"]),
            ["a1.md", "a02.md", "a2.md", "a10.md"]
        );
    }

    #[test]
    fn case_is_ignored() {
        assert_eq!(
            sorted(&["b.md", "README.md", "a.md", "Notes.md"]),
            ["a.md", "b.md", "Notes.md", "README.md"]
        );
        // A tie in Finder order falls back to bytes: stable on each load.
        assert_eq!(sorted(&["a", "A"]), ["A", "a"]);
    }

    #[test]
    fn long_numbers_do_not_overflow() {
        let big = "x123456789012345678901234567890";
        assert_eq!(sorted(&[big, "x9"]), ["x9", big]);
    }

    #[test]
    fn folders_come_first() {
        let file = (NodeKind::File, OsStr::new("a"));
        let folder = (NodeKind::Folder, OsStr::new("z"));
        assert_eq!(compare_entries(folder, file), Ordering::Less);
    }
}
