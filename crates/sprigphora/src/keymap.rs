//! Default key bindings (K-5), for the actions that exist in M0.
//!
//! The menu bar shows these keys next to its items. User key bindings in a
//! JSON file are K-4 (v1.1).

use gpui_kit::{
    App, KeyBinding,
    component::input::{Copy, SelectAll},
};

use sprig_ui::{
    MAX_HEADING_LEVEL, MAX_TAB_NUMBER,
    actions::{
        ActivateTab, CloseAllTabs, CloseBranchPicker, CloseFindBar, CloseQuickOpen, CloseTab,
        CloseWindow, CollapseSelected, CycleViewMode, DiscardChanges, ExpandSelected, Find,
        FindAndReplace, FindNext, FindPrevious, FocusSearchField, FocusSearchResults, Hide,
        HideOthers, InsertLink, Minimize, NewFile, NextTab, OpenFile, OpenFolder, OpenSelected,
        OpenSettings, PreviousTab, QuickOpen, Quit, RefreshPreview, RemoveHeading, ReopenClosedTab,
        ResetZoom, Save, SaveAs, ScrollLineDown, ScrollLineUp, ScrollPageDown, ScrollPageUp,
        ScrollToBottom, ScrollToTop, SearchWorkspace, SelectNext, SelectPrevious, SetHeading,
        ShowGitPanel, SwapSplitSides, SwitchBranch, SwitchTabBackward, SwitchTabForward,
        ToggleBold, ToggleBulletList, ToggleDiffLayout, ToggleFullScreen, ToggleInlineCode,
        ToggleItalic, ToggleNumberedList, ToggleQuote, ToggleSidebar, ToggleStaged, ToggleTaskList,
        ZoomIn, ZoomOut,
    },
    branch_picker, diff_view, file_tree, find_bar, git_panel, preview, quick_open, search_panel,
};

/// Bind the default keys.
pub fn bind_default_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-n", NewFile, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        // ⌘W is Close Tab (K-5), so Close Window uses ⌘⇧W, as in other
        // macOS apps with tabs.
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        // Tabs (T-1, T-2).
        KeyBinding::new("cmd-w", CloseTab, None),
        // ⌥⌘W is "Close All" in macOS apps.
        KeyBinding::new("alt-cmd-w", CloseAllTabs, None),
        KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        // ⌃Tab: a tap swaps the last two tabs; with ⌃ held, the next Tabs
        // go right (POL-05). ⌃⇧Tab goes left. The menu shows the first
        // binding of Next / Previous Tab: ⌘⇧] / ⌘⇧[.
        KeyBinding::new("ctrl-tab", SwitchTabForward, None),
        KeyBinding::new("ctrl-shift-tab", SwitchTabBackward, None),
        KeyBinding::new("cmd-shift-]", NextTab, None),
        KeyBinding::new("cmd-shift-[", PreviousTab, None),
        // macOS can report ⌘⇧] and ⌘⇧[ as ⌘} and ⌘{ (the shifted keys).
        KeyBinding::new("cmd-}", NextTab, None),
        KeyBinding::new("cmd-{", PreviousTab, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-e", CycleViewMode, None),
        // A diff tab has no view modes: ⌘E changes its layout (#126).
        KeyBinding::new("cmd-e", ToggleDiffLayout, Some(diff_view::TAB_KEY_CONTEXT)),
        KeyBinding::new("alt-cmd-e", SwapSplitSides, None),
        KeyBinding::new("cmd-r", RefreshPreview, None),
        // Zoom (E-12). ⌘+ is ⌘⇧= on a US layout, and macOS can report it
        // as ⌘+ (the shifted key), so both are bound. ⌘= (no ⇧) zooms in
        // too, as in browsers.
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd-shift-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ResetZoom, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-m", Minimize, None),
        // Find and replace (E-8). ⌘F and ⌥⌘F use the selected text, so
        // there is no Use Selection for Find (macOS ⌘E is Cycle View Mode).
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("alt-cmd-f", FindAndReplace, None),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("cmd-shift-g", FindPrevious, None),
        KeyBinding::new("escape", CloseFindBar, Some(find_bar::KEY_CONTEXT)),
        // File tree (W-4).
        KeyBinding::new("up", SelectPrevious, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("left", CollapseSelected, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("right", ExpandSelected, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("enter", OpenSelected, Some(file_tree::KEY_CONTEXT)),
        // Read mode scroll keys (POL-09): the preview has the focus.
        KeyBinding::new("cmd-up", ScrollToTop, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("home", ScrollToTop, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("cmd-down", ScrollToBottom, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("end", ScrollToBottom, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("pageup", ScrollPageUp, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("shift-space", ScrollPageUp, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("pagedown", ScrollPageDown, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("space", ScrollPageDown, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("up", ScrollLineUp, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("down", ScrollLineDown, Some(preview::KEY_CONTEXT)),
        // Copy and select the preview text (#166, E-14). The same actions
        // as a text field, so Edit ▸ Copy and Edit ▸ Select All work too.
        KeyBinding::new("cmd-c", Copy, Some(preview::KEY_CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(preview::KEY_CONTEXT)),
        // Quick Open (T-6). ⏎ is the field's own enter event.
        KeyBinding::new("cmd-p", QuickOpen, None),
        KeyBinding::new("escape", CloseQuickOpen, Some(quick_open::KEY_CONTEXT)),
        KeyBinding::new("up", SelectPrevious, Some(quick_open::FIELD_KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(quick_open::FIELD_KEY_CONTEXT)),
        // Search panel (S-1, M2-02). The editor binds ⌘⇧F to its own
        // Replace, which it does not handle, so the key comes here.
        KeyBinding::new("cmd-shift-f", SearchWorkspace, None),
        KeyBinding::new(
            "down",
            FocusSearchResults,
            Some(search_panel::FIELD_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "up",
            SelectPrevious,
            Some(search_panel::RESULTS_KEY_CONTEXT),
        ),
        KeyBinding::new("down", SelectNext, Some(search_panel::RESULTS_KEY_CONTEXT)),
        KeyBinding::new(
            "left",
            CollapseSelected,
            Some(search_panel::RESULTS_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "right",
            ExpandSelected,
            Some(search_panel::RESULTS_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "enter",
            OpenSelected,
            Some(search_panel::RESULTS_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            FocusSearchField,
            Some(search_panel::RESULTS_KEY_CONTEXT),
        ),
        // Git panel (G-2, M3-04). ⌘⇧G is Find Previous, as in macOS apps
        // (#124 Q4).
        KeyBinding::new("ctrl-shift-g", ShowGitPanel, None),
        KeyBinding::new("up", SelectPrevious, Some(git_panel::KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(git_panel::KEY_CONTEXT)),
        KeyBinding::new("left", CollapseSelected, Some(git_panel::KEY_CONTEXT)),
        KeyBinding::new("right", ExpandSelected, Some(git_panel::KEY_CONTEXT)),
        KeyBinding::new("enter", OpenSelected, Some(git_panel::KEY_CONTEXT)),
        // Stage or unstage, and discard, only while the list has focus: no
        // global key (#148 OQ-2).
        KeyBinding::new("space", ToggleStaged, Some(git_panel::KEY_CONTEXT)),
        KeyBinding::new(
            "cmd-backspace",
            DiscardChanges,
            Some(git_panel::KEY_CONTEXT),
        ),
        // Branch picker (G-16, #150 OQ-1). ⌘⇧B is Bold. ⏎ is the field's
        // own enter event. No delete key: ⌘⌫ edits the field.
        KeyBinding::new("ctrl-shift-b", SwitchBranch, None),
        KeyBinding::new(
            "escape",
            CloseBranchPicker,
            Some(branch_picker::KEY_CONTEXT),
        ),
        KeyBinding::new("up", SelectPrevious, Some(branch_picker::FIELD_KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(branch_picker::FIELD_KEY_CONTEXT)),
    ]);
    // Format (E-10, #52 Q1). ⌘B is Toggle Sidebar and ⌘1–⌘9 are tabs, so
    // bold and headings use other keys. macOS can report a shifted key as
    // its shifted character (⌘⇧8 as ⌘*), so those are bound both ways. The
    // shifted characters are those of a US layout; on other layouts the
    // second binding is not reached, which does no harm.
    cx.bind_keys([
        KeyBinding::new("cmd-shift-b", ToggleBold, None),
        KeyBinding::new("cmd-i", ToggleItalic, None),
        KeyBinding::new("cmd-shift-c", ToggleInlineCode, None),
        KeyBinding::new("cmd-k", InsertLink, None),
        KeyBinding::new("cmd-shift-8", ToggleBulletList, None),
        KeyBinding::new("cmd-*", ToggleBulletList, None),
        KeyBinding::new("cmd-shift-7", ToggleNumberedList, None),
        KeyBinding::new("cmd-&", ToggleNumberedList, None),
        KeyBinding::new("cmd-shift-9", ToggleTaskList, None),
        KeyBinding::new("cmd-(", ToggleTaskList, None),
        KeyBinding::new("cmd-shift-.", ToggleQuote, None),
        KeyBinding::new("cmd->", ToggleQuote, None),
    ]);
    // ⌥⌘1–⌥⌘6: heading 1 to 6; ⌥⌘0: remove the heading.
    cx.bind_keys(
        HEADING_KEYS
            .iter()
            .zip(1..=MAX_HEADING_LEVEL)
            .map(|(key, level)| KeyBinding::new(key, SetHeading { level }, None)),
    );
    cx.bind_keys([KeyBinding::new("alt-cmd-0", RemoveHeading, None)]);
    // ⌘1–⌘9: go to tab 1 to 9; ⌘9 goes to the last tab (#47 Q1).
    cx.bind_keys(
        TAB_NUMBER_KEYS
            .iter()
            .zip(1..)
            .map(|(key, number)| KeyBinding::new(key, ActivateTab { number }, None)),
    );
}

/// The keys of ⌘1–⌘9, in tab number order.
const TAB_NUMBER_KEYS: [&str; MAX_TAB_NUMBER] = [
    "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
];

/// The keys of heading 1–6, in level order.
const HEADING_KEYS: [&str; MAX_HEADING_LEVEL as usize] = [
    "alt-cmd-1",
    "alt-cmd-2",
    "alt-cmd-3",
    "alt-cmd-4",
    "alt-cmd-5",
    "alt-cmd-6",
];
