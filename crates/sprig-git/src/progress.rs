//! The progress lines of the remote commands (TDD §10.3, issue #147).
//!
//! With `--progress`, git writes lines such as "Receiving objects:  45%
//! (450/1000), 1.20 MiB | 1.00 MiB/s" to stderr, and writes them again
//! after a `\r` as the count goes up. Lines of the other side start with
//! "remote: ". [`ProgressReader`] cuts stderr into lines at `\r` and `\n`;
//! [`parse_line`] reads a line as a phase with its percent, or keeps it as
//! text.

use crate::GitProgress;

/// The start of a line that the other side of the connection wrote.
pub(crate) const REMOTE_PREFIX: &str = "remote: ";

/// What git writes after a line of the other side to clear the rest of the
/// terminal line ("\x1b[K" for a terminal, else spaces).
const CLEAR_TO_END: &str = "\x1b[K";

/// Between the phase and its count: "Receiving objects: 45%".
const PHASE_END: &str = ": ";

/// After the count when the phase is complete: "Counting objects: 5,
/// done." (git 2.30 to the latest git).
const DONE_SUFFIX: &str = ", done.";

/// After the count of "Resolving deltas" when git completed a thin pack
/// with objects it had: "Resolving deltas: 100% (3/3), completed with 3
/// local objects." The phase is complete then too (#155 review).
const COMPLETED_PART: &str = ", completed with ";

/// After the percent: the count, " (450/1000)".
const COUNT_START: &str = " (";

/// After the count: more facts (size, speed, "done.").
const MORE_START: char = ',';

/// The longest line that the reader keeps, in bytes; the rest of a longer
/// line is dropped. git's lines are short: this only bounds the memory
/// when a hook or helper writes much text with no line break (#155
/// review).
pub(crate) const MAX_LINE_BYTES: usize = 64 * 1024;

/// After the number of a percent.
const PERCENT: char = '%';

/// The largest percent.
const FULL: u8 = 100;

/// Read `line` (one line of stderr, with no `\r` or `\n`) as a phase with
/// its count, or as text. `None` for an empty line.
pub(crate) fn parse_line(line: &str) -> Option<GitProgress> {
    let line = line.trim_end_matches(CLEAR_TO_END).trim_end();
    if line.is_empty() {
        return None;
    }
    let (remote, rest) = match line.strip_prefix(REMOTE_PREFIX) {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    Some(phase(remote, rest).unwrap_or_else(|| GitProgress::Text(line.to_owned())))
}

/// "<phase>: <count>[, <more>][, done.]", where <count> is "45% (450/1000)"
/// or "450".
fn phase(remote: bool, line: &str) -> Option<GitProgress> {
    let (name, count) = line.split_once(PHASE_END)?;
    if name.is_empty() || name.contains(PHASE_END.trim_end()) {
        return None;
    }
    let count = count.trim_start();
    let digits = count.len() - count.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let (number, after) = count.split_at(digits);
    let (percent, after) = match after.strip_prefix(PERCENT) {
        Some(after) => {
            let percent = number.parse::<u8>().ok().filter(|p| *p <= FULL)?;
            (Some(percent), after)
        }
        None => (None, after),
    };
    // After the count: nothing, " (450/1000)", or ", ..." (size, speed,
    // "done.").
    if !(after.is_empty() || after.starts_with(COUNT_START) || after.starts_with(MORE_START)) {
        return None;
    }
    Some(GitProgress::Phase {
        name: name.to_owned(),
        remote,
        percent,
        done: after.ends_with(DONE_SUFFIX) || after.contains(COMPLETED_PART),
    })
}

/// Cuts bytes into lines at `\r` and `\n` and gives each line that is not
/// empty to a callback.
#[derive(Default)]
pub(crate) struct ProgressReader {
    /// The start of a line that has no end yet.
    partial: Vec<u8>,
}

impl ProgressReader {
    /// Read `bytes` (the next bytes of stderr); give each complete line to
    /// `line`.
    pub(crate) fn push(&mut self, bytes: &[u8], line: &mut impl FnMut(&str)) {
        for &byte in bytes {
            if byte == b'\r' || byte == b'\n' {
                self.flush(line);
            } else if self.partial.len() < MAX_LINE_BYTES {
                self.partial.push(byte);
            }
        }
    }

    /// The end of stderr: give the last line if it has no line break.
    pub(crate) fn finish(&mut self, line: &mut impl FnMut(&str)) {
        self.flush(line);
    }

    fn flush(&mut self, line: &mut impl FnMut(&str)) {
        if !self.partial.is_empty() {
            line(&String::from_utf8_lossy(&self.partial));
            self.partial.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// The gits that have saved stderr in `fixtures/git/progress/`
    /// (`scripts/git-progress-fixtures.sh`).
    const FIXTURE_GITS: &[&str] = &["2.43.0", "2.54.0-apple"];

    /// The commands of the script.
    const SCENARIOS: &[&str] = &["fetch", "pull", "push"];

    /// Text that only a progress line has: "45% (450/1000)".
    const PERCENT_COUNT: &str = "% (";

    fn fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/git/progress")
    }

    fn parse_all(bytes: &[u8]) -> Vec<GitProgress> {
        let mut parsed = Vec::new();
        let mut reader = ProgressReader::default();
        let mut add = |line: &str| parsed.extend(parse_line(line));
        reader.push(bytes, &mut add);
        reader.finish(&mut add);
        parsed
    }

    /// Each saved stderr gives phases that end at 100%, and no progress
    /// line is left as text.
    #[test]
    fn saved_stderr_of_each_git_parses() {
        for git in FIXTURE_GITS {
            for scenario in SCENARIOS {
                let path = fixture_dir().join(format!("{scenario}.{git}.txt"));
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
                let parsed = parse_all(&bytes);
                assert!(
                    parsed.iter().any(|line| matches!(
                        line,
                        GitProgress::Phase {
                            percent: Some(FULL),
                            done: true,
                            ..
                        }
                    )),
                    "{}: {parsed:?}",
                    path.display()
                );
                for line in &parsed {
                    if let GitProgress::Text(text) = line {
                        assert!(!text.contains(PERCENT_COUNT), "{}: {text}", path.display());
                    }
                }
            }
        }
    }

    /// No saved stderr is left over from a git that the list does not
    /// have.
    #[test]
    fn every_saved_stderr_is_checked() {
        for entry in std::fs::read_dir(fixture_dir()).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let (scenario, git) = name.strip_suffix(".txt").unwrap().split_once('.').unwrap();
            assert!(SCENARIOS.contains(&scenario), "{name}");
            assert!(FIXTURE_GITS.contains(&git), "{name}");
        }
    }

    fn phase(name: &str, remote: bool, percent: Option<u8>, done: bool) -> Option<GitProgress> {
        Some(GitProgress::Phase {
            name: name.into(),
            remote,
            percent,
            done,
        })
    }

    fn text(line: &str) -> Option<GitProgress> {
        Some(GitProgress::Text(line.into()))
    }

    #[test]
    fn phases_with_a_percent() {
        assert_eq!(
            parse_line("Receiving objects:  45% (450/1000), 1.20 MiB | 1.00 MiB/s"),
            phase("Receiving objects", false, Some(45), false)
        );
        assert_eq!(
            parse_line("Resolving deltas: 100% (2/2), done."),
            phase("Resolving deltas", false, Some(100), true)
        );
        assert_eq!(
            parse_line("remote: Compressing objects:   0% (0/2)\x1b[K"),
            phase("Compressing objects", true, Some(0), false)
        );
        assert_eq!(
            parse_line("remote: Counting objects: 100% (3/3), done.        "),
            phase("Counting objects", true, Some(100), true)
        );
        assert_eq!(
            parse_line("Resolving deltas: 100% (3/3), completed with 3 local objects."),
            phase("Resolving deltas", false, Some(100), true)
        );
    }

    #[test]
    fn phases_with_a_count_only() {
        assert_eq!(
            parse_line("Enumerating objects: 5, done."),
            phase("Enumerating objects", false, None, true)
        );
        assert_eq!(
            parse_line("remote: Enumerating objects: 1234"),
            phase("Enumerating objects", true, None, false)
        );
    }

    #[test]
    fn other_lines_are_text() {
        for line in [
            "From /tmp/origin",
            " * [new branch]      main       -> origin/main",
            "fatal: unable to access 'https://x/': Could not resolve host: x",
            "error: failed to push some refs to '/tmp/origin'",
            "hint: Updates were rejected because the tip of your current branch is behind",
            "Total 3 (delta 0), reused 0 (delta 0), pack-reused 0",
            "remote: Create a pull request for 'x' on GitHub by visiting:",
            "Delta compression using up to 8 threads",
            "x: 101% (1/1)",
            "x: 5 objects",
        ] {
            assert_eq!(parse_line(line), text(line), "{line:?}");
        }
        assert_eq!(parse_line("  \x1b[K"), None);
    }

    #[test]
    fn the_reader_cuts_at_carriage_returns_and_line_breaks() {
        let mut lines = Vec::new();
        let mut reader = ProgressReader::default();
        let mut add = |line: &str| lines.push(line.to_owned());
        reader.push(b"Receiving objects:  50% (1/2)\rReceiving", &mut add);
        reader.push(b" objects: 100% (2/2), done.\r\n\nFrom /x\nend", &mut add);
        reader.finish(&mut add);
        // A line with no end is cut at the limit.
        reader.push(&vec![b'x'; MAX_LINE_BYTES + 1], &mut add);
        reader.push(b"\n", &mut add);
        assert_eq!(lines.pop().map(|line| line.len()), Some(MAX_LINE_BYTES));
        assert_eq!(
            lines,
            [
                "Receiving objects:  50% (1/2)",
                "Receiving objects: 100% (2/2), done.",
                "From /x",
                "end",
            ]
        );
    }
}
