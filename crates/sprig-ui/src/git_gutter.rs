//! Git gutter marks of the editor (G-4, TDD §9.6).
//!
//! [`GitGutter`] (one per document view, made when the window gives the
//! view its [`GitStore`]) shows the added, modified and deleted lines of a
//! tracked file in the gutter strip and on the scrollbar. Only a view with
//! an editor has marks: Read mode makes no editor.
//!
//! The base is the file in the index, or in `HEAD` if the index does not
//! have it (#125 Q1). It is read again when the status of the repository
//! changes (a stage, a commit, a checkout): the store makes a new status
//! `Arc` only for a status that is not equal to the last one (P-8).
//!
//! Each diff runs on the background executor, 300 ms after the last edit.
//! A result for an older text is dropped. The editor moves the marks with
//! each edit until the next diff.
//!
//! The gutter only reads: the blobs come from `git cat-file` (F-11).
//! [`GitGutter::hunk_at_line`] gives the base lines of one hunk, so that
//! the document view can put them back in the editor (G-14, #152): that is
//! an edit of the buffer, which the user saves.

use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui::{App, AppContext as _, Context, Entity, Hsla, Subscription, Task, WeakEntity};
use gpui_base::input::{
    GutterDecoration, GutterDecorationCollection, OverviewRulerDecoration,
    OverviewRulerDecorationCollection, OverviewRulerLane,
};
use gpui_component::input::EditorState;
use ropey::{LineType, Rope};
use sprig_diff::{GutterMark, Hunk, LineDiff, Lines, MarkKind};
use sprig_git::{BlobRev, EntryKind, GitError, RepoId, RepoStatus};
use sprig_settings::{BYTES_PER_MB, LargeFileSettings};
use sprig_theme::GitColor;

use crate::{
    git_store::{Git, GitStore, GitStoreEvent},
    settings::SettingsStore,
    theme::{ThemeStore, hsla},
};

/// Time from the last edit to the diff (TDD §9.6).
pub const GUTTER_DIFF_DEBOUNCE: Duration = Duration::from_millis(300);

/// About how many scrollbar marks the gutter sets at most. The editor
/// draws one quad per scrollbar mark in each frame, and merges only
/// touching marks of one color: 5,000 mixed marks cost 32 ms per frame,
/// 400 cost 0.45 ms (spike S-03, TDD §9.6).
pub const GUTTER_RULER_BUCKETS: usize = 400;

/// The colors of the three mark kinds, from the theme.
#[derive(Clone, Copy, Debug)]
struct MarkColors {
    added: Hsla,
    modified: Hsla,
    deleted: Hsla,
}

impl MarkColors {
    fn of_theme(cx: &App) -> Self {
        let theme = ThemeStore::global(cx).theme();
        Self {
            added: hsla(theme.git(GitColor::GutterAdded)),
            modified: hsla(theme.git(GitColor::GutterModified)),
            deleted: hsla(theme.git(GitColor::GutterDeleted)),
        }
    }

    fn of(&self, kind: MarkKind) -> Hsla {
        match kind {
            MarkKind::Added => self.added,
            MarkKind::Modified => self.modified,
            MarkKind::Deleted => self.deleted,
        }
    }
}

/// The two collections of the editor: they exist while the file has a
/// base, so the gutter strip is kept and text does not move when marks
/// come.
struct Collections {
    gutter: GutterDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
}

impl Collections {
    fn dispose(&self, cx: &mut App) {
        self.gutter.dispose(cx);
        self.ruler.dispose(cx);
    }

    fn clear(&self, cx: &mut App) {
        self.gutter.clear(cx);
        self.ruler.clear(cx);
    }
}

/// A changed block of the editor text against the base (G-14): what a
/// click on its gutter mark shows, and what Revert puts back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GutterHunk {
    /// The kind of its mark.
    pub kind: MarkKind,
    /// The editor lines of the hunk. Empty for [`MarkKind::Deleted`]:
    /// then `lines.start` is the line below the removed lines.
    pub lines: Range<usize>,
    /// The byte range of [`Self::lines`] in the editor text.
    pub range: Range<usize>,
    /// The base lines of the hunk, with their `"\n"`: the text that
    /// Revert puts in place of [`Self::range`]. Empty for
    /// [`MarkKind::Added`].
    pub old_text: String,
}

/// The marks of one diff, made on the background executor.
struct DiffResult {
    marks: Vec<(MarkKind, Range<usize>)>,
    /// The line hunks of the diff, for [`GitGutter::hunk_at_line`].
    hunks: Vec<Hunk>,
    gutter: Vec<GutterDecoration>,
    ruler: Vec<OverviewRulerDecoration>,
}

/// The result of a base read.
enum BaseRead {
    /// The base text.
    Base(Arc<str>),
    /// The file has no base: untracked, ignored, or over the size limit.
    None,
    /// git failed (logged). The marks stay; the next status or git folder
    /// change reads again.
    Failed,
}

/// The git gutter marks of one document view (G-4).
pub struct GitGutter {
    store: Entity<GitStore>,
    editor: Option<WeakEntity<EditorState>>,
    /// The file of the editor text. `None`: untitled, no marks.
    path: Option<PathBuf>,
    /// The editor text at the last change.
    text: Rope,
    /// +1 for each new text: a diff of an older text is dropped.
    version: u64,
    /// The repository and status that the base was read for. A new status
    /// `Arc`, or a change in the git folder of the repository
    /// ([`GitStoreEvent::BaseChanged`]), reads the base again.
    read_for: Option<(RepoId, Arc<RepoStatus>)>,
    /// The editor shows (not Read mode). A hidden editor reads no base and
    /// runs no diff; when it shows again, both run.
    shown: bool,
    /// `large_files.plain_source_mb` at the last base read: only a change
    /// of it reads the base again on a settings change.
    limit_mb: u32,
    /// The text that the marks compare against. `None`: no repository,
    /// untracked or ignored file, or a file over the size limit.
    base: Option<Arc<str>>,
    collections: Option<Collections>,
    /// The kind and byte range of each mark of the last diff (tests).
    marks: Vec<(MarkKind, Range<usize>)>,
    /// The line hunks of the last diff, and the text version they are
    /// for: a hunk lookup for an older text diffs again.
    hunks: Vec<Hunk>,
    hunks_version: Option<u64>,
    base_task: Option<Task<()>>,
    diff_task: Option<Task<()>>,
    /// Diffs that ended and were not dropped (tests).
    diffs_applied: usize,
    _subscriptions: Vec<Subscription>,
}

impl GitGutter {
    /// A gutter with no editor and no file yet.
    pub fn new(store: Entity<GitStore>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            cx.observe(&store, |this, _, cx| this.store_changed(cx)),
            cx.subscribe(&store, |this, _, event: &GitStoreEvent, cx| {
                // The index can change with an equal status (#138).
                if let GitStoreEvent::BaseChanged(id) = event
                    && this.repo(cx).as_ref() == Some(id)
                {
                    this.read_for = None;
                    this.store_changed(cx);
                }
            }),
            // New colors: set the marks again.
            cx.observe_global::<ThemeStore>(|this, cx| this.diff(Duration::ZERO, cx)),
            // A new size limit can turn the marks on or off.
            cx.observe_global::<SettingsStore>(|this, cx| {
                let limit = SettingsStore::global(cx)
                    .settings()
                    .large_files
                    .plain_source_mb;
                if limit != this.limit_mb {
                    this.limit_mb = limit;
                    this.read_for = None;
                    this.store_changed(cx);
                }
            }),
        ];
        let limit_mb = SettingsStore::global(cx)
            .settings()
            .large_files
            .plain_source_mb;
        Self {
            store,
            editor: None,
            path: None,
            text: Rope::new(),
            version: 0,
            read_for: None,
            shown: true,
            limit_mb,
            base: None,
            collections: None,
            marks: Vec::new(),
            hunks: Vec::new(),
            hunks_version: None,
            base_task: None,
            diff_task: None,
            diffs_applied: 0,
            _subscriptions: subscriptions,
        }
    }

    /// The editor of the view, with its text and the file of that text.
    pub fn set_editor(
        &mut self,
        editor: &Entity<EditorState>,
        path: Option<PathBuf>,
        text: Rope,
        cx: &mut Context<Self>,
    ) {
        if let Some(collections) = self.collections.take() {
            collections.dispose(cx);
        }
        self.editor = Some(editor.downgrade());
        self.set_file(path, text, cx);
    }

    /// The editor has a new text (a load, a reload, a new document) or the
    /// file got a new path (Save As).
    pub fn set_file(&mut self, path: Option<PathBuf>, text: Rope, cx: &mut Context<Self>) {
        self.text = text;
        self.version += 1;
        self.diff_task = None;
        // The old marks are for the old text: the editor cannot move them
        // over a new text. Keep the strip until the new base is known.
        self.marks.clear();
        if let Some(collections) = &self.collections {
            collections.clear(cx);
        }
        if self.path != path {
            self.path = path;
            self.read_for = None;
            self.base_task = None;
            self.base = None;
        }
        if self.path.is_none() {
            self.no_base(cx);
            return;
        }
        self.store_changed(cx);
        // The base did not change (a reload): diff the new text now.
        self.diff(Duration::ZERO, cx);
    }

    /// The user changed the text: diff after the debounce.
    pub fn text_changed(&mut self, text: Rope, cx: &mut Context<Self>) {
        self.text = text;
        self.version += 1;
        self.diff(GUTTER_DIFF_DEBOUNCE, cx);
    }

    /// Whether the editor shows. A hidden editor (Read mode) reads no base
    /// and runs no diff; when it shows again, the base is read again and
    /// the text diffed.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.shown == shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.store_changed(cx);
            self.diff(Duration::ZERO, cx);
        } else {
            self.diff_task = None;
            self.base_task = None;
            // A base change while hidden is not seen: read again on show.
            self.read_for = None;
        }
    }

    /// Whether the editor has the gutter collections (its strip shows).
    pub fn has_collections(&self) -> bool {
        self.collections.is_some()
    }

    /// The kind and byte range of each mark of the last diff, as set.
    pub fn marks(&self) -> &[(MarkKind, Range<usize>)] {
        &self.marks
    }

    /// The hunk at editor line `line` (G-14): the hunk whose lines hold
    /// it, else a deleted hunk at that line or just below it (the mark of
    /// removed lines is drawn on the line boundary). `None` with no base,
    /// a hidden editor, a text over the size limit, or no hunk there.
    ///
    /// The hunks of the last diff are used if they are for the text of
    /// now; else (in the debounce) the text is diffed here, on the UI
    /// thread, so that a revert never uses old byte ranges.
    pub fn hunk_at_line(&self, line: usize, cx: &App) -> Option<GutterHunk> {
        let base = self.base.as_deref().filter(|_| self.shown)?;
        let fresh;
        let hunks: &[Hunk] = if self.hunks_version == Some(self.version) {
            &self.hunks
        } else {
            let limits = SettingsStore::global(cx).settings().large_files;
            if limits.plain_source(self.text.len() as u64) {
                return None;
            }
            fresh = LineDiff::new(base, &self.text.to_string()).hunks().to_vec();
            &fresh
        };
        let hunk = find_hunk(hunks, line)?;
        let start = line_start(&self.text, hunk.new.start);
        let end = line_start(&self.text, hunk.new.end);
        let old = Lines::new(base).byte_range(hunk.old.clone());
        Some(GutterHunk {
            kind: mark_kind(hunk),
            lines: hunk.new.clone(),
            range: start..end,
            old_text: base[old].to_owned(),
        })
    }

    /// The byte ranges of the gutter marks as the editor has them now: it
    /// moves them with each edit.
    pub fn editor_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.collections
            .as_ref()
            .map(|collections| collections.gutter.get_ranges(cx))
            .unwrap_or_default()
    }

    /// The number of scrollbar marks as the editor has them now.
    pub fn ruler_len(&self, cx: &App) -> usize {
        self.collections
            .as_ref()
            .map_or(0, |collections| collections.ruler.get_ranges(cx).len())
    }

    /// The text that the marks compare against (tests).
    pub fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// Diffs that ended and set marks (tests).
    pub fn diffs_applied(&self) -> usize {
        self.diffs_applied
    }

    /// The repository of the file, if the store knows its status.
    fn repo(&self, cx: &App) -> Option<RepoId> {
        let path = self.path.as_deref()?;
        Some(self.store.read(cx).file_status(path)?.0)
    }

    /// The store changed: read the base again if the repository of the
    /// file has a new status.
    fn store_changed(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(_), true) = (self.path.clone(), &self.editor, self.shown) else {
            return;
        };
        let Some((repo, status)) = self.store.read(cx).file_status(&path) else {
            // No repository holds the file, or its status is not known
            // yet (a new status notifies again).
            self.read_for = None;
            self.base_task = None;
            self.no_base(cx);
            return;
        };
        if self
            .read_for
            .as_ref()
            .is_some_and(|(id, old)| *id == repo && Arc::ptr_eq(old, &status))
        {
            return;
        }
        let Some(backend) = Git::get(cx) else {
            self.no_base(cx);
            return;
        };
        self.read_for = Some((repo.clone(), status.clone()));
        let limits = SettingsStore::global(cx).settings().large_files;
        let read =
            cx.background_spawn(async move { read_base(&*backend, &repo, &status, &path, limits) });
        self.base_task = Some(cx.spawn(async move |this, cx| {
            let base = read.await;
            let _ = this.update(cx, |this, cx| {
                this.base_task = None;
                this.base_read(base, cx);
            });
        }));
    }

    fn base_read(&mut self, base: BaseRead, cx: &mut Context<Self>) {
        let base = match base {
            BaseRead::Base(base) => base,
            BaseRead::None => {
                self.no_base(cx);
                return;
            }
            BaseRead::Failed => {
                // Read again at the next notify or git folder change.
                self.read_for = None;
                return;
            }
        };
        if self.base.as_ref() == Some(&base) && self.collections.is_some() {
            return;
        }
        self.base = Some(base);
        // The hunks of the last diff are for the old base: until the next
        // diff, a hunk lookup diffs again (#162 review).
        self.hunks_version = None;
        if self.collections.is_none() {
            let Some(editor) = self.editor.as_ref().and_then(WeakEntity::upgrade) else {
                return;
            };
            self.collections = Some(editor.update(cx, |editor, cx| Collections {
                gutter: editor.create_gutter_decorations_collection(Vec::new(), cx),
                ruler: editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
            }));
        }
        self.diff(Duration::ZERO, cx);
    }

    /// The file has no base: no marks and no strip.
    fn no_base(&mut self, cx: &mut Context<Self>) {
        self.base = None;
        self.diff_task = None;
        self.marks.clear();
        self.hunks.clear();
        self.hunks_version = None;
        if let Some(collections) = self.collections.take() {
            collections.dispose(cx);
        }
    }

    /// Diff the text against the base after `debounce`, on the background
    /// executor. A new call drops the waiting or running one.
    fn diff(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        let (Some(base), Some(_), true) = (self.base.clone(), &self.collections, self.shown) else {
            return;
        };
        let version = self.version;
        let text = self.text.clone();
        let colors = MarkColors::of_theme(cx);
        let limits = SettingsStore::global(cx).settings().large_files;
        self.diff_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(debounce).await;
            let result = cx
                .background_spawn(async move { diff(&base, &text, colors, limits) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A result for an older text is dropped: its byte ranges
                // are not the ranges of the editor text.
                if this.version != version {
                    return;
                }
                this.diff_task = None;
                let Some(collections) = &this.collections else {
                    return;
                };
                collections.gutter.set(result.gutter, cx);
                collections.ruler.set(result.ruler, cx);
                this.marks = result.marks;
                this.hunks = result.hunks;
                this.hunks_version = Some(version);
                this.diffs_applied += 1;
            });
        }));
    }
}

/// The base of the file at `path`: the index version, else the `HEAD`
/// version (#125 Q1), decoded as the editor text is. No base for an
/// untracked or ignored file, or a file over `large_files.plain_source_mb`
/// (#125 Q2).
fn read_base(
    backend: &dyn sprig_git::GitBackend,
    repo: &RepoId,
    status: &RepoStatus,
    path: &Path,
    limits: LargeFileSettings,
) -> BaseRead {
    let Some(relative) = relative_path(repo.root(), path) else {
        return BaseRead::None;
    };
    let untracked = status
        .entries
        .iter()
        .any(|entry| entry.path == relative && entry.kind == EntryKind::Untracked);
    if untracked {
        return BaseRead::None;
    }
    let max_bytes = u64::from(limits.plain_source_mb) * BYTES_PER_MB;
    let read = |rev| match backend.blob(repo, rev, &relative, max_bytes) {
        Ok(bytes) => Ok(bytes),
        Err(GitError::TooLarge { .. }) => Ok(None),
        Err(err) => {
            tracing::warn!(path = %path.display(), "git gutter: {err}");
            Err(())
        }
    };
    let bytes = match read(BlobRev::Index) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => match read(BlobRev::Head) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return BaseRead::None,
            Err(()) => return BaseRead::Failed,
        },
        Err(()) => return BaseRead::Failed,
    };
    BaseRead::Base(sprig_document::decode(&bytes).text.into())
}

/// `path` relative to the repository `root`. git gives the real path of
/// the root, and the path of a tab can go through a symbolic link (#135):
/// then the real path of the file is used.
pub(crate) fn relative_path(root: &Path, path: &Path) -> Option<PathBuf> {
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.to_path_buf());
    }
    let real = fs::canonicalize(path).ok()?;
    real.strip_prefix(root).ok().map(Path::to_path_buf)
}

/// The hunk at editor line `line`: see [`GitGutter::hunk_at_line`]. Hunks
/// do not touch, so a line is in at most one hunk, and a line next to a
/// deleted mark is in no other hunk.
fn find_hunk(hunks: &[Hunk], line: usize) -> Option<&Hunk> {
    hunks
        .iter()
        .find(|hunk| hunk.new.contains(&line))
        .or_else(|| {
            let deleted = |at: usize| {
                hunks
                    .iter()
                    .find(move |hunk| hunk.new.is_empty() && hunk.new.start == at)
            };
            deleted(line).or_else(|| deleted(line + 1))
        })
}

/// The mark kind of `hunk` (as [`LineDiff::gutter_marks`]).
fn mark_kind(hunk: &Hunk) -> MarkKind {
    if hunk.old.is_empty() {
        MarkKind::Added
    } else if hunk.new.is_empty() {
        MarkKind::Deleted
    } else {
        MarkKind::Modified
    }
}

/// The byte offset where line `line` of `text` starts; the text length for
/// a line past the last one. The editor text has only `"\n"` line endings
/// (`sprig_document::decode`), as the line split of the diff.
fn line_start(text: &Rope, line: usize) -> usize {
    if line >= text.len_lines(LineType::LF) {
        text.len()
    } else {
        text.line_to_byte_idx(line, LineType::LF)
    }
}

/// The marks of `text` against `base`, as gutter and scrollbar marks of
/// the editor. A text over the size limit has no marks.
fn diff(base: &str, text: &Rope, colors: MarkColors, limits: LargeFileSettings) -> DiffResult {
    if limits.plain_source(text.len() as u64) {
        return DiffResult {
            marks: Vec::new(),
            hunks: Vec::new(),
            gutter: Vec::new(),
            ruler: Vec::new(),
        };
    }
    let text = text.to_string();
    let line_diff = LineDiff::new(base, &text);
    let marks = line_diff.gutter_marks();
    let lines = Lines::new(&text);
    let ruler = ruler_marks(&marks, lines.len())
        .into_iter()
        .map(|(kind, range)| {
            OverviewRulerDecoration::new(lines.byte_range(range))
                .with_color(colors.of(kind))
                .with_lane(OverviewRulerLane::Left)
        })
        .collect();
    let marks: Vec<(MarkKind, Range<usize>)> = marks
        .into_iter()
        .map(|mark| (mark.kind, lines.byte_range(mark.lines)))
        .collect();
    let gutter = marks
        .iter()
        .map(|(kind, range)| GutterDecoration::new(range.clone()).with_color(colors.of(*kind)))
        .collect();
    DiffResult {
        marks,
        hunks: line_diff.hunks().to_vec(),
        gutter,
        ruler,
    }
}

/// The scrollbar marks: the marks in one bucket of `line_count /
/// GUTTER_RULER_BUCKETS` lines become one mark over their lines, with the
/// strongest kind (deleted, then modified, then added). So there are at
/// most about [`GUTTER_RULER_BUCKETS`] marks (TDD §9.6).
fn ruler_marks(marks: &[GutterMark], line_count: usize) -> Vec<(MarkKind, Range<usize>)> {
    let size = line_count.max(1).div_ceil(GUTTER_RULER_BUCKETS).max(1);
    let rank = |kind: MarkKind| match kind {
        MarkKind::Added => 0,
        MarkKind::Modified => 1,
        MarkKind::Deleted => 2,
    };
    let mut out: Vec<(usize, MarkKind, Range<usize>)> = Vec::new();
    for mark in marks {
        let bucket = mark.lines.start / size;
        match out.last_mut() {
            Some((last, kind, lines)) if *last == bucket => {
                lines.end = lines.end.max(mark.lines.end);
                if rank(mark.kind) > rank(*kind) {
                    *kind = mark.kind;
                }
            }
            _ => out.push((bucket, mark.kind, mark.lines.clone())),
        }
    }
    out.into_iter()
        .map(|(_, kind, lines)| (kind, lines))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(kind: MarkKind, lines: Range<usize>) -> GutterMark {
        GutterMark { kind, lines }
    }

    #[test]
    fn few_marks_keep_one_ruler_mark_each() {
        let marks = [
            mark(MarkKind::Added, 0..1),
            mark(MarkKind::Modified, 3..4),
            mark(MarkKind::Deleted, 7..7),
        ];
        assert_eq!(
            ruler_marks(&marks, 10),
            vec![
                (MarkKind::Added, 0..1),
                (MarkKind::Modified, 3..4),
                (MarkKind::Deleted, 7..7),
            ]
        );
    }

    #[test]
    fn many_marks_are_bucketed_and_the_strongest_kind_wins() {
        let line_count = 100_000;
        let marks: Vec<GutterMark> = (0..5_000)
            .map(|ix| {
                let kind = match ix % 3 {
                    0 => MarkKind::Added,
                    1 => MarkKind::Modified,
                    _ => MarkKind::Deleted,
                };
                let start = ix * 20;
                let end = if kind == MarkKind::Deleted {
                    start
                } else {
                    start + 1
                };
                mark(kind, start..end)
            })
            .collect();
        let ruler = ruler_marks(&marks, line_count);
        assert!(ruler.len() <= GUTTER_RULER_BUCKETS, "{}", ruler.len());
        // Each bucket of 250 lines has 13 marks of all kinds.
        assert!(ruler.iter().all(|(kind, _)| *kind == MarkKind::Deleted));
        assert_eq!(ruler[0].1, 0..241);
    }

    fn hunk(old: Range<usize>, new: Range<usize>) -> Hunk {
        Hunk { old, new }
    }

    #[test]
    fn a_line_finds_its_hunk_or_a_deleted_mark_next_to_it() {
        let hunks = [
            hunk(0..0, 0..2),
            hunk(3..5, 4..4),
            hunk(6..7, 6..8),
            hunk(9..10, 10..10),
        ];
        assert_eq!(find_hunk(&hunks, 1), Some(&hunks[0]), "in an added hunk");
        assert_eq!(find_hunk(&hunks, 2), None, "an equal line");
        // The mark of removed lines is on the boundary above line 4.
        assert_eq!(find_hunk(&hunks, 3), Some(&hunks[1]), "above the mark");
        assert_eq!(find_hunk(&hunks, 4), Some(&hunks[1]), "below the mark");
        assert_eq!(find_hunk(&hunks, 7), Some(&hunks[2]), "in a modified hunk");
        // Below the last line (the text has 10 lines).
        assert_eq!(find_hunk(&hunks, 9), Some(&hunks[3]));
    }

    #[test]
    fn a_line_start_past_the_end_is_the_text_length() {
        let text = Rope::from("a\nbc\n");
        assert_eq!(line_start(&text, 1), 2);
        assert_eq!(line_start(&text, 2), 5);
        assert_eq!(line_start(&text, 9), 5);
        let text = Rope::from("a\nbc");
        assert_eq!(line_start(&text, 2), 4);
    }

    #[test]
    fn a_relative_path_goes_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("a.md"), "a\n").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&repo, &link).unwrap();
        assert_eq!(
            relative_path(&repo, &repo.join("a.md")),
            Some(PathBuf::from("a.md"))
        );
        assert_eq!(
            relative_path(&repo, &link.join("a.md")),
            Some(PathBuf::from("a.md"))
        );
        assert_eq!(relative_path(&repo, &root.join("b.md")), None);
    }

    #[test]
    fn the_diff_gives_byte_ranges_of_the_text() {
        let colors = MarkColors {
            added: Hsla::default(),
            modified: Hsla::default(),
            deleted: Hsla::default(),
        };
        let text = Rope::from("a\nX\nc\nnew\nd\n");
        let result = diff(
            "a\nb\nc\nd\ne\n",
            &text,
            colors,
            LargeFileSettings::default(),
        );
        assert_eq!(
            result.marks,
            vec![
                (MarkKind::Modified, 2..4),
                (MarkKind::Added, 6..10),
                (MarkKind::Deleted, 12..12),
            ]
        );
        assert_eq!(result.gutter.len(), 3);
        assert_eq!(result.ruler.len(), 3);
    }

    #[test]
    fn a_text_over_the_limit_has_no_marks() {
        let colors = MarkColors {
            added: Hsla::default(),
            modified: Hsla::default(),
            deleted: Hsla::default(),
        };
        let limits = LargeFileSettings {
            plain_source_mb: 1,
            ..LargeFileSettings::default()
        };
        let text = Rope::from("x\n".repeat(BYTES_PER_MB as usize));
        assert!(diff("", &text, colors, limits).marks.is_empty());
    }
}
