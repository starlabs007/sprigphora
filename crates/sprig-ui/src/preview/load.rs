//! Load a file for the preview: read, decode and parse on the background
//! executor (TDD §5.3, §6.3), so the UI thread never waits on the disk.

use std::path::{Path, PathBuf};

use gpui::SharedString;
use sprig_document::{Document, LoadError, ReadOnlyReason};

use super::PreviewDoc;
use crate::strings;

/// A file, loaded for the preview and the editor.
#[derive(Debug)]
pub struct LoadedFile {
    /// The file.
    pub path: PathBuf,
    /// The document, with `"\n"` line endings only (C-7). `None` if the
    /// file cannot be read.
    pub document: Option<Document>,
    /// The preview model. Empty if the file cannot be read, or if the
    /// parse was skipped (see [`Self::parsed`]).
    pub doc: PreviewDoc,
    /// Whether `doc` is the parse of the document. `false` for a large
    /// file that opens with no preview (#74): it is parsed after it shows.
    pub parsed: bool,
    /// A notice for the user: the file is read-only, or cannot be opened.
    pub notice: Option<SharedString>,
    /// The file is not text (F-3): it does not open, and the view shows
    /// its own notice.
    pub binary: bool,
}

/// The notice of a read-only document (C-5, F-10).
pub fn read_only_notice(reason: ReadOnlyReason) -> SharedString {
    match reason {
        ReadOnlyReason::MixedLineEndings => strings::READ_ONLY_MIXED_LINE_ENDINGS.into(),
        ReadOnlyReason::Encoding(name) => strings::read_only_encoding(name).into(),
        ReadOnlyReason::NoWritePermission => strings::READ_ONLY_NO_WRITE_PERMISSION.into(),
    }
}

/// Read, decode and parse the file at `path`. Blocks on file I/O: call it
/// on the background executor. It only reads (F-11).
///
/// `root` is the workspace folder, for links that start with `/`.
/// `version` is the document version for the parse (TDD §6.3).
///
/// `skip_parse` gets the text size in bytes; if it returns `true`, the
/// preview parse is not done here (#74), so a large file that opens in
/// Source mode shows sooner.
pub fn load_file(
    path: PathBuf,
    root: Option<&Path>,
    version: u64,
    skip_parse: impl FnOnce(u64) -> bool,
) -> LoadedFile {
    match sprig_document::load(&path) {
        Ok(document) => {
            let parsed = !skip_parse(document.text().len() as u64);
            let doc = if parsed {
                parse_preview(&document.text().to_string(), version, &path, root)
            } else {
                PreviewDoc::default()
            };
            LoadedFile {
                path,
                notice: document.read_only().map(read_only_notice),
                document: Some(document),
                doc,
                parsed,
                binary: false,
            }
        }
        Err(LoadError::Binary) => LoadedFile {
            path,
            document: None,
            doc: PreviewDoc::default(),
            parsed: true,
            notice: None,
            binary: true,
        },
        Err(err) => {
            tracing::warn!("open {path:?}: {err}");
            LoadedFile {
                path,
                document: None,
                doc: PreviewDoc::default(),
                parsed: true,
                notice: Some(strings::file_open_failed(&err.to_string()).into()),
                binary: false,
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
