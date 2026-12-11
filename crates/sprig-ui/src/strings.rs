//! All UI strings of the app, in one place, so that translation is easy
//! later (TDD §12.4, PRD §2.2).
//!
//! Put every text that the user can see here. Do not write UI text in views.

/// The app name, as the user sees it (window title, menus).
pub const APP_NAME: &str = "Sprigphora";

/// Text of the About panel, below the app name.
pub fn about_detail(version: &str) -> String {
    format!("Version {version}")
}

/// Button that closes a panel or an alert.
pub const OK: &str = "OK";

// Menu bar (macOS). AppKit fills a menu named exactly "Window" with the list
// of windows, so translate `MENU_WINDOW` with the system name of that menu.

/// File menu.
pub const MENU_FILE: &str = "File";
/// Edit menu.
pub const MENU_EDIT: &str = "Edit";
/// View menu.
pub const MENU_VIEW: &str = "View";
/// Window menu.
pub const MENU_WINDOW: &str = "Window";
/// Help menu.
pub const MENU_HELP: &str = "Help";
/// Format menu (E-10).
pub const MENU_FORMAT: &str = "Format";
/// Format menu: Bold.
pub const MENU_BOLD: &str = "Bold";
/// Format menu: Italic.
pub const MENU_ITALIC: &str = "Italic";
/// Format menu: Inline Code.
pub const MENU_INLINE_CODE: &str = "Inline Code";
/// Format menu: Link.
pub const MENU_LINK: &str = "Link";
/// Format menu: the Heading submenu.
pub const MENU_HEADING: &str = "Heading";
/// Heading submenu: remove the heading marker (the lines become
/// paragraphs). Not "Paragraph": the command only removes a heading, so
/// on other lines it would seem to do nothing.
pub const MENU_REMOVE_HEADING: &str = "Remove Heading";
/// Heading submenu: one heading level, 1 to 6.
pub fn menu_heading_level(level: u8) -> String {
    format!("Heading {level}")
}
/// Format menu: Bullet List.
pub const MENU_BULLET_LIST: &str = "Bullet List";
/// Format menu: Numbered List.
pub const MENU_NUMBERED_LIST: &str = "Numbered List";
/// Format menu: Task List.
pub const MENU_TASK_LIST: &str = "Task List";
/// Format menu: Quote.
pub const MENU_QUOTE: &str = "Quote";

/// App menu: About.
pub fn menu_about() -> String {
    format!("About {APP_NAME}")
}
/// App menu: Settings.
pub const MENU_SETTINGS: &str = "Settings…";
/// App menu: Default Settings (read-only list of all keys).
pub const MENU_DEFAULT_SETTINGS: &str = "Default Settings";
/// App menu: Services submenu.
pub const MENU_SERVICES: &str = "Services";
/// App menu: Hide.
pub fn menu_hide() -> String {
    format!("Hide {APP_NAME}")
}
/// App menu: Hide Others.
pub const MENU_HIDE_OTHERS: &str = "Hide Others";
/// App menu: Show All.
pub const MENU_SHOW_ALL: &str = "Show All";
/// App menu: Quit.
pub fn menu_quit() -> String {
    format!("Quit {APP_NAME}")
}

/// File menu: Open (files, ⌘O).
pub const MENU_OPEN_FILE: &str = "Open…";
/// File menu: Open Folder.
pub const MENU_OPEN_FOLDER: &str = "Open Folder…";
/// File menu: Close Window.
pub const MENU_CLOSE_WINDOW: &str = "Close Window";

/// Edit menu: Undo.
pub const MENU_UNDO: &str = "Undo";
/// Edit menu: Redo.
pub const MENU_REDO: &str = "Redo";
/// Edit menu: Cut.
pub const MENU_CUT: &str = "Cut";
/// Edit menu: Copy.
pub const MENU_COPY: &str = "Copy";
/// Edit menu: Paste.
pub const MENU_PASTE: &str = "Paste";
/// Edit menu: Select All.
pub const MENU_SELECT_ALL: &str = "Select All";
/// Edit menu: Find submenu (E-8).
pub const MENU_FIND: &str = "Find";
/// Edit ▸ Find: show the find bar (⌘F).
pub const MENU_FIND_ITEM: &str = "Find…";
/// Edit ▸ Find: show the find bar with the replace field (⌥⌘F).
pub const MENU_FIND_AND_REPLACE: &str = "Find and Replace…";
/// Edit ▸ Find: go to the next match (⌘G).
pub const MENU_FIND_NEXT: &str = "Find Next";
/// Edit ▸ Find: go to the previous match (⌘⇧G).
pub const MENU_FIND_PREVIOUS: &str = "Find Previous";
/// Edit ▸ Find: show the Search panel (⌘⇧F, S-1).
pub const MENU_SEARCH_WORKSPACE: &str = "Search Workspace…";
/// Edit menu: Revert Change at Cursor (G-14).
pub const MENU_REVERT_CHANGE: &str = "Revert Change at Cursor";

/// View menu: Toggle Sidebar.
pub const MENU_TOGGLE_SIDEBAR: &str = "Toggle Sidebar";
/// Git menu (#148 OQ-5): between View and Window.
pub const MENU_GIT: &str = "Git";
/// Git menu: show the Git panel (⌃⇧G, G-2).
pub const MENU_SHOW_GIT_PANEL: &str = "Git Panel";
/// Git menu: stage the file of the selected Git panel row, or of the
/// active tab (G-12).
pub const MENU_STAGE_FILE: &str = "Stage File";
/// Git menu: unstage the file (G-12).
pub const MENU_UNSTAGE_FILE: &str = "Unstage File";
/// Git menu: discard the work tree changes of the file, after a confirm
/// (G-14).
pub const MENU_DISCARD_CHANGES: &str = "Discard Changes\u{2026}";
/// Git menu: commit the staged changes with the message of the commit box
/// (G-15, #149).
pub const MENU_COMMIT: &str = "Commit";
/// Git menu: turn amend on or off in the commit box (a checkmark).
pub const MENU_AMEND_LAST_COMMIT: &str = "Amend Last Commit";
/// Git menu, Git panel section title and status bar menu: fetch from the
/// remote (G-17, #151).
pub const MENU_FETCH: &str = "Fetch";
/// Git menu, section title and status bar menu: pull into the branch.
pub const MENU_PULL: &str = "Pull";
/// Git menu, section title and status bar menu: push the branch.
pub const MENU_PUSH: &str = "Push";
/// Git menu: abort the merge or rebase in progress, after a confirm
/// (#151 OQ-2, #161 review).
pub const MENU_ABORT_MERGE: &str = "Abort Merge\u{2026}";
/// View menu: Cycle View Mode.
pub const MENU_CYCLE_VIEW_MODE: &str = "Cycle View Mode";
/// View menu: side by side ↔ inline in the active diff tab.
pub const MENU_TOGGLE_DIFF_LAYOUT: &str = "Toggle Diff Layout";
/// View menu: Swap the editor and the preview in a split (E-2c).
pub const MENU_SWAP_SPLIT_SIDES: &str = "Swap Split Sides";
/// View menu: turn split-mode scroll sync off or on (E-3), with a
/// checkmark.
pub const MENU_TOGGLE_SCROLL_SYNC: &str = "Scroll Sync";
/// View menu: show or hide the frame rate counter in the status bar
/// (#140), with a checkmark.
pub const MENU_TOGGLE_FRAME_RATE: &str = "Show Frame Rate";
/// View menu: zoom in (⌘+, E-12).
pub const MENU_ZOOM_IN: &str = "Zoom In";
/// View menu: zoom out (⌘-, E-12).
pub const MENU_ZOOM_OUT: &str = "Zoom Out";
/// View menu: zoom back to 100 % (⌘0, E-12).
pub const MENU_RESET_ZOOM: &str = "Actual Size";
/// View menu: Enter or exit full screen.
pub const MENU_TOGGLE_FULL_SCREEN: &str = "Toggle Full Screen";

/// Window menu: Minimize.
pub const MENU_MINIMIZE: &str = "Minimize";
/// Window menu: Zoom.
pub const MENU_ZOOM: &str = "Zoom";

/// Help menu: open the project page.
pub fn menu_help() -> String {
    format!("{APP_NAME} Help")
}

// Window content.

/// Folder picker: the button that selects the folder.
pub const OPEN_FOLDER_PROMPT: &str = "Open";
/// File picker (⌘O): the button that opens the selected files.
pub const OPEN_FILE_PROMPT: &str = "Open";
/// Empty window: the button that opens a folder.
pub const OPEN_FOLDER_BUTTON: &str = "Open Folder";
/// Empty window: the text above the button.
pub const NO_FOLDER_OPEN: &str = "No folder is open.";
/// Empty window: tip for drag and drop.
pub const DROP_TIP: &str = "Or drop a folder or files on this window.";

/// Sidebar panel switch: the Files panel (file tree, M0-05).
pub const PANEL_FILES: &str = "Files";
/// Sidebar panel switch: the Search panel (S-1, M2-02).
pub const PANEL_SEARCH: &str = "Search";
/// Sidebar panel switch: the Git panel (G-2, M3-04).
pub const PANEL_GIT: &str = "Git";

/// File tree: hint text in the empty filter field.
pub const FILTER_PLACEHOLDER: &str = "Filter files";
/// File tree: the filter looks for files now.
pub const FILTER_SEARCHING: &str = "Searching…";
/// File tree: no file name matches the filter.
pub const FILTER_NO_MATCHES: &str = "No matching files";

/// Quick Open (T-6): hint text in the empty field.
pub const QUICK_OPEN_PLACEHOLDER: &str = "Go to file";
/// Quick Open: the file list is not ready yet, or the match runs.
pub const QUICK_OPEN_SEARCHING: &str = "Searching…";
/// Quick Open: no file path contains the query.
pub const QUICK_OPEN_NO_MATCHES: &str = "No matching files";

/// Preview: label of a GFM alert `[!NOTE]` (M-3).
pub const ALERT_NOTE: &str = "Note";
/// Preview: label of a GFM alert `[!TIP]`.
pub const ALERT_TIP: &str = "Tip";
/// Preview: label of a GFM alert `[!IMPORTANT]`.
pub const ALERT_IMPORTANT: &str = "Important";
/// Preview: label of a GFM alert `[!WARNING]`.
pub const ALERT_WARNING: &str = "Warning";
/// Preview: label of a GFM alert `[!CAUTION]`.
pub const ALERT_CAUTION: &str = "Caution";

/// Preview: title of the front matter box (M-10), with its language.
pub fn front_matter_title(language: &str) -> String {
    format!("Front matter ({language})")
}
/// Preview: front matter language `---`.
pub const FRONT_MATTER_YAML: &str = "YAML";
/// Preview: front matter language `+++`.
pub const FRONT_MATTER_TOML: &str = "TOML";

/// Preview: placeholder of an image with no alt text.
pub const IMAGE_NO_ALT: &str = "Image";

/// Tooltip of the copy button of a preview code block (M-8).
pub const COPY_CODE: &str = "Copy code";
/// Preview: placeholder of a remote image that did not load (M-5).
pub fn image_remote(alt: &str) -> String {
    format!("{alt} (remote image not loaded)")
}
/// Preview: placeholder of a remote image while
/// `preview.block_remote_images` is on (M-5).
pub fn image_remote_blocked(alt: &str) -> String {
    format!("{alt} (remote image blocked)")
}
/// Preview: placeholder of a remote image after the most that one
/// document loads (#59).
pub fn image_remote_over_limit(alt: &str) -> String {
    format!("{alt} (too many remote images in this document)")
}

/// Content area: the file has mixed or old Mac line endings (C-5).
pub const READ_ONLY_MIXED_LINE_ENDINGS: &str = "Read-only: this file has mixed line endings.";
/// Content area: the file has no write permission.
pub const READ_ONLY_NO_WRITE_PERMISSION: &str = "Read-only: you cannot write to this file.";
/// Status bar: the document cannot be edited (C-5, F-10, no write
/// permission).
pub const READ_ONLY: &str = "Read-only";
/// Content area: the file is not UTF-8 (F-10). It shows decoded from
/// `encoding` (its WHATWG name, for example `windows-1252`).
pub fn read_only_encoding(encoding: &str) -> String {
    format!("Read-only: this file is not UTF-8. It shows as {encoding}.")
}
/// Content area: the file is not text (F-3). It does not open.
pub const BINARY_FILE: &str = "Can't open this file";
/// Content area: more about [`BINARY_FILE`].
pub const BINARY_FILE_DETAIL: &str = "This file is not a text file.";
/// Content area: the button that opens a binary file in its default app.
pub const OPEN_WITH_DEFAULT_APP: &str = "Open With Default App";
/// Content area: the file cannot be read. `error` says why.
pub fn file_open_failed(error: &str) -> String {
    format!("Cannot open the file: {error}")
}

/// Status bar: view mode Read (E-1).
pub const VIEW_MODE_READ: &str = "Read";
/// Status bar: view mode vertical split (E-2).
pub const VIEW_MODE_SPLIT_VERTICAL: &str = "Split vertical";
/// Status bar: view mode horizontal split (E-2a).
pub const VIEW_MODE_SPLIT_HORIZONTAL: &str = "Split horizontal";
/// Status bar: view mode Source (E-1a).
pub const VIEW_MODE_SOURCE: &str = "Source";

/// Status bar: the language of a file that is not Markdown and has no
/// language (F-3).
pub const PLAIN_TEXT: &str = "Plain Text";

/// Status bar: the name of a code language (F-3), from its registry name
/// (`crate::code::LANGUAGES`). An unknown name shows as it is.
pub fn language_label(language: &str) -> &str {
    match language {
        "astro" => "Astro",
        "bash" => "Shell",
        "c" => "C",
        "cmake" => "CMake",
        "cpp" => "C++",
        "csharp" => "C#",
        "css" => "CSS",
        "dart" => "Dart",
        "diff" => "Diff",
        "dockerfile" => "Dockerfile",
        "ejs" => "EJS",
        "elixir" => "Elixir",
        "elm" => "Elm",
        "erb" => "ERB",
        "erlang" => "Erlang",
        "go" => "Go",
        "haskell" => "Haskell",
        "html" => "HTML",
        "ini" => "INI",
        "java" => "Java",
        "javascript" => "JavaScript",
        "json" => "JSON",
        "kotlin" => "Kotlin",
        "lua" => "Lua",
        "make" => "Makefile",
        "markdown" => "Markdown",
        "nix" => "Nix",
        "objc" => "Objective-C",
        "php" => "PHP",
        "powershell" => "PowerShell",
        "proto" => "Protocol Buffers",
        "python" => "Python",
        "r" => "R",
        "ruby" => "Ruby",
        "rust" => "Rust",
        "scala" => "Scala",
        "scss" => "SCSS",
        "sql" => "SQL",
        "svelte" => "Svelte",
        "swift" => "Swift",
        "toml" => "TOML",
        "tsx" => "TSX",
        "typescript" => "TypeScript",
        "xml" => "XML",
        "yaml" => "YAML",
        "zig" => "Zig",
        other => other,
    }
}

/// Title bar mode switch: Read mode (E-1).
pub const MODE_SWITCH_READ: &str = "Read";
/// Title bar mode switch: the label of the vertical split button (E-2,
/// #172 OQ-2). Its tooltip is [`VIEW_MODE_SPLIT_VERTICAL`].
pub const MODE_SWITCH_SPLIT_VERTICAL: &str = "Split V";
/// Title bar mode switch: the label of the horizontal split button (E-2a,
/// #172 OQ-2). Its tooltip is [`VIEW_MODE_SPLIT_HORIZONTAL`].
pub const MODE_SWITCH_SPLIT_HORIZONTAL: &str = "Split H";
/// Title bar mode switch: Source mode (E-1a).
pub const MODE_SWITCH_SOURCE: &str = "Source";

/// View menu: Refresh Preview (⌘R, TDD §11.4). Enabled only for a large
/// file, where the preview updates only on save.
pub const MENU_REFRESH_PREVIEW: &str = "Refresh Preview";
/// Status bar: the file is over `large_files.preview_on_save_mb` (TDD
/// §11.4).
pub const LARGE_FILE_PREVIEW_ON_SAVE: &str = "Large file: the preview updates on save or ⌘R";
/// Status bar: the file is over `large_files.plain_source_mb`.
pub const LARGE_FILE_PLAIN_SOURCE: &str = "Large file: no inline styles in the source";
/// Status bar: a file that is not Markdown is over
/// `large_files.plain_source_mb` (F-3).
pub const LARGE_FILE_NO_COLORS: &str = "Large file: no colors in the source";
/// Status bar: the file is over the two limits.
pub const LARGE_FILE_BOTH: &str =
    "Large file: the preview updates on save or ⌘R, no inline styles in the source";

/// The document pane and the status bar, while a file loads (#74).
pub const LOADING: &str = "Loading…";

/// Status bar: the document has changes that are not saved (F-4).
pub const UNSAVED_CHANGES: &str = "Unsaved changes";
/// Title bar: the Save button, when the document has unsaved changes.
pub const SAVE_BUTTON: &str = "Save";

/// The name of a new document that has no file yet (⌘N).
pub const UNTITLED: &str = "Untitled";
/// Save panel: the file name it suggests for a new document.
pub const UNTITLED_FILE_NAME: &str = "Untitled.md";

/// Alert: another app changed the file after it was opened or saved.
/// `name` is the file name.
pub fn changed_on_disk(name: &str) -> String {
    format!("\u{201C}{name}\u{201D} was changed by another app.")
}
/// Alert detail of [`changed_on_disk`].
pub const CHANGED_ON_DISK_DETAIL: &str = "Overwrite replaces the file on disk with your version. \
Reload drops your changes and opens the file from disk.";
/// Alert button: write the document over the changed file.
pub const OVERWRITE: &str = "Overwrite";
/// Alert button: open the file from disk again.
pub const RELOAD: &str = "Reload";
/// Alert button: do nothing.
pub const CANCEL: &str = "Cancel";

/// Bar in a tab whose file another app changed while the tab has unsaved
/// changes (F-5, TDD §8.3).
pub const CHANGED_ON_DISK_BAR: &str = "This file changed on disk.";
/// Bar button: drop the unsaved changes and open the file from disk.
pub const RELOAD_FROM_DISK: &str = "Reload";
/// Dialog of the bar's Reload: the unsaved changes go away. `name` is the
/// file name.
pub fn discard_changes(name: &str) -> String {
    format!("Discard your changes to \u{201C}{name}\u{201D}?")
}
/// Detail of [`discard_changes`].
pub const DISCARD_CHANGES_DETAIL: &str = "The file opens from disk again. You cannot undo this.";
/// Dialog button: drop the unsaved changes.
pub const DISCARD: &str = "Discard";
/// Bar button: keep the text in the tab; a save overwrites the file.
pub const KEEP_MINE: &str = "Keep Mine";
/// Bar button: open a diff of the file on disk and the text in the tab.
pub const COMPARE_WITH_DISK: &str = "Compare";
/// Compare (F-5): the file on disk has other line endings or another
/// encoding than the tab text, which the diff of the decoded text does
/// not show. `disk` and `editor` are "line endings, encoding" each.
pub fn compare_format_differs(disk: &str, editor: &str) -> String {
    format!("Line endings or encoding differ. On disk: {disk}. In the editor: {editor}.")
}

/// The line endings and the encoding of one side, for
/// [`compare_format_differs`].
pub fn text_format(line_ending: &str, encoding: &str) -> String {
    format!("{line_ending}, {encoding}")
}
/// Bar in a tab whose file was deleted or moved away (TDD §8.3 step 6).
/// The title bar Save button shows for it.
pub const DELETED_ON_DISK_BAR: &str = "This file was deleted on disk. Save creates it again.";
/// Tab tooltip: the file of the tab is gone.
pub const DELETED_ON_DISK: &str = "Deleted on disk";

/// Alert: a save failed (no permission, disk full, folder gone). `name` is
/// the file name. The changes stay in the editor.
pub fn save_failed(name: &str) -> String {
    format!("Cannot save \u{201C}{name}\u{201D}.")
}
/// Alert detail of [`save_failed`]. `error` says why.
pub fn save_failed_detail(error: &str) -> String {
    format!("{error}\n\nYour changes are not saved. They stay in the editor.")
}
/// Alert detail of [`save_failed`] when another document took the place of
/// the one that was saved. `error` says why.
pub fn save_lost_detail(error: &str) -> String {
    format!("{error}\n\nYour changes are not saved.")
}
/// As [`save_lost_detail`], for a file that another app changed.
pub const SAVE_SKIPPED_CHANGED_DETAIL: &str =
    "Another app changed the file.\n\nYour changes are not saved.";

/// File menu: New.
pub const MENU_NEW_FILE: &str = "New";
/// File menu: Quick Open (T-6).
pub const MENU_QUICK_OPEN: &str = "Quick Open…";
/// File menu: Open Recent (F-7).
pub const MENU_OPEN_RECENT: &str = "Open Recent";
/// File ▸ Open Recent: forget the recent items.
pub const MENU_CLEAR_RECENT: &str = "Clear Menu";
/// File ▸ Open Recent: a recent item. `name` is the last part of the path,
/// `folder` the folder that holds it (with `~` for the home folder).
pub fn menu_recent_item(name: &str, folder: &str) -> String {
    format!("{name} \u{2014} {folder}")
}
/// Alert title: a recent workspace or file does not exist any more.
pub fn recent_item_missing(name: &str) -> String {
    format!("\u{201C}{name}\u{201D} cannot be found.")
}
/// Alert detail of [`recent_item_missing`].
pub const RECENT_ITEM_MISSING_DETAIL: &str =
    "It was moved, renamed or deleted. It is removed from Open Recent.";
/// Status bar: files of the last session that do not exist any more (F-9).
/// A click hides the notice.
pub fn session_files_missing(count: usize) -> String {
    if count == 1 {
        "1 file of the last session was not found".to_owned()
    } else {
        format!("{count} files of the last session were not found")
    }
}
/// Tooltip of [`session_files_missing`]: one path on each line.
pub fn session_files_missing_tooltip(paths: &[String]) -> String {
    paths.join("\n")
}
/// File menu: Save.
pub const MENU_SAVE: &str = "Save";
/// File menu: Save As.
pub const MENU_SAVE_AS: &str = "Save As…";

/// Status bar: cursor position (1-based line and column).
pub fn cursor_position(line: usize, column: usize) -> String {
    format!("Ln {line}, Col {column}")
}

/// Status bar: the settings file has an error (K-2). `error` has the line
/// and column. The app uses the last good settings.
pub fn settings_error(error: &str) -> String {
    format!("Settings not applied: {error}")
}

/// Status bar: the settings file has keys that the app does not know.
pub fn settings_warnings(warnings: &[String]) -> String {
    match warnings {
        [] => String::new(),
        [one] => format!("Settings: {one}"),
        [first, rest @ ..] => format!("Settings: {first} (and {} more)", rest.len()),
    }
}

/// Settings warning: a font of the settings is not installed.
pub fn font_not_installed(family: &str, fallback: &str) -> String {
    format!("font \"{family}\" is not installed, using \"{fallback}\"")
}

/// Alert title: the app cannot open a settings file.
pub const SETTINGS_OPEN_FAILED: &str = "Cannot open the settings file.";

/// File menu: Compare with HEAD: the diff of the active file against the
/// last commit (G-10, #126).
pub const MENU_COMPARE_WITH_HEAD: &str = "Compare with HEAD";
/// Status bar: the mode of a diff tab (G-7, G-8).
pub const STATUS_DIFF: &str = "Diff";
/// Status bar: the cursor of the editor stopped blinking, to save power
/// (P-8, #174).
pub const STATUS_IDLE: &str = "Idle";

/// The tooltip of "Idle" in the status bar, with the idle timeout of the
/// cursor blink.
pub fn status_idle_tooltip(seconds: u64) -> String {
    format!("The cursor stops blinking after {seconds} s with no input, to save power.")
}

/// File menu: Close Tab (⌘W, T-1).
pub const MENU_CLOSE_TAB: &str = "Close Tab";
/// File menu: Close All Tabs (⌥⌘W, T-1).
pub const MENU_CLOSE_ALL_TABS: &str = "Close All Tabs";
/// File menu: Reopen Closed Tab (⌘⇧T, T-1).
pub const MENU_REOPEN_CLOSED_TAB: &str = "Reopen Closed Tab";
/// Window menu: Show Next Tab (T-2).
pub const MENU_NEXT_TAB: &str = "Show Next Tab";
/// Window menu: Show Previous Tab (T-2).
pub const MENU_PREVIOUS_TAB: &str = "Show Previous Tab";

/// Tab bar: tooltip of the close button of a tab.
pub const CLOSE_TAB: &str = "Close Tab";
/// Unsaved-changes dialog (F-6): before a document with unsaved changes
/// closes. `name` is the file name, or "Untitled".
pub fn save_changes(name: &str) -> String {
    format!("Do you want to save the changes to \u{201C}{name}\u{201D}?")
}
/// Dialog detail of [`save_changes`].
pub const SAVE_CHANGES_DETAIL: &str = "Your changes are lost if you don\u{2019}t save them.";
/// Dialog button: save, then close.
pub const SAVE: &str = "Save";
/// Dialog button: close and drop the changes.
pub const DONT_SAVE: &str = "Don\u{2019}t Save";
/// Dialog button: close all documents and drop all their changes.
pub const DONT_SAVE_ALL: &str = "Don\u{2019}t Save All";

/// Digits after the point of the slowest frame time in the frame rate
/// counter: 0.1 ms is enough to see a frame over its budget.
const FRAME_TIME_DECIMALS: usize = 1;
/// Milliseconds in a second, for the frame time.
const MILLIS_PER_SECOND: f64 = 1_000.;

/// The frame rate counter of the status bar (#140): "120 fps · 4.1 ms"
/// (frames in the last second, slowest frame time), or "0 fps".
pub fn frame_rate(frames: usize, slowest: Option<std::time::Duration>) -> String {
    match slowest {
        Some(slowest) => format!(
            "{frames} fps · {:.FRAME_TIME_DECIMALS$} ms",
            slowest.as_secs_f64() * MILLIS_PER_SECOND
        ),
        None => format!("{frames} fps"),
    }
}

/// Status bar: the number of words in the rendered text (PRD §6).
pub fn word_count(words: usize) -> String {
    let number = group_digits(words);
    if words == 1 {
        format!("{number} word")
    } else {
        format!("{number} words")
    }
}

/// Bytes in one KB of the status bar file size. Binary units, as the
/// `large_files` settings use for MB ([`sprig_settings::BYTES_PER_MB`]).
pub const BYTES_PER_KB: u64 = 1024;

/// Decimals of a file size in KB or MB ("12.4 KB").
const FILE_SIZE_DECIMALS: u32 = 1;

/// Status bar: the size of the file (POL-06): "980 B", "12.4 KB",
/// "3.1 MB", with digit groups as the word count has. MB is the largest
/// unit: a 1.2 GB file shows "1,234.1 MB", as the `large_files` settings
/// count in MB.
pub fn file_size(bytes: u64) -> String {
    let scale = 10_u64.pow(FILE_SIZE_DECIMALS);
    // In tenths of the unit, rounded. A size that rounds up to 1,024 KB
    // shows in MB.
    let in_unit = |unit: u64| (bytes * scale + unit / 2) / unit;
    let (value, unit) = if bytes < BYTES_PER_KB {
        return format!("{} B", group_digits(bytes as usize));
    } else if in_unit(BYTES_PER_KB) < sprig_settings::BYTES_PER_MB / BYTES_PER_KB * scale {
        (in_unit(BYTES_PER_KB), "KB")
    } else {
        (in_unit(sprig_settings::BYTES_PER_MB), "MB")
    };
    format!(
        "{}.{} {unit}",
        group_digits((value / scale) as usize),
        value % scale
    )
}

/// The tooltip of the word count: what a click shows.
pub const STATUS_WORD_COUNT_TOOLTIP: &str = "Click to show the file size";
/// The tooltip of the file size of a Markdown file: what a click shows.
pub const STATUS_FILE_SIZE_TOOLTIP: &str = "Click to show the word count";
/// The tooltip of the file size of a file that is not Markdown: it has no
/// word count, so a click does nothing (POL-06 OQ-5).
pub const STATUS_FILE_SIZE_ONLY_TOOLTIP: &str = "File size";

/// Status bar: the zoom of the window (E-12, POL-06), "110%".
pub fn zoom_percent(percent: u16) -> String {
    format!("{percent}%")
}

/// The tooltip of the zoom in the status bar: a click resets it (⌘0).
pub const STATUS_ZOOM_TOOLTIP: &str = "Zoom. Click to reset to 100% (⌘0)";

/// Digits in one group of a big number (English number format).
const DIGIT_GROUP_SIZE: usize = 3;

/// `1234567` as `1,234,567`.
fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / DIGIT_GROUP_SIZE);
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(DIGIT_GROUP_SIZE) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Status bar: `"\n"` line endings.
pub const LINE_ENDING_LF: &str = "LF";
/// Status bar: `"\r\n"` line endings.
pub const LINE_ENDING_CRLF: &str = "CRLF";
/// Status bar: old Mac or mixed line endings (C-5).
pub const LINE_ENDING_MIXED: &str = "Mixed";
/// Status bar: UTF-8 with no byte order mark.
pub const ENCODING_UTF8: &str = "UTF-8";
/// Status bar: UTF-8 with a byte order mark.
pub const ENCODING_UTF8_BOM: &str = "UTF-8 with BOM";

/// Alert (Save As): the file is open in another tab. `name` is the file
/// name.
pub fn replace_open_tab(name: &str) -> String {
    format!("\u{201C}{name}\u{201D} is open in another tab. Replace it?")
}
/// Alert detail of [`replace_open_tab`].
pub const REPLACE_OPEN_TAB_DETAIL: &str =
    "The other tab closes, and this document is saved as that file.";
/// Alert button: replace the file of the other tab.
pub const REPLACE: &str = "Replace";
/// Alert (Save As): the file is open in another tab that has unsaved
/// changes. `name` is the file name.
pub fn replace_dirty_tab(name: &str) -> String {
    format!("\u{201C}{name}\u{201D} is open in another tab with unsaved changes.")
}
/// Alert detail of [`replace_dirty_tab`].
pub const REPLACE_DIRTY_TAB_DETAIL: &str =
    "Save or close that tab first. This document is not saved.";

// Find bar (E-8).

/// Find bar: placeholder of the find field.
pub const FIND_PLACEHOLDER: &str = "Find";
/// Find bar: placeholder of the replace field.
pub const REPLACE_PLACEHOLDER: &str = "Replace";
/// Find bar: tooltip of the case option.
pub const FIND_MATCH_CASE: &str = "Match Case";
/// Find bar: tooltip of the whole word option.
pub const FIND_WHOLE_WORD: &str = "Match Whole Word";
/// Find bar: tooltip of the regex option.
pub const FIND_REGEX: &str = "Use Regular Expression";
/// Find bar: tooltip of the previous match button.
pub const FIND_PREVIOUS: &str = "Previous Match";
/// Find bar: tooltip of the next match button.
pub const FIND_NEXT: &str = "Next Match";
/// Find bar: tooltip of the button that shows or hides the replace field.
pub const FIND_TOGGLE_REPLACE: &str = "Show or Hide Replace";
/// Find bar: replace the current match.
pub const REPLACE_ONE: &str = "Replace";
/// Find bar: replace all matches.
pub const REPLACE_ALL: &str = "Replace All";
/// Find bar: tooltip of the close button.
pub const FIND_CLOSE: &str = "Close";
/// Find bar: the query has no matches.
pub const FIND_NO_RESULTS: &str = "No results";
/// Find bar: the regular expression does not compile. The tooltip shows
/// the details.
pub const FIND_BAD_REGEX: &str = "Invalid regular expression";
/// Find bar: tooltip of the disabled replace controls of a read-only file.
pub const REPLACE_READ_ONLY: &str = "The file is read-only";
/// Tooltip of the replace buttons when the find bar searches the preview
/// (#81 OQ-1): the preview cannot be edited.
pub const REPLACE_IN_PREVIEW: &str = "Switch to a split mode to replace";

/// Find bar: the current match and the number of matches, for example
/// `2/5`. With no current match: `5` (#51).
pub fn find_count(current: Option<usize>, total: usize) -> String {
    match current {
        Some(index) => format!("{}/{total}", index + 1),
        None => total.to_string(),
    }
}

// Search panel (S-1 to S-3, M2-02).

/// Search panel: placeholder and VoiceOver label of the query field.
pub const SEARCH_PLACEHOLDER: &str = "Search";
/// Search panel: placeholder and VoiceOver label of the include field.
pub const SEARCH_INCLUDE_PLACEHOLDER: &str = "Files to include (e.g. *.md, docs/)";
/// Search panel: placeholder and VoiceOver label of the exclude field.
pub const SEARCH_EXCLUDE_PLACEHOLDER: &str = "Files to exclude";
/// Search panel: tooltip of the button that shows or hides the include
/// and exclude fields (#106 Q2).
pub const SEARCH_TOGGLE_FILTERS: &str = "Show or Hide File Filters";
/// Search panel: VoiceOver label of the result list.
pub const SEARCH_RESULTS_LABEL: &str = "Search results";
/// Search panel: the search runs, or waits for the file list.
pub const SEARCH_SEARCHING: &str = "Searching…";
/// Search panel: the search found nothing.
pub const SEARCH_NO_RESULTS: &str = "No results";
/// Search panel: a filter is on while the filter fields are hidden
/// (#106 Q2).
pub const SEARCH_FILTERS_ON: &str = "File filters are on";
/// Search panel: a glob of the include or exclude field is not valid.
pub const SEARCH_BAD_GLOB: &str = "Invalid file filter";

/// Search panel summary: `N results in M files`.
pub fn search_results(matches: usize, files: usize) -> String {
    let results = plural(matches, "result", "results");
    let in_files = plural(files, "file", "files");
    format!("{results} in {in_files}")
}

/// Search panel summary: the search stopped at the match limit (#105 Q2).
pub fn search_limit_reached(limit: usize) -> String {
    format!("Stopped at {}: refine the search", group_digits(limit))
}

/// Search panel summary: files that were not searched, with the reasons in
/// the tooltip.
pub fn search_skipped(count: usize) -> String {
    format!("{} skipped", plural(count, "file", "files"))
}

/// Search panel: tooltip of the skipped files note.
pub fn search_skipped_tooltip(binary: usize, large: usize, unreadable: usize) -> String {
    let large_reason = format!(
        "larger than {} MB",
        sprig_search::MAX_SEARCH_FILE_BYTES / BYTES_PER_MB
    );
    [
        (binary, "binary"),
        (large, large_reason.as_str()),
        (unreadable, "not readable"),
    ]
    .iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, reason)| format!("{}: {reason}", group_digits(*count)))
    .collect::<Vec<_>>()
    .join("\n")
}

/// Bytes in a megabyte (MiB), for the file size limit in the tooltip.
const BYTES_PER_MB: u64 = 1024 * 1024;

/// `1 file`, `2 files`, `1,204 files`.
fn plural(count: usize, one: &str, many: &str) -> String {
    let word = if count == 1 { one } else { many };
    format!("{} {word}", group_digits(count))
}

/// Tree badge of a modified file (issue #123 Q1).
pub const GIT_BADGE_MODIFIED: &str = "M";
/// Tree badge of a file added to the index.
pub const GIT_BADGE_ADDED: &str = "A";
/// Tree badge of a deleted file.
pub const GIT_BADGE_DELETED: &str = "D";
/// Tree badge of a renamed or copied file.
pub const GIT_BADGE_RENAMED: &str = "R";
/// Tree badge of a file that git does not track.
pub const GIT_BADGE_UNTRACKED: &str = "U";
/// Tree badge of a file with a merge conflict.
pub const GIT_BADGE_CONFLICT: &str = "!";
/// Git panel (#124): the group of files with a merge conflict.
pub const GIT_GROUP_CONFLICTS: &str = "Merge Conflicts";
/// Git panel: the group of changes in the index.
pub const GIT_GROUP_STAGED: &str = "Staged Changes";
/// Git panel: the group of changes in the work tree.
pub const GIT_GROUP_CHANGES: &str = "Changes";
/// Git panel: the group of files that git does not track.
pub const GIT_GROUP_UNTRACKED: &str = "Untracked";
/// Git panel: a repository with no changed files.
pub const GIT_NO_CHANGES: &str = "No changes";
/// Git panel: the window has no git repository.
pub const GIT_NO_REPOSITORY: &str = "No git repository.";
/// Git panel: the app looks for git at start-up (TDD §10.2).
pub const GIT_LOOKING: &str = "Looking for git…";
/// Git panel: the title above the reason why git features are off.
pub const GIT_OFF: &str = "Git features are off.";
/// Git panel: the button that opens the settings (`git.path`).
pub const GIT_OPEN_SETTINGS: &str = "Open Settings";
/// Git panel: the row button that opens the file, not its diff.
pub const GIT_OPEN_FILE: &str = "Open File";
/// Git panel: the VoiceOver label of the list.
pub const GIT_LIST_LABEL: &str = "Changed files";
/// Git panel (#148): the row button and tooltip that stages the file.
pub const GIT_STAGE: &str = "Stage";
/// Git panel: the row button that stages a conflicted file (it marks the
/// conflict resolved).
pub const GIT_MARK_RESOLVED: &str = "Stage (Mark Resolved)";
/// Git panel: the row button that unstages the file.
pub const GIT_UNSTAGE: &str = "Unstage";
/// Git panel: the row button that discards the changes of the file.
pub const GIT_DISCARD: &str = "Discard Changes";
/// Hunk popover (G-14): the button that puts the base lines back.
pub const HUNK_REVERT: &str = "Revert";
/// Hunk popover: an added hunk has no base lines.
pub const HUNK_NO_BASE_LINES: &str = "No lines in the base. Revert removes the added lines.";

/// Hunk popover: the base lines that do not show.
pub fn hunk_more_lines(count: usize) -> String {
    match count {
        1 => "1 more line".to_owned(),
        count => format!("{count} more lines"),
    }
}
/// Git panel: the row button that moves an untracked file to the Trash.
pub const GIT_MOVE_TO_TRASH: &str = "Move to Trash";
/// Git panel: the group button that stages all files of the group.
pub const GIT_STAGE_ALL: &str = "Stage All";
/// Git panel: the group button that unstages all files of the group.
pub const GIT_UNSTAGE_ALL: &str = "Unstage All";
/// Git panel: the group button that discards all files of the group
/// (#148 OQ-3), after a confirm that lists them.
pub const GIT_DISCARD_ALL: &str = "Discard All";
/// Git panel: the group button that moves all untracked files to the
/// Trash, after a confirm that lists them.
pub const GIT_TRASH_ALL: &str = "Move All to Trash";

/// Alert (G-14): discard the changes of one file.
pub fn git_discard_file(name: &str) -> String {
    format!("Discard changes to \u{201C}{name}\u{201D}?")
}
/// Alert: discard the changes of more than one file.
pub fn git_discard_files(count: usize) -> String {
    format!("Discard changes to {}?", plural(count, "file", "files"))
}
/// Alert detail of a discard: the last line.
pub const GIT_DISCARD_DETAIL: &str = "This cannot be undone.";
/// Alert (#148 OQ-4): move one untracked file to the Trash.
pub fn git_trash_file(name: &str) -> String {
    format!("Move \u{201C}{name}\u{201D} to the Trash?")
}
/// Alert: move more than one untracked file to the Trash.
pub fn git_trash_files(count: usize) -> String {
    format!("Move {} to the Trash?", plural(count, "file", "files"))
}
/// Alert detail of a move to the Trash.
pub const GIT_TRASH_DETAIL: &str = "Git does not track this file.";
/// Alert detail of a move of more than one file to the Trash.
pub const GIT_TRASH_FILES_DETAIL: &str = "Git does not track these files.";
/// The last line of a file list in an alert, for the files that it does
/// not show.
pub fn git_more_files(count: usize) -> String {
    let word = if count == 1 { "file" } else { "files" };
    format!("and {} more {word}", group_digits(count))
}
/// Error alert: stage failed.
pub const GIT_STAGE_FAILED: &str = "Could not stage the changes.";
/// Error alert: unstage failed.
pub const GIT_UNSTAGE_FAILED: &str = "Could not unstage the changes.";
/// Error alert: discard failed.
pub const GIT_DISCARD_FAILED: &str = "Could not discard the changes.";
/// Error alert: the move to the Trash failed.
pub const GIT_TRASH_FAILED: &str = "Could not move the file to the Trash.";
/// Error alert hint: a git lock file exists (`Refusal::Locked`).
pub const GIT_HINT_LOCKED: &str = "Another git command is running, or one stopped and left a lock file. Wait for the other command to end. If no git command runs, remove the lock file that git names below.";
/// Error alert detail: the app has no Trash to move files to.
pub const GIT_NO_TRASH: &str = "The Trash is not available.";
/// The branch text of a detached `HEAD` with no commit id (git gave none).
pub const GIT_DETACHED: &str = "HEAD";

// Commit box (G-15, #149).

/// The title of the commit box: the repository and its branch.
pub fn git_commit_to(repo: &str, branch: Option<&str>) -> String {
    match branch {
        Some(branch) => format!("Commit to {repo} ({branch})"),
        None => format!("Commit to {repo}"),
    }
}
/// Placeholder of the summary field.
pub const GIT_COMMIT_SUMMARY: &str = "Summary";
/// Placeholder of the description field.
pub const GIT_COMMIT_DESCRIPTION: &str = "Description";
/// The commit button.
pub const GIT_COMMIT: &str = "Commit";
/// The commit button while the commit runs (hooks can be slow).
pub const GIT_COMMITTING: &str = "Committing\u{2026}";
/// The amend checkbox.
pub const GIT_AMEND: &str = "Amend last commit";
/// Tooltip of the commit button: nothing is staged.
pub const GIT_COMMIT_NOTHING_STAGED: &str = "Stage the changes to commit first.";
/// Tooltip of the commit button: the summary is empty.
pub const GIT_COMMIT_NO_SUMMARY: &str = "Write a summary first.";
/// Tooltip of the commit button: the repository has merge conflicts.
pub const GIT_COMMIT_CONFLICTS: &str = "Resolve the merge conflicts and stage the files first.";
/// Title of the alert when a commit fails.
pub const GIT_COMMIT_FAILED: &str = "Could not commit.";
/// Title of the alert when an amend fails.
pub const GIT_AMEND_FAILED: &str = "Could not amend the last commit.";
/// Title of the alert when the message of the last commit cannot be read.
pub const GIT_AMEND_READ_FAILED: &str = "Could not read the message of the last commit.";
/// Hint: git has no user name or email.
pub const GIT_HINT_NO_IDENTITY: &str = "Git does not know your name and email. Set them in a terminal with \u{201C}git config --global user.name\u{201D} and \u{201C}git config --global user.email\u{201D}.";
/// Hint: a hook stopped the commit.
pub const GIT_HINT_HOOK_FAILED: &str =
    "A hook of the repository stopped the commit. Its output is below.";
/// Hint: nothing is staged (the status was old).
pub const GIT_HINT_NOTHING_TO_COMMIT: &str = "Nothing is staged.";
/// Hint: amend before the first commit.
pub const GIT_HINT_NOTHING_TO_AMEND: &str = "The repository has no commit to amend.";
/// Hint: git found the message empty (for example only comment lines with
/// `commit.cleanup = strip`).
pub const GIT_HINT_EMPTY_MESSAGE: &str = "Git found the commit message empty.";

// Branch picker (G-16, #150).

/// Git menu: show the branch picker (⌃⇧B).
pub const MENU_SWITCH_BRANCH: &str = "Switch Branch\u{2026}";
/// Placeholder of the field of the branch picker.
pub const BRANCH_PICKER_PLACEHOLDER: &str = "Switch to a branch, or type a name to create one";
/// Branch picker: the list is not loaded yet.
pub const BRANCH_PICKER_LOADING: &str = "Loading branches\u{2026}";
/// Branch picker: the repository has no branch (no commit yet).
pub const BRANCH_PICKER_NO_BRANCHES: &str = "No branches";
/// Branch picker: no branch name contains the filter text, and it is the
/// name of a branch already (so there is no Create row either).
pub const BRANCH_PICKER_NO_MATCHES: &str = "No matching branches";
/// Branch picker: the list could not be read.
pub const BRANCH_PICKER_LOAD_FAILED: &str = "Could not read the branches.";
/// Branch picker: the label after the current branch.
pub const BRANCH_CURRENT: &str = "current";
/// Branch picker: the label after a remote-tracking branch.
pub const BRANCH_REMOTE: &str = "remote";
/// Branch picker: the label of a detached `HEAD` row (its name is the
/// short commit id).
pub const BRANCH_DETACHED: &str = "detached HEAD";
/// Branch picker: the row that makes a new branch at `HEAD`.
pub fn branch_create(name: &str) -> String {
    format!("Create branch \u{201C}{name}\u{201D}")
}
/// Branch picker: tooltip and VoiceOver label of the delete button.
pub const BRANCH_DELETE: &str = "Delete Branch";
/// Alert: delete a branch (G-16).
pub fn branch_delete_confirm(name: &str) -> String {
    format!("Delete the branch \u{201C}{name}\u{201D}?")
}
/// Alert detail of a delete.
pub const BRANCH_DELETE_DETAIL: &str =
    "Git deletes the branch only if its commits are in the current branch or in its upstream.";
/// The button that deletes the branch.
pub const BRANCH_DELETE_BUTTON: &str = "Delete";
/// Alert: git refused to delete a branch that is not merged.
pub fn branch_not_merged(name: &str) -> String {
    format!("The branch \u{201C}{name}\u{201D} is not merged.")
}
/// Alert detail of a branch that is not merged: then git's text.
pub const BRANCH_NOT_MERGED_DETAIL: &str =
    "If you delete it, the commits that are only on this branch can be lost.";
/// The button that deletes a branch that is not merged (`git branch -D`).
pub const BRANCH_DELETE_ANYWAY: &str = "Delete Anyway";
/// Title of the alert when a switch fails.
pub const BRANCH_SWITCH_FAILED: &str = "Could not switch the branch.";
/// Title of the alert when a create fails.
pub const BRANCH_CREATE_FAILED: &str = "Could not create the branch.";
/// Title of the alert when a delete fails.
pub const BRANCH_DELETE_FAILED: &str = "Could not delete the branch.";
/// Hint: local changes stop the switch. There is no stash in v1.0 (G-20).
pub const GIT_HINT_LOCAL_CHANGES: &str =
    "Your changes to some files would be lost. Commit or discard them first.";
/// Hint: a branch with that name exists.
pub const GIT_HINT_BRANCH_EXISTS: &str = "A branch with this name exists already.";
/// Hint: git does not accept the name.
pub const GIT_HINT_INVALID_NAME: &str =
    "Git does not accept this branch name. A name cannot have spaces or some other characters.";

// Fetch, pull and push (G-17, G-18, #151).

/// The status bar while a fetch runs; a percent can follow.
pub const GIT_FETCHING: &str = "Fetching\u{2026}";
/// The status bar while a pull runs.
pub const GIT_PULLING: &str = "Pulling\u{2026}";
/// The status bar while a push runs.
pub const GIT_PUSHING: &str = "Pushing\u{2026}";
/// The status bar after a click on a running fetch, pull or push, until
/// git stops.
pub const GIT_CANCELLING: &str = "Stopping\u{2026}";
/// Tooltip of the sync item of the status bar when no remote command runs.
pub const GIT_SYNC_TOOLTIP: &str = "Fetch, pull or push";
/// Tooltip of the sync item and of the section title spinner while a remote
/// command runs.
pub const GIT_SYNC_CANCEL_TOOLTIP: &str = "Click to stop";
/// Title of the alert when a fetch fails.
pub const GIT_FETCH_FAILED: &str = "Could not fetch.";
/// Title of the alert when a pull fails.
pub const GIT_PULL_FAILED: &str = "Could not pull.";
/// Title of the alert when a push fails.
pub const GIT_PUSH_FAILED: &str = "Could not push.";
/// Hint: the remote refused the credentials, or git needed some.
pub const GIT_HINT_AUTH_FAILED: &str = "The remote did not accept your credentials. For SSH, add your key to the SSH agent (\u{201C}ssh-add\u{201D}). For HTTPS, store your credentials with a credential helper (for example the macOS Keychain). The app never asks for a password.";
/// Hint: ssh does not know the host key of the remote.
pub const GIT_HINT_HOST_KEY_UNKNOWN: &str = "SSH does not know this server yet. Connect to it once in Terminal (for example with \u{201C}git fetch\u{201D}), check its fingerprint and accept it. Then try again.";
/// Hint: the remote repository is not there, or the user may not see it.
pub const GIT_HINT_REMOTE_NOT_FOUND: &str = "The remote repository was not found, or you do not have access to it. Check the remote URL (\u{201C}git remote -v\u{201D}).";
/// Hint: the remote has commits that the branch does not have. No force
/// push in v1.0 (#147 OQ-3).
pub const GIT_HINT_PUSH_REJECTED: &str =
    "The remote has commits that your branch does not have. Pull first, then push again.";
/// Hint: the pull stopped with conflicts.
pub const GIT_HINT_CONFLICTS: &str = "The pull stopped with conflicts. The files are in Merge Conflicts in the Git panel. Resolve them and finish in Terminal, or abort.";
/// Hint: the branches diverged and the config does not say how to pull.
pub const GIT_HINT_DIVERGED: &str = "Your branch and its upstream both have new commits, and your git config does not say how to combine them. Set \u{201C}pull.rebase\u{201D} in Terminal (true to rebase, false to merge), then pull again.";
/// Hint: the branch has no upstream to pull from.
pub const GIT_HINT_NO_UPSTREAM: &str = "The branch has no upstream branch to pull from. Push it first, or set its upstream in Terminal.";
/// Hint: the branch has no upstream and no remote could be chosen for it.
pub const GIT_HINT_NO_PUSH_REMOTE: &str =
    "Git cannot choose a remote for this branch. Set one in Terminal.";

// Merge or rebase in progress (#151 OQ-2).

/// The bar of a repository with a merge in progress.
pub const GIT_MERGE_IN_PROGRESS: &str = "Merge in progress";
/// The bar of a repository with a rebase in progress.
pub const GIT_REBASE_IN_PROGRESS: &str = "Rebase in progress";
/// The hint of the bar: there is no Continue button in v1.0 (G-20).
pub const GIT_OPERATION_HINT: &str = "Resolve the conflicts, then finish in Terminal.";
/// The Abort button of the bar.
pub const GIT_ABORT: &str = "Abort";
/// The confirm alert of an abort of a merge.
pub const GIT_ABORT_MERGE_CONFIRM: &str = "Abort the merge?";
/// The confirm alert of an abort of a rebase.
pub const GIT_ABORT_REBASE_CONFIRM: &str = "Abort the rebase?";
/// The detail of the confirm alert of an abort of a merge.
pub const GIT_ABORT_MERGE_DETAIL: &str = "The branch, the staged changes and the files get their state from before the merge back. Your conflict resolutions are lost.";
/// The detail of the confirm alert of an abort of a rebase.
pub const GIT_ABORT_REBASE_DETAIL: &str =
    "The branch gets its commits from before the rebase back. Your conflict resolutions are lost.";
/// The button of the confirm alert of an abort of a merge.
pub const GIT_ABORT_MERGE: &str = "Abort Merge";
/// The button of the confirm alert of an abort of a rebase.
pub const GIT_ABORT_REBASE: &str = "Abort Rebase";
/// Title of the alert when an abort of a merge fails.
pub const GIT_ABORT_MERGE_FAILED: &str = "Could not abort the merge.";
/// Title of the alert when an abort of a rebase fails.
pub const GIT_ABORT_REBASE_FAILED: &str = "Could not abort the rebase.";

// Diff view (G-7, G-8, G-10).

/// Diff view: the file in the `HEAD` commit.
pub const DIFF_SIDE_HEAD: &str = "HEAD";
/// Diff view: the file in the index (staged).
pub const DIFF_SIDE_INDEX: &str = "Index";
/// Diff view: the file in the working tree.
pub const DIFF_SIDE_WORKING_TREE: &str = "Working Tree";
/// Diff view (Compare, F-5): the file on disk.
pub const DIFF_SIDE_DISK: &str = "Disk";
/// Diff view (Compare, F-5): the text in the tab, with unsaved changes.
pub const DIFF_SIDE_EDITOR: &str = "Editor";
/// Diff view: the layout button with two columns (G-7).
pub const DIFF_SIDE_BY_SIDE: &str = "Side by Side";
/// Diff view: the layout button with one column (G-8).
pub const DIFF_INLINE: &str = "Inline";
/// Diff view: the button that opens the file in the editor (#126 Q1).
pub const DIFF_OPEN_FILE: &str = "Open File";
/// Diff view: the two versions are the same.
pub const DIFF_NO_CHANGES: &str = "No changes.";
/// Diff view: a version is not text.
pub const DIFF_BINARY: &str = "Binary file: no text diff.";
/// Diff view: neither version has the file (#156 smoke 10.1). `old` and
/// `new` are the names of the versions. `staged` is true when the new
/// version is the index: the file is not staged now.
pub fn diff_no_file(old: &str, new: &str, staged: bool) -> String {
    let cause = if staged {
        "It is not staged now."
    } else {
        "It was deleted, moved or renamed."
    };
    format!("This file is not in {old} or in {new}. {cause}")
}
/// Diff view: no repository holds the file.
pub const DIFF_NO_REPOSITORY: &str = "This file is not in a git repository.";
/// Diff view: git did not read a version (the error follows).
pub const DIFF_FAILED: &str = "Git could not read this file.";
/// Diff view: marker on the last line of a side with no final newline,
/// as git's `\ No newline at end of file`.
pub const DIFF_NO_NEWLINE: &str = "No newline at end of file";
/// Diff view: the sign of a removed line in the inline layout.
pub const DIFF_SIGN_REMOVED: &str = "-";
/// Diff view: the sign of an added line in the inline layout.
pub const DIFF_SIGN_ADDED: &str = "+";

/// Diff view: a version is larger than the limit.
pub fn diff_too_large(limit_mb: u64) -> String {
    format!("This file is larger than {limit_mb} MB: no diff.")
}

/// The title of a diff tab: the file name and the two versions.
pub fn diff_tab_title(name: &str, old: &str, new: &str) -> String {
    format!("{name} ({old} ↔ {new})")
}

/// Diff tab in the tab bar, after the file name: HEAD ↔ Index.
pub const DIFF_TAB_STAGED: &str = "staged";
/// Diff tab in the tab bar, after the file name: Index ↔ Working Tree.
pub const DIFF_TAB_UNSTAGED: &str = "unstaged";
/// Diff tab in the tab bar, after the file name: HEAD ↔ Working Tree.
pub const DIFF_TAB_HEAD: &str = "HEAD";
/// Diff tab in the tab bar, after the file name: Disk ↔ Editor (F-5).
pub const DIFF_TAB_DISK: &str = "disk";

/// The dim text after the name of a diff tab: its short target word, and
/// the folder detail when other tabs show the same title.
pub fn diff_tab_detail(word: &str, folder: Option<&str>) -> String {
    match folder {
        Some(folder) => format!("{word} · {folder}"),
        None => word.to_owned(),
    }
}

/// The versions in the header of a diff tab.
pub fn diff_sides(old: &str, new: &str) -> String {
    format!("{old} ↔ {new}")
}

/// Diff view: the file is new and empty (no rows to show).
pub const DIFF_EMPTY_FILE_ADDED: &str = "New empty file.";

/// Diff view: an empty file was deleted (no rows to show).
pub const DIFF_EMPTY_FILE_DELETED: &str = "Empty file deleted.";

/// The VoiceOver label of the diff rows.
pub const DIFF_LIST_LABEL: &str = "Diff";

/// Commits ahead of the upstream, in the status bar (G-3).
pub fn git_ahead(count: u32) -> String {
    format!("↑{count}")
}

/// Commits behind the upstream, in the status bar (G-3).
pub fn git_behind(count: u32) -> String {
    format!("↓{count}")
}

/// The status bar text of a running fetch, pull or push: its label
/// ([`GIT_PULLING`]), then the percent of git's current phase, if git
/// knows it.
pub fn git_remote_progress(label: &str, percent: Option<u8>) -> String {
    match percent {
        Some(percent) => format!("{label} {percent}%"),
        None => label.to_owned(),
    }
}

/// Tooltip of the branch in the status bar.
pub fn git_branch_tooltip(upstream: Option<&str>) -> String {
    match upstream {
        Some(upstream) => format!("Git branch (upstream {upstream}). Click to switch branches."),
        None => "Git branch (no upstream). Click to switch branches.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_summary_texts() {
        assert_eq!(search_results(1, 1), "1 result in 1 file");
        assert_eq!(search_results(1_204, 3), "1,204 results in 3 files");
        assert_eq!(
            search_limit_reached(20_000),
            "Stopped at 20,000: refine the search"
        );
        assert_eq!(search_skipped(2), "2 files skipped");
        assert_eq!(
            search_skipped_tooltip(1, 0, 2),
            "1: binary\n2: not readable"
        );
        assert_eq!(search_skipped_tooltip(0, 3, 0), "3: larger than 20 MB");
    }

    #[test]
    fn diff_texts() {
        assert_eq!(
            diff_no_file(DIFF_SIDE_INDEX, DIFF_SIDE_WORKING_TREE, false),
            "This file is not in Index or in Working Tree. It was deleted, moved or renamed."
        );
        assert_eq!(
            diff_no_file(DIFF_SIDE_HEAD, DIFF_SIDE_INDEX, true),
            "This file is not in HEAD or in Index. It is not staged now."
        );
        assert_eq!(
            diff_tab_title("a.md", DIFF_SIDE_INDEX, DIFF_SIDE_WORKING_TREE),
            "a.md (Index ↔ Working Tree)"
        );
        assert_eq!(diff_sides(DIFF_SIDE_HEAD, DIFF_SIDE_INDEX), "HEAD ↔ Index");
        assert_eq!(diff_tab_detail(DIFF_TAB_STAGED, None), "staged");
        assert_eq!(
            diff_tab_detail(DIFF_TAB_UNSTAGED, Some("docs")),
            "unstaged · docs"
        );
        assert_eq!(
            diff_too_large(20),
            "This file is larger than 20 MB: no diff."
        );
    }

    #[test]
    fn file_size_units() {
        assert_eq!(file_size(0), "0 B");
        assert_eq!(file_size(980), "980 B");
        assert_eq!(file_size(1_023), "1,023 B");
        assert_eq!(file_size(1_024), "1.0 KB");
        assert_eq!(file_size(12_698), "12.4 KB");
        assert_eq!(file_size(1_048_575), "1.0 MB");
        assert_eq!(file_size(3_250_586), "3.1 MB");
        assert_eq!(file_size(1_294_073_446), "1,234.1 MB");
    }

    #[test]
    fn zoom_percent_text() {
        assert_eq!(zoom_percent(110), "110%");
    }

    #[test]
    fn word_count_groups_digits() {
        assert_eq!(word_count(0), "0 words");
        assert_eq!(word_count(1), "1 word");
        assert_eq!(word_count(999), "999 words");
        assert_eq!(word_count(1_204), "1,204 words");
        assert_eq!(word_count(1_234_567), "1,234,567 words");
    }
}
