//! The element that paints the editor's pages and routes mouse and text
//! input to it.

use crate::editor::{
    Editor, Frame, MarkLook, PAGE_GAP, PageTextKind, ParagraphMarks, SCROLLBAR_WIDTH, thumb,
};
use crate::layout::{CellBox, LineLayout};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Style,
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

fn paint_pages(
    frame: &Frame,
    bounds: Bounds<Pixels>,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = &frame.layout;
    let geometry = layout.geometry;
    let stride = geometry.height + PAGE_GAP;
    let origin = bounds.origin - frame.scroll;
    let first_page = ((frame.scroll.y - PAGE_GAP) / stride).floor().max(0.0) as usize;

    let (selection_start, selection_end) =
        ordered(frame, frame.selection.anchor, frame.selection.head);
    let selection_rects = if frame.selection.is_collapsed() {
        Vec::new()
    } else {
        layout.range_rects(selection_start, selection_end)
    };
    let composition_rects = frame
        .composition
        .map(|(start, end)| layout.range_rects(start, end))
        .unwrap_or_default();
    let match_rects: Vec<(usize, Bounds<Pixels>)> = frame
        .matches
        .as_ref()
        .map(|(matches, current)| {
            matches
                .iter()
                .enumerate()
                .filter(|(ix, _)| *current != Some(*ix))
                .flat_map(|(_, found)| layout.range_rects(found.start, found.end))
                .collect()
        })
        .unwrap_or_default();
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

    for page in first_page..layout.page_count {
        let page_origin = origin + point(frame.page_left, PAGE_GAP + stride * page as f32);
        if page_origin.y > bounds.bottom() {
            break;
        }
        let page_bounds = Bounds::new(page_origin, size(geometry.width, geometry.height));
        window.paint_quad(fill(
            Bounds::new(page_origin + point(px(1.), px(2.)), page_bounds.size),
            shadow_color(),
        ));
        window.paint_quad(fill(page_bounds, page_color()));

        if let Some((_, lines)) = state_page_texts(frame, page) {
            // The one being edited shows in its input instead.
            let edited = frame
                .page_text_edit
                .filter(|(_, edited)| *edited == page)
                .map(|(kind, _)| kind == PageTextKind::Footer);
            for line in lines.iter().filter(|line| Some(line.footer) != edited) {
                let height = line.shaped.ascent + line.shaped.descent;
                let at = page_origin + point(line.x, line.baseline - line.shaped.ascent);
                let _ = line
                    .shaped
                    .paint(at, height, TextAlign::Left, None, window, cx);
            }
        }

        let content_origin = page_origin + point(geometry.margin_left, geometry.margin_top);
        for cell in layout.cells.iter().filter(|cell| cell.page == page) {
            paint_cell_edges(cell, content_origin, window);
        }

        for (rect_page, rect) in &match_rects {
            if *rect_page == page {
                window.paint_quad(fill(
                    Bounds::new(page_origin + rect.origin, rect.size),
                    match_color(),
                ));
            }
        }

        for (rect_page, rect) in &selection_rects {
            if *rect_page == page {
                window.paint_quad(fill(
                    Bounds::new(page_origin + rect.origin, rect.size),
                    selection_color(),
                ));
            }
        }

        for index in layout.lines_on_page(page) {
            paint_line(frame, index, page_origin, px(0.), window, cx);
        }
        for repeat in layout.repeats.iter().filter(|repeat| repeat.page == page) {
            for cell in &layout.cells[repeat.cells.clone()] {
                let mut moved = cell.clone();
                moved.bounds.origin.y += repeat.dy;
                paint_cell_edges(&moved, content_origin, window);
                for index in cell.lines.clone() {
                    paint_line(frame, index, page_origin, repeat.dy, window, cx);
                }
            }
        }

        if frame.page_text_edit.is_some() {
            paint_page_text_mode(frame, page_bounds, window, cx);
        }

        for (rect_page, rect) in &composition_rects {
            if *rect_page == page {
                let underline = Bounds::new(
                    page_origin + point(rect.origin.x, rect.origin.y + rect.size.height - px(2.)),
                    size(rect.size.width, px(1.5)),
                );
                window.paint_quad(fill(underline, caret_color()));
            }
        }

        if let Some((_, x, top, bottom)) = frame.column_guide.filter(|guide| guide.0 == page) {
            window.paint_quad(fill(
                Bounds::new(page_origin + point(x, top), size(px(1.), bottom - top)),
                guide_color(),
            ));
        }

        if let Some(caret) = caret.filter(|caret| caret.page == page) {
            let at = page_origin + point(caret.x, caret.top);
            window.paint_quad(fill(
                Bounds::new(
                    at,
                    size(px(1.5).max(px(1.) * frame_zoom(frame)), caret.height),
                ),
                caret_color(),
            ));
        }
    }
}

/// Draws the line at `index` in `placed` on the page at `page_origin`,
/// moved down by `dy`, as a repeated heading row is.
fn paint_line(
    frame: &Frame,
    index: usize,
    page_origin: gpui_kit::Point<Pixels>,
    dy: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = &frame.layout;
    let geometry = layout.geometry;
    let (placed, line) = layout.line(index);
    let paragraph = &layout.paragraphs[placed.paragraph].1;
    let line_top = page_origin.y + geometry.margin_top + placed.y + dy;
    let line_left = page_origin.x + geometry.margin_left + line.left;
    let baseline = line_top + line.baseline;
    for fragment in &line.fragments {
        let height = fragment.ascent() + fragment.descent();
        let top = baseline - fragment.baseline_shift - fragment.ascent();
        let at = point(line_left + fragment.x, top);
        let _ = fragment
            .shaped
            .paint_background(at, height, TextAlign::Left, None, window, cx);
    }
    for fragment in &line.fragments {
        let height = fragment.ascent() + fragment.descent();
        let top = baseline - fragment.baseline_shift - fragment.ascent();
        let at = point(line_left + fragment.x, top);
        let _ = fragment
            .shaped
            .paint(at, height, TextAlign::Left, None, window, cx);
    }
    for placed in &line.images {
        let image_bounds = Bounds::new(
            point(line_left + placed.x, baseline - placed.height),
            size(placed.width, placed.height),
        );
        paint_image(frame, placed.image, image_bounds, window, cx);
    }
    if let Some(marks) = frame
        .marks
        .as_ref()
        .and_then(|marks| marks.get(&layout.paragraphs[placed.paragraph].0))
    {
        let last = placed.line + 1 == paragraph.lines.len();
        paint_marks(marks, line, last, line_left, baseline, window, cx);
    }
    if placed.line == 0 {
        if let Some(marker) = &paragraph.marker {
            let height = marker.ascent() + marker.descent();
            let at = point(
                page_origin.x + geometry.margin_left + marker.x,
                baseline - marker.ascent(),
            );
            let _ = marker
                .shaped
                .paint(at, height, TextAlign::Left, None, window, cx);
        }
        if paragraph.rule {
            let y = line_top + line.height / 2.;
            window.paint_quad(fill(
                Bounds::new(
                    point(page_origin.x + geometry.margin_left, y),
                    size(geometry.content_width, px(1.)),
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
fn paint_marks(
    marks: &ParagraphMarks,
    line: &LineLayout,
    paragraph_end: bool,
    line_left: Pixels,
    baseline: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let text = marks.text.as_str();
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
        let shaped = window
            .text_system()
            .shape_line(mark, look.size.max(px(1.)), &[run], None);
        let left = if centred { x - shaped.width() / 2. } else { x };
        let at = point(line_left + left, baseline - shaped.ascent);
        let height = shaped.ascent + shaped.descent;
        let _ = shaped.paint(at, height, TextAlign::Left, None, window, cx);
    };
    let range = line.range.start.min(text.len())..line.range.end.min(text.len());
    for (index, c) in text[range.clone()].char_indices() {
        let at = range.start + index;
        let (start, end) = (line.x_of(at), line.x_of(at + c.len_utf8()));
        let look = marks.chars.get(&at).copied().unwrap_or(marks.end);
        match c {
            ' ' => paint("·", look, (start + end) / 2., true, window, cx),
            '\u{3000}' => paint("□", look, (start + end) / 2., true, window, cx),
            '\t' => paint("→", look, start, false, window, cx),
            kernova_document::LINE_BREAK => paint("↵", look, start, false, window, cx),
            kernova_document::PAGE_BREAK => {
                paint("······分页符······", look, start, false, window, cx)
            }
            _ => {}
        }
    }
    if paragraph_end {
        paint("¶", marks.end, line.end_x(), false, window, cx);
    }
}

/// While a header or footer is edited, the body text fades and dashed
/// lines with their names mark where the header and the footer are.
fn paint_page_text_mode(frame: &Frame, page: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let geometry = frame.layout.geometry;
    let body = Bounds::new(
        page.origin + point(px(0.), geometry.margin_top),
        size(page.size.width, geometry.content_height),
    );
    window.paint_quad(fill(body, rgba(0xFFFFFFAA)));
    let height = frame.page_text_height;
    let header = page.top() + geometry.header + height + px(2.);
    let footer = page.bottom() - geometry.footer - height - px(2.);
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

/// The header and footer of a page in view.
fn state_page_texts(
    frame: &Frame,
    page: usize,
) -> Option<&(usize, Vec<crate::layout::PageTextLine>)> {
    frame.page_texts.iter().find(|(shown, _)| *shown == page)
}

/// Draws a table cell's top and left edges, and its right and bottom ones
/// where no neighbour draws them, each one screen pixel wide and on whole
/// screen pixels, so that every line looks the same.
fn paint_cell_edges(cell: &CellBox, content_origin: gpui_kit::Point<Pixels>, window: &mut Window) {
    let color = if cell.borders {
        border_color()
    } else {
        gridline_color()
    };
    let scale = window.scale_factor();
    let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
    let line = px(1. / scale);
    let bounds = Bounds::new(content_origin + cell.bounds.origin, cell.bounds.size);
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

/// How much the page is magnified, judged from its width against A4 at 96
/// dpi; used only to thicken the caret when zoomed in.
fn frame_zoom(frame: &Frame) -> f32 {
    (f32::from(frame.layout.geometry.width) / 794.0).clamp(0.5, 3.0)
}

fn ordered(
    frame: &Frame,
    a: kernova_document::Position,
    b: kernova_document::Position,
) -> (kernova_document::Position, kernova_document::Position) {
    let layout = &frame.layout;
    let key = |pos: kernova_document::Position| {
        (
            layout.paragraph_index(pos.block).unwrap_or(usize::MAX),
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
