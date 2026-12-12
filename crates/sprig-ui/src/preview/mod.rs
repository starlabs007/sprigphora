//! The preview: our own Markdown renderer (C-3, TDD §9.1).
//!
//! [`PreviewView`] shows a [`PreviewDoc`] in a gpui `list()`: virtual, with
//! variable item heights, so only the visible blocks are laid out (P-4).
//! One list item is one top-level block. The view only reads: it never
//! writes to disk (F-11).
//!
//! The user can select text with the mouse and ⌘A, and copy it as plain
//! text (#166, E-14): see [`selection`].

mod hit;
mod load;
mod marks;
mod model;
mod render;
mod selection;
mod text;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{
    App, ClipboardItem, Context, DispatchPhase, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    RenderImage, Styled as _, Subscription, Task, Window, canvas, div, list, point, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Copy, SelectAll},
    menu::ContextMenuExt as _,
    scroll::ScrollableElement as _,
    v_flex,
};

pub use load::{LoadedFile, load_file, parse_preview, read_only_notice};
pub use marks::FindMarks;
pub(crate) use model::source_hash;
pub use model::{
    ImageRef, ImageSource, Item, Link, LinkTarget, ListItem, MARKDOWN_EXTENSIONS,
    MAX_REMOTE_IMAGES, Marker, Node, PreviewDoc, RichText, Segment, SourceRun, Span,
};
pub use render::{IMAGE_PLACEHOLDER_SELECTOR, IMAGE_SELECTOR, text_line_height};
pub use selection::{Selection, Unit, plain_text, unit_at};
pub use text::{PIECE_SEPARATOR, Piece, PieceRef, PreviewText, for_each_piece, match_at};

use hit::Hits;
use marks::{RevealCell, RevealPoint};

use crate::{
    actions::{
        ScrollLineDown, ScrollLineUp, ScrollPageDown, ScrollPageUp, ScrollToBottom, ScrollToTop,
    },
    images::{self, ImageKey},
    layout,
    settings::SettingsStore,
    strings,
    theme::ThemeStore,
    zoom::Zoom,
};

/// The images of one preview (M-5).
#[derive(Default)]
pub(crate) struct ViewImages {
    /// The images that the view shows. The view keeps them, also when the
    /// store's cache lets them go, so a shown image never loads again.
    held: HashMap<ImageKey, Arc<RenderImage>>,
    /// All images that the view asked the store for.
    asked: HashSet<ImageKey>,
}

/// What the preview asks the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewEvent {
    /// Open a Markdown file (a ⌘-click on a relative link, M-6), at the
    /// heading `anchor` if one is given.
    OpenFile {
        /// The file.
        path: PathBuf,
        /// The heading anchor, without `#`.
        anchor: Option<String>,
    },
    /// The view scrolled: by the user (wheel, scrollbar) or by a call. A
    /// new document does not send it. Scroll sync (E-3) uses it.
    Scrolled,
    /// The text that find searches changed: a new document, or the front
    /// matter opened or collapsed (E-8). The find bar scans again.
    TextChanged,
}

/// The rendered preview of one document (Read mode, E-1).
pub struct PreviewView {
    path: Option<PathBuf>,
    doc: PreviewDoc,
    list: ListState,
    /// Whether `list` measures all items (`measure_all`): only for
    /// documents with at most [`MeasureAllLimit`] items (#67).
    measures_all: bool,
    /// Without `measure_all`: the height that items not measured yet count
    /// for (the scrollbar and scrollbar drags use it).
    height_hint: Option<Pixels>,
    /// The list width at which the items last got `height_hint`. gpui
    /// clears the hints when the width changes.
    hinted_width: Rc<Cell<Option<Pixels>>>,
    /// The scroll position at the last frame, to see when the view scrolls.
    last_scroll_top: ListOffset,
    front_matter_open: bool,
    /// The zoom of the window (E-12): a multiplier on `preview.font_size`.
    zoom: Zoom,
    /// Code blocks whose colors are made in the background (M-8).
    code_pending: crate::code::Pending,
    /// The images of the document (M-5).
    images: Rc<RefCell<ViewImages>>,
    /// The matches of the find bar, while it searches this preview (E-8).
    find: Option<Rc<FindMarks>>,
    /// Set while the view scrolls to the current match: it takes a frame
    /// to know where the match is ([`Self::reveal_step`]).
    reveal: Option<Reveal>,
    /// Where the renderer saw the current match in the last frame.
    reveal_point: RevealCell,
    /// Where the last scroll to the current match ended
    /// ([`Self::shows_revealed_current`]).
    revealed: Option<Revealed>,
    /// Whether a click gives the preview the focus. Off in a split mode:
    /// the editor keeps the focus (owner, PR #167). The document view sets
    /// it when it draws.
    focus_on_click: Rc<Cell<bool>>,
    /// Where find goes on from in a new text, until the find bar has its
    /// matches: the place of the current match in the old text, moved with
    /// its block ([`PreviewText::place_in`], review of #167).
    find_place: Option<usize>,
    /// The selected text (#166), in bytes of the shown text model. An
    /// empty selection is the place of the last click (shift-click
    /// extends from it).
    selection: Option<Selection>,
    /// Set while the user drags to select.
    drag: Option<Drag>,
    /// The text layouts that the last frame drew, for hit-testing and
    /// for [`Self::place_at_source`].
    hits: Hits,
    /// The text that the layouts of `hits` show.
    hits_text: Arc<PreviewText>,
    /// Scrolls the view while a drag is past its top or bottom edge.
    autoscroll: Option<Task<()>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// A drag that selects text (#166).
#[derive(Debug, Clone)]
struct Drag {
    /// The unit of the press: a drag selects whole units.
    unit: Unit,
    /// What the press selected: the selection always holds it.
    origin: Range<usize>,
    /// The last place of the mouse, in window coordinates.
    position: Point<Pixels>,
}

/// The time between two scroll steps while a drag is past the edge of the
/// view (#166): one frame at 60 Hz.
const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(16);

/// The most lines of body text that one scroll step of a drag past the edge
/// scrolls. A step is the distance of the mouse past the edge, at least one
/// line: the further the mouse, the faster the scroll.
const AUTOSCROLL_MAX_LINES: f32 = 3.;

/// A scroll to the current match that waits for a frame.
#[derive(Debug, Clone, Copy, Default)]
struct Reveal {
    /// Frames in which the match was not drawn.
    misses: u8,
    /// The scroll ends a place (open at match): it is not a user scroll,
    /// so it sends no [`PreviewEvent::Scrolled`] and scroll sync does not
    /// move the editor from its place (V1.0-09).
    quiet: bool,
}

/// Where a scroll to the current match ended: the match (its text and
/// bytes), the scroll top and the width of the view. At another width the
/// blocks wrap differently, so the match can be elsewhere.
#[derive(Debug, Clone)]
struct Revealed {
    text: Arc<PreviewText>,
    range: Range<usize>,
    top: ListOffset,
    width: Pixels,
}

/// The key context of the preview, for its scroll keys (POL-09).
pub const KEY_CONTEXT: &str = "Preview";

/// Lines of body text that ↑ / ↓ scroll (POL-09). Two lines are about the
/// step of an arrow key in a macOS text view.
pub const LINE_SCROLL_LINES: f32 = 2.;

/// Lines of body text that stay in view after a page key (POL-09), as in
/// a macOS text view, so the reader keeps the place.
pub const PAGE_OVERLAP_LINES: f32 = 2.;

/// Lines of text above the current match after the preview scrolls to it:
/// the same as in the editor.
const REVEAL_CONTEXT_LINES: f32 = crate::document_view::MATCH_CONTEXT_LINES as f32;

/// Frames that a scroll to the current match waits for the match after
/// it put its block at the top. A block at the top is drawn in the next
/// frame; more frames are only for a block that is still not measured.
const MAX_REVEAL_MISSES: u8 = 3;

impl EventEmitter<PreviewEvent> for PreviewView {}

impl Focusable for PreviewView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PreviewView {
    /// An empty preview.
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Fonts, sizes and token styles change the height of the items.
        let remeasure = |this: &mut Self, cx: &mut Context<Self>| this.remeasure(cx);
        let subscriptions = vec![
            cx.observe_global::<SettingsStore>(remeasure),
            cx.observe_global::<ThemeStore>(remeasure),
            // Free the textures of the images that only this view shows.
            cx.on_release(|this: &mut Self, cx| {
                let held = std::mem::take(&mut this.images.borrow_mut().held);
                images::release(held.into_values(), cx);
            }),
        ];
        Self {
            path: None,
            doc: PreviewDoc::default(),
            list: new_list_state(true),
            measures_all: true,
            height_hint: None,
            hinted_width: Rc::default(),
            last_scroll_top: ListOffset::default(),
            front_matter_open: true,
            zoom: Zoom::default(),
            code_pending: crate::code::Pending::default(),
            images: Rc::default(),
            find: None,
            reveal: None,
            reveal_point: Rc::default(),
            revealed: None,
            focus_on_click: Rc::new(Cell::new(true)),
            find_place: None,
            selection: None,
            drag: None,
            hits: Rc::default(),
            hits_text: Arc::default(),
            autoscroll: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Show `doc`, the preview of the file at `path`. Notices (read-only,
    /// cannot open) show in the document view, in all modes (POL-09).
    ///
    /// A new version of the same file keeps the scroll anchor: the block at
    /// the top of the view and the offset in it, so the view does not jump
    /// (TDD §9.1). Block ids are new in each parse, so the block is found
    /// again by its source text, near its old line
    /// ([`PreviewDoc::find_item`]). Another file starts at the top.
    pub fn set_document(&mut self, path: PathBuf, doc: PreviewDoc, cx: &mut Context<Self>) {
        let same_file = self.path.as_deref() == Some(path.as_path());
        let top = self.list.logical_scroll_top();
        let top_item = self.doc.items.get(top.item_ix);
        let anchor = top_item
            .filter(|_| same_file)
            .map(|item| doc.find_item(item));
        self.find_place = self.find_place_in(&doc, |old, item| {
            same_file.then(|| doc.find_item(&old.items[item]).0)
        });
        self.selection = self.selection_in(&doc, |item| {
            same_file.then(|| doc.find_item(&self.doc.items[item]).0)
        });
        self.end_drag(cx);
        self.reset_list(&doc, cx);
        // The document comes from disk again: images load again if they
        // failed, and local ones in case they changed (#59).
        // First let the old images go, so `forget` can free their textures.
        let old_images = std::mem::take(&mut *self.images.borrow_mut());
        images::release(old_images.held.into_values(), cx);
        images::forget(&old_images.asked, cx);
        if let Some((item_ix, same_block)) = anchor {
            // Keep the offset only inside the same block.
            self.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: if same_block {
                    top.offset_in_item
                } else {
                    px(0.)
                },
            });
        }
        self.path = Some(path);
        self.doc = doc;
        self.last_scroll_top = self.list.logical_scroll_top();
        cx.emit(PreviewEvent::TextChanged);
        cx.notify();
    }

    /// The image of the item at `ix` is ready (M-5): measure the item
    /// again, so the list knows its new height also when it is not
    /// visible.
    pub(crate) fn image_ready(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.doc.items.len() {
            self.list.remeasure_items(ix..ix + 1);
        }
        cx.notify();
    }

    /// Measure the items again, for example for new fonts or sizes.
    fn remeasure(&mut self, cx: &mut Context<Self>) {
        let hint = self
            .height_hint
            .filter(|_| !self.doc.items.is_empty())
            .map(|_| average_item_height(&self.doc, self.zoom, cx));
        if hint == self.height_hint {
            self.list.remeasure();
        } else {
            // gpui keeps the old hint of each item, also through
            // `remeasure`. Only `reset` removes them.
            let top = self.list.logical_scroll_top();
            self.list.reset(self.doc.items.len());
            self.list.scroll_to(top);
            self.height_hint = hint;
            self.hinted_width.set(None);
        }
        cx.notify();
    }

    /// The zoom of the preview (E-12).
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Show the preview at `zoom` (E-12). The block at the top stays at
    /// the top, and the view stays as far into it as before: the offset
    /// in the block grows or shrinks with the text.
    pub fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if zoom == self.zoom {
            return;
        }
        let old = self.zoom;
        self.zoom = zoom;
        let top = self.list.logical_scroll_top();
        self.remeasure(cx);
        let scale = f32::from(zoom.percent()) / f32::from(old.percent());
        self.list.scroll_to(ListOffset {
            item_ix: top.item_ix,
            offset_in_item: top.offset_in_item * scale,
        });
        // Not a user scroll: the window keeps the place of each pane.
        self.last_scroll_top = self.list.logical_scroll_top();
    }

    /// Whether the list measures all items, not only the visible ones.
    pub fn measures_all(&self) -> bool {
        self.measures_all
    }

    /// Make the list empty for `doc` (TDD §9.1, #67).
    ///
    /// Up to [`MeasureAllLimit`] items, every item is measured on the
    /// first frame (and each new item after), so the scrollbar has the
    /// right size from the start. Cost: about 4 µs per item (release
    /// build).
    ///
    /// With more items, measuring all of them blocks the UI thread for too
    /// long (10 MB of small blocks: 1.5 s). Then only the visible items are
    /// measured, and the items not measured yet count with the average of
    /// their estimated heights ([`render::estimated_item_height`]). Without
    /// an estimate they count as 0 high and the thumb shrinks while the
    /// user scrolls. gpui has one hint height for all items, not one for
    /// each item.
    fn reset_list(&mut self, doc: &PreviewDoc, cx: &App) {
        let count = doc.items.len();
        let limit = cx
            .try_global::<MeasureAllLimit>()
            .map_or(MEASURE_ALL_MAX_ITEMS, |limit| limit.0);
        let measures_all = count <= limit;
        if measures_all == self.measures_all {
            self.list.reset(count);
        } else {
            // gpui cannot turn `measure_all` off or on in a list state.
            self.list = new_list_state(measures_all);
            self.list.reset(count);
            self.measures_all = measures_all;
        }
        self.height_hint =
            (!measures_all && count > 0).then(|| average_item_height(doc, self.zoom, cx));
        self.hinted_width.set(None);
    }

    /// Show `doc`, a new version of the same file after an edit (E-4).
    ///
    /// Only the items that changed are measured again: the items at the
    /// start and at the end with the same source text stay (TDD §9.1). The
    /// list keeps its scroll position; if the item at the top changed, the
    /// view goes to the start of the changed range.
    pub fn update_document(&mut self, doc: PreviewDoc, cx: &mut Context<Self>) {
        let (old, new) = (&self.doc.items, &doc.items);
        let same = |a: &Item, b: &Item| a.source_hash == b.source_hash && a.node == b.node;
        let prefix = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
        let max_suffix = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(max_suffix)
            .take_while(|(a, b)| same(a, b))
            .count();
        let old_range = prefix..old.len() - suffix;
        let new_count = new.len() - suffix - prefix;
        // An item in the changed range goes to the item at the same place
        // in the new range (or after it, if the new range is empty).
        let new_item = |item: usize| {
            if item < prefix {
                item
            } else if item >= old_range.end {
                item - old_range.end + prefix + new_count
            } else {
                prefix + (item - prefix).min(new_count.saturating_sub(1))
            }
        };
        let place = self.find_place_in(&doc, |_, item| Some(new_item(item)));
        self.selection = self.selection_in(&doc, |item| Some(new_item(item)));
        self.end_drag(cx);
        if !old_range.is_empty() || new_count > 0 {
            self.list.splice(old_range, new_count);
            // The new items have no hint yet.
            self.hinted_width.set(None);
        }
        self.doc = doc;
        self.find_place = place;
        self.last_scroll_top = self.list.logical_scroll_top();
        cx.emit(PreviewEvent::TextChanged);
        cx.notify();
    }

    /// The place that find goes on from ([`Self::find_place`]) in `new`, a
    /// newer version of the shown document. `new_item` gives the item in
    /// `new` of an item of the shown document, if there is one.
    fn find_place_in(
        &self,
        new: &PreviewDoc,
        new_item: impl FnOnce(&PreviewDoc, usize) -> Option<usize>,
    ) -> Option<usize> {
        let at = self.current_place()?;
        let mut mapped = None;
        let place = self.doc.text.place_in(at, &new.text, |item| {
            mapped = new_item(&self.doc, item);
            mapped.unwrap_or(item)
        })?;
        mapped.map(|_| place)
    }

    /// The selection in `new`, a newer version of the shown document: each
    /// end moved with its block ([`PreviewText::place_in`]). `new_item`
    /// gives the item in `new` of an item of the shown document, if there
    /// is one; without one the selection goes.
    fn selection_in(
        &self,
        new: &PreviewDoc,
        new_item: impl Fn(usize) -> Option<usize>,
    ) -> Option<Selection> {
        let selection = self.selection?;
        let place = |at: usize| {
            let mapped = Cell::new(true);
            let place = self.doc.text.place_in(at, &new.text, |item| {
                new_item(item).unwrap_or_else(|| {
                    mapped.set(false);
                    item
                })
            })?;
            mapped.get().then_some(place)
        };
        let moved = Selection {
            anchor: place(selection.anchor)?,
            head: place(selection.head)?,
        };
        // A selection of all the text (⌘A) stays all of it: also the new
        // blocks (review of #192).
        let old_len = self.doc.text.len();
        if old_len > 0 && selection.range() == (0..old_len) {
            let len = new.text.len();
            return Some(if selection.anchor <= selection.head {
                Selection {
                    anchor: 0,
                    head: len,
                }
            } else {
                Selection {
                    anchor: len,
                    head: 0,
                }
            });
        }
        Some(moved)
    }

    /// The selection (#166), in bytes of [`Self::find_text`].
    pub fn selection(&self) -> Option<Selection> {
        self.selection
    }

    /// Select the bytes `anchor` to `head` of [`Self::find_text`] (tests,
    /// and the view itself).
    pub fn set_selection(&mut self, anchor: usize, head: usize, cx: &mut Context<Self>) {
        let len = self.doc.text.len();
        self.selection = Some(Selection {
            anchor: anchor.min(len),
            head: head.min(len),
        });
        cx.notify();
    }

    /// The selected text as plain text (#166): what ⌘C copies. `None` if
    /// no text is selected, or if the selection gives no text (only the
    /// line break between two blocks, or only collapsed front matter), so
    /// ⌘C does not empty the clipboard and ⌘F keeps its query.
    pub fn selected_text(&self) -> Option<String> {
        let selection = self.selection.filter(|selection| !selection.is_empty())?;
        let text = plain_text(&self.doc, selection.range(), self.find_hidden());
        (!text.is_empty()).then_some(text)
    }

    /// ⌘C, Edit ▸ Copy: copy the selection as plain text (#166). The
    /// clipboard gets only text.
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// ⌘A, Edit ▸ Select All: select all the text of the preview, also of
    /// the blocks that are not drawn. From the right-click menu in a split
    /// mode, the preview takes the focus, so ⌘C copies it.
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.end_drag(cx);
        self.take_focus(window, cx);
        self.set_selection(0, self.doc.text.len(), cx);
    }

    /// The place in the text under `position`, from the last frame; a
    /// point above or below the view finds the nearest drawn text.
    fn place_at(&self, position: Point<Pixels>) -> Option<usize> {
        let view = self.list.viewport_bounds();
        let y = if view.size.height > Pixels::ZERO {
            position.y.clamp(view.top(), view.bottom())
        } else {
            position.y
        };
        hit::place_at(&self.hits.borrow(), point(position.x, y))
    }

    /// A press of the left button: start a selection (#166). One click
    /// puts the place, a double-click selects a word, a triple-click a
    /// paragraph; shift-click extends the selection. ⌘-click is for links
    /// (M-6): the selection does not change.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers.platform {
            return;
        }
        let Some(at) = self.place_at(event.position) else {
            self.selection = None;
            cx.notify();
            return;
        };
        let unit = Unit::from_clicks(event.click_count);
        let found = unit_at(&self.doc.text, at, unit);
        let (origin, selection) = match self.selection {
            Some(old) if event.modifiers.shift => {
                let head = if found.start < old.anchor {
                    found.start
                } else {
                    found.end
                };
                (
                    old.anchor..old.anchor,
                    Selection {
                        anchor: old.anchor,
                        head,
                    },
                )
            }
            _ => (
                found.clone(),
                Selection {
                    anchor: found.start,
                    head: found.end,
                },
            ),
        };
        self.selection = Some(selection);
        self.drag = Some(Drag {
            unit,
            origin,
            position: event.position,
        });
        if !selection.is_empty() {
            self.take_focus(window, cx);
        }
        cx.notify();
    }

    /// The mouse moved to `position` during a drag: the selection goes
    /// from the press to there, in whole units. Past the top or the bottom
    /// of the view, the view scrolls.
    fn drag_to(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.position = position;
        self.extend_drag(window, cx);
        if self.edge_distance().is_some() {
            if self.autoscroll.is_none() {
                self.autoscroll = Some(cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(AUTOSCROLL_INTERVAL).await;
                        let stepped =
                            this.update_in(cx, |this, window, cx| this.autoscroll_step(window, cx));
                        if stepped.is_err() {
                            break;
                        }
                    }
                }));
            }
        } else {
            self.autoscroll = None;
        }
    }

    /// Move the selection head to the place of the drag.
    fn extend_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.clone() else {
            return;
        };
        let Some(at) = self.place_at(drag.position) else {
            return;
        };
        let found = unit_at(&self.doc.text, at, drag.unit);
        let selection = if found.start < drag.origin.start {
            Selection {
                anchor: drag.origin.end,
                head: found.start,
            }
        } else {
            Selection {
                anchor: drag.origin.start,
                head: found.end.max(drag.origin.end),
            }
        };
        if self.selection != Some(selection) {
            self.selection = Some(selection);
            cx.notify();
        }
        if !selection.is_empty() {
            self.take_focus(window, cx);
        }
    }

    /// How far the drag is past the top (less than 0) or the bottom (more
    /// than 0) of the view, if it is past one.
    fn edge_distance(&self) -> Option<Pixels> {
        let drag = self.drag.as_ref()?;
        let view = self.list.viewport_bounds();
        let y = drag.position.y;
        if y < view.top() {
            Some(y - view.top())
        } else if y > view.bottom() {
            Some(y - view.bottom())
        } else {
            None
        }
    }

    /// One scroll step of a drag past the edge, then the selection goes to
    /// the text that came into view.
    fn autoscroll_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(distance) = self.edge_distance() else {
            return;
        };
        let line = self.text_line_height(cx);
        let step = distance.abs().clamp(line, line * AUTOSCROLL_MAX_LINES);
        self.list
            .scroll_by(if distance < Pixels::ZERO { -step } else { step });
        self.extend_drag(window, cx);
        cx.notify();
    }

    /// The drag ended (the button is up).
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
        self.autoscroll = None;
    }

    /// A selection started: the preview takes the focus, so ⌘C copies it,
    /// also in a split mode where a click does not take it (#166).
    fn take_focus(&self, window: &mut Window, cx: &mut App) {
        if !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// Where find goes on from in the shown text, if the find bar showed a
    /// place: the start of the current match, or the place kept over a new
    /// text.
    fn current_place(&self) -> Option<usize> {
        self.current_marks()
            .and_then(|find| Some(find.matches.get(find.current?)?.start))
            .or(self.find_place)
    }

    /// The text that find searches (E-8).
    pub fn find_text(&self) -> Arc<PreviewText> {
        self.doc.text.clone()
    }

    /// The bytes of [`Self::find_text`] that do not show: the front matter
    /// while it is collapsed (#81 OQ-3).
    pub fn find_hidden(&self) -> Option<Range<usize>> {
        self.doc
            .text
            .front_matter()
            .filter(|_| !self.front_matter_open)
    }

    /// Show the matches of the find bar: `matches` are bytes of `text`, and
    /// `current` is the index of the current match. The view does not
    /// scroll.
    pub fn set_find_marks(
        &mut self,
        text: Arc<PreviewText>,
        matches: Rc<[Range<usize>]>,
        current: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if Arc::ptr_eq(&text, &self.doc.text) {
            self.find_place = None;
        }
        self.find = Some(Rc::new(FindMarks {
            text,
            matches,
            current,
        }));
        cx.notify();
    }

    /// Make match `current` the current one. With `reveal`, the view
    /// scrolls to it if it is not fully in view.
    pub fn set_find_current(
        &mut self,
        current: Option<usize>,
        reveal: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(find) = &mut self.find {
            Rc::make_mut(find).current = current;
        }
        self.reveal = (reveal && current.is_some()).then(Reveal::default);
        self.forget_revealed_of_other_match();
        cx.notify();
    }

    /// Scroll to the current match again, if there is one (after a place
    /// that moved the view, open at match). Not a user scroll: no
    /// [`PreviewEvent::Scrolled`].
    pub fn reveal_current(&mut self, cx: &mut Context<Self>) {
        if self.find.as_ref().and_then(|find| find.current).is_some() {
            self.reveal = Some(Reveal {
                misses: 0,
                quiet: true,
            });
            self.forget_revealed_of_other_match();
            cx.notify();
        }
    }

    /// Remove the find marks (the find bar closed).
    pub fn clear_find(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        self.reveal = None;
        self.revealed = None;
        self.find_place = None;
        cx.notify();
    }

    /// The find marks, while the find bar searches this preview.
    pub fn find_marks(&self) -> Option<&FindMarks> {
        self.find.as_deref()
    }

    /// The marks, if they are for the text that the view shows: a scan of
    /// an older text is not drawn.
    fn current_marks(&self) -> Option<&Rc<FindMarks>> {
        self.find
            .as_ref()
            .filter(|find| Arc::ptr_eq(&find.text, &self.doc.text))
    }

    /// Where find goes on from (the cursor of the preview), in bytes of
    /// [`Self::find_text`]: the start of the current match (after an edit,
    /// its place in the new text), else the text of the block at the top
    /// of the view.
    pub fn find_position(&self) -> usize {
        self.current_place().unwrap_or_else(|| {
            self.doc
                .text
                .item_offset(self.list.logical_scroll_top().item_ix)
        })
    }

    /// The index in `matches` (bytes of [`Self::find_text`]) of the match
    /// that shows the source bytes `source`, if one does (#81 OQ-5).
    pub fn match_of_source(
        &self,
        source: &Range<usize>,
        matches: &[Range<usize>],
    ) -> Option<usize> {
        let shown = self.doc.text_of_source(source)?;
        match_at(matches, &shown)
    }

    /// The current match: the text it is in and its bytes.
    fn current_match(&self) -> Option<(Arc<PreviewText>, Range<usize>)> {
        let find = self.current_marks()?;
        let found = find.matches.get(find.current?)?;
        Some((find.text.clone(), found.clone()))
    }

    /// Whether the view is where the last scroll to the current match
    /// put it: the same match, and no scroll since. A search result that
    /// shows already then does not move the view (V1.0-09).
    pub fn shows_revealed_current(&self) -> bool {
        let Some(revealed) = &self.revealed else {
            return false;
        };
        self.current_match().is_some_and(|(text, range)| {
            Arc::ptr_eq(&revealed.text, &text) && revealed.range == range
        }) && self.list.logical_scroll_top() == revealed.top
            && self.list.viewport_bounds().size.width == revealed.width
    }

    /// The current match changed: the place of the last reveal is not
    /// its place. For the same match the record stays: a scroll since then
    /// (also one of a reveal that did not find the match) changes the
    /// scroll top, and [`Self::shows_revealed_current`] checks that.
    fn forget_revealed_of_other_match(&mut self) {
        let same = self.revealed.as_ref().is_some_and(|revealed| {
            self.current_match().is_some_and(|(text, range)| {
                Arc::ptr_eq(&revealed.text, &text) && revealed.range == range
            })
        });
        if !same {
            self.revealed = None;
        }
    }

    /// A scroll to the current match ended: remember where.
    fn reveal_ended(&mut self) {
        self.revealed = self.current_match().map(|(text, range)| Revealed {
            text,
            range,
            top: self.list.logical_scroll_top(),
            width: self.list.viewport_bounds().size.width,
        });
    }

    /// The item that holds the current match.
    fn current_match_item(&self) -> Option<usize> {
        let find = self.current_marks()?;
        let found = find.matches.get(find.current?)?;
        let piece = find.text.piece_at(found.start)?;
        Some(find.text.pieces()[piece].item)
    }

    /// Whether the view waits to scroll to the current match.
    pub fn reveal_pending(&self) -> bool {
        self.reveal.is_some()
    }

    /// One step of the scroll to the current match, after a frame. If the
    /// frame drew the match, scroll so that it is in view, with
    /// [`REVEAL_CONTEXT_LINES`] above it (no scroll if it was in view
    /// from the start). If not (its block is far from the view, and maybe
    /// not measured), put its block at the top and look again after the
    /// next frame.
    fn reveal_step(&mut self, cx: &mut Context<Self>) {
        let Some(mut reveal) = self.reveal.take() else {
            return;
        };
        let Some(item_ix) = self.current_match_item() else {
            return;
        };
        match self.reveal_point.take() {
            Some(RevealPoint { y, line_height }) => {
                let view = self.list.viewport_bounds();
                let in_view = y >= view.top() && y + line_height <= view.bottom();
                if in_view && reveal.misses == 0 {
                    self.reveal_ended();
                    return;
                }
                let Some(item) = self.list.bounds_for_item(item_ix) else {
                    // Above the top item: its top first.
                    if reveal.misses < MAX_REVEAL_MISSES {
                        reveal.misses += 1;
                        self.reveal_again(reveal, item_ix, cx);
                    }
                    return;
                };
                self.scroll_to_text_at(item_ix, item.top(), y, line_height);
                self.scrolled_by_reveal(reveal);
                self.reveal_ended();
                cx.notify();
            }
            None if reveal.misses < MAX_REVEAL_MISSES => {
                reveal.misses += 1;
                self.reveal_again(reveal, item_ix, cx);
            }
            None => tracing::debug!("the current match was not drawn: no scroll"),
        }
    }

    /// Scroll so that the text row at `y` (window coordinates of the last
    /// frame) of the item `item_ix`, whose top was at `item_top`, is in
    /// view with [`REVEAL_CONTEXT_LINES`] above it.
    fn scroll_to_text_at(
        &mut self,
        item_ix: usize,
        item_top: Pixels,
        y: Pixels,
        line_height: Pixels,
    ) {
        // Above the item top if the text is on its first lines: then into
        // the items before it.
        let offset = y - item_top - line_height * REVEAL_CONTEXT_LINES;
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: offset.max(px(0.)),
        });
        if offset < px(0.) {
            self.list.scroll_by(offset);
        }
    }

    /// Give the view the place of a search result (#191): the text of the
    /// source bytes `source` in view with [`REVEAL_CONTEXT_LINES`] above
    /// it, as [`Self::reveal_step`] puts it. The place comes from the text
    /// layouts that the last frame drew, so it is exact also in a block
    /// whose lines wrap to very different row counts, where the fraction
    /// of the block by source line is far off. Then the reveal after it
    /// finds the match in view and does not scroll. `false` (no scroll) if
    /// the last frame did not draw that text (a block far from the view)
    /// or drew another text: then the caller uses the fraction. Not a user
    /// scroll: it sends no [`PreviewEvent::Scrolled`].
    pub(crate) fn place_at_source(
        &mut self,
        source: &Range<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !Arc::ptr_eq(&self.hits_text, &self.doc.text) {
            return false;
        }
        let Some(shown) = self.doc.text_of_source(source) else {
            return false;
        };
        let text = &self.doc.text;
        let Some(item_ix) = text
            .piece_at(shown.start)
            .map(|piece| text.pieces()[piece].item)
        else {
            return false;
        };
        let place = self.hits.borrow().iter().find_map(|hit| {
            let local = shown.start.checked_sub(hit.range.start)?;
            hit.range.contains(&shown.start).then_some(())?;
            let point = hit.layout.position_for_index(local)?;
            Some((point.y, hit.layout.line_height()))
        });
        let (Some((y, line_height)), Some(item)) = (place, self.list.bounds_for_item(item_ix))
        else {
            return false;
        };
        self.scroll_to_text_at(item_ix, item.top(), y, line_height);
        self.last_scroll_top = self.list.logical_scroll_top();
        cx.notify();
        true
    }

    /// Put the block `item_ix` at the top and wait for the next frame.
    fn reveal_again(&mut self, reveal: Reveal, item_ix: usize, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
        self.scrolled_by_reveal(reveal);
        self.reveal = Some(reveal);
        cx.notify();
    }

    /// After a scroll of `reveal`: a quiet one is not a user scroll, so
    /// the next frame sends no [`PreviewEvent::Scrolled`].
    fn scrolled_by_reveal(&mut self, reveal: Reveal) {
        if reveal.quiet {
            self.last_scroll_top = self.list.logical_scroll_top();
        }
    }

    /// Whether a click gives the preview the focus (on by default).
    pub fn set_focus_on_click(&self, on: bool) {
        self.focus_on_click.set(on);
    }

    /// The file that the preview shows.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The preview model of the document.
    pub fn document(&self) -> &PreviewDoc {
        &self.doc
    }

    /// The scroll position: the item at the top and the offset in it.
    pub fn scroll_top(&self) -> ListOffset {
        self.list.logical_scroll_top()
    }

    /// Scroll to `top` (from [`Self::scroll_top`]), for example when a
    /// closed tab comes back (⌘⇧T). Works before the list is laid out. Not
    /// a user scroll: no scroll sync.
    pub fn set_scroll_top(&mut self, top: ListOffset, cx: &mut Context<Self>) {
        self.list.scroll_to(top);
        self.last_scroll_top = self.list.logical_scroll_top();
        cx.notify();
    }

    /// How far the list is scrolled from the top, in pixels, from the
    /// blocks that are measured (the scrollbar uses the same value).
    pub fn scroll_offset(&self) -> Pixels {
        -self.list.scroll_px_offset_for_scrollbar().y
    }

    /// How far the list can scroll: the content height minus the view
    /// height, from the blocks that are measured. The scrollbar uses it.
    pub fn max_scroll_offset(&self) -> gpui::Pixels {
        self.list.max_offset_for_scrollbar().y
    }

    /// Height of the item at `item_ix`, once it is measured. Items above the
    /// one at the top have no known height here.
    pub fn item_height(&self, item_ix: usize) -> Option<gpui::Pixels> {
        self.list
            .bounds_for_item(item_ix)
            .map(|bounds| bounds.size.height)
            .filter(|height| *height > px(0.))
    }

    /// The scroll position for scroll sync (E-3, TDD §9.2): the item at the
    /// top and how far into it the view is, from 0 (its top) to 1 (its
    /// end). `None` if the document has no items.
    pub fn scroll_fraction(&self) -> Option<(usize, f32)> {
        let top = self.list.logical_scroll_top();
        self.doc.items.get(top.item_ix)?;
        let fraction = self
            .item_height(top.item_ix)
            .map_or(0., |height| (top.offset_in_item / height).clamp(0., 1.));
        Some((top.item_ix, fraction))
    }

    /// Scroll so that the point at `fraction` (0 to 1) of the item at
    /// `item_ix` is at the top. If the item is not measured yet, its top is
    /// used.
    pub fn scroll_to_fraction(&mut self, item_ix: usize, fraction: f32, cx: &mut Context<Self>) {
        // First the top of the item, so that its height can be read: the
        // list gives heights only from the item at the top down.
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
        if let Some(height) = self.item_height(item_ix) {
            self.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: height * fraction.clamp(0., 1.),
            });
        }
        cx.notify();
    }

    /// [`Self::scroll_to_fraction`] to give the view its place after a mode
    /// change. Not a user scroll: it sends no [`PreviewEvent::Scrolled`].
    pub(crate) fn place_at_fraction(
        &mut self,
        item_ix: usize,
        fraction: f32,
        cx: &mut Context<Self>,
    ) {
        let top = self.list.logical_scroll_top();
        // The item is at the top but not measured since a list reset (a
        // zoom without `measure_all`): keep the offset in it, which
        // `set_zoom` scaled. Its top would be further off.
        if top.item_ix != item_ix || self.item_height(item_ix).is_some() {
            self.scroll_to_fraction(item_ix, fraction, cx);
        }
        self.last_scroll_top = self.list.logical_scroll_top();
    }

    /// ⌘↑ / Home (POL-09): scroll to the start of the document.
    fn scroll_to_top(&mut self, _: &ScrollToTop, _: &mut Window, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset::default());
        cx.notify();
    }

    /// ⌘↓ / End (POL-09): scroll to the end of the document.
    fn scroll_to_bottom(&mut self, _: &ScrollToBottom, _: &mut Window, cx: &mut Context<Self>) {
        self.list.scroll_to_end();
        cx.notify();
    }

    /// Page Up / ⇧Space (POL-09).
    fn scroll_page_up(&mut self, _: &ScrollPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-self.page_step(cx), cx);
    }

    /// Page Down / Space (POL-09).
    fn scroll_page_down(&mut self, _: &ScrollPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(self.page_step(cx), cx);
    }

    /// ↑ (POL-09).
    fn scroll_line_up(&mut self, _: &ScrollLineUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-self.line_step(cx), cx);
    }

    /// ↓ (POL-09).
    fn scroll_line_down(&mut self, _: &ScrollLineDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(self.line_step(cx), cx);
    }

    /// Scroll by `distance`; the list stops at the start and at the end.
    fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(distance);
        cx.notify();
    }

    /// The height of one line of body text, at the preview font size and
    /// zoom.
    fn text_line_height(&self, cx: &App) -> Pixels {
        let font_size = px(SettingsStore::global(cx).settings().preview.font_size);
        render::text_line_height(self.zoom.apply(font_size))
    }

    /// How far ↑ / ↓ scroll.
    fn line_step(&self, cx: &App) -> Pixels {
        self.text_line_height(cx) * LINE_SCROLL_LINES
    }

    /// How far a page key scrolls: the view height, less some lines that
    /// stay in view, so the reader keeps the place. At least one line step.
    fn page_step(&self, cx: &App) -> Pixels {
        let height = self.list.viewport_bounds().size.height;
        let overlap = self.text_line_height(cx) * PAGE_OVERLAP_LINES;
        (height - overlap).max(self.line_step(cx))
    }

    /// Scroll so that the item at `item_ix` is at the top.
    pub fn scroll_to_item(&mut self, item_ix: usize, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// Scroll to the heading with `anchor` (no `#`). GitHub anchors are
    /// lower case, so a link with capitals finds the heading too. Returns
    /// whether a heading was found.
    pub fn scroll_to_anchor(&mut self, anchor: &str, cx: &mut Context<Self>) -> bool {
        let found = self
            .doc
            .anchors
            .get(anchor)
            .or_else(|| self.doc.anchors.get(&anchor.to_lowercase()))
            .copied();
        if let Some(ix) = found {
            self.scroll_to_item(ix, cx);
        }
        found.is_some()
    }

    /// Whether the front matter box is open.
    pub fn front_matter_open(&self) -> bool {
        self.front_matter_open
    }

    /// Open or collapse the front matter box.
    pub fn toggle_front_matter(&mut self, cx: &mut Context<Self>) {
        self.front_matter_open = !self.front_matter_open;
        // The front matter is the first item, when there is one.
        self.list.remeasure_items(0..1);
        // Find leaves out collapsed front matter (#81 OQ-3).
        cx.emit(PreviewEvent::TextChanged);
        cx.notify();
    }

    /// Do what a ⌘-click on a link does (M-6).
    pub fn follow_link(&mut self, target: &LinkTarget, cx: &mut Context<Self>) {
        match target {
            LinkTarget::Url(url) => cx.open_url(url),
            LinkTarget::Heading(anchor) => {
                if !self.scroll_to_anchor(anchor, cx) {
                    tracing::info!("no heading for anchor {anchor:?}");
                }
            }
            LinkTarget::Footnote(label) => {
                if let Some(&ix) = self.doc.footnotes.get(label) {
                    self.scroll_to_item(ix, cx);
                }
            }
            LinkTarget::File { path, anchor } => {
                if self.path.as_deref() == Some(path.as_path()) {
                    if let Some(anchor) = anchor {
                        self.scroll_to_anchor(anchor, cx);
                    }
                } else if is_markdown(path) {
                    cx.emit(PreviewEvent::OpenFile {
                        path: path.clone(),
                        anchor: anchor.clone(),
                    });
                } else {
                    tracing::info!("link to a file that is not Markdown: {path:?}");
                }
            }
            LinkTarget::None => {}
        }
    }
}

/// Whether `path` has a Markdown file extension.
pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            MARKDOWN_EXTENSIONS
                .iter()
                .any(|md| md.eq_ignore_ascii_case(ext))
        })
}

impl Render for PreviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The list scrolls itself (wheel, scrollbar drag) and draws again;
        // compare with the last frame to tell the window.
        let scroll_top = self.list.logical_scroll_top();
        if scroll_top != self.last_scroll_top {
            self.last_scroll_top = scroll_top;
            cx.emit(PreviewEvent::Scrolled);
        }
        let view = cx.entity().downgrade();
        // The items of this frame give their text layouts again.
        self.hits.borrow_mut().clear();
        self.hits_text = self.doc.text.clone();
        let text = self.doc.text.clone();
        let selection = self.selection.map(|selection| selection.range());
        let hits = self.hits.clone();
        // While a drag selects, the view follows the mouse also out of its
        // bounds, until the button is up.
        let drag_listener = self.drag.is_some().then(|| {
            let view = view.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event({
                        let view = view.clone();
                        move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            // An error means that the view closed.
                            let _ = view.update(cx, |this, cx| {
                                if event.pressed_button == Some(MouseButton::Left) {
                                    this.drag_to(event.position, window, cx);
                                } else {
                                    this.end_drag(cx);
                                }
                            });
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                            let _ = view.update(cx, |this, cx| this.end_drag(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        let count = self.doc.items.len();
        let front_matter_open = self.front_matter_open;
        let zoom = self.zoom;
        let find = self.current_marks().cloned();
        // While a scroll to the current match waits, the renderer writes
        // where the match is, and an element after the list reads it.
        let reveal = self.reveal.map(|_| {
            self.reveal_point.set(None);
            self.reveal_point.clone()
        });
        let revealer = reveal.is_some().then(|| {
            let view = view.clone();
            canvas(
                move |_, window, cx| {
                    let view = view.clone();
                    window.defer(cx, move |_, cx| {
                        // An error means that the view closed.
                        let _ = view.update(cx, |this, cx| this.reveal_step(cx));
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        });
        // Without `measure_all`, give the items not measured yet their hint
        // after the list layout and before the scrollbar reads the content
        // height: in the same frame, also after gpui cleared the hints for
        // a new width. Only when the width changed: a hint costs a pass
        // over all items.
        let hint = self.height_hint.map(|height| {
            let list = self.list.clone();
            let hinted_width = self.hinted_width.clone();
            canvas(
                move |_, _, _| {
                    let width = list.viewport_bounds().size.width;
                    if hinted_width.get() != Some(width) {
                        list.clone().with_uniform_item_height(height);
                        hinted_width.set(Some(width));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        });
        let items = list(
            self.list.clone(),
            cx.processor(move |this, ix: usize, window, cx| {
                let mut ctx = render::Ctx::new(
                    view.clone(),
                    front_matter_open,
                    zoom,
                    this.code_pending.clone(),
                    this.images.clone(),
                    find.clone(),
                    reveal.clone(),
                    text.clone(),
                    selection.clone(),
                    hits.clone(),
                    cx,
                );
                match this.doc.items.get(ix) {
                    Some(item) => ctx.item(ix, count, &item.node, window, cx),
                    None => div().into_any_element(),
                }
            }),
        )
        .size_full();
        let theme = cx.theme();
        v_flex()
            .id("preview")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::scroll_to_top))
            .on_action(cx.listener(Self::scroll_to_bottom))
            .on_action(cx.listener(Self::scroll_page_up))
            .on_action(cx.listener(Self::scroll_page_down))
            .on_action(cx.listener(Self::scroll_line_up))
            .on_action(cx.listener(Self::scroll_line_down))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            // gpui focuses an element that tracks focus on a mouse down,
            // unless a listener prevents it; this one runs first. A press
            // that selects text takes the focus itself (#166).
            .on_mouse_down(MouseButton::Left, {
                let focus_on_click = self.focus_on_click.clone();
                move |_, window, _| {
                    if !focus_on_click.get() {
                        window.prevent_default();
                    }
                }
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .size_full()
            .bg(theme.background)
            .child(
                div()
                    .id("preview-list")
                    .debug_selector(|| "preview-list".into())
                    .flex_1()
                    .min_h_0()
                    .child(items)
                    .children(hint)
                    .children(revealer)
                    .children(drag_listener)
                    .vertical_scrollbar(&self.list),
            )
            // OQ-6 of #166: Copy and Select All on a right-click. They go
            // to the preview, also in a split mode where the editor keeps
            // the focus.
            .context_menu({
                let focus = self.focus_handle.clone();
                move |menu, _, _| {
                    menu.action_context(focus.clone())
                        .menu(strings::MENU_COPY, Box::new(Copy))
                        .menu(strings::MENU_SELECT_ALL, Box::new(SelectAll))
                }
            })
    }
}

/// The average of the estimated heights of the items of `doc` at `zoom`,
/// which must have at least one item.
fn average_item_height(doc: &PreviewDoc, zoom: Zoom, cx: &App) -> Pixels {
    let font_size = zoom.apply(px(SettingsStore::global(cx).settings().preview.font_size));
    let total: Pixels = doc
        .items
        .iter()
        .map(|item| render::estimated_item_height(item.lines.len() as u32, font_size))
        .sum();
    total / doc.items.len() as f32
}

/// Up to this many items, the preview measures all items on the first
/// frame (#67). About 12 ms at 4 µs per item (release build), inside one
/// frame (P-4). Documents of normal text have about 2,700 items per MB.
pub const MEASURE_ALL_MAX_ITEMS: usize = 3_000;

/// The item count above which the preview measures only the visible
/// items, instead of [`MEASURE_ALL_MAX_ITEMS`]. For tests and
/// measurements: the app does not set it. A preview reads it at each new
/// document.
#[derive(Clone, Copy, Debug)]
pub struct MeasureAllLimit(pub usize);

impl gpui::Global for MeasureAllLimit {}

/// A list state for the preview, with `measure_all` or with only the
/// visible items measured.
fn new_list_state(measure_all: bool) -> ListState {
    let state = ListState::new(0, ListAlignment::Top, px(layout::PREVIEW_OVERDRAW));
    if measure_all {
        state.measure_all()
    } else {
        state
    }
}
