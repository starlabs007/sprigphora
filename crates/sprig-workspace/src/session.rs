//! The session file (F-9, F-7, TDD §12.3): the windows, tabs and recent
//! items of the last run, so that the app can restore them on the next
//! start.
//!
//! The file is app state, not user text, so the app writes it. It has a
//! version number. A file that is bad, or that has another version, gives
//! the default session (no windows, no recent items) and a log line, not a
//! crash. The write is atomic (a temporary file, then a rename).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::DiffTarget;

/// The version of the session file format. A file with another version is
/// not read: the app starts with the default session.
pub const SESSION_VERSION: u32 = 1;

/// The most recent workspaces that File ▸ Open Recent shows (#56 Q1).
pub const MAX_RECENT_WORKSPACES: usize = 10;

/// The most recent files that File ▸ Open Recent shows (#56 Q1).
pub const MAX_RECENT_FILES: usize = 10;

/// The most expanded folders of a file tree that the session keeps (#88
/// Q1). The restore reads each one at start, so the limit keeps the start
/// fast (P-1).
pub const MAX_RESTORED_FOLDERS: usize = 500;

/// The most view states of closed tabs that a window keeps (POL-07, #182
/// OQ-4): a file that opens again gets its state back. More than the ⌘⇧T
/// stack ([`MAX_CLOSED_TABS`](crate::MAX_CLOSED_TABS)), and the session
/// keeps them; the limit keeps the session file small (owner decision).
pub const MAX_VIEW_STATES: usize = 50;

/// The extension of the temporary file of an atomic write, added to the
/// file name of the session file.
const TEMP_EXTENSION: &str = "tmp";

/// All that the app restores on start.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The format version, [`SESSION_VERSION`].
    pub version: u32,
    /// The workspace windows, in the order they opened.
    pub windows: Vec<WindowSession>,
    /// The index in `windows` of the window that was active, if one was.
    pub active_window: Option<usize>,
    /// Recent workspaces and files (F-7).
    pub recent: RecentLists,
    /// The state of the workspace windows that the user closed, so that a
    /// folder that opens again comes back as it was.
    pub closed_workspaces: ClosedWorkspaces,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            version: SESSION_VERSION,
            windows: Vec::new(),
            active_window: None,
            recent: RecentLists::default(),
            closed_workspaces: ClosedWorkspaces::default(),
        }
    }
}

/// One workspace window.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSession {
    /// The window frame. `None`: the default frame.
    pub frame: Option<WindowFrame>,
    /// The workspace folder (canonical), if the window had one.
    pub root: Option<PathBuf>,
    /// Whether the left sidebar shows.
    pub sidebar_visible: bool,
    /// The editor and preview zoom, in percent (E-12).
    pub zoom_percent: Option<u16>,
    /// Split-mode scroll sync of the window (E-3). `None`: the setting.
    pub scroll_sync: Option<bool>,
    /// The tabs with a file, in tab bar order. Untitled tabs are not kept.
    pub tabs: Vec<TabSession>,
    /// The index in `tabs` of the active tab.
    pub active_tab: Option<usize>,
    /// The panel that the sidebar shows (#88 Q3). A value of the wrong
    /// type gives the default.
    #[serde(deserialize_with = "or_default")]
    pub sidebar_panel: SessionPanel,
    /// The state of the file tree (#88). A value of the wrong type gives
    /// the default (a collapsed tree); the rest of the session restores.
    #[serde(deserialize_with = "or_default")]
    pub tree: TreeSession,
    /// The query, options and filters of the Search panel (#106 Q3). The
    /// results are not kept. A value of the wrong type gives the default
    /// (an empty panel).
    #[serde(deserialize_with = "or_default")]
    pub search: SearchSession,
    /// The scroll place of the Git panel (#124). A value of the wrong type
    /// gives the default (the top of the list).
    #[serde(deserialize_with = "or_default")]
    pub git: GitSession,
    /// The view states of the tabs that closed in this window (POL-07). A
    /// value of the wrong type gives an empty list.
    #[serde(deserialize_with = "or_default")]
    pub view_states: ViewStates,
}

/// A panel of the left sidebar. A name that this version does not know (a
/// file of a later version) gives [`SessionPanel::Files`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPanel {
    /// Workspace search (M2-02).
    Search,
    /// The Git panel (M3-04).
    Git,
    /// The file tree. Last: serde wants the `other` variant at the end.
    #[default]
    #[serde(other)]
    Files,
}

/// The Search panel of a window (#106 Q3): what the user typed and turned
/// on, not the results. A field of the wrong type is empty or off; the
/// other fields stay.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSession {
    /// The query text.
    #[serde(deserialize_with = "or_default")]
    pub query: String,
    /// Match case.
    #[serde(deserialize_with = "or_default")]
    pub case_sensitive: bool,
    /// Match whole words only.
    #[serde(deserialize_with = "or_default")]
    pub whole_word: bool,
    /// The query is a regular expression.
    #[serde(deserialize_with = "or_default")]
    pub regex: bool,
    /// The include globs.
    #[serde(deserialize_with = "or_default")]
    pub include: String,
    /// The exclude globs.
    #[serde(deserialize_with = "or_default")]
    pub exclude: String,
    /// The include and exclude fields show (#106 Q2).
    #[serde(deserialize_with = "or_default")]
    pub filters_shown: bool,
}

/// The Git panel of a window (#124): the row at the top of the list. The
/// rows come from the git status, so a row is named by its repository,
/// group and file, not by its number. A field of the wrong type is empty.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSession {
    /// The top row. `None`: the top of the list.
    #[serde(deserialize_with = "or_default")]
    pub top: Option<GitRowSession>,
    /// The commit messages that the user started and did not commit, one
    /// per repository (#149 OQ-4). An entry that is not valid is skipped;
    /// the other entries stay.
    #[serde(deserialize_with = "lenient_drafts")]
    pub drafts: Vec<CommitDraftSession>,
}

/// The commit message draft of a repository, as the user typed it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CommitDraftSession {
    /// The root of the repository.
    pub repo: PathBuf,
    /// The summary (the first line of the message).
    #[serde(default)]
    pub summary: String,
    /// The description (the lines after the blank line).
    #[serde(default)]
    pub description: String,
}

/// A list of commit drafts in which an entry that is not valid (not an
/// object, no absolute repository root, a field of the wrong type) is
/// skipped. Not a list: no drafts.
fn lenient_drafts<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<CommitDraftSession>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(|v| serde_json::from_value::<CommitDraftSession>(v.clone()).ok())
                .filter(|draft| draft.repo.is_absolute())
                .collect()
        })
        .unwrap_or_default())
}

/// A row of the Git panel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GitRowSession {
    /// The root of the repository of the row (its section).
    pub repo: PathBuf,
    /// The group of the row. `None`: the section title of the repository.
    #[serde(default)]
    pub group: Option<SessionGitGroup>,
    /// The file of the row, relative to the repository root. `None`: the
    /// title of the group.
    #[serde(default)]
    pub path: Option<PathBuf>,
}

/// A group of the Git panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionGitGroup {
    /// Merge conflicts.
    Conflicts,
    /// Staged changes.
    Staged,
    /// Changes in the work tree.
    Changes,
    /// Untracked files.
    Untracked,
}

/// The state of a file tree (#88, TDD §12.3). All paths are relative to
/// the workspace folder. The tree filter is not kept (#88 Q2).
///
/// An entry that is not valid (not a text, not a relative path below the
/// folder) is skipped when the file is read; the other entries stay. A
/// field of the wrong type is empty.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TreeSession {
    /// The expanded folders, by depth and then in tree order, at most
    /// [`MAX_RESTORED_FOLDERS`].
    #[serde(deserialize_with = "lenient_paths")]
    pub expanded: Vec<PathBuf>,
    /// The selected row.
    #[serde(deserialize_with = "lenient_path")]
    pub selected: Option<PathBuf>,
    /// The top row of the scroll place. A path, not a row number: files
    /// can be added or removed before the next start.
    #[serde(deserialize_with = "lenient_path")]
    pub top: Option<PathBuf>,
}

impl TreeSession {
    /// The state without entries that are not valid relative paths, with
    /// no folder twice, and with at most [`MAX_RESTORED_FOLDERS`] folders.
    pub fn checked(mut self) -> Self {
        // `a/./b` is `a/b`: one spelling, so that a folder is there once.
        let clean = |path: PathBuf| is_tree_path(&path).then(|| path.components().collect());
        let mut seen = std::collections::HashSet::new();
        self.expanded = std::mem::take(&mut self.expanded)
            .into_iter()
            .filter_map(clean)
            .filter(|path: &PathBuf| seen.insert(path.clone()))
            .take(MAX_RESTORED_FOLDERS)
            .collect();
        self.selected = self.selected.and_then(clean);
        self.top = self.top.and_then(clean);
        self
    }
}

/// Whether `path` is a path below a workspace folder: not empty, and only
/// names (no root, no `.` or `..`).
pub fn is_tree_path(path: &Path) -> bool {
    path.components().next().is_some()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// A value that is the default if it has the wrong type: a bad value of
/// the tree state must not lose the whole session (#88).
fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// A list of paths in which an entry that is not a text is skipped. Not a
/// list: no paths.
fn lenient_paths<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<PathBuf>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(|v| v.as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default())
}

/// A path that is `None` if it is not a text.
fn lenient_path<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<PathBuf>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value.as_str().map(PathBuf::from))
}

/// The position and size of a window, in points, and its state.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct WindowFrame {
    /// Normal, zoomed (maximized) or full screen.
    pub state: FrameState,
    /// Left edge of the normal frame.
    pub x: f32,
    /// Top edge of the normal frame.
    pub y: f32,
    /// Width of the normal frame.
    pub width: f32,
    /// Height of the normal frame.
    pub height: f32,
}

impl WindowFrame {
    /// Whether the frame has a usable size (positive and finite).
    pub fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width > 0.
            && self.height > 0.
    }
}

/// The state of a window frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameState {
    /// A normal window.
    #[default]
    Normal,
    /// Zoomed to fill the screen (the green button with ⌥).
    Maximized,
    /// Full screen.
    FullScreen,
}

/// One tab: its file and how it shows.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TabSession {
    /// The file.
    pub path: PathBuf,
    /// The view mode.
    #[serde(default)]
    pub mode: SessionMode,
    /// The layout of the vertical split. `None`: the default.
    #[serde(default)]
    pub vertical: Option<SessionSplit>,
    /// The layout of the horizontal split. `None`: the default.
    #[serde(default)]
    pub horizontal: Option<SessionSplit>,
    /// The scroll position of the preview.
    #[serde(default)]
    pub preview_top: PreviewTop,
    /// The editor cursor and scroll, if the tab had an editor.
    #[serde(default)]
    pub editor: Option<EditorSession>,
    /// `Some` for a diff tab (#126 Q4): what it compares and its layout.
    /// The view fields above are then not used.
    #[serde(default)]
    pub diff: Option<DiffSession>,
}

impl TabSession {
    /// Whether this is the entry of the file at `path` (the same path or
    /// the same file on disk): of its document tab if `target` is `None`,
    /// else of its diff tab with `target`.
    pub fn is_for(&self, path: &Path, target: Option<DiffTarget>) -> bool {
        self.diff.map(|diff| diff.target) == target && crate::same_file(&self.path, path)
    }
}

/// A diff tab (G-7, G-8).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DiffSession {
    /// The versions that the tab compares.
    pub target: DiffTarget,
    /// The layout of the tab.
    #[serde(default)]
    pub layout: SessionDiffLayout,
}

/// The layout of a diff tab. The default is only for a file with no
/// layout; a new diff tab takes the `diff.layout` setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionDiffLayout {
    /// Two columns (G-7).
    #[default]
    SideBySide,
    /// One column (G-8).
    Inline,
}

/// A view mode (E-1 to E-2a, E-1a).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    /// Preview only.
    #[default]
    Read,
    /// Editor and preview side by side.
    SplitVertical,
    /// Editor and preview one above the other.
    SplitHorizontal,
    /// Editor only.
    Source,
}

/// Size and side order of one split direction (E-2b, E-2c).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct SessionSplit {
    /// Part of the width or height that the editor has, from 0 to 1.
    pub editor_fraction: f32,
    /// Whether the editor is left or on top.
    pub editor_first: bool,
}

impl SessionSplit {
    /// The split with its fraction held from 0 to 1. `None` if the fraction
    /// is not a number.
    pub fn checked(self) -> Option<Self> {
        self.editor_fraction.is_finite().then(|| Self {
            editor_fraction: self.editor_fraction.clamp(0., 1.),
            ..self
        })
    }
}

/// The scroll position of the preview: a block and the points from its
/// top.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct PreviewTop {
    /// The index of the top block.
    pub item: usize,
    /// The points of that block above the top of the pane.
    pub offset: f32,
}

/// Cursor and scroll position of the editor.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct EditorSession {
    /// Start of the selection, a byte offset.
    pub selection_start: usize,
    /// End of the selection, a byte offset (equal to the start: the
    /// cursor).
    pub selection_end: usize,
    /// The vertical scroll offset, in points (0 or less).
    pub scroll_y: f64,
}

/// Recent workspaces and files (F-7), the most recent first.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentLists {
    /// Workspace folders, at most [`MAX_RECENT_WORKSPACES`].
    pub workspaces: Vec<PathBuf>,
    /// Files, at most [`MAX_RECENT_FILES`].
    pub files: Vec<PathBuf>,
}

impl RecentLists {
    /// Put `path` first in the workspace list. Returns `true` if the list
    /// changed.
    pub fn add_workspace(&mut self, path: PathBuf) -> bool {
        add_first(&mut self.workspaces, path, MAX_RECENT_WORKSPACES)
    }

    /// Put `path` first in the file list. Returns `true` if the list
    /// changed.
    pub fn add_file(&mut self, path: PathBuf) -> bool {
        add_first(&mut self.files, path, MAX_RECENT_FILES)
    }

    /// Remove `path` from both lists (it cannot open). Returns `true` if a
    /// list changed.
    pub fn remove(&mut self, path: &Path) -> bool {
        let before = self.workspaces.len() + self.files.len();
        self.workspaces.retain(|p| p != path);
        self.files.retain(|p| p != path);
        before != self.workspaces.len() + self.files.len()
    }

    /// Whether both lists are empty.
    pub fn is_empty(&self) -> bool {
        self.workspaces.is_empty() && self.files.is_empty()
    }

    /// Hold each list to its maximum (a file from another version).
    fn truncate(&mut self) {
        self.workspaces.truncate(MAX_RECENT_WORKSPACES);
        self.files.truncate(MAX_RECENT_FILES);
    }
}

/// The view states of closed tabs of a window (POL-07), the most recent
/// first: at most one for each file and diff, and [`MAX_VIEW_STATES`] in
/// all. A file that opens again in a new tab takes its state.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ViewStates(Vec<TabSession>);

impl ViewStates {
    /// Keep the state of a tab that closed. It replaces the state of the
    /// same file (or the same diff of it) that was kept before.
    pub fn remember(&mut self, tab: TabSession) {
        let target = tab.diff.map(|diff| diff.target);
        if let Some(ix) = self.position(&tab.path, target) {
            self.0.remove(ix);
        }
        self.0.insert(0, tab);
        self.0.truncate(MAX_VIEW_STATES);
    }

    /// Take the kept state of the file at `path`: the state of its document
    /// tab if `target` is `None`, else of its diff tab with `target`.
    pub fn take(&mut self, path: &Path, target: Option<DiffTarget>) -> Option<TabSession> {
        let ix = self.position(path, target)?;
        Some(self.0.remove(ix))
    }

    /// The kept states, the most recent first.
    pub fn tabs(&self) -> &[TabSession] {
        &self.0
    }

    fn truncate(&mut self) {
        self.0.truncate(MAX_VIEW_STATES);
    }

    /// The index of the state of `path` with `target`. The same path
    /// first, then the same file on disk (as [`crate::WorkspaceState::find_path`]).
    fn position(&self, path: &Path, target: Option<DiffTarget>) -> Option<usize> {
        let find = |same: fn(&Path, &Path) -> bool| {
            self.0
                .iter()
                .position(|tab| tab.diff.map(|diff| diff.target) == target && same(&tab.path, path))
        };
        find(|a, b| a == b).or_else(|| find(crate::same_file))
    }
}

/// The state of closed workspace windows, the most recent first, at most
/// one for each folder and [`MAX_RECENT_WORKSPACES`] in all.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClosedWorkspaces(Vec<WindowSession>);

impl ClosedWorkspaces {
    /// Keep the state of a window that closed. A window with no folder is
    /// not kept.
    pub fn remember(&mut self, window: WindowSession) {
        let Some(root) = window.root.clone() else {
            return;
        };
        self.0.retain(|w| w.root.as_ref() != Some(&root));
        self.0.insert(0, window);
        self.0.truncate(MAX_RECENT_WORKSPACES);
    }

    /// Take the state of the folder `root`, if it is kept.
    pub fn take(&mut self, root: &Path) -> Option<WindowSession> {
        let ix = self
            .0
            .iter()
            .position(|w| w.root.as_deref() == Some(root))?;
        Some(self.0.remove(ix))
    }

    /// The kept states, the most recent first.
    pub fn windows(&self) -> &[WindowSession] {
        &self.0
    }

    fn truncate(&mut self) {
        self.0.truncate(MAX_RECENT_WORKSPACES);
    }
}

fn add_first(list: &mut Vec<PathBuf>, path: PathBuf, max: usize) -> bool {
    if list.first() == Some(&path) {
        return false;
    }
    list.retain(|p| *p != path);
    list.insert(0, path);
    list.truncate(max);
    true
}

/// Why the session file was not used.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The file cannot be read.
    #[error("cannot read the session file: {0}")]
    Read(#[from] io::Error),
    /// The file is not valid JSON of the session format.
    #[error("the session file is not valid: {0}")]
    Parse(#[from] serde_json::Error),
    /// The file has another format version.
    #[error("the session file has version {found}, not {SESSION_VERSION}")]
    Version {
        /// The version in the file.
        found: u32,
    },
}

/// Read the session file at `path`. No file gives `Ok(None)`.
pub fn read_session(path: &Path) -> Result<Option<Session>, SessionError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    parse_session(&text).map(Some)
}

/// Parse the text of a session file.
pub fn parse_session(text: &str) -> Result<Session, SessionError> {
    #[derive(Deserialize)]
    struct Versioned {
        version: u32,
    }
    let Versioned { version } = serde_json::from_str(text)?;
    if version != SESSION_VERSION {
        return Err(SessionError::Version { found: version });
    }
    let mut session: Session = serde_json::from_str(text)?;
    session.recent.truncate();
    session.closed_workspaces.truncate();
    for window in session
        .windows
        .iter_mut()
        .chain(session.closed_workspaces.0.iter_mut())
    {
        window.view_states.truncate();
    }
    Ok(session)
}

/// Read the session file at `path`. A missing, bad or old file gives the
/// default session; a bad or old file also gives a log line.
pub fn load_session(path: &Path) -> Session {
    match read_session(path) {
        Ok(session) => session.unwrap_or_default(),
        Err(err) => {
            tracing::warn!(path = %path.display(), "{err}; the app starts with no session");
            Session::default()
        }
    }
}

/// The text of a session file.
pub fn session_text(session: &Session) -> String {
    // A session of plain data always serializes.
    serde_json::to_string_pretty(session).unwrap_or_default()
}

/// Write `text` to `path` atomically: to a temporary file in the same
/// folder, then a rename. The folder is made if it does not exist.
pub fn write_session_text(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".");
    temp.push(TEMP_EXTENSION);
    let temp = PathBuf::from(temp);
    fs::write(&temp, text)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Session {
        Session {
            version: SESSION_VERSION,
            windows: vec![WindowSession {
                frame: Some(WindowFrame {
                    state: FrameState::Normal,
                    x: 10.,
                    y: 20.,
                    width: 900.,
                    height: 600.,
                }),
                root: Some(PathBuf::from("/tmp/work")),
                sidebar_visible: false,
                zoom_percent: Some(120),
                scroll_sync: Some(false),
                tabs: vec![
                    TabSession {
                        path: PathBuf::from("/tmp/work/a.md"),
                        mode: SessionMode::SplitHorizontal,
                        vertical: Some(SessionSplit {
                            editor_fraction: 0.4,
                            editor_first: false,
                        }),
                        horizontal: None,
                        preview_top: PreviewTop {
                            item: 3,
                            offset: 12.5,
                        },
                        editor: Some(EditorSession {
                            selection_start: 5,
                            selection_end: 9,
                            scroll_y: -40.,
                        }),
                        diff: None,
                    },
                    TabSession {
                        path: PathBuf::from("/tmp/other/b.md"),
                        mode: SessionMode::Source,
                        vertical: None,
                        horizontal: None,
                        preview_top: PreviewTop::default(),
                        editor: None,
                        diff: None,
                    },
                    TabSession {
                        path: PathBuf::from("/tmp/work/a.md"),
                        mode: SessionMode::Read,
                        vertical: None,
                        horizontal: None,
                        preview_top: PreviewTop::default(),
                        editor: None,
                        diff: Some(DiffSession {
                            target: DiffTarget::HeadToIndex,
                            layout: SessionDiffLayout::Inline,
                        }),
                    },
                ],
                active_tab: Some(1),
                sidebar_panel: SessionPanel::Search,
                tree: TreeSession {
                    expanded: vec![PathBuf::from("docs"), PathBuf::from("docs/api")],
                    selected: Some(PathBuf::from("docs/api/a.md")),
                    top: Some(PathBuf::from("docs")),
                },
                search: SearchSession {
                    query: "fn \\w+".into(),
                    case_sensitive: true,
                    whole_word: false,
                    regex: true,
                    include: "*.md".into(),
                    exclude: "target/".into(),
                    filters_shown: true,
                },
                git: GitSession {
                    top: Some(GitRowSession {
                        repo: PathBuf::from("/tmp/work"),
                        group: Some(SessionGitGroup::Staged),
                        path: None,
                    }),
                    drafts: vec![CommitDraftSession {
                        repo: PathBuf::from("/tmp/work"),
                        summary: "Draft".into(),
                        description: "Body".into(),
                    }],
                },
                view_states: ViewStates(vec![view_state("/tmp/work/c.md", None)]),
            }],
            active_window: Some(0),
            recent: RecentLists {
                workspaces: vec![PathBuf::from("/tmp/work")],
                files: vec![PathBuf::from("/tmp/work/a.md")],
            },
            closed_workspaces: ClosedWorkspaces(vec![WindowSession {
                root: Some(PathBuf::from("/tmp/closed")),
                ..WindowSession::default()
            }]),
        }
    }

    #[test]
    fn session_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("session.json");
        let session = sample();
        write_session_text(&path, &session_text(&session)).unwrap();
        assert_eq!(read_session(&path).unwrap(), Some(session));
        // No temporary file is left.
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("session.json")]);
    }

    #[test]
    fn missing_file_gives_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        assert_eq!(read_session(&path).unwrap(), None);
        assert_eq!(load_session(&path), Session::default());
    }

    #[test]
    fn bad_file_gives_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        for text in ["", "{", "[1, 2]", "{\"version\": \"one\"}", "\u{0}\u{1}"] {
            fs::write(&path, text).unwrap();
            assert!(read_session(&path).is_err(), "{text:?}");
            assert_eq!(load_session(&path), Session::default());
        }
    }

    #[test]
    fn other_version_gives_the_default() {
        let text = session_text(&Session {
            version: SESSION_VERSION + 1,
            ..sample()
        });
        assert!(matches!(
            parse_session(&text),
            Err(SessionError::Version { found }) if found == SESSION_VERSION + 1
        ));
    }

    #[test]
    fn diff_tab_text() {
        let tab: TabSession = serde_json::from_str(
            r#"{"path": "/w/a.md", "diff": {"target": "index_to_working_tree"}}"#,
        )
        .unwrap();
        assert_eq!(
            tab.diff,
            Some(DiffSession {
                target: DiffTarget::IndexToWorkingTree,
                layout: SessionDiffLayout::SideBySide,
            })
        );
        // A tab of an older file has no `diff`: a document tab.
        let tab: TabSession = serde_json::from_str(r#"{"path": "/w/a.md"}"#).unwrap();
        assert_eq!(tab.diff, None);
    }

    #[test]
    fn wrong_field_type_gives_an_error() {
        let text = r#"{"version": 1, "windows": [{"tabs": "no"}]}"#;
        assert!(matches!(parse_session(text), Err(SessionError::Parse(_))));
    }

    #[test]
    fn last_split_of_an_older_file_is_ignored() {
        // Files before #172 have `last_split` (the title bar "Split"
        // button went to it). It has no use now; the file still loads.
        let text = r#"{"version": 1, "windows": [{"tabs": [
            {"path": "/a.md", "mode": "split_horizontal", "last_split": "split_horizontal"}
        ]}]}"#;
        let session = parse_session(text).unwrap();
        assert_eq!(
            session.windows[0].tabs[0].mode,
            SessionMode::SplitHorizontal
        );
    }

    #[test]
    fn missing_fields_take_defaults() {
        let text = r#"{"version": 1, "windows": [{"tabs": [{"path": "/a.md"}]}]}"#;
        let session = parse_session(text).unwrap();
        let tab = &session.windows[0].tabs[0];
        assert_eq!(tab.mode, SessionMode::Read);
        assert_eq!(tab.editor, None);
        assert!(session.recent.is_empty());
    }

    #[test]
    fn recent_lists_put_the_newest_first() {
        let mut recent = RecentLists::default();
        let path = |n: usize| PathBuf::from(format!("/f{n}.md"));
        for n in 0..MAX_RECENT_FILES + 3 {
            assert!(recent.add_file(path(n)));
        }
        assert_eq!(recent.files.len(), MAX_RECENT_FILES);
        assert_eq!(recent.files[0], path(MAX_RECENT_FILES + 2));
        // Again: moves to the top, no duplicate.
        assert!(recent.add_file(path(5)));
        assert_eq!(recent.files[0], path(5));
        assert_eq!(recent.files.iter().filter(|p| **p == path(5)).count(), 1);
        assert!(!recent.add_file(path(5)));

        assert!(recent.add_workspace(PathBuf::from("/w")));
        assert!(recent.remove(Path::new("/w")));
        assert!(!recent.remove(Path::new("/w")));
        assert!(recent.workspaces.is_empty());
    }

    #[test]
    fn long_recent_lists_are_cut() {
        let mut session = sample();
        session.recent.files = (0..MAX_RECENT_FILES * 2)
            .map(|n| PathBuf::from(format!("/f{n}")))
            .collect();
        let parsed = parse_session(&session_text(&session)).unwrap();
        assert_eq!(parsed.recent.files.len(), MAX_RECENT_FILES);
    }

    #[test]
    fn closed_workspaces_keep_one_state_per_folder() {
        let window = |root: &str, zoom: u16| WindowSession {
            root: Some(PathBuf::from(root)),
            zoom_percent: Some(zoom),
            ..WindowSession::default()
        };
        let mut closed = ClosedWorkspaces::default();
        closed.remember(WindowSession::default());
        assert!(closed.windows().is_empty(), "no folder: not kept");
        closed.remember(window("/a", 100));
        closed.remember(window("/b", 100));
        closed.remember(window("/a", 120));
        assert_eq!(closed.windows().len(), 2);
        assert_eq!(closed.windows()[0], window("/a", 120));
        assert_eq!(closed.take(Path::new("/a")), Some(window("/a", 120)));
        assert_eq!(closed.take(Path::new("/a")), None);
        for n in 0..MAX_RECENT_WORKSPACES + 2 {
            closed.remember(window(&format!("/w{n}"), 100));
        }
        assert_eq!(closed.windows().len(), MAX_RECENT_WORKSPACES);
    }

    fn view_state(path: &str, target: Option<DiffTarget>) -> TabSession {
        TabSession {
            path: PathBuf::from(path),
            mode: SessionMode::SplitVertical,
            vertical: None,
            horizontal: None,
            preview_top: PreviewTop::default(),
            editor: Some(EditorSession {
                selection_start: 3,
                selection_end: 3,
                scroll_y: -20.,
            }),
            diff: target.map(|target| DiffSession {
                target,
                layout: SessionDiffLayout::Inline,
            }),
        }
    }

    #[test]
    fn view_states_keep_one_state_per_file_and_diff() {
        let mut states = ViewStates::default();
        let diff = Some(DiffTarget::HeadToIndex);
        states.remember(view_state("/a.md", None));
        states.remember(view_state("/a.md", diff));
        states.remember(view_state("/b.md", None));
        let mut newer = view_state("/a.md", None);
        newer.mode = SessionMode::Source;
        states.remember(newer.clone());
        assert_eq!(states.tabs().len(), 3);
        assert_eq!(states.tabs()[0], newer);
        // A document open takes the document state, not the diff state.
        assert_eq!(states.take(Path::new("/a.md"), None), Some(newer));
        assert_eq!(states.take(Path::new("/a.md"), None), None);
        assert_eq!(
            states.take(Path::new("/a.md"), diff),
            Some(view_state("/a.md", diff))
        );
        assert_eq!(states.tabs(), [view_state("/b.md", None)]);
    }

    #[test]
    fn view_states_keep_the_last_fifty() {
        let mut states = ViewStates::default();
        for n in 0..MAX_VIEW_STATES + 2 {
            states.remember(view_state(&format!("/f{n}.md"), None));
        }
        assert_eq!(states.tabs().len(), MAX_VIEW_STATES);
        let newest = format!("/f{}.md", MAX_VIEW_STATES + 1);
        assert_eq!(states.tabs()[0].path, PathBuf::from(newest));
        assert_eq!(states.take(Path::new("/f0.md"), None), None);
        assert_eq!(states.take(Path::new("/f1.md"), None), None);
    }

    #[test]
    fn view_states_of_a_file_are_cut_and_a_bad_value_is_empty() {
        let entries: Vec<String> = (0..MAX_VIEW_STATES + 2)
            .map(|n| format!(r#"{{"path": "/f{n}.md"}}"#))
            .collect();
        let text = format!(
            r#"{{"version": 1, "windows": [{{"view_states": [{}]}}, {{"view_states": 5}}]}}"#,
            entries.join(",")
        );
        let session = parse_session(&text).unwrap();
        assert_eq!(session.windows[0].view_states.tabs().len(), MAX_VIEW_STATES);
        assert_eq!(session.windows[1].view_states, ViewStates::default());
    }

    #[test]
    fn bad_tree_entries_are_skipped() {
        let text = r#"{"version": 1, "windows": [{
            "sidebar_panel": "outline",
            "tree": {"expanded": ["a", 5, "/abs", "../up", "", "a/./b", "a", "c/d"],
                     "selected": 3, "top": ".."}}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.sidebar_panel, SessionPanel::Files);
        assert_eq!(window.tree.selected, None);
        let tree = window.tree.clone().checked();
        assert_eq!(
            tree.expanded,
            ["a", "a/b", "c/d"].map(PathBuf::from).to_vec(),
            "`a/./b` is read as `a/b`; the second `a` goes"
        );
        assert_eq!(tree.top, None);
    }

    #[test]
    fn a_tree_value_of_the_wrong_type_gives_the_default() {
        for (field, value) in [
            ("sidebar_panel", "5"),
            ("sidebar_panel", "[\"files\"]"),
            ("tree", "\"x\""),
            ("tree", "[1]"),
            ("tree", "{\"expanded\": \"x\", \"selected\": \"a.md\"}"),
        ] {
            let text = format!(
                r#"{{"version": 1, "windows": [{{"root": "/w", "zoom_percent": 120, "{field}": {value}}}]}}"#
            );
            let session = parse_session(&text).unwrap_or_else(|e| panic!("{field}: {value}: {e}"));
            let window = &session.windows[0];
            assert_eq!(window.zoom_percent, Some(120), "the rest stays");
            assert_eq!(window.sidebar_panel, SessionPanel::Files);
            assert!(window.tree.expanded.is_empty(), "{field}: {value}");
        }
        // Only the bad field is empty: the selection of the last case stays.
        let text = r#"{"version": 1, "windows": [{"tree": {"expanded": 3, "selected": "a.md"}}]}"#;
        let tree = &parse_session(text).unwrap().windows[0].tree;
        assert_eq!(tree.selected, Some(PathBuf::from("a.md")));
    }

    #[test]
    fn the_folder_list_is_held_to_the_limit() {
        let tree = TreeSession {
            expanded: (0..MAX_RESTORED_FOLDERS + 10)
                .map(|n| PathBuf::from(format!("f{n}")))
                .collect(),
            ..TreeSession::default()
        }
        .checked();
        assert_eq!(tree.expanded.len(), MAX_RESTORED_FOLDERS);
        assert_eq!(tree.expanded[0], PathBuf::from("f0"));
    }

    #[test]
    fn a_window_of_an_older_file_has_no_tree_state() {
        let text = r#"{"version": 1, "windows": [{"root": "/w"}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.tree, TreeSession::default());
        assert_eq!(window.sidebar_panel, SessionPanel::Files);
    }

    #[test]
    fn a_window_of_an_older_file_has_an_empty_search_panel() {
        let text = r#"{"version": 1, "windows": [{"root": "/w", "sidebar_panel": "search"}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.sidebar_panel, SessionPanel::Search);
        assert_eq!(window.search, SearchSession::default());
    }

    #[test]
    fn a_search_field_of_the_wrong_type_is_empty_and_the_rest_stays() {
        let text = r#"{"version": 1, "windows": [{"root": "/w", "search":
            {"query": 5, "regex": true, "include": ["x"], "exclude": "target/"}}]}"#;
        let search = &parse_session(text).unwrap().windows[0].search;
        assert_eq!(
            *search,
            SearchSession {
                regex: true,
                exclude: "target/".into(),
                ..SearchSession::default()
            }
        );
        let text =
            r#"{"version": 1, "windows": [{"root": "/w", "zoom_percent": 90, "search": "x"}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.search, SearchSession::default());
        assert_eq!(window.zoom_percent, Some(90));
    }

    #[test]
    fn the_git_panel_and_its_top_row_round_trip() {
        let text = r#"{"version": 1, "windows": [{"root": "/w", "sidebar_panel": "git",
            "git": {"top": {"repo": "/w", "group": "changes", "path": "docs/a.md"}}}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.sidebar_panel, SessionPanel::Git);
        let top = GitRowSession {
            repo: PathBuf::from("/w"),
            group: Some(SessionGitGroup::Changes),
            path: Some(PathBuf::from("docs/a.md")),
        };
        assert_eq!(window.git.top, Some(top));
        let again = parse_session(&session_text(&parse_session(text).unwrap())).unwrap();
        assert_eq!(again.windows[0].git, window.git);
    }

    #[test]
    fn a_git_top_row_of_the_wrong_type_is_the_top_of_the_list() {
        let text = r#"{"version": 1, "windows": [{"root": "/w", "zoom_percent": 90,
            "git": {"top": {"repo": "/w", "group": "other"}}}]}"#;
        let window = &parse_session(text).unwrap().windows[0];
        assert_eq!(window.git, GitSession::default());
        assert_eq!(window.zoom_percent, Some(90));
        let text = r#"{"version": 1, "windows": [{"root": "/w", "git": 3}]}"#;
        assert_eq!(
            parse_session(text).unwrap().windows[0].git,
            GitSession::default()
        );
    }

    #[test]
    fn commit_drafts_round_trip_and_bad_entries_are_skipped() {
        // `r##`: the description has `"#`.
        let text = r##"{"version": 1, "windows": [{"root": "/w", "git": {"drafts": [
            {"repo": "/w", "summary": "Fix ü", "description": "# kept\nline"},
            {"repo": "relative", "summary": "x"},
            {"repo": "/w/sub", "summary": 3},
            "text",
            {"repo": "/w/other"}]}}]}"##;
        let git = &parse_session(text).unwrap().windows[0].git;
        assert_eq!(
            git.drafts,
            vec![
                CommitDraftSession {
                    repo: PathBuf::from("/w"),
                    summary: "Fix ü".into(),
                    description: "# kept\nline".into(),
                },
                CommitDraftSession {
                    repo: PathBuf::from("/w/other"),
                    summary: String::new(),
                    description: String::new(),
                },
            ]
        );
        let again = parse_session(&session_text(&parse_session(text).unwrap())).unwrap();
        assert_eq!(&again.windows[0].git, git);
        let text = r#"{"version": 1, "windows": [{"root": "/w", "git": {"drafts": 3}}]}"#;
        assert!(
            parse_session(text).unwrap().windows[0]
                .git
                .drafts
                .is_empty()
        );
    }

    #[test]
    fn frame_and_split_checks() {
        let frame = sample().windows[0].frame.unwrap();
        assert!(frame.is_valid());
        assert!(!WindowFrame { width: 0., ..frame }.is_valid());
        let split = SessionSplit {
            editor_fraction: 3.,
            editor_first: true,
        };
        assert_eq!(split.checked().unwrap().editor_fraction, 1.);
        let nan = SessionSplit {
            editor_fraction: f32::NAN,
            editor_first: true,
        };
        assert_eq!(nan.checked(), None);
    }
}
