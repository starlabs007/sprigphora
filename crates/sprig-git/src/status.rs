//! The parser of `git status --porcelain=v2 --branch -z` (TDD §10.3).
//!
//! The format: <https://git-scm.com/docs/git-status#_porcelain_format_version_2>.
//! With `-z` each record ends with a NUL, paths are raw bytes, and the
//! old path of a rename is the record after it.

use std::{
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use crate::{
    AheadBehind, BranchStatus, Change, Conflict, EntryKind, GitError, Head, RepoOperation,
    RepoStatus, StatusEntry, SubmoduleState, Upstream, command::STATUS,
};

/// In the git folder during a merge: the commit that is merged.
const MERGE_HEAD: &str = "MERGE_HEAD";
/// In the git folder during a rebase (the merge backend, git's default).
const REBASE_MERGE_DIR: &str = "rebase-merge";
/// In the git folder during a rebase with the apply backend, and during
/// `git am`.
const REBASE_APPLY_DIR: &str = "rebase-apply";
/// In [`REBASE_APPLY_DIR`] during `git am`, not a rebase: `git rebase
/// --abort` cannot stop it, so the panel shows no bar for it.
const AM_MARKER: &str = "applying";

/// The subcommand name in errors.
const COMMAND: &str = STATUS;

/// Fields of a `1` record: type, XY, sub, 3 modes, 2 hashes, path.
const ORDINARY_FIELDS: usize = 9;
/// Fields of a `2` record: as `1`, plus the score before the path.
const RENAMED_FIELDS: usize = 10;
/// Fields of a `u` record: type, XY, sub, 4 modes, 3 hashes, path.
const UNMERGED_FIELDS: usize = 11;
/// Fields of a `?` or `!` record: type, path.
const PATH_ONLY_FIELDS: usize = 2;

/// `branch.oid` value before the first commit.
const INITIAL_OID: &str = "(initial)";
/// `branch.head` value when `HEAD` is not a branch.
const DETACHED_HEAD: &str = "(detached)";
/// The `sub` field of an entry that is not a submodule.
const NOT_SUBMODULE: &[u8] = b"N...";
/// The `X` letter of the score field of a rename, and of a copy.
const RENAME_LETTER: u8 = b'R';
const COPY_LETTER: u8 = b'C';

/// The merge or rebase in progress in the git folder `git_dir`, as git
/// itself finds it (`wt-status.c`). A rebase that stopped at a merge
/// conflict is a rebase.
pub(crate) fn operation(git_dir: &Path) -> Option<RepoOperation> {
    let apply = git_dir.join(REBASE_APPLY_DIR);
    if git_dir.join(REBASE_MERGE_DIR).is_dir()
        || (apply.is_dir() && !apply.join(AM_MARKER).exists())
    {
        Some(RepoOperation::Rebase)
    } else if git_dir.join(MERGE_HEAD).is_file() {
        Some(RepoOperation::Merge)
    } else {
        None
    }
}

/// Parse the stdout of `git status --porcelain=v2 --branch -z`. Header
/// lines that this parser does not know (for example `# stash`) are
/// skipped, so newer git versions can add them.
pub fn parse_status(output: &[u8]) -> Result<RepoStatus, GitError> {
    let mut status = RepoStatus::default();
    let mut records = output.split(|&byte| byte == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            // The NUL after the last record.
            continue;
        }
        match record[0] {
            b'#' => parse_header(record, &mut status.branch)?,
            b'1' => {
                let fields = fields::<ORDINARY_FIELDS>(record)?;
                let (index, worktree) = changes(fields[1])?;
                status.entries.push(StatusEntry {
                    path: path(fields[8]),
                    kind: EntryKind::Ordinary {
                        index,
                        worktree,
                        submodule: submodule(fields[2])?,
                    },
                });
            }
            b'2' => {
                let fields = fields::<RENAMED_FIELDS>(record)?;
                let (index, worktree) = changes(fields[1])?;
                let score = score(fields[8], index, worktree)?;
                let from = records
                    .next()
                    .filter(|from| !from.is_empty())
                    .ok_or_else(|| error(record, "no old path after a rename"))?;
                status.entries.push(StatusEntry {
                    path: path(fields[9]),
                    kind: EntryKind::Renamed {
                        index,
                        worktree,
                        from: path(from),
                        score,
                        submodule: submodule(fields[2])?,
                    },
                });
            }
            b'u' => {
                let fields = fields::<UNMERGED_FIELDS>(record)?;
                status.entries.push(StatusEntry {
                    path: path(fields[10]),
                    kind: EntryKind::Unmerged {
                        conflict: conflict(fields[1])?,
                        submodule: submodule(fields[2])?,
                    },
                });
            }
            b'?' | b'!' => {
                let fields = fields::<PATH_ONLY_FIELDS>(record)?;
                status.entries.push(StatusEntry {
                    path: path(fields[1]),
                    kind: if record[0] == b'?' {
                        EntryKind::Untracked
                    } else {
                        EntryKind::Ignored
                    },
                });
            }
            _ => return Err(error(record, "unknown record type")),
        }
    }
    Ok(status)
}

/// A `# branch.<key> <value>` line.
fn parse_header(record: &[u8], branch: &mut BranchStatus) -> Result<(), GitError> {
    let text = std::str::from_utf8(record).map_err(|_| error(record, "header is not UTF-8"))?;
    let Some(rest) = text.strip_prefix("# ") else {
        return Err(error(record, "header without a space"));
    };
    let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
    match key {
        "branch.oid" => {
            branch.oid = (value != INITIAL_OID).then(|| value.to_owned());
        }
        "branch.head" => {
            branch.head = if value == DETACHED_HEAD {
                Head::Detached
            } else {
                Head::Branch(value.to_owned())
            };
        }
        "branch.upstream" => {
            branch.upstream = Some(Upstream {
                name: value.to_owned(),
                ahead_behind: None,
            });
        }
        "branch.ab" => {
            let ahead_behind = value
                .split_once(' ')
                .and_then(|(ahead, behind)| {
                    Some(AheadBehind {
                        ahead: ahead.strip_prefix('+')?.parse().ok()?,
                        behind: behind.strip_prefix('-')?.parse().ok()?,
                    })
                })
                .ok_or_else(|| error(record, "bad ahead/behind counts"))?;
            if let Some(upstream) = &mut branch.upstream {
                upstream.ahead_behind = Some(ahead_behind);
            }
        }
        _ => {}
    }
    Ok(())
}

/// The `N` fields of `record`; the last one is the rest (a path may have
/// spaces).
fn fields<const N: usize>(record: &[u8]) -> Result<[&[u8]; N], GitError> {
    let mut fields = [&record[..0]; N];
    let mut count = 0;
    for (slot, field) in fields
        .iter_mut()
        .zip(record.splitn(N, |&byte| byte == b' '))
    {
        *slot = field;
        count += 1;
    }
    if count < N || fields[N - 1].is_empty() {
        return Err(error(record, "too few fields"));
    }
    Ok(fields)
}

/// The `XY` field of a `1` or `2` record.
fn changes(xy: &[u8]) -> Result<(Change, Change), GitError> {
    match xy {
        [x, y] => Ok((change(*x, xy)?, change(*y, xy)?)),
        _ => Err(error(xy, "XY is not two letters")),
    }
}

fn change(letter: u8, xy: &[u8]) -> Result<Change, GitError> {
    Ok(match letter {
        b'.' => Change::Unmodified,
        b'M' => Change::Modified,
        b'T' => Change::TypeChanged,
        b'A' => Change::Added,
        b'D' => Change::Deleted,
        b'R' => Change::Renamed,
        b'C' => Change::Copied,
        _ => return Err(error(xy, "unknown change letter")),
    })
}

/// The `XY` field of a `u` record.
fn conflict(xy: &[u8]) -> Result<Conflict, GitError> {
    Ok(match xy {
        b"DD" => Conflict::BothDeleted,
        b"AU" => Conflict::AddedByUs,
        b"UD" => Conflict::DeletedByThem,
        b"UA" => Conflict::AddedByThem,
        b"DU" => Conflict::DeletedByUs,
        b"AA" => Conflict::BothAdded,
        b"UU" => Conflict::BothModified,
        _ => return Err(error(xy, "unknown conflict")),
    })
}

/// The `sub` field: `N...`, or `S<c><m><u>` with a letter or `.` each.
fn submodule(field: &[u8]) -> Result<Option<SubmoduleState>, GitError> {
    match field {
        NOT_SUBMODULE => Ok(None),
        [b'S', c, m, u] => Ok(Some(SubmoduleState {
            commit_changed: flag(*c, b'C', field)?,
            tracked_changes: flag(*m, b'M', field)?,
            untracked_changes: flag(*u, b'U', field)?,
        })),
        _ => Err(error(field, "bad submodule field")),
    }
}

fn flag(letter: u8, set: u8, field: &[u8]) -> Result<bool, GitError> {
    match letter {
        b'.' => Ok(false),
        _ if letter == set => Ok(true),
        _ => Err(error(field, "bad submodule flag")),
    }
}

/// The `X<score>` field of a `2` record. Its letter must agree with the
/// side that has the rename: the index (a staged rename), else the work
/// tree (`.R`: a rename of a file added with `git add -N`, git 2.18+).
fn score(field: &[u8], index: Change, worktree: Change) -> Result<u8, GitError> {
    let (letter, number) = field
        .split_first()
        .ok_or_else(|| error(field, "empty score"))?;
    let side = match index {
        Change::Renamed | Change::Copied => index,
        _ => worktree,
    };
    let expected = match side {
        Change::Renamed => RENAME_LETTER,
        Change::Copied => COPY_LETTER,
        _ => return Err(error(field, "a rename record with no rename or copy")),
    };
    if *letter != expected {
        return Err(error(field, "score letter does not match the change"));
    }
    std::str::from_utf8(number)
        .ok()
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| error(field, "bad score"))
}

/// A path from raw bytes (no quotes with `-z`).
fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

fn error(record: &[u8], reason: &str) -> GitError {
    GitError::Parse {
        command: COMMAND,
        reason: format!("{reason}: {:?}", String::from_utf8_lossy(record)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_operation_comes_from_the_files_of_the_git_folder() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path();
        assert_eq!(operation(git_dir), None);
        std::fs::write(git_dir.join(MERGE_HEAD), "0123\n").unwrap();
        assert_eq!(operation(git_dir), Some(RepoOperation::Merge));
        std::fs::create_dir(git_dir.join(REBASE_MERGE_DIR)).unwrap();
        assert_eq!(operation(git_dir), Some(RepoOperation::Rebase));
        std::fs::remove_dir(git_dir.join(REBASE_MERGE_DIR)).unwrap();
        std::fs::remove_file(git_dir.join(MERGE_HEAD)).unwrap();
        let apply = git_dir.join(REBASE_APPLY_DIR);
        std::fs::create_dir(&apply).unwrap();
        assert_eq!(operation(git_dir), Some(RepoOperation::Rebase));
        // `git am`: no rebase to abort.
        std::fs::write(apply.join(AM_MARKER), "").unwrap();
        assert_eq!(operation(git_dir), None);
    }

    /// Hash and modes that the parser skips.
    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn ordinary(xy: &str, path: &str) -> String {
        format!("1 {xy} N... 100644 100644 100644 {HASH} {HASH} {path}\0")
    }

    #[test]
    fn branch_with_upstream() {
        let out = format!(
            "# branch.oid {HASH}\0# branch.head main\0# branch.upstream origin/main\0\
             # branch.ab +2 -3\0"
        );
        let status = parse_status(out.as_bytes()).unwrap();
        assert_eq!(
            status.branch,
            BranchStatus {
                oid: Some(HASH.into()),
                head: Head::Branch("main".into()),
                upstream: Some(Upstream {
                    name: "origin/main".into(),
                    ahead_behind: Some(AheadBehind {
                        ahead: 2,
                        behind: 3
                    }),
                }),
            }
        );
        assert!(status.entries.is_empty());
    }

    #[test]
    fn initial_detached_and_gone_upstream() {
        let status = parse_status(b"# branch.oid (initial)\0# branch.head main\0").unwrap();
        assert_eq!(status.branch.oid, None);
        assert_eq!(status.branch.head, Head::Branch("main".into()));

        let out = format!("# branch.oid {HASH}\0# branch.head (detached)\0");
        assert_eq!(
            parse_status(out.as_bytes()).unwrap().branch.head,
            Head::Detached
        );

        // An upstream that was deleted: no `branch.ab` line.
        let out = format!("# branch.oid {HASH}\0# branch.head dev\0# branch.upstream origin/dev\0");
        let upstream = parse_status(out.as_bytes()).unwrap().branch.upstream;
        assert_eq!(
            upstream,
            Some(Upstream {
                name: "origin/dev".into(),
                ahead_behind: None
            })
        );
    }

    #[test]
    fn unknown_headers_are_skipped() {
        let out = format!("# branch.oid {HASH}\0# stash 3\0# branch.future x y\0");
        assert!(parse_status(out.as_bytes()).is_ok());
    }

    #[test]
    fn ordinary_entries_with_spaces_and_unicode() {
        let out = [
            ordinary("M.", "staged.md"),
            ordinary(".M", "docs/with space.md"),
            ordinary("AM", "ünï/cødé 文件.md"),
            ordinary(".D", "gone.md"),
            ordinary(".T", "link.md"),
        ]
        .concat();
        let status = parse_status(out.as_bytes()).unwrap();
        let got: Vec<_> = status
            .entries
            .iter()
            .map(|entry| match &entry.kind {
                EntryKind::Ordinary {
                    index,
                    worktree,
                    submodule: None,
                } => (entry.path.to_str().unwrap(), *index, *worktree),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            got,
            [
                ("staged.md", Change::Modified, Change::Unmodified),
                ("docs/with space.md", Change::Unmodified, Change::Modified),
                ("ünï/cødé 文件.md", Change::Added, Change::Modified),
                ("gone.md", Change::Unmodified, Change::Deleted),
                ("link.md", Change::Unmodified, Change::TypeChanged),
            ]
        );
    }

    #[test]
    fn rename_takes_the_next_record_as_old_path() {
        let out = format!(
            "2 R. N... 100644 100644 100644 {HASH} {HASH} R87 new name.md\0old name.md\0? after.md\0"
        );
        let status = parse_status(out.as_bytes()).unwrap();
        assert_eq!(
            status.entries,
            [
                StatusEntry {
                    path: "new name.md".into(),
                    kind: EntryKind::Renamed {
                        index: Change::Renamed,
                        worktree: Change::Unmodified,
                        from: "old name.md".into(),
                        score: 87,
                        submodule: None,
                    },
                },
                StatusEntry {
                    path: "after.md".into(),
                    kind: EntryKind::Untracked,
                },
            ]
        );
    }

    /// A rename in the work tree: `mv old.md new.md && git add -N new.md`.
    #[test]
    fn work_tree_rename() {
        let out = format!("2 .R N... 100644 100644 100644 {HASH} {HASH} R100 new.md\0old.md\0");
        let status = parse_status(out.as_bytes()).unwrap();
        assert_eq!(
            status.entries[0].kind,
            EntryKind::Renamed {
                index: Change::Unmodified,
                worktree: Change::Renamed,
                from: "old.md".into(),
                score: 100,
                submodule: None,
            }
        );
    }

    #[test]
    fn unmerged_untracked_ignored_and_submodule() {
        let out = format!(
            "u UU N... 100644 100644 100644 100644 {HASH} {HASH} {HASH} both.md\0\
             u DU N... 100644 000000 100644 100644 {HASH} {HASH} {HASH} us.md\0\
             1 .M SC.U 160000 160000 160000 {HASH} {HASH} vendor/lib\0\
             ? new.md\0! build/out.bin\0"
        );
        let status = parse_status(out.as_bytes()).unwrap();
        let kinds: Vec<_> = status.entries.iter().map(|e| e.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                EntryKind::Unmerged {
                    conflict: Conflict::BothModified,
                    submodule: None
                },
                EntryKind::Unmerged {
                    conflict: Conflict::DeletedByUs,
                    submodule: None
                },
                EntryKind::Ordinary {
                    index: Change::Unmodified,
                    worktree: Change::Modified,
                    submodule: Some(SubmoduleState {
                        commit_changed: true,
                        tracked_changes: false,
                        untracked_changes: true,
                    }),
                },
                EntryKind::Untracked,
                EntryKind::Ignored,
            ]
        );
    }

    #[test]
    fn path_bytes_that_are_not_utf8_are_kept() {
        let mut out = b"? caf".to_vec();
        out.extend_from_slice(&[0xe9, b'.', b'm', b'd', 0]);
        let status = parse_status(&out).unwrap();
        assert_eq!(
            status.entries[0].path.as_os_str().as_encoded_bytes(),
            b"caf\xe9.md"
        );
    }

    #[test]
    fn bad_records_are_errors() {
        let cases: Vec<String> = vec![
            "x what\0".into(),
            "1 M. N... 100644\0".into(),
            "1 MX N... 100644 100644 100644 h h p\0".into(),
            "1 M. Sxyz 100644 100644 100644 h h p\0".into(),
            "2 R. N... 100644 100644 100644 h h R50 new.md\0".into(),
            "2 M. N... 100644 100644 100644 h h R50 new.md\0old.md\0".into(),
            "2 R. N... 100644 100644 100644 h h C50 new.md\0old.md\0".into(),
            "2 .R N... 100644 100644 100644 h h C50 new.md\0old.md\0".into(),
            "u ZZ N... 1 1 1 1 h h h p\0".into(),
            "# branch.ab 1 2\0".into(),
            "?\0".into(),
            "? \0".into(),
        ];
        for case in cases {
            assert!(
                matches!(parse_status(case.as_bytes()), Err(GitError::Parse { .. })),
                "{case:?}"
            );
        }
    }
}
