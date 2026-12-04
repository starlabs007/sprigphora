//! Byte offset ↔ line number.

/// Start offset of each line, so byte offsets map to lines and back.
///
/// Lines end at `\n`. Line numbers start at 0. Text is `\n` only after load
/// (C-7); a `\r` before the `\n` stays part of its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// Byte offset of the first byte of each line. Always starts with 0.
    starts: Vec<usize>,
    /// Length of the text in bytes.
    len: usize,
}

impl LineIndex {
    /// Index the lines of `text`.
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            text.bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
        Self {
            starts,
            len: text.len(),
        }
    }

    /// Number of lines. Text that ends with `\n` has an empty last line.
    pub fn line_count(&self) -> u32 {
        to_u32(self.starts.len())
    }

    /// The line that holds byte `offset`. An offset past the end gives the
    /// last line.
    pub fn line_of(&self, offset: usize) -> u32 {
        let offset = offset.min(self.len);
        // `starts[0] == 0`, so the partition point is at least 1.
        to_u32(self.starts.partition_point(|&s| s <= offset) - 1)
    }

    /// Byte offset of the start of `line`, or `None` past the last line.
    pub fn line_start(&self, line: u32) -> Option<usize> {
        self.starts.get(line as usize).copied()
    }

    /// The lines that a byte range covers, as `first..last + 1`. An empty
    /// range covers the line it is on.
    pub fn lines_of(&self, range: &std::ops::Range<usize>) -> std::ops::Range<u32> {
        let first = self.line_of(range.start);
        let last = if range.end > range.start {
            self.line_of(range.end - 1)
        } else {
            first
        };
        first..last + 1
    }
}

/// Line numbers are `u32` (TDD §6.2). A 4 G-line file is far above P-3.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let ix = LineIndex::new("ab\ncd\n");
        assert_eq!(ix.line_count(), 3);
        assert_eq!(ix.line_of(0), 0);
        assert_eq!(ix.line_of(2), 0);
        assert_eq!(ix.line_of(3), 1);
        assert_eq!(ix.line_of(6), 2);
        assert_eq!(ix.line_of(99), 2);
        assert_eq!(ix.line_start(1), Some(3));
        assert_eq!(ix.line_start(3), None);
        assert_eq!(ix.lines_of(&(0..3)), 0..1);
        assert_eq!(ix.lines_of(&(0..4)), 0..2);
        assert_eq!(ix.lines_of(&(3..3)), 1..2);
    }

    #[test]
    fn empty() {
        let ix = LineIndex::new("");
        assert_eq!(ix.line_count(), 1);
        assert_eq!(ix.line_of(0), 0);
    }
}
