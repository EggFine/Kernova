//! The element that paints the editor's pages and routes mouse and text
//! input to it.

use crate::editor::{
    Editor, Frame, MarkLook, PAGE_GAP, PageTextKind, ParagraphMarks, SCROLLBAR_WIDTH, thumb,
};
use crate::layout::{CellBox, PlacedLine, TextPiece};
use crate::paint_text::{hairline, paint_highlights, paint_piece};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, SharedString, Style,
    TextAlign, TextRun, Window, fill, point, px, relative, rgb, rgba, size,
};

/// Paints an [`Editor`]'s document as pages.
pub struct DocumentElement {
    editor: Entity<Editor>,
}

impl DocumentElement {
    pub fn new(editor: Entity<Editor>) -> Self {
        DocumentElement { editor }
    }
}

pub struct PrepaintState {
    frame: Frame,
    hitbox: Hitbox,
}

/// What the pages lie on: a shade darker than the theme's muted surface in
/// light mode, so white paper stands out, and the muted surface itself in
/// dark mode. The paper stays white, as in Word.
fn desk_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        theme.muted
    } else {
        neo_look::mix(theme.foreground, 0.07, theme.muted)
    }
}

fn page_color() -> Hsla {
    rgb(0xFFFFFF).into()
}

fn shadow_color() -> Hsla {
    rgba(0x0000001F).into()
}

pub(crate) fn selection_color() -> Hsla {
    rgba(0x3B82F655).into()
}

/// Search matches, like a highlighter on the page. The selected match
/// shows as the selection instead.
fn match_color() -> Hsla {
    rgba(0xFFD54F80).into()
}

/// Table borders, as Word's default single line.
fn border_color() -> Hsla {
    rgb(0x000000).into()
}

/// The grid of a table without borders, shown for editing but not printed.
fn gridline_color() -> Hsla {
    rgba(0x0000002E).into()
}

/// Where a dragged column edge will go.
fn guide_color() -> Hsla {
    rgb(0x3B82F6).into()
}

/// A formatting mark's colour: that of the character it stands for, as
/// Word draws it, black for the automatic colour. A document colour, on the
/// white paper in every theme.
pub(crate) fn mark_color(color: Option<kernova_document::Color>) -> Hsla {
    color.map_or_else(gpui_kit::black, crate::layout::to_hsla)
}

pub(crate) fn caret_color() -> Hsla {
    rgb(0x111111).into()
}

/// Text typed on the page outside the document's runs: the header or footer
/// being edited.
pub(crate) fn ink_color() -> Hsla {
    gpui_kit::black()
}

/// A placeholder on the page.
pub(crate) fn quiet_ink_color() -> Hsla {
    rgb(0x999999).into()
}

fn scrollbar_color(cx: &App) -> Hsla {
    cx.theme().scrollbar_thumb
}

impl Element for DocumentElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let frame = self
            .editor
            .update(cx, |editor, cx| editor.prepare_frame(bounds, window, cx));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        PrepaintState { frame, hitbox }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle(cx);
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let cursor = if state.frame.column_cursor {
            CursorStyle::ResizeLeftRight
        } else if state.frame.link_cursor {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        window.set_cursor_style(cursor, &state.hitbox);
        let focused = focus_handle.is_focused(window);

        window.paint_quad(fill(bounds, desk_color(cx)));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_pages(&state.frame, bounds, focused, window, cx);
            paint_scrollbars(&state.frame, bounds, window, cx);
        });

        let editor = self.editor.clone();
        let hitbox = state.hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                editor.update(cx, |editor, cx| editor.mouse_down(event, window, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                editor.update(cx, |editor, cx| editor.mouse_move(event, window, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                editor.update(cx, |editor, cx| editor.mouse_up(event, window, cx));
            }
        });
        let editor = self.editor.clone();
        let hitbox = state.hitbox.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                editor.update(cx, |editor, cx| editor.scroll_wheel(event, window, cx));
            }
        });
    }
}

/// Draws a picture, or a placeholder while it is decoding or if it cannot be.
fn paint_image(
    frame: &Frame,
    image: kernova_document::ImageId,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let decoded = frame
        .images
        .get(&image)
        .and_then(|image| image.clone().use_render_image(window, cx));
    match decoded {
        Some(decoded) => {
            let _ = window.paint_image(bounds, bounds, Default::default(), decoded, 0, false);
        }
        None => {
            window.paint_quad(fill(bounds, placeholder_color()));
        }
    }
}

fn placeholder_color() -> Hsla {
    rgba(0x0000000F).into()
}

/// A page in the window: where its top-left corner is and how much it is
/// magnified.
#[derive(Clone, Copy)]
struct PageView {
    origin: Point<Pixels>,
    zoom: f32,
}

impl PageView {
    /// A point on the page in the window.
    fn at(self, x: Pixels, y: Pixels) -> Point<Pixels> {
        self.origin + point(x, y) * self.zoom
    }

    fn bounds(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let size = bounds.size.map(|side| side * self.zoom);
        Bounds::new(self.at(bounds.origin.x, bounds.origin.y), size)
    }
}

fn paint_pages(
    frame: &Frame,
    bounds: Bounds<Pixels>,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = &frame.layout;
    let geometry = layout.geometry;
    let zoom = frame.zoom;
    let page_size = size(geometry.width * zoom, geometry.height * zoom);
    let stride = page_size.height + PAGE_GAP;
    let origin = bounds.origin - frame.scroll + point(frame.page_left, PAGE_GAP);

    let on_pages = |start, end| layout.range_rects(start, end, frame.pages.clone());
    let selection_rects = if frame.selection.is_collapsed() {
        Vec::new()
    } else {
        let (start, end) = ordered(frame, frame.selection.anchor, frame.selection.head);
        on_pages(start, end)
    };
    let composition_rects = frame
        .composition
        .map(|(start, end)| on_pages(start, end))
        .unwrap_or_default();
    let match_rects: Vec<(usize, Bounds<Pixels>)> = frame
        .matches
        .iter()
        .flat_map(|found| on_pages(found.start, found.end))
        .collect();
    let caret = (focused && frame.selection.is_collapsed())
        .then(|| layout.caret(frame.selection.head, frame.selection.upstream))
        .flatten()
        .map(|mut caret| {
            // Formatting chosen for the text typed next sizes the caret.
            if let Some((ascent, descent)) = frame.caret_metrics {
                caret.top = caret.baseline - ascent;
                caret.height = ascent + descent;
            }
            caret
        });

    for index in frame.pages.clone() {
        let page = &layout.pages[index];
        let view = PageView {
            origin: origin + point(px(0.), stride * index as f32),
            zoom,
        };
        let page_bounds = Bounds::new(view.origin, page_size);
        window.paint_quad(fill(
            Bounds::new(view.origin + point(px(1.), px(2.)), page_size),
            shadow_color(),
        ));
        window.paint_quad(fill(page_bounds, page_color()));

        // From the back to the front: the lines of tables, highlights,
        // pictures, what is found and selected, and the text over it all.
        let repeated = || page.repeated.iter().flat_map(|rows| &rows.lines);
        let lines: Vec<Line<'_>> = page
            .lines
            .iter()
            .chain(repeated())
            .map(|placed| Line::new(frame, placed, view))
            .filter(|line| line.may_show(bounds))
            .collect();
        let repeated_cells = page.repeated.iter().flat_map(|rows| &rows.cells);
        for cell in page.cells.iter().chain(repeated_cells) {
            let mut on_page = cell.bounds;
            on_page.origin += point(geometry.margin_left, geometry.margin_top);
            paint_cell_edges(cell, view.bounds(on_page), window);
        }
        for line in &lines {
            line.paint_highlights(window);
        }
        for line in &lines {
            line.paint_images(frame, window, cx);
        }
        for (rects, color) in [
            (&match_rects, match_color()),
            (&selection_rects, selection_color()),
        ] {
            for (_, rect) in rects.iter().filter(|(page, _)| *page == index) {
                window.paint_quad(fill(view.bounds(*rect), color));
            }
        }
        // The glyphs of a page are one layer, which is much less work than
        // one for each line, as nothing is between them.
        window.paint_layer(page_bounds, |window| {
            paint_page_text(frame, index, view, window);
            for line in &lines {
                line.paint_text(window);
            }
        });
        if let Some(marks) = &frame.marks {
            for line in &lines {
                if let Some(marks) = marks.get(&line.placed.block) {
                    paint_marks(marks, line, window, cx);
                }
            }
        }

        if frame.page_text_edit.is_some() {
            paint_page_text_mode(frame, page_bounds, window, cx);
        }

        for (_, rect) in composition_rects.iter().filter(|(page, _)| *page == index) {
            let rect = view.bounds(*rect);
            let underline = Bounds::new(
                point(rect.left(), rect.bottom() - px(2.)),
                size(rect.size.width, px(1.5)),
            );
            window.paint_quad(fill(underline, caret_color()));
        }

        if let Some((_, x, top, bottom)) = frame.column_guide.filter(|guide| guide.0 == index) {
            window.paint_quad(fill(
                Bounds::new(view.at(x, top), size(px(1.), (bottom - top) * zoom)),
                guide_color(),
            ));
        }

        if let Some(caret) = caret.filter(|caret| caret.page == index) {
            let width = px(1.5).max(px(1.) * zoom.clamp(0.5, 3.0));
            window.paint_quad(fill(
                Bounds::new(
                    view.at(caret.x, caret.top),
                    size(width, caret.height * zoom),
                ),
                caret_color(),
            ));
        }
    }
}

/// The header and footer of a page in view, but the one being edited, which
/// shows in its input instead.
fn paint_page_text(frame: &Frame, page: usize, view: PageView, window: &mut Window) {
    let edited = frame
        .page_text_edit
        .filter(|(_, edited)| *edited == page)
        .map(|(kind, _)| kind == PageTextKind::Footer);
    let texts = frame.page_texts.iter().filter(|(shown, _)| *shown == page);
    for line in texts.flat_map(|(_, lines)| lines) {
        if Some(line.footer) != edited {
            let at = view.at(line.piece.x, line.baseline);
            paint_piece(&line.piece, at, view.zoom, window);
        }
    }
}

/// A line of the text on a page in the window.
struct Line<'a> {
    placed: &'a PlacedLine,
    zoom: f32,
    /// The left edge of the page's text.
    margin: Pixels,
    content_width: Pixels,
    /// Where its text starts.
    left: Pixels,
    top: Pixels,
    baseline: Pixels,
}

impl<'a> Line<'a> {
    fn new(frame: &Frame, placed: &'a PlacedLine, view: PageView) -> Self {
        let geometry = frame.layout.geometry;
        let line = placed.layout();
        let corner = view.at(geometry.margin_left, geometry.margin_top + placed.y);
        Line {
            placed,
            zoom: view.zoom,
            margin: corner.x,
            content_width: geometry.content_width * view.zoom,
            left: corner.x + line.left * view.zoom,
            top: corner.y,
            baseline: corner.y + line.baseline * view.zoom,
        }
    }

    /// Whether it can show in `view`. Lines set closer than their text is
    /// tall reach over their edges, so a line's height is let around it.
    fn may_show(&self, view: Bounds<Pixels>) -> bool {
        let line = self.placed.layout();
        let height = line.height.max(line.ascent + line.descent) * self.zoom;
        self.top + height * 2. > view.top() && self.top - height < view.bottom()
    }

    fn paint_highlights(&self, window: &mut Window) {
        for piece in &self.placed.layout().pieces {
            paint_highlights(piece, self.start_of(piece), self.zoom, window);
        }
    }

    /// Where a piece's baseline starts.
    fn start_of(&self, piece: &TextPiece) -> Point<Pixels> {
        point(
            self.left + piece.x * self.zoom,
            self.baseline - piece.baseline_shift * self.zoom,
        )
    }

    fn paint_images(&self, frame: &Frame, window: &mut Window, cx: &mut App) {
        for image in &self.placed.layout().images {
            let (width, height) = (image.width * self.zoom, image.height * self.zoom);
            let at = point(self.left + image.x * self.zoom, self.baseline - height);
            let bounds = Bounds::new(at, size(width, height));
            paint_image(frame, image.image, bounds, window, cx);
        }
    }

    /// Its text, and the list marker or the rule of a paragraph it starts.
    fn paint_text(&self, window: &mut Window) {
        let line = self.placed.layout();
        for piece in &line.pieces {
            paint_piece(piece, self.start_of(piece), self.zoom, window);
        }
        if self.placed.line > 0 {
            return;
        }
        let paragraph = &self.placed.paragraph;
        if let Some(marker) = &paragraph.marker {
            let at = point(self.margin + marker.piece.x * self.zoom, self.baseline);
            paint_piece(&marker.piece, at, self.zoom, window);
        }
        if paragraph.rule {
            let y = self.top + line.height * self.zoom / 2.;
            window.paint_quad(fill(
                Bounds::new(
                    point(self.margin, y),
                    size(self.content_width, hairline(self.zoom)),
                ),
                rgb(0x999999),
            ));
        }
    }
}

/// Draws a line's formatting marks, as Word's 显示/隐藏编辑标记 shows them:
/// a dot for a space, a box for a full-width space, an arrow for a tab, a
/// bent arrow for a line break, 分页符 for a page break, and ¶ at the end
/// of the paragraph.
fn paint_marks(marks: &ParagraphMarks, shown: &Line<'_>, window: &mut Window, cx: &mut App) {
    let line = shown.placed.layout();
    let paint = |mark: &str,
                 look: MarkLook,
                 x: Pixels,
                 centred: bool,
                 window: &mut Window,
                 cx: &mut App| {
        let mark = SharedString::from(mark.to_owned());
        let run = TextRun {
            len: mark.len(),
            font: window.text_style().font(),
            color: look.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = (look.size * shown.zoom).max(px(1.));
        let shaped = window.text_system().shape_line(mark, size, &[run], None);
        let x = shown.left + x * shown.zoom;
        let left = if centred { x - shaped.width() / 2. } else { x };
        let at = point(left, shown.baseline - shaped.ascent);
        let height = shaped.ascent + shaped.descent;
        let _ = shaped.paint(at, height, TextAlign::Left, None, window, cx);
    };
    let text = &shown.placed.paragraph.text;
    for (index, c) in text[line.range.clone()].char_indices() {
        let at = line.range.start + index;
        let look = marks.chars.get(&at).copied().unwrap_or(marks.end);
        let start = line.x_of(at);
        let middle = || (start + line.x_of(at + c.len_utf8())) / 2.;
        match c {
            ' ' => paint("·", look, middle(), true, window, cx),
            '\u{3000}' => paint("□", look, middle(), true, window, cx),
            '\t' => paint("→", look, start, false, window, cx),
            kernova_document::LINE_BREAK => paint("↵", look, start, false, window, cx),
            kernova_document::PAGE_BREAK => {
                paint("······分页符······", look, start, false, window, cx)
            }
            _ => {}
        }
    }
    if shown.placed.ends_paragraph() {
        paint("¶", marks.end, line.end_x(), false, window, cx);
    }
}

/// While a header or footer is edited, the body text fades and dashed
/// lines with their names mark where the header and the footer are.
fn paint_page_text_mode(frame: &Frame, page: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let geometry = frame.layout.geometry;
    let zoom = frame.zoom;
    let body = Bounds::new(
        page.origin + point(px(0.), geometry.margin_top * zoom),
        size(page.size.width, geometry.content_height * zoom),
    );
    window.paint_quad(fill(body, rgba(0xFFFFFFAA)));
    let height = frame.page_text_height;
    let header = page.top() + (geometry.header + height) * zoom + px(2.);
    let footer = page.bottom() - (geometry.footer + height) * zoom - px(2.);
    for (y, label) in [(header, "页眉"), (footer, "页脚")] {
        let mut x = page.left();
        while x < page.right() {
            let dash = px(4.).min(page.right() - x);
            window.paint_quad(fill(
                Bounds::new(point(x, y), size(dash, px(1.))),
                guide_color(),
            ));
            x += px(7.);
        }
        let font_size = px(11.);
        let text = SharedString::from(label);
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: rgb(0xFFFFFF).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let tag = Bounds::new(
            point(page.left(), y - px(1.)),
            size(shaped.width() + px(8.), font_size + px(6.)),
        );
        let tag = if label == "页脚" {
            Bounds::new(
                tag.origin - point(px(0.), tag.size.height - px(2.)),
                tag.size,
            )
        } else {
            tag
        };
        window.paint_quad(fill(tag, guide_color()));
        let _ = shaped.paint(
            tag.origin + point(px(4.), px(3.)),
            font_size,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

/// Draws the edges of a table cell at `bounds` in the window: its top and
/// left ones, and its right and bottom ones
/// where no neighbour draws them, each one screen pixel wide and on whole
/// screen pixels, so that every line looks the same.
fn paint_cell_edges(cell: &CellBox, bounds: Bounds<Pixels>, window: &mut Window) {
    let color = if cell.borders {
        border_color()
    } else {
        gridline_color()
    };
    let scale = window.scale_factor();
    let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
    let line = px(1. / scale);
    let (left, top) = (snap(bounds.left()), snap(bounds.top()));
    let (right, bottom) = (snap(bounds.right()), snap(bounds.bottom()));
    let across = right - left + if cell.right_edge { line } else { px(0.) };
    window.paint_quad(fill(
        Bounds::new(point(left, top), size(across, line)),
        color,
    ));
    window.paint_quad(fill(
        Bounds::new(point(left, top), size(line, bottom - top)),
        color,
    ));
    if cell.right_edge {
        window.paint_quad(fill(
            Bounds::new(point(right, top), size(line, bottom - top)),
            color,
        ));
    }
    if cell.bottom_edge {
        window.paint_quad(fill(
            Bounds::new(point(left, bottom), size(across, line)),
            color,
        ));
    }
}

fn ordered(
    frame: &Frame,
    a: kernova_document::Position,
    b: kernova_document::Position,
) -> (kernova_document::Position, kernova_document::Position) {
    let layout = &frame.layout;
    let key = |pos: kernova_document::Position| {
        (
            layout.block_index(pos.block).unwrap_or(usize::MAX),
            pos.offset,
        )
    };
    if key(a) <= key(b) { (a, b) } else { (b, a) }
}

fn paint_scrollbars(frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
    let content = frame.content_size;
    if content.height > bounds.size.height {
        let (start, length) = thumb(bounds.size.height, content.height, frame.scroll.y);
        let thumb_bounds = Bounds::new(
            point(
                bounds.right() - SCROLLBAR_WIDTH + px(2.),
                bounds.top() + start,
            ),
            size(SCROLLBAR_WIDTH - px(4.), length),
        );
        window.paint_quad(fill(thumb_bounds, scrollbar_color(cx)).corner_radii(px(3.)));
    }
    if content.width > bounds.size.width {
        let (start, length) = thumb(bounds.size.width, content.width, frame.scroll.x);
        let thumb_bounds = Bounds::new(
            point(
                bounds.left() + start,
                bounds.bottom() - SCROLLBAR_WIDTH + px(2.),
            ),
            size(length, SCROLLBAR_WIDTH - px(4.)),
        );
        window.paint_quad(fill(thumb_bounds, scrollbar_color(cx)).corner_radii(px(3.)));
    }
}
