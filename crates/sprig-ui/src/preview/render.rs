//! gpui elements for the preview model (TDD §9.1).
//!
//! Sizes that scale with the text are in em: a multiple of the preview font
//! size of the settings. The values follow the GitHub Markdown style, so a
//! document looks as the user knows it from GitHub.

use std::{cell::RefCell, ops::Range, path::Path, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FontWeight, HighlightStyle, Hsla,
    InteractiveElement as _, InteractiveText, IntoElement, MouseButton, ParentElement as _, Pixels,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, StyledText,
    WeakEntity, Window, canvas, div, img, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    ActiveTheme as _, Icon, h_flex, highlighter::HighlightTheme, tooltip::Tooltip, v_flex,
};
use gpui_kit::assets::IconName;
use sprig_markdown::{AlertKind, Align, FrontMatterKind};
use sprig_theme::{MdToken, Theme};

use super::{
    PreviewView, ViewImages,
    hit::{HitPiece, Hits},
    marks::{FindMarks, MarkStyles, RevealCell, RevealPoint, merge},
    model::{ImageRef, ImageSource, LinkTarget, ListItem, Marker, Node, RichText, Segment},
    text::{PreviewText, table_columns},
};
use crate::{
    assets::icons,
    code::{self, CodeKey, Pending},
    images::{self, ImageKey, ImageState},
    layout,
    settings::SettingsStore,
    strings,
    theme::ThemeStore,
    zoom::Zoom,
};

/// Line height of text, as a multiple of the font size (GitHub: 1.5).
const LINE_HEIGHT: f32 = 1.5;
/// Space between blocks (GitHub: 16 px at 16 px text).
const BLOCK_GAP_EM: f32 = 1.;
/// Space between the items of a list.
const LIST_ITEM_GAP_EM: f32 = 0.25;
/// Width of the marker column of a list item (GitHub list indent: 2em).
const LIST_MARKER_WIDTH_EM: f32 = 2.;
/// Space between a list marker and the item text.
const LIST_MARKER_GAP_EM: f32 = 0.4;
/// Font size of headings 1 to 6 (GitHub: 2, 1.5, 1.25, 1, 0.875, 0.85).
const HEADING_SIZE_EM: [f32; 6] = [2., 1.5, 1.25, 1., 0.875, 0.85];
/// Line height of headings (GitHub: 1.25).
const HEADING_LINE_HEIGHT: f32 = 1.25;
/// Space under the text of headings 1 and 2, above their line.
const HEADING_RULE_GAP_EM: f32 = 0.3;
/// Font size of code (GitHub: 85 %).
const CODE_SIZE_EM: f32 = 0.85;
/// Space inside a code block, the front matter box and an alert.
const BOX_PADDING_EM: f32 = 1.;
/// Font size of the language label of a code block, in the code font size.
const CODE_LABEL_SIZE_EM: f32 = 0.75;
/// Space from the top and right edge of a code block to its label and copy
/// button. Less than [`BOX_PADDING_EM`], so the label sits in the padding.
const CODE_LABEL_INSET_EM: f32 = 0.25;
/// Group name of a code block, for its copy button that shows on hover. The
/// innermost group of this name is the one under the mouse.
const CODE_GROUP: &str = "code-block";
/// Space inside a table cell, left and right (GitHub: 13 px at 16 px).
const CELL_PADDING_X_EM: f32 = 0.8;
/// Space inside a table cell, above and below (GitHub: 6 px at 16 px).
const CELL_PADDING_Y_EM: f32 = 0.4;
/// Height of a thematic break (GitHub: 0.25em).
const RULE_HEIGHT_EM: f32 = 0.25;
/// Size of icons (alerts, task markers, the front matter chevron).
const ICON_SIZE_EM: f32 = 1.;
/// Space between an icon and its label.
const ICON_GAP_EM: f32 = 0.5;

/// The height of one line of body text at `font_size`.
pub fn text_line_height(font_size: Pixels) -> Pixels {
    font_size * LINE_HEIGHT
}

/// The estimated height of an item with `lines` source lines, before it is
/// measured (#67): one line of text for each source line, and the space
/// under the block. Line wraps, heading sizes and box padding are not in
/// the estimate.
pub(super) fn estimated_item_height(lines: u32, font_size: Pixels) -> Pixels {
    font_size * (lines as f32 * LINE_HEIGHT + BLOCK_GAP_EM)
}

/// Bullet glyphs by list depth; deeper lists use them again from the start.
/// Not UI text: the glyphs are the same in every language.
const BULLETS: [&str; 3] = ["•", "◦", "▪"];

/// The values that a frame of the preview needs: the theme, the fonts and
/// the sizes of the settings, and the view for link clicks.
pub(super) struct Ctx {
    view: WeakEntity<PreviewView>,
    theme: Arc<Theme>,
    font: SharedString,
    mono: SharedString,
    size: Pixels,
    content_width: Pixels,
    foreground: Hsla,
    muted: Hsla,
    muted_background: Hsla,
    border: Hsla,
    head_background: Hsla,
    front_matter_open: bool,
    /// Code colors (M-8): the gpui-component form of the theme, and the
    /// fences that the view has asked colors for.
    code_theme: Arc<HighlightTheme>,
    code_pending: Pending,
    /// The images of the view (M-5).
    images: Rc<RefCell<ViewImages>>,
    /// Whether `preview.block_remote_images` is on.
    block_remote_images: bool,
    /// The list item that is being made, to update it when its image is
    /// ready.
    item_ix: usize,
    /// Counts the ids of text elements in one list item.
    next_id: u64,
    /// The find marks (E-8), if the find bar searches this preview.
    find: Option<Rc<FindMarks>>,
    mark_styles: MarkStyles,
    /// Set while the view waits to scroll to the current match: the
    /// renderer writes where the match is.
    reveal: Option<RevealCell>,
    /// Counts the pieces of one list item, in the order of
    /// [`super::text::for_each_piece`].
    next_piece: usize,
    /// The text model of the shown document.
    text: Arc<PreviewText>,
    /// The selected bytes of `text` (#166), if any.
    selection: Option<Range<usize>>,
    /// The style of selected text: the theme selection color.
    selection_style: HighlightStyle,
    /// The text layouts that the frame draws, for hit-testing (#166).
    hits: Hits,
    /// The text layouts of the list item that is being made, with the
    /// bytes of their pieces.
    item_hits: Vec<HitPiece>,
}

/// The text runs of one piece: its own style runs, then the find marks on
/// top.
struct PieceRuns {
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    /// The bytes of the current match in the piece, if it is in it.
    current: Option<Range<usize>>,
    /// The bytes of the piece in the text model.
    range: Option<Range<usize>>,
}

impl Ctx {
    #[allow(clippy::too_many_arguments)] // The values of one frame, from one call site.
    pub(super) fn new(
        view: WeakEntity<PreviewView>,
        front_matter_open: bool,
        zoom: Zoom,
        code_pending: Pending,
        images: Rc<RefCell<ViewImages>>,
        find: Option<Rc<FindMarks>>,
        reveal: Option<RevealCell>,
        text: Arc<PreviewText>,
        selection: Option<Range<usize>>,
        hits: Hits,
        cx: &App,
    ) -> Self {
        let settings = SettingsStore::global(cx);
        let ui = cx.theme();
        Self {
            view,
            theme: ThemeStore::global(cx).theme().clone(),
            font: settings.fonts().preview.clone(),
            mono: settings.fonts().editor.clone(),
            size: zoom.apply(px(settings.settings().preview.font_size)),
            content_width: px(settings.settings().preview.content_width),
            foreground: ui.foreground,
            muted: ui.muted_foreground,
            muted_background: ui.muted,
            border: ui.border,
            head_background: ui.table_head,
            front_matter_open,
            code_theme: ui.highlight_theme.clone(),
            code_pending,
            images,
            block_remote_images: settings.settings().preview.block_remote_images,
            item_ix: 0,
            next_id: 0,
            find,
            mark_styles: MarkStyles::new(ui.warning, ui.background),
            reveal,
            next_piece: 0,
            text,
            selection: selection.filter(|range| !range.is_empty()),
            selection_style: HighlightStyle {
                background_color: Some(ui.selection),
                ..HighlightStyle::default()
            },
            hits,
            item_hits: Vec::new(),
        }
    }

    /// The next piece of the item, with the text `text`: `runs` (in order,
    /// with no overlap) with the find marks of the piece on top, and the
    /// selection on top of them.
    fn piece(&mut self, text: &str, runs: &[(Range<usize>, HighlightStyle)]) -> PieceRuns {
        let n = self.next_piece;
        self.next_piece += 1;
        let range = self.text.piece_range(self.item_ix, n);
        if let Some(range) = &range {
            debug_assert_eq!(
                range.len(),
                text.len(),
                "piece {n} of item {} is not the piece of the text model",
                self.item_ix
            );
        }
        // The find marks are for the text that the view shows (the view
        // checks it), so the piece has the same bytes in both.
        let marks = self.find.as_ref().and_then(|find| {
            let range = find.text.piece_range(self.item_ix, n)?;
            Some(find.for_piece(&range, self.mark_styles))
        });
        let (mut highlights, current) = match marks {
            Some((marks, current)) => (merge(runs, &marks), current),
            None => (runs.to_vec(), None),
        };
        if let (Some(selected), Some(piece)) = (&self.selection, &range) {
            let start = selected.start.max(piece.start);
            let end = selected.end.min(piece.end);
            if start < end {
                let local = start - piece.start..end - piece.start;
                highlights = merge(&highlights, &[(local, self.selection_style)]);
                // The current match shows over the selection, so the user
                // sees where find is (review of #192).
                if let Some(current) = &current {
                    highlights = merge(
                        &highlights,
                        &[(current.clone(), self.mark_styles.current())],
                    );
                }
            }
        }
        PieceRuns {
            highlights,
            current,
            range,
        }
    }

    /// Keep the layout of the piece with the bytes `range`, for
    /// hit-testing once it is drawn.
    fn hit_piece(&mut self, range: Option<Range<usize>>, layout: &gpui::TextLayout) {
        if let Some(range) = range {
            self.item_hits.push(HitPiece {
                range,
                layout: layout.clone(),
            });
        }
    }

    /// `element`, the text `layout` of a piece. If the view waits to
    /// scroll to the current match and it is at `current` in the piece,
    /// an empty element after it writes where the match is: its prepaint
    /// runs after the text has its place.
    fn with_reveal(
        &self,
        element: AnyElement,
        layout: gpui::TextLayout,
        current: Option<Range<usize>>,
    ) -> AnyElement {
        let (Some(cell), Some(current)) = (self.reveal.clone(), current) else {
            return element;
        };
        div()
            .relative()
            .child(element)
            .child(
                canvas(
                    move |_, _, _| {
                        if let Some(point) = layout.position_for_index(current.start) {
                            cell.set(Some(RevealPoint {
                                y: point.y,
                                line_height: layout.line_height(),
                            }));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
            .into_any_element()
    }

    fn em(&self, em: f32) -> Pixels {
        self.size * em
    }

    fn id(&mut self, name: &'static str) -> ElementId {
        self.next_id += 1;
        ElementId::NamedInteger(name.into(), self.next_id)
    }

    fn token(&self, token: MdToken) -> HighlightStyle {
        crate::theme::highlight_style(self.theme.markdown(token))
    }

    fn token_fg(&self, token: MdToken) -> Hsla {
        self.token(token).color.unwrap_or(self.foreground)
    }

    fn alert_color(&self, kind: AlertKind, cx: &App) -> Hsla {
        let ui = cx.theme();
        match kind {
            AlertKind::Note => ui.blue,
            AlertKind::Tip => ui.green,
            AlertKind::Important => ui.magenta,
            AlertKind::Warning => ui.yellow,
            AlertKind::Caution => ui.red,
        }
    }

    /// One list item of the preview: the item content, centered, at most
    /// the content width wide.
    pub(super) fn item(
        &mut self,
        ix: usize,
        count: usize,
        node: &Node,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.next_id = 0;
        self.next_piece = 0;
        self.item_ix = ix;
        self.item_hits.clear();
        let content = self.node(node, window, cx);
        // The text layouts have their place after the content prepaint: an
        // element after the content gives them to the view then. An item
        // that is only measured has no prepaint, so it gives none.
        let item_hits = std::mem::take(&mut self.item_hits);
        let hits = self.hits.clone();
        let register = canvas(
            move |_, _, _| hits.borrow_mut().extend(item_hits),
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        let pad_y = px(layout::PREVIEW_PADDING_Y);
        div()
            .id(("preview-item", ix))
            .w_full()
            .flex()
            .justify_center()
            .px(px(layout::PREVIEW_PADDING_X))
            .when(ix == 0, |this| this.pt(pad_y))
            .pb(if ix + 1 == count {
                pad_y
            } else {
                self.em(BLOCK_GAP_EM)
            })
            .child(
                v_flex()
                    .debug_selector(move || format!("preview-block-{ix}"))
                    .w_full()
                    .max_w(self.content_width)
                    .min_w_0()
                    .font_family(self.font.clone())
                    .text_size(self.size)
                    .line_height(relative(LINE_HEIGHT))
                    .text_color(self.foreground)
                    .cursor_text()
                    .child(content),
            )
            .child(register)
            .into_any_element()
    }

    fn node(&mut self, node: &Node, window: &mut Window, cx: &mut App) -> AnyElement {
        match node {
            Node::FrontMatter { kind, text, .. } => self.front_matter(*kind, text),
            Node::Heading { level, text } => self.heading(*level, text),
            Node::Paragraph(segments) => self.paragraph(segments, cx),
            Node::Code { lang, code, .. } => self.code(lang.as_deref(), code, cx),
            Node::List(items) => self.list(items, window, cx),
            Node::Quote { alert, children } => self.quote(*alert, children, window, cx),
            Node::Table { align, head, rows } => self.table(align, head, rows),
            Node::Html { html, .. } => self.html(html),
            Node::FootnoteDef { label, children } => self.footnote(label, children, window, cx),
            Node::Rule => div()
                .w_full()
                .h(self.em(RULE_HEIGHT_EM))
                .bg(self.border)
                .into_any_element(),
        }
    }

    /// Blocks under each other, with the block gap between them.
    fn blocks(&mut self, nodes: &[Node], window: &mut Window, cx: &mut App) -> gpui::Div {
        let gap = self.em(BLOCK_GAP_EM);
        v_flex()
            .w_full()
            .min_w_0()
            .gap(gap)
            .children(nodes.iter().map(|node| self.node(node, window, cx)))
    }

    /// Text with inline styles. `base` styles all of it (for example a
    /// heading token); the spans go on top. Links react to ⌘-click (M-6).
    fn rich_text(&mut self, text: &RichText, base: Option<MdToken>) -> AnyElement {
        let base_style = base.map(|token| self.token(token));
        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut fonts: Vec<(Range<usize>, SharedString)> = Vec::new();
        let mut at = 0;
        for span in &text.spans {
            if let Some(style) = base_style
                && at < span.range.start
            {
                highlights.push((at..span.range.start, style));
            }
            let style = span
                .tokens
                .iter()
                .fold(base_style.unwrap_or_default(), |style, token| {
                    style.highlight(self.token(*token))
                });
            highlights.push((span.range.clone(), style));
            if span
                .tokens
                .iter()
                .any(|t| matches!(t, MdToken::CodeInline | MdToken::Html))
            {
                fonts.push((span.range.clone(), self.mono.clone()));
            }
            at = span.range.end;
        }
        if let Some(style) = base_style
            && at < text.text.len()
        {
            highlights.push((at..text.text.len(), style));
        }
        let PieceRuns {
            highlights,
            current,
            range,
        } = self.piece(&text.text, &highlights);
        let styled = StyledText::new(SharedString::from(text.text.clone()))
            .with_highlights(highlights)
            .with_font_family_overrides(fonts);
        let layout = styled.layout().clone();
        self.hit_piece(range, &layout);
        if text.links.is_empty() {
            return self.with_reveal(styled.into_any_element(), layout, current);
        }
        let ranges = text.links.iter().map(|l| l.range.clone()).collect();
        let targets: Vec<LinkTarget> = text.links.iter().map(|l| l.target.clone()).collect();
        let view = self.view.clone();
        let element = InteractiveText::new(self.id("text"), styled)
            .on_click(ranges, move |ix, window, cx| {
                if let Some(target) = targets.get(ix) {
                    follow_on_command_click(&view, target, window, cx);
                }
            })
            .into_any_element();
        self.with_reveal(element, layout, current)
    }

    /// Plain text of one piece, with the find marks.
    fn plain_piece(&mut self, text: &str) -> AnyElement {
        let PieceRuns {
            highlights,
            current,
            range,
        } = self.piece(text, &[]);
        let styled =
            StyledText::new(SharedString::from(text.to_owned())).with_highlights(highlights);
        let layout = styled.layout().clone();
        self.hit_piece(range, &layout);
        self.with_reveal(styled.into_any_element(), layout, current)
    }

    fn heading(&mut self, level: u8, text: &RichText) -> AnyElement {
        let ix = usize::from(level.clamp(1, 6) - 1);
        let token = [
            MdToken::Heading1Text,
            MdToken::Heading2Text,
            MdToken::Heading3Text,
            MdToken::Heading4Text,
            MdToken::Heading5Text,
            MdToken::Heading6Text,
        ][ix];
        let size = self.em(HEADING_SIZE_EM[ix]);
        let ruled = level <= 2;
        let element = self.rich_text(text, Some(token));
        div()
            .w_full()
            .text_size(size)
            .line_height(relative(HEADING_LINE_HEIGHT))
            .when(ruled, |this| {
                this.pb(self.em(HEADING_RULE_GAP_EM))
                    .border_b(px(layout::PREVIEW_BORDER_WIDTH))
                    .border_color(self.border)
            })
            .child(element)
            .into_any_element()
    }

    fn paragraph(&mut self, segments: &[Segment], cx: &mut App) -> AnyElement {
        let gap = self.em(LIST_ITEM_GAP_EM);
        let mut out = v_flex().w_full().min_w_0().gap(gap);
        for segment in segments {
            out = match segment {
                Segment::Text(text) => out.child(self.rich_text(text, None)),
                Segment::Image(image) => out.child(self.image(image, cx)),
            };
        }
        out.into_any_element()
    }

    /// An image (M-5): the decoded image when it is ready, else a
    /// placeholder with the alt text and the reason.
    fn image(&mut self, image: &ImageRef, cx: &mut App) -> AnyElement {
        let alt = alt_or_default(&image.alt);
        let placeholder = |this: &Self, label: String| {
            div()
                .debug_selector(|| IMAGE_PLACEHOLDER_SELECTOR.into())
                .child(this.image_placeholder(label).render())
                .into_any_element()
        };
        let shown = |source: gpui::ImageSource| {
            div()
                .debug_selector(|| IMAGE_SELECTOR.into())
                .child(img(source).max_w_full())
                .into_any_element()
        };
        let element = match &image.source {
            // SVG: gpui draws it, as in M0. Only local files: remote SVG
            // does not load (#59).
            ImageSource::Local(path) if is_svg(path) => {
                let fallback = self.image_placeholder(alt.to_owned());
                div()
                    .debug_selector(|| IMAGE_SELECTOR.into())
                    .child(
                        img(path.clone())
                            .max_w_full()
                            .with_fallback(move || fallback.clone().render()),
                    )
                    .into_any_element()
            }
            ImageSource::Local(path) => match self.image_state(ImageKey::Local(path.clone()), cx) {
                ImageState::Ready(image) => shown(image.into()),
                ImageState::Loading | ImageState::Failed => placeholder(self, alt.to_owned()),
            },
            ImageSource::Remote(_) if self.block_remote_images => {
                placeholder(self, strings::image_remote_blocked(alt))
            }
            ImageSource::Remote(url) => match self.image_state(ImageKey::Remote(url.clone()), cx) {
                ImageState::Ready(image) => shown(image.into()),
                ImageState::Loading => placeholder(self, alt.to_owned()),
                ImageState::Failed => placeholder(self, strings::image_remote(alt)),
            },
            ImageSource::RemoteOverLimit(_) => {
                placeholder(self, strings::image_remote_over_limit(alt))
            }
            ImageSource::Unsupported(_) => placeholder(self, alt.to_owned()),
        };
        let Some(target) = image.link.clone() else {
            return element;
        };
        let view = self.view.clone();
        div()
            .id(self.id("image-link"))
            .child(element)
            .on_click(move |_, window, cx| follow_on_command_click(&view, &target, window, cx))
            .into_any_element()
    }

    /// The state of the image `key`: from the view if it holds the image,
    /// else from the store (which starts the load if needed).
    fn image_state(&self, key: ImageKey, cx: &mut App) -> ImageState {
        let mut view_images = self.images.borrow_mut();
        if let Some(image) = view_images.held.get(&key) {
            return ImageState::Ready(image.clone());
        }
        let state = images::image(&key, (self.view.clone(), self.item_ix), cx);
        if let ImageState::Ready(image) = &state {
            view_images.held.insert(key.clone(), image.clone());
        }
        view_images.asked.insert(key);
        state
    }

    fn image_placeholder(&self, label: String) -> Placeholder {
        Placeholder {
            label: label.into(),
            color: self.token_fg(MdToken::ImageAlt),
            background: self.muted_background,
            icon_size: self.em(ICON_SIZE_EM),
            gap: self.em(ICON_GAP_EM),
            padding: self.em(CELL_PADDING_Y_EM),
        }
    }

    /// A box with a background (code blocks, HTML, front matter).
    fn code_box(&self) -> gpui::Div {
        let background = self
            .theme
            .markdown(MdToken::CodeBlock)
            .bg
            .map(crate::theme::hsla)
            .unwrap_or(self.muted_background);
        v_flex()
            .w_full()
            .min_w_0()
            .bg(background)
            .rounded(px(layout::PREVIEW_CORNER_RADIUS))
            .p(self.em(BOX_PADDING_EM))
            .font_family(self.mono.clone())
            .text_size(self.em(CODE_SIZE_EM))
    }

    /// Source text in a box, with one token style. Long lines scroll to
    /// the side, as on GitHub.
    fn source_box(&mut self, text: &str, token: MdToken) -> AnyElement {
        let id = self.id("source");
        let content = self.plain_piece(text);
        self.code_box()
            .text_color(self.token_fg(token))
            .child(
                div()
                    .id(id)
                    .w_full()
                    .overflow_x_scroll()
                    .whitespace_nowrap()
                    .child(content),
            )
            .into_any_element()
    }

    /// A code block (M-8): colored by its language when the colors are
    /// ready (else plain, and they are made in the background), with the
    /// language name and a copy button at the top right. Both are on top of
    /// the box, in its padding, so they do not change its height.
    fn code(&mut self, lang: Option<&str>, code: &str, cx: &mut App) -> AnyElement {
        let id = self.id("code");
        let copy_id = self.id("code-copy");
        let runs = lang
            .and_then(code::fence_language)
            .and_then(|language| self.code_runs(language, code, cx));
        let runs: Vec<(Range<usize>, HighlightStyle)> = runs
            .map(|runs| runs.iter().cloned().collect())
            .unwrap_or_default();
        let PieceRuns {
            highlights,
            current,
            range,
        } = self.piece(code, &runs);
        let styled =
            StyledText::new(SharedString::from(code.to_owned())).with_highlights(highlights);
        let layout = styled.layout().clone();
        self.hit_piece(range, &layout);
        let styled = self.with_reveal(styled.into_any_element(), layout, current);
        let copied = code.to_owned();
        let copy = div()
            .id(copy_id)
            .debug_selector(|| "code-copy".into())
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .text_color(self.muted)
            .child(Icon::new(icons::COPY).size(self.em(ICON_SIZE_EM)))
            .tooltip(|window, cx| Tooltip::new(strings::COPY_CODE).build(window, cx))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            })
            // A press on the button is not a text press (#166).
            .on_mouse_down(MouseButton::Left, stop_press)
            .invisible()
            .group_hover(CODE_GROUP, |style| style.visible());
        let corner = h_flex()
            .absolute()
            .top(self.em(CODE_LABEL_INSET_EM))
            .right(self.em(CODE_LABEL_INSET_EM))
            .gap(self.em(LIST_ITEM_GAP_EM))
            .items_center()
            .font_family(self.font.clone())
            .text_size(self.em(CODE_SIZE_EM * CODE_LABEL_SIZE_EM))
            .text_color(self.muted)
            .when_some(lang, |this, lang| {
                this.child(
                    div()
                        .debug_selector(|| "code-language".into())
                        .child(SharedString::from(lang.to_owned())),
                )
            })
            .child(copy);
        self.code_box()
            .relative()
            .group(CODE_GROUP)
            .text_color(self.token_fg(MdToken::CodeBlock))
            .child(
                div()
                    .id(id)
                    .w_full()
                    .overflow_x_scroll()
                    .whitespace_nowrap()
                    .child(styled),
            )
            .child(corner)
            .into_any_element()
    }

    /// The color runs of `code` in `language`, if they are ready. Else the
    /// view asks for them, and draws again when they are.
    ///
    /// The editor colors the fence content with its last line break, and
    /// the preview model has the code without it: the key has it again, so
    /// both views share one result.
    fn code_runs(
        &self,
        language: &'static str,
        code: &str,
        cx: &mut App,
    ) -> Option<code::CodeRuns> {
        let key = CodeKey::new(language, [code, "\n"], &self.code_theme);
        if let Some(runs) = code::cached(&key) {
            return Some(runs);
        }
        let view = self.view.clone();
        code::request(
            key,
            format!("{code}\n"),
            self.code_theme.clone(),
            &self.code_pending,
            &cx.to_async(),
            move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            },
        );
        None
    }

    fn html(&mut self, html: &str) -> AnyElement {
        self.source_box(html, MdToken::Html)
    }

    fn front_matter(&mut self, kind: FrontMatterKind, text: &str) -> AnyElement {
        let open = self.front_matter_open;
        let language = match kind {
            FrontMatterKind::Yaml => strings::FRONT_MATTER_YAML,
            FrontMatterKind::Toml => strings::FRONT_MATTER_TOML,
        };
        let color = self.token_fg(MdToken::FrontMatter);
        // A piece also when it is collapsed: the pieces after it keep
        // their numbers.
        let content = self.plain_piece(text.trim_end_matches('\n'));
        if !open {
            // Not drawn: no layout to hit-test (it would have no place).
            self.item_hits.pop();
        }
        let view = self.view.clone();
        let header = h_flex()
            .id("front-matter-header")
            .debug_selector(|| "front-matter-header".into())
            .gap(self.em(ICON_GAP_EM))
            .cursor_pointer()
            .font_family(self.font.clone())
            .text_color(self.muted)
            .child(
                Icon::new(if open {
                    icons::EXPANDED
                } else {
                    icons::COLLAPSED
                })
                .size(self.em(ICON_SIZE_EM)),
            )
            .child(strings::front_matter_title(language))
            .on_click(move |_, _, cx| {
                view.update(cx, |view, cx| view.toggle_front_matter(cx))
                    .ok();
            })
            // A press on the header is not a text press (#166).
            .on_mouse_down(MouseButton::Left, stop_press);
        self.code_box()
            .gap(self.em(LIST_ITEM_GAP_EM))
            .child(header)
            .when(open, |this| {
                this.child(div().text_color(color).child(content))
            })
            .into_any_element()
    }

    fn list(&mut self, items: &[ListItem], window: &mut Window, cx: &mut App) -> AnyElement {
        let gap = self.em(LIST_ITEM_GAP_EM);
        v_flex()
            .w_full()
            .min_w_0()
            .gap(gap)
            .children(items.iter().map(|item| self.list_item(item, window, cx)))
            .into_any_element()
    }

    fn list_item(&mut self, item: &ListItem, window: &mut Window, cx: &mut App) -> AnyElement {
        let marker_color = self.token_fg(MdToken::ListMarker);
        let width = self.em(LIST_MARKER_WIDTH_EM);
        let marker = div()
            .flex_none()
            .pr(self.em(LIST_MARKER_GAP_EM))
            .flex()
            .justify_end()
            .text_color(marker_color);
        let marker = match item.marker {
            Marker::Bullet(depth) => marker.w(width).child(BULLETS[depth % BULLETS.len()]),
            Marker::Number(n) => marker.w(width).child(format!("{n}.")),
            Marker::Task { done, number } => {
                let (path, token) = if done {
                    (icons::TASK_DONE, MdToken::TaskDone)
                } else {
                    (icons::TASK_OPEN, MdToken::TaskOpen)
                };
                // Center the icon on the first line of text.
                let icon = Icon::new(path)
                    .size(self.em(ICON_SIZE_EM))
                    .text_color(self.token_fg(token));
                let marker = marker.h(self.size * LINE_HEIGHT).items_center();
                match number {
                    // The number and the icon can be wider than the column.
                    Some(n) => marker
                        .min_w(width)
                        .gap(self.em(LIST_MARKER_GAP_EM))
                        .child(format!("{n}."))
                        .child(icon),
                    None => marker.w(width).child(icon),
                }
            }
        };
        let gap = self.em(LIST_ITEM_GAP_EM);
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .gap(gap)
            .children(item.children.iter().map(|node| self.node(node, window, cx)));
        h_flex()
            .w_full()
            .items_start()
            .child(marker)
            .child(content)
            .into_any_element()
    }

    fn quote(
        &mut self,
        alert: Option<AlertKind>,
        children: &[Node],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let bar_color = match alert {
            Some(kind) => self.alert_color(kind, cx),
            None => self.token_fg(MdToken::QuoteMarker),
        };
        let mut content = self.blocks(children, window, cx);
        if alert.is_none() {
            content = content.text_color(self.token_fg(MdToken::Quote));
        }
        if let Some(kind) = alert {
            let (label, icon) = alert_label(kind);
            let title = h_flex()
                .gap(self.em(ICON_GAP_EM))
                .text_color(bar_color)
                .font_weight(FontWeight::SEMIBOLD)
                .child(Icon::new(icon).size(self.em(ICON_SIZE_EM)))
                .child(label);
            content = v_flex()
                .w_full()
                .min_w_0()
                .gap(self.em(LIST_ITEM_GAP_EM))
                .child(title)
                .child(content);
        }
        h_flex()
            .w_full()
            .items_stretch()
            .child(
                div()
                    .flex_none()
                    .w(px(layout::PREVIEW_QUOTE_BAR_WIDTH))
                    .bg(bar_color),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(self.em(BOX_PADDING_EM))
                    .child(content),
            )
            .into_any_element()
    }

    fn table(&mut self, align: &[Align], head: &[RichText], rows: &[Vec<RichText>]) -> AnyElement {
        let columns = table_columns(align.len());
        let border = px(layout::PREVIEW_BORDER_WIDTH);
        // A grid has at most `u16::MAX` columns; GFM tables have far fewer.
        let mut grid = div()
            .grid()
            .grid_cols(u16::try_from(columns).unwrap_or(u16::MAX))
            .w_full()
            .border_t(border)
            .border_l(border)
            .border_color(self.border);
        let head_bg = self.head_background;
        let rows =
            std::iter::once((true, head)).chain(rows.iter().map(|row| (false, row.as_slice())));
        for (is_head, row) in rows {
            for col in 0..columns {
                let text = row.get(col).cloned().unwrap_or_default();
                let token = is_head.then_some(MdToken::TableHeader);
                let content = self.rich_text(&text, token);
                let cell = div()
                    .min_w_0()
                    .px(self.em(CELL_PADDING_X_EM))
                    .py(self.em(CELL_PADDING_Y_EM))
                    .border_r(border)
                    .border_b(border)
                    .border_color(self.border)
                    .when(is_head, |this| {
                        this.bg(head_bg).font_weight(FontWeight::SEMIBOLD)
                    })
                    .map(
                        |this| match align.get(col).copied().unwrap_or(Align::None) {
                            Align::Center => this.text_center(),
                            Align::Right => this.text_right(),
                            Align::None | Align::Left => this.text_left(),
                        },
                    )
                    .child(content);
                grid = grid.child(cell);
            }
        }
        grid.into_any_element()
    }

    fn footnote(
        &mut self,
        label: &str,
        children: &[Node],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let color = self.token_fg(MdToken::Footnote);
        h_flex()
            .w_full()
            .items_start()
            .text_size(self.em(CODE_SIZE_EM))
            .child(
                div()
                    .flex_none()
                    .min_w(self.em(LIST_MARKER_WIDTH_EM))
                    .pr(self.em(LIST_MARKER_GAP_EM))
                    .text_color(color)
                    .child(format!("[{label}]")),
            )
            .child(self.blocks(children, window, cx).flex_1())
            .into_any_element()
    }
}

/// An image placeholder: icon and label in a box.
#[derive(Clone)]
struct Placeholder {
    label: SharedString,
    color: Hsla,
    background: Hsla,
    icon_size: Pixels,
    gap: Pixels,
    padding: Pixels,
}

impl Placeholder {
    fn render(self) -> AnyElement {
        h_flex()
            .gap(self.gap)
            .p(self.padding)
            .rounded(px(layout::PREVIEW_CORNER_RADIUS))
            .bg(self.background)
            .text_color(self.color)
            .child(Icon::new(icons::IMAGE).size(self.icon_size))
            .child(self.label)
            .into_any_element()
    }
}

/// Debug selector of a shown image (tests).
pub const IMAGE_SELECTOR: &str = "preview-image";
/// Debug selector of an image placeholder (tests).
pub const IMAGE_PLACEHOLDER_SELECTOR: &str = "preview-image-placeholder";

/// Whether `path` is an SVG file, by its extension.
fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(SVG_EXTENSION))
}

/// File extension of SVG images.
const SVG_EXTENSION: &str = "svg";

fn alt_or_default(alt: &str) -> &str {
    if alt.is_empty() {
        strings::IMAGE_NO_ALT
    } else {
        alt
    }
}

/// The label and the icon of an alert (the GitHub icons).
pub(super) fn alert_label(kind: AlertKind) -> (&'static str, IconName) {
    match kind {
        AlertKind::Note => (strings::ALERT_NOTE, icons::ALERT_NOTE),
        AlertKind::Tip => (strings::ALERT_TIP, icons::ALERT_TIP),
        AlertKind::Important => (strings::ALERT_IMPORTANT, icons::ALERT_IMPORTANT),
        AlertKind::Warning => (strings::ALERT_WARNING, icons::ALERT_WARNING),
        AlertKind::Caution => (strings::ALERT_CAUTION, icons::ALERT_CAUTION),
    }
}

/// Follow `target` if ⌘ is down (M-6: links open with ⌘-click, so a plain
/// click can later select text).
fn follow_on_command_click(
    view: &WeakEntity<PreviewView>,
    target: &LinkTarget,
    window: &mut Window,
    cx: &mut App,
) {
    if !window.modifiers().platform {
        return;
    }
    view.update(cx, |view, cx| view.follow_link(target, cx))
        .ok();
}

/// Stop a press on a control (a button, the front matter header) here, so
/// that the preview does not take it as a text press: it would move the
/// selection and start a drag (#166). gpui calls the listeners of a child
/// before those of its parent, and the click listener of the control
/// before this one.
fn stop_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}
