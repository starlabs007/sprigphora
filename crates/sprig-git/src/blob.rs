//! Blobs from one long-lived `git cat-file --batch` per repository (TDD
//! §10.3): much faster than one process per blob.
//!
//! `cat-file` reads the index once, at the first `:0:<path>`, and keeps it.
//! `HEAD` is read again for each name. So the process remembers the index
//! file as it was at start ([`IndexStamp`]), and the backend starts a new
//! process before an index read when the index changed.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

use crate::{
    BlobRev, GitError,
    command::{CAT_FILE, read_command},
};

/// The object name prefix of a file in `HEAD`.
const HEAD_PREFIX: &[u8] = b"HEAD:";
/// The object name prefix of a file in the index, stage 0. `:0:` and not
/// `:`, so a path like `1:x` is not read as a stage number.
const INDEX_PREFIX: &[u8] = b":0:";
/// The last word of the answer for a name with no object.
const MISSING: &[u8] = b" missing";
/// The last word of the answer for a short id that names many objects.
const AMBIGUOUS: &[u8] = b" ambiguous";
/// The object type of a file.
const BLOB_TYPE: &[u8] = b"blob";

/// The object name for `path` in `rev`: `HEAD:<path>` or `:0:<path>`.
pub(crate) fn object_name(rev: BlobRev, path: &Path) -> Result<Vec<u8>, GitError> {
    let reject = |reason| GitError::Path {
        path: path.to_path_buf(),
        reason,
    };
    if !path
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        || path.as_os_str().is_empty()
    {
        return Err(reject("not a plain path relative to the repository root"));
    }
    let bytes = path.as_os_str().as_bytes();
    if bytes.contains(&b'\n') {
        // `cat-file --batch` reads one name per line.
        return Err(reject("a line break in the path"));
    }
    let prefix = match rev {
        BlobRev::Head => HEAD_PREFIX,
        BlobRev::Index => INDEX_PREFIX,
    };
    Ok([prefix, bytes].concat())
}

/// Which index file is on disk. git writes a new index as `index.lock` and
/// renames it, so each write gives a new inode; the time and size also
/// catch a tool that writes the file in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IndexStamp {
    inode: u64,
    modified_secs: i64,
    modified_nanos: i64,
    len: u64,
}

impl IndexStamp {
    /// The stamp of `index_file`. `None` if there is no index (a new
    /// repository before the first `git add`).
    pub(crate) fn of(index_file: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(index_file).ok()?;
        Some(Self {
            inode: metadata.ino(),
            modified_secs: metadata.mtime(),
            modified_nanos: metadata.mtime_nsec(),
            len: metadata.len(),
        })
    }
}

/// A running `git cat-file --batch`. Dropping it stops the process.
pub(crate) struct CatFile {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    /// The index file before the process started. The process reads the
    /// index later, so it has this version or a newer one.
    index: Option<IndexStamp>,
}

impl CatFile {
    /// Start `git cat-file --batch` in `root`. `index_file` is the index of
    /// the repository (`git rev-parse --git-path index`).
    pub(crate) fn start(git: &Path, root: &Path, index_file: &Path) -> io::Result<Self> {
        let index = IndexStamp::of(index_file);
        let mut child = read_command(git, root, [CAT_FILE, "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("cat-file pipes not open"));
        };
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            index,
        })
    }

    /// Stop the process, as if it had crashed.
    #[cfg(test)]
    pub(crate) fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Whether the index on disk is the one that this process can have
    /// read. If not, its `:0:<path>` answers can be old.
    pub(crate) fn index_is_current(&self, index_file: &Path) -> bool {
        IndexStamp::of(index_file) == self.index
    }

    /// The answer for the object `name`. A file over `max_bytes` is read
    /// and dropped, so the process stays in step. An error leaves the
    /// process in an unknown state: drop it and start a new one.
    pub(crate) fn read(&mut self, name: &[u8], max_bytes: u64) -> io::Result<Answer> {
        self.stdin.write_all(name)?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;

        let mut header = Vec::new();
        self.stdout.read_until(b'\n', &mut header)?;
        let Some(header) = header.strip_suffix(b"\n") else {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "cat-file ended",
            ));
        };
        if header.ends_with(MISSING) || header.ends_with(AMBIGUOUS) {
            return Ok(Answer::NotAFile);
        }
        let (kind, size) = parse_header(header).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("cat-file header {:?}", String::from_utf8_lossy(header)),
            )
        })?;
        let answer = if kind != BLOB_TYPE {
            self.skip(size)?;
            Answer::NotAFile
        } else if size > max_bytes {
            self.skip(size)?;
            Answer::TooLarge(size)
        } else {
            let len = usize::try_from(size)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "blob size"))?;
            let mut content = vec![0; len];
            self.stdout.read_exact(&mut content)?;
            Answer::Content(content)
        };
        let mut end = [0; 1];
        self.stdout.read_exact(&mut end)?;
        if end != *b"\n" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cat-file content does not end with a line break",
            ));
        }
        Ok(answer)
    }

    /// Read and drop `size` bytes of content.
    fn skip(&mut self, size: u64) -> io::Result<()> {
        let skipped = io::copy(&mut self.stdout.by_ref().take(size), &mut io::sink())?;
        if skipped == size {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "cat-file ended in the content",
            ))
        }
    }
}

/// What `cat-file` gave for one name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The bytes of the file.
    Content(Vec<u8>),
    /// No object, or not a file (a folder or a submodule).
    NotAFile,
    /// A file larger than the limit: its size in bytes.
    TooLarge(u64),
}

/// `<oid> <type> <size>` → type and size.
fn parse_header(header: &[u8]) -> Option<(&[u8], u64)> {
    let mut fields = header.rsplitn(3, |&byte| byte == b' ');
    let size = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    let kind = fields.next()?;
    let oid = fields.next()?;
    oid.iter()
        .all(u8::is_ascii_hexdigit)
        .then_some((kind, size))
}

impl Drop for CatFile {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_names() {
        assert_eq!(
            object_name(BlobRev::Head, Path::new("docs/a b.md")).unwrap(),
            b"HEAD:docs/a b.md"
        );
        assert_eq!(
            object_name(BlobRev::Index, Path::new("1:x.md")).unwrap(),
            b":0:1:x.md"
        );
    }

    #[test]
    fn paths_that_git_cannot_take() {
        for path in [
            "",
            "/abs.md",
            "../up.md",
            "a/../b.md",
            "./a.md",
            "line\nbreak.md",
        ] {
            assert!(
                matches!(
                    object_name(BlobRev::Head, Path::new(path)),
                    Err(GitError::Path { .. })
                ),
                "{path:?}"
            );
        }
    }

    #[test]
    fn headers() {
        let oid = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
        assert_eq!(
            parse_header(format!("{oid} blob 12").as_bytes()),
            Some((&b"blob"[..], 12))
        );
        assert_eq!(
            parse_header(format!("{oid} tree 0").as_bytes()),
            Some((&b"tree"[..], 0))
        );
        assert_eq!(parse_header(b"not-hex blob 1"), None);
        assert_eq!(parse_header(format!("{oid} blob x").as_bytes()), None);
        assert_eq!(parse_header(b"blob 1"), None);
    }
}
