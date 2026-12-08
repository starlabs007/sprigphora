//! The find bar: find and replace in the current file (E-8, TDD §7.1, C-9).
//!
//! [`FindBar`] shows above the editor pane. It has a find field, a replace
//! field (⌥⌘F shows it), the options Case, Whole word and Regex, `n/total`,
//! previous and next buttons, and a close button. It drives the
//! [`EditorState`] through its public API only (spike S-04):
//!
//! - [`Matcher`] finds all matches in the editor text.
//! - Two range decoration collections highlight all matches and the current
//!   match. They follow edits by themselves; the bar scans again after each
//!   edit.
//! - Next and previous select a match (`set_selected_range`), and the editor
//!   scrolls to it.
//! - Replace one and replace all are each one `replace`, so one undo step.
//!
//! The bar keeps the last query and options per window ([`FindMemory`]).

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_base::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{EditorState, Input, InputEvent, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::assets::IconName;
use sprig_document::find::{
    BadPattern, FindQuery, Matcher, first_at_or_after, last_before, literal_query, next_index,
    previous_index,
};

use crate::{actions::CloseFindBar, assets::icons, layout, strings, theme::ThemeStore};

/// The key context of the find bar: Esc closes it.
pub const KEY_CONTEXT: &str = "FindBar";

/// Texts up to this size are scanned on the UI thread, so the count and the
/// highlights change in the same frame as the query. Larger texts are
/// scanned on the background executor: a match-heavy regex takes about
/// 12 ms on 1 MB (spike S-04).
pub const FIND_BACKGROUND_BYTES: usize = 256 * 1024;

/// Above this number of matches only the current match is highlighted. Each
/// edit moves every highlight, and that cost grows with their count (spike
/// S-04: 10,646 highlights add 0.12 ms to a keystroke).
pub const MAX_HIGHLIGHTED_MATCHES: usize = 10_000;

/// Opacity of the fill of all matches, on the theme warning color. A light
/// fill, so that the text stays easy to read.
pub(crate) const MATCH_FILL_OPACITY: f32 = 0.25;

/// Opacity of the fill of the current match: stronger than the others.
const CURRENT_FILL_OPACITY: f32 = 0.55;

/// The last query and options of the find bars of one window (#51 Q3: no
/// history in v1.0).
pub type FindMemory = Rc<RefCell<FindQuery>>;

/// What the find bar asks its document to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindBarEvent {
    /// Close the bar and focus the editor (Esc, close button).
    Close,
}

/// A find bar option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindOption {
    /// Letter case must be the same.
    Case,
    /// Whole words only.
    WholeWord,
    /// The query is a regular expression.
    Regex,
}

/// Which match becomes the current one when a scan ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterScan {
    /// The first match at or after the offset, selected in the editor (a
    /// new query, or after replace one).
    Select(usize),
    /// The first match at or after the offset. The editor selection does
    /// not change (the user edits the text).
    Keep(usize),
}

/// The find bar of one document (E-8).
pub struct FindBar {
    editor: Entity<EditorState>,
    query_input: Entity<InputState>,
    replace_input: Entity<InputState>,
    memory: FindMemory,
    query: FindQuery,
    show_replace: bool,
    read_only: bool,
    matcher: Option<Matcher>,
    error: Option<BadPattern>,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    all_highlights: RangeDecorationCollection,
    current_highlight: RangeDecorationCollection,
    /// The running background scan. A new scan drops it.
    scan_task: Option<Task<()>>,
    /// +1 for each scan, to drop the result of an old one.
    scan_generation: u64,
    /// Set by replace one: the scan after its edit selects the next match.
    after_edit: Option<AfterScan>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FindBarEvent> for FindBar {}

impl FindBar {
    /// A find bar for `editor`, with the query and options of `memory`.
    /// It selects the first match from the selection start, or with
    /// `keep_selection` only marks it as the current match (open at a
    /// search match, S-4).
    pub fn new(
        editor: Entity<EditorState>,
        memory: FindMemory,
        read_only: bool,
        keep_selection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = memory.borrow().clone();
        let query_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(strings::FIND_PLACEHOLDER);
            input.set_value(query.text.clone(), window, cx);
            input
        });
        let replace_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(strings::REPLACE_PLACEHOLDER));
        let (all_highlights, current_highlight) = editor.update(cx, |editor, cx| {
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&query_input, window, Self::on_query_event),
            cx.subscribe_in(&replace_input, window, Self::on_replace_event),
            cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let after = this
                        .after_edit
                        .take()
                        .unwrap_or_else(|| AfterScan::Keep(editor.read(cx).cursor()));
                    this.scan(after, cx);
                }
            }),
            // The highlight colors come from the theme.
            cx.observe_global::<ThemeStore>(|this, cx| this.set_highlights(cx)),
        ];
        let mut bar = Self {
            editor,
            query_input,
            replace_input,
            memory,
            query,
            show_replace: false,
            read_only,
            matcher: None,
            error: None,
            matches: Vec::new(),
            current: None,
            all_highlights,
            current_highlight,
            scan_task: None,
            scan_generation: 0,
            after_edit: None,
            _subscriptions: subscriptions,
        };
        if keep_selection {
            bar.compile();
            bar.scan_keeping_selection(cx);
        } else {
            bar.query_changed(cx);
        }
        bar
    }

    /// Put `query` (text and options) in the bar and find it. The selection
    /// does not change: the first match from the cursor is the current one
    /// (open at a search match, S-4).
    pub fn set_query(&mut self, query: FindQuery, window: &mut Window, cx: &mut Context<Self>) {
        // `set_value` sends no `Change` event.
        self.query_input.update(cx, |input, cx| {
            input.set_value(query.text.clone(), window, cx)
        });
        self.query = query;
        *self.memory.borrow_mut() = self.query.clone();
        self.compile();
        self.scan_keeping_selection(cx);
    }

    /// Scan with no new selection. The current match is the first one from
    /// the selection start (the cursor is at the selection end, after the
    /// selected match).
    fn scan_keeping_selection(&mut self, cx: &mut Context<Self>) {
        let start = self.editor.read(cx).selected_range().start;
        self.scan(AfterScan::Keep(start), cx);
    }

    /// The find field.
    pub fn query_input(&self) -> &Entity<InputState> {
        &self.query_input
    }

    /// The replace field.
    pub fn replace_input(&self) -> &Entity<InputState> {
        &self.replace_input
    }

    /// The query and options.
    pub fn query(&self) -> &FindQuery {
        &self.query
    }

    /// All matches, as byte ranges of the editor text, at the last scan.
    pub fn matches(&self) -> &[Range<usize>] {
        &self.matches
    }

    /// The index of the current match in [`Self::matches`].
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// The text of the count: `n/total`, "No results", or the bad regex
    /// note. `None` for an empty query.
    pub fn status(&self) -> Option<String> {
        if self.error.is_some() {
            return Some(strings::FIND_BAD_REGEX.to_string());
        }
        self.matcher.as_ref()?;
        Some(if self.matches.is_empty() {
            strings::FIND_NO_RESULTS.to_string()
        } else {
            strings::find_count(self.current, self.matches.len())
        })
    }

    /// The replace field shows.
    pub fn replace_shown(&self) -> bool {
        self.show_replace
    }

    /// Replace one and replace all can run: the replace field shows, the
    /// document is not read-only (C-5, F-10) and there are matches.
    pub fn can_replace(&self) -> bool {
        self.show_replace && !self.read_only && !self.matches.is_empty()
    }

    /// Show or hide the replace field.
    pub fn set_replace_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.show_replace = shown;
        cx.notify();
    }

    /// The document is read-only: replace is disabled. `EditorState::replace`
    /// does not check read-only, so the bar must (spike S-04).
    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            cx.notify();
        }
    }

    /// Focus the find field and select its text.
    pub fn focus_query(&self, window: &mut Window, cx: &mut App) {
        self.query_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Focus the replace field and select its text.
    pub fn focus_replace(&self, window: &mut Window, cx: &mut App) {
        self.replace_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Put `text` in the find field and find it.
    pub fn set_query_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // `set_value` sends no `Change` event.
        self.query_input.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
        self.query.text = text.to_string();
        self.query_changed(cx);
    }

    /// Put `text` in the find field and find it as it is: in regex mode
    /// it is escaped (the selected text, when the bar opens).
    pub fn set_literal_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = literal_query(text, self.query.regex);
        self.set_query_text(&text, window, cx);
    }

    /// Turn an option on or off.
    pub fn set_option(&mut self, option: FindOption, on: bool, cx: &mut Context<Self>) {
        let flag = match option {
            FindOption::Case => &mut self.query.case_sensitive,
            FindOption::WholeWord => &mut self.query.whole_word,
            FindOption::Regex => &mut self.query.regex,
        };
        if *flag != on {
            *flag = on;
            self.query_changed(cx);
        }
    }

    fn option(&self, option: FindOption) -> bool {
        match option {
            FindOption::Case => self.query.case_sensitive,
            FindOption::WholeWord => self.query.whole_word,
            FindOption::Regex => self.query.regex,
        }
    }

    /// Scan the text again: the editor got a new text with no `Change`
    /// event (a file load).
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        let cursor = self.editor.read(cx).cursor();
        self.scan(AfterScan::Keep(cursor), cx);
    }

    /// Remove the highlights from the editor. Call it when the bar closes.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.scan_task = None;
        self.all_highlights.dispose(cx);
        self.current_highlight.dispose(cx);
    }

    /// Select the next match after the selection, with wrap (⌘G, ⏎).
    pub fn find_next(&mut self, cx: &mut Context<Self>) {
        let end = self.editor.read(cx).selected_range().end;
        let index = match self.current {
            // The current match is selected: go one further.
            Some(index) if self.current_is_selected(cx) => {
                Some(next_index(self.matches.len(), index))
            }
            _ => first_at_or_after(&self.matches, end),
        };
        self.select(index, cx);
    }

    /// Select the previous match before the selection, with wrap (⌘⇧G, ⇧⏎).
    pub fn find_previous(&mut self, cx: &mut Context<Self>) {
        let start = self.editor.read(cx).selected_range().start;
        let index = match self.current {
            Some(index) if self.current_is_selected(cx) => {
                Some(previous_index(self.matches.len(), index))
            }
            _ => last_before(&self.matches, start),
        };
        self.select(index, cx);
    }

    fn current_is_selected(&self, cx: &App) -> bool {
        self.current
            .and_then(|index| self.matches.get(index))
            .is_some_and(|range| *range == self.editor.read(cx).selected_range())
    }

    /// Make match `index` the current one and select it in the editor.
    fn select(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(index) = index else {
            return;
        };
        self.current = Some(index);
        let range = self.matches[index].clone();
        self.editor
            .update(cx, |editor, cx| editor.set_selected_range(range, cx));
        self.set_current_highlight(cx);
        cx.notify();
    }

    /// Replace the current match, then select the next one. If the selection
    /// is not a match, select the next match first and replace nothing.
    pub fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_replace() {
            return;
        }
        let Some(matcher) = self.matcher.clone() else {
            return;
        };
        // Find on the text as it is now: a background scan can be older.
        let (text, selection) = {
            let editor = self.editor.read(cx);
            (editor.text().to_string(), editor.selected_range())
        };
        let matches = matcher.find_all(&text);
        let Some(range) = matches.iter().find(|range| **range == selection) else {
            self.matches = matches;
            self.find_next(cx);
            return;
        };
        let new = matcher.replacement_for(&text, range, &self.replacement(cx));
        // Same text: the editor may send no `Change`, and a stale value
        // would hijack the next edit's scan.
        if text[range.clone()] == new {
            self.after_edit = None;
            self.find_next(cx);
            return;
        }
        self.after_edit = Some(AfterScan::Select(range.start + new.len()));
        self.editor
            .update(cx, |editor, cx| editor.replace(new, window, cx));
    }

    /// Replace all matches as one edit, so one undo step.
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_replace() {
            return;
        }
        let Some(matcher) = self.matcher.clone() else {
            return;
        };
        let text = self.editor.read(cx).text().to_string();
        let matches = matcher.find_all(&text);
        let Some((range, new)) = matcher.replace_all_edit(&text, &matches, &self.replacement(cx))
        else {
            return;
        };
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.replace(new, window, cx);
        });
    }

    fn replacement(&self, cx: &App) -> String {
        self.replace_input.read(cx).value().to_string()
    }

    fn on_query_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.query.text = input.read(cx).value().to_string();
                self.query_changed(cx);
            }
            InputEvent::PressEnter { shift: false, .. } => self.find_next(cx),
            InputEvent::PressEnter { shift: true, .. } => self.find_previous(cx),
            _ => {}
        }
    }

    fn on_replace_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) {
            self.replace_one(window, cx);
        }
    }

    /// The query or an option changed: compile it, keep it for the window,
    /// and find from the start of the selection (the current match stays
    /// while the query grows).
    fn query_changed(&mut self, cx: &mut Context<Self>) {
        *self.memory.borrow_mut() = self.query.clone();
        self.compile();
        let start = self.editor.read(cx).selected_range().start;
        self.scan(AfterScan::Select(start), cx);
    }

    /// Compile the query; a bad regex is the error that the bar shows.
    fn compile(&mut self) {
        match Matcher::new(&self.query) {
            Ok(matcher) => {
                self.matcher = matcher;
                self.error = None;
            }
            Err(error) => {
                self.matcher = None;
                self.error = Some(error);
            }
        }
    }

    /// Find all matches in the editor text.
    fn scan(&mut self, after: AfterScan, cx: &mut Context<Self>) {
        self.scan_generation += 1;
        self.scan_task = None;
        let Some(matcher) = self.matcher.clone() else {
            self.apply_scan(Vec::new(), after, cx);
            return;
        };
        // A rope clone is cheap (C-1).
        let text = self.editor.read(cx).text().clone();
        if text.len() <= FIND_BACKGROUND_BYTES {
            let matches = matcher.find_all(&text.to_string());
            self.apply_scan(matches, after, cx);
            return;
        }
        let generation = self.scan_generation;
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let matches = cx
                .background_spawn(async move { matcher.find_all(&text.to_string()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A result for an old text or query is dropped.
                if this.scan_generation == generation {
                    this.scan_task = None;
                    this.apply_scan(matches, after, cx);
                }
            });
        }));
    }

    fn apply_scan(&mut self, matches: Vec<Range<usize>>, after: AfterScan, cx: &mut Context<Self>) {
        self.matches = matches;
        match after {
            AfterScan::Select(offset) => {
                let index = first_at_or_after(&self.matches, offset);
                self.current = None;
                self.select(index, cx);
            }
            AfterScan::Keep(offset) => {
                self.current = first_at_or_after(&self.matches, offset);
            }
        }
        self.set_highlights(cx);
        cx.notify();
    }

    fn match_color(cx: &App) -> Hsla {
        cx.theme().warning
    }

    fn set_highlights(&mut self, cx: &mut Context<Self>) {
        let all = if self.matches.len() <= MAX_HIGHLIGHTED_MATCHES {
            let color = Self::match_color(cx).opacity(MATCH_FILL_OPACITY);
            self.matches
                .iter()
                .map(|range| {
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color)
                })
                .collect()
        } else {
            Vec::new()
        };
        self.all_highlights.set(all, cx);
        self.set_current_highlight(cx);
    }

    fn set_current_highlight(&mut self, cx: &mut Context<Self>) {
        let current = self
            .current
            .and_then(|index| self.matches.get(index))
            .map(|range| {
                let color = Self::match_color(cx);
                vec![
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color.opacity(CURRENT_FILL_OPACITY)),
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Frame)
                        .with_color(color),
                ]
            })
            .unwrap_or_default();
        self.current_highlight.set(current, cx);
    }

    fn close(&mut self, _: &CloseFindBar, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FindBarEvent::Close);
    }

    fn render_option(
        &self,
        id: &'static str,
        option: FindOption,
        icon: IconName,
        tooltip: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let on = self.option(option);
        div().debug_selector(move || id.into()).child(
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .selected(on)
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, _, cx| this.set_option(option, !on, cx))),
        )
    }

    fn render_button(
        id: &'static str,
        icon: IconName,
        tooltip: &'static str,
        disabled: bool,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .tooltip(tooltip)
            .disabled(disabled)
    }

    fn render_status(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let error = self
            .error
            .as_ref()
            .map(|error| SharedString::from(error.0.clone()));
        div()
            .id("find-status")
            .debug_selector(|| "find-status".into())
            .min_w(px(layout::FIND_STATUS_MIN_WIDTH))
            .flex_shrink_0()
            .text_sm()
            .text_color(if error.is_some() {
                theme.danger
            } else {
                theme.muted_foreground
            })
            .children(self.status())
            .when_some(error, |this, error| {
                this.tooltip(move |window, cx| Tooltip::new(error.clone()).build(window, cx))
            })
    }

    fn render_find_row(&self, cx: &Context<Self>) -> impl IntoElement {
        let no_matches = self.matches.is_empty();
        let toggle_icon = if self.show_replace {
            icons::FIND_REPLACE_SHOWN
        } else {
            icons::FIND_REPLACE_HIDDEN
        };
        h_flex()
            .gap(px(layout::BAR_GAP))
            .child(
                div()
                    .w(px(layout::FIND_TOGGLE_WIDTH))
                    .flex_shrink_0()
                    .child(
                        Self::render_button(
                            "find-toggle-replace",
                            toggle_icon,
                            strings::FIND_TOGGLE_REPLACE,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_replace_shown(!this.show_replace, cx)
                        })),
                    ),
            )
            .child(
                div()
                    .w(px(layout::FIND_FIELD_WIDTH))
                    .min_w_0()
                    .child(Input::new(&self.query_input).small()),
            )
            .child(self.render_option(
                "find-case",
                FindOption::Case,
                icons::FIND_CASE,
                strings::FIND_MATCH_CASE,
                cx,
            ))
            .child(self.render_option(
                "find-whole-word",
                FindOption::WholeWord,
                icons::FIND_WHOLE_WORD,
                strings::FIND_WHOLE_WORD,
                cx,
            ))
            .child(self.render_option(
                "find-regex",
                FindOption::Regex,
                icons::FIND_REGEX,
                strings::FIND_REGEX,
                cx,
            ))
            .child(self.render_status(cx))
            .child(
                Self::render_button(
                    "find-previous",
                    icons::FIND_PREVIOUS,
                    strings::FIND_PREVIOUS,
                    no_matches,
                )
                .on_click(cx.listener(|this, _, _, cx| this.find_previous(cx))),
            )
            .child(
                Self::render_button(
                    "find-next",
                    icons::FIND_NEXT,
                    strings::FIND_NEXT,
                    no_matches,
                )
                .on_click(cx.listener(|this, _, _, cx| this.find_next(cx))),
            )
            .child(div().flex_1())
            .child(
                Self::render_button("find-close", icons::FIND_CLOSE, strings::FIND_CLOSE, false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(FindBarEvent::Close))),
            )
    }

    fn render_replace_row(&self, cx: &Context<Self>) -> impl IntoElement {
        let disabled = !self.can_replace();
        let read_only = self.read_only;
        let tooltip = |text: &'static str| {
            if read_only {
                strings::REPLACE_READ_ONLY
            } else {
                text
            }
        };
        h_flex()
            .gap(px(layout::BAR_GAP))
            // Lines up with the find field, after the toggle button.
            .pl(px(layout::FIND_REPLACE_INDENT))
            .child(
                div()
                    .debug_selector(|| "replace-field".into())
                    .w(px(layout::FIND_FIELD_WIDTH))
                    .min_w_0()
                    .child(Input::new(&self.replace_input).small().disabled(read_only)),
            )
            .child(
                div().debug_selector(|| "replace-one".into()).child(
                    Self::render_button(
                        "replace-one",
                        icons::REPLACE_ONE,
                        tooltip(strings::REPLACE_ONE),
                        disabled,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.replace_one(window, cx))),
                ),
            )
            .child(
                div().debug_selector(|| "replace-all".into()).child(
                    Self::render_button(
                        "replace-all",
                        icons::REPLACE_ALL,
                        tooltip(strings::REPLACE_ALL),
                        disabled,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                ),
            )
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id("find-bar")
            .debug_selector(|| "find-bar".into())
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::close))
            .w_full()
            .flex_shrink_0()
            .gap(px(layout::BAR_GAP))
            .px(px(layout::BAR_PADDING_X))
            .py(px(layout::FIND_BAR_PADDING_Y))
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(self.render_find_row(cx))
            .when(self.show_replace, |this| {
                this.child(self.render_replace_row(cx))
            })
    }
}
