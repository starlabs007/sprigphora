//! Load a file for the preview: read, decode and parse on the background
//! executor (TDD §5.3, §6.3), so the UI thread never waits on the disk.

use std::path::{Path, PathBuf};

use gpui::SharedString;
use sprig_document::{LoadError, ReadOnlyReason};

use super::PreviewDoc;
use crate::strings;

/// A file, loaded for the preview.
#[derive(Debug)]
pub struct LoadedFile {
    /// The file.
    pub path: PathBuf,
    /// The preview model. Empty if the file cannot be shown.
    pub doc: PreviewDoc,
    /// A notice for the user: the file is read-only, or cannot be opened.
    pub notice: Option<SharedString>,
}

/// Read, decode and parse the file at `path`. Blocks on file I/O: call it
/// on the background executor. It only reads (F-11).
///
/// `root` is the workspace folder, for links that start with `/`.
/// `version` is the document version for the parse (TDD §6.3).
pub fn load_file(path: PathBuf, root: Option<&Path>, version: u64) -> LoadedFile {
    let (doc, notice) = match sprig_document::load(&path) {
        Ok(decoded) => {
            let md = sprig_markdown::parse(&decoded.text, version);
            let dir = path.parent().unwrap_or(Path::new(""));
            let notice = decoded.read_only().map(|reason| match reason {
                ReadOnlyReason::MixedLineEndings => strings::READ_ONLY_MIXED_LINE_ENDINGS.into(),
            });
            (PreviewDoc::new(&md, &decoded.text, dir, root), notice)
        }
        Err(LoadError::NotUtf8) => (
            PreviewDoc::default(),
            Some(strings::READ_ONLY_ENCODING.into()),
        ),
        Err(err @ LoadError::Io(_)) => {
            tracing::warn!("open {path:?}: {err}");
            let notice = strings::file_open_failed(&err.to_string());
            (PreviewDoc::default(), Some(notice.into()))
        }
    };
    LoadedFile { path, doc, notice }
}
