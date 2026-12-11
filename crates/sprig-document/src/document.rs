//! The `Document` (TDD §5.2), its load (§5.3) and its save (§5.4).

use std::{
    io,
    path::{Path, PathBuf},
};

use ropey::Rope;

use crate::{
    disk::{DiskCheck, DiskState, check_disk, write_atomic},
    format::{BOM, ByteFormat, Decoded, LineEnding, ReadOnlyReason, decode, encode, is_binary},
};

/// One open document: the latest text snapshot and how to write it back.
///
/// The editor (gpui-component `Input`) owns the live text. It gives each
/// change to the document as a new snapshot (C-1, [`Document::set_text`]).
/// In Read mode the document keeps the text with no editor.
#[derive(Debug, Clone)]
pub struct Document {
    path: Option<PathBuf>,
    text: Rope,
    /// The text at the last load or save, for [`Document::is_dirty`]. A
    /// rope clone is cheap.
    saved_text: Rope,
    version: u64,
    saved_version: u64,
    format: ByteFormat,
    disk: Option<DiskState>,
    read_only: Option<ReadOnlyReason>,
}

impl Document {
    /// A new untitled document (⌘N): empty, no path, clean. Its first save
    /// asks for a path (Save As).
    pub fn untitled() -> Self {
        Self::new(None, Rope::new(), ByteFormat::default(), None, None)
    }

    /// A document for decoded file bytes.
    pub fn from_decoded(path: PathBuf, decoded: Decoded, disk: DiskState) -> Self {
        let read_only = decoded.read_only();
        Self::new(
            Some(path),
            Rope::from(decoded.text),
            decoded.format,
            Some(disk),
            read_only,
        )
    }

    fn new(
        path: Option<PathBuf>,
        text: Rope,
        format: ByteFormat,
        disk: Option<DiskState>,
        read_only: Option<ReadOnlyReason>,
    ) -> Self {
        Self {
            path,
            saved_text: text.clone(),
            text,
            version: 0,
            saved_version: 0,
            format,
            disk,
            read_only,
        }
    }

    /// The file, or `None` for an untitled document.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The latest text snapshot. Line endings are `"\n"` only.
    pub fn text(&self) -> &Rope {
        &self.text
    }

    /// +1 on every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The version at the last load or save.
    pub fn saved_version(&self) -> u64 {
        self.saved_version
    }

    /// How the text is written back.
    pub fn format(&self) -> ByteFormat {
        self.format
    }

    /// What we last read from or wrote to the file.
    pub fn disk(&self) -> Option<&DiskState> {
        self.disk.as_ref()
    }

    /// Record a new state of the file with no change of the text: the file
    /// was touched, or the user chose to keep the text over a change on
    /// disk (TDD §8.3). Then a save overwrites that change with no alert.
    pub fn set_disk(&mut self, disk: DiskState) {
        self.disk = Some(disk);
    }

    /// Why the document must not be edited, if it must not (C-5, F-10).
    pub fn read_only(&self) -> Option<ReadOnlyReason> {
        self.read_only
    }

    /// A new text snapshot from the editor (C-1). `text` must not contain
    /// `"\r"` (C-7: the load and the Paste guard remove it).
    pub fn set_text(&mut self, text: Rope) {
        debug_assert!(
            !text.chunks().any(|chunk| chunk.contains('\r')),
            "a snapshot has a \\r (C-7)"
        );
        self.text = text;
        self.version += 1;
    }

    /// The size in bytes of the file that a save of the latest snapshot
    /// writes: the same as `encode(text, format).len()`, with no copy of the
    /// text (POL-06). A read-only file never changes: its size on disk,
    /// which also holds for a file that is not UTF-8 (F-10). The line
    /// count is O(n) only for CRLF files; the caller keeps the value per
    /// [`Document::version`].
    pub fn encoded_len(&self) -> u64 {
        if self.read_only.is_some()
            && let Some(disk) = &self.disk
        {
            return disk.len;
        }
        let bom = if self.format.bom { BOM.len() } else { 0 };
        // Each "\n" is one byte more in a CRLF file.
        let crlf_extra = match self.format.line_ending {
            LineEnding::CrLf => self
                .text
                .chunks()
                .map(|chunk| chunk.bytes().filter(|&byte| byte == b'\n').count())
                .sum(),
            LineEnding::Lf | LineEnding::Mixed => 0,
        };
        (bom + self.text.len() + crlf_extra) as u64
    }

    /// The text is not the text of the last load or save. An undo back to
    /// the saved text makes the document clean again. The text compare runs
    /// only when the lengths are equal, so the check stays cheap.
    pub fn is_dirty(&self) -> bool {
        self.version != self.saved_version
            && (self.text.len() != self.saved_text.len() || self.text != self.saved_text)
    }

    /// The work of a save of the latest snapshot, to run with
    /// [`SaveJob::run`] off the UI thread. `None` if the document is
    /// read-only, or has no path and `save_as` is `None`.
    ///
    /// Save As (`save_as`) writes the same byte form (BOM, line endings) to
    /// the new path. The save panel asked before it replaces a file, so it
    /// does not check the disk. The new file gets the file mode, extended
    /// attributes and creation date of the current file, not of the file
    /// that it replaces (#194 OQ-2, OQ-4).
    pub fn save_job(&self, save_as: Option<PathBuf>) -> Option<SaveJob> {
        if self.read_only.is_some() {
            return None;
        }
        let (path, check) = match save_as {
            Some(path) => (path, false),
            None => (self.path.clone()?, true),
        };
        Some(SaveJob {
            path,
            text: self.text.clone(),
            version: self.version,
            format: self.format,
            disk: self.disk,
            check,
            metadata_from: self.path.clone(),
        })
    }

    /// Record a save that is done (TDD §5.4 step 5). After Save As, `path`
    /// is the new document path. Edits made while the save ran stay dirty.
    pub fn mark_saved(&mut self, saved: Saved) {
        self.path = Some(saved.path);
        self.saved_text = saved.text;
        self.saved_version = saved.version;
        self.disk = Some(saved.disk);
    }
}

/// A save to run off the UI thread (TDD §5.4). It holds a snapshot, so the
/// user can type while it runs.
#[derive(Debug, Clone)]
pub struct SaveJob {
    path: PathBuf,
    text: Rope,
    version: u64,
    format: ByteFormat,
    disk: Option<DiskState>,
    /// Compare the file with `disk` first (step 2).
    check: bool,
    /// The file that gives the metadata of the new file: the path of the
    /// document before the save (`None` if untitled). See [`write_atomic`].
    metadata_from: Option<PathBuf>,
}

impl SaveJob {
    /// The file to write.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The same save, with no disk check: the user chose to overwrite a
    /// file that another app changed.
    pub fn overwrite(mut self) -> Self {
        self.check = false;
        self
    }

    /// Check the disk, encode and write atomically (TDD §5.4 steps 2 to
    /// 4). Blocks on file I/O. A file that another app changed is not
    /// written: the result is [`SaveOutcome::ChangedOnDisk`].
    pub fn run(self) -> io::Result<SaveOutcome> {
        if self.check && check_disk(&self.path, self.disk.as_ref())? == DiskCheck::Changed {
            return Ok(SaveOutcome::ChangedOnDisk(self));
        }
        let bytes = encode(&self.text.to_string(), self.format);
        let disk = write_atomic(&self.path, &bytes, self.metadata_from.as_deref())?;
        Ok(SaveOutcome::Saved(Saved {
            path: self.path,
            text: self.text,
            version: self.version,
            disk,
        }))
    }
}

/// The result of [`SaveJob::run`].
#[derive(Debug)]
pub enum SaveOutcome {
    /// The file was written.
    Saved(Saved),
    /// Another app changed the file since the load or last save. Ask the
    /// user: overwrite ([`SaveJob::overwrite`]), reload, or cancel.
    ChangedOnDisk(SaveJob),
}

/// A done save, for [`Document::mark_saved`].
#[derive(Debug, Clone)]
pub struct Saved {
    /// The file that was written.
    pub path: PathBuf,
    /// The text that was written.
    pub text: Rope,
    /// The document version of that text.
    pub version: u64,
    /// The new state of the file.
    pub disk: DiskState,
}

/// A file that cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The file cannot be read.
    #[error("cannot read the file: {0}")]
    Io(#[from] io::Error),
    /// The file is not text ([`is_binary`]). It does not open (F-3).
    #[error("the file is not text")]
    Binary,
}

/// Read and decode the file at `path` (TDD §5.3). Call it on the
/// background executor: it blocks on file I/O. It only reads.
pub fn load(path: &Path) -> Result<Document, LoadError> {
    let bytes = std::fs::read(path)?;
    if is_binary(&bytes) {
        return Err(LoadError::Binary);
    }
    let disk = DiskState::of(path, &bytes)?;
    let mut document = Document::from_decoded(path.to_path_buf(), decode(&bytes), disk);
    // A reason of the text comes first: it stays after a chmod.
    if document.read_only.is_none() && std::fs::metadata(path)?.permissions().readonly() {
        document.read_only = Some(ReadOnlyReason::NoWritePermission);
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn saved(job: SaveJob) -> Saved {
        match job.run().unwrap() {
            SaveOutcome::Saved(saved) => saved,
            SaveOutcome::ChangedOnDisk(_) => panic!("the file changed on disk"),
        }
    }

    #[test]
    fn encoded_len_is_the_length_of_the_encoded_text() {
        for bytes in [
            &b""[..],
            b"# Hi\n\ntext",
            b"\xEF\xBB\xBF# Hi\r\n\r\ntext\r\n",
            "\u{e9}t\u{e9}\r\n".as_bytes(),
        ] {
            let decoded = decode(bytes);
            let doc = Document::new(None, Rope::from(decoded.text), decoded.format, None, None);
            assert_eq!(doc.encoded_len(), bytes.len() as u64, "{bytes:?}");
        }
    }

    #[test]
    fn undo_to_the_saved_text_is_clean() {
        let mut doc = Document::untitled();
        assert!(!doc.is_dirty());
        doc.set_text(Rope::from("a"));
        assert!(doc.is_dirty());
        doc.set_text(Rope::from("b"));
        assert!(doc.is_dirty());
        doc.set_text(Rope::from(""));
        assert!(!doc.is_dirty());
        assert_eq!(doc.version(), 3);
    }

    #[test]
    fn load_reads_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"a\r\n").unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let doc = load(&path).unwrap();
        assert_eq!(doc.text(), "a\n");
        assert!(!doc.is_dirty());
        assert_eq!(doc.read_only(), None);
        assert_eq!(fs::read(&path).unwrap(), b"a\r\n");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        assert!(matches!(
            load(&dir.path().join("missing.md")),
            Err(LoadError::Io(_))
        ));
    }

    #[test]
    fn a_file_with_no_write_permission_loads_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        fs::write(&path, b"{}").unwrap();
        assert_eq!(load(&path).unwrap().read_only(), None);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let doc = load(&path).unwrap();
        assert_eq!(doc.read_only(), Some(ReadOnlyReason::NoWritePermission));
        assert_eq!(doc.text(), "{}");
    }

    #[test]
    fn a_binary_file_does_not_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert!(matches!(load(&path), Err(LoadError::Binary)));
    }

    #[test]
    fn save_writes_the_byte_form_and_makes_it_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"\xEF\xBB\xBFone\r\n").unwrap();
        let mut doc = load(&path).unwrap();
        doc.set_text(Rope::from("one\ntwo\n"));
        let job = doc.save_job(None).unwrap();
        // The user types while the save runs.
        doc.set_text(Rope::from("one\ntwo\nthree"));
        doc.mark_saved(saved(job));
        assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFone\r\ntwo\r\n");
        assert!(doc.is_dirty());
        doc.set_text(Rope::from("one\ntwo\n"));
        assert!(!doc.is_dirty());
        assert_eq!(
            doc.disk(),
            Some(&DiskState::of(&path, &fs::read(&path).unwrap()).unwrap())
        );
    }

    #[test]
    fn external_change_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"mine").unwrap();
        let mut doc = load(&path).unwrap();
        doc.set_text(Rope::from("edit"));
        fs::write(&path, b"other app").unwrap();

        let SaveOutcome::ChangedOnDisk(job) = doc.save_job(None).unwrap().run().unwrap() else {
            panic!("the change was not found");
        };
        assert_eq!(fs::read(&path).unwrap(), b"other app");
        doc.mark_saved(saved(job.overwrite()));
        assert_eq!(fs::read(&path).unwrap(), b"edit");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn a_deleted_file_is_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"x").unwrap();
        let mut doc = load(&path).unwrap();
        fs::remove_file(&path).unwrap();
        doc.set_text(Rope::from("y"));
        doc.mark_saved(saved(doc.save_job(None).unwrap()));
        assert_eq!(fs::read(&path).unwrap(), b"y");
    }

    #[test]
    fn save_as_keeps_the_byte_form_and_takes_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"a\r\nb").unwrap();
        let mut doc = load(&path).unwrap();
        let other = dir.path().join("b.md");
        // A file there is replaced: the save panel asked the user.
        fs::write(&other, b"old").unwrap();
        doc.mark_saved(saved(doc.save_job(Some(other.clone())).unwrap()));
        assert_eq!(doc.path(), Some(other.as_path()));
        assert_eq!(fs::read(&other).unwrap(), b"a\r\nb");
        assert_eq!(fs::read(&path).unwrap(), b"a\r\nb");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn save_as_takes_the_metadata_of_the_document_file() {
        use std::{fs::Permissions, os::unix::fs::PermissionsExt as _};

        use crate::disk::test_metadata::*;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"a").unwrap();
        set_xattr(&path, TAGS_NAME, b"tags of a");
        set_created(&path, old_date());
        let mut doc = load(&path).unwrap();
        let other = dir.path().join("b.md");
        fs::write(&other, b"b").unwrap();
        set_xattr(&other, "org.example.b", b"b");

        doc.mark_saved(saved(doc.save_job(Some(other.clone())).unwrap()));
        assert_eq!(xattr(&other, TAGS_NAME).as_deref(), Some(&b"tags of a"[..]));
        assert_eq!(xattr(&other, "org.example.b"), None);
        assert_eq!(created(&other), old_date());

        // The next Save takes the metadata of the new file.
        set_xattr(&other, "org.example.b", b"new");
        doc.set_text(Rope::from("c"));
        doc.mark_saved(saved(doc.save_job(None).unwrap()));
        assert_eq!(xattr(&other, "org.example.b").as_deref(), Some(&b"new"[..]));

        // Untitled: no source, so the replaced file keeps only its mode.
        fs::set_permissions(&other, Permissions::from_mode(0o600)).unwrap();
        let untitled = Document::untitled();
        let job = untitled.save_job(Some(other.clone())).unwrap();
        assert!(matches!(job.run().unwrap(), SaveOutcome::Saved(_)));
        assert_eq!(xattr(&other, TAGS_NAME), None);
        let mode = fs::metadata(&other).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn untitled_needs_a_path_and_read_only_never_saves() {
        let doc = Document::untitled();
        assert!(doc.save_job(None).is_none());
        assert!(doc.save_job(Some(PathBuf::from("/tmp/x.md"))).is_some());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"a\r\nb\n").unwrap();
        let doc = load(&path).unwrap();
        assert_eq!(doc.read_only(), Some(ReadOnlyReason::MixedLineEndings));
        assert!(doc.save_job(None).is_none());
        assert!(doc.save_job(Some(dir.path().join("b.md"))).is_none());
    }
}
