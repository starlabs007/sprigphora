//! The branch picker (G-16, #150, TDD §9.4): list, create, switch and
//! delete the branches of one repository, in the style of Quick Open.
//!
//! [`BranchPicker`] reads the branch list on the background executor when
//! it opens and after a delete. The filter runs on the UI thread at each
//! key: [`branch_rows`] gives the rows (local branches, then remote ones,
//! then the Create row). The picker only asks: the workspace view runs
//! the writes in the write queue of the repository and shows the alerts
//! ([`BranchPickerEvent`]).

use std::ops::Range;

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use sprig_git::{Branch, BranchKind, RepoId};

use crate::{
    actions::{CloseBranchPicker, SelectNext, SelectPrevious},
    assets::icons,
    git_store::Git,
    layout, strings,
};

/// The key context of the picker: Esc closes it.
pub const KEY_CONTEXT: &str = "BranchPicker";

/// The key context of the field of the picker, for ↑ and ↓ (as Quick
/// Open: the text input binds them in its own context).
pub const FIELD_KEY_CONTEXT: &str = "BranchPicker > Input";

/// The hover group of a row: its delete button shows on hover.
const BRANCH_ROW_GROUP: &str = "branch-row";

/// What the picker asks the workspace view to do. Switch and Create close
/// the picker; Delete keeps it open (#150 owner choice), and the view
/// loads the list again when the delete ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchPickerEvent {
    /// Switch to the branch. A remote one makes a local branch that tracks
    /// it (#150 OQ-3).
    Switch {
        /// The branch name (`origin/x` for a remote one).
        name: String,
        /// Local or remote.
        kind: BranchKind,
    },
    /// Make the local branch at `HEAD` and switch to it.
    Create(String),
    /// Delete the local branch, after a confirm.
    Delete(String),
    /// Close the picker (Esc, a click outside it, the current branch).
    Close,
}

/// What a row of the picker is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchRowKind {
    /// `HEAD` is a commit, not a branch: the current row, named by its
    /// short commit id.
    Detached,
    /// A branch.
    Branch {
        /// Local or remote.
        kind: BranchKind,
        /// `HEAD` is this branch.
        current: bool,
    },
    /// Make a branch with the filter text as its name.
    Create,
}

/// One row of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchRow {
    /// What the row is.
    pub kind: BranchRowKind,
    /// The branch name, the short commit id of a detached `HEAD`, or the
    /// name of the branch to create.
    pub name: String,
    /// The part of `name` that the filter matched (bold).
    pub highlight: Option<Range<usize>>,
}

impl BranchRow {
    /// Only a local branch that is not current can be deleted.
    pub fn can_delete(&self) -> bool {
        self.kind
            == BranchRowKind::Branch {
                kind: BranchKind::Local,
                current: false,
            }
    }
}

/// The rows of the picker for `query` (#150): a detached `HEAD` (its short
/// commit id), then local branches (the current one first, then the
/// newest commit first), then remote branches that no local branch tracks
/// and that have no local branch of the same name (newest first), then
/// the Create row when the trimmed query is not empty and is the name of
/// no branch. The filter keeps names that contain the query, with no
/// difference between upper and lower case.
pub fn branch_rows(branches: &[Branch], detached: Option<&str>, query: &str) -> Vec<BranchRow> {
    let query = query.trim();
    // ASCII lower case only, so the byte offsets of the match are the same
    // in the name. Branch names with other letters match only as typed.
    let needle = query.to_ascii_lowercase();
    let matched = |name: &str| -> Option<Option<Range<usize>>> {
        if needle.is_empty() {
            return Some(None);
        }
        let start = name.to_ascii_lowercase().find(&needle)?;
        Some(Some(start..start + needle.len()))
    };
    let row = |kind: BranchRowKind, name: &str| {
        matched(name).map(|highlight| BranchRow {
            kind,
            name: name.to_owned(),
            highlight,
        })
    };

    let mut locals: Vec<&Branch> = branches
        .iter()
        .filter(|branch| branch.kind == BranchKind::Local)
        .collect();
    // Stable: equal dates keep git's order.
    locals.sort_by(|a, b| b.current.cmp(&a.current).then(b.date.cmp(&a.date)));
    let mut remotes: Vec<&Branch> = branches
        .iter()
        .filter(|branch| {
            branch.kind == BranchKind::Remote
                && !locals.iter().any(|local| {
                    local.upstream.as_deref() == Some(branch.name.as_str())
                        || Some(local.name.as_str()) == tracking_name(&branch.name)
                })
        })
        .collect();
    remotes.sort_by_key(|branch| std::cmp::Reverse(branch.date));

    let mut rows: Vec<BranchRow> = Vec::new();
    rows.extend(detached.and_then(|oid| row(BranchRowKind::Detached, oid)));
    rows.extend(locals.iter().filter_map(|branch| {
        row(
            BranchRowKind::Branch {
                kind: BranchKind::Local,
                current: branch.current,
            },
            &branch.name,
        )
    }));
    rows.extend(remotes.iter().filter_map(|branch| {
        row(
            BranchRowKind::Branch {
                kind: BranchKind::Remote,
                current: false,
            },
            &branch.name,
        )
    }));
    if !query.is_empty() && !branches.iter().any(|branch| branch.name == query) {
        rows.push(BranchRow {
            kind: BranchRowKind::Create,
            name: query.to_owned(),
            highlight: None,
        });
    }
    rows
}

/// The local branch that a switch to the remote branch `name` makes: the
/// part after the remote name, as `git switch --track` does. The remote
/// name is taken to end at the first `/` (a remote name with a `/` in it
/// is rare); a wrong guess only shows a remote row that git then refuses
/// to make ("already exists").
fn tracking_name(name: &str) -> Option<&str> {
    name.split_once('/').map(|(_, local)| local)
}

/// The branch picker of one repository.
pub struct BranchPicker {
    repo: RepoId,
    /// The short commit id of a detached `HEAD`.
    detached: Option<String>,
    input: Entity<InputState>,
    query: String,
    /// The branch list. `None` until the first load ends.
    branches: Option<Vec<Branch>>,
    /// The last load failed.
    load_failed: bool,
    load_task: Option<Task<()>>,
    rows: Vec<BranchRow>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BranchPickerEvent> for BranchPicker {}

impl BranchPicker {
    /// A picker for the repository `repo`, whose `HEAD` is detached at the
    /// short commit id `detached` (else on a branch). The field gets the
    /// focus, and the branch list loads.
    pub fn new(
        repo: RepoId,
        detached: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(strings::BRANCH_PICKER_PLACEHOLDER));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![cx.subscribe_in(&input, window, Self::on_input_event)];
        let mut this = Self {
            repo,
            detached,
            input,
            query: String::new(),
            branches: None,
            load_failed: false,
            load_task: None,
            rows: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.update_rows(false, cx);
        this.reload(cx);
        this
    }

    /// The repository of the picker.
    pub fn repo(&self) -> &RepoId {
        &self.repo
    }

    /// The field of the picker.
    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Give the focus to the field again (⌃⇧B while the picker shows).
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The rows, in the order they show.
    pub fn rows(&self) -> &[BranchRow] {
        &self.rows
    }

    /// The index of the selected row.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Whether the branch list loads now.
    pub fn is_loading(&self) -> bool {
        self.load_task.is_some()
    }

    /// Read the branch list again on the background executor (after a
    /// delete). The selected branch stays selected if it is still there.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = Git::get(cx) else {
            self.load_failed = true;
            cx.notify();
            return;
        };
        let repo = self.repo.clone();
        let read = cx.background_spawn(async move { backend.branches(&repo) });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                this.load_task = None;
                match result {
                    Ok(branches) => {
                        // A switch from a detached `HEAD` that ended
                        // after the picker opened: a branch is current
                        // now.
                        if branches.iter().any(|branch| branch.current) {
                            this.detached = None;
                        }
                        this.branches = Some(branches);
                        this.load_failed = false;
                    }
                    Err(err) => {
                        tracing::warn!(repo = %this.repo.root().display(), "git branches: {err}");
                        this.load_failed = true;
                    }
                }
                this.update_rows(true, cx);
            });
        }));
        cx.notify();
    }

    fn on_input_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.query = input.read(cx).value().to_string();
                self.update_rows(false, cx);
            }
            InputEvent::PressEnter { .. } => {
                if let Some(ix) = self.selected {
                    self.choose(ix, cx);
                }
            }
            _ => {}
        }
    }

    /// Make the rows again. With `keep`, the selected row stays selected
    /// if it is still there; else the first row is selected. Until the
    /// first load ends there are no rows, also no Create row: the typed
    /// name can be a branch (#160 review).
    fn update_rows(&mut self, keep: bool, cx: &mut Context<Self>) {
        let rows = match &self.branches {
            Some(branches) => branch_rows(branches, self.detached.as_deref(), &self.query),
            None => Vec::new(),
        };
        let kept = self
            .selected
            .filter(|_| keep)
            .and_then(|ix| self.rows.get(ix))
            .and_then(|old| {
                rows.iter()
                    .position(|row| row.kind == old.kind && row.name == old.name)
            });
        self.selected = kept.or_else(|| (!rows.is_empty()).then_some(0));
        if kept.is_none() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.rows = rows;
        cx.notify();
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    /// Move the selection by `step` rows. It stops at the first and the
    /// last row, as in Quick Open.
    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let ix = self
            .selected
            .map_or(0, |ix| ix.saturating_add_signed(step).min(last));
        self.selected = Some(ix);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn close(&mut self, _: &CloseBranchPicker, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(BranchPickerEvent::Close);
    }

    /// ⏎ or a click on the row `ix`. The current branch (or the detached
    /// `HEAD`) only closes the picker.
    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let event = match row.kind {
            BranchRowKind::Detached | BranchRowKind::Branch { current: true, .. } => {
                BranchPickerEvent::Close
            }
            BranchRowKind::Branch { kind, .. } => BranchPickerEvent::Switch {
                name: row.name.clone(),
                kind,
            },
            BranchRowKind::Create => BranchPickerEvent::Create(row.name.clone()),
        };
        cx.emit(event);
    }

    fn delete(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(ix).filter(|row| row.can_delete()) {
            cx.emit(BranchPickerEvent::Delete(row.name.clone()));
        }
    }

    /// The text in place of the list when it is empty, if any.
    fn status(&self) -> Option<&'static str> {
        if self.load_failed {
            return Some(strings::BRANCH_PICKER_LOAD_FAILED);
        }
        if !self.rows.is_empty() {
            return None;
        }
        Some(if self.branches.is_none() {
            strings::BRANCH_PICKER_LOADING
        } else if self.query.trim().is_empty() {
            strings::BRANCH_PICKER_NO_BRANCHES
        } else {
            strings::BRANCH_PICKER_NO_MATCHES
        })
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let theme = cx.theme();
        let (muted, active, hover) = (theme.muted_foreground, theme.list_active, theme.list_hover);
        let bold = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        range
            .filter_map(|ix| {
                let row = self.rows.get(ix)?;
                let selected = self.selected == Some(ix);
                let (icon, label) = match row.kind {
                    BranchRowKind::Detached => {
                        (icons::BRANCH_LOCAL, Some(strings::BRANCH_DETACHED))
                    }
                    BranchRowKind::Branch {
                        kind: BranchKind::Local,
                        current,
                    } => (
                        icons::BRANCH_LOCAL,
                        current.then_some(strings::BRANCH_CURRENT),
                    ),
                    BranchRowKind::Branch {
                        kind: BranchKind::Remote,
                        ..
                    } => (icons::BRANCH_REMOTE, Some(strings::BRANCH_REMOTE)),
                    BranchRowKind::Create => (icons::BRANCH_CREATE, None),
                };
                let text: SharedString = match row.kind {
                    BranchRowKind::Create => strings::branch_create(&row.name).into(),
                    _ => row.name.clone().into(),
                };
                let highlights: Vec<(Range<usize>, HighlightStyle)> = row
                    .highlight
                    .iter()
                    .map(|range| (range.clone(), bold))
                    .collect();
                let is_current = matches!(
                    row.kind,
                    BranchRowKind::Detached | BranchRowKind::Branch { current: true, .. }
                );
                Some(
                    h_flex()
                        .id(ix)
                        .debug_selector(move || format!("branch-row-{ix}"))
                        .group(BRANCH_ROW_GROUP)
                        .h(px(layout::QUICK_OPEN_ROW_HEIGHT))
                        .px(px(layout::BAR_PADDING_X))
                        .gap(px(layout::BAR_GAP))
                        .map(|this| {
                            if selected {
                                this.bg(active)
                            } else {
                                this.hover(move |style| style.bg(hover))
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(ix, cx)))
                        .child(Icon::new(icon).small().text_color(muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(StyledText::new(text).with_highlights(highlights)),
                        )
                        .when_some(label, |this, label| {
                            this.child(div().flex_none().text_color(muted).child(label))
                        })
                        .when(is_current, |this| {
                            this.child(Icon::new(icons::BRANCH_CURRENT).small().text_color(muted))
                        })
                        .child(div().flex_1())
                        .when(row.can_delete(), |this| {
                            this.child(self.delete_button(ix, selected, cx))
                        })
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// The delete button of a row. It shows on the selected row and on
    /// hover, as the row buttons of the Git panel.
    fn delete_button(&self, ix: usize, selected: bool, cx: &Context<Self>) -> gpui::AnyElement {
        div()
            .flex_none()
            .when(selected, |this| {
                this.debug_selector(|| "branch-delete".into())
            })
            .when(!selected, |this| {
                this.invisible()
                    .group_hover(BRANCH_ROW_GROUP, |style| style.visible())
            })
            .child(
                Button::new(("branch-delete", ix))
                    .ghost()
                    .xsmall()
                    .icon(icons::BRANCH_DELETE)
                    .tooltip(strings::BRANCH_DELETE)
                    // VoiceOver reads the label: the button shows only an
                    // icon.
                    .accessibility_label(strings::BRANCH_DELETE)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The click must not choose the row too.
                        cx.stop_propagation();
                        this.delete(ix, cx);
                    })),
            )
            .into_any_element()
    }
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // The picker has the size and look of Quick Open (#150: "in the
        // style of Quick Open").
        let padding = px(layout::QUICK_OPEN_PADDING);
        let list_height =
            px(layout::QUICK_OPEN_ROW_HEIGHT
                * layout::QUICK_OPEN_MAX_ROWS.min(self.rows.len() as f32));
        v_flex()
            .id("branch-picker")
            .debug_selector(|| "branch-picker".into())
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::close))
            // A click in the picker must not reach the area behind it,
            // which closes the picker.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(layout::QUICK_OPEN_WIDTH))
            .max_w_full()
            .p(padding)
            .gap(padding)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded(px(layout::QUICK_OPEN_CORNER_RADIUS))
            .shadow_lg()
            .child(Input::new(&self.input).small())
            .when_some(self.status(), |this, status| {
                this.child(
                    div()
                        .id("branch-picker-status")
                        .px(px(layout::BAR_PADDING_X))
                        .text_color(theme.muted_foreground)
                        .child(status),
                )
            })
            .when(!self.rows.is_empty(), |this| {
                this.child(
                    uniform_list(
                        "branch-picker-rows",
                        self.rows.len(),
                        cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                    )
                    .track_scroll(&self.scroll)
                    .h(list_height),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str, kind: BranchKind, date: i64) -> Branch {
        Branch {
            name: name.into(),
            kind,
            oid: String::new(),
            upstream: None,
            date,
            current: false,
        }
    }

    fn names(rows: &[BranchRow]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    /// `main` (current, oldest), `topic` (tracks `origin/topic`), `old`,
    /// `new`; remote `origin/main` (same name as a local branch),
    /// `origin/topic` (tracked), `origin/feature`, `origin/fix`.
    fn sample() -> Vec<Branch> {
        let mut main = branch("main", BranchKind::Local, 1);
        main.current = true;
        let mut topic = branch("topic", BranchKind::Local, 3);
        topic.upstream = Some("origin/topic".into());
        vec![
            branch("new", BranchKind::Local, 5),
            topic,
            branch("old", BranchKind::Local, 2),
            main,
            branch("origin/fix", BranchKind::Remote, 4),
            branch("origin/main", BranchKind::Remote, 9),
            branch("origin/topic", BranchKind::Remote, 8),
            branch("origin/feature", BranchKind::Remote, 7),
        ]
    }

    #[test]
    fn current_first_then_locals_by_date_then_untracked_remotes() {
        let rows = branch_rows(&sample(), None, "");
        assert_eq!(
            names(&rows),
            [
                "main",
                "new",
                "topic",
                "old",
                "origin/feature",
                "origin/fix"
            ]
        );
        assert_eq!(
            rows[0].kind,
            BranchRowKind::Branch {
                kind: BranchKind::Local,
                current: true
            }
        );
        assert!(!rows[0].can_delete(), "the current branch");
        assert!(rows[1].can_delete());
        assert!(!rows[4].can_delete(), "a remote branch");
    }

    #[test]
    fn a_detached_head_is_the_first_row() {
        let mut branches = sample();
        for branch in &mut branches {
            branch.current = false;
        }
        let rows = branch_rows(&branches, Some("abc1234"), "");
        assert_eq!(rows[0].kind, BranchRowKind::Detached);
        assert_eq!(rows[0].name, "abc1234");
        assert!(!rows[0].can_delete());
    }

    #[test]
    fn the_filter_matches_part_of_the_name_in_any_case() {
        let rows = branch_rows(&sample(), None, " O");
        // Only `topic`, `old` and the remotes have an `o`.
        assert_eq!(
            names(&rows),
            ["topic", "old", "origin/feature", "origin/fix", "O"]
        );
        assert_eq!(rows[0].highlight, Some(1..2));
        assert_eq!(rows[1].highlight, Some(0..1));
        assert_eq!(rows.last().unwrap().kind, BranchRowKind::Create);
    }

    #[test]
    fn the_create_row_is_last_and_only_for_a_new_name() {
        let rows = branch_rows(&sample(), None, "fe");
        assert_eq!(names(&rows), ["origin/feature", "fe"]);
        assert_eq!(rows[1].kind, BranchRowKind::Create);
        // The name of a branch, also a hidden remote one: no Create row.
        assert_eq!(names(&branch_rows(&sample(), None, "old")), ["old"]);
        assert_eq!(
            names(&branch_rows(&sample(), None, "origin/main")),
            Vec::<&str>::new()
        );
        // Nothing matches: only the Create row.
        let rows = branch_rows(&sample(), None, "release/2");
        assert_eq!(names(&rows), ["release/2"]);
        assert_eq!(rows[0].kind, BranchRowKind::Create);
    }

    #[test]
    fn a_remote_with_a_slash_in_its_branch_name_has_its_local_name() {
        assert_eq!(tracking_name("origin/feature/x"), Some("feature/x"));
        assert_eq!(tracking_name("main"), None);
    }
}
