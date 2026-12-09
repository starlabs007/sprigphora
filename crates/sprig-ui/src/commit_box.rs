//! The commit box at the top of the Git panel (G-15, #149, TDD §9.4).
//!
//! [`CommitBox`] has a summary field (one line of text, which wraps and
//! grows as the description does), a description field
//! (many lines), an "Amend last commit" checkbox and a Commit button. It
//! commits to one repository, its target: the repository of the selected
//! Git panel row, else the first repository of the list (#149 review). The
//! Git panel sets the target ([`CommitBox::set_target`]).
//!
//! - The message goes to git as typed ([`CommitDraft::message`]): the
//!   summary, and after a blank line the description. git's
//!   `commit.cleanup` applies.
//! - Each repository has its own draft. The session keeps the drafts
//!   (#149 OQ-4); the amend state is not kept.
//! - Commit is off when nothing is staged, when the summary is empty, and
//!   when the repository has merge conflicts; its tooltip says why
//!   ([`CommitBlock`]). ⏎ in the summary moves to the description, and a
//!   line break that gets into it (⇧⏎, a paste) becomes a space; ⌘⏎ in
//!   either field commits.
//! - Amend puts the message of the last commit in the fields; off gives
//!   the draft back (edits of the amend message are lost). Amend is off
//!   before the first commit. With nothing staged, amend changes only the
//!   message.
//! - While the commit runs, the fields are read-only and the button says
//!   "Committing…". On success the fields clear; on an error an alert shows
//!   git's text and the fields keep the message.

use std::collections::HashMap;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, PromptLevel, Render, SharedString, Styled as _, Subscription, Task, Window,
    div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Enter, InputEvent, Textarea, TextareaState},
    v_flex,
};
use sprig_git::{GitError, RepoId};
use sprig_workspace::CommitDraftSession;

use crate::{
    git_actions::error_detail,
    git_store::{Git, GitStore},
    layout, strings,
};

/// Above this many characters in the summary, a counter shows (#149 OQ-3).
pub const COMMIT_SUMMARY_SOFT_LIMIT: usize = 50;

/// Above this many characters in the summary, the counter has the theme
/// `warning` color (#149 OQ-3). No hard limit.
pub const COMMIT_SUMMARY_WARN_LIMIT: usize = 72;

/// The summary field grows with its text from this many lines (#159
/// review: the summary wraps, as the description does).
pub const COMMIT_SUMMARY_MIN_ROWS: usize = 1;

/// The summary field grows with its text up to this many lines, then
/// scrolls.
pub const COMMIT_SUMMARY_MAX_ROWS: usize = 4;

/// The description field grows with its text from this many lines.
pub const COMMIT_DESCRIPTION_MIN_ROWS: usize = 2;

/// The description field grows with its text up to this many lines, then
/// scrolls.
pub const COMMIT_DESCRIPTION_MAX_ROWS: usize = 8;

/// A commit message as the user typed it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CommitDraft {
    /// The first line.
    pub summary: String,
    /// The lines after the blank line.
    pub description: String,
}

impl CommitDraft {
    /// The message for git: the summary, and with a description a blank
    /// line and the description. Not wrapped or trimmed (#149).
    pub fn message(&self) -> String {
        if self.description.is_empty() {
            self.summary.clone()
        } else {
            format!("{}\n\n{}", self.summary, self.description)
        }
    }

    /// The fields of a message that git gives (amend): the first line,
    /// and the text after the blank line. git ends a message with a line
    /// break: it is not part of the fields.
    pub fn from_message(message: &str) -> Self {
        let message = message.strip_suffix('\n').unwrap_or(message);
        match message.split_once('\n') {
            Some((summary, rest)) => Self {
                summary: summary.to_owned(),
                description: rest.strip_prefix('\n').unwrap_or(rest).to_owned(),
            },
            None => Self {
                summary: message.to_owned(),
                description: String::new(),
            },
        }
    }

    /// Whether both fields are empty.
    pub fn is_empty(&self) -> bool {
        self.summary.is_empty() && self.description.is_empty()
    }
}

/// The repository that the box commits to, as the Git panel shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CommitTarget {
    /// The repository.
    pub repo: RepoId,
    /// The name of the repository (its folder).
    pub name: SharedString,
    /// The branch, or the short commit id of a detached `HEAD`.
    pub branch: Option<SharedString>,
    /// The number of staged files.
    pub staged: usize,
    /// The repository has merge conflicts.
    pub conflicts: bool,
    /// `HEAD` is a commit: amend is possible.
    pub has_head: bool,
}

/// Why the Commit button is off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommitBlock {
    /// A commit runs, the amend message loads, or there is no target.
    Busy,
    /// The repository has merge conflicts.
    Conflicts,
    /// The summary is empty.
    NoSummary,
    /// Nothing is staged (and amend is off).
    NothingStaged,
}

impl CommitBlock {
    /// The tooltip of the off button. `None` while busy: the button says
    /// so.
    pub fn tooltip(self) -> Option<&'static str> {
        match self {
            Self::Busy => None,
            Self::Conflicts => Some(strings::GIT_COMMIT_CONFLICTS),
            Self::NoSummary => Some(strings::GIT_COMMIT_NO_SUMMARY),
            Self::NothingStaged => Some(strings::GIT_COMMIT_NOTHING_STAGED),
        }
    }
}

/// What the box tells the Git panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommitBoxEvent {
    /// A draft changed: the session must be saved.
    DraftChanged,
}

/// Amend is on.
struct Amend {
    /// The draft that comes back when amend goes off.
    draft: CommitDraft,
    /// The fields show the message of the last commit. Until then they are
    /// read-only.
    loaded: bool,
    /// The read of the last message.
    _read: Option<Task<()>>,
}

/// The commit box of a Git panel.
pub struct CommitBox {
    git: Entity<GitStore>,
    summary: Entity<TextareaState>,
    description: Entity<TextareaState>,
    /// The target that the fields belong to.
    target: Option<CommitTarget>,
    /// A new target from the Git panel. The fields change when the box has
    /// a window: at the next draw, or at the next action.
    next_target: Option<Option<CommitTarget>>,
    /// Load the draft of the target into the fields at the next apply,
    /// also with the same target (a restored session).
    reload: bool,
    /// The drafts by repository. A repository with no draft has no entry.
    drafts: HashMap<RepoId, CommitDraft>,
    amend: Option<Amend>,
    /// The repository of the commit that runs.
    committing: Option<RepoId>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CommitBoxEvent> for CommitBox {}

impl CommitBox {
    /// A commit box that writes through `git`, the git state of its window.
    pub fn new(git: Entity<GitStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A text area, so that a long summary wraps. ⏎ does not add a line
        // (`submit_on_enter`): it moves to the description.
        let summary = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(strings::GIT_COMMIT_SUMMARY)
                .submit_on_enter(true)
                .auto_grow(COMMIT_SUMMARY_MIN_ROWS, COMMIT_SUMMARY_MAX_ROWS)
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(strings::GIT_COMMIT_DESCRIPTION)
                .auto_grow(COMMIT_DESCRIPTION_MIN_ROWS, COMMIT_DESCRIPTION_MAX_ROWS)
        });
        let subscriptions = vec![
            cx.subscribe_in(&summary, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.keep_summary_one_line(window, cx);
                    this.fields_changed(cx);
                }
                InputEvent::PressEnter {
                    secondary: true, ..
                } => {
                    this.commit(window, cx);
                }
                // ⇧⏎ added a line break, which is a space now: the focus
                // stays.
                InputEvent::PressEnter { shift: false, .. } => this.focus_description(window, cx),
                _ => {}
            }),
            cx.subscribe_in(
                &description,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => this.fields_changed(cx),
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => {
                        this.commit(window, cx);
                    }
                    _ => {}
                },
            ),
        ];
        Self {
            git,
            summary,
            description,
            target: None,
            next_target: None,
            reload: false,
            drafts: HashMap::new(),
            amend: None,
            committing: None,
            _subscriptions: subscriptions,
        }
    }

    /// The summary field.
    pub fn summary_input(&self) -> &Entity<TextareaState> {
        &self.summary
    }

    /// The description field.
    pub fn description_input(&self) -> &Entity<TextareaState> {
        &self.description
    }

    /// The target, with a new one from the Git panel that the fields do
    /// not show yet.
    pub fn target(&self) -> Option<&CommitTarget> {
        match &self.next_target {
            Some(next) if self.committing.is_none() => next.as_ref(),
            _ => self.target.as_ref(),
        }
    }

    /// Whether the Git panel gave a new target that the fields do not show
    /// yet (for tests).
    pub fn has_pending_target(&self) -> bool {
        self.next_target.is_some()
    }

    /// Whether amend is on.
    pub fn is_amend(&self) -> bool {
        self.amend.is_some()
    }

    /// Whether a commit runs.
    pub fn is_committing(&self) -> bool {
        self.committing.is_some()
    }

    /// Whether Git ▸ Amend Last Commit can act: the target has a commit and
    /// nothing runs.
    pub fn can_toggle_amend(&self) -> bool {
        !self.is_busy() && self.target().is_some_and(|target| target.has_head)
    }

    /// The text of the fields.
    pub fn fields(&self, cx: &App) -> CommitDraft {
        CommitDraft {
            summary: self.summary.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
        }
    }

    /// Why Commit is off now, if it is.
    pub fn commit_block(&self, cx: &App) -> Option<CommitBlock> {
        if self.is_busy() {
            return Some(CommitBlock::Busy);
        }
        let Some(target) = self.target() else {
            return Some(CommitBlock::Busy);
        };
        if target.conflicts {
            return Some(CommitBlock::Conflicts);
        }
        if self.summary.read(cx).value().trim().is_empty() {
            return Some(CommitBlock::NoSummary);
        }
        if self.amend.is_none() && target.staged == 0 {
            return Some(CommitBlock::NothingStaged);
        }
        None
    }

    /// The summary counter: the number of characters, and whether it has
    /// the warning color. `None` up to [`COMMIT_SUMMARY_SOFT_LIMIT`].
    pub fn counter(&self, cx: &App) -> Option<(usize, bool)> {
        let count = self.summary.read(cx).value().chars().count();
        (count > COMMIT_SUMMARY_SOFT_LIMIT).then_some((count, count > COMMIT_SUMMARY_WARN_LIMIT))
    }

    /// The drafts for the session, by repository root.
    pub fn session_drafts(&self) -> Vec<CommitDraftSession> {
        let mut drafts: Vec<CommitDraftSession> = self
            .drafts
            .iter()
            .map(|(repo, draft)| CommitDraftSession {
                repo: repo.root().to_path_buf(),
                summary: draft.summary.clone(),
                description: draft.description.clone(),
            })
            .collect();
        drafts.sort_by(|a, b| a.repo.cmp(&b.repo));
        drafts
    }

    /// Restore the drafts of a session. The fields show the draft of the
    /// target at the next draw.
    pub fn restore_drafts(&mut self, drafts: Vec<CommitDraftSession>, cx: &mut Context<Self>) {
        self.drafts = drafts
            .into_iter()
            .map(|draft| {
                (
                    RepoId::new(draft.repo),
                    CommitDraft {
                        summary: draft.summary,
                        description: draft.description,
                    },
                )
            })
            .filter(|(_, draft)| !draft.is_empty())
            .collect();
        self.reload = true;
        cx.notify();
    }

    /// The Git panel's target: the repository of the selected row, else the
    /// first one. The fields change at the next draw or action.
    pub fn set_target(&mut self, target: Option<CommitTarget>, cx: &mut Context<Self>) {
        // The target that the fields show: no change is pending any more.
        // Compared first, because while a commit runs `target()` gives the
        // shown target and not the pending one (#159 review).
        if self.target == target {
            if self.next_target.take().is_some() {
                cx.notify();
            }
            return;
        }
        if self.next_target.as_ref() == Some(&target) {
            return;
        }
        self.next_target = Some(target);
        cx.notify();
    }

    /// Give the fields to a new target: the old target keeps its draft (it
    /// is saved on each change), the new one shows its own. Amend goes off.
    /// While a commit runs the target stays: the fields hold its message.
    fn apply_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.next_target.take() {
            Some(next) => next,
            None if self.reload => self.target.clone(),
            None => return,
        };
        let same_repo = self.target.as_ref().map(|t| &t.repo) == next.as_ref().map(|t| &t.repo);
        if self.committing.is_some() {
            if same_repo {
                self.target = next;
            } else {
                self.next_target = Some(next);
            }
            return;
        }
        let lost_head = self.amend.is_some() && !next.as_ref().is_some_and(|t| t.has_head);
        if !same_repo || self.reload || lost_head {
            if let Some(amend) = self.amend.take()
                && same_repo
            {
                // The repository has no commit any more: the draft comes
                // back.
                self.set_fields(&amend.draft, window, cx);
            }
            if !same_repo || self.reload {
                let draft = next
                    .as_ref()
                    .and_then(|t| self.drafts.get(&t.repo))
                    .cloned()
                    .unwrap_or_default();
                self.set_fields(&draft, window, cx);
            }
        }
        self.reload = false;
        self.target = next;
        cx.notify();
    }

    fn set_fields(&mut self, draft: &CommitDraft, window: &mut Window, cx: &mut Context<Self>) {
        // `set_value` emits no change: the draft map stays as it is.
        self.summary.update(cx, |input, cx| {
            input.set_value(draft.summary.clone(), window, cx);
        });
        self.description.update(cx, |input, cx| {
            input.set_value(draft.description.clone(), window, cx);
        });
    }

    /// The user typed: the draft of the target follows (not while amend is
    /// on: the amend message is not a draft).
    fn fields_changed(&mut self, cx: &mut Context<Self>) {
        if self.amend.is_none()
            && self.committing.is_none()
            && let Some(target) = &self.target
        {
            let draft = self.fields(cx);
            if draft.is_empty() {
                self.drafts.remove(&target.repo);
            } else {
                self.drafts.insert(target.repo.clone(), draft);
            }
            cx.emit(CommitBoxEvent::DraftChanged);
        }
        cx.notify();
    }

    /// The summary is one line: a line break (⇧⏎, a paste) becomes a
    /// space, and the cursor stays at its place in the text.
    fn keep_summary_one_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, cursor) = {
            let input = self.summary.read(cx);
            (input.value(), input.cursor())
        };
        if let Some((text, cursor)) = one_line(&text, cursor) {
            self.summary.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_selected_range(cursor..cursor, cx);
            });
        }
    }

    fn is_busy(&self) -> bool {
        self.committing.is_some() || self.amend.as_ref().is_some_and(|amend| !amend.loaded)
    }

    /// Focus the summary field.
    pub fn focus_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_target(window, cx);
        self.summary.update(cx, |input, cx| input.focus(window, cx));
    }

    fn focus_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.description
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// Commit (or amend) the target with the message of the fields, if the
    /// box can ([`CommitBox::commit_block`]). Returns whether the commit
    /// started.
    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.apply_target(window, cx);
        if self.commit_block(cx).is_some() {
            return false;
        }
        let Some(repo) = self.target.as_ref().map(|t| t.repo.clone()) else {
            return false;
        };
        let message = self.fields(cx).message();
        let amend = self.amend.is_some();
        let task = self.git.update(cx, |git, cx| {
            let id = repo.clone();
            git.write(&repo, move |git| git.commit(&id, &message, amend), cx)
        });
        let Some(task) = task else {
            return false;
        };
        self.committing = Some(repo.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.commit_done(&repo, amend, result, window, cx);
            });
        })
        .detach();
        true
    }

    fn commit_done(
        &mut self,
        repo: &RepoId,
        amend: bool,
        result: Result<(), GitError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.committing = None;
        match result {
            Ok(()) => {
                self.drafts.remove(repo);
                if self.target.as_ref().is_some_and(|t| t.repo == *repo) {
                    self.amend = None;
                    self.set_fields(&CommitDraft::default(), window, cx);
                }
                cx.emit(CommitBoxEvent::DraftChanged);
            }
            Err(err) => {
                tracing::warn!(amend, "git commit failed: {err:?}");
                // A commit that stopped because its window closed has no
                // one to tell.
                if !matches!(err, GitError::Cancelled) {
                    let title = if amend {
                        strings::GIT_AMEND_FAILED
                    } else {
                        strings::GIT_COMMIT_FAILED
                    };
                    // The answer is not needed: there is only OK.
                    drop(window.prompt(
                        PromptLevel::Warning,
                        title,
                        Some(&error_detail(&err)),
                        &[strings::OK],
                        cx,
                    ));
                }
            }
        }
        // A target that the panel set while the commit ran.
        self.apply_target(window, cx);
        cx.notify();
    }

    /// Git ▸ Amend Last Commit: turn amend on when it is off, else off. The
    /// box takes a pending target first, which can turn amend off, so the
    /// choice follows the target that the user sees (#159 review).
    pub fn toggle_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_target(window, cx);
        let on = self.amend.is_none();
        self.set_amend(on, window, cx);
    }

    /// Turn amend on or off. On: the fields show the message of the last
    /// commit (read on the background executor; the fields are read-only
    /// until then). Off: the draft comes back.
    pub fn set_amend(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_target(window, cx);
        if on == self.amend.is_some() || self.committing.is_some() {
            return;
        }
        if !on {
            if let Some(amend) = self.amend.take() {
                self.set_fields(&amend.draft, window, cx);
            }
            cx.notify();
            return;
        }
        let Some(target) = self.target.as_ref().filter(|t| t.has_head) else {
            return;
        };
        let Some(backend) = Git::get(cx) else {
            return;
        };
        let repo = target.repo.clone();
        let read = cx.background_spawn({
            let repo = repo.clone();
            async move { backend.last_commit_message(&repo) }
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.amend_loaded(&repo, result, window, cx);
            });
        });
        self.amend = Some(Amend {
            draft: self.fields(cx),
            loaded: false,
            _read: Some(task),
        });
        cx.notify();
    }

    fn amend_loaded(
        &mut self,
        repo: &RepoId,
        result: Result<Option<String>, GitError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let still_wanted = self.target.as_ref().is_some_and(|t| t.repo == *repo)
            && self.amend.as_ref().is_some_and(|amend| !amend.loaded);
        if !still_wanted {
            return;
        }
        match result {
            Ok(Some(message)) => {
                self.set_fields(&CommitDraft::from_message(&message), window, cx);
                if let Some(amend) = &mut self.amend {
                    amend.loaded = true;
                }
            }
            // No commit (any more): nothing to amend.
            Ok(None) => self.amend = None,
            Err(err) => {
                tracing::warn!("reading the last commit message failed: {err:?}");
                self.amend = None;
                drop(window.prompt(
                    PromptLevel::Warning,
                    strings::GIT_AMEND_READ_FAILED,
                    Some(&error_detail(&err)),
                    &[strings::OK],
                    cx,
                ));
            }
        }
        cx.notify();
    }

    fn render_counter(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let (count, warn) = self.counter(cx)?;
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "commit-counter".into())
                .flex_none()
                .text_xs()
                .text_color(if warn {
                    theme.warning
                } else {
                    theme.muted_foreground
                })
                .child(count.to_string()),
        )
    }
}

impl Render for CommitBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_target(window, cx);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let Some(target) = self.target.clone() else {
            return div().into_any_element();
        };
        let busy = self.is_busy();
        let block = self.commit_block(cx);
        let title = strings::git_commit_to(&target.name, target.branch.as_deref());
        let label = if self.committing.is_some() {
            strings::GIT_COMMITTING
        } else {
            strings::GIT_COMMIT
        };
        v_flex()
            .id("commit-box")
            .debug_selector(|| "commit-box".into())
            .flex_none()
            .p(px(layout::COMMIT_BOX_PADDING))
            .gap(px(layout::COMMIT_BOX_GAP))
            .border_b_1()
            .border_color(border)
            .child(div().text_xs().text_color(muted).truncate().child(title))
            .child(
                h_flex()
                    .gap(px(layout::COMMIT_BOX_GAP))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "commit-summary".into())
                            // The field passes ⏎ on (`submit_on_enter`). It
                            // ends here, so the key types no line break; the
                            // field's `PressEnter` moves to the description.
                            .on_action(|_: &Enter, _, _| {})
                            .child(
                                Textarea::new(&self.summary)
                                    .small()
                                    .readonly(busy)
                                    .aria_label(strings::GIT_COMMIT_SUMMARY),
                            ),
                    )
                    .children(self.render_counter(cx)),
            )
            .child(
                div().debug_selector(|| "commit-description".into()).child(
                    Textarea::new(&self.description)
                        .small()
                        .readonly(busy)
                        .aria_label(strings::GIT_COMMIT_DESCRIPTION),
                ),
            )
            .child(
                h_flex()
                    .gap(px(layout::COMMIT_BOX_GAP))
                    .child(
                        div().flex_1().child(
                            Checkbox::new("commit-amend")
                                .debug_selector(|| "commit-amend".into())
                                .small()
                                .label(strings::GIT_AMEND)
                                .checked(self.amend.is_some())
                                .disabled(busy || !target.has_head)
                                .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                    this.set_amend(*checked, window, cx);
                                })),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "commit-button".into()).child(
                            Button::new("commit-button")
                                .small()
                                .primary()
                                .label(label)
                                .disabled(block.is_some())
                                .when_some(block.and_then(CommitBlock::tooltip), |button, tip| {
                                    button.tooltip(tip)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.commit(window, cx);
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }
}

/// `text` with each line break (`\r\n`, `\r`, `\n`) as one space, and the
/// byte offset `cursor` moved with the text. `None` when `text` has no line
/// break.
fn one_line(text: &str, cursor: usize) -> Option<(String, usize)> {
    if !text.contains(['\n', '\r']) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut new_cursor = None;
    let mut chars = text.char_indices().peekable();
    while let Some((ix, ch)) = chars.next() {
        if ix >= cursor && new_cursor.is_none() {
            new_cursor = Some(out.len());
        }
        match ch {
            '\r' => {
                if chars.peek().is_some_and(|(_, next)| *next == '\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' => out.push(' '),
            ch => out.push(ch),
        }
    }
    let cursor = new_cursor.unwrap_or(out.len());
    Some((out, cursor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_in_the_summary_become_spaces_and_the_cursor_follows() {
        assert_eq!(one_line("Fix ü", 3), None);
        // A paste of two lines, the cursor at the end.
        assert_eq!(
            one_line("Fix\r\nmore\nend", 13),
            Some(("Fix more end".to_owned(), 12))
        );
        // ⇧⏎ in the middle: the cursor stays after the new space.
        assert_eq!(one_line("ab\ncd", 3), Some(("ab cd".to_owned(), 3)));
        assert_eq!(one_line("ü\r", 0), Some(("ü ".to_owned(), 0)));
    }

    #[test]
    fn the_message_is_the_summary_then_a_blank_line_and_the_description() {
        let draft = |summary: &str, description: &str| CommitDraft {
            summary: summary.into(),
            description: description.into(),
        };
        assert_eq!(draft("Fix", "").message(), "Fix");
        assert_eq!(
            draft("Fix ü", "# kept\n\n  indented ").message(),
            "Fix ü\n\n# kept\n\n  indented "
        );
    }

    #[test]
    fn a_message_of_git_splits_into_the_fields() {
        let fields = CommitDraft::from_message("Fix\n\nBody\n\nMore\n");
        assert_eq!(fields.summary, "Fix");
        assert_eq!(fields.description, "Body\n\nMore");
        assert_eq!(fields.message(), "Fix\n\nBody\n\nMore");
        let one = CommitDraft::from_message("Only\n");
        assert_eq!(
            (one.summary.as_str(), one.description.as_str()),
            ("Only", "")
        );
        // No blank line after the first line: the rest is the description.
        let tight = CommitDraft::from_message("Top\nNext");
        assert_eq!(
            (tight.summary.as_str(), tight.description.as_str()),
            ("Top", "Next")
        );
    }

    #[test]
    fn only_the_busy_block_has_no_tooltip() {
        assert_eq!(CommitBlock::Busy.tooltip(), None);
        assert_eq!(
            CommitBlock::NothingStaged.tooltip(),
            Some(strings::GIT_COMMIT_NOTHING_STAGED)
        );
        assert_eq!(
            CommitBlock::NoSummary.tooltip(),
            Some(strings::GIT_COMMIT_NO_SUMMARY)
        );
        assert_eq!(
            CommitBlock::Conflicts.tooltip(),
            Some(strings::GIT_COMMIT_CONFLICTS)
        );
    }
}
