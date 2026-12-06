//! The macOS menu bar.
//!
//! macOS asks the app if each menu item can run before it shows a menu. An
//! item is enabled only if a handler for its action exists, so items for
//! later work, or that need an open file (Cycle View Mode), show as
//! disabled.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};
use sprig_ui::{
    actions::{
        About, CloseTab, CloseWindow, CycleViewMode, Find, FindAndReplace, FindNext, FindPrevious,
        Hide, HideOthers, Minimize, NewFile, NextTab, OpenFolder, OpenSettings, PreviousTab, Quit,
        RefreshPreview, ReopenClosedTab, Save, SaveAs, ShowAll, ShowDefaultSettings, ShowHelp,
        SwapSplitSides, ToggleFullScreen, ToggleSidebar, UseSelectionForFind, Zoom,
    },
    strings,
};

/// Set the menu bar of the app.
pub fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new(strings::APP_NAME).items([
            MenuItem::action(strings::menu_about(), About),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_SETTINGS, OpenSettings),
            MenuItem::action(strings::MENU_DEFAULT_SETTINGS, ShowDefaultSettings),
            MenuItem::separator(),
            MenuItem::os_submenu(strings::MENU_SERVICES, SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(strings::menu_hide(), Hide),
            MenuItem::action(strings::MENU_HIDE_OTHERS, HideOthers),
            MenuItem::action(strings::MENU_SHOW_ALL, ShowAll),
            MenuItem::separator(),
            MenuItem::action(strings::menu_quit(), Quit),
        ]),
        Menu::new(strings::MENU_FILE).items([
            MenuItem::action(strings::MENU_NEW_FILE, NewFile),
            MenuItem::action(strings::MENU_OPEN_FOLDER, OpenFolder),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_SAVE, Save),
            MenuItem::action(strings::MENU_SAVE_AS, SaveAs),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_CLOSE_TAB, CloseTab),
            MenuItem::action(strings::MENU_REOPEN_CLOSED_TAB, ReopenClosedTab),
            MenuItem::action(strings::MENU_CLOSE_WINDOW, CloseWindow),
        ]),
        // The text input of gpui-component handles these actions; they are
        // enabled when a text field has focus.
        Menu::new(strings::MENU_EDIT).items([
            MenuItem::os_action(strings::MENU_UNDO, Undo, OsAction::Undo),
            MenuItem::os_action(strings::MENU_REDO, Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(strings::MENU_CUT, Cut, OsAction::Cut),
            MenuItem::os_action(strings::MENU_COPY, Copy, OsAction::Copy),
            MenuItem::os_action(strings::MENU_PASTE, Paste, OsAction::Paste),
            MenuItem::os_action(strings::MENU_SELECT_ALL, SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            // Find and replace (E-8): enabled when a tab is open.
            MenuItem::submenu(Menu::new(strings::MENU_FIND).items([
                MenuItem::action(strings::MENU_FIND_ITEM, Find),
                MenuItem::action(strings::MENU_FIND_AND_REPLACE, FindAndReplace),
                MenuItem::action(strings::MENU_FIND_NEXT, FindNext),
                MenuItem::action(strings::MENU_FIND_PREVIOUS, FindPrevious),
                MenuItem::separator(),
                MenuItem::action(strings::MENU_USE_SELECTION_FOR_FIND, UseSelectionForFind),
            ])),
        ]),
        Menu::new(strings::MENU_VIEW).items([
            MenuItem::action(strings::MENU_TOGGLE_SIDEBAR, ToggleSidebar),
            MenuItem::action(strings::MENU_CYCLE_VIEW_MODE, CycleViewMode),
            MenuItem::action(strings::MENU_SWAP_SPLIT_SIDES, SwapSplitSides),
            MenuItem::action(strings::MENU_REFRESH_PREVIEW, RefreshPreview),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_TOGGLE_FULL_SCREEN, ToggleFullScreen),
        ]),
        Menu::new(strings::MENU_WINDOW).items([
            MenuItem::action(strings::MENU_MINIMIZE, Minimize),
            MenuItem::action(strings::MENU_ZOOM, Zoom),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_PREVIOUS_TAB, PreviousTab),
            MenuItem::action(strings::MENU_NEXT_TAB, NextTab),
        ]),
        Menu::new(strings::MENU_HELP).items([MenuItem::action(strings::menu_help(), ShowHelp)]),
    ]);
}
