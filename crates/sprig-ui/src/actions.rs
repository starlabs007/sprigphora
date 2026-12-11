//! Actions of the app shell (M0-04).
//!
//! The action types live here, because views in this crate handle some of
//! them (for example [`ToggleSidebar`]). The `sprigphora` crate binds keys
//! to them, puts them in the menu bar and handles the app-level ones.
//!
//! A menu item is enabled only when some handler for its action exists. So
//! an action that has no handler yet shows as a disabled menu item.

use std::path::PathBuf;

/// Namespace of all Sprigphora actions (as in key binding files, K-4).
macro_rules! sprig_actions {
    ($($(#[$attr:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$attr])*
            #[derive(Clone, PartialEq, Debug, Default, gpui::Action)]
            #[action(namespace = sprigphora)]
            pub struct $name;
        )*
    };
}

sprig_actions!(
    /// Show the About panel.
    About,
    /// Open the settings file (K-1). In M0 it opens in the default macOS
    /// editor; the app makes the file first if it does not exist.
    OpenSettings,
    /// Show all settings with their default values, read-only.
    ShowDefaultSettings,
    /// Hide the app (⌘H).
    Hide,
    /// Hide the other apps (⌥⌘H).
    HideOthers,
    /// Show all apps.
    ShowAll,
    /// Quit the app.
    Quit,
    /// Show the folder picker and open the selected folder (W-1).
    OpenFolder,
    /// Show the file picker and open the selected files (⌘O, F-1).
    OpenFile,
    /// Close the active window.
    CloseWindow,
    /// Make a new untitled document (⌘N). Its first save asks for a path.
    NewFile,
    /// Save the document (⌘S, F-4). Nothing happens if it is clean.
    Save,
    /// Save the document to a new path (⌘⇧S, F-4).
    SaveAs,
    /// Show or hide the left sidebar.
    ToggleSidebar,
    /// Go to the next view mode: Read, Split vertical, Split horizontal
    /// (E-1 to E-2a). Enabled when a file is open.
    CycleViewMode,
    /// Swap the editor and the preview in a split mode (E-2c).
    SwapSplitSides,
    /// Parse the text again and show it in the preview (⌘R, TDD §11.4).
    /// Enabled only for a large file, where the preview updates only on
    /// save.
    RefreshPreview,
    /// Read mode: scroll the preview to the start of the document (⌘↑,
    /// Home; POL-09).
    ScrollToTop,
    /// Read mode: scroll the preview to the end of the document (⌘↓, End;
    /// POL-09).
    ScrollToBottom,
    /// Read mode: scroll the preview up by one page (Page Up, ⇧Space;
    /// POL-09).
    ScrollPageUp,
    /// Read mode: scroll the preview down by one page (Page Down, Space;
    /// POL-09).
    ScrollPageDown,
    /// Read mode: scroll the preview up by a small step (↑, POL-09).
    ScrollLineUp,
    /// Read mode: scroll the preview down by a small step (↓, POL-09).
    ScrollLineDown,
    /// Make the editor and preview fonts of the window one step larger
    /// (⌘+, E-12). Enabled below the largest zoom.
    ZoomIn,
    /// Make the editor and preview fonts of the window one step smaller
    /// (⌘-, E-12). Enabled above the smallest zoom.
    ZoomOut,
    /// Set the zoom of the window back to 100 % (⌘0, E-12). Enabled when
    /// the zoom is not 100 %.
    ResetZoom,
    /// Turn split-mode scroll sync (E-3) of the window off or on. The menu
    /// item has a checkmark while sync is on.
    ToggleScrollSync,
    /// Show or hide the frame rate counter of the window's status bar
    /// (#140, TDD §11.3). The menu item has a checkmark while it shows.
    ToggleFrameRate,
    /// Close the active tab (⌘W, T-1).
    CloseTab,
    /// Close all tabs of the active window (⌥⌘W, T-1). The guard (F-6)
    /// asks about each tab with unsaved changes. The window stays open.
    CloseAllTabs,
    /// Open the last closed tab again (⌘⇧T, T-1).
    ReopenClosedTab,
    /// Activate the next tab in bar order (⌘⇧], T-2).
    NextTab,
    /// Activate the previous tab in bar order (⌘⇧[, T-2).
    PreviousTab,
    /// ⌃Tab (T-2, POL-05): a tap goes to the last used tab, so taps swap
    /// the last two tabs. With ⌃ held, the first Tab goes to the last
    /// used tab and each next Tab to the tab on its right.
    SwitchTabForward,
    /// ⌃⇧Tab (T-2, POL-05): the tab on the left, also with ⌃ held after
    /// ⌃Tab.
    SwitchTabBackward,
    /// Show the find bar and focus its find field (⌘F, E-8). In Read mode
    /// the tab goes to its last split mode first (#51 Q1).
    Find,
    /// Show the find bar with its replace field (⌥⌘F, E-8).
    FindAndReplace,
    /// Select the next match, with wrap (⌘G, E-8).
    FindNext,
    /// Select the previous match, with wrap (⌘⇧G, E-8).
    FindPrevious,
    /// Close the find bar and focus the editor (Esc in the find bar).
    CloseFindBar,
    /// Show the Search panel and focus its query field (⌘⇧F, S-1). The
    /// sidebar shows if it is hidden. Enabled when a folder is open.
    SearchWorkspace,
    /// Search panel: move from the query field to the result list (↓).
    FocusSearchResults,
    /// Show the Git panel and focus its list (⌃⇧G, G-2). The sidebar
    /// shows if it is hidden.
    ShowGitPanel,
    /// Diff view: switch the layout of the active diff tab between side
    /// by side and inline (G-7, G-8, #126 Q2).
    ToggleDiffLayout,
    /// Git ▸ Compare with HEAD: open the diff of the file of the active
    /// tab against the last commit (G-10, #126). In the Git menu since
    /// #148 (was in File).
    CompareWithHead,
    /// Git ▸ Stage File (G-12, #148): stage the file of the selected Git
    /// panel row when the panel has focus, else of the active tab.
    StageFile,
    /// Git ▸ Unstage File: unstage the file of the selected row, or of the
    /// active tab.
    UnstageFile,
    /// Git ▸ Discard Changes… (G-14, ⌘⌫ in the Git panel): discard the work
    /// tree changes of the file of the selected row, or of the active tab,
    /// after a confirm. An untracked file goes to the Trash.
    DiscardChanges,
    /// Edit ▸ Revert Change at Cursor (G-14, #152): put the base lines of the
    /// changed block at the cursor back in the editor, as one undo step.
    /// The file is not saved (F-11). Enabled in an editor that can change
    /// and has git marks.
    RevertHunk,
    /// Git panel (Space): stage the selected row, or unstage it in Staged
    /// Changes (#148 OQ-2).
    ToggleStaged,
    /// Git ▸ Commit (G-15, #149): commit the staged changes with the
    /// message of the commit box. When the box cannot commit, the Git panel
    /// shows and the summary field gets the focus. ⌘⏎ in the box commits.
    Commit,
    /// Git ▸ Amend Last Commit: turn amend on or off in the commit box,
    /// show the Git panel and focus the summary field. Enabled when the
    /// target repository has a commit.
    AmendLastCommit,
    /// Git ▸ Switch Branch… (⌃⇧B, G-16, #150), or a click on the branch in
    /// the status bar: show the branch picker of the repository of the
    /// status bar branch, or focus its field if it shows. Enabled when the
    /// status bar shows a branch.
    SwitchBranch,
    /// Git ▸ Fetch (G-17, #151): fetch from the remote of the repository of
    /// the status bar branch. Progress shows in the status bar. Enabled
    /// when the status bar shows a branch and no fetch, pull or push of its
    /// repository runs.
    Fetch,
    /// Git ▸ Pull: pull into the branch of the repository of the status bar
    /// branch. Enabled as [`Fetch`].
    Pull,
    /// Git ▸ Push: push the branch of the repository of the status bar
    /// branch. Enabled as [`Fetch`].
    Push,
    /// Git ▸ Abort Merge…: abort the merge or rebase in progress of the
    /// repository of the status bar branch, after a confirm (#151 OQ-2,
    /// #161 review). The bar in the Git panel has the same button. Enabled
    /// when that repository has one.
    AbortMerge,
    /// Close the branch picker and switch to no branch (Esc).
    CloseBranchPicker,
    /// Search panel: move from the result list to the query field (Esc).
    FocusSearchField,
    /// Enter or exit full screen.
    ToggleFullScreen,
    /// Minimize the active window.
    Minimize,
    /// Zoom the active window.
    Zoom,
    /// Open the project page in the browser.
    ShowHelp,
    /// File tree (W-4), Quick Open (T-6) and the Search panel: select the
    /// next row (↓).
    SelectNext,
    /// File tree, Quick Open and the Search panel: select the previous row
    /// (↑).
    SelectPrevious,
    /// Show the Quick Open panel (⌘P, T-6): find a file of the workspace by
    /// its path and open it. Enabled when a folder is open.
    QuickOpen,
    /// Close the Quick Open panel and open no file (Esc).
    CloseQuickOpen,
    /// File tree: expand the selected folder, or go to its first child (→).
    /// Search panel: expand the selected file.
    ExpandSelected,
    /// File tree: collapse the selected folder, or go to its parent (←).
    /// Search panel: collapse the selected file, or go to its file row.
    CollapseSelected,
    /// File tree: open the selected file, or expand or collapse the
    /// selected folder (⏎). Search panel: open the selected result.
    OpenSelected,
    /// Format (E-10): bold, `**`.
    ToggleBold,
    /// Format: italic, `*`.
    ToggleItalic,
    /// Format: inline code.
    ToggleInlineCode,
    /// Format: insert a link.
    InsertLink,
    /// Format: bullet list.
    ToggleBulletList,
    /// Format: numbered list.
    ToggleNumberedList,
    /// Format: task list.
    ToggleTaskList,
    /// Format: quote.
    ToggleQuote,
    /// Format: remove the heading marker of the selected lines (they become
    /// paragraphs). Enabled only when a selected line is a heading.
    RemoveHeading,
    /// File ▸ Open Recent ▸ Clear Menu (F-7): forget the recent workspaces
    /// and files.
    ClearRecentItems,
);

/// File ▸ Open Recent (F-7): open a recent workspace folder.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = sprigphora, no_json)]
pub struct OpenRecentWorkspace {
    /// The workspace folder.
    pub path: PathBuf,
}

/// File ▸ Open Recent (F-7): open a recent file.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = sprigphora, no_json)]
pub struct OpenRecentFile {
    /// The file.
    pub path: PathBuf,
}

/// Format (E-10): set the heading level of the selected lines, 1 to 6.
/// [`RemoveHeading`] makes them paragraphs.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = sprigphora, no_json)]
pub struct SetHeading {
    /// The heading level, 1 to 6.
    pub level: u8,
}

/// Open these folders and files (W-1, F-1). Each folder opens as a
/// workspace: the app activates a window that has the folder open already,
/// else uses an empty window (`target` first), else opens a new window.
/// Each file opens as a tab: in the window whose workspace holds it, else
/// in `target` or the front window.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = sprigphora, no_json)]
pub struct OpenPaths {
    /// The folders and files to open.
    pub paths: Vec<PathBuf>,
    /// The window to use first (the window of a drop).
    pub target: Option<gpui::AnyWindowHandle>,
}

/// Activate tab `number`, counted from 1 (⌘1–⌘9, T-2). The highest number
/// goes to the last tab.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = sprigphora, no_json)]
pub struct ActivateTab {
    /// The tab number, from 1.
    pub number: usize,
}
