//! The typed settings and their defaults.
//!
//! All default values are here, and only here. Themes (TDD §12.1) and the
//! views read fonts and sizes from [`Settings`]; themes do not hold fonts.

use std::{ops::RangeInclusive, path::PathBuf};

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

/// Font family value that means "the macOS system font": San Francisco for
/// the UI and the preview, the system monospaced font (SF Mono) for the
/// editor (#173). The UI crate maps it to the name that the text system
/// knows.
pub const SYSTEM_FONT: &str = "system";

/// Default appearance (A-2): follow macOS.
pub const DEFAULT_APPEARANCE: Appearance = Appearance::System;

/// Default look of the title bar mode switch: icons only, the mode name
/// in the tooltip (owner decision on #63).
pub const DEFAULT_MODE_SWITCH: ModeSwitch = ModeSwitch::Icons;

/// Default view mode of a Markdown file that opens in a new tab (PRD
/// §7.4, #58 Q2): Read, as in M0.
pub const DEFAULT_OPEN_FILE_MODE: OpenFileMode = OpenFileMode::Read;

/// Default view mode of a new untitled file (⌘N, #172): editor and
/// preview side by side, so the user can type at once and see the preview.
pub const DEFAULT_NEW_FILE_MODE: NewFileMode = NewFileMode::SplitVertical;

/// Default of `view.restore_view_state` (POL-07, #182): a file that opens
/// again gets back the mode, split layouts, cursor and scroll that it had
/// when its tab closed, as in VS Code.
pub const DEFAULT_RESTORE_VIEW_STATE: bool = true;

/// Default for a file outside all open workspaces (F-1): it opens as a tab,
/// and no folder opens for it (#57 Q1).
pub const DEFAULT_OPEN_OUTSIDE_WORKSPACE: OpenOutsideWorkspace = OpenOutsideWorkspace::Tab;

/// Default layout of a new diff tab (G-7, #126 Q2): two columns.
pub const DEFAULT_DIFF_LAYOUT: DiffLayout = DiffLayout::SideBySide;

/// Default: the status bar shows no frame rate counter (P-4, P-8; #140).
/// It is a tool for checks, not for daily use.
pub const DEFAULT_SHOW_FPS: bool = false;

/// Default: the status bar shows the zoom of the window when it is not
/// 100% (E-12, POL-06).
pub const DEFAULT_SHOW_ZOOM: bool = true;

/// Default: the status bar shows the word count / file size item (POL-06).
pub const DEFAULT_SHOW_WORD_COUNT: bool = true;

/// Default value of the word count / file size item in a new window: the
/// word count, as before POL-06.
pub const DEFAULT_WORD_COUNT_ITEM: WordCountItem = WordCountItem::Words;

/// Default UI font: the system font.
pub const DEFAULT_UI_FONT_FAMILY: &str = SYSTEM_FONT;
/// Default UI font size in points: the macOS default for app text.
pub const DEFAULT_UI_FONT_SIZE: f32 = 13.;

/// Default editor font: the system monospaced font (#173). Every Mac has
/// it; a font named "SF Mono" loads only when the user installed it.
pub const DEFAULT_EDITOR_FONT_FAMILY: &str = SYSTEM_FONT;
/// Default editor font size in points.
pub const DEFAULT_EDITOR_FONT_SIZE: f32 = 14.;
/// Default: long lines wrap in the editor.
pub const DEFAULT_SOFT_WRAP: bool = true;
/// Default: the editor shows line numbers.
pub const DEFAULT_LINE_NUMBERS: bool = true;
/// Default: in a split mode, the editor and the preview scroll together
/// (E-3).
pub const DEFAULT_SCROLL_SYNC: bool = true;
/// Default: the editor colors the Markdown source (M-7). Off: plain text in
/// one color, in all modes (owner decision on #49).
pub const DEFAULT_MARKDOWN_HIGHLIGHTING: bool = true;

/// Default preview font: the system font.
pub const DEFAULT_PREVIEW_FONT_FAMILY: &str = SYSTEM_FONT;
/// Default preview font size in points.
pub const DEFAULT_PREVIEW_FONT_SIZE: f32 = 16.;
/// Default largest width of the preview content in points: the largest
/// value, so by default the content fills the pane (owner decision on #26).
/// A smaller value makes a centered column of text.
pub const DEFAULT_PREVIEW_CONTENT_WIDTH: f32 = MAX_CONTENT_WIDTH;

/// Default: the preview loads remote images (PRD M-5). On: no request to
/// any image server.
pub const DEFAULT_BLOCK_REMOTE_IMAGES: bool = false;

/// Smallest preview content width in points: near the smallest pane width.
pub const MIN_CONTENT_WIDTH: f32 = 200.;
/// Largest preview content width in points: wider than any screen.
pub const MAX_CONTENT_WIDTH: f32 = 10_000.;

/// Bytes in one MB of the large-file limits.
pub const BYTES_PER_MB: u64 = 1024 * 1024;

/// Default size in MB above which a file opens in Source mode and the
/// preview updates only on save or Refresh Preview (TDD §11.4, P-3). At
/// 5 MB a preview parse takes 90–340 ms (issue #49 measurement), too slow
/// for each edit.
pub const DEFAULT_PREVIEW_ON_SAVE_MB: u32 = 5;
/// Default size in MB above which the editor shows no inline Markdown
/// styles, only block styles (TDD §11.4, P-3).
pub const DEFAULT_PLAIN_SOURCE_MB: u32 = 10;
/// Large-file limits that the settings accept, in MB. Below 1 MB, normal
/// files lose features; above 100 MB, the limits do nothing useful.
pub const LARGE_FILE_MB_RANGE: RangeInclusive<u32> = 1..=100;

/// Font sizes that the settings accept, in points. Smaller text cannot be
/// read; larger text does not fit a line of the smallest pane.
pub const FONT_SIZE_RANGE: RangeInclusive<f32> = 6.0..=72.0;

/// Preview content widths that the settings accept, in points.
pub const CONTENT_WIDTH_RANGE: RangeInclusive<f32> = MIN_CONTENT_WIDTH..=MAX_CONTENT_WIDTH;

/// All user settings (K-1). Every field has a default, so an empty file or
/// a file with some keys gives a full `Settings`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Light, dark, or follow macOS (A-2).
    pub appearance: Appearance,
    /// Font of the app UI: sidebar, bars, menus in the window (A-9).
    pub ui: UiSettings,
    /// The view of a new tab (PRD §7.4).
    pub view: ViewSettings,
    /// The source editor (A-9).
    pub editor: EditorSettings,
    /// The rendered preview (A-9).
    pub preview: PreviewSettings,
    /// Features that turn off for large files (TDD §11.4, P-3).
    pub large_files: LargeFileSettings,
    /// How files open (F-1).
    pub files: FileSettings,
    /// The git program (TDD §10.2).
    pub git: GitSettings,
    /// The diff view (G-7, G-8).
    pub diff: DiffSettings,
}

/// Appearance of the app (A-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Follow the macOS appearance.
    System,
}

impl Default for Appearance {
    fn default() -> Self {
        DEFAULT_APPEARANCE
    }
}

/// How the title bar mode switch (Read, Split V, Split H, Source) shows its
/// buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSwitch {
    /// An icon only; the mode name is in the tooltip.
    Icons,
    /// An icon and the mode name.
    IconsAndLabels,
}

impl Default for ModeSwitch {
    fn default() -> Self {
        DEFAULT_MODE_SWITCH
    }
}

/// What the word count / file size item of the status bar shows (POL-06).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WordCountItem {
    /// The word count ("1,204 words"). A file that is not Markdown has no
    /// word count: it shows its size.
    Words,
    /// The file size ("12.4 KB").
    Size,
}

impl WordCountItem {
    /// The other value: a click on the item changes to it.
    pub fn toggled(self) -> Self {
        match self {
            Self::Words => Self::Size,
            Self::Size => Self::Words,
        }
    }
}

impl Default for WordCountItem {
    fn default() -> Self {
        DEFAULT_WORD_COUNT_ITEM
    }
}

/// The view mode that a Markdown file opens in, in a new tab (K-2, PRD
/// §7.4). A file that is not Markdown opens in Source mode only (F-3), and
/// a large file in Source mode (TDD §11.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenFileMode {
    /// The preview only (E-1).
    Read,
    /// Editor and preview side by side (E-2).
    SplitVertical,
    /// Editor and preview one above the other (E-2a).
    SplitHorizontal,
    /// The editor only (E-1a).
    Source,
}

impl Default for OpenFileMode {
    fn default() -> Self {
        DEFAULT_OPEN_FILE_MODE
    }
}

/// The view mode of a new untitled file (⌘N, #172). Each mode shows the
/// editor: in Read mode the user could not type. `"read"` is a bad value
/// (the settings file is not used, K-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewFileMode {
    /// Editor and preview side by side (E-2).
    SplitVertical,
    /// Editor and preview one above the other (E-2a).
    SplitHorizontal,
    /// The editor only (E-1a).
    Source,
}

impl Default for NewFileMode {
    fn default() -> Self {
        DEFAULT_NEW_FILE_MODE
    }
}

/// What happens when the user opens a file that no open workspace holds
/// (F-1, #89). It applies to all ways to open a file, also Open Recent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenOutsideWorkspace {
    /// Open only the file, as a tab of the front window (#57 Q1).
    Tab,
    /// Open the parent folder of the file as a workspace (W-1), then the
    /// file in a tab of that window.
    ParentFolder,
}

impl Default for OpenOutsideWorkspace {
    fn default() -> Self {
        DEFAULT_OPEN_OUTSIDE_WORKSPACE
    }
}

/// Settings of how files open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSettings {
    /// A file that no open workspace holds.
    pub open_outside_workspace: OpenOutsideWorkspace,
}

/// Settings of git.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSettings {
    /// The git program to use, instead of the one that the app finds
    /// (TDD §10.2). `None` (JSON `null`, the default): the app finds git.
    pub path: Option<PathBuf>,
}

/// The layout of a diff tab (G-7, G-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffLayout {
    /// Two columns with aligned rows (G-7).
    SideBySide,
    /// One column with `-` and `+` rows (G-8).
    Inline,
}

impl Default for DiffLayout {
    fn default() -> Self {
        DEFAULT_DIFF_LAYOUT
    }
}

/// Settings of the diff view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffSettings {
    /// The layout of a new diff tab. The toggle in a tab changes only that
    /// tab (#126 Q2).
    pub layout: DiffLayout,
}

/// Settings of the view of a tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    /// The mode of a Markdown file that opens in a new tab. Open tabs keep
    /// their mode. Was `default_mode` before #172 (no alias: the old key
    /// gives an unknown-key warning).
    pub open_file_mode: OpenFileMode,
    /// The mode of a new untitled file (⌘N).
    pub new_file_mode: NewFileMode,
    /// A file that opens again in a window (⌘⇧T, or any other open) gets
    /// back the view state of its closed tab: mode, split layouts, cursor
    /// and scroll; a diff tab its layout (POL-07). Off: these opens use
    /// [`open_file_mode`](Self::open_file_mode) and the defaults. Session
    /// restore at launch always keeps the saved state.
    pub restore_view_state: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            open_file_mode: OpenFileMode::default(),
            new_file_mode: NewFileMode::default(),
            restore_view_state: DEFAULT_RESTORE_VIEW_STATE,
        }
    }
}

/// Settings of the app UI: font and title bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// How the title bar mode switch shows its buttons.
    pub mode_switch: ModeSwitch,
    /// Show the frame rate counter in the status bar (TDD §11.3). The
    /// start value of each window; View ▸ Show Frame Rate changes it in one
    /// window, and a change of this setting applies to all windows.
    pub show_fps: bool,
    /// Show the zoom of the window in the status bar when it is not 100%
    /// (E-12). A change applies to all windows.
    pub show_zoom: bool,
    /// Show the word count / file size item in the status bar. A change
    /// applies to all windows.
    pub show_word_count: bool,
    /// What the word count / file size item shows: the start value of each
    /// window. A click on the item changes it in one window; the app does
    /// not write `settings.json` (F-11). A change of this setting applies
    /// to all windows.
    pub word_count_item: WordCountItem,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_UI_FONT_FAMILY.into(),
            font_size: DEFAULT_UI_FONT_SIZE,
            mode_switch: DEFAULT_MODE_SWITCH,
            show_fps: DEFAULT_SHOW_FPS,
            show_zoom: DEFAULT_SHOW_ZOOM,
            show_word_count: DEFAULT_SHOW_WORD_COUNT,
            word_count_item: DEFAULT_WORD_COUNT_ITEM,
        }
    }
}

/// Source editor settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// Wrap long lines at the pane edge.
    pub soft_wrap: bool,
    /// Show line numbers in the gutter.
    pub line_numbers: bool,
    /// In a split mode, scroll the preview with the editor and the editor
    /// with the preview (E-3). The start value of each window; View ▸
    /// Scroll Sync changes it in one window, and a change of this setting
    /// applies to all windows.
    pub scroll_sync: bool,
    /// Color the Markdown source (M-7). Off: plain text in one color, and
    /// [`LargeFileSettings::plain_source_mb`] does nothing.
    pub markdown_highlighting: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_EDITOR_FONT_FAMILY.into(),
            font_size: DEFAULT_EDITOR_FONT_SIZE,
            soft_wrap: DEFAULT_SOFT_WRAP,
            line_numbers: DEFAULT_LINE_NUMBERS,
            scroll_sync: DEFAULT_SCROLL_SYNC,
            markdown_highlighting: DEFAULT_MARKDOWN_HIGHLIGHTING,
        }
    }
}

/// Preview settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    /// Font family, or [`SYSTEM_FONT`].
    #[serde(deserialize_with = "font_family")]
    pub font_family: String,
    /// Font size in points.
    #[serde(deserialize_with = "font_size")]
    pub font_size: f32,
    /// Largest width of the content in points; the content is centered.
    #[serde(deserialize_with = "content_width")]
    pub content_width: f32,
    /// Do not load remote images (M-5): no network request at all; the
    /// preview shows a placeholder.
    pub block_remote_images: bool,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_PREVIEW_FONT_FAMILY.into(),
            font_size: DEFAULT_PREVIEW_FONT_SIZE,
            content_width: DEFAULT_PREVIEW_CONTENT_WIDTH,
            block_remote_images: DEFAULT_BLOCK_REMOTE_IMAGES,
        }
    }
}

/// Limits for large files, in MB (TDD §11.4, P-3). The two limits are
/// independent: either one can be the smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LargeFileSettings {
    /// Above this size, a file opens in Source mode, and in Read or Split
    /// mode the preview updates only on save or Refresh Preview.
    #[serde(deserialize_with = "large_file_mb")]
    pub preview_on_save_mb: u32,
    /// Above this size, the editor shows block styles only, no inline
    /// styles.
    #[serde(deserialize_with = "large_file_mb")]
    pub plain_source_mb: u32,
}

impl LargeFileSettings {
    /// True if a file of `bytes` gets its preview only on save.
    pub fn preview_on_save(&self, bytes: u64) -> bool {
        bytes > u64::from(self.preview_on_save_mb) * BYTES_PER_MB
    }

    /// True if a file of `bytes` gets no inline Markdown styles.
    pub fn plain_source(&self, bytes: u64) -> bool {
        bytes > u64::from(self.plain_source_mb) * BYTES_PER_MB
    }
}

impl Default for LargeFileSettings {
    fn default() -> Self {
        Self {
            preview_on_save_mb: DEFAULT_PREVIEW_ON_SAVE_MB,
            plain_source_mb: DEFAULT_PLAIN_SOURCE_MB,
        }
    }
}

// The checks below run inside the JSON parser, so an error gets the line and
// column of the bad value (K-2).

fn font_family<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let family = String::deserialize(de)?;
    if family.trim().is_empty() {
        return Err(D::Error::custom(format!(
            "the font family is empty; use \"{SYSTEM_FONT}\" for the system font"
        )));
    }
    Ok(family)
}

fn font_size<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    in_range(de, FONT_SIZE_RANGE, "font size")
}

fn content_width<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    in_range(de, CONTENT_WIDTH_RANGE, "content width")
}

fn large_file_mb<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    in_range(de, LARGE_FILE_MB_RANGE, "large-file limit (MB)")
}

fn in_range<'de, D, T>(de: D, range: RangeInclusive<T>, what: &str) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + PartialOrd + std::fmt::Display,
{
    let value = T::deserialize(de)?;
    if !range.contains(&value) {
        return Err(D::Error::custom(format!(
            "the {what} must be from {} to {}, not {value}",
            range.start(),
            range.end()
        )));
    }
    Ok(value)
}
