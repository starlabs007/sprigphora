//! Default key bindings (K-5), for the actions that exist in M0.
//!
//! The menu bar shows these keys next to its items. User key bindings in a
//! JSON file are K-4 (v1.1).

use gpui_kit::{App, KeyBinding};
use sprig_ui::{
    actions::{
        CloseWindow, CollapseSelected, CycleViewMode, ExpandSelected, Hide, HideOthers, Minimize,
        NewFile, OpenFolder, OpenSelected, OpenSettings, Quit, Save, SaveAs, SelectNext,
        SelectPrevious, SwapSplitSides, ToggleFullScreen, ToggleSidebar,
    },
    file_tree,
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
        // ⌘W is "Close tab" in K-5 (M1), so Close Window uses ⌘⇧W, as in
        // other macOS apps with tabs.
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-e", CycleViewMode, None),
        KeyBinding::new("alt-cmd-e", SwapSplitSides, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-m", Minimize, None),
        // File tree (W-4).
        KeyBinding::new("up", SelectPrevious, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("left", CollapseSelected, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("right", ExpandSelected, Some(file_tree::KEY_CONTEXT)),
        KeyBinding::new("enter", OpenSelected, Some(file_tree::KEY_CONTEXT)),
    ]);
}
