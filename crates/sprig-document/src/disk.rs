//! File state on disk and the atomic write (TDD §5.2, §5.4 steps 2 and 4).

use std::{
    fs::{self, File, OpenOptions, Permissions},
    hash::{BuildHasher as _, Hasher as _, RandomState},
    io::{self, Write as _},
    os::unix::fs::OpenOptionsExt as _,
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
/// same folder (`.<name>.sprig-<random>`), `write_all`, `sync_all`, the file
/// mode of the old file, then `rename` over it. If `path` is a symlink, the
/// write goes to its target, so the link stays. On an error the temp file
/// is removed and the old file does not change.
///
/// Known limit: the rename breaks hard links, and extended attributes are
/// not kept (README).
///
/// Returns the new state of the file. Blocks on file I/O.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<DiskState> {
    let target = resolve_symlinks(path)?;
    let permissions = match fs::metadata(&target) {
        Ok(metadata) => {
            // The rename needs only the folder, so check that we may write
            // the file itself. This open does not change it.
            OpenOptions::new().write(true).open(&target)?;
            Some(metadata.permissions())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let (temp_path, file) = create_temp(&target)?;
    match write_temp(file, bytes, permissions).and_then(|()| fs::rename(&temp_path, &target)) {
        Ok(()) => DiskState::of(&target, bytes),
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

fn write_temp(mut file: File, bytes: &[u8], permissions: Option<Permissions>) -> io::Result<()> {
    file.write_all(bytes)?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.sync_all()
}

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

        let state = write_atomic(&path, b"new text").unwrap();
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
        write_atomic(&path, b"x").unwrap();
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

        write_atomic(&link2, b"new").unwrap();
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

        assert!(write_atomic(&path, b"text").is_err());
        assert_eq!(files_in(dir.path()), ["folder.md"]);
    }

    #[test]
    fn write_to_a_missing_folder_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone/a.md");
        let err = write_atomic(&path, b"x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn check_disk_finds_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let state = write_atomic(&path, b"one").unwrap();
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
        let state = write_atomic(&path, b"one").unwrap();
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
}
