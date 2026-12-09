//! The diff view (G-7, G-8, G-10, TDD §9.5): a read-only tab that shows two
//! versions of a file, side by side or inline, with word-level changes.
//!
//! [`DiffView`] reads both versions ([`DiffSide`]) on the background
//! executor: `HEAD` and the index with `git cat-file`, the working tree from
//! the buffer of a tab with unsaved changes ([`DiffView::set_buffer`]) or
//! else from disk, and the disk side of Compare (F-5) from disk. Then it
//! computes the line diff, the rows of both layouts and the word diffs
//! ([`DiffModel`]), also on the background executor.
//!
//! All rows have one height and no soft wrap, so the rows are a gpui
//! `uniform_list` (P-4). The text of both sides scrolls left and right
//! together with one offset ([`DiffView::scroll_x`]), with a horizontal
//! scrollbar ([`TextScroll`]).
//!
//! The view only reads (F-11): no write to disk or to git.

use std::{
    cell::Cell,
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, Font, HighlightStyle, Hsla, InteractiveElement as _, IntoElement, IsZero as _,
    ParentElement as _, Pixels, Point, Render, ScrollEvent, ScrollStrategy, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task, TextRun,
    UniformListScrollHandle, Window, canvas, div, font, point, prelude::FluentBuilder as _, px,
    size, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::{ScrollableElement as _, ScrollbarHandle},
    v_flex,
};
use ropey::Rope;
use sprig_diff::{InlineRow, LineDiff, Lines, SideRow, WordDiffs};
use sprig_document::ByteFormat;
use sprig_git::{BlobRev, GitBackend, GitError, RepoId, RepoStatus};
use sprig_settings::{BYTES_PER_MB, DiffLayout};
use sprig_theme::DiffColor;
use sprig_workspace::{DiffSide, DiffTarget};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use crate::{
    actions::ToggleDiffLayout,
    assets::icons,
    document_view::{encoding_label, line_ending_label},
    git_gutter::{GUTTER_DIFF_DEBOUNCE, relative_path},
    git_store::{Git, GitStore, GitStoreEvent},
    layout,
    settings::SettingsStore,
    strings,
    theme::{ThemeStore, hsla},
    zoom::Zoom,
};

/// Key context of the diff view.
pub const KEY_CONTEXT: &str = "DiffView";

/// A version larger than this (in MB) shows a message, not a diff. The
/// same limit as the workspace search (20 MB): the line diff of 5 MB takes
/// 27 ms (TDD §9.5), so 20 MB stays well under a second on the background
/// executor, and both texts stay in memory.
pub const DIFF_MAX_MB: u64 = 20;

/// Key context of the window while a diff tab is the active tab: ⌘E then
/// toggles the layout, also when the focus is in the sidebar.
pub const TAB_KEY_CONTEXT: &str = "DiffTab";

/// The lines with the most columns that the view lays out with the text
/// system to find the widest line in pixels. The column count only ranks
/// the lines: a fallback font (CJK, emoji) has other widths.
pub const DIFF_WIDTH_SAMPLE_LINES: usize = 16;

/// Time from the last edit of the buffer to the new diff: the same as the
/// gutter marks (#126, TDD §9.6), so both update together.
pub const DIFF_UPDATE_DEBOUNCE: Duration = GUTTER_DIFF_DEBOUNCE;

/// A tab in a line shows as this many spaces: the rows are one line each,
/// and the text system draws no tab stops.
pub const DIFF_TAB_WIDTH: usize = 4;

/// A row shows at most this many chars of its line. gpui shapes the whole
/// text of each visible row in each frame, so a line of some MB would make
/// scrolling slow (P-4). Word marks past it do not show.
pub const DIFF_MAX_SHOWN_LINE_CHARS: usize = 10_000;

/// A version of the file, as read for the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideText {
    /// The text, decoded as the editor text is (all line endings `"\n"`).
    Text(String),
    /// This version has no such file (for example the index of an
    /// untracked file): the diff uses an empty text.
    Missing,
    /// The file is not text.
    Binary,
    /// The file is larger than [`DIFF_MAX_MB`].
    TooLarge,
}

/// Why a version could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// No repository holds the file, or git is off.
    NoRepository,
    /// git or the file system failed: the error text.
    Failed(String),
}

/// What the view shows.
#[derive(Clone, Debug)]
pub enum DiffContent {
    /// The versions are being read (nothing shows: a read is fast).
    Loading,
    /// No repository holds the file.
    NoRepository,
    /// git or the file system failed: the error text.
    Failed(SharedString),
    /// A version is not text.
    Binary,
    /// A version is larger than [`DIFF_MAX_MB`].
    TooLarge,
    /// Neither version has the file.
    NoFile,
    /// The two versions have the same text.
    NoChanges,
    /// Only the new version has the file, and it is empty.
    EmptyFileAdded,
    /// Only the old version has the file, and it is empty.
    EmptyFileDeleted,
    /// The rows of the diff.
    Diff(Arc<DiffModel>),
}

/// The diff of two texts with the rows of both layouts, made on the
/// background executor.
#[derive(Debug)]
pub struct DiffModel {
    old: String,
    new: String,
    /// The byte range of each old line, line ending not included.
    old_lines: Vec<Range<usize>>,
    /// The byte range of each new line, line ending not included.
    new_lines: Vec<Range<usize>>,
    side_rows: Vec<SideRow>,
    inline_rows: Vec<InlineRow>,
    words: WordDiffs,
    old_no_newline: Option<usize>,
    new_no_newline: Option<usize>,
    /// The [`DIFF_WIDTH_SAMPLE_LINES`] lines with the most columns, the
    /// widest first: the candidates for the widest line.
    wide_lines: Vec<WideLine>,
}

impl DiffModel {
    /// The diff of `old` against `new`. Word diffs only when both texts
    /// have at most `word_limit_bytes` (`large_files.plain_source_mb`,
    /// TDD §9.5).
    pub fn new(old: String, new: String, word_limit_bytes: usize) -> Self {
        let diff = LineDiff::new(&old, &new);
        let words = WordDiffs::new(&diff, &old, &new, word_limit_bytes);
        let old_lines = line_ranges(&old);
        let new_lines = line_ranges(&new);
        // The marker shows on the last line of a side with no final
        // newline, when that line is part of a change (as git does).
        let changed = |line: Option<usize>, old_side: bool| {
            line.filter(|&line| {
                diff.hunks().iter().any(|hunk| {
                    let range = if old_side { &hunk.old } else { &hunk.new };
                    range.contains(&line)
                })
            })
        };
        let old_no_newline = changed(last_line_without_newline(&old, old_lines.len()), true);
        let new_no_newline = changed(last_line_without_newline(&new, new_lines.len()), false);
        let wide_lines = wide_lines(
            [
                (&old, old_lines.as_slice(), old_no_newline),
                (&new, new_lines.as_slice(), new_no_newline),
            ],
            DIFF_WIDTH_SAMPLE_LINES,
        );
        Self {
            side_rows: diff.side_by_side(),
            inline_rows: diff.inline(),
            words,
            old_lines,
            new_lines,
            old_no_newline,
            new_no_newline,
            wide_lines,
            old,
            new,
        }
    }

    /// The rows of the side-by-side layout.
    pub fn side_rows(&self) -> &[SideRow] {
        &self.side_rows
    }

    /// The rows of the inline layout.
    pub fn inline_rows(&self) -> &[InlineRow] {
        &self.inline_rows
    }

    /// Old line `line`, line ending not included.
    pub fn old_line(&self, line: usize) -> &str {
        &self.old[self.old_lines[line].clone()]
    }

    /// New line `line`, line ending not included.
    pub fn new_line(&self, line: usize) -> &str {
        &self.new[self.new_lines[line].clone()]
    }

    /// The word marks of old line `line`, if it has a word diff.
    pub fn old_words(&self, line: usize) -> Option<&[Range<usize>]> {
        self.words.old_line(line)
    }

    /// The word marks of new line `line`, if it has a word diff.
    pub fn new_words(&self, line: usize) -> Option<&[Range<usize>]> {
        self.words.new_line(line)
    }

    /// The old line that shows the "No newline at end of file" marker.
    pub fn old_no_newline(&self) -> Option<usize> {
        self.old_no_newline
    }

    /// The candidates for the widest line, the most columns first.
    pub fn wide_lines(&self) -> &[WideLine] {
        &self.wide_lines
    }

    /// The new line that shows the "No newline at end of file" marker.
    pub fn new_no_newline(&self) -> Option<usize> {
        self.new_no_newline
    }

    /// The number of rows in `layout`.
    pub fn row_count(&self, layout: DiffLayout) -> usize {
        match layout {
            DiffLayout::SideBySide => self.side_rows.len(),
            DiffLayout::Inline => self.inline_rows.len(),
        }
    }

    /// The row in `to` that shows the line of row `row` of `from`: the
    /// same old line, else the same new line.
    pub fn row_in(&self, to: DiffLayout, from: DiffLayout, row: usize) -> usize {
        let lines = match from {
            DiffLayout::SideBySide => self
                .side_rows
                .get(row)
                .map(|row| (row.old_line(), row.new_line())),
            DiffLayout::Inline => self.inline_rows.get(row).map(|row| match *row {
                InlineRow::Equal { old, new } => (Some(old), Some(new)),
                InlineRow::Removed { old } => (Some(old), None),
                InlineRow::Added { new } => (None, Some(new)),
            }),
        };
        let Some((old, new)) = lines else {
            return 0;
        };
        let found = match to {
            DiffLayout::SideBySide => self.side_rows.iter().position(|row| {
                (old.is_some() && row.old_line() == old) || (new.is_some() && row.new_line() == new)
            }),
            DiffLayout::Inline => self.inline_rows.iter().position(|row| match *row {
                InlineRow::Equal { old: o, new: n } => old == Some(o) || new == Some(n),
                InlineRow::Removed { old: o } => old == Some(o),
                InlineRow::Added { new: n } => new == Some(n),
            }),
        };
        found.unwrap_or(0)
    }

    fn line_count(&self) -> usize {
        self.old_lines.len().max(self.new_lines.len())
    }
}

/// The byte range of each line of `text` (the split of [`Lines`]), line
/// ending not included.
fn line_ranges(text: &str) -> Vec<Range<usize>> {
    let lines = Lines::new(text);
    (0..lines.len())
        .map(|line| {
            let start = lines.byte_range(line..line + 1).start;
            start..start + lines.get(line).len()
        })
        .collect()
}

/// The last line of `text` if the text does not end with a newline.
fn last_line_without_newline(text: &str, line_count: usize) -> Option<usize> {
    (!text.is_empty() && !text.ends_with('\n')).then(|| line_count - 1)
}

/// The columns of a line as shown: tabs as [`DIFF_TAB_WIDTH`] spaces, wide
/// chars (CJK, emoji) as two, at most [`DIFF_MAX_SHOWN_LINE_CHARS`] chars.
fn shown_columns(line: &str) -> usize {
    line.chars()
        .take(DIFF_MAX_SHOWN_LINE_CHARS)
        .map(|ch| match ch {
            '\t' => DIFF_TAB_WIDTH,
            ch => ch.width().unwrap_or(0),
        })
        .sum()
}

/// The columns of the "No newline at end of file" marker with its gap.
fn no_newline_columns() -> usize {
    layout::DIFF_NO_NEWLINE_GAP_CHARS + strings::DIFF_NO_NEWLINE.width()
}

/// A line that can be the widest of a diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideLine {
    /// A line of the old side, else of the new side.
    pub old: bool,
    /// The line index.
    pub line: usize,
    /// The line has the "No newline at end of file" marker.
    pub no_newline: bool,
    /// Its columns with the marker (the rank).
    columns: usize,
}

/// One side of a diff for [`wide_lines`]: its text, its line ranges and
/// its marker line.
type SideLines<'a> = (&'a str, &'a [Range<usize>], Option<usize>);

/// The `count` lines of both sides with the most columns, the most first.
fn wide_lines(sides: [SideLines<'_>; 2], count: usize) -> Vec<WideLine> {
    let mut lines: Vec<WideLine> = sides
        .into_iter()
        .enumerate()
        .flat_map(|(side, (text, ranges, no_newline))| {
            ranges.iter().enumerate().map(move |(line, range)| {
                let no_newline = no_newline == Some(line);
                let marker = if no_newline { no_newline_columns() } else { 0 };
                WideLine {
                    old: side == 0,
                    line,
                    no_newline,
                    columns: shown_columns(&text[range.clone()]) + marker,
                }
            })
        })
        .collect();
    if lines.len() > count {
        lines.select_nth_unstable_by(count, |a, b| b.columns.cmp(&a.columns));
        lines.truncate(count);
    }
    lines.sort_by_key(|line| std::cmp::Reverse(line.columns));
    lines
}

/// The left and right scroll of the text, shared with the horizontal
/// scrollbar: the bar reads and sets the offset. The view sets the text
/// geometry when it renders, and the viewport (the rows) in prepaint
/// before the rows are laid out, so the largest scroll of a frame uses
/// the width of that frame (a resize, the first frame of a new diff).
#[derive(Clone, Default)]
pub struct TextScroll(Rc<TextScrollState>);

#[derive(Default)]
struct TextScrollState {
    /// Zero or less (as gpui).
    x: Cell<Pixels>,
    viewport: Cell<Bounds<Pixels>>,
    /// The widest line with the padding of its cell.
    content: Cell<Pixels>,
    /// The parts of the rows that are not text: line numbers, signs, the
    /// divider.
    fixed: Cell<Pixels>,
    /// Two text columns share the width (side by side).
    halves: Cell<bool>,
}

impl TextScroll {
    fn x(&self) -> Pixels {
        self.0.x.get()
    }

    /// Set the offset, kept in its range. Whether it changed.
    fn set_x(&self, x: Pixels) -> bool {
        let x = x.max(-self.max()).min(Pixels::ZERO);
        let changed = x != self.0.x.get();
        self.0.x.set(x);
        changed
    }

    /// The largest left scroll: the widest line fits in a text column.
    fn max(&self) -> Pixels {
        let rest = self.0.viewport.get().size.width - self.0.fixed.get();
        let column = if self.0.halves.get() { rest / 2. } else { rest };
        (self.0.content.get() - column).max(Pixels::ZERO)
    }

    /// The text geometry of the shown diff and layout (render).
    fn set_geometry(&self, content: Pixels, fixed: Pixels, halves: bool) {
        self.0.content.set(content);
        self.0.fixed.set(fixed);
        self.0.halves.set(halves);
        self.set_x(self.x());
    }

    /// The bounds of the rows (prepaint, before the rows).
    fn set_viewport(&self, bounds: Bounds<Pixels>) {
        self.0.viewport.set(bounds);
        self.set_x(self.x());
    }
}

impl ScrollbarHandle for TextScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.viewport.get()
    }

    fn offset(&self) -> Point<Pixels> {
        point(self.x(), Pixels::ZERO)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_x(offset.x);
    }

    fn content_size(&self) -> Size<Pixels> {
        let viewport = self.0.viewport.get().size;
        size(viewport.width + self.max(), viewport.height)
    }
}

/// The content of two versions: a message, or the diff.
pub fn compute(old: SideText, new: SideText, word_limit_bytes: usize) -> DiffContent {
    let text = |side| match side {
        SideText::Text(text) => text,
        _ => String::new(),
    };
    match (old, new) {
        (SideText::Binary, _) | (_, SideText::Binary) => DiffContent::Binary,
        (SideText::TooLarge, _) | (_, SideText::TooLarge) => DiffContent::TooLarge,
        (SideText::Missing, SideText::Missing) => DiffContent::NoFile,
        (SideText::Missing, SideText::Text(new)) if new.is_empty() => DiffContent::EmptyFileAdded,
        (SideText::Text(old), SideText::Missing) if old.is_empty() => DiffContent::EmptyFileDeleted,
        (old, new) => {
            let (old, new) = (text(old), text(new));
            if old == new {
                DiffContent::NoChanges
            } else {
                DiffContent::Diff(Arc::new(DiffModel::new(old, new, word_limit_bytes)))
            }
        }
    }
}

/// Where the versions of a file are read from.
pub struct SideSource {
    /// The git backend, if git is on.
    pub backend: Option<Arc<dyn GitBackend>>,
    /// The repository of the file, if one holds it.
    pub repo: Option<RepoId>,
    /// The file.
    pub path: PathBuf,
    /// The text of a tab with unsaved changes: the working tree.
    pub buffer: Option<BufferText>,
    /// The size limit in bytes.
    pub max_bytes: u64,
}

/// The text of a tab with unsaved changes, and how a save writes it.
#[derive(Clone, Debug)]
pub struct BufferText {
    /// The text (all line endings `"\n"`).
    pub text: Rope,
    /// The line endings and BOM of the tab. A tab with unsaved changes is
    /// UTF-8: a file in another encoding opens read-only (F-10).
    pub format: ByteFormat,
}

/// The result of [`load`].
#[derive(Clone, Debug)]
pub struct Loaded {
    /// What the view shows.
    pub content: DiffContent,
    /// Compare (F-5): the file on disk has other line endings or another
    /// encoding than the tab text. The diff of the decoded text does not
    /// show this.
    pub format_note: Option<String>,
}

impl SideSource {
    /// Read version `side` (blocking: on the background executor).
    pub fn read(&self, side: DiffSide) -> Result<SideText, ReadError> {
        match side {
            DiffSide::Head => self.read_blob(BlobRev::Head),
            DiffSide::Index => self.read_blob(BlobRev::Index),
            DiffSide::WorkingTree => self.read_working_tree(),
            DiffSide::Disk => self.read_disk().map(|(text, _)| text),
        }
    }

    fn read_blob(&self, rev: BlobRev) -> Result<SideText, ReadError> {
        let (Some(backend), Some(repo)) = (&self.backend, &self.repo) else {
            return Err(ReadError::NoRepository);
        };
        let relative = relative_path(repo.root(), &self.path).ok_or(ReadError::NoRepository)?;
        match backend.blob(repo, rev, &relative, self.max_bytes) {
            Ok(Some(bytes)) => Ok(side_text(&bytes)),
            Ok(None) => Ok(SideText::Missing),
            Err(GitError::TooLarge { .. }) => Ok(SideText::TooLarge),
            Err(err) => {
                tracing::warn!(path = %self.path.display(), "diff view: {err}");
                Err(ReadError::Failed(err.to_string()))
            }
        }
    }

    fn read_working_tree(&self) -> Result<SideText, ReadError> {
        if let Some(buffer) = &self.buffer {
            return Ok(if buffer.text.len() as u64 > self.max_bytes {
                SideText::TooLarge
            } else {
                SideText::Text(buffer.text.to_string())
            });
        }
        self.read_disk().map(|(text, _)| text)
    }

    /// The file on disk, also when a tab has unsaved changes, and the
    /// labels of its line endings and encoding (for text only).
    fn read_disk(&self) -> Result<(SideText, Option<String>), ReadError> {
        let failed = |err: io::Error| {
            tracing::warn!(path = %self.path.display(), "diff view: {err}");
            ReadError::Failed(err.to_string())
        };
        match fs::metadata(&self.path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok((SideText::Missing, None));
            }
            Err(err) => return Err(failed(err)),
            Ok(meta) if meta.len() > self.max_bytes => return Ok((SideText::TooLarge, None)),
            Ok(_) => {}
        }
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok((SideText::Missing, None));
            }
            Err(err) => return Err(failed(err)),
        };
        if sprig_document::is_binary(&bytes) {
            return Ok((SideText::Binary, None));
        }
        let decoded = sprig_document::decode(&bytes);
        let format = format_label(decoded.format, decoded.encoding.map(|e| e.name()));
        Ok((SideText::Text(decoded.text), Some(format)))
    }
}

/// The bytes of a version as text, or binary.
fn side_text(bytes: &[u8]) -> SideText {
    if sprig_document::is_binary(bytes) {
        SideText::Binary
    } else {
        SideText::Text(sprig_document::decode(bytes).text)
    }
}

/// The line endings and encoding of a text, as the status bar names them.
fn format_label(format: ByteFormat, encoding: Option<&str>) -> String {
    strings::text_format(
        line_ending_label(format.line_ending),
        &encoding_label(format.bom, encoding),
    )
}

/// Read both versions of `target` and diff them (blocking).
pub fn load(source: &SideSource, target: DiffTarget, word_limit_bytes: usize) -> Loaded {
    // The disk side of Compare also gives its line endings and encoding.
    let (old, disk_format) = match target.old_side() {
        DiffSide::Disk => match source.read_disk() {
            Ok((text, format)) => (Ok(text), format),
            Err(err) => (Err(err), None),
        },
        side => (source.read(side), None),
    };
    // Only a tab with unsaved changes has a format of its own; with no
    // buffer both sides are the disk.
    let tab_format = source
        .buffer
        .as_ref()
        .map(|buffer| format_label(buffer.format, None));
    let format_note = match (disk_format, tab_format) {
        (Some(disk), Some(tab)) if disk != tab => {
            Some(strings::compare_format_differs(&disk, &tab))
        }
        _ => None,
    };
    let content = match (old, source.read(target.new_side())) {
        (Ok(old), Ok(new)) => compute(old, new, word_limit_bytes),
        (Err(ReadError::NoRepository), _) | (_, Err(ReadError::NoRepository)) => {
            DiffContent::NoRepository
        }
        (Err(ReadError::Failed(err)), _) | (_, Err(ReadError::Failed(err))) => {
            DiffContent::Failed(err.into())
        }
    };
    Loaded {
        content,
        format_note,
    }
}

/// The shown text of a line and its word marks: tabs become
/// [`DIFF_TAB_WIDTH`] spaces, and the text stops after
/// [`DIFF_MAX_SHOWN_LINE_CHARS`] chars. The marks are moved to the shown
/// text.
fn shown_line(line: &str, marks: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    if !line.contains('\t') && line.len() <= DIFF_MAX_SHOWN_LINE_CHARS {
        return (line.to_owned(), marks.to_vec());
    }
    let mut shown = String::with_capacity(line.len());
    // `at[i]`: the shown byte offset of source byte `i` (a char start).
    let mut at = vec![0; line.len() + 1];
    let mut chars = 0;
    for (ix, ch) in line.char_indices() {
        at[ix] = shown.len();
        if chars >= DIFF_MAX_SHOWN_LINE_CHARS {
            at[ix..].fill(shown.len());
            break;
        }
        if ch == '\t' {
            shown.extend(std::iter::repeat_n(' ', DIFF_TAB_WIDTH));
            chars += DIFF_TAB_WIDTH;
        } else {
            shown.push(ch);
            chars += 1;
        }
        at[ix + ch.len_utf8()] = shown.len();
    }
    let marks = marks
        .iter()
        .map(|range| at[range.start]..at[range.end])
        .filter(|range| !range.is_empty())
        .collect();
    (shown, marks)
}

/// What the view asks the workspace view to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffViewEvent {
    /// Open the file in a document tab (#126 Q1).
    OpenFile(PathBuf),
    /// The layout changed: the session must be saved.
    LayoutChanged,
}

/// The kind of one side of a row, for its colors.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CellKind {
    Equal,
    Removed,
    Added,
    Filler,
}

/// The sizes and colors of the rows, per frame.
#[derive(Clone)]
struct RowStyle {
    font_family: SharedString,
    font_size: Pixels,
    row_height: Pixels,
    char_width: Pixels,
    number_width: Pixels,
    foreground: Hsla,
    muted: Hsla,
    border: Hsla,
    added: Hsla,
    added_word: Hsla,
    removed: Hsla,
    removed_word: Hsla,
    filler: Hsla,
}

/// What the widest line was measured for: the diff and the font.
#[derive(Clone, PartialEq)]
struct WidthKey {
    /// [`DiffView::content_id`] of the diff.
    content: u64,
    font_size: Pixels,
    family: SharedString,
}

/// A diff tab (G-7, G-8).
pub struct DiffView {
    path: PathBuf,
    target: DiffTarget,
    layout: DiffLayout,
    store: Entity<GitStore>,
    /// The text of a tab of the file with unsaved changes.
    buffer: Option<BufferText>,
    /// Compare (F-5): the line endings or encoding on disk differ from the
    /// tab (see [`Loaded::format_note`]).
    format_note: Option<SharedString>,
    /// The status of the repository at the last load: a new status `Arc`
    /// loads again (a stage, a commit, a checkout).
    read_for: Option<Arc<RepoStatus>>,
    content: DiffContent,
    zoom: Zoom,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    /// The left and right scroll of the text and its scrollbar.
    text_scroll: TextScroll,
    /// The width of the widest line in pixels (marker included), and the
    /// font and size it was measured with. `None` until measured.
    widest: Option<(WidthKey, Pixels)>,
    /// Goes up with each new content: the key of [`Self::widest`].
    content_id: u64,
    /// The width of one char at the last frame.
    char_width: Pixels,
    load_task: Option<Task<()>>,
    /// Loads that ended (tests).
    loads: usize,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DiffViewEvent> for DiffView {}

impl Focusable for DiffView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffView {
    /// A diff tab of `path` with `target` and `layout`. `buffer` is the
    /// text of a tab of the file with unsaved changes (see
    /// [`Self::set_buffer`]). The versions are read at once.
    pub fn new(
        path: PathBuf,
        target: DiffTarget,
        layout: DiffLayout,
        buffer: Option<BufferText>,
        store: Entity<GitStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            // The repository of the file is found, or it has a new status.
            cx.observe(&store, |this, _, cx| this.store_changed(cx)),
            // The index or HEAD can change with an equal status (#138).
            cx.subscribe(&store, |this, store, event: &GitStoreEvent, cx| {
                if let GitStoreEvent::BaseChanged(id) = event
                    && this.target.uses_git()
                    && store
                        .read(cx)
                        .file_status(&this.path)
                        .map(|(repo, _)| repo)
                        .as_ref()
                        == Some(id)
                {
                    this.reload(cx);
                }
            }),
            cx.observe_global::<SettingsStore>(|_, cx| cx.notify()),
            cx.observe_global::<ThemeStore>(|_, cx| cx.notify()),
        ];
        let mut view = Self {
            path,
            target,
            layout,
            store,
            buffer,
            format_note: None,
            read_for: None,
            content: DiffContent::Loading,
            zoom: Zoom::default(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            text_scroll: TextScroll::default(),
            widest: None,
            content_id: 0,
            char_width: Pixels::ZERO,
            load_task: None,
            loads: 0,
            _subscriptions: subscriptions,
        };
        view.reload(cx);
        view
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The versions that the tab compares.
    pub fn target(&self) -> DiffTarget {
        self.target
    }

    /// The layout of the tab.
    pub fn layout(&self) -> DiffLayout {
        self.layout
    }

    /// What the view shows.
    pub fn content(&self) -> &DiffContent {
        &self.content
    }

    /// Compare (F-5): the note on other line endings or another encoding
    /// on disk, if they differ from the tab.
    pub fn format_note(&self) -> Option<&SharedString> {
        self.format_note.as_ref()
    }

    /// The diff, if the view shows one.
    pub fn model(&self) -> Option<&Arc<DiffModel>> {
        match &self.content {
            DiffContent::Diff(model) => Some(model),
            _ => None,
        }
    }

    /// Loads that ended (tests).
    pub fn loads(&self) -> usize {
        self.loads
    }

    /// The left and right scroll of the text, zero or less.
    pub fn scroll_x(&self) -> Pixels {
        self.text_scroll.x()
    }

    /// The file name, as the tab bar shows it.
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.to_string_lossy().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// The tooltip of the tab: the path and the two versions.
    pub fn tooltip(&self) -> String {
        let (old, new) = side_names(self.target);
        strings::diff_tab_title(&self.path.to_string_lossy(), old, new)
    }

    /// The breadcrumb title: the file name and the two versions.
    pub fn title(&self) -> String {
        let name = self.path.file_name().map_or_else(
            || self.path.to_string_lossy(),
            |name| name.to_string_lossy(),
        );
        let (old, new) = side_names(self.target);
        strings::diff_tab_title(&name, old, new)
    }

    /// Show the tab in `layout` (the setting is not changed, #126 Q2).
    pub fn set_layout(&mut self, layout: DiffLayout, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        // Keep the line at the top: the two layouts have other rows.
        let top = self
            .model()
            .map(|model| model.row_in(layout, self.layout, self.top_row()));
        self.layout = layout;
        if let Some(top) = top {
            self.scroll.scroll_to_item_strict(top, ScrollStrategy::Top);
        }
        cx.emit(DiffViewEvent::LayoutChanged);
        cx.notify();
    }

    /// Show `row` at the top of the list at the next frame.
    pub fn scroll_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item_strict(row, ScrollStrategy::Top);
        cx.notify();
    }

    /// The index of the row at the top of the list.
    pub fn top_row(&self) -> usize {
        let state = self.scroll.0.borrow();
        match &state.deferred_scroll_to_item {
            Some(deferred) if matches!(deferred.strategy, ScrollStrategy::Top) => {
                deferred.item_index
            }
            // Not `logical_scroll_top`: a uniform list keeps the bounds of
            // the shown rows only, so it gives an index in those rows.
            _ => {
                let rows = self.model().map_or(0, |m| m.row_count(self.layout));
                match state.last_item_size {
                    Some(size) if rows > 0 && !size.contents.height.is_zero() => {
                        let row_height = size.contents.height / rows as f32;
                        let top = -state.base_handle.offset().y / row_height;
                        (top.max(0.).floor() as usize).min(rows - 1)
                    }
                    _ => 0,
                }
            }
        }
    }

    fn toggle_layout(&mut self, _: &ToggleDiffLayout, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle(cx);
    }

    /// Side by side ↔ inline, in this tab only.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        let layout = match self.layout {
            DiffLayout::SideBySide => DiffLayout::Inline,
            DiffLayout::Inline => DiffLayout::SideBySide,
        };
        self.set_layout(layout, cx);
    }

    /// The zoom of the window (E-12): a multiplier on
    /// `editor.font_size`.
    pub fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if self.zoom != zoom {
            self.zoom = zoom;
            cx.notify();
        }
    }

    /// The text of a tab of the file with unsaved changes, or `None` when
    /// no such tab has changes: then the working tree is read from disk.
    /// An edit diffs again after [`DIFF_UPDATE_DEBOUNCE`]; no buffer (a
    /// save, a tab closed with no save) at once.
    pub fn set_buffer(&mut self, buffer: Option<BufferText>, cx: &mut Context<Self>) {
        let debounce = if buffer.is_some() {
            DIFF_UPDATE_DEBOUNCE
        } else {
            Duration::ZERO
        };
        self.buffer = buffer;
        if self.target.new_side() == DiffSide::WorkingTree {
            self.load(debounce, cx);
        }
    }

    /// The file changed on disk. With no buffer, the working tree is the
    /// disk: diff again. The disk side of Compare (F-5) always reads it.
    pub fn disk_changed(&mut self, cx: &mut Context<Self>) {
        let reads_disk = self.target.old_side() == DiffSide::Disk
            || (self.buffer.is_none() && self.target.new_side() == DiffSide::WorkingTree);
        if reads_disk {
            self.reload(cx);
        }
    }

    /// Whether a load waits or runs.
    pub fn is_loading(&self) -> bool {
        self.load_task.is_some()
    }

    /// The store changed: load again if the repository of the file has a
    /// new status, or was found.
    fn store_changed(&mut self, cx: &mut Context<Self>) {
        // Compare (F-5) reads no git version.
        if !self.target.uses_git() {
            return;
        }
        let status = self.store.read(cx).file_status(&self.path).map(|(_, s)| s);
        let same = match (&status, &self.read_for) {
            (Some(new), Some(old)) => Arc::ptr_eq(new, old),
            (None, None) => true,
            _ => false,
        };
        let waiting = matches!(self.content, DiffContent::Loading) && self.load_task.is_none();
        if !same || waiting {
            self.reload(cx);
        }
    }

    /// Read both versions again and diff them now. A load that waits or
    /// runs is dropped.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(Duration::ZERO, cx);
    }

    /// Read both versions and diff them after `debounce`. A load that
    /// waits or runs is dropped; the shown diff stays until the new one.
    fn load(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        let (file_status, discovering) = {
            let store = self.store.read(cx);
            (store.file_status(&self.path), store.is_discovering())
        };
        self.read_for = file_status.as_ref().map(|(_, status)| status.clone());
        let repo = file_status.map(|(repo, _)| repo);
        // A git version (HEAD or the index) needs the repository. Compare
        // (F-5) reads only the disk and the buffer.
        if repo.is_none() && self.target.uses_git() {
            // Wait for the store: it notifies when it knows the repository.
            self.load_task = None;
            self.set_content(
                if discovering {
                    DiffContent::Loading
                } else {
                    DiffContent::NoRepository
                },
                cx,
            );
            return;
        }
        let settings = SettingsStore::global(cx).settings();
        let word_limit = (u64::from(settings.large_files.plain_source_mb) * BYTES_PER_MB) as usize;
        let source = SideSource {
            backend: Git::get(cx),
            repo,
            path: self.path.clone(),
            buffer: self.buffer.clone(),
            max_bytes: DIFF_MAX_MB * BYTES_PER_MB,
        };
        let target = self.target;
        self.load_task = Some(cx.spawn(async move |this, cx| {
            if !debounce.is_zero() {
                cx.background_executor().timer(debounce).await;
            }
            let loaded = cx
                .background_spawn(async move { load(&source, target, word_limit) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.load_task = None;
                this.loads += 1;
                this.format_note = loaded.format_note.map(SharedString::from);
                this.set_content(loaded.content, cx);
            });
        }));
    }

    fn set_content(&mut self, content: DiffContent, cx: &mut Context<Self>) {
        self.content = content;
        // Measure the new diff at the next frame.
        self.content_id += 1;
        cx.notify();
    }

    /// Measure the widest line (if the diff, font or size is new) and keep
    /// the left scroll in its range: a layout, a new diff, a zoom or a new
    /// width can make the largest scroll smaller.
    fn update_text_scroll(&mut self, window: &Window, cx: &App) {
        self.measure_widest(window, cx);
        let Some(model) = self.model() else {
            return;
        };
        let number = self.number_width(model);
        let (fixed, halves) = match self.layout {
            DiffLayout::SideBySide => (number * 2. + px(layout::DIFF_DIVIDER_WIDTH), true),
            DiffLayout::Inline => (number * 2. + self.sign_width(), false),
        };
        // The padding on the left and on the right of the text.
        let padding = px(2. * layout::DIFF_CELL_PADDING_X);
        let widest = self.widest.as_ref().map_or(Pixels::ZERO, |(_, w)| *w);
        self.text_scroll
            .set_geometry(widest + padding, fixed, halves);
    }

    /// The width in pixels of the widest of the [`DiffModel::wide_lines`],
    /// laid out as the rows show them.
    fn measure_widest(&mut self, window: &Window, cx: &App) {
        let Some(model) = self.model().cloned() else {
            return;
        };
        let settings = SettingsStore::global(cx);
        let family = settings.fonts().editor.clone();
        let font_size = self.zoom.apply(px(settings.settings().editor.font_size));
        let text = window.text_system();
        let font_id = text.resolve_font(&font(family.clone()));
        self.char_width = text.ch_advance(font_id, font_size).unwrap_or(font_size);
        let key = WidthKey {
            content: self.content_id,
            font_size,
            family: family.clone(),
        };
        if self.widest.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let width = |shown: String, font: Font| {
            if shown.is_empty() {
                return Pixels::ZERO;
            }
            let run = TextRun {
                len: shown.len(),
                font,
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            text.shape_line(shown.into(), font_size, &[run], None).width
        };
        let mono = font(family);
        let marker = self.char_width * layout::DIFF_NO_NEWLINE_GAP_CHARS as f32
            + width(strings::DIFF_NO_NEWLINE.into(), mono.clone().italic());
        let widest = model
            .wide_lines()
            .iter()
            .map(|wide| {
                let line = if wide.old {
                    model.old_line(wide.line)
                } else {
                    model.new_line(wide.line)
                };
                let (shown, _) = shown_line(line, &[]);
                width(shown, mono.clone())
                    + if wide.no_newline {
                        marker
                    } else {
                        Pixels::ZERO
                    }
            })
            .max()
            .unwrap_or(Pixels::ZERO);
        self.widest = Some((key, widest));
    }

    fn open_file(&mut self, cx: &mut Context<Self>) {
        cx.emit(DiffViewEvent::OpenFile(self.path.clone()));
    }

    /// Scroll the text left or right (a trackpad swipe, or ⇧ with a
    /// mouse wheel).
    fn scroll_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height()).x;
        if delta.is_zero() {
            return;
        }
        if self.text_scroll.set_x(self.text_scroll.x() + delta) {
            cx.notify();
        }
    }

    fn number_width(&self, model: &DiffModel) -> Pixels {
        let digits = model.line_count().max(1).ilog10() as f32 + 1.;
        // The padding on the left and on the right of the number.
        self.char_width * digits + px(2. * layout::DIFF_CELL_PADDING_X)
    }

    /// The `-` / `+` column of the inline layout: one char and padding.
    fn sign_width(&self) -> Pixels {
        self.char_width + px(layout::DIFF_CELL_PADDING_X)
    }

    fn row_style(&mut self, window: &Window, cx: &App) -> RowStyle {
        let settings = SettingsStore::global(cx);
        let font_family = settings.fonts().editor.clone();
        let font_size = self.zoom.apply(px(settings.settings().editor.font_size));
        let text = window.text_system();
        let font_id = text.resolve_font(&font(font_family.clone()));
        self.char_width = text.ch_advance(font_id, font_size).unwrap_or(font_size);
        let theme = cx.theme();
        let colors = ThemeStore::global(cx).theme();
        let number_width = self.model().map_or(Pixels::ZERO, |m| self.number_width(m));
        RowStyle {
            font_family,
            font_size,
            row_height: font_size * layout::DIFF_LINE_HEIGHT_EM,
            char_width: self.char_width,
            number_width,
            foreground: theme.foreground,
            muted: theme.muted_foreground,
            border: theme.border,
            added: hsla(colors.diff(DiffColor::Added)),
            added_word: hsla(colors.diff(DiffColor::AddedWord)),
            removed: hsla(colors.diff(DiffColor::Removed)),
            removed_word: hsla(colors.diff(DiffColor::RemovedWord)),
            filler: hsla(colors.diff(DiffColor::Filler)),
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(model) = self.model().cloned() else {
            return Vec::new();
        };
        let style = self.row_style(window, cx);
        let scroll_x = self.text_scroll.x();
        range
            .map(|ix| match self.layout {
                DiffLayout::SideBySide => side_row(&model, model.side_rows[ix], &style, scroll_x),
                DiffLayout::Inline => inline_row(&model, model.inline_rows[ix], &style, scroll_x),
            })
            .collect()
    }

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout_button = |id: &'static str, icon, name: &'static str, layout: DiffLayout| {
            div().debug_selector(move || id.into()).child(
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(icon)
                    .tooltip(name)
                    .selected(self.layout == layout)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layout(layout, cx))),
            )
        };
        h_flex()
            .id("diff-header")
            .flex_none()
            .h(px(layout::DIFF_HEADER_HEIGHT))
            .px(px(layout::BAR_PADDING_X))
            .gap(px(layout::BAR_GAP))
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(div().flex_1().min_w_0().truncate().child({
                let (old, new) = side_names(self.target);
                strings::diff_sides(old, new)
            }))
            .child(layout_button(
                "diff-side-by-side",
                icons::DIFF_SIDE_BY_SIDE,
                strings::DIFF_SIDE_BY_SIDE,
                DiffLayout::SideBySide,
            ))
            .child(layout_button(
                "diff-inline",
                icons::DIFF_INLINE,
                strings::DIFF_INLINE,
                DiffLayout::Inline,
            ))
            .child(
                div().debug_selector(|| "diff-open-file".into()).child(
                    Button::new("diff-open-file")
                        .ghost()
                        .small()
                        .icon(icons::DIFF_OPEN_FILE)
                        .tooltip(strings::DIFF_OPEN_FILE)
                        .on_click(cx.listener(|this, _, _, cx| this.open_file(cx))),
                ),
            )
    }

    fn message(&self) -> Option<SharedString> {
        Some(match &self.content {
            DiffContent::Loading | DiffContent::Diff(_) => return None,
            DiffContent::NoRepository => strings::DIFF_NO_REPOSITORY.into(),
            DiffContent::Failed(err) => format!("{}\n{err}", strings::DIFF_FAILED).into(),
            DiffContent::Binary => strings::DIFF_BINARY.into(),
            DiffContent::TooLarge => strings::diff_too_large(DIFF_MAX_MB).into(),
            DiffContent::NoFile => {
                let (old, new) = side_names(self.target);
                let staged = self.target.new_side() == DiffSide::Index;
                strings::diff_no_file(old, new, staged).into()
            }
            DiffContent::NoChanges => strings::DIFF_NO_CHANGES.into(),
            DiffContent::EmptyFileAdded => strings::DIFF_EMPTY_FILE_ADDED.into(),
            DiffContent::EmptyFileDeleted => strings::DIFF_EMPTY_FILE_DELETED.into(),
        })
    }
}

/// The short word of a target after the name in the tab bar (#126: the
/// versions are in the breadcrumb and the header, so the tab stays short).
pub fn target_word(target: DiffTarget) -> &'static str {
    match target {
        DiffTarget::HeadToIndex => strings::DIFF_TAB_STAGED,
        DiffTarget::IndexToWorkingTree => strings::DIFF_TAB_UNSTAGED,
        DiffTarget::HeadToWorkingTree => strings::DIFF_TAB_HEAD,
        DiffTarget::DiskToWorkingTree => strings::DIFF_TAB_DISK,
    }
}

/// The names of the old and new versions of `target`, as the tab title and
/// the header show them. The working tree of Compare (F-5) is the text in
/// the editor.
pub fn side_names(target: DiffTarget) -> (&'static str, &'static str) {
    let new = match target {
        DiffTarget::DiskToWorkingTree => strings::DIFF_SIDE_EDITOR,
        _ => side_name(target.new_side()),
    };
    (side_name(target.old_side()), new)
}

/// The name of a version, as the tab title and the header show it.
pub fn side_name(side: DiffSide) -> &'static str {
    match side {
        DiffSide::Head => strings::DIFF_SIDE_HEAD,
        DiffSide::Index => strings::DIFF_SIDE_INDEX,
        DiffSide::WorkingTree => strings::DIFF_SIDE_WORKING_TREE,
        DiffSide::Disk => strings::DIFF_SIDE_DISK,
    }
}

/// A line number cell. `None`: an empty cell (a filler, or the other side
/// of an inline row).
fn number_cell(line: Option<usize>, style: &RowStyle) -> impl IntoElement {
    div()
        .flex_none()
        .w(style.number_width)
        .px(px(layout::DIFF_CELL_PADDING_X))
        .text_right()
        .text_color(style.muted)
        .debug_selector(|| "diff-number".into())
        .children(line.map(|line| (line + 1).to_string()))
}

/// The text cell of a line with its word marks and, if `no_newline`, the
/// marker. It scrolls left and right by `scroll_x`.
fn text_cell(
    line: Option<(&str, Option<&[Range<usize>]>)>,
    word_color: Hsla,
    no_newline: bool,
    style: &RowStyle,
    scroll_x: Pixels,
) -> impl IntoElement {
    let text = line.map(|(text, words)| {
        let (shown, marks) = shown_line(text, words.unwrap_or_default());
        let highlights: Vec<_> = marks
            .into_iter()
            .map(|range| {
                (
                    range,
                    HighlightStyle {
                        background_color: Some(word_color),
                        ..HighlightStyle::default()
                    },
                )
            })
            .collect();
        StyledText::new(shown).with_highlights(highlights)
    });
    let has_text = text.is_some();
    div()
        .when(has_text, |cell| cell.debug_selector(|| "diff-cell".into()))
        .flex_1()
        .min_w_0()
        .h_full()
        .relative()
        .overflow_hidden()
        .child(
            h_flex()
                .when(has_text, |text| text.debug_selector(|| "diff-text".into()))
                .absolute()
                .left(scroll_x)
                .h_full()
                .px(px(layout::DIFF_CELL_PADDING_X))
                .whitespace_nowrap()
                .text_color(style.foreground)
                .children(text)
                .when(no_newline, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "diff-no-newline".into())
                            .ml(style.char_width * layout::DIFF_NO_NEWLINE_GAP_CHARS as f32)
                            .text_color(style.muted)
                            .italic()
                            .child(strings::DIFF_NO_NEWLINE),
                    )
                }),
        )
}

/// The background of a side of a row.
fn cell_background(kind: CellKind, style: &RowStyle) -> Option<Hsla> {
    match kind {
        CellKind::Equal => None,
        CellKind::Removed => Some(style.removed),
        CellKind::Added => Some(style.added),
        CellKind::Filler => Some(style.filler),
    }
}

/// An empty row with the font and height of all rows.
fn row(style: &RowStyle) -> gpui::Div {
    h_flex()
        .w_full()
        .h(style.row_height)
        .flex_none()
        .font_family(style.font_family.clone())
        .text_size(style.font_size)
        .line_height(style.row_height)
}

/// A row of the side-by-side layout: old side, divider, new side.
fn side_row(model: &DiffModel, side: SideRow, style: &RowStyle, scroll_x: Pixels) -> AnyElement {
    let (old_kind, new_kind) = match side {
        SideRow::Equal { .. } => (CellKind::Equal, CellKind::Equal),
        SideRow::Changed { .. } => (CellKind::Removed, CellKind::Added),
        SideRow::Removed { .. } => (CellKind::Removed, CellKind::Filler),
        SideRow::Added { .. } => (CellKind::Filler, CellKind::Added),
    };
    let half = |line: Option<usize>, kind: CellKind, old: bool| {
        let text = line.map(|line| {
            if old {
                (model.old_line(line), model.old_words(line))
            } else {
                (model.new_line(line), model.new_words(line))
            }
        });
        let no_newline = line.is_some()
            && line
                == if old {
                    model.old_no_newline()
                } else {
                    model.new_no_newline()
                };
        let word_color = if old {
            style.removed_word
        } else {
            style.added_word
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .when_some(cell_background(kind, style), |this, color| this.bg(color))
            .child(number_cell(line, style))
            .child(text_cell(text, word_color, no_newline, style, scroll_x))
    };
    row(style)
        .child(half(side.old_line(), old_kind, true))
        .child(
            div()
                .flex_none()
                .w(px(layout::DIFF_DIVIDER_WIDTH))
                .h_full()
                .bg(style.border),
        )
        .child(half(side.new_line(), new_kind, false))
        .into_any_element()
}

/// A row of the inline layout: old and new line numbers, sign, text.
fn inline_row(
    model: &DiffModel,
    inline: InlineRow,
    style: &RowStyle,
    scroll_x: Pixels,
) -> AnyElement {
    let (old, new, kind) = match inline {
        InlineRow::Equal { old, new } => (Some(old), Some(new), CellKind::Equal),
        InlineRow::Removed { old } => (Some(old), None, CellKind::Removed),
        InlineRow::Added { new } => (None, Some(new), CellKind::Added),
    };
    let (text, word_color, no_newline, sign) = match kind {
        CellKind::Removed => {
            let line = old.unwrap_or_default();
            (
                (model.old_line(line), model.old_words(line)),
                style.removed_word,
                model.old_no_newline() == Some(line),
                Some(strings::DIFF_SIGN_REMOVED),
            )
        }
        _ => {
            let line = new.unwrap_or_default();
            (
                (model.new_line(line), model.new_words(line)),
                style.added_word,
                kind == CellKind::Added && model.new_no_newline() == Some(line),
                (kind == CellKind::Added).then_some(strings::DIFF_SIGN_ADDED),
            )
        }
    };
    row(style)
        .when_some(cell_background(kind, style), |this, color| this.bg(color))
        .child(number_cell(old, style))
        .child(number_cell(new, style))
        .child(
            div()
                .flex_none()
                .w(style.char_width + px(layout::DIFF_CELL_PADDING_X))
                .pl(px(layout::DIFF_CELL_PADDING_X))
                .text_color(style.muted)
                .children(sign),
        )
        .child(text_cell(
            Some(text),
            word_color,
            no_newline,
            style,
            scroll_x,
        ))
        .into_any_element()
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_text_scroll(window, cx);
        let theme = cx.theme();
        let message = self.message();
        let rows = self.model().map(|model| model.row_count(self.layout));
        let text_scroll = self.text_scroll.clone();
        v_flex()
            .id("diff-view")
            .debug_selector(|| "diff-view".into())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_layout))
            .size_full()
            .bg(theme.background)
            .child(self.render_header(cx))
            // A warning, as the disk bar messages.
            .when_some(self.format_note.clone(), |this, note| {
                this.child(
                    div()
                        .id("diff-format-note")
                        .debug_selector(|| "diff-format-note".into())
                        .flex_none()
                        .px(px(layout::BAR_PADDING_X))
                        .py(px(layout::FIND_BAR_PADDING_Y))
                        .border_b_1()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(theme.warning)
                        .child(note),
                )
            })
            .when_some(message, |this, message| {
                this.child(
                    div()
                        .id("diff-message")
                        .debug_selector(|| "diff-message".into())
                        .p(px(layout::DIFF_MESSAGE_PADDING))
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(message),
                )
            })
            .when_some(rows, |this, rows| {
                this.child(
                    div()
                        .id("diff-list")
                        .debug_selector(|| "diff-list".into())
                        .aria_label(strings::DIFF_LIST_LABEL)
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .on_scroll(cx.listener(Self::scroll_wheel))
                        .child(
                            canvas(
                                move |bounds, _, _| text_scroll.set_viewport(bounds),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child({
                            let mut list = uniform_list(
                                "diff-rows",
                                rows,
                                cx.processor(|this, range, window, cx| {
                                    this.render_rows(range, window, cx)
                                }),
                            )
                            .track_scroll(&self.scroll)
                            .size_full();
                            // A sideways swipe scrolls the text, not the
                            // rows (`scroll_wheel`).
                            list.style().restrict_scroll_to_axis = Some(true);
                            list
                        })
                        .vertical_scrollbar(&self.scroll)
                        .horizontal_scrollbar(&self.text_scroll),
                )
            })
    }
}

#[cfg(test)]
// One word mark is a one-range list here, not a range of numbers.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    const NO_WORD_LIMIT: usize = usize::MAX;

    fn model(old: &str, new: &str) -> Arc<DiffModel> {
        match compute(
            SideText::Text(old.into()),
            SideText::Text(new.into()),
            NO_WORD_LIMIT,
        ) {
            DiffContent::Diff(model) => model,
            other => panic!("expected a diff, got {other:?}"),
        }
    }

    #[test]
    fn messages_for_binary_large_missing_and_equal() {
        let text = || SideText::Text("a\n".into());
        let kind = |content: DiffContent| std::mem::discriminant(&content);
        assert_eq!(
            kind(compute(SideText::Binary, text(), NO_WORD_LIMIT)),
            kind(DiffContent::Binary)
        );
        assert_eq!(
            kind(compute(text(), SideText::TooLarge, NO_WORD_LIMIT)),
            kind(DiffContent::TooLarge)
        );
        assert_eq!(
            kind(compute(SideText::Missing, SideText::Missing, NO_WORD_LIMIT)),
            kind(DiffContent::NoFile)
        );
        assert_eq!(
            kind(compute(text(), text(), NO_WORD_LIMIT)),
            kind(DiffContent::NoChanges)
        );
        // A missing version is an empty text: all lines added.
        let DiffContent::Diff(model) = compute(SideText::Missing, text(), NO_WORD_LIMIT) else {
            panic!("expected a diff");
        };
        assert_eq!(model.side_rows(), [SideRow::Added { new: 0 }]);
        // An empty file with no other version: a message, not "No changes".
        let empty = || SideText::Text(String::new());
        assert_eq!(
            kind(compute(SideText::Missing, empty(), NO_WORD_LIMIT)),
            kind(DiffContent::EmptyFileAdded)
        );
        assert_eq!(
            kind(compute(empty(), SideText::Missing, NO_WORD_LIMIT)),
            kind(DiffContent::EmptyFileDeleted)
        );
        assert_eq!(
            kind(compute(empty(), empty(), NO_WORD_LIMIT)),
            kind(DiffContent::NoChanges)
        );
    }

    #[test]
    fn the_scroll_limit_follows_the_viewport_at_once() {
        let scroll = TextScroll::default();
        let bounds = |width: f32| Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(width), px(100.)),
        };
        // A 1,000 px line, 20 px of numbers, two halves.
        scroll.set_geometry(px(1_000.), px(20.), true);
        scroll.set_viewport(bounds(420.));
        // Each half: (420 - 20) / 2 = 200 px of text, so 800 px to scroll.
        scroll.set_x(px(-5_000.));
        assert_eq!(scroll.x(), px(-800.));
        // Wider: the limit and the offset change with the new width, with
        // no render between (a resize).
        scroll.set_viewport(bounds(1_020.));
        assert_eq!(scroll.x(), px(-500.));
        assert_eq!(scroll.content_size().width, px(1_020. + 500.));
        // One column (inline): all the width but the fixed part.
        scroll.set_geometry(px(1_000.), px(20.), false);
        assert_eq!(scroll.x(), px(0.));
        scroll.set_x(px(-5_000.));
        assert_eq!(scroll.x(), px(0.), "the line fits: no scroll");
    }

    #[test]
    fn wide_lines_rank_by_columns_with_wide_chars_tabs_and_the_marker() {
        // New line 0: 3 wide chars (2 columns each), a tab, one char: 11
        // columns, more than the 10 chars of old line 0.
        let model = DiffModel::new("abcdefghij\n".into(), "日本語\tx\n".into(), NO_WORD_LIMIT);
        let first = model.wide_lines()[0];
        assert_eq!((first.old, first.line, first.columns), (false, 0, 11));
        // With no final newline, the marker columns count.
        let model = DiffModel::new("a\n".into(), "日本語\tx".into(), NO_WORD_LIMIT);
        let first = model.wide_lines()[0];
        assert!(first.no_newline);
        assert_eq!(first.columns, 11 + no_newline_columns());
        // Only the lines with the most columns are kept.
        let old: String = (1..=40).map(|n| format!("{}\n", "x".repeat(n))).collect();
        let model = DiffModel::new(old, String::new(), NO_WORD_LIMIT);
        let columns: Vec<_> = model.wide_lines().iter().map(|w| w.columns).collect();
        assert_eq!(columns.len(), DIFF_WIDTH_SAMPLE_LINES);
        assert_eq!(columns[0], 40);
        assert_eq!(
            columns[DIFF_WIDTH_SAMPLE_LINES - 1],
            40 - DIFF_WIDTH_SAMPLE_LINES + 1
        );
    }

    #[test]
    fn rows_lines_and_words() {
        let model = model("a\nold word\nc\n", "a\nnew word\nc\nd\n");
        assert_eq!(
            model.side_rows(),
            [
                SideRow::Equal { old: 0, new: 0 },
                SideRow::Changed { old: 1, new: 1 },
                SideRow::Equal { old: 2, new: 2 },
                SideRow::Added { new: 3 },
            ]
        );
        assert_eq!(model.inline_rows().len(), 5);
        assert_eq!(model.old_line(1), "old word");
        assert_eq!(model.new_line(3), "d");
        assert_eq!(model.old_words(1), Some(&[0..3][..]));
        assert_eq!(model.new_words(1), Some(&[0..3][..]));
        assert_eq!(
            (model.old_no_newline(), model.new_no_newline()),
            (None, None)
        );
    }

    #[test]
    fn no_newline_marker_is_on_the_side_without_one() {
        // A final newline added: the old side has none.
        let added = model("a\nb", "a\nb\n");
        assert_eq!(added.side_rows()[1], SideRow::Changed { old: 1, new: 1 });
        assert_eq!(
            (added.old_no_newline(), added.new_no_newline()),
            (Some(1), None)
        );
        // Removed: the new side has none.
        let removed = model("a\nb\n", "a\nb");
        assert_eq!(
            (removed.old_no_newline(), removed.new_no_newline()),
            (None, Some(1))
        );
        // Both without one, last line equal: no marker.
        let equal = model("x\nb", "y\nb");
        assert_eq!(
            (equal.old_no_newline(), equal.new_no_newline()),
            (None, None)
        );
    }

    #[test]
    fn a_layout_change_keeps_the_line() {
        let model = model("a\nb\nc\n", "a\nB\nX\nc\n");
        // Side by side: a, b|B, -|X, c. Inline: a, -b, +B, +X, c.
        let (side, inline) = (DiffLayout::SideBySide, DiffLayout::Inline);
        assert_eq!(model.row_in(inline, side, 1), 1);
        assert_eq!(model.row_in(inline, side, 2), 3);
        assert_eq!(model.row_in(inline, side, 3), 4);
        assert_eq!(model.row_in(side, inline, 2), 1);
        assert_eq!(model.row_in(side, inline, 4), 3);
    }

    #[test]
    fn tabs_and_long_lines_move_the_marks() {
        let (shown, marks) = shown_line("\tab", &[1..3]);
        assert_eq!(shown, "    ab");
        assert_eq!(marks, [4..6]);
        let long = "x".repeat(DIFF_MAX_SHOWN_LINE_CHARS + 5);
        let (shown, marks) = shown_line(&long, &[2..4, DIFF_MAX_SHOWN_LINE_CHARS + 1..long.len()]);
        assert_eq!(shown.len(), DIFF_MAX_SHOWN_LINE_CHARS);
        assert_eq!(marks, [2..4]);
        assert_eq!(shown_columns("\tb"), DIFF_TAB_WIDTH + 1);
    }

    #[test]
    fn working_tree_reads_the_buffer_then_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let source = |buffer: Option<&str>, max_bytes| SideSource {
            backend: None,
            repo: None,
            path: path.clone(),
            buffer: buffer.map(|text| BufferText {
                text: Rope::from(text),
                format: ByteFormat::default(),
            }),
            max_bytes,
        };
        let read = |source: SideSource| source.read(DiffSide::WorkingTree).unwrap();
        assert_eq!(read(source(None, 100)), SideText::Missing);
        fs::write(&path, "disk\r\n").unwrap();
        assert_eq!(read(source(None, 100)), SideText::Text("disk\n".into()));
        assert_eq!(
            read(source(Some("buffer\n"), 100)),
            SideText::Text("buffer\n".into())
        );
        assert_eq!(read(source(None, 2)), SideText::TooLarge);
        fs::write(&path, b"GIF89a\0").unwrap();
        assert_eq!(read(source(None, 100)), SideText::Binary);
        // No repository: HEAD and the index cannot be read.
        assert_eq!(
            source(None, 100).read(DiffSide::Head),
            Err(ReadError::NoRepository)
        );
        // The disk side of Compare (F-5) reads the disk, also with a
        // buffer, and with no repository.
        fs::write(&path, "disk\n").unwrap();
        let both = |buffer| {
            let source = source(Some(buffer), 100);
            load(&source, DiffTarget::DiskToWorkingTree, NO_WORD_LIMIT)
        };
        let DiffContent::Diff(model) = both("buffer\n").content else {
            panic!("a diff");
        };
        assert_eq!((model.old_line(0), model.new_line(0)), ("disk", "buffer"));
        let same = both("disk\n");
        assert!(matches!(same.content, DiffContent::NoChanges));
        assert_eq!(same.format_note, None, "same line endings and encoding");
    }

    /// Compare (F-5): the decoded texts are the same, but the line endings
    /// or the encoding on disk are not those of the tab. A note says so.
    #[test]
    fn compare_notes_other_line_endings_and_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        let compare = |buffer: Option<ByteFormat>| {
            let source = SideSource {
                backend: None,
                repo: None,
                path: path.clone(),
                buffer: buffer.map(|format| BufferText {
                    text: Rope::from("café\n"),
                    format,
                }),
                max_bytes: 100,
            };
            load(&source, DiffTarget::DiskToWorkingTree, NO_WORD_LIMIT)
        };
        let lf = ByteFormat::default();
        let tab = strings::text_format(strings::LINE_ENDING_LF, strings::ENCODING_UTF8);

        fs::write(&path, "café\r\n").unwrap();
        let loaded = compare(Some(lf));
        assert!(matches!(loaded.content, DiffContent::NoChanges));
        let disk = strings::text_format(strings::LINE_ENDING_CRLF, strings::ENCODING_UTF8);
        assert_eq!(
            loaded.format_note,
            Some(strings::compare_format_differs(&disk, &tab))
        );

        // windows-1252 bytes of the same text.
        fs::write(&path, b"caf\xe9\n").unwrap();
        let note = compare(Some(lf)).format_note.expect("a note");
        assert!(note.contains("windows-1252"), "{note}");

        // A UTF-8 BOM on disk.
        fs::write(&path, "\u{FEFF}café\n").unwrap();
        let note = compare(Some(lf)).format_note.expect("a note");
        assert!(note.contains(strings::ENCODING_UTF8_BOM), "{note}");

        // No buffer (after Reload or a save): both sides are the disk.
        fs::write(&path, "café\r\n").unwrap();
        assert_eq!(compare(None).format_note, None);
    }
}
