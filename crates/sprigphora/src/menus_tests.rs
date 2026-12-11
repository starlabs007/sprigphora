//! The menu bar (V1.0-05 #164, smoke 10.3 and the menu parts of 6.2, 9.24,
//! 10.12, 10.13 and 10.18): the order of the menus, the items and
//! separators of the Git menu, the checkmarks and the keys that the menu
//! items show. gpui's test platform drops the menus that `set_menus` gives
//! it, so these tests read [`menu_bar`]. Enabled and disabled states are
//! tested with `is_action_available` in the flow tests.

use gpui::{Action, Keystroke, Menu, MenuItem, TestAppContext};
use sprig_ui::{
    MenuChecks,
    actions::{CompareWithHead, ShowGitPanel, SwitchBranch, ToggleDiffLayout},
    strings,
};

use crate::{keymap::bind_default_keys, menus::menu_bar};

/// What a separator is in [`labels`].
const SEPARATOR: &str = "—";

/// The menu bar with `checks` and no recent items.
fn menus(checks: MenuChecks) -> Vec<Menu> {
    menu_bar(checks, Vec::new())
}

/// The menu named `name`.
fn menu<'a>(menus: &'a [Menu], name: &str) -> &'a Menu {
    menus
        .iter()
        .find(|menu| menu.name.as_ref() == name)
        .unwrap_or_else(|| panic!("no menu {name}"))
}

/// The names of the items of `menu`, with [`SEPARATOR`] for a separator.
fn labels(menu: &Menu) -> Vec<String> {
    menu.items
        .iter()
        .map(|item| match item {
            MenuItem::Separator => SEPARATOR.to_owned(),
            MenuItem::Submenu(menu) => menu.name.to_string(),
            MenuItem::SystemMenu(menu) => menu.name.to_string(),
            MenuItem::Action { name, .. } => name.to_string(),
        })
        .collect()
}

/// Whether the item named `name` in `menu` has a checkmark.
fn checked(menu: &Menu, name: &str) -> bool {
    menu.items
        .iter()
        .find_map(|item| match item {
            MenuItem::Action {
                name: n, checked, ..
            } if n.as_ref() == name => Some(*checked),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no item {name} in {}", menu.name))
}

/// The key that the macOS menu shows for `action`, as gpui picks it: the
/// first binding with no context, else the first binding. (gpui also takes
/// a binding whose context matches its default Workspace / Pane / Editor
/// context; the app has none of those.)
fn menu_key(action: &dyn Action, cx: &TestAppContext) -> Option<Keystroke> {
    cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let mut bindings = keymap.bindings_for_action(action).peekable();
        let first = bindings.peek().cloned().cloned();
        let binding = bindings
            .find(|binding| binding.predicate().is_none())
            .cloned()
            .or(first)?;
        let [keystroke] = binding.keystrokes() else {
            panic!("a menu key is one keystroke");
        };
        Some(Keystroke {
            modifiers: *keystroke.modifiers(),
            key: keystroke.key().to_owned(),
            key_char: None,
        })
    })
}

fn keystroke(text: &'static str) -> Keystroke {
    let mut keystroke = Keystroke::parse(text).expect("a keystroke");
    keystroke.key_char = None;
    keystroke
}

#[test]
fn the_git_menu_is_between_view_and_window() {
    let names: Vec<String> = menus(MenuChecks::default())
        .iter()
        .map(|menu| menu.name.to_string())
        .collect();
    assert_eq!(
        names,
        [
            strings::APP_NAME,
            strings::MENU_FILE,
            strings::MENU_EDIT,
            strings::MENU_FORMAT,
            strings::MENU_VIEW,
            strings::MENU_GIT,
            strings::MENU_WINDOW,
            strings::MENU_HELP,
        ]
    );
}

#[test]
fn the_git_menu_has_its_items_and_separators() {
    let menus = menus(MenuChecks::default());
    assert_eq!(
        labels(menu(&menus, strings::MENU_GIT)),
        [
            strings::MENU_SHOW_GIT_PANEL,
            strings::MENU_COMPARE_WITH_HEAD,
            SEPARATOR,
            strings::MENU_STAGE_FILE,
            strings::MENU_UNSTAGE_FILE,
            strings::MENU_DISCARD_CHANGES,
            SEPARATOR,
            strings::MENU_COMMIT,
            strings::MENU_AMEND_LAST_COMMIT,
            SEPARATOR,
            strings::MENU_SWITCH_BRANCH,
            SEPARATOR,
            strings::MENU_FETCH,
            strings::MENU_PULL,
            strings::MENU_PUSH,
            strings::MENU_ABORT_MERGE,
        ]
    );
}

#[test]
fn view_and_file_have_no_git_items() {
    let menus = menus(MenuChecks::default());
    for name in [strings::MENU_VIEW, strings::MENU_FILE] {
        let labels = labels(menu(&menus, name));
        for git_item in [
            strings::MENU_SHOW_GIT_PANEL,
            strings::MENU_COMPARE_WITH_HEAD,
        ] {
            assert!(
                !labels.iter().any(|label| label == git_item),
                "{name} has {git_item}"
            );
        }
    }
    // Toggle Diff Layout stays in View (smoke 9.24).
    assert!(
        labels(menu(&menus, strings::MENU_VIEW))
            .iter()
            .any(|label| label == strings::MENU_TOGGLE_DIFF_LAYOUT)
    );
}

#[test]
fn the_checkmarks_follow_the_state() {
    let off = menus(MenuChecks::default());
    assert!(!checked(
        menu(&off, strings::MENU_VIEW),
        strings::MENU_TOGGLE_SCROLL_SYNC
    ));
    assert!(!checked(
        menu(&off, strings::MENU_VIEW),
        strings::MENU_TOGGLE_FRAME_RATE
    ));
    assert!(!checked(
        menu(&off, strings::MENU_GIT),
        strings::MENU_AMEND_LAST_COMMIT
    ));

    let on = menus(MenuChecks {
        scroll_sync: true,
        show_fps: true,
        amend: true,
    });
    assert!(checked(
        menu(&on, strings::MENU_VIEW),
        strings::MENU_TOGGLE_SCROLL_SYNC
    ));
    assert!(checked(
        menu(&on, strings::MENU_VIEW),
        strings::MENU_TOGGLE_FRAME_RATE
    ));
    assert!(checked(
        menu(&on, strings::MENU_GIT),
        strings::MENU_AMEND_LAST_COMMIT
    ));
}

#[gpui::test]
fn the_menu_items_show_their_keys(cx: &mut TestAppContext) {
    cx.update(bind_default_keys);
    assert_eq!(menu_key(&ToggleDiffLayout, cx), Some(keystroke("cmd-e")));
    assert_eq!(menu_key(&ShowGitPanel, cx), Some(keystroke("ctrl-shift-g")));
    assert_eq!(menu_key(&SwitchBranch, cx), Some(keystroke("ctrl-shift-b")));
    assert_eq!(menu_key(&CompareWithHead, cx), None);
}
