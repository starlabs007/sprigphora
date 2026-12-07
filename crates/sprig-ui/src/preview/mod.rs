//! The preview: our own Markdown renderer (C-3, TDD §9.1).
//!
//! [`PreviewView`] shows a [`PreviewDoc`] in a gpui `list()`: virtual, with
//! variable item heights, so only the visible blocks are laid out (P-4).
//! One list item is one top-level block. The view only reads: it never
//! writes to disk (F-11).

mod load;
mod model;
mod render;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ListAlignment, ListOffset, ListState, ParentElement as _, Pixels, Render, RenderImage,
    SharedString, Styled as _, Subscription, Window, canvas, div, list,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, scroll::ScrollableElement as _, v_flex};

pub use load::{LoadedFile, load_file, parse_preview, read_only_notice};
pub use model::{
    ImageRef, ImageSource, Item, Link, LinkTarget, ListItem, MARKDOWN_EXTENSIONS,
    MAX_REMOTE_IMAGES, Marker, Node, PreviewDoc, RichText, Segment, Span,
};
pub use render::{IMAGE_PLACEHOLDER_SELECTOR, IMAGE_SELECTOR};

use crate::{
    images::{self, ImageKey},
    layout,
    settings::SettingsStore,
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
}

/// The rendered preview of one document (Read mode, E-1).
pub struct PreviewView {
    path: Option<PathBuf>,
    doc: PreviewDoc,
    /// A notice above the preview, for example "read-only" (F-10, C-5).
    notice: Option<SharedString>,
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
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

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
            notice: None,
            list: new_list_state(true),
            measures_all: true,
            height_hint: None,
            hinted_width: Rc::default(),
            last_scroll_top: ListOffset::default(),
            front_matter_open: true,
            zoom: Zoom::default(),
            code_pending: crate::code::Pending::default(),
            images: Rc::default(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Show `doc`, the preview of the file at `path`, with an optional
    /// notice above it.
    ///
    /// A new version of the same file keeps the scroll anchor: the block at
    /// the top of the view and the offset in it, so the view does not jump
    /// (TDD §9.1). Block ids are new in each parse, so the block is found
    /// again by its source text, near its old line
    /// ([`PreviewDoc::find_item`]). Another file starts at the top.
    pub fn set_document(
        &mut self,
        path: PathBuf,
        doc: PreviewDoc,
        notice: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let same_file = self.path.as_deref() == Some(path.as_path());
        let top = self.list.logical_scroll_top();
        let top_item = self.doc.items.get(top.item_ix);
        let anchor = top_item
            .filter(|_| same_file)
            .map(|item| doc.find_item(item));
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
        self.notice = notice;
        self.last_scroll_top = self.list.logical_scroll_top();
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
        if !old_range.is_empty() || new_count > 0 {
            self.list.splice(old_range, new_count);
            // The new items have no hint yet.
            self.hinted_width.set(None);
        }
        self.doc = doc;
        self.last_scroll_top = self.list.logical_scroll_top();
        cx.notify();
    }

    /// The file that the preview shows.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The preview model of the document.
    pub fn document(&self) -> &PreviewDoc {
        &self.doc
    }

    /// The notice above the preview, if there is one.
    pub fn notice(&self) -> Option<&SharedString> {
        self.notice.as_ref()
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
        let count = self.doc.items.len();
        let front_matter_open = self.front_matter_open;
        let zoom = self.zoom;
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
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(theme.background)
            .when_some(self.notice.clone(), |this, notice| {
                this.child(
                    div()
                        .id("preview-notice")
                        .debug_selector(|| "preview-notice".into())
                        .w_full()
                        .px(px(layout::BAR_PADDING_X))
                        .py(px(layout::BAR_GAP))
                        .bg(theme.warning.opacity(NOTICE_BACKGROUND_OPACITY))
                        .border_b_1()
                        .border_color(theme.border)
                        .text_color(theme.foreground)
                        .child(notice),
                )
            })
            .child(
                div()
                    .id("preview-list")
                    .debug_selector(|| "preview-list".into())
                    .flex_1()
                    .min_h_0()
                    .child(items)
                    .children(hint)
                    .vertical_scrollbar(&self.list),
            )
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

/// How strong the warning color is behind the notice text: light enough
/// that the text stays easy to read in both themes.
const NOTICE_BACKGROUND_OPACITY: f32 = 0.15;
