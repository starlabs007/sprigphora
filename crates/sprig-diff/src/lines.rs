//! Line access for a text, with the same line split as the line diff.

use std::ops::Range;

/// The lines of a text. A line ends after each `"\n"`; a last part with no
/// `"\n"` is a line too. So `""` has no lines, `"a\n"` has one line and
/// `"a\nb"` has two. [`crate::LineDiff`] counts lines in the same way.
#[derive(Clone, Debug)]
pub struct Lines<'a> {
    text: &'a str,
    /// Byte offset where each line starts, plus `text.len()` at the end. So
    /// line `i` is `starts[i]..starts[i + 1]`.
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    /// Finds the lines of `text`.
    pub fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter(|&(_, byte)| byte == b'\n')
                .map(|(ix, _)| ix + 1),
        );
        if starts.last() != Some(&text.len()) {
            starts.push(text.len());
        }
        Self { text, starts }
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    /// True when the text is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Line `line` with its line ending (`"\n"` or `"\r\n"`, none on a last
    /// line with no final newline). Panics if `line >= self.len()`.
    pub fn with_ending(&self, line: usize) -> &'a str {
        &self.text[self.starts[line]..self.starts[line + 1]]
    }

    /// Line `line` with no line ending. Panics if `line >= self.len()`.
    pub fn get(&self, line: usize) -> &'a str {
        let text = self.with_ending(line);
        let text = text.strip_suffix('\n').unwrap_or(text);
        text.strip_suffix('\r').unwrap_or(text)
    }

    /// The byte range of the text that `lines` covers, line endings
    /// included. Line numbers past the end mean the end of the text, so an
    /// empty range at `self.len()` is the empty range at `text.len()` (a
    /// [`crate::MarkKind::Deleted`] mark below the last line).
    pub fn byte_range(&self, lines: Range<usize>) -> Range<usize> {
        let at = |line: usize| self.starts[line.min(self.len())];
        at(lines.start)..at(lines.end)
    }
}
