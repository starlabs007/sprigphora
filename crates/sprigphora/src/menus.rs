//! The macOS menu bar.
//!
//! macOS asks the app if each menu item can run before it shows a menu. An
//! item is enabled only if a handler for its action exists, so items for
//! later work, or that need an open file (Cycle View Mode), show as
//! disabled.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use std::path::Path;

use gpui_kit::{App, Menu, MenuItem, OsAction, SystemMenuType};

use sprig_ui::{
    MAX_HEADING_LEVEL, MenuChecks, RecentItems,
    actions::{
        AbortMerge, About, AmendLastCommit, ClearRecentItems, CloseAllTabs, CloseTab, CloseWindow,
        Commit, CompareWithHead, CycleViewMode, DiscardChanges, Fetch, Find, FindAndReplace,
        FindNext, FindPrevious, Hide, HideOthers, InsertLink, Minimize, NewFile, NextTab, OpenFile,
        OpenFolder, OpenRecentFile, OpenRecentWorkspace, OpenSettings, PreviousTab, Pull, Push,
        QuickOpen, Quit, RefreshPreview, RemoveHeading, ReopenClosedTab, ResetZoom, RevertHunk,
        Save, SaveAs, SearchWorkspace, SetHeading, ShowAll, ShowDefaultSettings, ShowGitPanel,
        ShowHelp, StageFile, SwapSplitSides, SwitchBranch, ToggleBold, ToggleBulletList,
        ToggleDiffLayout, ToggleFrameRate, ToggleFullScreen, ToggleInlineCode, ToggleItalic,
        ToggleNumberedList, ToggleQuote, ToggleScrollSync, ToggleSidebar, ToggleTaskList,
        UnstageFile, Zoom, ZoomIn, ZoomOut,
    },
    strings,
};

/// Set the menu bar of the app, and set it again when the checkmarks of
/// the active window ([`MenuChecks`]) or the recent items change.
pub fn install(cx: &mut App) {
    set_menus(cx);
    list_open_windows(cx);
    cx.observe_global::<MenuChecks>(set_menus).detach();
    cx.observe_global::<RecentItems>(set_menus).detach();
}

/// Add the windows that are open now to the Window menu (#170). The start
/// windows open before the menu bar is set (TDD §11.2), and AppKit does not
/// add a window that is open to a Window menu that is set later. A title
/// change adds the window to the menu (`changeWindowsItem`), so set each
/// title again. A window that opens later is added by AppKit, also after
/// the menu bar is set again.
fn list_open_windows(cx: &mut App) {
    for handle in cx.windows() {
        let result = handle.update(cx, |_, window, _| {
            let title = window.window_title();
            window.set_window_title(&title);
        });
        if let Err(err) = result {
            tracing::warn!("cannot add a window to the Window menu: {err:#}");
        }
    }
}

/// Set the menu bar of the app, with the checkmarks of the active window.
pub fn set_menus(cx: &mut App) {
    let checks = cx.try_global::<MenuChecks>().copied().unwrap_or_default();
    let menus = menu_bar(checks, recent_items(cx));
    cx.set_menus(menus);
}

/// The menu bar: the menus in order, with the checkmarks `checks` and the
/// File ▸ Open Recent items `recent`. A pure function, so a test can check
/// the menus (#164): gpui's test platform drops the menus that
/// [`set_menus`] gives it.
pub fn menu_bar(checks: MenuChecks, recent: Vec<MenuItem>) -> Vec<Menu> {
    vec![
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
            MenuItem::action(strings::MENU_OPEN_FILE, OpenFile),
            MenuItem::action(strings::MENU_OPEN_FOLDER, OpenFolder),
            MenuItem::submenu(Menu::new(strings::MENU_OPEN_RECENT).items(recent)),
            MenuItem::action(strings::MENU_QUICK_OPEN, QuickOpen),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_SAVE, Save),
            MenuItem::action(strings::MENU_SAVE_AS, SaveAs),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_CLOSE_TAB, CloseTab),
            MenuItem::action(strings::MENU_CLOSE_ALL_TABS, CloseAllTabs),
            MenuItem::action(strings::MENU_REOPEN_CLOSED_TAB, ReopenClosedTab),
            MenuItem::action(strings::MENU_CLOSE_WINDOW, CloseWindow),
        ]),
        // The text input of gpui-component handles these actions; they are
        // enabled when a text field has focus. The preview handles Copy and
        // Select All too (#166): enabled when the preview has the focus.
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
                // S-1: enabled when a folder is open.
                MenuItem::action(strings::MENU_SEARCH_WORKSPACE, SearchWorkspace),
            ])),
            MenuItem::separator(),
            // G-14: enabled in an editor that can change and has git marks.
            MenuItem::action(strings::MENU_REVERT_CHANGE, RevertHunk),
        ]),
        // The editor pane handles these (E-10): enabled when the editor
        // shows.
        Menu::new(strings::MENU_FORMAT).items([
            MenuItem::action(strings::MENU_BOLD, ToggleBold),
            MenuItem::action(strings::MENU_ITALIC, ToggleItalic),
            MenuItem::action(strings::MENU_INLINE_CODE, ToggleInlineCode),
            MenuItem::action(strings::MENU_LINK, InsertLink),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new(strings::MENU_HEADING).items(heading_items())),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_BULLET_LIST, ToggleBulletList),
            MenuItem::action(strings::MENU_NUMBERED_LIST, ToggleNumberedList),
            MenuItem::action(strings::MENU_TASK_LIST, ToggleTaskList),
            MenuItem::action(strings::MENU_QUOTE, ToggleQuote),
        ]),
        Menu::new(strings::MENU_VIEW).items([
            MenuItem::action(strings::MENU_TOGGLE_SIDEBAR, ToggleSidebar),
            MenuItem::action(strings::MENU_CYCLE_VIEW_MODE, CycleViewMode),
            MenuItem::action(strings::MENU_TOGGLE_DIFF_LAYOUT, ToggleDiffLayout),
            MenuItem::action(strings::MENU_SWAP_SPLIT_SIDES, SwapSplitSides),
            MenuItem::action(strings::MENU_REFRESH_PREVIEW, RefreshPreview),
            MenuItem::action(strings::MENU_TOGGLE_SCROLL_SYNC, ToggleScrollSync)
                .checked(checks.scroll_sync),
            MenuItem::action(strings::MENU_TOGGLE_FRAME_RATE, ToggleFrameRate)
                .checked(checks.show_fps),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_ZOOM_IN, ZoomIn),
            MenuItem::action(strings::MENU_ZOOM_OUT, ZoomOut),
            MenuItem::action(strings::MENU_RESET_ZOOM, ResetZoom),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_TOGGLE_FULL_SCREEN, ToggleFullScreen),
        ]),
        git_menu(checks),
        Menu::new(strings::MENU_WINDOW).items([
            MenuItem::action(strings::MENU_MINIMIZE, Minimize),
            MenuItem::action(strings::MENU_ZOOM, Zoom),
            MenuItem::separator(),
            MenuItem::action(strings::MENU_PREVIOUS_TAB, PreviousTab),
            MenuItem::action(strings::MENU_NEXT_TAB, NextTab),
        ]),
        Menu::new(strings::MENU_HELP).items([MenuItem::action(strings::menu_help(), ShowHelp)]),
    ]
}

/// The Git menu (#148 OQ-5), between View and Window. Its file items act
/// on the selected Git panel row while the panel list has focus, else on
/// the active document tab's file. An item is enabled only when the row,
/// or a row of the file, has its action and no write is pending for it
/// (#156 smoke 10.8). The file's rows come from a map of the status by
/// path, made with the groups, so the check on each frame is cheap (P-7).
/// Commit and Amend Last Commit (#149) act on the commit box of the Git
/// panel; Amend Last Commit has a checkmark while amend is on. Switch
/// Branch… (#150) shows the branch picker of the repository of the status
/// bar branch. Fetch, Pull and Push (#151) run on that repository; they are
/// disabled while one of them runs there. Abort Merge… is enabled while
/// that repository has a merge or rebase in progress (#161 review).
pub fn git_menu(checks: MenuChecks) -> Menu {
    Menu::new(strings::MENU_GIT).items([
        MenuItem::action(strings::MENU_SHOW_GIT_PANEL, ShowGitPanel),
        MenuItem::action(strings::MENU_COMPARE_WITH_HEAD, CompareWithHead),
        MenuItem::separator(),
        MenuItem::action(strings::MENU_STAGE_FILE, StageFile),
        MenuItem::action(strings::MENU_UNSTAGE_FILE, UnstageFile),
        MenuItem::action(strings::MENU_DISCARD_CHANGES, DiscardChanges),
        MenuItem::separator(),
        MenuItem::action(strings::MENU_COMMIT, Commit),
        MenuItem::action(strings::MENU_AMEND_LAST_COMMIT, AmendLastCommit).checked(checks.amend),
        MenuItem::separator(),
        MenuItem::action(strings::MENU_SWITCH_BRANCH, SwitchBranch),
        MenuItem::separator(),
        MenuItem::action(strings::MENU_FETCH, Fetch),
        MenuItem::action(strings::MENU_PULL, Pull),
        MenuItem::action(strings::MENU_PUSH, Push),
        MenuItem::action(strings::MENU_ABORT_MERGE, AbortMerge),
    ])
}

/// File ▸ Open Recent (F-7): the recent workspaces, the recent files, then
/// Clear Menu.
pub fn recent_items(cx: &App) -> Vec<MenuItem> {
    let lists = RecentItems::lists(cx);
    let workspaces = lists.workspaces.iter().map(|path| {
        let path = path.clone();
        MenuItem::action(recent_label(&path), OpenRecentWorkspace { path })
    });
    let files = lists.files.iter().map(|path| {
        let path = path.clone();
        MenuItem::action(recent_label(&path), OpenRecentFile { path })
    });
    let mut items: Vec<MenuItem> = workspaces.collect();
    if !items.is_empty() && !lists.files.is_empty() {
        items.push(MenuItem::separator());
    }
    items.extend(files);
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::action(
        strings::MENU_CLEAR_RECENT,
        ClearRecentItems,
    ));
    items
}

/// The menu text of a recent item: its name, and the folder that holds
/// it, with `~` for the home folder.
fn recent_label(path: &Path) -> String {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let folder = path.parent().unwrap_or(path);
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let folder = match home
        .as_deref()
        .and_then(|home| folder.strip_prefix(home).ok())
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    };
    strings::menu_recent_item(&name, &folder)
}

/// Heading 1 to 6, then Remove Heading.
fn heading_items() -> Vec<MenuItem> {
    (1..=MAX_HEADING_LEVEL)
        .map(|level| MenuItem::action(strings::menu_heading_level(level), SetHeading { level }))
        .chain([
            MenuItem::separator(),
            MenuItem::action(strings::MENU_REMOVE_HEADING, RemoveHeading),
        ])
        .collect()
}
