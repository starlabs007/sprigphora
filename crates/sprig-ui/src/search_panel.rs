//! The Search panel of the left sidebar (S-1 to S-3, M2-02, issue #106,
//! TDD §8.4).
//!
//! [`SearchPanel`] has the query field with the options Case, Whole word
//! and Regex, the include and exclude fields behind a toggle (#106 Q2), a
//! summary line and the result list. It runs [`sprig_search::search`] on
//! the workspace of its window:
//!
//! - The file list is the [`FileIndexModel`] of the window. While the
//!   first walk runs, the search waits for it.
//! - Open tabs with unsaved changes are searched from their text
//!   ([`OpenTexts`], #105 Q1).
//! - A query change starts the search after [`SEARCH_DEBOUNCE`] with no
//!   key; ⏎, an option or a filter toggle starts it at once (#106 Q1).
//!   A new search stops the old one and drops its results.
//! - The results stream in: the engine threads put them in an inbox, and a
//!   task on the UI thread moves them to the list once per
//!   [`SEARCH_RESULTS_INTERVAL`]. The list does not scroll by itself.
//! - The results stay current (S-3, M2-04, issue #108): a watch batch
//!   ([`SearchPanel::files_changed`]) or an edit in a tab
//!   ([`SearchPanel::text_changed`], after [`SEARCH_DEBOUNCE`]) marks
//!   files as changed, and the panel searches only those files again and
//!   puts their groups in place. A hidden panel only collects the changes.
//!
//! The panel only reads files (F-11).

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::assets::IconName;
use sprig_document::find::{FindQuery, Matcher, literal_query};
use sprig_search::{
    FileMatches, LineMatch, MAX_SEARCH_MATCHES, SearchError, SearchEvent, SearchHandle,
    SearchQuery, SearchRequest, SearchSummary, SkipReason, file_name_start,
};
use sprig_workspace::SearchSession;

use crate::{
    actions::{
        CollapseSelected, ExpandSelected, FocusSearchField, FocusSearchResults, OpenSelected,
        SelectNext, SelectPrevious,
    },
    assets::icons,
    find_bar::{FindOption, MATCH_FILL_OPACITY},
    layout,
    quick_open::FileIndexModel,
    strings,
    tooltips::text_tooltip,
};

/// The key context of the panel.
pub const KEY_CONTEXT: &str = "SearchPanel";

/// The key context around the query field.
const QUERY_CONTEXT: &str = "SearchQuery";

/// The key context of the query field, for ↓. The text input binds the
/// arrow keys in its own context, so a binding must name the field to come
/// first.
pub const FIELD_KEY_CONTEXT: &str = "SearchQuery > Input";

/// The key context of the result list: ↑ ↓ ← → ⏎ Esc.
pub const RESULTS_KEY_CONTEXT: &str = "SearchResults";

/// The time with no key in a field before the search starts (#106 Q1).
pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);

/// How often the panel takes the new results from the engine: one frame
/// at 60 Hz. One list update per frame, also for 20,000 matches; and no
/// wake-up of the UI thread from a search thread.
pub const SEARCH_RESULTS_INTERVAL: Duration = Duration::from_millis(16);

/// Characters before the first match that a result row keeps. The sidebar
/// is narrow: a match far into the line would be cut off on the right.
pub const ROW_CHARS_BEFORE_MATCH: usize = 24;

/// The mark before a line text that was cut at its start.
const CUT_MARK: &str = "…";

/// The end of the id of the `div` around a button that has its tooltip
/// (#164): the button keeps its own id.
const WRAPPER_SUFFIX: &str = "-wrapper";

/// The id of the `div` around the button `id` (see [`WRAPPER_SUFFIX`]).
fn wrapper_id(id: &str) -> gpui::ElementId {
    gpui::ElementId::Name(format!("{id}{WRAPPER_SUFFIX}").into())
}

/// The dirty tabs of the window: their text by path relative to the
/// workspace root, `"\n"` line endings (a document snapshot).
pub type OpenTexts = Rc<dyn Fn(&App) -> HashMap<PathBuf, Arc<str>>>;

/// What the panel asks the workspace view to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SearchPanelEvent {
    /// Open the file of a result at its match (⏎ or a click on a line row,
    /// S-4).
    Open {
        /// The full path of the file.
        path: PathBuf,
        /// The line number, from 1.
        line: usize,
        /// The first match of the line, as byte offsets from the line start
        /// in the document text.
        range: Range<usize>,
        /// The query and options that found the result: the find bar gets
        /// them (#107 Q2), and they check that the match is still there.
        query: FindQuery,
    },
    /// The query, an option or a filter changed: the session must be saved.
    SessionChanged,
}

/// A row of the result list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResultRow {
    /// The file at this index in the results.
    File(usize),
    /// A line of a file: the file index, then the line index in it.
    Line(usize, usize),
}

/// Where the search is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SearchStatus {
    /// No query.
    Idle,
    /// The file list is not ready yet: the search starts when it is.
    Waiting,
    /// The search runs.
    Running,
    /// The search is at its end.
    Done(SearchSummary),
    /// The regex or a glob is not valid: no search runs.
    Error {
        /// The message of the error.
        message: String,
        /// The error is in a glob, not in the query.
        glob: bool,
    },
}

/// A search of the files that changed (#108).
struct RunningUpdate {
    /// The changed files and folders, relative to the root.
    paths: Vec<PathBuf>,
    /// The matches found so far.
    found: Vec<FileMatches>,
    /// The files skipped so far, with the reason.
    skipped: Vec<(PathBuf, SkipReason)>,
    /// Dropping it stops the search.
    _handle: SearchHandle,
    _task: Task<()>,
}

/// A row that stays the same row when the results change: the file, and
/// the line number for a line row.
#[derive(Clone, PartialEq, Eq, Debug)]
struct RowKey {
    path: PathBuf,
    line: Option<usize>,
}

/// Whether `path` is one of `paths` or below one of them.
fn is_below_any(path: &Path, paths: &[PathBuf]) -> bool {
    paths.iter().any(|changed| path.starts_with(changed))
}

/// The files of `files` (sorted by path) that are one of `paths` or below
/// one of them, in their order. The files below a path are one run of the
/// sorted list.
fn files_below(files: &[PathBuf], paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<usize> = Vec::new();
    for path in paths {
        let start = files.partition_point(|file| file < path);
        found.extend((start..files.len()).take_while(|&ix| files[ix].starts_with(path)));
    }
    found.sort_unstable();
    found.dedup();
    found.into_iter().map(|ix| files[ix].clone()).collect()
}

/// The results of one file, with the texts of its row.
struct FileResult {
    matches: FileMatches,
    name: SharedString,
    /// The folder, relative to the root. Empty in the root.
    folder: SharedString,
    count: SharedString,
    collapsed: bool,
}

impl FileResult {
    fn new(matches: FileMatches) -> Self {
        let text = matches.path.to_string_lossy().into_owned();
        let name_start = file_name_start(&matches.path);
        Self {
            name: text[name_start..].to_string().into(),
            // The folder without the separator after it.
            folder: text[..name_start.saturating_sub(1)].to_string().into(),
            count: matches.match_count().to_string().into(),
            matches,
            collapsed: false,
        }
    }
}

/// The Search panel of a workspace window.
pub struct SearchPanel {
    root: PathBuf,
    index: Entity<FileIndexModel>,
    open_texts: OpenTexts,
    query_input: Entity<InputState>,
    include_input: Entity<InputState>,
    exclude_input: Entity<InputState>,
    query: SearchQuery,
    /// The query and filters of the results in the list: those of the
    /// search when it started. The fields can have newer ones (the
    /// debounce). An update of changed files uses them too.
    searched: SearchQuery,
    /// Whether the panel shows: a hidden panel does no work (#108).
    visible: bool,
    /// Files and folders (relative to the root) whose results can be out of
    /// date.
    changed: Vec<PathBuf>,
    /// All results can be out of date (for example a root `.gitignore`
    /// changed): the update is a new search.
    changed_all: bool,
    /// Files (relative to the root) typed in, until the debounce ends.
    typed: Vec<PathBuf>,
    /// Ends the debounce of `typed`.
    typed_task: Option<Task<()>>,
    /// The running search of changed files.
    update: Option<RunningUpdate>,
    /// The files that the search skipped, with the reason: an update of
    /// changed files corrects the skipped counts from it.
    skipped: HashMap<PathBuf, SkipReason>,
    filters_shown: bool,
    files: Vec<FileResult>,
    rows: Vec<ResultRow>,
    selected: Option<usize>,
    status: SearchStatus,
    /// The running search. Dropping it stops the search.
    handle: Option<SearchHandle>,
    /// Takes the results of the running search to the list.
    stream_task: Option<Task<()>>,
    /// Starts the search after the debounce.
    debounce_task: Option<Task<()>>,
    /// A restored query that has not run yet: it runs when the panel shows
    /// (#106 Q3).
    stale: bool,
    /// The searches that started (the engine ran), for tests.
    searches_started: u64,
    /// The timing of the running full search, for the "search first
    /// result" and "search done" logs (P-6 spot check).
    timing: Option<SearchTiming>,
    list_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// When a full search started, and whether its first result was logged
/// (P-6 spot check, as the "file shows" log for P-3).
struct SearchTiming {
    start: Instant,
    first_result_logged: bool,
}

impl EventEmitter<SearchPanelEvent> for SearchPanel {}

impl SearchPanel {
    /// Whether a part of the panel has the focus: a field or the result
    /// list. The list check reads the last frame.
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        [&self.query_input, &self.include_input, &self.exclude_input]
            .iter()
            .any(|input| input.focus_handle(cx).is_focused(window))
            || self.list_focus.contains_focused(window, cx)
    }
}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query_input.focus_handle(cx)
    }
}

impl SearchPanel {
    /// A panel for the workspace `root` (canonical) with its file index.
    pub fn new(
        root: PathBuf,
        index: Entity<FileIndexModel>,
        open_texts: OpenTexts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |placeholder: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let query_input = input(strings::SEARCH_PLACEHOLDER, cx);
        let include_input = input(strings::SEARCH_INCLUDE_PLACEHOLDER, cx);
        let exclude_input = input(strings::SEARCH_EXCLUDE_PLACEHOLDER, cx);
        let subscriptions = vec![
            cx.subscribe_in(&query_input, window, Self::on_input_event),
            cx.subscribe_in(&include_input, window, Self::on_input_event),
            cx.subscribe_in(&exclude_input, window, Self::on_input_event),
            // A search that waits for the file list starts when it is ready;
            // changed files are searched when the index has them.
            cx.observe(&index, |this, _, cx| {
                if this.status == SearchStatus::Waiting {
                    this.start_search(cx);
                } else {
                    this.update_changed(cx);
                }
            }),
        ];
        Self {
            root,
            index,
            open_texts,
            query_input,
            include_input,
            exclude_input,
            query: SearchQuery::default(),
            searched: SearchQuery::default(),
            visible: false,
            changed: Vec::new(),
            changed_all: false,
            typed: Vec::new(),
            typed_task: None,
            update: None,
            skipped: HashMap::new(),
            filters_shown: false,
            files: Vec::new(),
            rows: Vec::new(),
            selected: None,
            status: SearchStatus::Idle,
            handle: None,
            stream_task: None,
            debounce_task: None,
            stale: false,
            searches_started: 0,
            timing: None,
            list_focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The query field.
    pub fn query_input(&self) -> &Entity<InputState> {
        &self.query_input
    }

    /// The include field.
    pub fn include_input(&self) -> &Entity<InputState> {
        &self.include_input
    }

    /// The exclude field.
    pub fn exclude_input(&self) -> &Entity<InputState> {
        &self.exclude_input
    }

    /// The query, the options and the filters.
    pub fn query(&self) -> &SearchQuery {
        &self.query
    }

    /// Whether the include and exclude fields show.
    pub fn filters_shown(&self) -> bool {
        self.filters_shown
    }

    /// Where the search is.
    pub fn status(&self) -> &SearchStatus {
        &self.status
    }

    /// Whether a search runs or waits to start (the debounce or the file
    /// list).
    pub fn is_busy(&self) -> bool {
        self.debounce_task.is_some()
            || matches!(self.status, SearchStatus::Running | SearchStatus::Waiting)
            || self.update.is_some()
            || self.typed_task.is_some()
            || (self.visible && self.has_changes() && matches!(self.status, SearchStatus::Done(_)))
    }

    /// Whether files changed since their results were found, and the
    /// results are not updated yet.
    pub fn has_changes(&self) -> bool {
        self.changed_all || !self.changed.is_empty()
    }

    /// How many searches started (the engine ran) since the panel was made.
    pub fn searches_started(&self) -> u64 {
        self.searches_started
    }

    /// The paths (relative to the root) of the files with results, in order.
    pub fn result_files(&self) -> Vec<&Path> {
        self.files
            .iter()
            .map(|f| f.matches.path.as_path())
            .collect()
    }

    /// The matches of each file with results, in order.
    pub fn results(&self) -> Vec<&FileMatches> {
        self.files.iter().map(|f| &f.matches).collect()
    }

    /// The rows of the result list, as they show.
    pub fn rows(&self) -> &[ResultRow] {
        &self.rows
    }

    /// The index of the selected row.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Whether the result list has the focus.
    pub fn results_focused(&self, window: &Window) -> bool {
        self.list_focus.is_focused(window)
    }

    /// The summary line, as it shows.
    pub fn summary(&self) -> Option<String> {
        match &self.status {
            SearchStatus::Idle => None,
            SearchStatus::Waiting | SearchStatus::Running => {
                Some(strings::SEARCH_SEARCHING.to_string())
            }
            SearchStatus::Done(summary) => {
                let mut parts = vec![if summary.matches == 0 {
                    strings::SEARCH_NO_RESULTS.to_string()
                } else {
                    strings::search_results(summary.matches, summary.files_with_matches)
                }];
                if summary.limit_reached {
                    parts.push(strings::search_limit_reached(MAX_SEARCH_MATCHES));
                }
                let skipped = skipped_count(summary);
                if skipped > 0 {
                    parts.push(strings::search_skipped(skipped));
                }
                Some(parts.join(" · "))
            }
            SearchStatus::Error { message, glob } => Some(if *glob {
                format!("{}: {message}", strings::SEARCH_BAD_GLOB)
            } else {
                format!("{}: {message}", strings::FIND_BAD_REGEX)
            }),
        }
    }

    /// The state for the session (#106 Q3).
    pub fn session(&self) -> SearchSession {
        let find = &self.query.find;
        SearchSession {
            query: find.text.clone(),
            case_sensitive: find.case_sensitive,
            whole_word: find.whole_word,
            regex: find.regex,
            include: self.query.include.clone(),
            exclude: self.query.exclude.clone(),
            filters_shown: self.filters_shown,
        }
    }

    /// Restore the state of the session. The search runs when the panel
    /// shows ([`Self::shown`]).
    pub fn restore(&mut self, session: SearchSession, window: &mut Window, cx: &mut Context<Self>) {
        // `set_value` sends no `Change` event.
        for (input, text) in [
            (&self.query_input, &session.query),
            (&self.include_input, &session.include),
            (&self.exclude_input, &session.exclude),
        ] {
            input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        }
        self.query = SearchQuery {
            find: FindQuery {
                text: session.query,
                case_sensitive: session.case_sensitive,
                whole_word: session.whole_word,
                regex: session.regex,
            },
            include: session.include,
            exclude: session.exclude,
        };
        self.filters_shown = session.filters_shown;
        self.stop();
        self.clear_results();
        self.status = SearchStatus::Idle;
        self.stale = !self.query.find.text.is_empty();
        cx.notify();
    }

    /// The panel shows or goes. When it shows, a restored query runs, and
    /// the results of files that changed meanwhile are updated (#108).
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if !visible {
            return;
        }
        if std::mem::take(&mut self.stale) {
            self.start_search(cx);
        } else {
            self.update_changed(cx);
        }
    }

    /// Whether the panel shows.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Files changed on disk (a watch batch): `targets` are the full paths
    /// of [`sprig_workspace::changed_targets`]. Their results are searched
    /// again, or all results if a target is the root.
    pub fn files_changed(&mut self, targets: Vec<PathBuf>, cx: &mut Context<Self>) {
        for target in targets {
            if target == self.root {
                self.changed_all = true;
            } else if let Ok(relative) = target.strip_prefix(&self.root) {
                self.changed.push(relative.to_path_buf());
            }
        }
        self.update_changed(cx);
    }

    /// The text of the tab of `path` (a full path) changed: its results
    /// are searched again after [`SEARCH_DEBOUNCE`] with no new edit.
    pub fn text_changed(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return;
        };
        if !self.typed.iter().any(|typed| typed == relative) {
            self.typed.push(relative.to_path_buf());
        }
        self.typed_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                this.typed_task = None;
                let typed = std::mem::take(&mut this.typed);
                this.changed.extend(typed);
                this.update_changed(cx);
            });
        }));
        cx.notify();
    }

    /// Search the changed files again, if the panel shows and the results
    /// can be updated now. Else the changes wait: for the running search,
    /// the index update of the batch, or the panel to show.
    fn update_changed(&mut self, cx: &mut Context<Self>) {
        if !self.has_changes() {
            return;
        }
        match self.status {
            // No results to update: a new search reads all files.
            SearchStatus::Idle | SearchStatus::Error { .. } => {
                self.drop_changes();
                return;
            }
            // After the search that runs or waits.
            SearchStatus::Waiting | SearchStatus::Running => return,
            SearchStatus::Done(_) => {}
        }
        // A new search comes after the debounce.
        if self.debounce_task.is_some() {
            self.drop_changes();
            return;
        }
        if !self.visible || self.update.is_some() || self.index.read(cx).is_busy() {
            return;
        }
        // A list cut at the match limit has no results after the cut: an
        // update cannot make it right.
        let limit_reached = matches!(&self.status, SearchStatus::Done(done) if done.limit_reached);
        if self.changed_all || limit_reached {
            self.start_search(cx);
            return;
        }
        let Some(files) = self
            .index
            .read(cx)
            .index()
            .map(|index| index.files().clone())
        else {
            return;
        };
        let mut paths = std::mem::take(&mut self.changed);
        paths.sort_unstable();
        paths.dedup();
        let request = SearchRequest {
            root: self.root.clone(),
            files: Arc::new(files_below(&files, &paths)),
            open_texts: (self.open_texts)(cx),
            query: self.searched.clone(),
        };
        let inbox: Arc<Mutex<Vec<SearchEvent>>> = Arc::default();
        let handle = sprig_search::search(request, {
            let inbox = inbox.clone();
            move |event| take_inbox(&inbox, |events| events.push(event))
        });
        // The query compiled when the results were found.
        let Ok(handle) = handle else {
            return;
        };
        self.searches_started += 1;
        self.update = Some(RunningUpdate {
            paths,
            found: Vec::new(),
            skipped: Vec::new(),
            _handle: handle,
            _task: Self::poll_inbox(inbox, Self::add_update_events, cx),
        });
        cx.notify();
    }

    fn drop_changes(&mut self) {
        self.changed.clear();
        self.changed_all = false;
    }

    /// Events of the search of changed files. At its end, the groups of
    /// the changed files are put in place.
    fn add_update_events(&mut self, events: Vec<SearchEvent>, cx: &mut Context<Self>) {
        let Some(update) = &mut self.update else {
            return;
        };
        let mut summary = None;
        for event in events {
            match event {
                SearchEvent::File(matches) => update.found.push(matches),
                SearchEvent::Skipped { path, reason } => update.skipped.push((path, reason)),
                SearchEvent::Done(done) => summary = Some(done),
            }
        }
        let Some(summary) = summary else {
            return;
        };
        let Some(update) = self.update.take() else {
            return;
        };
        // Each search has its own match limit: past it, the list would not
        // be what a full search gives. A new search makes it so.
        let kept: usize = self
            .files
            .iter()
            .filter(|file| !is_below_any(&file.matches.path, &update.paths))
            .map(|file| file.matches.match_count())
            .sum();
        let found: usize = update.found.iter().map(FileMatches::match_count).sum();
        if summary.limit_reached || kept + found > MAX_SEARCH_MATCHES {
            self.start_search(cx);
            return;
        }
        self.apply_update(update);
        cx.notify();
        // Changes that came during the search.
        self.update_changed(cx);
    }

    /// Replace the groups and skip reasons of the files at or below the
    /// paths of `update` with those it found (groups in index order). The
    /// counts that the summary line shows follow (`files_searched`, not
    /// shown, keeps the count of the full search). The selected row stays,
    /// or the nearest row is selected if it went.
    fn apply_update(&mut self, update: RunningUpdate) {
        let RunningUpdate {
            paths,
            found,
            skipped,
            ..
        } = update;
        let selected = self.selected.map(|ix| (ix, self.row_key(ix)));
        let collapsed: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|file| file.collapsed)
            .map(|file| file.matches.path.clone())
            .collect();
        self.files
            .retain(|file| !is_below_any(&file.matches.path, &paths));
        for matches in found {
            let ix = self
                .files
                .partition_point(|file| file.matches.path < matches.path);
            let mut file = FileResult::new(matches);
            file.collapsed = collapsed.contains(&file.matches.path);
            self.files.insert(ix, file);
        }
        self.skipped.retain(|path, _| !is_below_any(path, &paths));
        self.skipped.extend(skipped);
        if let SearchStatus::Done(done) = &mut self.status {
            done.matches = self.files.iter().map(|f| f.matches.match_count()).sum();
            done.files_with_matches = self.files.len();
            let count = |reason| self.skipped.values().filter(|r| **r == reason).count();
            done.skipped_binary = count(SkipReason::Binary);
            done.skipped_large = count(SkipReason::TooLarge);
            done.unreadable = count(SkipReason::Unreadable);
        }
        self.make_rows();
        self.selected = selected.and_then(|(old, key)| {
            let key = key?;
            self.rows
                .iter()
                .position(|row| self.key_of(*row) == key)
                .or_else(|| (!self.rows.is_empty()).then(|| old.min(self.rows.len() - 1)))
        });
    }

    /// The key of the row at `ix`.
    fn row_key(&self, ix: usize) -> Option<RowKey> {
        Some(self.key_of(*self.rows.get(ix)?))
    }

    fn key_of(&self, row: ResultRow) -> RowKey {
        match row {
            ResultRow::File(file) => RowKey {
                path: self.files[file].matches.path.clone(),
                line: None,
            },
            ResultRow::Line(file, line) => {
                let matches = &self.files[file].matches;
                RowKey {
                    path: matches.path.clone(),
                    line: matches.lines.get(line).map(|line| line.number),
                }
            }
        }
    }

    /// Focus the query field and select its text (⌘⇧F, Esc in the list).
    pub fn focus_query(&self, window: &mut Window, cx: &mut App) {
        self.query_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Whether `text` is one whole match of the query: ⌘⇧F with that
    /// selection keeps the query (the ⌘F rule, TDD §7.1), so a regex query
    /// stays after a result was opened.
    pub fn matches_whole(&self, text: &str) -> bool {
        matches!(Matcher::new(&self.query.find), Ok(Some(matcher))
            if matcher.find_all(text).as_slice() == std::slice::from_ref(&(0..text.len())))
    }

    /// Put `text` in the query field and search it as it is: in regex mode
    /// it is escaped (the selected text on ⌘⇧F).
    pub fn set_literal_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = literal_query(text, self.query.find.regex);
        self.query_input
            .update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        self.query.find.text = text;
        self.stale = false;
        cx.emit(SearchPanelEvent::SessionChanged);
        self.start_search(cx);
    }

    /// Turn an option on or off. The search starts again at once.
    pub fn set_option(&mut self, option: FindOption, on: bool, cx: &mut Context<Self>) {
        let find = &mut self.query.find;
        let flag = match option {
            FindOption::Case => &mut find.case_sensitive,
            FindOption::WholeWord => &mut find.whole_word,
            FindOption::Regex => &mut find.regex,
        };
        if *flag != on {
            *flag = on;
            cx.emit(SearchPanelEvent::SessionChanged);
            self.start_search(cx);
        }
    }

    /// Whether an option is on.
    pub fn option(&self, option: FindOption) -> bool {
        let find = &self.query.find;
        match option {
            FindOption::Case => find.case_sensitive,
            FindOption::WholeWord => find.whole_word,
            FindOption::Regex => find.regex,
        }
    }

    /// Show or hide the include and exclude fields. Their globs apply also
    /// while they are hidden; the summary line says so.
    pub fn set_filters_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.filters_shown != shown {
            self.filters_shown = shown;
            cx.emit(SearchPanelEvent::SessionChanged);
            cx.notify();
        }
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
                let value = input.read(cx).value().to_string();
                let field = if *input == self.query_input {
                    &mut self.query.find.text
                } else if *input == self.include_input {
                    &mut self.query.include
                } else {
                    &mut self.query.exclude
                };
                if *field == value {
                    return;
                }
                *field = value;
                self.stale = false;
                cx.emit(SearchPanelEvent::SessionChanged);
                self.start_after_debounce(cx);
            }
            InputEvent::PressEnter { .. } => self.start_search(cx),
            _ => {}
        }
    }

    /// Stop the old search now, and start the new one after the debounce.
    fn start_after_debounce(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.start_search(cx));
        }));
        cx.notify();
    }

    /// Stop the running search (and a pending start). Its results stay
    /// until the next search starts.
    fn stop(&mut self) {
        self.timing = None;
        self.debounce_task = None;
        self.stream_task = None;
        self.handle = None;
        self.update = None;
    }

    fn clear_results(&mut self) {
        self.files.clear();
        self.skipped.clear();
        self.rows.clear();
        self.selected = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Start a search for the query now. The old search stops and its
    /// results go.
    pub fn start_search(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.clear_results();
        // The new search reads the files and tabs as they are now.
        self.drop_changes();
        self.typed.clear();
        self.typed_task = None;
        cx.notify();
        if self.query.find.text.is_empty() {
            self.status = SearchStatus::Idle;
            return;
        }
        let Some(files) = self
            .index
            .read(cx)
            .index()
            .map(|index| index.files().clone())
        else {
            self.status = SearchStatus::Waiting;
            return;
        };
        let request = SearchRequest {
            root: self.root.clone(),
            files,
            open_texts: (self.open_texts)(cx),
            query: self.query.clone(),
        };
        let inbox: Arc<Mutex<Vec<SearchEvent>>> = Arc::default();
        let handle = sprig_search::search(request, {
            let inbox = inbox.clone();
            move |event| take_inbox(&inbox, |events| events.push(event))
        });
        match handle {
            Err(error) => {
                self.status = SearchStatus::Error {
                    message: match &error {
                        SearchError::Pattern(pattern) => pattern.0.clone(),
                        SearchError::Glob { .. } => error.to_string(),
                    },
                    glob: matches!(error, SearchError::Glob { .. }),
                };
            }
            Ok(handle) => {
                self.searches_started += 1;
                self.searched = self.query.clone();
                self.status = SearchStatus::Running;
                self.handle = Some(handle);
                self.timing = Some(SearchTiming {
                    start: Instant::now(),
                    first_result_logged: false,
                });
                self.stream_task = Some(Self::poll_inbox(inbox, Self::add_events, cx));
            }
        }
    }

    /// A task that gives the events of `inbox` to `add` once per
    /// [`SEARCH_RESULTS_INTERVAL`], until the search is done.
    fn poll_inbox(
        inbox: Arc<Mutex<Vec<SearchEvent>>>,
        add: fn(&mut Self, Vec<SearchEvent>, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(SEARCH_RESULTS_INTERVAL)
                    .await;
                let events = take_inbox(&inbox, std::mem::take);
                if events.is_empty() {
                    continue;
                }
                let done = events.iter().any(|e| matches!(e, SearchEvent::Done(_)));
                let added = this.update(cx, |this, cx| add(this, events, cx));
                if done || added.is_err() {
                    return;
                }
            }
        })
    }

    fn add_events(&mut self, events: Vec<SearchEvent>, cx: &mut Context<Self>) {
        for event in events {
            match event {
                SearchEvent::File(matches) => {
                    let ix = self.files.len();
                    self.rows.push(ResultRow::File(ix));
                    self.rows
                        .extend((0..matches.lines.len()).map(|line| ResultRow::Line(ix, line)));
                    self.files.push(FileResult::new(matches));
                }
                SearchEvent::Skipped { path, reason } => {
                    self.skipped.insert(path, reason);
                }
                SearchEvent::Done(summary) => {
                    self.status = SearchStatus::Done(summary);
                    self.handle = None;
                }
            }
        }
        cx.notify();
        // Files that changed during the search.
        self.update_changed(cx);
    }

    /// Make the rows again from the files and their collapsed state. The
    /// selected row stays selected; a selected line of a file that
    /// collapsed gives its place to the file row.
    fn rebuild_rows(&mut self) {
        let selected = self.selected.and_then(|ix| self.rows.get(ix).copied());
        self.make_rows();
        self.selected = selected.and_then(|row| {
            self.rows.iter().position(|r| *r == row).or_else(|| {
                let file = match row {
                    ResultRow::File(file) | ResultRow::Line(file, _) => file,
                };
                self.rows.iter().position(|r| *r == ResultRow::File(file))
            })
        });
        if let Some(ix) = self.selected {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    /// Make the rows from the files and their collapsed state.
    fn make_rows(&mut self) {
        self.rows.clear();
        for (ix, file) in self.files.iter().enumerate() {
            self.rows.push(ResultRow::File(ix));
            if !file.collapsed {
                self.rows
                    .extend((0..file.matches.lines.len()).map(|line| ResultRow::Line(ix, line)));
            }
        }
    }

    /// Collapse or expand the results of a file.
    pub fn set_collapsed(&mut self, file: usize, collapsed: bool, cx: &mut Context<Self>) {
        if let Some(result) = self.files.get_mut(file)
            && result.collapsed != collapsed
        {
            result.collapsed = collapsed;
            self.rebuild_rows();
            cx.notify();
        }
    }

    fn focus_results(
        &mut self,
        _: &FocusSearchResults,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows.is_empty() {
            return;
        }
        let ix = *self.selected.get_or_insert(0);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    fn focus_field(&mut self, _: &FocusSearchField, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_query(window, cx);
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
        self.select(ix, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// ←: collapse the selected file; on a line, go to its file row.
    fn collapse_selected(&mut self, _: &CollapseSelected, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected.and_then(|ix| self.rows.get(ix).copied()) {
            Some(ResultRow::File(file)) => self.set_collapsed(file, true, cx),
            Some(ResultRow::Line(file, _)) => {
                if let Some(ix) = self.rows.iter().position(|r| *r == ResultRow::File(file)) {
                    self.select(ix, cx);
                }
            }
            None => {}
        }
    }

    /// →: expand the selected file.
    fn expand_selected(&mut self, _: &ExpandSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ResultRow::File(file)) = self.selected.and_then(|ix| self.rows.get(ix).copied())
        {
            self.set_collapsed(file, false, cx);
        }
    }

    /// ⏎: open a line; collapse or expand a file.
    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.activate(ix, cx);
        }
    }

    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        match self.rows.get(ix).copied() {
            Some(ResultRow::File(file)) => {
                let collapsed = self.files.get(file).is_some_and(|f| f.collapsed);
                self.set_collapsed(file, !collapsed, cx);
            }
            Some(ResultRow::Line(file, line)) => {
                let Some(result) = self.files.get(file) else {
                    return;
                };
                let Some(line) = result.matches.lines.get(line) else {
                    return;
                };
                cx.emit(SearchPanelEvent::Open {
                    path: self.root.join(&result.matches.path),
                    line: line.number,
                    range: line.ranges.first().cloned().unwrap_or_default(),
                    query: self.searched.find.clone(),
                });
            }
            None => {}
        }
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
        // The tooltip is on the wrapper, so a test can find it (#164).
        div()
            .id(wrapper_id(id))
            .debug_selector(move || id.into())
            .tooltip(text_tooltip(tooltip))
            .child(
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .selected(on)
                    .accessibility_label(tooltip)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_option(option, !on, cx))),
            )
    }

    fn render_fields(&self, cx: &Context<Self>) -> impl IntoElement {
        let options = h_flex()
            .gap(px(layout::SEARCH_OPTION_GAP))
            .child(self.render_option(
                "search-case",
                FindOption::Case,
                icons::FIND_CASE,
                strings::FIND_MATCH_CASE,
                cx,
            ))
            .child(self.render_option(
                "search-whole-word",
                FindOption::WholeWord,
                icons::FIND_WHOLE_WORD,
                strings::FIND_WHOLE_WORD,
                cx,
            ))
            .child(self.render_option(
                "search-regex",
                FindOption::Regex,
                icons::FIND_REGEX,
                strings::FIND_REGEX,
                cx,
            ));
        let filters_shown = self.filters_shown;
        let filter_field = |id: &'static str, input: &Entity<InputState>, label: &'static str| {
            div()
                .debug_selector(move || id.into())
                .child(Input::new(input).small().aria_label(label))
        };
        v_flex()
            .gap(px(layout::SEARCH_PADDING))
            .p(px(layout::SEARCH_PADDING))
            .child(
                h_flex()
                    .gap(px(layout::SEARCH_OPTION_GAP))
                    .child(
                        div()
                            .key_context(QUERY_CONTEXT)
                            .debug_selector(|| "search-field".into())
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.query_input)
                                    .small()
                                    .aria_label(strings::SEARCH_PLACEHOLDER)
                                    .suffix(options),
                            ),
                    )
                    .child(
                        div()
                            .id(wrapper_id("search-filters"))
                            .debug_selector(|| "search-filters".into())
                            .tooltip(text_tooltip(strings::SEARCH_TOGGLE_FILTERS))
                            .child(
                                Button::new("search-filters")
                                    .ghost()
                                    .xsmall()
                                    .icon(icons::SEARCH_FILTERS)
                                    .selected(filters_shown)
                                    .accessibility_label(strings::SEARCH_TOGGLE_FILTERS)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_filters_shown(!filters_shown, cx)
                                    })),
                            ),
                    ),
            )
            .when(filters_shown, |this| {
                this.child(filter_field(
                    "search-include",
                    &self.include_input,
                    strings::SEARCH_INCLUDE_PLACEHOLDER,
                ))
                .child(filter_field(
                    "search-exclude",
                    &self.exclude_input,
                    strings::SEARCH_EXCLUDE_PLACEHOLDER,
                ))
            })
    }

    fn render_summary(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let theme = cx.theme();
        let filters_hidden_on = !self.filters_shown
            && (!self.query.include.trim().is_empty() || !self.query.exclude.trim().is_empty());
        let mut text = self.summary();
        if filters_hidden_on && self.status != SearchStatus::Idle {
            text = text.map(|text| format!("{text} · {}", strings::SEARCH_FILTERS_ON));
        }
        let text = text?;
        let error = matches!(self.status, SearchStatus::Error { .. });
        let tooltip = match &self.status {
            SearchStatus::Done(summary) if skipped_count(summary) > 0 => {
                Some(SharedString::from(strings::search_skipped_tooltip(
                    summary.skipped_binary,
                    summary.skipped_large,
                    summary.unreadable,
                )))
            }
            _ => None,
        };
        Some(
            div()
                .id("search-summary")
                .debug_selector(|| "search-summary".into())
                .px(px(layout::SEARCH_PADDING))
                .pb(px(layout::SEARCH_PADDING))
                .text_xs()
                .text_color(if error {
                    theme.warning
                } else {
                    theme.muted_foreground
                })
                .child(text)
                .when_some(tooltip, |this, tooltip| {
                    this.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                }),
        )
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        let theme = cx.theme();
        let (muted, active, hover) = (theme.muted_foreground, theme.list_active, theme.list_hover);
        let mark = HighlightStyle {
            background_color: Some(theme.warning.opacity(MATCH_FILL_OPACITY)),
            ..Default::default()
        };
        range
            .filter_map(|ix| {
                let row = *self.rows.get(ix)?;
                let content = match row {
                    ResultRow::File(file) => {
                        let file = self.files.get(file)?;
                        let chevron = if file.collapsed {
                            icons::COLLAPSED
                        } else {
                            icons::EXPANDED
                        };
                        h_flex()
                            .gap(px(layout::BAR_GAP))
                            .child(Icon::new(chevron).xsmall().text_color(muted))
                            .child(div().flex_none().child(file.name.clone()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(file.folder.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(file.count.clone()),
                            )
                    }
                    ResultRow::Line(file, line) => {
                        let line = self.files.get(file)?.matches.lines.get(line)?;
                        let (text, marks) = row_text(line);
                        let marks = marks
                            .into_iter()
                            .map(|range| (range, mark))
                            .collect::<Vec<_>>();
                        h_flex()
                            .pl(px(layout::SEARCH_LINE_INDENT))
                            .gap(px(layout::BAR_GAP))
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(line.number.to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(StyledText::new(text).with_highlights(marks)),
                            )
                    }
                };
                Some(
                    div()
                        .id(ix)
                        .h(px(layout::SEARCH_ROW_HEIGHT))
                        .px(px(layout::BAR_PADDING_X))
                        .flex()
                        .items_center()
                        .map(|this| {
                            if self.selected == Some(ix) {
                                this.bg(active)
                            } else {
                                this.hover(move |style| style.bg(hover))
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.list_focus, cx);
                            this.select(ix, cx);
                            this.activate(ix, cx);
                        }))
                        .child(content.w_full())
                        .into_any_element(),
                )
            })
            .collect()
    }
}

/// Run `f` on the events in the inbox. A poisoned lock still holds valid
/// events.
fn take_inbox<R>(inbox: &Mutex<Vec<SearchEvent>>, f: impl FnOnce(&mut Vec<SearchEvent>) -> R) -> R {
    f(&mut inbox.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Files that were not searched.
fn skipped_count(summary: &SearchSummary) -> usize {
    summary.skipped_binary + summary.skipped_large + summary.unreadable
}

/// The text of a line row and its marks (byte ranges in the text). Leading
/// white space goes, and a first match far into the line moves to the
/// left: the text then starts [`ROW_CHARS_BEFORE_MATCH`] characters before
/// it, after [`CUT_MARK`]. A preview that the engine cut at its start gets
/// the mark too.
pub fn row_text(line: &LineMatch) -> (SharedString, Vec<Range<usize>>) {
    let text = line.text.as_str();
    let ranges: Vec<Range<usize>> = line.text_ranges().collect();
    let first = ranges.first().map_or(text.len(), |range| range.start);
    let indent = text.len() - text.trim_start().len();
    let mut start = indent.min(first);
    let room_start = text[..first]
        .char_indices()
        .rev()
        .nth(ROW_CHARS_BEFORE_MATCH.saturating_sub(1))
        .map_or(0, |(ix, _)| ix);
    let cut = room_start > start;
    if cut {
        start = room_start;
    }
    let mark = if cut || line.text_start > 0 {
        CUT_MARK
    } else {
        ""
    };
    let shown = format!("{mark}{}", &text[start..]);
    let ranges = ranges
        .into_iter()
        .filter(|range| range.end > start)
        .map(|range| range.start.max(start) - start + mark.len()..range.end - start + mark.len())
        .collect();
    (shown.into(), ranges)
}

impl SearchPanel {
    /// Log the time from the start of a full search to the frame that
    /// shows its first result, and to the frame that shows its end (P-6
    /// spot check). A search with no match logs only its end. A search
    /// that stops before its end logs nothing more. The panel logs from
    /// its render, so the times are right only while it shows.
    fn log_search_time(&mut self, window: &mut Window) {
        let Some(timing) = &mut self.timing else {
            return;
        };
        let start = timing.start;
        if !timing.first_result_logged && !self.files.is_empty() {
            timing.first_result_logged = true;
            window.on_next_frame(move |_, _| {
                let ms = start.elapsed().as_millis();
                tracing::info!(ms, "search first result");
            });
        }
        if let SearchStatus::Done(summary) = &self.status {
            let files = summary.files_searched;
            let matches = summary.matches;
            self.timing = None;
            window.on_next_frame(move |_, _| {
                let ms = start.elapsed().as_millis();
                tracing::info!(ms, files, matches, "search done");
            });
        }
    }
}

impl Render for SearchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.log_search_time(window);
        v_flex()
            .id("search-panel")
            .debug_selector(|| "search-panel".into())
            .key_context(KEY_CONTEXT)
            .size_full()
            .on_action(cx.listener(Self::focus_results))
            .child(self.render_fields(cx))
            .children(self.render_summary(cx))
            .child(
                div()
                    .id("search-results")
                    .debug_selector(|| "search-results".into())
                    .key_context(RESULTS_KEY_CONTEXT)
                    .track_focus(&self.list_focus)
                    .aria_label(strings::SEARCH_RESULTS_LABEL)
                    .on_action(cx.listener(Self::select_next))
                    .on_action(cx.listener(Self::select_previous))
                    .on_action(cx.listener(Self::collapse_selected))
                    .on_action(cx.listener(Self::expand_selected))
                    .on_action(cx.listener(Self::open_selected))
                    .on_action(cx.listener(Self::focus_field))
                    .flex_1()
                    .min_h_0()
                    .when(!self.rows.is_empty(), |this| {
                        this.child(
                            uniform_list(
                                "search-result-rows",
                                self.rows.len(),
                                cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                            )
                            .track_scroll(&self.scroll)
                            .size_full(),
                        )
                    }),
            )
    }
}

// One-range lists are the match ranges of a line, not a range of numbers.
#[allow(clippy::single_range_in_vec_init)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_below_finds_files_and_folders_in_order() {
        let files: Vec<PathBuf> = ["a.md", "docs/a.md", "docs/b/c.md", "docsx.md", "z.md"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            files_below(&files, &paths(&["z.md", "docs", "a.md"])),
            paths(&["a.md", "docs/a.md", "docs/b/c.md", "z.md"]),
            "a folder is a run; docsx.md is not below docs"
        );
        assert_eq!(
            files_below(&files, &paths(&["docs/b", "docs"])),
            paths(&["docs/a.md", "docs/b/c.md"]),
            "no file twice"
        );
        assert!(files_below(&files, &paths(&["gone.md"])).is_empty());
        assert!(is_below_any(Path::new("docs/b/c.md"), &paths(&["docs"])));
        assert!(!is_below_any(Path::new("docsx.md"), &paths(&["docs"])));
    }

    fn line(text: &str, text_start: usize, ranges: Vec<Range<usize>>) -> LineMatch {
        LineMatch {
            number: 1,
            text: text.to_string(),
            text_start,
            cut_end: false,
            ranges,
        }
    }

    fn marked(line: &LineMatch) -> (String, Vec<String>) {
        let (text, ranges) = row_text(line);
        let marks = ranges.iter().map(|r| text[r.clone()].to_string()).collect();
        (text.to_string(), marks)
    }

    #[test]
    fn a_short_line_shows_as_it_is() {
        let (text, marks) = marked(&line("find me here", 0, vec![5..7]));
        assert_eq!(text, "find me here");
        assert_eq!(marks, ["me"]);
    }

    #[test]
    fn leading_white_space_goes() {
        let (text, marks) = marked(&line("    let x = 1;", 0, vec![8..9]));
        assert_eq!(text, "let x = 1;");
        assert_eq!(marks, ["x"]);
    }

    #[test]
    fn a_match_far_into_the_line_moves_left() {
        let before = "é".repeat(40);
        let text = format!("{before}match after");
        let start = before.len();
        let (shown, marks) = marked(&line(&text, 0, vec![start..start + 5]));
        assert_eq!(marks, ["match"]);
        let expected = format!(
            "{CUT_MARK}{}match after",
            "é".repeat(ROW_CHARS_BEFORE_MATCH)
        );
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_preview_that_the_engine_cut_gets_the_mark() {
        // `text_start` 100: the line start is cut; ranges are from the line
        // start.
        let (text, marks) = marked(&line("abc def", 100, vec![104..107]));
        assert_eq!(text, format!("{CUT_MARK}abc def"));
        assert_eq!(marks, ["def"]);
    }

    #[test]
    fn a_match_that_goes_on_after_the_line_is_marked_to_its_end() {
        let (text, marks) = marked(&line("one two", 0, vec![4..20]));
        assert_eq!(text, "one two");
        assert_eq!(marks, ["two"]);
    }
}
