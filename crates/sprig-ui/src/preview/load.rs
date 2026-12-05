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
    /// The text, with `"\n"` line endings only (C-7). `None` if the file
    /// cannot be shown.
    pub text: Option<String>,
    /// Whether the text must not be edited (C-5, F-10).
    pub read_only: bool,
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
    match sprig_document::load(&path) {
        Ok(decoded) => {
            let doc = parse_preview(&decoded.text, version, &path, root);
            let reason = decoded.read_only();
            let notice = reason.map(|reason| match reason {
                ReadOnlyReason::MixedLineEndings => strings::READ_ONLY_MIXED_LINE_ENDINGS.into(),
            });
            LoadedFile {
                path,
                read_only: reason.is_some(),
                text: Some(decoded.text),
                doc,
                notice,
            }
        }
        Err(err) => {
            let notice = match &err {
                LoadError::NotUtf8 => SharedString::from(strings::READ_ONLY_ENCODING),
                LoadError::Io(_) => {
                    tracing::warn!("open {path:?}: {err}");
                    strings::file_open_failed(&err.to_string()).into()
                }
            };
            LoadedFile {
                path,
                text: None,
                read_only: true,
                doc: PreviewDoc::default(),
                notice: Some(notice),
            }
        }
    }
}

/// Parse `text`, the text of the file at `path`, into a preview model.
/// CPU work only (about 3 ms for 100 KB): call it on the background
/// executor. The editor calls it for each new snapshot (E-4, TDD §6.3).
pub fn parse_preview(text: &str, version: u64, path: &Path, root: Option<&Path>) -> PreviewDoc {
    let md = sprig_markdown::parse(text, version);
    let dir = path.parent().unwrap_or(Path::new(""));
    PreviewDoc::new(&md, text, dir, root)
}
