//! Quick Open (⌘P, T-6, TDD §8.1, issue #55).
//!
//! [`FileIndexModel`] keeps the [`FileIndex`] of a workspace: the first
//! walk and each update from a watch batch run on the background executor,
//! one after the other; the UI thread only swaps the index.
//!
//! [`QuickOpenView`] is the panel: a field and the result list. Each query
//! is matched on the background executor ([`match_paths`], a substring
//! match); a result for an old query is dropped. ⏎ or a click opens the
//! selected file, Esc closes the panel.

use std::{
    collections::VecDeque,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::assets::IconName;
use sprig_search::{MAX_RESULTS, file_name_start, match_paths};
use sprig_workspace::{FileIndex, FsEvent};

use crate::{
    actions::{CloseQuickOpen, SelectNext, SelectPrevious},
    layout, strings,
};

/// The key context of the panel: Esc closes it.
pub const KEY_CONTEXT: &str = "QuickOpen";

/// The key context of the field of the panel, for ↑ and ↓. The text input
/// binds them in its own context (a field of one line does nothing with
/// them), so a binding must name the field to come first.
pub const FIELD_KEY_CONTEXT: &str = "QuickOpen > Input";

/// The file index of one workspace, kept current from watch batches.
pub struct FileIndexModel {
    root: PathBuf,
    index: Option<FileIndex>,
    /// Batches that came during the first walk or an update.
    pending: VecDeque<Vec<FsEvent>>,
    /// The first walk or the update that runs now.
    task: Option<Task<()>>,
}

impl FileIndexModel {
    /// Start the first walk of `root` (canonical) on the background
    /// executor.
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let walk = cx.background_spawn({
            let root = root.clone();
            async move { FileIndex::build(&root) }
        });
        let task = cx.spawn(async move |this, cx| {
            let index = walk.await;
            let _ = this.update(cx, |this, cx| {
                this.index = Some(index);
                cx.notify();
                this.next_batch(cx);
            });
        });
        Self {
            root,
            index: None,
            pending: VecDeque::new(),
            task: Some(task),
        }
    }

    /// The index, after the first walk.
    pub fn index(&self) -> Option<&FileIndex> {
        self.index.as_ref()
    }

    /// Whether the first walk or an update runs now.
    pub fn is_busy(&self) -> bool {
        self.task.is_some()
    }

    /// Update the index for a watch batch, after the batches before it.
    pub fn apply_batch(&mut self, batch: Vec<FsEvent>, cx: &mut Context<Self>) {
        self.pending.push_back(batch);
        if self.task.is_none() {
            self.next_batch(cx);
        }
    }

    fn next_batch(&mut self, cx: &mut Context<Self>) {
        let (Some(batch), Some(index)) = (self.pending.pop_front(), self.index.clone()) else {
            // Tell the observers that the index is current now, also if the
            // batches changed nothing: the Search panel waits for it (S-3).
            if self.task.take().is_some() {
                cx.notify();
            }
            return;
        };
        let root = self.root.clone();
        let update = cx.background_spawn(async move { index.updated(&batch, &root) });
        self.task = Some(cx.spawn(async move |this, cx| {
            let updated = update.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(index) = updated {
                    this.index = Some(index);
                    cx.notify();
                }
                this.next_batch(cx);
            });
        }));
    }
}

/// What the panel asks the workspace view to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum QuickOpenEvent {
    /// Open this file (full path) and close the panel.
    Open(PathBuf),
    /// Close the panel (Esc, a click outside it).
    Close,
}

/// One result row.
struct ResultRow {
    /// Relative to the workspace root.
    path: PathBuf,
    text: SharedString,
    /// The byte where the file name starts in `text`.
    name_start: usize,
    /// Bold ranges of `text`.
    highlights: Vec<Range<usize>>,
}

/// The Quick Open panel of a workspace window.
pub struct QuickOpenView {
    root: PathBuf,
    index: Entity<FileIndexModel>,
    input: Entity<InputState>,
    query: String,
    results: Vec<ResultRow>,
    selected: Option<usize>,
    /// The query of `results`.
    results_query: String,
    /// The match that runs now. A new query drops it.
    match_task: Option<Task<()>>,
    /// The file list of the index at the last match: a notify of the index
    /// with the same list (a batch that changed nothing) matches nothing
    /// again.
    matched_files: Option<Arc<Vec<PathBuf>>>,
    /// The recent files of the workspace (relative to the root), the most
    /// recent first: the list for an empty query (#55 Q2, F-7).
    recent: Vec<PathBuf>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<QuickOpenEvent> for QuickOpenView {}

impl QuickOpenView {
    /// A panel for the workspace `root` (canonical) with its file index.
    /// `recent` (relative to `root`, the most recent first) shows while the
    /// query is empty. The field gets the focus.
    pub fn new(
        root: PathBuf,
        index: Entity<FileIndexModel>,
        recent: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(strings::QUICK_OPEN_PLACEHOLDER));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, Self::on_input_event),
            // A new or removed file shows at once (#55).
            cx.observe(&index, |this, index, cx| {
                let files = index.read(cx).index().map(|index| index.files().clone());
                let same = match (&files, &this.matched_files) {
                    (Some(new), Some(old)) => Arc::ptr_eq(new, old),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    this.start_match(cx);
                }
            }),
        ];
        let mut this = Self {
            root,
            index,
            input,
            query: String::new(),
            results: Vec::new(),
            selected: None,
            results_query: String::new(),
            match_task: None,
            matched_files: None,
            recent,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.results = this.recent_rows(cx);
        this.selected = (!this.results.is_empty()).then_some(0);
        this
    }

    /// The rows of the recent files. Once the index exists, only files that
    /// it has (a file can be deleted or hidden meanwhile).
    fn recent_rows(&self, cx: &App) -> Vec<ResultRow> {
        let files = self.index.read(cx).index().map(|index| index.files());
        self.recent
            .iter()
            .filter(|path| files.is_none_or(|files| files.contains(path)))
            .map(|path| ResultRow {
                text: path.to_string_lossy().into_owned().into(),
                name_start: file_name_start(path),
                highlights: Vec::new(),
                path: path.clone(),
            })
            .collect()
    }

    /// The field of the panel.
    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Give the focus to the field again (⌘P while the panel shows).
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The result paths (relative to the root), best first.
    pub fn result_paths(&self) -> Vec<&Path> {
        self.results.iter().map(|row| row.path.as_path()).collect()
    }

    /// The index of the selected result.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Whether a match runs now.
    pub fn is_matching(&self) -> bool {
        self.match_task.is_some()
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
                self.start_match(cx);
            }
            InputEvent::PressEnter { .. } => self.open_selected(cx),
            _ => {}
        }
    }

    /// Match the query on the background executor, with the index as it is
    /// now. The result of an older query or index is dropped.
    fn start_match(&mut self, cx: &mut Context<Self>) {
        let query = self.query.clone();
        let files = self
            .index
            .read(cx)
            .index()
            .map(|index| index.files().clone());
        self.matched_files.clone_from(&files);
        let Some(files) = files.filter(|_| !query.trim().is_empty()) else {
            // An empty query shows the recent files (#55 Q2). Without an
            // index, the walk starts the match when it ends.
            self.match_task = None;
            if query.trim().is_empty() {
                let recent = self.recent_rows(cx);
                self.set_results(query, recent, cx);
            }
            cx.notify();
            return;
        };
        let matched = cx.background_spawn({
            let query = query.clone();
            async move {
                match_paths(&files, &query, MAX_RESULTS)
                    .into_iter()
                    .map(|m| {
                        let path = files[m.index].clone();
                        ResultRow {
                            text: path.to_string_lossy().into_owned().into(),
                            name_start: file_name_start(&path),
                            highlights: m.highlights,
                            path,
                        }
                    })
                    .collect::<Vec<_>>()
            }
        });
        self.match_task = Some(cx.spawn(async move |this, cx| {
            let results = matched.await;
            let _ = this.update(cx, |this, cx| {
                if this.query == query {
                    this.match_task = None;
                    this.set_results(query, results, cx);
                }
            });
        }));
        cx.notify();
    }

    /// Show `results`. For the same query (the index changed), the selected
    /// file stays selected; else the first row is selected.
    fn set_results(&mut self, query: String, results: Vec<ResultRow>, cx: &mut Context<Self>) {
        let same_query = query == self.results_query;
        let kept = self
            .selected
            .filter(|_| same_query)
            .and_then(|ix| self.results.get(ix))
            .and_then(|old| results.iter().position(|row| row.path == old.path));
        self.selected = kept.or_else(|| (!results.is_empty()).then_some(0));
        if kept.is_none() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.results = results;
        self.results_query = query;
        cx.notify();
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    /// Move the selection by `step` rows. It stops at the first and the
    /// last row, as in the file tree.
    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(last) = self.results.len().checked_sub(1) else {
            return;
        };
        let ix = self
            .selected
            .map_or(0, |ix| ix.saturating_add_signed(step).min(last));
        self.selected = Some(ix);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn close(&mut self, _: &CloseQuickOpen, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(QuickOpenEvent::Close);
    }

    /// Open the selected file (⏎). With no result, nothing happens.
    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected {
            self.open(ix, cx);
        }
    }

    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.results.get(ix) {
            cx.emit(QuickOpenEvent::Open(self.root.join(&row.path)));
        }
    }

    /// The text in place of the list when it is empty, if any.
    fn status(&self, cx: &Context<Self>) -> Option<&'static str> {
        if !self.results.is_empty() || self.query.trim().is_empty() {
            return None;
        }
        let searching = self.match_task.is_some() || self.index.read(cx).index().is_none();
        Some(if searching {
            strings::QUICK_OPEN_SEARCHING
        } else {
            strings::QUICK_OPEN_NO_MATCHES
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
                let row = self.results.get(ix)?;
                let name: SharedString = row.text[row.name_start..].to_string().into();
                // The folder without the separator after it.
                let folder_end = row.name_start.saturating_sub(1);
                let folder: SharedString = row.text[..folder_end].to_string().into();
                let name_bold = part(&row.highlights, row.name_start..row.text.len(), bold);
                let folder_bold = part(&row.highlights, 0..folder_end, bold);
                Some(
                    h_flex()
                        .id(ix)
                        .h(px(layout::QUICK_OPEN_ROW_HEIGHT))
                        .px(px(layout::BAR_PADDING_X))
                        .gap(px(layout::BAR_GAP))
                        .map(|this| {
                            if self.selected == Some(ix) {
                                this.bg(active)
                            } else {
                                this.hover(move |style| style.bg(hover))
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.open(ix, cx)))
                        .child(Icon::new(IconName::File).small().text_color(muted))
                        .child(
                            div()
                                .flex_none()
                                .child(StyledText::new(name).with_highlights(name_bold)),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(muted)
                                .child(StyledText::new(folder).with_highlights(folder_bold)),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

/// The parts of `highlights` in `range`, relative to its start.
fn part(
    highlights: &[Range<usize>],
    range: Range<usize>,
    style: HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    highlights
        .iter()
        .filter_map(|h| {
            let start = h.start.max(range.start);
            let end = h.end.min(range.end);
            (start < end).then(|| (start - range.start..end - range.start, style))
        })
        .collect()
}

impl Render for QuickOpenView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let padding = px(layout::QUICK_OPEN_PADDING);
        let list_height = px(layout::QUICK_OPEN_ROW_HEIGHT
            * layout::QUICK_OPEN_MAX_ROWS.min(self.results.len() as f32));
        v_flex()
            .id("quick-open")
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::close))
            // A click in the panel must not reach the area behind it, which
            // closes the panel.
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
            .when_some(self.status(cx), |this, status| {
                this.child(
                    div()
                        .id("quick-open-status")
                        .px(px(layout::BAR_PADDING_X))
                        .text_color(theme.muted_foreground)
                        .child(status),
                )
            })
            .when(!self.results.is_empty(), |this| {
                this.child(
                    uniform_list(
                        "quick-open-results",
                        self.results.len(),
                        cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                    )
                    .track_scroll(&self.scroll)
                    .h(list_height),
                )
            })
    }
}

// One-range lists are the expected bold ranges, not a range of numbers.
#[allow(clippy::single_range_in_vec_init)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_parts_are_relative() {
        let style = HighlightStyle::default();
        let highlights = [0..2, 4..9];
        // `docs/guide.md`: folder 0..4, name 5..13.
        let folder: Vec<_> = part(&highlights, 0..4, style)
            .into_iter()
            .map(|(r, _)| r)
            .collect();
        let name: Vec<_> = part(&highlights, 5..13, style)
            .into_iter()
            .map(|(r, _)| r)
            .collect();
        assert_eq!(folder, [0..2]);
        assert_eq!(name, [0..4]);
    }
}
