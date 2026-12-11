//! File state on disk and the atomic write (TDD §5.2, §5.4 steps 2 and 4).

use std::{
    ffi::OsStr,
    fs::{self, File, Metadata, OpenOptions, Permissions},
    hash::{BuildHasher as _, Hasher as _, RandomState},
    io::{self, Write as _},
    os::unix::{ffi::OsStrExt as _, fs::OpenOptionsExt as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

/// What we last read from or wrote to the file (TDD §5.2). A save compares
/// it with the file, to find changes that another app made (§5.4 step 2).
/// The watcher (M1-09) uses it to drop the events of our own writes (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskState {
    /// Modification time.
    pub mtime: SystemTime,
    /// Length in bytes.
    pub len: u64,
    /// xxh3 hash of the bytes.
    pub hash: u64,
}

impl DiskState {
    /// The state of the file at `path`, which has `bytes` (just read or
    /// written).
    pub fn of(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            mtime: metadata.modified()?,
            len: metadata.len(),
            hash: hash(bytes),
        })
    }
}

/// The hash of file bytes in [`DiskState`].
pub fn hash(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}

/// The file compared with what we last read or wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskCheck {
    /// The bytes are the same (mtime and length, or else the hash, agree).
    Unchanged,
    /// Another app changed the bytes.
    Changed,
    /// The file is gone. A save makes it again (TDD §8.3 step 6).
    Missing,
}

/// Compare the file at `path` with `known` (TDD §5.4 step 2): `stat` it;
/// read and hash only if mtime or length differ. With no `known` state
/// (a new path), a file that exists counts as changed.
pub fn check_disk(path: &Path, known: Option<&DiskState>) -> io::Result<DiskCheck> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(DiskCheck::Missing),
        Err(err) => return Err(err),
    };
    let Some(known) = known else {
        return Ok(DiskCheck::Changed);
    };
    if metadata.len() == known.len && metadata.modified()? == known.mtime {
        return Ok(DiskCheck::Unchanged);
    }
    if metadata.len() != known.len {
        return Ok(DiskCheck::Changed);
    }
    Ok(if hash(&fs::read(path)?) == known.hash {
        DiskCheck::Unchanged
    } else {
        DiskCheck::Changed
    })
}

/// The file compared with what we last read or wrote, for the watcher
/// (TDD §8.3, F-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskChange {
    /// Same mtime and length: nothing to do. Our own saves end here.
    Same,
    /// The bytes are the same, but mtime changed (a `touch`): record the
    /// new state only.
    Touched(DiskState),
    /// Another app changed the bytes. The new state, for "Keep mine".
    Changed(DiskState),
    /// The file is gone.
    Missing,
}

/// Compare the file at `path` with `known` (TDD §8.3 steps 1 to 3): `stat`
/// it; read and hash only if mtime or length differ. Blocks on file I/O.
pub fn disk_change(path: &Path, known: &DiskState) -> io::Result<DiskChange> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(DiskChange::Missing),
        Err(err) => return Err(err),
    };
    if metadata.len() == known.len && metadata.modified()? == known.mtime {
        return Ok(DiskChange::Same);
    }
    let bytes = fs::read(path)?;
    let state = DiskState::of(path, &bytes)?;
    Ok(if state.hash == known.hash {
        DiskChange::Touched(state)
    } else {
        DiskChange::Changed(state)
    })
}

/// File mode of a new file, before the umask: read and write for all, as
/// other apps make files. (A literal: it is the POSIX default for files.)
const NEW_FILE_MODE: u32 = 0o666;

/// Most symlinks to follow before the path counts as a loop (`SYMLOOP_MAX`
/// on macOS).
const MAX_SYMLINKS: usize = 32;

/// Tries to find a free temp file name before the write fails.
const TEMP_NAME_TRIES: usize = 16;

/// Longest file name in bytes (`NAME_MAX` on macOS).
const MAX_NAME_LEN: usize = 255;

/// Between the file name and the random part of a temp file name.
const TEMP_MARK: &str = ".sprig-";

/// Hex digits of the random part: all of a `u64`.
const TEMP_RANDOM_DIGITS: usize = 16;

/// Write `bytes` to `path` atomically (TDD §5.4 step 4): a temp file in the
/// same folder (`.<name>.sprig-<random>`), `write_all`, the metadata of the
/// source file, `sync_all`, then `rename` over it. If `path` is a symlink, the
/// write goes to its target, so the link stays. On an error the temp file
/// is removed and the old file does not change.
///
/// `metadata_from` is the source file: the file that the document was
/// opened from (#194 OQ-2). For Save it is `path`. For Save As it is the
/// old path of the document, so the new file is a copy of it, the same as a
/// Finder copy. It is `None` for an untitled document. The new file gets the
/// file mode, the extended attributes and the creation date of the source.
/// With no source (or if it is gone), the file mode comes from the file at
/// `path` if there is one, and nothing else is copied. A metadata copy that
/// fails is a warning in the log, not an error (#194 OQ-1): the text is
/// written.
///
/// Known limit: the rename breaks hard links, and ACLs are not kept
/// (README).
///
/// Returns the new state of the file. Blocks on file I/O.
pub fn write_atomic(
    path: &Path,
    bytes: &[u8],
    metadata_from: Option<&Path>,
) -> io::Result<DiskState> {
    let target = resolve_symlinks(path)?;
    let old_permissions = match fs::metadata(&target) {
        Ok(metadata) => {
            // The rename needs only the folder, so check that we may write
            // the file itself. This open does not change it.
            OpenOptions::new().write(true).open(&target)?;
            Some(metadata.permissions())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let source = metadata_from.and_then(Source::open);
    let permissions = source
        .as_ref()
        .map(|source| source.metadata.permissions())
        .or(old_permissions);
    let (temp_path, file) = create_temp(&target)?;
    match write_temp(file, bytes, permissions, source.as_ref())
        .and_then(|()| fs::rename(&temp_path, &target))
    {
        Ok(()) => DiskState::of(&target, bytes),
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

/// The source file of the metadata of a save (see [`write_atomic`]).
struct Source {
    file: File,
    metadata: Metadata,
}

impl Source {
    /// Open the source file. `None` if it is gone or is not a file, or
    /// (with a warning) if it cannot be read.
    fn open(path: &Path) -> Option<Self> {
        // `O_NONBLOCK`: an open of a FIFO does not wait for a writer. The
        // type check is on the open file, so the path cannot change between
        // the check and the open. Only metadata is read, so the flag has no
        // other effect.
        let opened = OpenOptions::new()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
            .open(path)
            .and_then(|file| {
                let metadata = file.metadata()?;
                Ok(metadata.is_file().then_some(Self { file, metadata }))
            });
        match opened {
            Ok(source) => source,
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    %err,
                    "save: cannot read the source file, so its metadata is not copied"
                );
                None
            }
        }
    }
}

fn write_temp(
    mut file: File,
    bytes: &[u8],
    permissions: Option<Permissions>,
    source: Option<&Source>,
) -> io::Result<()> {
    file.write_all(bytes)?;
    // Copy the metadata before the mode: a read-only mode stops the write of
    // extended attributes.
    if let Some(source) = source {
        copy_xattrs(&source.file, &file);
        copy_created(&source.metadata, &file);
    }
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.sync_all()
}

/// Copy all extended attributes (Finder tags and comments, `FinderInfo`,
/// quarantine, the attributes of other apps) from `from` to `to`. A failure
/// is a warning; the other attributes are still copied. ACLs are not
/// extended attributes on macOS, so they are not copied (#194 OQ-3).
fn copy_xattrs(from: &File, to: &File) {
    let names = match xattr_names(from) {
        Ok(names) => names,
        Err(err) => {
            tracing::warn!(%err, "save: cannot list the extended attributes of the source file");
            return;
        }
    };
    for name in names {
        if let Err(err) = copy_xattr(from, to, OsStr::from_bytes(&name)) {
            tracing::warn!(
                name = %String::from_utf8_lossy(&name),
                %err,
                "save: cannot copy an extended attribute"
            );
        }
    }
}

/// The names of the extended attributes of `file`.
fn xattr_names(file: &File) -> io::Result<Vec<Vec<u8>>> {
    let len = rustix::fs::flistxattr_query(file)?;
    if len == 0 {
        return Ok(Vec::new());
    }
    let mut list = vec![0; len];
    let len = rustix::fs::flistxattr(file, &mut list)?;
    list.truncate(len);
    // The list is names that each end with a NUL byte.
    Ok(list
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

fn copy_xattr(from: &File, to: &File, name: &OsStr) -> io::Result<()> {
    let len = rustix::fs::fgetxattr_query(from, name)?;
    let mut value = vec![0; len];
    // A size of 0 is a size query, so read only a value that is not empty.
    if len > 0 {
        let len = rustix::fs::fgetxattr(from, name, &mut value)?;
        value.truncate(len);
    }
    rustix::fs::fsetxattr(to, name, &value, rustix::fs::XattrFlags::empty())?;
    Ok(())
}

/// Copy the creation date. The modification time stays the time of the
/// save.
#[cfg(target_os = "macos")]
fn copy_created(from: &Metadata, to: &File) {
    use std::{fs::FileTimes, os::macos::fs::FileTimesExt as _};

    let result = from
        .created()
        .and_then(|created| to.set_times(FileTimes::new().set_created(created)));
    if let Err(err) = result {
        tracing::warn!(%err, "save: cannot copy the creation date of the source file");
    }
}

/// Other systems: no creation date to set. The app ships for macOS only;
/// CI also builds on Linux (TDD §4).
#[cfg(not(target_os = "macos"))]
fn copy_created(_from: &Metadata, _to: &File) {}

/// Follow symlinks until the path is not a link.
fn resolve_symlinks(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..MAX_SYMLINKS {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let link = fs::read_link(&path)?;
                path = match path.parent() {
                    Some(dir) => dir.join(link),
                    None => link,
                };
            }
            Ok(_) => return Ok(path),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other(format!(
        "too many symbolic links: {}",
        path.display()
    )))
}

fn create_temp(target: &Path) -> io::Result<(PathBuf, File)> {
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy();
    // Cut a long name, so that the temp name is not too long.
    let room = MAX_NAME_LEN - ".".len() - TEMP_MARK.len() - TEMP_RANDOM_DIGITS;
    let name = &name[..name.floor_char_boundary(room)];
    let mut last_err = None;
    for _ in 0..TEMP_NAME_TRIES {
        let temp = dir.join(format!(
            ".{name}{TEMP_MARK}{:0TEMP_RANDOM_DIGITS$x}",
            random()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(NEW_FILE_MODE)
            .open(&temp)
        {
            Ok(file) => return Ok((temp, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => last_err = Some(err),
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("no free temp file name")))
}

/// A random number for temp file names (not for security).
fn random() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.write_u32(std::process::id());
    hasher.finish()
}

/// Extended attributes and creation dates in tests (`disk.rs` and
/// `document.rs`).
#[cfg(all(test, target_os = "macos"))]
pub(crate) mod test_metadata {
    use std::{
        fs::{File, FileTimes},
        os::macos::fs::FileTimesExt as _,
        path::Path,
        time::{Duration, SystemTime},
    };

    /// A creation date long before the test runs.
    pub(crate) fn old_date() -> SystemTime {
        // A literal: any date well in the past.
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    }

    /// A Finder tags value: binary, with NUL bytes in it.
    pub(crate) const TAGS_NAME: &str = "com.apple.metadata:_kMDItemUserTags";

    pub(crate) fn set_xattr(path: &Path, name: &str, value: &[u8]) {
        let file = File::open(path).unwrap();
        rustix::fs::fsetxattr(&file, name, value, rustix::fs::XattrFlags::empty()).unwrap();
    }

    pub(crate) fn xattr(path: &Path, name: &str) -> Option<Vec<u8>> {
        let file = File::open(path).unwrap();
        let len = rustix::fs::fgetxattr_query(&file, name).ok()?;
        let mut value = vec![0; len];
        if len > 0 {
            let len = rustix::fs::fgetxattr(&file, name, &mut value).unwrap();
            value.truncate(len);
        }
        Some(value)
    }

    pub(crate) fn set_created(path: &Path, date: SystemTime) {
        let file = File::options().write(true).open(path).unwrap();
        file.set_times(FileTimes::new().set_created(date)).unwrap();
    }

    pub(crate) fn created(path: &Path) -> SystemTime {
        std::fs::metadata(path).unwrap().created().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn write_replaces_the_file_and_keeps_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();

        let state = write_atomic(&path, b"new text", Some(&path)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new text");
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o640);
        assert_eq!(state, DiskState::of(&path, b"new text").unwrap());
        assert_eq!(files_in(dir.path()), ["a.md"]);
    }

    #[test]
    fn write_makes_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.md");
        write_atomic(&path, b"x", None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"x");
        // The umask applies, but the owner can always read and write.
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o600, 0o600);
    }

    #[test]
    fn write_through_a_symlink_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("real")).unwrap();
        let target = dir.path().join("real/doc.md");
        fs::write(&target, b"old").unwrap();
        let link = dir.path().join("link.md");
        // A relative link, through a second link.
        symlink("real/doc.md", &link).unwrap();
        let link2 = dir.path().join("link2.md");
        symlink(&link, &link2).unwrap();

        write_atomic(&link2, b"new", Some(&link2)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(fs::symlink_metadata(&link2).unwrap().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(files_in(&dir.path().join("real")), ["doc.md"]);
    }

    #[test]
    fn temp_file_is_removed_on_error() {
        let dir = tempfile::tempdir().unwrap();
        // A rename over a folder that is not empty fails after the write.
        let path = dir.path().join("folder.md");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), b"x").unwrap();

        assert!(write_atomic(&path, b"text", Some(&path)).is_err());
        assert_eq!(files_in(dir.path()), ["folder.md"]);
    }

    #[test]
    fn write_to_a_missing_folder_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone/a.md");
        let err = write_atomic(&path, b"x", None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn check_disk_finds_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let state = write_atomic(&path, b"one", None).unwrap();
        assert_eq!(
            check_disk(&path, Some(&state)).unwrap(),
            DiskCheck::Unchanged
        );

        // Same bytes, new mtime: not a change (a `touch`).
        let later = state.mtime + std::time::Duration::from_secs(5);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(
            check_disk(&path, Some(&state)).unwrap(),
            DiskCheck::Unchanged
        );

        // Same length, other bytes.
        fs::write(&path, b"two").unwrap();
        assert_eq!(check_disk(&path, Some(&state)).unwrap(), DiskCheck::Changed);
        fs::write(&path, b"three").unwrap();
        assert_eq!(check_disk(&path, Some(&state)).unwrap(), DiskCheck::Changed);
        assert_eq!(check_disk(&path, None).unwrap(), DiskCheck::Changed);

        fs::remove_file(&path).unwrap();
        assert_eq!(check_disk(&path, Some(&state)).unwrap(), DiskCheck::Missing);
    }

    #[test]
    fn disk_change_for_the_watcher() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let state = write_atomic(&path, b"one", None).unwrap();
        assert_eq!(disk_change(&path, &state).unwrap(), DiskChange::Same);

        let later = state.mtime + std::time::Duration::from_secs(5);
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(later).unwrap();
        let DiskChange::Touched(touched) = disk_change(&path, &state).unwrap() else {
            panic!("a touch is not a change");
        };
        assert_eq!((touched.mtime, touched.hash), (later, state.hash));

        fs::write(&path, b"two").unwrap();
        let DiskChange::Changed(changed) = disk_change(&path, &state).unwrap() else {
            panic!("other bytes are a change");
        };
        assert_eq!(changed.hash, hash(b"two"));

        fs::remove_file(&path).unwrap();
        assert_eq!(disk_change(&path, &state).unwrap(), DiskChange::Missing);
    }

    #[cfg(target_os = "macos")]
    mod metadata {
        use super::super::test_metadata::*;
        use super::*;

        const TAGS: &[u8] = b"bplist00\xa1\x01UGreen\n2\0\x01";
        const NOTE_NAME: &str = "org.example.note";

        #[test]
        fn save_keeps_xattrs_and_the_creation_date() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.md");
            fs::write(&path, b"old").unwrap();
            set_xattr(&path, TAGS_NAME, TAGS);
            set_xattr(&path, NOTE_NAME, b"");
            set_created(&path, old_date());

            write_atomic(&path, b"new", Some(&path)).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new");
            assert_eq!(xattr(&path, TAGS_NAME).as_deref(), Some(TAGS));
            assert_eq!(xattr(&path, NOTE_NAME).as_deref(), Some(&b""[..]));
            assert_eq!(created(&path), old_date());
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            assert!(modified > old_date());
            assert_eq!(files_in(dir.path()), ["a.md"]);
        }

        #[test]
        fn save_through_a_symlink_keeps_the_xattrs_of_the_target() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("doc.md");
            fs::write(&target, b"old").unwrap();
            set_xattr(&target, TAGS_NAME, TAGS);
            let link = dir.path().join("link.md");
            symlink("doc.md", &link).unwrap();

            write_atomic(&link, b"new", Some(&link)).unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(xattr(&target, TAGS_NAME).as_deref(), Some(TAGS));
        }

        #[test]
        fn save_as_copies_the_metadata_of_the_source() {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("a.md");
            fs::write(&source, b"a").unwrap();
            set_xattr(&source, TAGS_NAME, TAGS);
            set_created(&source, old_date());
            fs::set_permissions(&source, Permissions::from_mode(0o640)).unwrap();
            let other = dir.path().join("b.md");
            fs::write(&other, b"b").unwrap();
            set_xattr(&other, TAGS_NAME, b"tags of b");
            set_xattr(&other, NOTE_NAME, b"note of b");
            fs::set_permissions(&other, Permissions::from_mode(0o600)).unwrap();

            write_atomic(&other, b"a", Some(&source)).unwrap();
            assert_eq!(xattr(&other, TAGS_NAME).as_deref(), Some(TAGS));
            assert_eq!(xattr(&other, NOTE_NAME), None);
            assert_eq!(created(&other), old_date());
            let mode = fs::metadata(&other).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640);
            // The source does not change.
            assert_eq!(fs::read(&source).unwrap(), b"a");
            assert_eq!(xattr(&source, TAGS_NAME).as_deref(), Some(TAGS));
        }

        #[test]
        fn a_read_only_source_still_gives_its_xattrs() {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("a.md");
            fs::write(&source, b"a").unwrap();
            set_xattr(&source, TAGS_NAME, TAGS);
            fs::set_permissions(&source, Permissions::from_mode(0o444)).unwrap();
            let other = dir.path().join("b.md");

            write_atomic(&other, b"a", Some(&source)).unwrap();
            assert_eq!(xattr(&other, TAGS_NAME).as_deref(), Some(TAGS));
            let mode = fs::metadata(&other).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o444);
        }

        #[test]
        fn no_source_keeps_the_old_mode_and_copies_nothing() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.md");
            fs::write(&path, b"b").unwrap();
            set_xattr(&path, NOTE_NAME, b"note of b");
            fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

            write_atomic(&path, b"new", None).unwrap();
            assert_eq!(xattr(&path, NOTE_NAME), None);
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        #[test]
        fn a_fifo_source_does_not_block_the_save() {
            let dir = tempfile::tempdir().unwrap();
            let fifo = dir.path().join("pipe");
            // No safe `mkfifo` in std (unstable) or rustix (not on macOS).
            let made = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap();
            assert!(made.success());
            let path = dir.path().join("b.md");
            fs::write(&path, b"b").unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

            // With a blocking open, this waits for a writer and never ends.
            write_atomic(&path, b"new", Some(&fifo)).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new");
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        #[test]
        fn a_missing_source_is_like_no_source() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("b.md");
            fs::write(&path, b"b").unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

            write_atomic(&path, b"new", Some(&dir.path().join("gone.md"))).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new");
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
