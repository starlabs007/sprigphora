//! The branch list (G-16): `git for-each-ref` and its parser.

use crate::{Branch, BranchKind, GitError, command::FOR_EACH_REF};

/// The prefix of local branch refs.
const LOCAL_PREFIX: &str = "refs/heads/";
/// The prefix of remote-tracking branch refs.
const REMOTE_PREFIX: &str = "refs/remotes/";
/// The `%(HEAD)` field of the current branch.
const CURRENT_MARK: &str = "*";
/// Fields in each line: ref, commit, upstream, committer date, current
/// mark, symbolic ref target. `%00` is NUL; ref names cannot hold NUL or a
/// line break (`git check-ref-format`), so each ref is one line.
const FIELDS: usize = 6;

/// The branch list command: newest commit first.
pub(crate) const BRANCHES: &[&str] = &[
    FOR_EACH_REF,
    "--sort=-committerdate",
    "--format=%(refname)%00%(objectname)%00%(upstream:short)%00%(committerdate:unix)%00%(HEAD)%00%(symref)",
    "refs/heads",
    "refs/remotes",
];

/// The branches in the output of [`BRANCHES`]: local ones, then
/// remote-tracking ones, each in git's order. Symbolic refs
/// (`origin/HEAD`) are left out.
pub(crate) fn parse_branches(stdout: &[u8]) -> Result<Vec<Branch>, GitError> {
    let mut branches = Vec::new();
    for line in stdout.split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(line);
        let fields: Vec<&str> = line.split('\0').collect();
        let [refname, oid, upstream, date, head, symref] = fields[..] else {
            return Err(GitError::Parse {
                command: FOR_EACH_REF,
                reason: format!("expected {FIELDS} fields: {line:?}"),
            });
        };
        if !symref.is_empty() {
            continue;
        }
        let (kind, name) = if let Some(name) = refname.strip_prefix(LOCAL_PREFIX) {
            (BranchKind::Local, name)
        } else if let Some(name) = refname.strip_prefix(REMOTE_PREFIX) {
            (BranchKind::Remote, name)
        } else {
            return Err(GitError::Parse {
                command: FOR_EACH_REF,
                reason: format!("not a branch: {refname:?}"),
            });
        };
        branches.push(Branch {
            name: name.to_owned(),
            kind,
            oid: oid.to_owned(),
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            // A branch that points to a tag or a tree has no committer date.
            date: date.parse().unwrap_or_default(),
            current: head == CURRENT_MARK,
        });
    }
    // Stable: each kind keeps git's order.
    branches.sort_by_key(|branch| branch.kind == BranchKind::Remote);
    Ok(branches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locals_first_then_remotes_with_no_symbolic_refs() {
        let stdout = b"refs/remotes/origin/main\0bbb\0\x001700000002\0 \0\n\
refs/heads/feature/x\0aaa\0\x001700000001\0 \0\n\
refs/remotes/origin/HEAD\0bbb\0\x001700000002\0 \0refs/remotes/origin/main\n\
refs/heads/main\0ccc\0origin/main\x001700000000\0*\0\n";
        let branches = parse_branches(stdout).unwrap();
        let summary: Vec<_> = branches
            .iter()
            .map(|branch| {
                (
                    branch.name.as_str(),
                    branch.kind,
                    branch.upstream.as_deref(),
                    branch.date,
                    branch.current,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("feature/x", BranchKind::Local, None, 1_700_000_001, false),
                (
                    "main",
                    BranchKind::Local,
                    Some("origin/main"),
                    1_700_000_000,
                    true
                ),
                (
                    "origin/main",
                    BranchKind::Remote,
                    None,
                    1_700_000_002,
                    false
                ),
            ]
        );
    }

    #[test]
    fn a_line_with_missing_fields_is_an_error() {
        assert!(matches!(
            parse_branches(b"refs/heads/main\0aaa\n"),
            Err(GitError::Parse { .. })
        ));
        assert_eq!(parse_branches(b"").unwrap(), []);
    }
}
