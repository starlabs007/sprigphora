//! The open document: Read mode, the split modes and Source mode (E-1 to
//! E-4, TDD §9.3).
//!
//! [`DocumentView`] holds the preview, and the source editor once a split
//! mode or Source mode is first used. It loads the file, parses each edit on the
//! background executor (E-4, TDD §6.3) and keeps the two panes in step when
//! one scrolls (E-3, TDD §9.2). It holds the [`Document`] (TDD §5.2) and
//! writes it to disk only when the user saves (F-4, F-11): ⌘S, ⌘⇧S or the
//! Save button.

use std::{
    cell::Cell,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use futures_channel::oneshot;

use gpui::{
    App, AppContext as _, Context, DragMoveEvent, Empty, Entity, EntityId, EventEmitter,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, ListOffset,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, PromptButton, PromptLevel,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, canvas, div,
    prelude::FluentBuilder as _, px, relative,
};
use gpui_base::input::InputHighlighterFactory;
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{
        Editor, EditorState, GutterColumn, InputEvent, InputHit, InputHitArea, Paste, Position,
        RopeExt as _,
    },
    spinner::Spinner,
    v_flex,
};

use gpui_kit::assets::IconName;
use ropey::{LineType, Rope};
use sprig_document::{
    DiskChange, DiskState, Document, LineEnding, ReadOnlyReason, SaveJob, SaveOutcome, Saved,
    disk_change,
    find::{FindQuery, Matcher},
};
use sprig_settings::{LargeFileSettings, NewFileMode, OpenFileMode};

use crate::{
    actions::RevertHunk,
    code_highlighter,
    file_kind::FileKind,
    find_bar::{FindBar, FindBarEvent, FindMemory, FindTarget},
    git_gutter::{GitGutter, GutterHunk},
    git_store::GitStore,
    highlighter,
    hunk_popover::{self, HunkPopover},
    idle::EditorIdle,
    layout,
    preview::{Item, LoadedFile, PreviewDoc, PreviewEvent, PreviewView, load_file, parse_preview},
    settings::SettingsStore,
    strings,
    theme::ThemeStore,
    zoom::Zoom,
};

/// Time from the start of a file load to the loading indicator (#74). A
/// load that ends sooner shows no indicator, so small files do not flash.
pub const LOADING_INDICATOR_DELAY: Duration = Duration::from_millis(150);

/// Time after a load ends with its indicator shown, after which the file
/// shows even if the view was not drawn (#74). A drawn view shows it in the
/// next frame, much sooner.
const LOADED_SHOW_FALLBACK: Duration = Duration::from_millis(250);

/// The icon of the loading spinner (#74). An open circle: its turn is
/// easy to see. The default icon has 8 equal rays, so its turn looks
/// like a small shake.
pub const LOADING_ICON: IconName = IconName::LoaderCircle;

/// The loading spinner of the pane and the tab (#74).
pub fn loading_spinner() -> Spinner {
    Spinner::new().icon(LOADING_ICON)
}

/// The delay of the loading indicator, instead of
/// [`LOADING_INDICATOR_DELAY`]. For tests: the test executor runs the load
/// when the test moves its clock, so a test sets 0 to see the indicator.
/// The app does not set it.
#[derive(Clone, Copy, Debug)]
pub struct LoadingIndicatorDelay(pub Duration);

impl gpui::Global for LoadingIndicatorDelay {}

fn loading_indicator_delay(cx: &App) -> Duration {
    cx.try_global::<LoadingIndicatorDelay>()
        .map_or(LOADING_INDICATOR_DELAY, |delay| delay.0)
}

/// Time from the last edit to the parse of the new text (E-4, TDD §6.3).
pub const PARSE_DEBOUNCE: Duration = Duration::from_millis(100);

/// Scroll sync (TDD §9.2): for this time after the user scrolls one pane,
/// scroll events of the other pane are not synced back, so the two panes
/// do not drive each other in a loop.
pub const SCROLL_DRIVER_HOLD: Duration = Duration::from_millis(150);

/// Open at match (S-4): the lines of text that show above the match line
/// at the top of the editor, so the match is not on the top edge.
pub const MATCH_CONTEXT_LINES: f64 = 3.;

/// Vertical split default (E-2): the editor has half of the width.
pub const DEFAULT_VERTICAL_EDITOR_FRACTION: f32 = 0.5;

/// Horizontal split default (E-2a): the preview has 30 % of the height, so
/// the editor has the other 70 %.
pub const DEFAULT_HORIZONTAL_PREVIEW_FRACTION: f32 = 0.3;

/// How a document shows (E-1 to E-2a, E-1a). Live mode (E-5) comes in
/// v1.1.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ViewMode {
    /// The preview only (E-1).
    #[default]
    Read,
    /// Editor and preview side by side (E-2).
    SplitVertical,
    /// Editor and preview one above the other (E-2a).
    SplitHorizontal,
    /// The editor only, full width, no preview (E-1a).
    Source,
}

impl ViewMode {
    /// The mode after this one, for ⌘E (K-5).
    pub fn next(self) -> Self {
        match self {
            ViewMode::Read => ViewMode::SplitVertical,
            ViewMode::SplitVertical => ViewMode::SplitHorizontal,
            ViewMode::SplitHorizontal => ViewMode::Source,
            ViewMode::Source => ViewMode::Read,
        }
    }

    /// Whether the editor and the preview show together.
    pub fn is_split(self) -> bool {
        matches!(self, ViewMode::SplitVertical | ViewMode::SplitHorizontal)
    }

    /// Whether the editor shows.
    pub fn shows_editor(self) -> bool {
        self != ViewMode::Read
    }

    /// Whether the preview shows.
    pub fn shows_preview(self) -> bool {
        self != ViewMode::Source
    }

    /// The name of the mode: the tooltip or label of the title bar mode
    /// switch.
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Read => strings::VIEW_MODE_READ,
            ViewMode::SplitVertical => strings::VIEW_MODE_SPLIT_VERTICAL,
            ViewMode::SplitHorizontal => strings::VIEW_MODE_SPLIT_HORIZONTAL,
            ViewMode::Source => strings::VIEW_MODE_SOURCE,
        }
    }
}

impl From<OpenFileMode> for ViewMode {
    fn from(mode: OpenFileMode) -> Self {
        match mode {
            OpenFileMode::Read => ViewMode::Read,
            OpenFileMode::SplitVertical => ViewMode::SplitVertical,
            OpenFileMode::SplitHorizontal => ViewMode::SplitHorizontal,
            OpenFileMode::Source => ViewMode::Source,
        }
    }
}

impl From<NewFileMode> for ViewMode {
    fn from(mode: NewFileMode) -> Self {
        match mode {
            NewFileMode::SplitVertical => ViewMode::SplitVertical,
            NewFileMode::SplitHorizontal => ViewMode::SplitHorizontal,
            NewFileMode::Source => ViewMode::Source,
        }
    }
}

/// Size and side order of one split direction (E-2b, E-2c). The session
/// file keeps it (F-9).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SplitLayout {
    /// Part of the width or height that the editor has, from 0 to 1.
    pub editor_fraction: f32,
    /// Whether the editor is left (vertical split) or on top (horizontal).
    pub editor_first: bool,
}

impl SplitLayout {
    /// Default of the vertical split: editor left, 50 % (E-2).
    pub const VERTICAL: SplitLayout = SplitLayout {
        editor_fraction: DEFAULT_VERTICAL_EDITOR_FRACTION,
        editor_first: true,
    };

    /// Default of the horizontal split: preview on top at 30 % (E-2a).
    pub const HORIZONTAL: SplitLayout = SplitLayout {
        editor_fraction: 1. - DEFAULT_HORIZONTAL_PREVIEW_FRACTION,
        editor_first: false,
    };
}

/// What a closed tab needs to come back as it was (⌘⇧T, T-1, #47 Q4), and
/// what the session file keeps of a tab (F-9): mode, split layouts, cursor
/// and scroll.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewState {
    /// The view mode.
    pub mode: ViewMode,
    /// The layout of the vertical split.
    pub vertical: SplitLayout,
    /// The layout of the horizontal split.
    pub horizontal: SplitLayout,
    /// The scroll position of the preview.
    pub preview_top: ListOffset,
    /// The editor cursor and scroll position, if the editor exists.
    pub editor: Option<EditorView>,
}

/// Cursor and scroll position of the editor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EditorView {
    /// The selected text, as byte offsets (empty: the cursor).
    pub selection: (usize, usize),
    /// The vertical scroll offset, in points (0 or less).
    pub scroll_y: f64,
}

/// The name of `line_ending`, as the status bar shows it.
pub fn line_ending_label(line_ending: LineEnding) -> &'static str {
    match line_ending {
        LineEnding::Lf => strings::LINE_ENDING_LF,
        LineEnding::CrLf => strings::LINE_ENDING_CRLF,
        LineEnding::Mixed => strings::LINE_ENDING_MIXED,
    }
}

/// The name of an encoding, as the status bar shows it: `encoding` is the
/// WHATWG name of a file that is not UTF-8, else `None`; `bom` is a UTF-8
/// byte order mark.
pub fn encoding_label(bom: bool, encoding: Option<&str>) -> String {
    match encoding {
        Some(name) => name.to_owned(),
        None if bom => strings::ENCODING_UTF8_BOM.to_owned(),
        None => strings::ENCODING_UTF8.to_owned(),
    }
}

/// Where a search result opens a document (S-4, TDD §8.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchTarget {
    /// The line number, from 1.
    pub line: usize,
    /// The match, as byte offsets from the line start in the document text.
    pub range: Range<usize>,
    /// The query that found the match. If it does not find the same match
    /// in the text now (the line changed), the cursor goes to the line
    /// start and no text is selected.
    pub query: FindQuery,
}

/// A search result for the find bar (S-4): its query, and the source
/// bytes of the match if the text still has it there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingFind {
    query: FindQuery,
    source: Option<Range<usize>>,
}

/// Asks the window if another tab shows the file at a path (Save As): `Some`
/// with its dirty state if one does. The id is of the document that asks.
pub type OtherTabCheck = Rc<dyn Fn(&Path, EntityId, &App) -> Option<bool>>;

/// What the document asks the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    /// Open another Markdown file (a link in the preview, M-6).
    OpenFile {
        /// The file.
        path: PathBuf,
        /// The heading anchor, without `#`.
        anchor: Option<String>,
    },
    /// The document was written to `path` (a save or Save As).
    Saved {
        /// The file.
        path: PathBuf,
    },
    /// The text changed: an edit, or a reload of the file. Workspace search
    /// searches the file again (S-3).
    TextChanged,
    /// Compare in the disk-change bar (F-5): open the diff of the file on
    /// disk and the text of the tab.
    CompareWithDisk {
        /// The file.
        path: PathBuf,
    },
    /// Save As gave the document a new path.
    PathChanged {
        /// The path before, `None` for an untitled document.
        old: Option<PathBuf>,
        /// The new path.
        new: PathBuf,
    },
}

/// A change of the file on disk that the tab shows in a bar (F-5, TDD
/// §8.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiskNotice {
    /// Another app changed the file while the tab has unsaved changes: the
    /// new state of the file. Reload or Keep Mine.
    Changed(DiskState),
    /// The file is gone. The text stays; a save creates the file again.
    Deleted,
}

/// What a reload keeps (TDD §8.3 step 4): the cursor and the top lines of
/// the panes, as line numbers, clamped to the new text.
#[derive(Clone, Copy, Debug)]
struct ReloadPlace {
    /// Selection start and end as (line, byte in the line).
    selection: Option<((usize, usize), (usize, usize))>,
    place: Place,
}

/// The pane that the user scrolls (scroll sync, TDD §9.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Editor,
    Preview,
}

/// The drag value of the split divider. Draws nothing: the divider itself
/// shows where it is.
#[derive(Clone)]
struct DraggedDivider(EntityId);

impl Render for DraggedDivider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The editor settings that the editor state holds.
#[derive(Clone, Copy, PartialEq, Eq)]
struct EditorOptions {
    soft_wrap: bool,
    line_numbers: bool,
    markdown_highlighting: bool,
    large_files: LargeFileSettings,
    /// What the file is: it picks the highlighter (F-3).
    kind: FileKind,
}

impl EditorOptions {
    /// The options from the settings. A large file (`large_file`, TDD
    /// §11.4) has no soft wrap: the wrap of all its lines stops all drawing
    /// in the first editor layout (#74).
    fn from_settings(cx: &App, large_file: bool, kind: FileKind) -> Self {
        let settings = SettingsStore::global(cx).settings();
        Self {
            soft_wrap: settings.editor.soft_wrap && !large_file,
            line_numbers: settings.editor.line_numbers,
            markdown_highlighting: settings.editor.markdown_highlighting,
            large_files: settings.large_files,
            kind,
        }
    }

    /// The highlighter factory for these options (M-7, F-3, TDD §11.4).
    /// `editor.markdown_highlighting` is for Markdown only.
    fn highlighter_factory(self, cx: &App) -> InputHighlighterFactory {
        match self.kind {
            FileKind::Markdown if self.markdown_highlighting => {
                highlighter::factory(ThemeStore::global(cx).shared(), self.large_files)
            }
            FileKind::Code(language) => code_highlighter::factory(language, self.large_files),
            FileKind::Markdown | FileKind::PlainText => highlighter::no_factory(),
        }
    }

    /// Whether a change from `old` to these options needs a new
    /// highlighter.
    fn new_highlighter(self, old: Self) -> bool {
        old.markdown_highlighting != self.markdown_highlighting
            || old.large_files.plain_source_mb != self.large_files.plain_source_mb
            || old.kind != self.kind
    }
}

/// The top source lines (with a fraction) that the panes get after a
/// layout.
#[derive(Clone, Copy, Default, Debug)]
struct Place {
    /// `None`: the line at the top of the preview after the layout.
    editor: Option<f64>,
    /// `None`: the preview keeps its position.
    preview: Option<f64>,
    /// The source bytes of a search match on the `preview` line: the
    /// preview goes to them by the text layout of its last frame, if it
    /// drew them (#191). Else by the fraction of the block.
    preview_match: Option<(usize, usize)>,
    /// Hide the panes until the place applies ([`DocumentView::panes_hidden`]):
    /// their last layout can have another width or text, so the first
    /// frame would show other text. Not for a search result in a file that
    /// shows at the same width: the old view stays for that frame (V1.0-09).
    hide_panes: bool,
}

impl Place {
    /// A place that hides the panes until it applies.
    fn hidden(editor: Option<f64>, preview: Option<f64>) -> Self {
        Self {
            editor,
            preview,
            preview_match: None,
            hide_panes: true,
        }
    }
}

/// With scroll sync off, the place of a hidden pane. It is forgotten when
/// the user scrolls the other pane: the pane scrolled last decides.
#[derive(Default)]
struct Remembered {
    /// The top source line (with a fraction) of the editor.
    editor: Option<f64>,
    /// The block at the top of the preview and how far into it the view
    /// was. A block, not a line: edits above it move its line.
    preview: Option<(Item, f32)>,
}

/// The document of one tab in the content area (T-1). Each tab has its own,
/// so mode, split layout, editor and scroll are per tab (PRD §7.4).
pub struct DocumentView {
    root: Option<PathBuf>,
    /// What the file is (F-3). Not Markdown: Source mode only, no preview
    /// parse.
    kind: FileKind,
    /// The file is not text (F-3): the pane shows a notice instead of the
    /// file.
    binary: Option<PathBuf>,
    /// The text, its file and its saved state. `None` until a file loads,
    /// and when the file cannot be read.
    document: Option<Document>,
    preview: Entity<PreviewView>,
    /// The source editor (C-1: the one live text buffer). Made when a split
    /// mode or Source mode is first used, kept while the document is open.
    editor: Option<Entity<EditorState>>,
    /// Whether the cursor blink of the editor has stopped (P-8): the
    /// "Idle" notice of the status bar.
    editor_idle: Entity<EditorIdle>,
    /// The editor cursor and selection at the last change of the editor:
    /// a move starts the idle time again, as it starts the blink again.
    editor_selection: (usize, Range<usize>),
    /// Text of a newly loaded file that the editor does not have yet. The
    /// next frame puts it in the editor (that needs the window).
    pending_text: Option<String>,
    /// The settings that the editor state has now.
    editor_options: Option<EditorOptions>,
    /// Version of the parse input: +1 for each load and each edit (TDD
    /// §6.3). Unlike [`Document::version`], it goes up across loads, so a
    /// parse of an old file is dropped.
    version: u64,
    mode: ViewMode,
    vertical: SplitLayout,
    horizontal: SplitLayout,
    /// A parse result that the preview does not have yet: in Source mode
    /// the preview is not updated (E-1a). It goes to the preview when the
    /// preview shows again.
    pending_doc: Option<PreviewDoc>,
    /// The load skipped the preview parse (#74), and the first parse has
    /// not ended: the word count is not known yet (#133).
    first_parse_pending: bool,
    /// The file size of the status bar and the versions it is for:
    /// [`Self::version`] (+1 on each load) and [`Document::version`] (+1 on
    /// each edit, also in a file with no parse). A CRLF file needs a pass
    /// over the text, so it runs once per edit, not on each frame (POL-06).
    file_size: Cell<Option<((u64, u64), u64)>>,
    load_task: Option<Task<()>>,
    /// When the running load started (executor clock). After
    /// [`LOADING_INDICATOR_DELAY`], the pane, the tab and the status bar
    /// show that it loads (#74).
    loading_since: Option<Instant>,
    /// The file that loads: the tab shows its name before the document
    /// is there.
    loading_path: Option<PathBuf>,
    /// When the open of a file started, for the "file shows" log (P-3 spot
    /// check). `render` takes it when the file shows.
    open_started: Option<Instant>,
    /// Draws again when the delay ends, so that the indicator shows.
    loading_delay_task: Option<Task<()>>,
    /// A load that ended while its indicator shows. The indicator draws one
    /// frame without its spinner, and then the file shows (#74). The first
    /// editor layout of a large file stops all drawing for a short time, and
    /// a spinner that stops looks like a hang.
    loaded: Option<(LoadedFile, Option<String>)>,
    /// The running save, save panel or alert. ⌘S does nothing meanwhile.
    save_task: Option<Task<()>>,
    /// `save_task` is a write. A new document must not cancel it.
    writing: bool,
    /// Callers of [`Self::save_and_wait`]. Each gets `true` when the save
    /// ends with no unsaved changes left, else `false`.
    save_waiters: Vec<oneshot::Sender<bool>>,
    /// +1 for each new document, to tell that a write result is for an old
    /// one.
    generation: u64,
    /// The waiting or running parse of the last edit. A new edit drops it.
    parse_task: Option<Task<()>>,
    /// A large file has edits that the preview does not show: its preview
    /// updates only on save or ⌘R (TDD §11.4).
    preview_stale: bool,
    /// Split-mode scroll sync (E-3). The window sets it (View ▸ Scroll
    /// Sync); it starts from `editor.scroll_sync`.
    scroll_sync: bool,
    /// The zoom of the window (E-12): a multiplier on
    /// `editor.font_size`. The preview has the same zoom.
    zoom: Zoom,
    scroll_driver: Option<Side>,
    scroll_driver_task: Option<Task<()>>,
    /// The editor scroll position at the last check, to see when it scrolls.
    editor_scroll_y: f64,
    /// The place that the panes get after the next layout.
    pending_place: Option<Place>,
    /// The frames drawn with the panes hidden ([`Self::hidden_frames`]).
    hidden_frames: u64,
    /// The frames drawn while a place waited ([`Self::waiting_frames`]).
    waiting_frames: u64,
    /// The editor and preview scroll of the last frame, and how many
    /// frames moved a pane ([`Self::pane_moves`]).
    drawn_scroll: Option<(Option<f64>, ListOffset)>,
    pane_moves: u64,
    /// How many frames moved the preview ([`Self::preview_moves`]).
    preview_moves: u64,
    remembered: Remembered,
    /// The pending place waits for the next render. A layout callback that
    /// an earlier frame queued would see the old layout: after a zoom, the
    /// old line height.
    place_waits_for_render: bool,
    /// The editor got its place, which its next layout applies: that
    /// scroll is not one of the user.
    placing_editor: bool,
    /// The top line of that place. Until the layout, the editor still
    /// has its old scroll, so a zoom or a mode change in that frame reads
    /// this line ([`Self::editor_top_line`], V1.0-09).
    placing_editor_line: Option<f64>,
    /// Preview scroll of a reopened tab, for when its file is loaded.
    pending_preview_top: Option<ListOffset>,
    /// Editor cursor and scroll of a reopened tab, for when the editor
    /// gets the text.
    pending_editor_view: Option<EditorView>,
    /// Asks the window about other tabs (Save As).
    other_tab: Option<OtherTabCheck>,
    /// A change of the file on disk that the tab shows (F-5).
    disk_notice: Option<DiskNotice>,
    /// The notice of the file: read-only (C-5, F-10) or cannot open. It
    /// shows above the panes in all modes (POL-09).
    notice: Option<gpui::SharedString>,
    /// The running disk check of a watch event.
    disk_task: Option<Task<()>>,
    /// The "Discard your changes?" dialog of the bar's Reload.
    reload_prompt: Option<Task<()>>,
    /// A watch event came during a save or a load: check the disk after
    /// it.
    disk_recheck: bool,
    /// The cursor and place to keep in a reload.
    pending_reload: Option<ReloadPlace>,
    /// A search result to go to when the file that loads shows (S-4).
    pending_match: Option<MatchTarget>,
    /// The query of a search result that the find bar gets at the next
    /// frame (it needs the window), so the matches show as with ⌘F.
    pending_find: Option<PendingFind>,
    /// Open at match: after the place of the panes (the block of the
    /// match line at the top), the preview scrolls to its current match.
    /// The place comes after the layout, so it can come after the find bar
    /// scrolled the preview.
    reveal_after_place: bool,
    /// The find bar above the pane that it searches, while it is open
    /// (E-8).
    find_bar: Option<Entity<FindBar>>,
    /// The last query and options of the window's find bars (#51 Q3).
    find_memory: FindMemory,
    find_bar_subscription: Option<Subscription>,
    /// The git marks of the editor (G-4). Set when the window gives the
    /// view its git store.
    git_gutter: Option<Entity<GitGutter>>,
    /// The popover of a clicked gutter mark (G-14), while it shows.
    hunk_popover: Option<HunkPopover>,
    /// The id of the last popover: +1 for each click on a mark.
    hunk_popover_id: u64,
    focus_handle: FocusHandle,
    editor_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DocumentEvent> for DocumentView {}

impl Focusable for DocumentView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl DocumentView {
    /// An empty document view. `root` is the workspace folder, for links
    /// that start with `/`.
    pub fn new(root: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let preview = cx.new(PreviewView::new);
        let editor_idle = cx.new(|_| EditorIdle::default());
        let subscriptions = vec![
            cx.subscribe(&preview, Self::on_preview_event),
            // The "Idle" notice of the status bar.
            cx.observe(&editor_idle, |_, _, cx| cx.notify()),
            // Editor settings (soft wrap, line numbers) apply on the next
            // frame. A stale preview of a file that is no longer over the
            // preview-on-save limit is parsed.
            cx.observe_global::<SettingsStore>(|this, cx| {
                if this.preview_stale && !this.preview_on_save(cx) {
                    this.parse_now(cx);
                }
                cx.notify();
            }),
        ];
        // A new tab opens in `view.open_file_mode` (K-2, PRD §7.4); a new
        // untitled file changes it to `view.new_file_mode`. A change of
        // the setting does not change open tabs.
        let mode = ViewMode::from(SettingsStore::global(cx).settings().view.open_file_mode);
        Self {
            root,
            kind: FileKind::default(),
            binary: None,
            document: None,
            preview,
            editor: None,
            editor_idle,
            editor_selection: (0, 0..0),
            pending_text: None,
            editor_options: None,
            version: 0,
            mode,
            vertical: SplitLayout::VERTICAL,
            horizontal: SplitLayout::HORIZONTAL,
            pending_doc: None,
            first_parse_pending: false,
            file_size: Cell::new(None),
            load_task: None,
            loading_since: None,
            loading_path: None,
            open_started: None,
            loading_delay_task: None,
            loaded: None,
            save_task: None,
            writing: false,
            save_waiters: Vec::new(),
            generation: 0,
            parse_task: None,
            preview_stale: false,
            scroll_sync: SettingsStore::global(cx).settings().editor.scroll_sync,
            zoom: Zoom::default(),
            scroll_driver: None,
            scroll_driver_task: None,
            editor_scroll_y: 0.,
            pending_place: None,
            hidden_frames: 0,
            waiting_frames: 0,
            drawn_scroll: None,
            pane_moves: 0,
            preview_moves: 0,
            remembered: Remembered::default(),
            place_waits_for_render: false,
            placing_editor: false,
            placing_editor_line: None,
            pending_preview_top: None,
            pending_editor_view: None,
            other_tab: None,
            disk_notice: None,
            notice: None,
            disk_task: None,
            disk_recheck: false,
            reload_prompt: None,
            pending_reload: None,
            pending_match: None,
            pending_find: None,
            reveal_after_place: false,
            find_bar: None,
            find_memory: FindMemory::default(),
            find_bar_subscription: None,
            git_gutter: None,
            hunk_popover: None,
            hunk_popover_id: 0,
            focus_handle: cx.focus_handle(),
            editor_subscriptions: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The file of the document, once one is loaded. `None` for an
    /// untitled document.
    pub fn path(&self) -> Option<&Path> {
        self.document.as_ref()?.path()
    }

    /// The document, once a file is loaded or a new one is made.
    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    /// The name of the document: the file name, or "Untitled". While a
    /// file loads, the name of that file (#74).
    pub fn name(&self) -> String {
        self.loading_path
            .as_deref()
            .or(self.path())
            .or(self.binary.as_deref())
            .and_then(Path::file_name)
            .map_or_else(
                || strings::UNTITLED.into(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    /// What the file is (F-3).
    pub fn kind(&self) -> FileKind {
        self.kind
    }

    /// The file that does not open because it is not text (F-3).
    pub fn binary_path(&self) -> Option<&Path> {
        self.binary.as_deref()
    }

    /// The tooltip of the tab: the path of the file, text or binary (F-3),
    /// and a note if the file is gone. `None` for an untitled document.
    pub fn tooltip(&self) -> Option<String> {
        let path = self.path().or(self.binary_path())?.to_string_lossy();
        Some(if self.is_deleted_on_disk() {
            format!("{path} ({})", strings::DELETED_ON_DISK)
        } else {
            path.into_owned()
        })
    }

    /// The preview.
    pub fn preview(&self) -> &Entity<PreviewView> {
        &self.preview
    }

    /// The source editor, once a split mode or Source mode was used.
    pub fn editor(&self) -> Option<&Entity<EditorState>> {
        self.editor.as_ref()
    }

    /// Whether the cursor of the editor has stopped blinking (P-8, TDD
    /// §11.3): the editor shows and has the focus, the window is active,
    /// and the idle time is over. Only then does the status bar show
    /// "Idle" (#174 OQ-2).
    pub fn editor_idle(&self, window: &Window, cx: &App) -> bool {
        self.mode.shows_editor()
            && window.is_window_active()
            && self.editor_idle.read(cx).is_idle()
            && self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
    }

    /// The editor got the focus, or its window became active: the cursor
    /// blink starts, and so does the idle time.
    fn start_idle(&self, cx: &mut App) {
        self.editor_idle.update(cx, |idle, cx| idle.start(cx));
    }

    /// Input that starts the cursor blink again: start the idle time
    /// again, if the editor has the focus.
    fn pause_idle(&self, cx: &mut App) {
        self.editor_idle.update(cx, |idle, cx| idle.pause(cx));
    }

    /// The idle state of the editor (for tests: P-8).
    pub fn editor_idle_state(&self) -> &Entity<EditorIdle> {
        &self.editor_idle
    }

    /// Focus the editor. `EditorState::focus` starts the blink again, also
    /// when the editor has the focus already (then no `Focus` event comes),
    /// so the idle time starts again here too.
    fn focus_editor(&self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        self.start_idle(cx);
    }

    /// The view mode.
    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    /// The layout of the vertical split.
    pub fn vertical_layout(&self) -> SplitLayout {
        self.vertical
    }

    /// The layout of the horizontal split.
    pub fn horizontal_layout(&self) -> SplitLayout {
        self.horizontal
    }

    /// Whether the document has changes that are not saved (TDD §5.2).
    pub fn is_dirty(&self) -> bool {
        self.document.as_ref().is_some_and(Document::is_dirty)
    }

    /// Whether the document must not be edited (C-5, F-10), or there is no
    /// document.
    pub fn is_read_only(&self) -> bool {
        self.document
            .as_ref()
            .is_none_or(|document| document.read_only().is_some())
    }

    /// The text version (TDD §6.3).
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The cursor position (0-based line and UTF-16 column), while the
    /// editor shows.
    pub fn cursor_position(&self, cx: &App) -> Option<Position> {
        let editor = self.editor.as_ref().filter(|_| self.mode.shows_editor())?;
        Some(editor.read(cx).cursor_position())
    }

    /// The number of words in the rendered text, from the last parse.
    pub fn word_count(&self, cx: &App) -> Option<usize> {
        self.document.as_ref()?;
        // Only Markdown is parsed (F-3). Before the first parse the count
        // would be 0 (#133).
        if self.kind.source_only() || self.first_parse_pending {
            return None;
        }
        Some(match &self.pending_doc {
            Some(doc) => doc.word_count,
            None => self.preview.read(cx).document().word_count,
        })
    }

    /// The size in bytes of the file as a save writes it now, once a
    /// document is loaded (POL-06 OQ-3): it changes as the user types.
    pub fn file_size(&self) -> Option<u64> {
        let document = self.document.as_ref()?;
        let versions = (self.version, document.version());
        if let Some((cached, size)) = self.file_size.get()
            && cached == versions
        {
            return Some(size);
        }
        let size = document.encoded_len();
        self.file_size.set(Some((versions, size)));
        Some(size)
    }

    /// The size of the text in bytes, once a document is loaded.
    fn text_bytes(&self) -> Option<u64> {
        Some(self.document.as_ref()?.text().len() as u64)
    }

    /// Whether the document is over `large_files.preview_on_save_mb`: the
    /// preview updates only on save or ⌘R (TDD §11.4).
    pub fn preview_on_save(&self, cx: &App) -> bool {
        let limits = &SettingsStore::global(cx).settings().large_files;
        self.text_bytes()
            .is_some_and(|bytes| limits.preview_on_save(bytes))
    }

    /// Whether the editor shows fewer colors: the document is over
    /// `large_files.plain_source_mb`. Markdown then shows block styles only
    /// (if Markdown highlighting is on), code no colors (F-3).
    pub fn plain_source(&self, cx: &App) -> bool {
        let settings = SettingsStore::global(cx).settings();
        let colored = match self.kind {
            FileKind::Markdown => settings.editor.markdown_highlighting,
            FileKind::Code(_) => true,
            FileKind::PlainText => false,
        };
        colored
            && self
                .text_bytes()
                .is_some_and(|bytes| settings.large_files.plain_source(bytes))
    }

    /// The large-file notice of the status bar, if the document is over a
    /// limit (TDD §11.4). A file that is not Markdown has no preview.
    pub fn large_file_notice(&self, cx: &App) -> Option<&'static str> {
        if self.kind.source_only() {
            return self
                .plain_source(cx)
                .then_some(strings::LARGE_FILE_NO_COLORS);
        }
        match (self.preview_on_save(cx), self.plain_source(cx)) {
            (true, true) => Some(strings::LARGE_FILE_BOTH),
            (true, false) => Some(strings::LARGE_FILE_PREVIEW_ON_SAVE),
            (false, true) => Some(strings::LARGE_FILE_PLAIN_SOURCE),
            (false, false) => None,
        }
    }

    /// Whether a large file has edits that the preview does not show yet.
    pub fn is_preview_stale(&self) -> bool {
        self.preview_stale
    }

    /// Parse the text and show it in the preview (⌘R, TDD §11.4). Only for
    /// a large file or a stale preview: other files update after each edit.
    pub fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview_on_save(cx) || self.preview_stale {
            self.parse_now(cx);
        }
    }

    /// The line endings of the file, as the status bar shows them.
    pub fn line_ending_label(&self) -> Option<&'static str> {
        Some(line_ending_label(
            self.document.as_ref()?.format().line_ending,
        ))
    }

    /// The encoding of the file, as the status bar shows it.
    pub fn encoding_label(&self) -> Option<String> {
        let document = self.document.as_ref()?;
        let encoding = match document.read_only() {
            Some(ReadOnlyReason::Encoding(name)) => Some(name),
            _ => None,
        };
        Some(encoding_label(document.format().bom, encoding))
    }

    /// Let the document ask the window about other tabs (Save As).
    pub fn set_other_tab_check(&mut self, check: OtherTabCheck) {
        self.other_tab = Some(check);
    }

    /// The git store of the window: the editor shows the git marks of a
    /// tracked file (G-4).
    pub fn set_git_store(&mut self, store: Entity<GitStore>, cx: &mut Context<Self>) {
        let gutter = cx.new(|cx| GitGutter::new(store, cx));
        if let Some(editor) = &self.editor {
            let (path, text) = self.gutter_file(cx);
            gutter.update(cx, |gutter, cx| gutter.set_editor(editor, path, text, cx));
        }
        self.git_gutter = Some(gutter);
    }

    /// The git marks of the editor, if the window has a git store.
    pub fn git_gutter(&self) -> Option<&Entity<GitGutter>> {
        self.git_gutter.as_ref()
    }

    /// The file and the text of the editor, for the git marks.
    fn gutter_file(&self, cx: &App) -> (Option<PathBuf>, Rope) {
        let text = self
            .editor
            .as_ref()
            .map(|editor| editor.read(cx).text().clone())
            .unwrap_or_default();
        (self.path().map(Path::to_path_buf), text)
    }

    /// Tell the git marks whether the editor shows (not in Read mode).
    fn sync_gutter_shown(&mut self, cx: &mut Context<Self>) {
        self.hunk_popover = None;
        let Some(gutter) = self.git_gutter.clone() else {
            return;
        };
        let shown = self.mode.shows_editor();
        gutter.update(cx, |gutter, cx| gutter.set_shown(shown, cx));
    }

    /// The editor has a new text, or the file a new path: the git marks
    /// start again.
    fn gutter_file_changed(&mut self, cx: &mut Context<Self>) {
        self.hunk_popover = None;
        let Some(gutter) = self.git_gutter.clone() else {
            return;
        };
        let (path, text) = self.gutter_file(cx);
        gutter.update(cx, |gutter, cx| gutter.set_file(path, text, cx));
    }

    /// The popover of a clicked git mark, while it shows (G-14).
    pub fn hunk_popover(&self) -> Option<&HunkPopover> {
        self.hunk_popover.as_ref()
    }

    /// Whether a revert can change the text (G-14): the editor shows, the
    /// document can change, and the file has git marks.
    fn can_revert_hunk(&self, cx: &App) -> bool {
        !self.is_read_only()
            && self.mode.shows_editor()
            && self
                .git_gutter
                .as_ref()
                .is_some_and(|gutter| gutter.read(cx).has_collections())
    }

    /// The hunk at editor line `line`.
    fn hunk_at_line(&self, line: usize, cx: &App) -> Option<GutterHunk> {
        self.git_gutter.as_ref()?.read(cx).hunk_at_line(line, cx)
    }

    /// A mouse down in the editor area, before the editor gets it: in the
    /// gutter beside a git mark, show the popover of its hunk. The editor
    /// still gets the event, so the cursor goes to that line.
    fn gutter_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(editor) = &self.editor else {
            return;
        };
        let editor = editor.read(cx);
        let Some(line) = gutter_row(editor, event.position) else {
            return;
        };
        let scroll = editor.scroll_offset();
        let Some(hunk) = self.hunk_at_line(line, cx) else {
            return;
        };
        self.hunk_popover_id += 1;
        self.hunk_popover = Some(HunkPopover::new(
            self.hunk_popover_id,
            hunk,
            line,
            event.position,
            scroll,
        ));
        cx.notify();
    }

    /// Close the popover with id `id`. A click on another mark (or on the
    /// same pixel again) opens a new popover before the old one sees the
    /// click outside it: the new one stays.
    fn close_hunk_popover(&mut self, id: u64, cx: &mut Context<Self>) {
        if self
            .hunk_popover
            .as_ref()
            .is_some_and(|popover| popover.id() == id)
        {
            self.hunk_popover = None;
            cx.notify();
        }
    }

    /// Esc closes the popover; other keys go on to the editor.
    fn hunk_popover_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == hunk_popover::ESCAPE_KEY {
            self.hunk_popover = None;
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The Revert button of the popover: revert the hunk at the line of
    /// the click, if it is still the hunk that the popover shows.
    fn revert_popover_hunk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popover) = self.hunk_popover.take() else {
            return;
        };
        cx.notify();
        if let Some(hunk) = self
            .hunk_at_line(popover.line(), cx)
            .filter(|hunk| hunk == popover.hunk())
        {
            self.revert_hunk(hunk, window, cx);
        }
    }

    /// Edit ▸ Revert Change at Cursor (G-14).
    fn revert_hunk_at_cursor(
        &mut self,
        _: &RevertHunk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.editor else {
            return;
        };
        let editor = editor.read(cx);
        let line = editor.text().offset_to_point(editor.cursor()).row;
        if let Some(hunk) = self.hunk_at_line(line, cx) {
            self.revert_hunk(hunk, window, cx);
        }
    }

    /// Put the base lines of `hunk` in place of its lines, as one edit:
    /// one undo step. The tab becomes dirty; nothing is written (F-11,
    /// #152 OQ-2). The base and the editor text both have "\n" line
    /// endings, so a save writes the reverted lines with the line ending
    /// of the file. The cursor goes to the start of the hunk.
    fn revert_hunk(&mut self, hunk: GutterHunk, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_revert_hunk(cx) {
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let start = hunk.range.start;
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(hunk.range, cx);
            editor.replace(hunk.old_text, window, cx);
            editor.set_selected_range(start..start, cx);
        });
        self.focus_editor(&editor, window, cx);
        self.hunk_popover = None;
        cx.notify();
    }

    /// The popover of a clicked git mark, over the editor.
    fn render_hunk_popover(&self, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let popover = self.hunk_popover.as_ref()?;
        let id = popover.id();
        Some(popover.render(
            self.can_revert_hunk(cx),
            self.zoom.apply(cx.theme().mono_font_size),
            cx.listener(|this, _, window, cx| this.revert_popover_hunk(window, cx)),
            cx.listener(move |this, _, _, cx| this.close_hunk_popover(id, cx)),
            cx,
        ))
    }

    /// Share the last find query and options with the other tabs of the
    /// window.
    pub fn set_find_memory(&mut self, memory: FindMemory) {
        self.find_memory = memory;
    }

    /// Whether split-mode scroll sync is on for this document (E-3).
    pub fn scroll_sync(&self) -> bool {
        self.scroll_sync
    }

    /// Turn split-mode scroll sync off or on (E-3). Turned on in a split
    /// mode, the preview goes to the place of the editor at once.
    pub fn set_scroll_sync(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.scroll_sync {
            return;
        }
        self.scroll_sync = on;
        if self.scroll_sync_on() && self.pending_place.is_none() {
            self.drive(Side::Editor, cx);
            self.sync_preview_to_editor(cx);
        }
    }

    /// The zoom of this document (E-12).
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Show the editor and the preview at `zoom` (E-12). Each pane that
    /// shows keeps the source line at its top. The panes are hidden until
    /// they have their place, as for a mode change, so the text does not
    /// jump.
    pub fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        // A place that waits for the layout is newer than the panes.
        if self.pending_place.is_none() {
            let editor = self
                .mode
                .shows_editor()
                .then(|| self.editor_top_line(cx))
                .flatten();
            let preview = self
                .mode
                .shows_preview()
                .then(|| self.preview_top_line(cx))
                .flatten();
            if editor.is_some() || preview.is_some() {
                self.pending_place = Some(Place::hidden(editor, preview));
            }
        } else if let Some(place) = &mut self.pending_place {
            // The new line height wraps the lines differently.
            place.hide_panes = true;
        }
        // Also a place that was pending: it needs the new line height.
        self.place_waits_for_render = self.pending_place.is_some();
        self.preview
            .update(cx, |preview, cx| preview.set_zoom(zoom, cx));
        cx.notify();
    }

    /// Whether the next frame hides the panes: a place waits for their
    /// layout and needs them hidden ([`Self::hidden_until_placed`]).
    fn panes_hidden(&self) -> bool {
        self.pending_place.is_some_and(|place| place.hide_panes)
    }

    /// How many frames drew the document with the panes hidden. Tests
    /// read it: a hidden frame shows as a flash (V1.0-09).
    pub fn hidden_frames(&self) -> u64 {
        self.hidden_frames
    }

    /// How many frames drew the document while a place waited, hidden or
    /// not: such a frame shows the panes before they move (V1.0-09).
    /// Tests read it.
    pub fn waiting_frames(&self) -> u64 {
        self.waiting_frames
    }

    /// How many times a pane moved from one frame to the next (editor or
    /// preview scroll). Tests read it: a result that shows already must
    /// not move a pane (V1.0-09).
    pub fn pane_moves(&self) -> u64 {
        self.pane_moves
    }

    /// How many times the preview moved from one frame to the next. Tests
    /// read it: the first click on a result in a block that shows moves
    /// the preview once, with no scroll of the reveal after it (#191). The
    /// editor is not counted here: its scroll reads its new place only
    /// after the layout that applies it, so its move counts a frame late.
    pub fn preview_moves(&self) -> u64 {
        self.preview_moves
    }

    /// The find bar, while it is open.
    pub fn find_bar(&self) -> Option<&Entity<FindBar>> {
        self.find_bar.as_ref()
    }

    /// Show the find bar (⌘F) and focus its find field. The find field
    /// gets the selected editor text, or else keeps the last query
    /// ([`Self::selection_for_find`]). With `replace` (⌥⌘F) the replace
    /// field shows too, and gets the focus if the find field has text and
    /// the bar searches the editor. The bar searches the pane of
    /// [`Self::find_side`]; the mode does not change (V1.0-06). Nothing
    /// happens before the file is loaded.
    pub fn show_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.find_side();
        let selection = self.selection_for_find(window, cx);
        let Some(bar) = self.open_find_bar(side, false, window, cx) else {
            return;
        };
        bar.update(cx, |bar, cx| {
            if let Some(text) = &selection {
                bar.set_literal_query(text, window, cx);
            }
            if replace {
                bar.set_replace_shown(true, cx);
            }
            if replace && !bar.query().text.is_empty() && !bar.searches_preview() {
                bar.focus_replace(window, cx);
            } else {
                bar.focus_query(window, cx);
            }
        });
    }

    /// The pane that ⌘F, ⌘G and ⌘⇧G search in this mode: the editor if it
    /// shows, else (Read mode) the preview. In a split mode the preview
    /// marks the editor matches (owner, PR #167).
    fn find_side(&self) -> Side {
        if self.mode.shows_editor() {
            Side::Editor
        } else {
            Side::Preview
        }
    }

    /// In a split mode, the preview marks the matches of the editor find
    /// bar ([`FindBar::set_mirror`]); in Source mode it does not.
    fn sync_find_mirror(&self, cx: &mut Context<Self>) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let preview = self.mode.shows_preview().then(|| self.preview.clone());
        bar.update(cx, |bar, cx| bar.set_mirror(preview, cx));
    }

    /// The pane that the open find bar searches.
    fn find_bar_side(&self, cx: &App) -> Option<Side> {
        let bar = self.find_bar.as_ref()?;
        Some(if bar.read(cx).searches_preview() {
            Side::Preview
        } else {
            Side::Editor
        })
    }

    /// Select the next match (⌘G). With no find bar, open it with the last
    /// query: it selects the first match after the cursor. The focus stays.
    pub fn find_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_step(true, window, cx);
    }

    /// Select the previous match (⌘⇧G). With no find bar, as
    /// [`Self::find_next`].
    pub fn find_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_step(false, window, cx);
    }

    fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.find_side();
        if let Some(bar) = self
            .find_bar
            .clone()
            .filter(|_| self.find_bar_side(cx) == Some(side))
        {
            bar.update(cx, |bar, cx| {
                if forward {
                    bar.find_next(cx);
                } else {
                    bar.find_previous(cx);
                }
            });
            return;
        }
        let Some(bar) = self.open_find_bar(side, false, window, cx) else {
            return;
        };
        if bar.read(cx).query().text.is_empty() {
            bar.update(cx, |bar, cx| bar.focus_query(window, cx));
        }
    }

    /// The selected editor or preview text, for the find field when the
    /// bar opens (#51 Q2, OQ-5 of #166). `None` keeps the last query:
    /// - neither the editor nor the preview has the focus (the focus is in
    ///   the find bar);
    /// - no selection, or a selection on more than one line (not a usual
    ///   query);
    /// - the selection is a match of the last query: find selects its
    ///   matches, so ⌘F after ⌘G or Esc keeps a regex query.
    fn selection_for_find(&self, window: &Window, cx: &App) -> Option<String> {
        let text = self.selected_line_text(window, cx)?;
        let last_query = self.find_memory.borrow().clone();
        let is_match = matches!(Matcher::new(&last_query), Ok(Some(matcher))
            if matcher.find_all(&text).as_slice() == std::slice::from_ref(&(0..text.len())));
        (!is_match).then_some(text)
    }

    /// The selected text, if the editor or the preview shows, has the
    /// focus and has a selection on one line: the text for the find field
    /// (⌘F) and the Search panel (⌘⇧F). The preview gives its plain text
    /// (OQ-5 of #166).
    pub fn selected_line_text(&self, window: &Window, cx: &App) -> Option<String> {
        let preview = self.preview.read(cx);
        if self.mode.shows_preview() && preview.focus_handle(cx).is_focused(window) {
            let text = preview.selected_text()?;
            return (!text.contains('\n')).then_some(text);
        }
        let editor = self.editor.as_ref().filter(|_| self.mode.shows_editor())?;
        let editor = editor.read(cx);
        if !editor.focus_handle(cx).is_focused(window) {
            return None;
        }
        let text = editor.selected_text().to_string();
        (!text.is_empty() && !text.contains('\n')).then_some(text)
    }

    /// Close the find bar and focus the pane that it searched (Esc). The
    /// buffer does not change (F-11).
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(side) = self.find_bar_side(cx) else {
            return;
        };
        self.drop_find_bar(cx);
        match &self.editor {
            Some(editor) if side == Side::Editor && self.mode.shows_editor() => {
                self.focus_editor(editor, window, cx);
            }
            _ if self.mode.shows_preview() => window.focus(&self.preview.focus_handle(cx), cx),
            _ => {}
        }
        cx.notify();
    }

    /// Remove the find bar and its marks.
    fn drop_find_bar(&mut self, cx: &mut Context<Self>) {
        if let Some(bar) = self.find_bar.take() {
            self.find_bar_subscription = None;
            bar.update(cx, |bar, cx| bar.clear(cx));
        }
    }

    /// The find bar for the pane `side`, made if needed. The mode does not
    /// change (V1.0-06). A bar of the other pane closes, and the new one
    /// has the same query ([`FindMemory`]), replace text and replace field
    /// state. A new bar selects the first match from the selection start,
    /// or with `keep_selection` only marks it ([`FindBar::new`]).
    fn open_find_bar(
        &mut self,
        side: Side,
        keep_selection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<FindBar>> {
        self.document.as_ref()?;
        // The editor gets a new file's text before the bar scans it.
        self.prepare_editor(window, cx);
        let mut replace = (false, gpui::SharedString::default());
        if let Some(bar) = &self.find_bar {
            if self.find_bar_side(cx) == Some(side) {
                return Some(bar.clone());
            }
            let bar = bar.read(cx);
            replace = (bar.replace_shown(), bar.replace_input().read(cx).value());
            self.drop_find_bar(cx);
        }
        let (replace_shown, replace_text) = replace;
        let target = match side {
            Side::Editor => FindTarget::Editor(self.editor.clone()?),
            Side::Preview => FindTarget::Preview(self.preview.clone()),
        };
        let memory = self.find_memory.clone();
        let read_only = self.is_read_only();
        let bar = cx.new(|cx| {
            let mut bar = FindBar::new(target, memory, read_only, keep_selection, window, cx);
            bar.set_replace_shown(replace_shown, cx);
            bar.replace_input()
                .update(cx, |input, cx| input.set_value(replace_text, window, cx));
            bar
        });
        self.find_bar_subscription = Some(cx.subscribe_in(
            &bar,
            window,
            |this, _, event: &FindBarEvent, window, cx| match event {
                FindBarEvent::Close => this.close_find(window, cx),
            },
        ));
        self.find_bar = Some(bar.clone());
        self.sync_find_mirror(cx);
        cx.notify();
        Some(bar)
    }

    /// The notice of the file (read-only or cannot open), if any. It shows
    /// above the panes in all modes (POL-09).
    pub fn notice(&self) -> Option<&gpui::SharedString> {
        self.notice.as_ref()
    }

    /// The change on disk that the tab shows, if any (F-5).
    pub fn disk_notice(&self) -> Option<DiskNotice> {
        self.disk_notice
    }

    /// Whether the file of the tab was deleted on disk (TDD §8.3 step 6).
    pub fn is_deleted_on_disk(&self) -> bool {
        self.disk_notice == Some(DiskNotice::Deleted)
    }

    /// A watch event for the file (F-5, TDD §8.3): compare it with what we
    /// last read or wrote, on the background executor. A clean document
    /// reloads; a dirty one shows a bar; a deleted file shows a bar. This
    /// never writes (F-11).
    pub fn check_disk(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let (Some(path), Some(known)) = (document.path(), document.disk().copied()) else {
            return;
        };
        // A load can have read the file before this change: check again
        // when it shows (#84 review).
        if self.load_task.is_some() {
            self.disk_recheck = true;
            return;
        }
        // Our own write: its events come before the save records the new
        // state. Check again when the save is done.
        if self.writing {
            self.disk_recheck = true;
            return;
        }
        let path = path.to_path_buf();
        let check = cx.background_spawn(async move { disk_change(&path, &known) });
        self.disk_task = Some(cx.spawn(async move |this, cx| {
            let change = check.await;
            let _ = this.update(cx, |this, cx| {
                this.disk_task = None;
                // A load or save changed the known state meanwhile.
                let same = this.document.as_ref().and_then(Document::disk) == Some(&known);
                match change {
                    _ if !same => this.check_disk(cx),
                    Ok(change) => this.disk_checked(change, cx),
                    Err(err) => tracing::warn!("cannot check the file on disk: {err}"),
                }
            });
        }));
    }

    fn disk_checked(&mut self, change: DiskChange, cx: &mut Context<Self>) {
        match change {
            // The file has the bytes that the tab knows: a file that came
            // back, or a change that the other app took back. No bar.
            DiskChange::Same => self.disk_notice = None,
            DiskChange::Touched(state) => {
                if let Some(document) = &mut self.document {
                    document.set_disk(state);
                }
                self.disk_notice = None;
            }
            DiskChange::Changed(_) if !self.is_dirty() => return self.reload(cx),
            DiskChange::Changed(state) => self.disk_notice = Some(DiskNotice::Changed(state)),
            DiskChange::Missing => self.disk_notice = Some(DiskNotice::Deleted),
        }
        cx.notify();
    }

    /// Open the file from disk again (F-5). Unsaved changes are dropped:
    /// call it for a clean document, or when the user chose Reload. The
    /// cursor and the top lines of the panes stay at the same line numbers
    /// (clamped). Reload only reads (F-11).
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path().map(Path::to_path_buf) else {
            return;
        };
        let selection = self.editor.as_ref().map(|editor| {
            let editor = editor.read(cx);
            let range = editor.selected_range();
            let text = editor.text();
            (
                line_and_column(text, range.start),
                line_and_column(text, range.end),
            )
        });
        // The new text can wrap differently (OQ-2 of V1.0-09).
        let place = Place::hidden(
            self.editor_top_line(cx)
                .filter(|_| self.mode.shows_editor()),
            self.preview_top_line(cx)
                .filter(|_| self.mode.shows_preview()),
        );
        self.pending_reload = Some(ReloadPlace { selection, place });
        self.disk_notice = None;
        self.open_file(path, None, cx);
    }

    /// Reload in the disk bar (F-5): ask first, because the reload drops
    /// the unsaved changes and cannot be undone (#54). A clean document
    /// reloads at once.
    pub fn ask_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_dirty() {
            return self.reload(cx);
        }
        if self.reload_prompt.is_some() {
            return;
        }
        let answers = [
            PromptButton::new(strings::DISCARD),
            PromptButton::cancel(strings::CANCEL),
        ];
        let answer = window.prompt(
            PromptLevel::Warning,
            &strings::discard_changes(&self.name()),
            Some(strings::DISCARD_CHANGES_DETAIL),
            &answers,
            cx,
        );
        self.reload_prompt = Some(cx.spawn(async move |this, cx| {
            let discard = answer.await.ok() == Some(0);
            let _ = this.update(cx, |this, cx| {
                this.reload_prompt = None;
                if discard {
                    this.reload(cx);
                }
            });
        }));
    }

    /// Compare in the disk bar (F-5): the window opens a diff of the file
    /// on disk and the text of the tab. The bar stays.
    pub fn compare_with_disk(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.path().map(Path::to_path_buf) {
            cx.emit(DocumentEvent::CompareWithDisk { path });
        }
    }

    /// Keep Mine (F-5): keep the text in the tab. The changed file becomes
    /// the known state, so a save overwrites it with no alert.
    pub fn keep_mine(&mut self, cx: &mut Context<Self>) {
        if let Some(DiskNotice::Changed(state)) = self.disk_notice.take()
            && let Some(document) = &mut self.document
        {
            document.set_disk(state);
        }
        cx.notify();
    }

    /// The mode, layouts, cursor and scroll, to bring a closed tab back.
    pub fn view_state(&self, cx: &App) -> ViewState {
        ViewState {
            mode: self.mode,
            vertical: self.vertical,
            horizontal: self.horizontal,
            // A pending value of a reopened tab is not in its pane yet.
            preview_top: self
                .pending_preview_top
                .unwrap_or_else(|| self.preview.read(cx).scroll_top()),
            editor: self.pending_editor_view.or_else(|| {
                self.editor.as_ref().map(|editor| {
                    let editor = editor.read(cx);
                    let range = editor.selected_range();
                    EditorView {
                        selection: (range.start, range.end),
                        scroll_y: editor.scroll_y_f64(),
                    }
                })
            }),
        }
    }

    /// Use `state` for the next file that opens (⌘⇧T). Call it before
    /// [`Self::open_file`].
    pub fn restore_view(&mut self, state: ViewState, cx: &mut Context<Self>) {
        self.mode = state.mode;
        self.vertical = state.vertical;
        self.horizontal = state.horizontal;
        self.pending_preview_top = Some(state.preview_top);
        self.pending_editor_view = state.editor;
        cx.notify();
    }

    /// Go to a search result (S-4): select the match and scroll each pane
    /// that shows to it. The mode does not change. In Read mode only the
    /// preview scrolls; the editor gets the selection, and shows it when
    /// the mode changes. A file that loads goes to the match when it shows.
    /// In a split mode with scroll sync off, the preview of a file that
    /// already shows keeps its place and only marks the match, as for find
    /// (owner, PR #167).
    ///
    /// `shown`: the tab was the active tab before, so its panes have their
    /// layout at the width they show at. Then the panes go to the match
    /// and the find bar opens now, so the next frame shows the match with
    /// no frame between (V1.0-09). Else the panes are hidden until the
    /// place applies after their layout.
    pub fn go_to_match(
        &mut self,
        target: MatchTarget,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.load_task.is_some() || self.loaded.is_some() || self.document.is_none() {
            self.pending_match = Some(target);
            return;
        }
        let keep_preview = self.mode.is_split() && !self.scroll_sync;
        // A place that waits (a mode change, a zoom) or text that an
        // editor that shows has not got yet needs the next layout.
        let now = shown
            && self.pending_place.is_none()
            && (self.pending_text.is_none() || !self.mode.shows_editor())
            && !self.place_waits_for_render;
        self.place_at_match(target, keep_preview, !now, cx);
        if now {
            // The bar first: in Read mode the reveal needs its current
            // match.
            if let Some(pending) = self.pending_find.take() {
                self.show_match_query(pending, window, cx);
            }
            // The preview shows this match where its last reveal put it (a
            // second click): the place by the fraction of the block would
            // move it, and the reveal back (V1.0-09).
            if self.mode.shows_preview() && self.preview.read(cx).shows_revealed_current() {
                if let Some(place) = &mut self.pending_place {
                    place.preview = None;
                    place.preview_match = None;
                }
                self.reveal_after_place = false;
            }
            self.apply_place(cx);
        }
    }

    /// Select the match of `target` in the text, or put the cursor at the
    /// start of its line if the text there is not a match now, and give the
    /// panes the match line as their place. Never selects text that is not
    /// a match. With `keep_preview` the preview does not move. With
    /// `hide_panes` the panes are hidden until the place applies, as for a
    /// file that loads.
    fn place_at_match(
        &mut self,
        target: MatchTarget,
        keep_preview: bool,
        hide_panes: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = &self.document else {
            return;
        };
        let text = document.text();
        let last_line = text.len_lines(LineType::LF_CR).saturating_sub(1);
        let line = target.line.saturating_sub(1).min(last_line);
        let line_start = text.line_to_byte_idx(line, LineType::LF_CR);
        // From the line start: `^`, `\b` and whole word see the same text
        // before the match as in the full text (a line break or nothing).
        let rest = text.slice(line_start..).to_string();
        let found = Matcher::new(&target.query)
            .ok()
            .flatten()
            .is_some_and(|matcher| matcher.is_match_at(&rest, &target.range));
        let selection = if found {
            line_start + target.range.start..line_start + target.range.end
        } else {
            line_start..line_start
        };
        match &self.editor {
            // The editor has the text: select in it now.
            Some(editor) if self.pending_text.is_none() => {
                let selection = selection.clone();
                editor.update(cx, |editor, cx| editor.set_selected_range(selection, cx));
            }
            // The editor gets the selection with the text. The place below
            // scrolls it.
            _ => {
                self.pending_editor_view = Some(EditorView {
                    selection: (selection.start, selection.end),
                    scroll_y: 0.,
                });
            }
        }
        let line = line as f64;
        // A file that shows keeps its view until the place applies, with
        // no empty frame (V1.0-09); a place that waits keeps its hiding.
        let hide_panes = hide_panes || self.pending_place.is_some_and(|place| place.hide_panes);
        self.pending_place = Some(Place {
            editor: Some((line - MATCH_CONTEXT_LINES).max(0.)),
            preview: (!keep_preview).then_some(line),
            preview_match: (found && !keep_preview).then_some((selection.start, selection.end)),
            hide_panes,
        });
        self.remembered = Remembered::default();
        // In Read mode the preview bar opens (V1.0-06): its current match
        // is the one that shows these source bytes.
        self.pending_find = Some(PendingFind {
            query: target.query.clone(),
            source: found.then_some(selection),
        });
        self.reveal_after_place = !keep_preview;
        cx.notify();
    }

    /// Show the query of a search result in the find bar: it marks all
    /// matches. In a mode with the editor, the bar searches the editor and
    /// the match at the selection is the current one. In Read mode it
    /// searches the preview, and the current match is the one that shows
    /// the source match, if one does; the preview scrolls to it. The
    /// selection and the focus do not change.
    fn show_match_query(
        &mut self,
        pending: PendingFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.is_none() {
            return;
        }
        let side = if self.mode.shows_editor() {
            Side::Editor
        } else {
            Side::Preview
        };
        if let Some(bar) = self.open_find_bar(side, true, window, cx) {
            bar.update(cx, |bar, cx| match side {
                Side::Editor => bar.set_query(pending.query, window, cx),
                Side::Preview => bar.set_query_at_source(pending.query, pending.source, window, cx),
            });
        }
    }

    /// Focus the editor if it shows, else the preview (a tab became
    /// active).
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.editor {
            Some(editor) if self.mode.shows_editor() => self.focus_editor(editor, window, cx),
            _ => window.focus(&self.preview.focus_handle(cx), cx),
        }
    }

    /// Open the file at `path`, and scroll to the heading `anchor` if one is
    /// given. The file loads on the background executor; it is only read
    /// (F-11). The mode and the split layout stay. Edits of the old file
    /// are dropped: only Reload (a file that another app changed) opens a
    /// file in a document that has one.
    pub fn open_file(&mut self, path: PathBuf, anchor: Option<String>, cx: &mut Context<Self>) {
        self.version += 1;
        self.disk_task = None;
        if self.path() != Some(path.as_path()) {
            self.disk_notice = None;
            self.pending_reload = None;
            self.pending_match = None;
            self.pending_find = None;
        }
        let version = self.version;
        self.parse_task = None;
        self.pending_doc = None;
        self.leave_save();
        self.loaded = None;
        let root = self.root.clone();
        // A large file that opens in Source mode needs no preview yet: it
        // shows sooner if the parse runs after it shows (#74). See
        // `show_file` for when a file opens in Source mode.
        let reopened = self.pending_preview_top.is_some() || self.pending_editor_view.is_some();
        let reload = self.path() == Some(path.as_path());
        let opens_in_source = self.mode == ViewMode::Source || (!reopened && !reload);
        // A file that is not Markdown has no preview (F-3).
        let markdown = !FileKind::of(&path).source_only();
        if !reload {
            self.open_started = Some(Instant::now());
        }
        let limits = SettingsStore::global(cx).settings().large_files;
        self.loading_path = Some(path.clone());
        let load = cx.background_spawn(async move {
            load_file(path, root.as_deref(), version, |bytes| {
                !markdown || (opens_in_source && limits.preview_on_save(bytes))
            })
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let loaded = load.await;
            let _ = this.update(cx, |this, cx| {
                if this.is_loading(cx) {
                    // `render` shows it after a frame without the spinner.
                    this.loaded = Some((loaded, anchor));
                    // A view that is not drawn (a tab that is not shown) has
                    // no next frame: show the file after a time instead.
                    this.loading_delay_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(LOADED_SHOW_FALLBACK).await;
                        let _ = this.update(cx, |this, cx| this.show_loaded(cx));
                    }));
                    cx.notify();
                } else {
                    this.end_loading();
                    this.show_file(loaded, anchor, cx);
                }
            });
        }));
        self.loading_since = Some(cx.background_executor().now());
        let delay = loading_indicator_delay(cx);
        // Dropping the task (the load ends) cancels it.
        self.loading_delay_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// Whether a file load shows its indicator: it runs for longer than
    /// [`LOADING_INDICATOR_DELAY`] (#74).
    pub fn is_loading(&self, cx: &App) -> bool {
        self.loading_since.is_some_and(|since| {
            cx.background_executor()
                .now()
                .saturating_duration_since(since)
                >= loading_indicator_delay(cx)
        })
    }

    /// Whether the status bar values of this tab are not there yet: its
    /// file loads and the loading indicator does not show yet. The status
    /// bar keeps the values that it showed last (#133).
    pub fn status_pending(&self, cx: &App) -> bool {
        self.loading_since.is_some() && !self.is_loading(cx)
    }

    /// Whether the editor shows line numbers (`editor.line_numbers`).
    pub fn shows_line_numbers(&self) -> bool {
        self.editor_options
            .is_some_and(|options| options.line_numbers)
    }

    /// Whether the editor wraps long lines: the setting, but never for a
    /// large file (#74).
    pub fn soft_wraps(&self) -> bool {
        self.editor_options.is_some_and(|options| options.soft_wrap)
    }

    /// Whether the loading indicator shows its spinner: not in the last
    /// frame before the file shows (#74).
    pub fn shows_spinner(&self, cx: &App) -> bool {
        self.is_loading(cx) && self.loaded.is_none()
    }

    /// Show the file of a load that ended, after the frame without the
    /// spinner.
    fn show_loaded(&mut self, cx: &mut Context<Self>) {
        if let Some((loaded, anchor)) = self.loaded.take() {
            self.end_loading();
            self.show_file(loaded, anchor, cx);
        }
    }

    /// Log the time from the start of an open to the frame that shows the
    /// file (P-3 spot check), once per open.
    fn log_open_time(&mut self, window: &mut Window) {
        if self.load_task.is_some() || self.loaded.is_some() || self.document.is_none() {
            return;
        }
        let Some(start) = self.open_started.take() else {
            return;
        };
        let name = self.name();
        let mode = self.mode.label();
        window.on_next_frame(move |_, _| {
            let ms = start.elapsed().as_millis();
            tracing::info!(ms, name, mode, "file shows");
        });
    }

    /// No load runs any more: remove the indicator.
    fn end_loading(&mut self) {
        self.load_task = None;
        self.loading_delay_task = None;
        self.loading_since = None;
        self.loading_path = None;
        self.loaded = None;
    }

    fn show_file(&mut self, loaded: LoadedFile, anchor: Option<String>, cx: &mut Context<Self>) {
        let parsed = loaded.parsed;
        let top = self.pending_preview_top.take();
        // A reopened tab keeps its mode, and so does a reload.
        let reopened = top.is_some() || self.pending_editor_view.is_some();
        let reload = self.path() == Some(loaded.path.as_path());
        self.preview.update(cx, |preview, cx| {
            preview.set_document(loaded.path.clone(), loaded.doc, cx);
            if let Some(anchor) = anchor {
                preview.scroll_to_anchor(&anchor, cx);
            } else if let Some(top) = top {
                preview.set_scroll_top(top, cx);
            }
        });
        // Drop a parse of an edit made to the old file during the load.
        self.parse_task = None;
        self.pending_doc = None;
        self.pending_text = Some(
            loaded
                .document
                .as_ref()
                .map(|document| document.text().to_string())
                .unwrap_or_default(),
        );
        self.document = loaded.document;
        self.notice = loaded.notice;
        // A new document starts at version 0 again, and `self.version` can
        // be the one of the load: a size read during the load would stay.
        self.file_size.set(None);
        self.kind = FileKind::of(&loaded.path);
        self.binary = loaded.binary.then_some(loaded.path);
        self.preview_stale = false;
        // A file that is not Markdown shows in Source mode only (F-3), also
        // in a reopened tab.
        if self.kind.source_only() {
            self.mode = ViewMode::Source;
        }
        // A large file opens in Source mode (TDD §11.4): the preview of a
        // large file is slow to show (#67), and it updates only on save.
        if self.preview_on_save(cx) && !reopened && !reload && self.mode != ViewMode::Source {
            self.mode = ViewMode::Source;
        }
        // The editor follows the preview. A reopened tab brings its own
        // editor scroll.
        self.pending_place = self
            .pending_editor_view
            .is_none()
            .then(|| Place::hidden(None, None));
        if let Some(kept) = self.pending_reload.take().filter(|_| reload) {
            if let (Some((start, end)), Some(document)) = (kept.selection, &self.document) {
                let text = document.text();
                self.pending_editor_view = Some(EditorView {
                    selection: (byte_at(text, start), byte_at(text, end)),
                    scroll_y: self.editor_scroll_y,
                });
            }
            self.pending_place = Some(kept.place);
        }
        self.remembered = Remembered::default();
        if reload {
            cx.emit(DocumentEvent::TextChanged);
        }
        if let Some(target) = self.pending_match.take() {
            // A file that loads has no preview place to keep.
            self.place_at_match(target, false, true, cx);
        }
        self.first_parse_pending = !parsed && !self.kind.source_only();
        if self.first_parse_pending {
            // The load skipped the preview parse (#74): the word count and
            // the preview get it now, on the background executor.
            self.parse_now(cx);
        }
        // A watch event came during the load.
        if !self.writing && std::mem::take(&mut self.disk_recheck) {
            self.check_disk(cx);
        }
        // The load can change the mode (Source for a large file).
        self.sync_gutter_shown(cx);
        cx.notify();
    }

    /// Show a new untitled document (⌘N) in `view.new_file_mode` (#172):
    /// a mode with the editor, so the user can type at once. Its first save
    /// asks for a path.
    pub fn new_untitled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.version += 1;
        self.disk_notice = None;
        self.disk_task = None;
        self.end_loading();
        self.parse_task = None;
        self.pending_doc = None;
        self.first_parse_pending = false;
        self.leave_save();
        self.preview_stale = false;
        self.document = Some(Document::untitled());
        self.notice = None;
        self.file_size.set(None);
        self.kind = FileKind::Markdown;
        self.binary = None;
        let path = self.parse_path();
        self.preview.update(cx, |preview, cx| {
            preview.set_document(path, PreviewDoc::default(), cx);
        });
        self.pending_text = Some(String::new());
        let mode = ViewMode::from(SettingsStore::global(cx).settings().view.new_file_mode);
        self.set_mode(mode, window, cx);
    }

    /// The path that relative links of the text start from: the document
    /// path, or a file in the workspace folder for an untitled document.
    fn parse_path(&self) -> PathBuf {
        match (self.path(), &self.root) {
            (Some(path), _) => path.to_path_buf(),
            (None, Some(root)) => root.join(strings::UNTITLED_FILE_NAME),
            (None, None) => PathBuf::from(strings::UNTITLED_FILE_NAME),
        }
    }

    /// Save the document (⌘S, TDD §5.4). A clean document is not written
    /// (F-11). An untitled document asks for a path (Save As). If another
    /// app changed the file, an alert asks: Overwrite, Reload or Cancel.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        if document.path().is_none() {
            return self.save_as(window, cx);
        }
        // A deleted file is saved also with no changes: the save creates
        // it again (TDD §8.3 step 6).
        if self.save_task.is_some() || !(document.is_dirty() || self.is_deleted_on_disk()) {
            return;
        }
        if let Some(job) = document.save_job(None) {
            self.run_save(job, window, cx);
        }
    }

    /// Save as [`Self::save`] does, for the unsaved-changes guard (F-6).
    /// The answer is `true` when the save chain (save panel, alerts, write)
    /// ends and the document has no unsaved changes, else `false`: the user
    /// cancelled, or the write failed.
    pub fn save_and_wait(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<bool> {
        let (sender, receiver) = oneshot::channel();
        self.save_waiters.push(sender);
        self.save(window, cx);
        self.settle_save();
        receiver
    }

    /// If no save, save panel or save alert runs, tell the waiters of
    /// [`Self::save_and_wait`] whether unsaved changes are left.
    fn settle_save(&mut self) {
        if self.save_task.is_some() {
            return;
        }
        let clean = !self.is_dirty();
        for waiter in self.save_waiters.drain(..) {
            // The waiter may have stopped waiting: that is not an error.
            let _ = waiter.send(clean);
        }
    }

    /// Save the document to a path from the macOS save panel (⌘⇧S). The
    /// byte form (BOM, line endings) stays. The panel asks before it
    /// replaces a file.
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_task.is_some() || self.is_read_only() {
            return;
        }
        let path = self.parse_path();
        let dir = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        let name = match self.path() {
            Some(_) => self.name(),
            None => strings::UNTITLED_FILE_NAME.into(),
        };
        let answer = cx.prompt_for_new_path(&dir, Some(&name));
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            let path = match answer.await {
                Ok(Ok(path)) => path,
                Ok(Err(err)) => {
                    tracing::error!("cannot show the save panel: {err:#}");
                    None
                }
                Err(_) => None,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.save_task = None;
                if let Some(path) = path {
                    this.save_to(path, window, cx);
                }
            });
            let _ = this.update(cx, |this, _| this.settle_save());
        }));
    }

    /// Save As to `path`. If another tab shows that file, ask first: a yes
    /// closes that tab after the save (#46 Q3). A tab with unsaved changes
    /// is not replaced (no data loss; the guard F-6 comes in M1-03).
    fn save_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let other = self
            .other_tab
            .clone()
            .filter(|_| self.path() != Some(path.as_path()))
            .and_then(|check| check(&path, cx.entity_id(), cx));
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match other {
            None => {
                if let Some(job) = self.document.as_ref().and_then(|d| d.save_job(Some(path))) {
                    self.run_save(job, window, cx);
                }
            }
            Some(true) => {
                // The answer is not needed: there is only OK.
                drop(window.prompt(
                    PromptLevel::Warning,
                    &strings::replace_dirty_tab(&name),
                    Some(strings::REPLACE_DIRTY_TAB_DETAIL),
                    &[strings::OK],
                    cx,
                ));
            }
            Some(false) => {
                let answers = [
                    PromptButton::new(strings::REPLACE),
                    PromptButton::cancel(strings::CANCEL),
                ];
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &strings::replace_open_tab(&name),
                    Some(strings::REPLACE_OPEN_TAB_DETAIL),
                    &answers,
                    cx,
                );
                self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
                    let replace = answer.await.ok() == Some(0);
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.save_task = None;
                        let job = this.document.as_ref().and_then(|d| d.save_job(Some(path)));
                        if let Some(job) = job.filter(|_| replace) {
                            this.run_save(job, window, cx);
                        }
                    });
                    let _ = this.update(cx, |this, _| this.settle_save());
                }));
            }
        }
    }

    /// A new document takes the place of the old one: close its save panel
    /// or alert, but let a running write finish.
    fn leave_save(&mut self) {
        self.generation += 1;
        if let Some(task) = self.save_task.take()
            && std::mem::take(&mut self.writing)
        {
            task.detach();
        }
        // The changes of the old document were not saved by this chain.
        for waiter in self.save_waiters.drain(..) {
            let _ = waiter.send(false);
        }
    }

    /// Run `job` on the background executor, then record the result. For a
    /// document that was replaced meanwhile, only a failure is shown.
    fn run_save(&mut self, job: SaveJob, window: &mut Window, cx: &mut Context<Self>) {
        let name = job
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let run = cx.background_spawn(async move { job.run() });
        let generation = self.generation;
        self.writing = true;
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = run.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let replaced = this.generation != generation;
                if !replaced {
                    this.save_task = None;
                    this.writing = false;
                }
                let detail = match result {
                    Ok(SaveOutcome::Saved(saved)) => {
                        if !replaced {
                            this.saved(saved, cx);
                        }
                        return;
                    }
                    Ok(SaveOutcome::ChangedOnDisk(_)) if !replaced => {
                        return this.ask_changed_on_disk(window, cx);
                    }
                    Ok(SaveOutcome::ChangedOnDisk(_)) => {
                        strings::SAVE_SKIPPED_CHANGED_DETAIL.to_string()
                    }
                    Err(err) => {
                        tracing::warn!("save {name:?}: {err}");
                        if replaced {
                            strings::save_lost_detail(&err.to_string())
                        } else {
                            strings::save_failed_detail(&err.to_string())
                        }
                    }
                };
                // The answer is not needed: there is only OK.
                drop(window.prompt(
                    PromptLevel::Critical,
                    &strings::save_failed(&name),
                    Some(&detail),
                    &[strings::OK],
                    cx,
                ));
            });
            let _ = this.update(cx, |this, cx| {
                this.settle_save();
                if !this.writing && std::mem::take(&mut this.disk_recheck) {
                    this.check_disk(cx);
                }
            });
        }));
        cx.notify();
    }

    /// Record a done save. After Save As the preview links start from the
    /// new folder, and the window learns the new path.
    fn saved(&mut self, saved: Saved, cx: &mut Context<Self>) {
        let Some(document) = &mut self.document else {
            return;
        };
        let old = document.path().map(Path::to_path_buf);
        let new = saved.path.clone();
        document.mark_saved(saved);
        // The file on disk is the text now.
        self.disk_notice = None;
        let moved = old.as_deref() != Some(new.as_path());
        if moved {
            // Save As can change what the file is (F-3). A file that is not
            // Markdown shows in Source mode only.
            self.kind = FileKind::of(&new);
            if self.kind.source_only() {
                self.mode = ViewMode::Source;
            }
            // Another file: another base, or none.
            self.sync_gutter_shown(cx);
            self.gutter_file_changed(cx);
        }
        // Save As changed the folder of relative links. A large file gets
        // its preview on save (TDD §11.4).
        if moved || self.preview_stale {
            self.parse_now(cx);
        }
        cx.emit(DocumentEvent::Saved { path: new.clone() });
        if moved {
            cx.emit(DocumentEvent::PathChanged { old, new });
        }
        cx.notify();
    }

    /// Another app changed the file: ask before it is overwritten (TDD
    /// §5.4 step 2).
    fn ask_changed_on_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answers = [
            PromptButton::new(strings::OVERWRITE),
            PromptButton::new(strings::RELOAD),
            PromptButton::cancel(strings::CANCEL),
        ];
        let answer = window.prompt(
            PromptLevel::Warning,
            &strings::changed_on_disk(&self.name()),
            Some(strings::CHANGED_ON_DISK_DETAIL),
            &answers,
            cx,
        );
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                this.save_task = None;
                match answer {
                    // Overwrite with the latest text (the user may have
                    // typed meanwhile).
                    Some(0) => {
                        let job = this.document.as_ref().and_then(|d| d.save_job(None));
                        if let Some(job) = job {
                            this.run_save(job.overwrite(), window, cx);
                        }
                    }
                    Some(1) => this.reload(cx),
                    _ => {}
                }
            });
            let _ = this.update(cx, |this, _| this.settle_save());
        }));
    }

    /// Go to `mode`. A mode with the editor makes the editor if it does not
    /// exist, and focuses it; Read mode focuses the preview. The panes keep
    /// their place ([`Self::place_for`]). This never writes to disk (F-11).
    pub fn set_mode(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        // A file that is not Markdown has Source mode only (F-3).
        let mode = if self.kind.source_only() {
            ViewMode::Source
        } else {
            mode
        };
        let old = self.mode;
        if mode.shows_preview() && !old.shows_preview() {
            self.show_preview_again(cx);
        }
        if mode != old {
            self.pending_place = Some(self.place_for(mode, cx));
        }
        self.mode = mode;
        self.sync_gutter_shown(cx);
        self.prepare_editor(window, cx);
        self.move_find_bar(window, cx);
        match &self.editor {
            Some(editor) if mode.shows_editor() => self.focus_editor(editor, window, cx),
            _ => window.focus(&self.preview.focus_handle(cx), cx),
        }
        cx.notify();
    }

    /// After a mode change: the find bar moves to the pane that find
    /// searches in the new mode ([`Self::find_side`]), with its query. It
    /// only marks the matches (no selection, no scroll). The preview marks
    /// the editor matches if it shows.
    fn move_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(side) = self.find_bar_side(cx) else {
            return;
        };
        if side != self.find_side() {
            self.open_find_bar(self.find_side(), true, window, cx);
        }
        self.sync_find_mirror(cx);
    }

    /// Go to the next mode (⌘E).
    pub fn cycle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(self.mode.next(), window, cx);
    }

    /// The place that the panes of `mode` get: each pane that shows now
    /// keeps its top line, and a pane that did not show takes the line of
    /// the other. With scroll sync off, it returns to its remembered line
    /// instead, if there is one ([`Remembered`]). Call it before the mode
    /// changes, while the layout is that of the mode now.
    fn place_for(&mut self, mode: ViewMode, cx: &App) -> Place {
        // A place that waits for the layout is newer than the panes.
        let pending = self.pending_place.unwrap_or_default();
        let editor = self
            .mode
            .shows_editor()
            .then(|| pending.editor.or_else(|| self.editor_top_line(cx)))
            .flatten();
        let preview = self
            .mode
            .shows_preview()
            .then(|| pending.preview.or_else(|| self.preview_top_line(cx)))
            .flatten();
        if !mode.shows_editor() {
            self.remembered.editor = editor;
        }
        if !mode.shows_preview() {
            self.remembered.preview = preview.and_then(|line| self.preview_block_at(line, cx));
        }
        let sync = self.scroll_sync;
        let own_editor = self.remembered.editor.filter(|_| !sync);
        let own_preview =
            self.remembered
                .preview
                .as_ref()
                .filter(|_| !sync)
                .and_then(|(item, fraction)| {
                    let doc = self.preview.read(cx).document();
                    let (ix, same) = doc.find_item(item);
                    doc.line_at_item_fraction(ix, if same { *fraction } else { 0. })
                });
        // The panes of the new mode can have another width.
        Place::hidden(
            mode.shows_editor()
                .then(|| editor.or(own_editor).or(preview))
                .flatten(),
            mode.shows_preview()
                .then(|| preview.or(own_preview).or(editor))
                .flatten(),
        )
    }

    /// The preview block at source line `line`, and how far into it that is.
    fn preview_block_at(&self, line: f64, cx: &App) -> Option<(Item, f32)> {
        let doc = self.preview.read(cx).document();
        let (ix, fraction) = doc.item_fraction_at_line(line)?;
        Some((doc.items.get(ix)?.clone(), fraction))
    }

    /// The preview shows again after Source mode: give it the last parse.
    fn show_preview_again(&mut self, cx: &mut Context<Self>) {
        if let Some(doc) = self.pending_doc.take() {
            self.preview
                .update(cx, |preview, cx| preview.update_document(doc, cx));
        }
    }

    /// Swap the editor and the preview (⌥⌘E, E-2c). Nothing in Read mode
    /// and Source mode.
    /// Each pane keeps its size.
    pub fn swap_sides(&mut self, cx: &mut Context<Self>) {
        if let Some(layout) = self.layout_mut() {
            layout.editor_first = !layout.editor_first;
            cx.notify();
        }
    }

    /// Give the editor `editor_fraction` of the two panes (E-2b), within
    /// the minimum pane size. `panes` is the size of the two panes together
    /// (the split area without the divider), in points.
    pub fn resize_split(&mut self, editor_fraction: f32, panes: Pixels, cx: &mut Context<Self>) {
        let min_pane = match self.mode {
            ViewMode::SplitHorizontal => layout::MIN_PANE_HEIGHT,
            _ => layout::MIN_PANE_WIDTH,
        };
        let min = min_pane / f32::from(panes);
        let max = 1. - min;
        let fraction = if min <= max {
            editor_fraction.clamp(min, max)
        } else {
            // Too small for two panes of the minimum size: half each.
            DEFAULT_VERTICAL_EDITOR_FRACTION
        };
        if let Some(layout) = self.layout_mut() {
            layout.editor_fraction = fraction;
            cx.notify();
        }
    }

    /// Give the split its default size (a double-click on the divider).
    /// The side order stays.
    pub fn reset_split(&mut self, cx: &mut Context<Self>) {
        let mode = self.mode;
        if let Some(layout) = self.layout_mut() {
            layout.editor_fraction = match mode {
                ViewMode::SplitHorizontal => SplitLayout::HORIZONTAL.editor_fraction,
                _ => SplitLayout::VERTICAL.editor_fraction,
            };
            cx.notify();
        }
    }

    fn layout_mut(&mut self) -> Option<&mut SplitLayout> {
        match self.mode {
            ViewMode::Read | ViewMode::Source => None,
            ViewMode::SplitVertical => Some(&mut self.vertical),
            ViewMode::SplitHorizontal => Some(&mut self.horizontal),
        }
    }

    /// Make the editor if the mode shows it and it does not exist, give it
    /// the text of a new file, and apply the editor settings.
    fn prepare_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A file that is not text has no editor (F-3).
        if self.editor.is_none() && self.mode.shows_editor() && self.binary.is_none() {
            self.make_editor(window, cx);
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let options = EditorOptions::from_settings(cx, self.preview_on_save(cx), self.kind);
        let text = self.pending_text.take();
        let read_only = self.is_read_only();
        if text.is_none() && self.editor_options == Some(options) {
            return;
        }
        let set_options = self.editor_options != Some(options);
        let set_highlighting = self
            .editor_options
            .is_some_and(|old| options.new_highlighter(old));
        let factory = set_highlighting.then(|| options.highlighter_factory(cx));
        let text_set = text.is_some();
        // A change of soft wrap wraps the text in the editor at once. So
        // soft wrap goes off before a new text, and on after it: the wrap
        // never runs on a large text (#74).
        let options_first = !options.soft_wrap;
        let apply_options =
            |editor: &mut EditorState, window: &mut Window, cx: &mut Context<EditorState>| {
                if set_options {
                    editor.set_soft_wrap(options.soft_wrap, window, cx);
                    editor.set_line_number(options.line_numbers, window, cx);
                }
            };
        editor.update(cx, |editor, cx| {
            if let Some(factory) = factory {
                editor.set_highlighter_factory(factory, cx);
            }
            if options_first {
                apply_options(editor, window, cx);
            }
            if let Some(text) = text {
                // No `Change` event, and the undo history is cleared.
                // gpui-base still starts the blink again (a focused editor).
                editor.set_value(text, window, cx);
                editor.set_readonly(read_only, cx);
            }
            if !options_first {
                apply_options(editor, window, cx);
            }
        });
        self.editor_options = Some(options);
        self.editor_scroll_y = 0.;
        if text_set {
            // `set_value` sends no event, but it starts the blink again.
            self.pause_idle(cx);
            self.apply_editor_view(cx);
            self.gutter_file_changed(cx);
            // A new text comes with no `Change` event: find in it again.
            // A preview bar scans when the preview gets its text.
            if let Some(bar) = self
                .find_bar
                .as_ref()
                .filter(|_| self.find_bar_side(cx) == Some(Side::Editor))
            {
                bar.update(cx, |bar, cx| {
                    bar.set_read_only(read_only, cx);
                    bar.rescan(cx);
                });
            }
        }
    }

    /// Put a reopened tab's cursor and scroll in the editor. The editor
    /// takes the scroll at its next layout, so this works before it has one.
    fn apply_editor_view(&mut self, cx: &mut Context<Self>) {
        let (Some(view), Some(editor)) = (self.pending_editor_view.take(), &self.editor) else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let (start, end) = view.selection;
            let len = editor.text().len();
            editor.set_selected_range(start.min(len)..end.min(len), cx);
            editor.set_scroll_y_f64(view.scroll_y, cx);
        });
        // Not a user scroll: no scroll sync for it.
        self.editor_scroll_y = view.scroll_y;
    }

    fn make_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = EditorOptions::from_settings(cx, self.preview_on_save(cx), self.kind);
        let text = self.pending_text.take().unwrap_or_default();
        let read_only = self.is_read_only();
        let factory = options.highlighter_factory(cx);
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(highlighter::EDITOR_LANGUAGE)
                .line_number(options.line_numbers)
                .soft_wrap(options.soft_wrap)
                .default_value(text);
            editor.set_highlighter_factory(factory, cx);
            editor.set_readonly(read_only, cx);
            editor
        });
        let idle = self.editor_idle.clone();
        self.editor_subscriptions = vec![
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.pause_idle(cx);
                    this.text_changed(cx);
                }
                InputEvent::Focus => this.start_idle(cx),
                InputEvent::Blur => {
                    // gpui-base stops the blink.
                    this.editor_idle.update(cx, |idle, cx| idle.stop(cx));
                    // The find bar, another tab or another window took the
                    // focus: the popover is for the editor only (#162
                    // review).
                    if this.hunk_popover.take().is_some() {
                        cx.notify();
                    }
                }
                _ => {}
            }),
            // Cursor moves (status bar) and scrolls (scroll sync).
            cx.observe(&editor, |this, _, cx| {
                this.editor_changed(cx);
                cx.notify();
            }),
            // Each keystroke in the focused editor, also one that a key
            // binding takes, as gpui-base resets the blink.
            cx.intercept_keystrokes({
                let editor = editor.downgrade();
                let idle = idle.clone();
                move |_, window, cx| {
                    if editor
                        .upgrade()
                        .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
                    {
                        idle.update(cx, |idle, cx| idle.pause(cx));
                    }
                }
            }),
            // An active window starts the blink of its focused editor.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active()
                    && let Some(editor) = &this.editor
                    && editor.focus_handle(cx).is_focused(window)
                {
                    this.start_idle(cx);
                }
            }),
        ];
        self.editor = Some(editor.clone());
        self.editor_options = Some(options);
        self.editor_scroll_y = 0.;
        if self.document.is_some() {
            self.apply_editor_view(cx);
        }
        self.sync_gutter_shown(cx);
        if let Some(gutter) = self.git_gutter.clone() {
            let (path, text) = self.gutter_file(cx);
            gutter.update(cx, |gutter, cx| gutter.set_editor(&editor, path, text, cx));
        }
    }

    /// The editor text changed: give the new snapshot to the document
    /// (C-1), and parse it after the debounce (E-4, TDD §6.3). Typing never
    /// waits for the parse.
    fn text_changed(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(document)) = (&self.editor, &mut self.document) else {
            return;
        };
        // A rope clone is cheap (C-1).
        let text = editor.read(cx).text().clone();
        document.set_text(text.clone());
        // The popover shows the hunk of the old text.
        self.hunk_popover = None;
        if let Some(gutter) = &self.git_gutter {
            gutter.update(cx, |gutter, cx| gutter.text_changed(text, cx));
        }
        cx.emit(DocumentEvent::TextChanged);
        if self.kind.source_only() {
            // No preview to parse for (F-3).
            cx.notify();
        } else if self.preview_on_save(cx) {
            // A large file: the preview updates on save or ⌘R (TDD §11.4).
            // Drop a parse that waits: it has an old text. If it was the
            // first parse, `first_parse_pending` stays true, so the status
            // bar shows no word count until save or ⌘R (#133).
            self.parse_task = None;
            self.preview_stale = true;
            cx.notify();
        } else {
            self.parse_after_debounce(cx);
        }
    }

    /// Parse the document text again, with no debounce (Save As changed
    /// the folder of relative links).
    fn parse_now(&mut self, cx: &mut Context<Self>) {
        self.parse(Duration::ZERO, cx);
    }

    fn parse_after_debounce(&mut self, cx: &mut Context<Self>) {
        self.parse(PARSE_DEBOUNCE, cx);
    }

    fn parse(&mut self, debounce: Duration, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        // Only Markdown has a preview (F-3).
        if self.kind.source_only() {
            return;
        }
        self.version += 1;
        self.preview_stale = false;
        let version = self.version;
        let text = document.text().clone();
        let path = self.parse_path();
        let root = self.root.clone();
        // Dropping the old task cancels a parse that waits.
        self.parse_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(debounce).await;
            let doc = cx
                .background_spawn(async move {
                    parse_preview(&text.to_string(), version, &path, root.as_deref())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A result for an old version is dropped.
                if this.version != version {
                    return;
                }
                this.parse_task = None;
                this.first_parse_pending = false;
                if this.mode.shows_preview() {
                    this.preview
                        .update(cx, |preview, cx| preview.update_document(doc, cx));
                } else {
                    // Source mode: the status bar reads the word count here.
                    this.pending_doc = Some(doc);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Paste guard (C-7, TDD §7.1): text with `"\r"` goes in with `"\n"`
    /// line endings, as one undo step. Other text pastes as usual.
    fn paste_guard(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_read_only() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if !text.contains('\r') {
            return;
        }
        let Some(editor) = &self.editor else {
            return;
        };
        // The pane also holds the search fields: leave their pastes alone.
        if !editor.focus_handle(cx).is_focused(window) {
            return;
        }
        let clean = sprig_document::normalize_line_endings(&text).into_owned();
        editor.update(cx, |editor, cx| editor.replace(clean, window, cx));
        cx.stop_propagation();
    }

    fn scroll_sync_on(&self) -> bool {
        self.mode.is_split() && self.scroll_sync
    }

    /// The user scrolls `side`: for a short time, scroll events of the other
    /// side are not synced back (TDD §9.2).
    fn drive(&mut self, side: Side, cx: &mut Context<Self>) {
        self.scroll_driver = Some(side);
        self.scroll_driver_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCROLL_DRIVER_HOLD).await;
            let _ = this.update(cx, |this, _| this.scroll_driver = None);
        }));
    }

    /// The editor state changed. If it scrolled, scroll the preview.
    fn editor_changed(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        // A cursor move (keys, a menu command, a click) starts the blink
        // again, also when no key or click shows it to us.
        let selection = {
            let editor = editor.read(cx);
            (editor.cursor(), editor.selected_range())
        };
        if selection != self.editor_selection {
            self.editor_selection = selection;
            self.pause_idle(cx);
        }
        // The popover stands at the place of the click: a scroll closes it.
        if self
            .hunk_popover
            .as_ref()
            .is_some_and(|popover| popover.scroll() != editor.read(cx).scroll_offset())
        {
            self.hunk_popover = None;
            cx.notify();
        }
        if self.pending_place.is_some() || self.placing_editor {
            // Draw again: `laid_out` runs after the layout.
            cx.notify();
            return;
        }
        let y = editor.read(cx).scroll_y_f64();
        if y == self.editor_scroll_y {
            return;
        }
        self.editor_scroll_y = y;
        self.remembered.preview = None;
        if !self.scroll_sync_on() || self.scroll_driver == Some(Side::Preview) {
            return;
        }
        self.drive(Side::Editor, cx);
        self.sync_preview_to_editor(cx);
    }

    /// The panes have a new layout. The editor applies a scroll only in its
    /// layout, so this is where its new position can be read.
    fn laid_out(&mut self, cx: &mut Context<Self>) {
        if self.pending_place.is_some() {
            self.apply_place(cx);
        } else if self.placing_editor {
            self.placing_editor = false;
            self.placing_editor_line = None;
            if let Some(editor) = &self.editor {
                self.editor_scroll_y = editor.read(cx).scroll_y_f64();
            }
        } else if self.mode.shows_editor() {
            self.editor_changed(cx);
        }
    }

    /// Whether the preview model is of the current text: no parse waits,
    /// runs or waits to show, and a large file has no edits that only a
    /// save or ⌘R shows (TDD §11.4).
    fn preview_has_text(&self) -> bool {
        self.parse_task.is_none() && self.pending_doc.is_none() && !self.preview_stale
    }

    /// Gives the panes the pending place. It runs after their layout,
    /// because a new width wraps the lines differently.
    fn apply_place(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.pending_place else {
            return;
        };
        if self.place_waits_for_render {
            return;
        }
        let editor = self.editor.clone().filter(|_| self.mode.shows_editor());
        // Wait for the first layout of a new editor.
        if self.mode.shows_editor()
            && editor
                .as_ref()
                .is_none_or(|editor| editor.read(cx).line_height().is_none())
        {
            return;
        }
        self.pending_place = None;
        // The editor scroll below is not a user scroll: it does not drive
        // the preview. The user can scroll the preview at once.
        self.drive(Side::Preview, cx);
        if let Some(line) = place.preview.filter(|_| self.mode.shows_preview()) {
            // A search match that the last frame drew: its exact place, so
            // the reveal after it does not scroll again (#191). Not while
            // the preview model is older than the text: the bytes of the
            // match would map through its old source map.
            let exact = self.preview_has_text()
                && place.preview_match.is_some_and(|(start, end)| {
                    self.preview
                        .update(cx, |preview, cx| preview.place_at_source(&(start..end), cx))
                });
            let target = (!exact)
                .then(|| self.preview.read(cx).document().item_fraction_at_line(line))
                .flatten();
            if let Some((item_ix, fraction)) = target {
                self.preview.update(cx, |preview, cx| {
                    preview.place_at_fraction(item_ix, fraction, cx)
                });
            }
        }
        if std::mem::take(&mut self.reveal_after_place) && self.mode.shows_preview() {
            self.preview
                .update(cx, |preview, cx| preview.reveal_current(cx));
        }
        if editor.is_some() {
            let line = place.editor.or_else(|| self.preview_top_line(cx));
            if let Some(line) = line {
                self.scroll_editor_to_line(line, cx);
            }
            self.placing_editor = true;
            self.placing_editor_line = line;
        } else {
            // No editor shows: no layout of it to wait for.
            self.placing_editor = false;
            self.placing_editor_line = None;
        }
        // Draw again: the panes are hidden until now
        // (`hidden_until_placed`). Also if nothing scrolled, as for a new
        // file in Read mode (#69).
        cx.notify();
    }

    /// An empty element after the panes: its prepaint comes after their
    /// layout. Only needed for a pending place and for the editor.
    fn after_layout(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let view = cx.weak_entity();
        (self.pending_place.is_some() || self.mode.shows_editor()).then(|| {
            canvas(
                move |_, window, cx| {
                    window.defer(cx, move |_, cx| {
                        // An error means that the document closed.
                        let _ = view.update(cx, |this, cx| this.laid_out(cx));
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
        })
    }

    fn on_preview_event(
        &mut self,
        _: Entity<PreviewView>,
        event: &PreviewEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            PreviewEvent::OpenFile { path, anchor } => cx.emit(DocumentEvent::OpenFile {
                path: path.clone(),
                anchor: anchor.clone(),
            }),
            // The find bar of the preview scans the new text itself.
            PreviewEvent::TextChanged => {}
            PreviewEvent::Scrolled => {
                self.remembered.editor = None;
                if self.editor.is_none()
                    || !self.scroll_sync_on()
                    || self.scroll_driver == Some(Side::Editor)
                {
                    return;
                }
                self.drive(Side::Preview, cx);
                self.sync_editor_to_preview(cx);
            }
        }
    }

    /// Scroll the preview to the source position at the top of the editor:
    /// the same fraction of the block (TDD §9.2).
    fn sync_preview_to_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(line) = self.editor_top_line(cx) {
            self.scroll_preview_to_line(line, cx);
        }
    }

    /// Scroll the editor to the source position at the top of the preview.
    fn sync_editor_to_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(line) = self.preview_top_line(cx) {
            self.scroll_editor_to_line(line, cx);
        }
    }

    /// The source position (a line number with a fraction) at the top of
    /// the editor, once it has a layout.
    fn editor_top_line(&self, cx: &App) -> Option<f64> {
        if let Some(line) = self.placing_editor_line.filter(|_| self.placing_editor) {
            return Some(line);
        }
        let editor = self.editor.as_ref()?.read(cx);
        let line_height = editor.line_height()?;
        let top = (-editor.scroll_y_f64()).max(0.) / f64::from(f32::from(line_height));
        let row = top.floor() as usize;
        let display = editor.display_map();
        let line = display.display_row_to_buffer_line(row);
        let rows = display
            .buffer_line_to_display_row_range(line)
            .unwrap_or(row..row + 1);
        let in_line =
            (row.saturating_sub(rows.start) as f64 + top.fract()) / rows.len().max(1) as f64;
        Some(line as f64 + in_line)
    }

    /// The source position at the top of the preview.
    fn preview_top_line(&self, cx: &App) -> Option<f64> {
        let preview = self.preview.read(cx);
        preview
            .scroll_fraction()
            .and_then(|(ix, fraction)| preview.document().line_at_item_fraction(ix, fraction))
    }

    fn scroll_preview_to_line(&mut self, source_line: f64, cx: &mut Context<Self>) {
        let target = self
            .preview
            .read(cx)
            .document()
            .item_fraction_at_line(source_line);
        if let Some((item_ix, fraction)) = target {
            self.preview.update(cx, |preview, cx| {
                preview.scroll_to_fraction(item_ix, fraction, cx)
            });
        }
    }

    fn scroll_editor_to_line(&mut self, source_line: f64, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let Some(line_height) = editor.line_height() else {
                return;
            };
            let display = editor.display_map();
            let last_line = display.buffer_line_count().saturating_sub(1);
            let line = (source_line.floor() as usize).min(last_line);
            let rows = display
                .buffer_line_to_display_row_range(line)
                .unwrap_or_else(|| {
                    let row = display.buffer_line_to_display_row(line);
                    row..row + 1
                });
            let row = rows.start as f64 + source_line.fract() * rows.len().max(1) as f64;
            editor.set_scroll_y_f64(-(row * f64::from(f32::from(line_height))), cx);
        });
    }

    fn drag_divider(
        &mut self,
        event: &DragMoveEvent<DraggedDivider>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.drag(cx).0 != cx.entity_id() {
            return;
        }
        let (bounds, position) = (event.bounds, event.event.position);
        let (offset, size) = match self.mode {
            ViewMode::SplitHorizontal => (position.y - bounds.top(), bounds.size.height),
            _ => (position.x - bounds.left(), bounds.size.width),
        };
        // The center of the divider follows the mouse.
        let offset = offset - px(layout::DIVIDER_HIT_SIZE / 2.);
        let panes = size - px(layout::DIVIDER_HIT_SIZE);
        if panes <= px(0.) {
            return;
        }
        let first = offset / panes;
        let editor_first = self.layout_mut().is_some_and(|layout| layout.editor_first);
        let fraction = if editor_first { first } else { 1. - first };
        self.resize_split(fraction, panes, cx);
    }

    fn render_divider(&self, vertical: bool, cx: &Context<Self>) -> impl IntoElement {
        let line = cx.theme().border;
        let entity_id = cx.entity_id();
        let divider = div()
            .id("split-divider")
            .debug_selector(|| "split-divider".into())
            .flex_none()
            .flex()
            .justify_center()
            .items_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        this.reset_split(cx);
                    }
                }),
            )
            .on_drag(DraggedDivider(entity_id), |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            });
        if vertical {
            divider
                .w(px(layout::DIVIDER_HIT_SIZE))
                .h_full()
                .cursor_col_resize()
                .child(div().w(px(layout::DIVIDER_LINE_SIZE)).h_full().bg(line))
        } else {
            divider
                .h(px(layout::DIVIDER_HIT_SIZE))
                .w_full()
                .cursor_row_resize()
                .child(div().h(px(layout::DIVIDER_LINE_SIZE)).w_full().bg(line))
        }
    }

    fn render_editor(&self, editor: &Entity<EditorState>, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .id("editor-pane")
            .debug_selector(|| "editor-pane".into())
            .size_full()
            .capture_action(cx.listener(Self::paste_guard))
            // The Markdown commands are for Markdown only (F-3): in other
            // files the menu items are off and the keys go to the editor.
            .when(!self.kind.source_only(), |pane| {
                pane
                    // Before the editor: list continuation and list indent
                    // (E-10).
                    .capture_action(cx.listener(Self::list_enter))
                    .capture_action(cx.listener(Self::list_indent))
                    .capture_action(cx.listener(Self::list_outdent))
                    // Format menu (E-10): enabled only where the editor
                    // shows.
                    .on_action(cx.listener(Self::toggle_bold))
                    .on_action(cx.listener(Self::toggle_italic))
                    .on_action(cx.listener(Self::toggle_inline_code))
                    .on_action(cx.listener(Self::insert_link))
                    .on_action(cx.listener(Self::set_heading))
                    .on_action(cx.listener(Self::toggle_bullet_list))
                    .on_action(cx.listener(Self::toggle_numbered_list))
                    .on_action(cx.listener(Self::toggle_task_list))
                    .on_action(cx.listener(Self::toggle_quote))
                    // Enabled only on heading lines: on other lines it
                    // would do nothing.
                    .when(self.selection_has_heading(cx), |pane| {
                        pane.on_action(cx.listener(Self::remove_heading))
                    })
            })
            // G-14: only where a revert can change the text.
            .when(self.can_revert_hunk(cx), |pane| {
                pane.on_action(cx.listener(Self::revert_hunk_at_cursor))
            })
            .when(self.hunk_popover.is_some(), |pane| {
                pane.capture_key_down(cx.listener(Self::hunk_popover_key))
            })
            .bg(cx.theme().background)
            .children(
                self.find_bar
                    .clone()
                    .filter(|_| self.find_bar_side(cx) == Some(Side::Editor)),
            )
            .children(self.render_hunk_popover(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    // Before the editor: a click on a git mark (G-14).
                    .capture_any_mouse_down(cx.listener(Self::gutter_mouse_down))
                    // A click in the editor starts the blink again, also
                    // when the cursor does not move.
                    .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.pause_idle(cx)))
                    .child(
                        self.hidden_until_placed(
                            // No input box look (fill, border, corners): the pane is
                            // the editor.
                            Editor::new(editor)
                                .text_size(self.zoom.apply(cx.theme().mono_font_size))
                                .h_full()
                                .appearance(false)
                                .readonly(self.is_read_only()),
                        ),
                    ),
            )
    }

    /// The notice of the file (read-only or cannot open), full width above
    /// the panes, in all modes (POL-09).
    fn render_notice_bar(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let notice = self.notice.clone()?;
        let theme = cx.theme();
        Some(
            div()
                .id("notice-bar")
                .debug_selector(|| "notice-bar".into())
                .w_full()
                .flex_none()
                .px(px(layout::BAR_PADDING_X))
                .py(px(layout::BAR_GAP))
                .bg(theme.warning.opacity(NOTICE_BACKGROUND_OPACITY))
                .border_b_1()
                .border_color(theme.border)
                .text_color(theme.foreground)
                .child(notice),
        )
    }

    /// The bar for a change of the file on disk (F-5, TDD §8.3): changed
    /// with unsaved changes (Compare, Reload, Keep Mine), or deleted.
    fn render_disk_bar(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let notice = self.disk_notice?;
        let theme = cx.theme();
        let bar = h_flex()
            .id("disk-bar")
            .debug_selector(|| "disk-bar".into())
            .w_full()
            .flex_none()
            .gap(px(layout::BAR_GAP))
            .px(px(layout::BAR_PADDING_X))
            .py(px(layout::FIND_BAR_PADDING_Y))
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border);
        // The message is a warning, as the settings warnings; the buttons
        // keep their own colors.
        let message = |text: &'static str| div().flex_1().text_color(theme.warning).child(text);
        Some(match notice {
            // Save is the title bar button (owner: no second one here).
            DiskNotice::Deleted => bar.child(message(strings::DELETED_ON_DISK_BAR)),
            DiskNotice::Changed(_) => bar
                .child(message(strings::CHANGED_ON_DISK_BAR))
                .child(
                    Button::new("disk-compare")
                        .debug_selector(|| "disk-compare".into())
                        .small()
                        .ghost()
                        .label(strings::COMPARE_WITH_DISK)
                        .on_click(cx.listener(|this, _, _, cx| this.compare_with_disk(cx))),
                )
                .child(
                    Button::new("disk-reload")
                        .debug_selector(|| "disk-reload".into())
                        .small()
                        .label(strings::RELOAD_FROM_DISK)
                        .on_click(cx.listener(|this, _, window, cx| this.ask_reload(window, cx))),
                )
                .child(
                    Button::new("disk-keep-mine")
                        .debug_selector(|| "disk-keep-mine".into())
                        .small()
                        .ghost()
                        .label(strings::KEEP_MINE)
                        .on_click(cx.listener(|this, _, _, cx| this.keep_mine(cx))),
                ),
        })
    }

    /// While a file loads: a cover over the panes with a spinner and
    /// "Loading…" (#74). The old content does not show meanwhile.
    fn render_loading(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        self.is_loading(cx).then(|| {
            h_flex()
                .id("loading")
                .debug_selector(|| "loading".into())
                .absolute()
                .inset_0()
                .justify_center()
                .items_center()
                .gap(px(layout::BAR_GAP))
                .bg(theme.background)
                .text_color(theme.muted_foreground)
                .when(self.loaded.is_none(), |this| {
                    this.child(
                        div()
                            .debug_selector(|| "loading-spinner".into())
                            .child(loading_spinner().small().color(theme.muted_foreground)),
                    )
                })
                .child(strings::LOADING)
        })
    }

    /// The notice of a file that is not text (F-3), with a button that
    /// opens it in its default app.
    fn render_binary(&self, path: &Path, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let path = path.to_path_buf();
        v_flex()
            .id("binary-file")
            .debug_selector(|| "binary-file".into())
            .size_full()
            .justify_center()
            .items_center()
            .gap(px(layout::BAR_GAP))
            .bg(theme.background)
            .child(
                div()
                    .text_color(theme.foreground)
                    .child(strings::BINARY_FILE),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(strings::BINARY_FILE_DETAIL),
            )
            .child(
                div()
                    .debug_selector(|| "open-with-default-app".into())
                    .child(
                        Button::new("open-with-default-app")
                            .label(strings::OPEN_WITH_DEFAULT_APP)
                            .on_click(move |_, _, cx| cx.open_with_system(&path)),
                    ),
            )
    }

    /// The preview pane, with the find bar above it when the bar searches
    /// the preview (V1.0-06).
    fn render_preview(&self, cx: &Context<Self>) -> impl IntoElement {
        // In a split mode the editor keeps the focus: a click in the
        // preview does not take it. Set here, so that each mode change,
        // also one at load or restore, sets it.
        self.preview
            .read(cx)
            .set_focus_on_click(!self.mode.shows_editor());
        let bar = self
            .find_bar
            .clone()
            .filter(|_| self.find_bar_side(cx) == Some(Side::Preview));
        v_flex()
            .id("preview-pane-content")
            .size_full()
            .bg(cx.theme().background)
            // In a split mode the preview does not take the focus, so a
            // click in it gives the focus to the editor if the focus is out
            // of the document (the sidebar), as a click in a pane does
            // (review of #167). The preview runs its listener first.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.mode.shows_editor()
                        && !this.focus_handle.contains_focused(window, cx)
                        && let Some(editor) = &this.editor
                    {
                        this.focus_editor(editor, window, cx);
                    }
                }),
            )
            .children(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.hidden_until_placed(self.preview.clone())),
            )
    }

    /// `pane` in a wrapper that hides it until the panes have their place.
    /// Until then, a pane has the scroll of its last layout, which can have
    /// another width (other line wraps), so the first frame shows other
    /// text. A hidden element still gets its layout, which the place needs,
    /// but it does not paint. The parent paints the background.
    fn hidden_until_placed(&self, pane: impl IntoElement) -> gpui::Div {
        let wrapper = div().size_full();
        let wrapper = if self.panes_hidden() {
            wrapper.invisible()
        } else {
            wrapper
        };
        wrapper.child(pane)
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.place_waits_for_render = false;
        if self.loaded.is_some() {
            // This frame draws the indicator without its spinner; the file
            // shows in the next one.
            let this = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.show_loaded(cx));
            });
        }
        self.log_open_time(window);
        self.prepare_editor(window, cx);
        if let Some(pending) = self.pending_find.take() {
            self.show_match_query(pending, window, cx);
        }
        if self.panes_hidden() {
            self.hidden_frames += 1;
        }
        if self.pending_place.is_some() {
            self.waiting_frames += 1;
        }
        let scroll = (
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).scroll_y_f64()),
            self.preview.read(cx).scroll_top(),
        );
        if let Some(last) = self.drawn_scroll.replace(scroll) {
            if last != scroll {
                self.pane_moves += 1;
            }
            if last.1 != scroll.1 {
                self.preview_moves += 1;
            }
        }
        // The disk bar above the panes; the panes take the rest.
        let root = v_flex()
            .id("document")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .children(self.render_disk_bar(cx))
            .children(self.render_notice_bar(cx));
        let body = |content: gpui::AnyElement| div().flex_1().min_h_0().w_full().child(content);
        if let Some(path) = &self.binary {
            return root
                .child(body(self.render_binary(path, cx).into_any_element()))
                .children(self.render_loading(cx));
        }
        // With no document (the file cannot be read), the preview shows
        // why, also in Source mode.
        if let Some(editor) = self
            .editor
            .clone()
            .filter(|_| self.mode == ViewMode::Source && self.document.is_some())
        {
            return root
                .child(body(self.render_editor(&editor, cx).into_any_element()))
                .children(self.after_layout(cx))
                .children(self.render_loading(cx));
        }
        let (Some(editor), Some(layout)) = (self.editor.clone(), self.layout_mut().copied()) else {
            return root
                .child(body(self.render_preview(cx).into_any_element()))
                .children(self.after_layout(cx))
                .children(self.render_loading(cx));
        };
        let vertical = self.mode == ViewMode::SplitVertical;
        let editor_pane = div()
            .id("editor")
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.render_editor(&editor, cx));
        let preview_pane = div()
            .id("preview-pane")
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.render_preview(cx));
        let (first, second, first_fraction) = if layout.editor_first {
            (editor_pane, preview_pane, layout.editor_fraction)
        } else {
            (preview_pane, editor_pane, 1. - layout.editor_fraction)
        };
        // The panes share the space next to the divider by their fractions.
        let pane = |mut pane: gpui::Stateful<gpui::Div>, fraction: f32| {
            let style = pane.style();
            style.flex_grow = Some(fraction);
            style.flex_shrink = Some(1.);
            style.flex_basis = Some(relative(0.).into());
            if vertical {
                pane.h_full()
            } else {
                pane.w_full()
            }
        };
        let first = pane(first, first_fraction);
        let second = pane(second, 1. - first_fraction);
        let split = if vertical {
            h_flex().child(first)
        } else {
            v_flex().child(first)
        };
        let split = split
            .id("split")
            .size_full()
            .on_drag_move(cx.listener(Self::drag_divider))
            .child(self.render_divider(vertical, cx))
            .child(second);
        root.child(body(split.into_any_element()))
            .children(self.after_layout(cx))
            .children(self.render_loading(cx))
    }
}

/// The editor row of a click in the gutter (G-14): on the mark strip, the
/// line numbers or the margin, so the whole gutter beside a marked line
/// opens its popover. Not on a fold icon: that click folds.
fn gutter_row(editor: &EditorState, position: Point<Pixels>) -> Option<usize> {
    match editor.hit_test(position)? {
        InputHit {
            area: InputHitArea::Gutter { column, .. },
            row,
            ..
        } if column != Some(GutterColumn::FoldIcons) => row,
        _ => None,
    }
}

/// The line and the byte in the line of byte `offset` of `text`.
fn line_and_column(text: &Rope, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let line = text.byte_to_line_idx(offset, LineType::LF_CR);
    (line, offset - text.line_to_byte_idx(line, LineType::LF_CR))
}

/// The byte offset of (line, byte in the line) in `text`, clamped to the
/// text and to the line, at a character boundary (a reload, TDD §8.3).
fn byte_at(text: &Rope, (line, column): (usize, usize)) -> usize {
    let last_line = text.len_lines(LineType::LF_CR).saturating_sub(1);
    let line = line.min(last_line);
    let start = text.line_to_byte_idx(line, LineType::LF_CR);
    let end = if line < last_line {
        // Before the line break.
        text.line_to_byte_idx(line + 1, LineType::LF_CR) - 1
    } else {
        text.len()
    };
    text.floor_char_boundary((start + column).min(end))
}

/// How strong the warning color is behind the notice text of the notice
/// bar: light enough that the text stays easy to read in both themes.
const NOTICE_BACKGROUND_OPACITY: f32 = 0.15;
