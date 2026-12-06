//! Default key bindings (K-5), for the actions that exist in M0.
//!
//! The menu bar shows these keys next to its items. User key bindings in a
//! JSON file are K-4 (v1.1).

use gpui_kit::{App, KeyBinding};

use sprig_ui::{
    MAX_TAB_NUMBER,
    actions::{
        ActivateTab, CloseFindBar, CloseTab, CloseWindow, CollapseSelected, CycleViewMode,
        ExpandSelected, Find, FindAndReplace, FindNext, FindPrevious, Hide, HideOthers, Minimize,
        NewFile, NextTab, OpenFolder, OpenSelected, OpenSettings, PreviousTab, Quit,
        RefreshPreview, ReopenClosedTab, Save, SaveAs, SelectNext, SelectPrevious, SwapSplitSides,
        ToggleFullScreen, ToggleSidebar,
    },
    file_tree, find_bar,
};

/// Bind the default keys.
pub fn bind_default_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-n", NewFile, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        // ⌘W is Close Tab (K-5), so Close Window uses ⌘⇧W, as in other
        // macOS apps with tabs.
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        // Tabs (T-1, T-2).
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("cmd-shift-]", NextTab, None),
        KeyBinding::new("cmd-shift-[", PreviousTab, None),
        // macOS can report ⌘⇧] and ⌘⇧[ as ⌘} and ⌘{ (the shifted keys).
        KeyBinding::new("cmd-}", NextTab, None),
        KeyBinding::new("cmd-{", PreviousTab, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-e", CycleViewMode, None),
        KeyBinding::new("alt-cmd-e", SwapSplitSides, None),
        KeyBinding::new("cmd-r", RefreshPreview, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-m", Minimize, None),
        // Find and replace (E-8). Use Selection for Find has no key: macOS
        // uses ⌘E for it, but ⌘E is Cycle View Mode (#51 Q2). User key
        // bindings are K-4 (v1.1).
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
    ]);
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
