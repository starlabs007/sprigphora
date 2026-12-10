//! The find bar: find and replace in the current file (E-8, TDD §7.1, C-9).
//!
//! [`FindBar`] shows above the pane that it searches ([`FindTarget`]). It
//! has a find field, a replace field (⌥⌘F shows it), the options Case,
//! Whole word and Regex, `n/total`, previous and next buttons, and a close
//! button.
//!
//! In the editor it drives the [`EditorState`] through its public API only
//! (spike S-04):
//!
//! - [`Matcher`] finds all matches in the editor text.
//! - Two range decoration collections highlight all matches and the current
//!   match. They follow edits by themselves; the bar scans again after each
//!   edit.
//! - Next and previous select a match (`set_selected_range`), and the editor
//!   scrolls to it.
//! - Replace one and replace all are each one `replace`, so one undo step.
//!
//! In Read mode (V1.0-06) it searches the text that the preview shows
//! ([`PreviewText`]): the preview draws the marks, and next and previous
//! scroll it to the current match. The preview cannot be edited, so
//! replace is disabled there (#81 OQ-1).
//!
//! In a split mode the bar searches the editor, and the preview marks the
//! editor matches whose text it shows ([`FindBar::set_mirror`]). It does
//! not scroll for them: scroll sync moves it with the editor.
//!
//! The bar keeps the last query and options per window ([`FindMemory`]).

use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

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
use ropey::Rope;
use sprig_document::find::{
    BadPattern, FindQuery, Matcher, first_at_or_after, last_before, literal_query, next_index,
    previous_index,
};

use crate::{
    actions::CloseFindBar,
    assets::icons,
    layout,
    preview::{PreviewDoc, PreviewEvent, PreviewText, PreviewView, match_at, source_hash},
    strings,
    theme::ThemeStore,
};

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

/// What the find bar searches.
#[derive(Clone)]
pub enum FindTarget {
    /// The editor text (Source mode, and the editor pane of a split mode).
    Editor(Entity<EditorState>),
    /// The text that the preview shows (Read mode, and the preview pane of
    /// a split mode; V1.0-06).
    Preview(Entity<PreviewView>),
}

/// Which match becomes the current one when a scan ends.
#[derive(Clone, Debug, PartialEq, Eq)]
enum AfterScan {
    /// The first match at or after the offset, selected in the editor or
    /// scrolled to in the preview (a new query, or after replace one).
    Select(usize),
    /// The first match at or after the offset. The editor selection does
    /// not change (the user edits the text); the preview does not scroll.
    Keep(usize),
    /// The preview match that shows these source bytes, scrolled to (open
    /// at a search match, #81 OQ-5). No current match if none does.
    Source(Option<Range<usize>>),
}

/// The two highlight collections of the editor.
struct EditorHighlights {
    all: RangeDecorationCollection,
    current: RangeDecorationCollection,
}

/// A copy of the text that a scan reads.
enum ScanText {
    /// The editor text. A rope clone is cheap (C-1). `hash`: also give a
    /// hash of the text, for the preview marks of a split mode.
    Editor { rope: Rope, hash: bool },
    /// The preview text, with the bytes that do not show.
    Preview {
        text: Arc<PreviewText>,
        hidden: Option<Range<usize>>,
    },
}

impl ScanText {
    fn len(&self) -> usize {
        match self {
            Self::Editor { rope, .. } => rope.len(),
            Self::Preview { text, .. } => text.len(),
        }
    }

    /// All matches, and for an editor text with `hash` a hash of the text
    /// ([`PreviewDoc::source_hash`]).
    fn find_all(&self, matcher: Option<&Matcher>) -> (Vec<Range<usize>>, Option<u64>) {
        let Some(matcher) = matcher else {
            return (Vec::new(), None);
        };
        match self {
            Self::Editor { rope, hash } => {
                let text = rope.to_string();
                let matches = matcher.find_all(&text);
                (matches, hash.then(|| source_hash(&text)))
            }
            Self::Preview { text, hidden } => (text.find_all(matcher, hidden.as_ref()), None),
        }
    }

    fn preview_text(&self) -> Option<Arc<PreviewText>> {
        match self {
            Self::Editor { .. } => None,
            Self::Preview { text, .. } => Some(text.clone()),
        }
    }
}

/// The preview of a split mode, while it marks the matches of an editor
/// bar ([`FindBar::set_mirror`]).
struct Mirror {
    preview: Entity<PreviewView>,
    /// The matches of the query in the preview text, for one text, hidden
    /// range and query.
    found: Option<MirrorFound>,
    /// The running background scan of the preview text.
    task: Option<Task<()>>,
    /// The query version of the marks that the preview shows, if any.
    shown: Option<u64>,
    _subscription: Subscription,
}

impl Mirror {
    /// Remove the preview marks.
    fn clear(&mut self, cx: &mut App) {
        self.shown = None;
        self.preview
            .update(cx, |preview, cx| preview.clear_find(cx));
    }

    /// While the marks of `query_version` wait (a parse, or a background
    /// scan), the preview may keep the marks of the same query, but not
    /// those of another query (review of #167).
    fn clear_other_query(&mut self, query_version: u64, cx: &mut App) {
        if self.shown.is_some_and(|shown| shown != query_version) {
            self.clear(cx);
        }
    }
}

struct MirrorFound {
    text: Arc<PreviewText>,
    hidden: Option<Range<usize>>,
    query_version: u64,
    matches: Vec<Range<usize>>,
}

/// The find bar of one document (E-8).
pub struct FindBar {
    target: FindTarget,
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
    /// The preview showed the current match (a step, a new query, open at
    /// match), so the next step goes one further. A scan that only marks
    /// the first match from the place (`AfterScan::Keep`) does not show
    /// it: the next step goes to it (review of #167). The editor uses its
    /// selection instead.
    current_shown: bool,
    /// The highlights in the editor. `None` for the preview: it draws the
    /// marks itself.
    highlights: Option<EditorHighlights>,
    /// The preview text of the last scan: the matches are its bytes.
    scanned: Option<Arc<PreviewText>>,
    /// A hash of the editor text of the last scan.
    scanned_hash: Option<u64>,
    /// +1 for each new query or option.
    query_version: u64,
    /// The preview that marks the editor matches (a split mode).
    mirror: Option<Mirror>,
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
    /// A find bar for `target`, with the query and options of `memory`.
    /// It selects the first match from the selection start (the preview:
    /// from the current match, or the block at the top), or with
    /// `keep_selection` only marks it as the current match (open at a
    /// search match, S-4).
    pub fn new(
        target: FindTarget,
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
        let mut subscriptions = vec![
            cx.subscribe_in(&query_input, window, Self::on_query_event),
            cx.subscribe_in(&replace_input, window, Self::on_replace_event),
            // The highlight colors come from the theme.
            cx.observe_global::<ThemeStore>(|this, cx| this.set_highlights(cx)),
        ];
        let highlights = match &target {
            FindTarget::Editor(editor) => {
                subscriptions.push(
                    cx.subscribe(editor, |this, editor, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let after = this
                                .after_edit
                                .take()
                                .unwrap_or_else(|| AfterScan::Keep(editor.read(cx).cursor()));
                            this.scan(after, cx);
                        }
                    }),
                );
                Some(editor.update(cx, |editor, cx| EditorHighlights {
                    all: editor.create_range_decorations_collection(Vec::new(), cx),
                    current: editor.create_range_decorations_collection(Vec::new(), cx),
                }))
            }
            FindTarget::Preview(preview) => {
                subscriptions.push(cx.subscribe(preview, |this, _, event: &PreviewEvent, cx| {
                    if matches!(event, PreviewEvent::TextChanged) {
                        this.rescan(cx);
                    }
                }));
                None
            }
        };
        let mut bar = Self {
            target,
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
            current_shown: false,
            highlights,
            scanned: None,
            scanned_hash: None,
            query_version: 0,
            mirror: None,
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

    /// Put `query` in the bar and find it in the preview. The current match
    /// is the one that shows the source bytes `source`, and the preview
    /// scrolls to it; with no such match (`None`, or a match in text that
    /// does not show) there is no current match (open at a search match in
    /// Read mode, #81 OQ-5).
    pub fn set_query_at_source(
        &mut self,
        query: FindQuery,
        source: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.query_input.update(cx, |input, cx| {
            input.set_value(query.text.clone(), window, cx)
        });
        self.query = query;
        *self.memory.borrow_mut() = self.query.clone();
        self.compile();
        self.scan(AfterScan::Source(source), cx);
    }

    /// Scan with no new selection. The current match is the first one from
    /// the selection start (the cursor is at the selection end, after the
    /// selected match).
    fn scan_keeping_selection(&mut self, cx: &mut Context<Self>) {
        let start = self.selection(cx).start;
        self.scan(AfterScan::Keep(start), cx);
    }

    /// What the bar searches.
    pub fn target(&self) -> &FindTarget {
        &self.target
    }

    /// Whether the bar searches the preview.
    pub fn searches_preview(&self) -> bool {
        matches!(self.target, FindTarget::Preview(_))
    }

    /// The selection in the target. The preview has none: it is the place
    /// that find goes on from ([`PreviewView::find_position`]), with no
    /// length.
    fn selection(&self, cx: &App) -> Range<usize> {
        match &self.target {
            FindTarget::Editor(editor) => editor.read(cx).selected_range(),
            FindTarget::Preview(preview) => {
                let at = preview.read(cx).find_position();
                at..at
            }
        }
    }

    /// The cursor in the target.
    fn cursor(&self, cx: &App) -> usize {
        match &self.target {
            FindTarget::Editor(editor) => editor.read(cx).cursor(),
            FindTarget::Preview(preview) => preview.read(cx).find_position(),
        }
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
    /// bar searches the editor, the document is not read-only (C-5, F-10)
    /// and there are matches.
    pub fn can_replace(&self) -> bool {
        self.show_replace && !self.read_only && !self.searches_preview() && !self.matches.is_empty()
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
    /// event (a file load), or the preview has a new text.
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        let cursor = self.cursor(cx);
        self.scan(AfterScan::Keep(cursor), cx);
    }

    /// Remove the highlights from the target. Call it when the bar closes.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.scan_task = None;
        match &self.target {
            FindTarget::Editor(_) => {
                if let Some(highlights) = &self.highlights {
                    highlights.all.dispose(cx);
                    highlights.current.dispose(cx);
                }
                if let Some(mirror) = self.mirror.take() {
                    mirror
                        .preview
                        .update(cx, |preview, cx| preview.clear_find(cx));
                }
            }
            FindTarget::Preview(preview) => {
                preview.update(cx, |preview, cx| preview.clear_find(cx));
            }
        }
    }

    /// Select the next match after the selection, with wrap (⌘G, ⏎).
    pub fn find_next(&mut self, cx: &mut Context<Self>) {
        let end = self.selection(cx).end;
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
        let start = self.selection(cx).start;
        let index = match self.current {
            Some(index) if self.current_is_selected(cx) => {
                Some(previous_index(self.matches.len(), index))
            }
            _ => last_before(&self.matches, start),
        };
        self.select(index, cx);
    }

    /// Whether the current match is the selection. In the preview, the
    /// current match is the place that find goes on from.
    fn current_is_selected(&self, cx: &App) -> bool {
        let current = self.current.and_then(|index| self.matches.get(index));
        match &self.target {
            FindTarget::Editor(editor) => {
                current.is_some_and(|range| *range == editor.read(cx).selected_range())
            }
            FindTarget::Preview(_) => current.is_some() && self.current_shown,
        }
    }

    /// Make match `index` the current one: select it in the editor, or
    /// scroll the preview to it.
    fn select(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(index) = index else {
            return;
        };
        self.current = Some(index);
        self.current_shown = true;
        let range = self.matches[index].clone();
        match &self.target {
            FindTarget::Editor(editor) => {
                editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
                self.set_current_highlight(cx);
                self.update_mirror(cx);
            }
            FindTarget::Preview(preview) => {
                preview.update(cx, |preview, cx| {
                    preview.set_find_current(Some(index), true, cx)
                });
            }
        }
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
        let FindTarget::Editor(editor) = self.target.clone() else {
            return;
        };
        // Find on the text as it is now: a background scan can be older.
        let (text, selection) = {
            let editor = editor.read(cx);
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
        editor.update(cx, |editor, cx| editor.replace(new, window, cx));
    }

    /// Replace all matches as one edit, so one undo step.
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_replace() {
            return;
        }
        let Some(matcher) = self.matcher.clone() else {
            return;
        };
        let FindTarget::Editor(editor) = self.target.clone() else {
            return;
        };
        let text = editor.read(cx).text().to_string();
        let matches = matcher.find_all(&text);
        let Some((range, new)) = matcher.replace_all_edit(&text, &matches, &self.replacement(cx))
        else {
            return;
        };
        editor.update(cx, |editor, cx| {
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
        let start = self.selection(cx).start;
        self.scan(AfterScan::Select(start), cx);
    }

    /// Compile the query; a bad regex is the error that the bar shows.
    fn compile(&mut self) {
        self.query_version += 1;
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

    /// A copy of the text of the target.
    fn scan_text(&self, cx: &App) -> ScanText {
        match &self.target {
            FindTarget::Editor(editor) => ScanText::Editor {
                rope: editor.read(cx).text().clone(),
                hash: self.mirror.is_some(),
            },
            FindTarget::Preview(preview) => {
                let preview = preview.read(cx);
                ScanText::Preview {
                    text: preview.find_text(),
                    hidden: preview.find_hidden(),
                }
            }
        }
    }

    /// Find all matches in the text of the target.
    fn scan(&mut self, after: AfterScan, cx: &mut Context<Self>) {
        self.scan_generation += 1;
        self.scan_task = None;
        let text = self.scan_text(cx);
        let preview_text = text.preview_text();
        let matcher = self.matcher.clone();
        if text.len() <= FIND_BACKGROUND_BYTES {
            let (matches, hash) = text.find_all(matcher.as_ref());
            self.apply_scan(matches, preview_text, hash, after, cx);
            return;
        }
        let generation = self.scan_generation;
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let (matches, hash) = cx
                .background_spawn(async move { text.find_all(matcher.as_ref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A result for an old text or query is dropped.
                if this.scan_generation == generation {
                    this.scan_task = None;
                    this.apply_scan(matches, preview_text, hash, after, cx);
                }
            });
        }));
    }

    fn apply_scan(
        &mut self,
        matches: Vec<Range<usize>>,
        scanned: Option<Arc<PreviewText>>,
        scanned_hash: Option<u64>,
        after: AfterScan,
        cx: &mut Context<Self>,
    ) {
        self.matches = matches;
        self.scanned = scanned;
        self.scanned_hash = scanned_hash;
        // The preview gets the new matches before a match is selected.
        self.current = None;
        let was_shown = std::mem::take(&mut self.current_shown);
        self.set_highlights(cx);
        match after {
            AfterScan::Select(offset) => {
                let index = first_at_or_after(&self.matches, offset);
                self.select(index, cx);
            }
            AfterScan::Keep(offset) => {
                self.current = first_at_or_after(&self.matches, offset);
                // The place is the start of the match that was shown (a new
                // text, the same match): it stays shown.
                self.current_shown = was_shown
                    && self
                        .current
                        .is_some_and(|index| self.matches[index].start == offset);
                self.set_current_highlight(cx);
            }
            AfterScan::Source(source) => {
                let index = match (&self.target, source) {
                    (FindTarget::Preview(preview), Some(source)) => {
                        preview.read(cx).match_of_source(&source, &self.matches)
                    }
                    _ => None,
                };
                self.select(index, cx);
            }
        }
        self.update_mirror(cx);
        cx.notify();
    }

    /// In a split mode, the preview (`Some`) marks the editor matches whose
    /// text it shows; `None` removes its marks. Only for a bar of the
    /// editor.
    pub fn set_mirror(&mut self, preview: Option<Entity<PreviewView>>, cx: &mut Context<Self>) {
        if !matches!(self.target, FindTarget::Editor(_)) {
            return;
        }
        let same = match (&self.mirror, &preview) {
            (Some(mirror), Some(preview)) => mirror.preview == *preview,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(mut old) = self.mirror.take() {
            old.clear(cx);
        }
        if let Some(preview) = preview {
            let subscription = cx.subscribe(&preview, |this, _, event: &PreviewEvent, cx| {
                if matches!(event, PreviewEvent::TextChanged) {
                    this.update_mirror(cx);
                }
            });
            self.mirror = Some(Mirror {
                preview,
                found: None,
                task: None,
                shown: None,
                _subscription: subscription,
            });
            if self.scanned_hash.is_none() && self.matcher.is_some() {
                // The last scan had no mirror, so no hash of the editor
                // text: scan again, with the same current match.
                let start = self
                    .current
                    .map_or_else(|| self.cursor(cx), |index| self.matches[index].start);
                self.scan(AfterScan::Keep(start), cx);
            } else {
                self.update_mirror(cx);
            }
        }
    }

    /// Whether the preview marks the editor matches (a split mode).
    pub fn mirrors(&self) -> bool {
        self.mirror.is_some()
    }

    /// Send the editor matches to the mirror preview. It marks the matches
    /// of the query in its own text that show an editor match: so a link
    /// URL, or a match over style markers, has no mark. If the preview
    /// shows another text than the scanned one (a parse waits), its marks
    /// wait for the next parse or scan.
    fn update_mirror(&mut self, cx: &mut Context<Self>) {
        let Some(mirror) = &mut self.mirror else {
            return;
        };
        let preview = mirror.preview.clone();
        let (text, hidden, hash) = {
            let preview = preview.read(cx);
            (
                preview.find_text(),
                preview.find_hidden(),
                preview.document().source_hash,
            )
        };
        let Some(matcher) = self.matcher.clone().filter(|_| !self.matches.is_empty()) else {
            mirror.task = None;
            mirror.clear(cx);
            return;
        };
        let query_version = self.query_version;
        if self.scanned_hash != Some(hash) {
            mirror.clear_other_query(query_version, cx);
            return;
        }
        let found = mirror.found.as_ref().filter(|found| {
            Arc::ptr_eq(&found.text, &text)
                && found.hidden == hidden
                && found.query_version == query_version
        });
        let Some(found) = found else {
            if text.len() <= FIND_BACKGROUND_BYTES {
                let matches = text.find_all(&matcher, hidden.as_ref());
                mirror.found = Some(MirrorFound {
                    text,
                    hidden,
                    query_version,
                    matches,
                });
                self.update_mirror(cx);
                return;
            }
            mirror.clear_other_query(query_version, cx);
            mirror.task = Some(cx.spawn(async move |this, cx| {
                let scan_text = text.clone();
                let scan_hidden = hidden.clone();
                let matches = cx
                    .background_spawn(
                        async move { scan_text.find_all(&matcher, scan_hidden.as_ref()) },
                    )
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(mirror) = &mut this.mirror {
                        mirror.task = None;
                        mirror.found = Some(MirrorFound {
                            text,
                            hidden,
                            query_version,
                            matches,
                        });
                        this.update_mirror(cx);
                    }
                });
            }));
            return;
        };
        let (marks, current) = mirror_marks(
            preview.read(cx).document(),
            &self.matches,
            self.current,
            &found.matches,
        );
        mirror.shown = Some(query_version);
        preview.update(cx, |preview, cx| {
            preview.set_find_marks(text, marks.into(), current, cx)
        });
    }

    fn match_color(cx: &App) -> Hsla {
        cx.theme().warning
    }

    fn set_highlights(&mut self, cx: &mut Context<Self>) {
        if let FindTarget::Preview(preview) = &self.target {
            // The preview marks only the blocks that it draws: no limit.
            let text = self.scanned.clone().unwrap_or_default();
            let matches: Rc<[Range<usize>]> = self.matches.as_slice().into();
            let current = self.current;
            preview.update(cx, |preview, cx| {
                preview.set_find_marks(text, matches, current, cx)
            });
            return;
        }
        let Some(highlights) = &self.highlights else {
            return;
        };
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
        highlights.all.set(all, cx);
        self.set_current_highlight(cx);
    }

    fn set_current_highlight(&mut self, cx: &mut Context<Self>) {
        if let FindTarget::Preview(preview) = &self.target {
            let current = self.current;
            preview.update(cx, |preview, cx| {
                preview.set_find_current(current, false, cx)
            });
            return;
        }
        let Some(highlights) = &self.highlights else {
            return;
        };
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
        highlights.current.set(current, cx);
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
        // Why replace cannot run, if it never can here.
        let reason = if self.searches_preview() {
            Some(strings::REPLACE_IN_PREVIEW)
        } else if self.read_only {
            Some(strings::REPLACE_READ_ONLY)
        } else {
            None
        };
        let tooltip = |text: &'static str| reason.unwrap_or(text);
        h_flex()
            .gap(px(layout::BAR_GAP))
            // Lines up with the find field, after the toggle button.
            .pl(px(layout::FIND_REPLACE_INDENT))
            .child(
                div()
                    .debug_selector(|| "replace-field".into())
                    .w(px(layout::FIND_FIELD_WIDTH))
                    .min_w_0()
                    .child(
                        Input::new(&self.replace_input)
                            .small()
                            .disabled(reason.is_some()),
                    ),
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

/// The marks of an editor bar in the preview `doc`: the matches in `found`
/// (the query in the preview text) that show one of the editor matches
/// `editor`, and the index among them of the one that shows the editor
/// match `current`. Over [`MAX_HIGHLIGHTED_MATCHES`] editor matches only
/// the current one is marked, as in the editor.
fn mirror_marks(
    doc: &PreviewDoc,
    editor: &[Range<usize>],
    current: Option<usize>,
    found: &[Range<usize>],
) -> (Vec<Range<usize>>, Option<usize>) {
    let current = current.and_then(|index| editor.get(index));
    let marked: &[Range<usize>] = if editor.len() <= MAX_HIGHLIGHTED_MATCHES {
        editor
    } else {
        current.map_or(&[], std::slice::from_ref)
    };
    // One pass over the pieces of each item for all matches: a match by
    // match mapping walks the whole item for each (review of #167).
    let shown = doc.texts_of_sources(marked);
    let mut indices: Vec<usize> = shown
        .iter()
        .flatten()
        .flat_map(|shown| {
            let first = found.partition_point(|found| found.end <= shown.start);
            (first..found.len())
                .take_while(move |&ix| found[ix].start < shown.end.max(shown.start + 1))
        })
        .collect();
    indices.sort_unstable();
    indices.dedup();
    let marks: Vec<Range<usize>> = indices.into_iter().map(|ix| found[ix].clone()).collect();
    let current = current
        .and_then(|source| {
            let ix = marked.partition_point(|marked| marked.start < source.start);
            shown.get(ix)?.clone()
        })
        .and_then(|shown| match_at(&marks, &shown));
    (marks, current)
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
