//! The element that paints the editor's pages and routes mouse and text
//! input to it.

use crate::editor::{EdgeMark, Editor, Frame, MarkLook, ParagraphMarks, SCROLLBAR_WIDTH, thumb};
use crate::layout::{CellBox, ImageMark, Markup, Page, PlacedLine, TextPiece};
use crate::legible::{ink_on, legible};
use crate::paint_text::{hairline, paint_highlights, paint_piece_on};
use gpui_kit::accesskit::Action;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, ScrollEvent,
    SharedString, StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle, Window, fill,
    point, px, relative, rgb, rgba, size,
};
use kernova_document::{PageEdge, SectionStart, TrackedKind};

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

fn dark_ground() -> Hsla {
    rgb(0x202627).into()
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

/// The lines and tags that are drawn over the pages for the person at work:
/// where a dragged column edge will go, and where headers and footers are.
/// It is the accent, dark enough for the paper, which is white in every
/// look.
fn guide_color(cx: &App) -> Hsla {
    legible(cx.theme().primary, page_color())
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

/// What is laid over the text that is not being edited: headers and footers
/// while the body is, and the body while one of them is. It fades them, as
/// in Word.
fn veil_color() -> Hsla {
    rgba(0xFFFFFFA0).into()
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
        } else if let Some(cursor) = state.frame.picture_cursor {
            cursor
        } else if let Some(copies) = state.frame.selected_cursor {
            match copies {
                true => CursorStyle::DragCopy,
                false => CursorStyle::Arrow,
            }
        } else {
            CursorStyle::IBeam
        };
        window.set_cursor_style(cursor, &state.hitbox);
        let focused = focus_handle.is_focused(window);

        window.paint_quad(fill(bounds, desk_color(cx)));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_pages(&state.frame, bounds, focused, window, cx);
            for &bounds in &state.frame.other_pictures {
                window.paint_quad(
                    gpui_kit::outline(bounds, gpui_kit::rgb(0x008a91), Default::default())
                        .border_widths(px(1.5)),
                );
            }
            if let Some(picture) = state.frame.picture {
                if let Some(image) = picture.moving {
                    paint_image(&state.frame, image, picture.bounds, window, cx);
                    window.paint_quad(fill(picture.bounds, gpui_kit::rgba(0xd5f5f444)));
                }
                picture.paint(window);
            }
            paint_scrollbars(&state.frame, bounds, window, cx);
        });

        for (line, at) in self.editor.read(cx).accessible_lines() {
            let editor = self.editor.clone();
            window.on_a11y_action(line, Action::ScrollIntoView, move |_, _, cx| {
                editor.update(cx, |editor, cx| editor.show_line(at, cx));
            });
        }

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

/// Shows that a picture was put in or taken out: by a frame around it, and
/// lines across it if it was taken out.
fn paint_image_mark(mark: ImageMark, bounds: Bounds<Pixels>, zoom: f32, window: &mut Window) {
    let width = hairline(zoom) * 1.5;
    window
        .paint_quad(gpui_kit::outline(bounds, mark.color, Default::default()).border_widths(width));
    if !mark.is_deleted {
        return;
    }
    let mut path = PathBuilder::stroke(width);
    for (from, to) in [
        (bounds.origin, bounds.bottom_right()),
        (bounds.bottom_left(), bounds.top_right()),
    ] {
        path.move_to(from);
        path.line_to(to);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, mark.color);
    }
}

/// The colour of the lines beside what changed: grey where the text says who
/// did it, and red where they are all that shows.
pub(crate) fn change_bar_color(markup: Markup) -> Hsla {
    match markup {
        Markup::All => rgb(0x767676).into(),
        _ => rgb(0xC42B1C).into(),
    }
}

fn change_bar_width(markup: Markup) -> f32 {
    if markup == Markup::All { 1. } else { 2. }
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
    let text = &frame.text;
    let origin = bounds.origin - frame.scroll;

    let on_pages = |start, end| text.range_rects(start, end, frame.pages.clone());
    let selection_rects = if frame.selection.is_collapsed() || frame.picture.is_some() {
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
        .flat_map(|found| {
            let pages = frame.pages.clone();
            frame.layout.range_rects(found.start, found.end, pages)
        })
        .collect();
    let caret = (focused && frame.selection.is_collapsed())
        .then(|| text.caret(frame.selection.head, frame.selection.upstream))
        .flatten()
        .map(|mut caret| {
            // Formatting chosen for the text typed next sizes the caret.
            if let Some((ascent, descent)) = frame.caret_metrics {
                caret.top = caret.baseline - ascent;
                caret.height = ascent + descent;
            }
            caret
        });
    let drops = frame
        .drops
        .and_then(|(to, upstream)| text.caret(to, upstream));
    let caret = drops.or(caret);

    for (shown, index) in frame.pages.clone().enumerate() {
        let page = &frame.layout.pages[index];
        let page_size =
            size(page.geometry.width, page.geometry.height).map(|side| side * frame.zoom);
        let view = PageView {
            origin: origin + frame.corners[shown],
            zoom: frame.zoom,
        };
        let page_bounds = Bounds::new(view.origin, page_size);
        window.paint_quad(fill(
            Bounds::new(view.origin + point(px(1.), px(2.)), page_size),
            shadow_color(),
        ));
        let design = frame.paper;
        window.paint_quad(fill(
            page_bounds,
            if frame.dark_paper {
                dark_ground()
            } else {
                design.background.map_or_else(page_color, |v| rgb(v).into())
            },
        ));
        if let Some(color) = design.border {
            let d = px(24.) * frame.zoom;
            if page_size.width > d * 2. && page_size.height > d * 2. {
                let rect = Bounds::new(view.origin + point(d, d), page_size - size(d * 2., d * 2.));
                window.paint_quad(
                    gpui_kit::outline(rect, rgb(color), Default::default())
                        .border_widths((px(1.33) * frame.zoom).max(px(1.))),
                );
            }
        }
        if let Some(mark) = design.watermark {
            let text = mark.label();
            let run = TextRun {
                len: text.len(),
                font: window.text_style().font(),
                color: rgb(0xdbe2e5).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped =
                window
                    .text_system()
                    .shape_line(text.into(), px(86.) * frame.zoom, &[run], None);
            let h = shaped.ascent + shaped.descent;
            let _ = shaped.paint(
                page_bounds.center() - point(shaped.width() / 2., h / 2.),
                h,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        let on_page = |rects: &[(usize, Bounds<Pixels>)]| -> Vec<Bounds<Pixels>> {
            let rects = rects.iter().filter(|(page, _)| *page == index);
            rects.map(|(_, rect)| view.bounds(*rect)).collect()
        };
        let mut body = Painted::new(index, page, view, bounds);
        body.found = on_page(&match_rects);
        body.commented = (frame.comments.iter())
            .flat_map(|tint| {
                on_page(&tint.rects)
                    .into_iter()
                    .map(|rect| (rect, tint.color))
            })
            .collect();
        // The text being edited is over the rest, which is faded.
        let mut quiet = Vec::new();
        let mut edited = None;
        for story in &frame.page_stories[shown] {
            let view = PageView {
                origin: view.at(story.at.x, story.at.y),
                ..view
            };
            let painted = Painted::new(index, &story.layout.pages[0], view, bounds);
            match frame.editing == Some((index, story.edge)) {
                true => edited = Some(painted),
                false => quiet.push(painted),
            }
        }
        let mut edited = if frame.editing.is_some() {
            quiet.push(body);
            edited
        } else {
            Some(body)
        };
        if let Some(edited) = &mut edited {
            edited.selected = on_page(&selection_rects);
        }
        for painted in &quiet {
            painted.paint(frame, page_bounds, window, cx);
        }
        if !quiet.is_empty() {
            window.paint_quad(fill(page_bounds, veil_color()));
        }
        if let Some(painted) = &edited {
            painted.paint(frame, page_bounds, window, cx);
        }
        if let Some(marks) = frame.edge_marks.get(shown) {
            for mark in marks {
                paint_edge_mark(mark, page_bounds, bounds, view, window, cx);
            }
        }

        for rect in on_page(&composition_rects) {
            let underline = Bounds::new(
                point(rect.left(), rect.bottom() - px(2.)),
                size(rect.size.width, px(1.5)),
            );
            window.paint_quad(fill(
                underline,
                if frame.dark_paper {
                    gpui_kit::white()
                } else {
                    caret_color()
                },
            ));
        }

        if let Some((_, x, top, bottom)) = frame.column_guide.filter(|guide| guide.0 == index) {
            window.paint_quad(fill(
                Bounds::new(view.at(x, top), size(px(1.), (bottom - top) * frame.zoom)),
                guide_color(cx),
            ));
        }

        if let Some(caret) = caret.filter(|caret| caret.page == index) {
            let width = px(1.5).max(px(1.) * frame.zoom.clamp(0.5, 3.0));
            window.paint_quad(fill(
                Bounds::new(
                    view.at(caret.x, caret.top),
                    size(width, caret.height * frame.zoom),
                ),
                if frame.dark_paper {
                    gpui_kit::white()
                } else {
                    caret_color()
                },
            ));
        }
    }
}

/// A text on a page in the window: the body's, a header's or a footer's.
struct Painted<'a> {
    /// The page it is on.
    index: usize,
    page: &'a Page,
    view: PageView,
    /// Its lines that may show.
    lines: Vec<Line<'a>>,
    /// What is found and what is selected in it, in the window.
    found: Vec<Bounds<Pixels>>,
    selected: Vec<Bounds<Pixels>>,
    /// Where it has comments, in the window, and in which colour.
    commented: Vec<(Bounds<Pixels>, Hsla)>,
}

impl<'a> Painted<'a> {
    fn new(index: usize, page: &'a Page, view: PageView, bounds: Bounds<Pixels>) -> Self {
        let repeated = page.repeated.iter().flat_map(|rows| &rows.lines);
        let lines = page
            .lines
            .iter()
            .chain(repeated)
            .map(|placed| Line::new(placed, view))
            .filter(|line| line.may_show(bounds))
            .collect();
        Painted {
            index,
            page,
            view,
            lines,
            found: Vec::new(),
            selected: Vec::new(),
            commented: Vec::new(),
        }
    }

    /// Paints the lines beside what tracked changes are on.
    fn paint_change_bars(&self, markup: Markup, window: &mut Window) {
        if !markup.shows_bars()
            || !self
                .lines
                .iter()
                .any(|line| line.placed.layout().is_changed)
        {
            return;
        }
        let (x, bars) = self.page.change_bars();
        let width = hairline(self.view.zoom) * change_bar_width(markup);
        for bar in bars {
            let at = self.view.at(x, bar.start);
            let height = (bar.end - bar.start) * self.view.zoom;
            let bounds = Bounds::new(at, size(width, height));
            window.paint_quad(fill(bounds, change_bar_color(markup)));
        }
    }

    /// Paints it from the back to the front: the lines of tables,
    /// highlights, pictures, what is found and selected, and the text over
    /// it all.
    fn paint(&self, frame: &Frame, page: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let pictures = |behind, window: &mut Window, cx: &mut App| {
            for pic in self
                .page
                .floating
                .iter()
                .filter(|pic| pic.behind() == behind)
            {
                let bounds = self.view.bounds(pic.bounds);
                paint_image(frame, pic.image, bounds, window, cx);
                if let Some(mark) = pic.mark {
                    paint_image_mark(mark, bounds, self.view.zoom, window);
                }
            }
        };
        pictures(true, window, cx);
        let repeated = self.page.repeated.iter().flat_map(|rows| &rows.cells);
        for cell in self.page.cells.iter().chain(repeated.clone()) {
            if let Some(tint) = cell.tint {
                window.paint_quad(fill(self.view.bounds(cell.bounds), tint));
            }
        }
        let editing = self
            .page
            .lines
            .iter()
            .find(|line| line.block == frame.selection.head.block)
            .and_then(|line| self.page.cells.get(line.cell?))
            .map(|cell| cell.table);
        for cell in self.page.cells.iter().chain(repeated) {
            if cell.borders || frame.marks.is_some() || editing == Some(cell.table) {
                paint_cell_edges(
                    cell,
                    self.view.bounds(cell.bounds),
                    frame.dark_paper,
                    window,
                );
            }
        }
        self.paint_change_bars(frame.layout.look().markup, window);
        for line in &self.lines {
            line.paint_highlights(window);
        }
        for (rect, color) in &self.commented {
            window.paint_quad(fill(*rect, *color));
        }
        for line in &self.lines {
            line.paint_images(frame, window, cx);
        }
        for (rects, color) in [
            (&self.found, match_color()),
            (&self.selected, selection_color()),
        ] {
            for rect in rects {
                window.paint_quad(fill(*rect, color));
            }
        }
        // The glyphs of a page are one layer, which is much less work than
        // one for each line, as nothing is between them.
        window.paint_layer(page, |window| {
            for line in &self.lines {
                let ground = frame.dark_paper.then(|| {
                    line.placed
                        .cell
                        .and_then(|c| self.page.cells.get(c))
                        .and_then(|cell| cell.tint)
                        .unwrap_or_else(dark_ground)
                });
                line.paint_text(ground, window, cx);
            }
        });
        pictures(false, window, cx);
        if let Some(marks) = &frame.marks {
            for line in &self.lines {
                if let Some(marks) = marks.get(&line.placed.block) {
                    paint_marks(marks, line, window, cx);
                    let start = marks.section_break;
                    if let Some(start) = start.filter(|_| line.placed.ends_paragraph()) {
                        let right = frame.layout.body(self.index).right();
                        let right = self.view.at(right, px(0.)).x;
                        paint_section_break(start, marks.end, line, right, window, cx);
                    }
                }
            }
        }
    }
}

/// A line of the text on a page in the window.
struct Line<'a> {
    placed: &'a PlacedLine,
    zoom: f32,
    /// The top of the line at the left edge of what it is in.
    at: Point<Pixels>,
    /// Where its text starts.
    left: Pixels,
    baseline: Pixels,
}

impl<'a> Line<'a> {
    fn new(placed: &'a PlacedLine, view: PageView) -> Self {
        let line = placed.layout();
        let at = view.at(placed.at.x, placed.at.y);
        Line {
            placed,
            zoom: view.zoom,
            at,
            left: at.x + line.left * view.zoom,
            baseline: at.y + line.baseline * view.zoom,
        }
    }

    /// Whether it can show in `view`. Lines set closer than their text is
    /// tall reach over their edges, so a line's height is let around it.
    fn may_show(&self, view: Bounds<Pixels>) -> bool {
        let line = self.placed.layout();
        let height = line.height.max(line.ascent + line.descent) * self.zoom;
        self.at.y + height * 2. > view.top() && self.at.y - height < view.bottom()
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
            if let Some(mark) = image.mark {
                paint_image_mark(mark, bounds, self.zoom, window);
            }
        }
    }

    /// Its text, and the list marker or the rule of a paragraph it starts.
    fn paint_text(&self, ground: Option<Hsla>, window: &mut Window, cx: &mut App) {
        let line = self.placed.layout();
        for piece in &line.pieces {
            paint_piece_on(
                piece,
                &self.placed.paragraph.text,
                self.start_of(piece),
                self.zoom,
                ground,
                window,
                cx,
            );
        }
        if self.placed.line > 0 {
            return;
        }
        let paragraph = &self.placed.paragraph;
        if let Some(marker) = &paragraph.marker {
            let at = point(self.at.x + marker.piece.x * self.zoom, self.baseline);
            paint_piece_on(
                &marker.piece,
                &marker.text,
                at,
                self.zoom,
                ground,
                window,
                cx,
            );
        }
        if let Some(rule) = &paragraph.rule {
            let at = self.at + point(rule.start, line.height / 2.) * self.zoom;
            let width = (rule.end - rule.start) * self.zoom;
            let bounds = Bounds::new(at, size(width, hairline(self.zoom)));
            window.paint_quad(fill(bounds, rgb(0x999999)));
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
                 changed: Option<TrackedKind>,
                 window: &mut Window,
                 cx: &mut App| {
        let mark = SharedString::from(mark.to_owned());
        let run = TextRun {
            len: mark.len(),
            font: window.text_style().font(),
            color: look.color,
            background_color: None,
            underline: (changed == Some(TrackedKind::Inserted)).then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(look.color),
                wavy: false,
            }),
            strikethrough: (changed == Some(TrackedKind::Deleted)).then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(look.color),
            }),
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
            ' ' => paint("·", look, middle(), true, None, window, cx),
            '\u{3000}' => paint("□", look, middle(), true, None, window, cx),
            '\t' => paint("→", look, start, false, None, window, cx),
            kernova_document::LINE_BREAK => paint("↵", look, start, false, None, window, cx),
            kernova_document::COLUMN_BREAK => {
                paint("······分栏符······", look, start, false, None, window, cx)
            }
            kernova_document::PAGE_BREAK => {
                paint("······分页符······", look, start, false, None, window, cx)
            }
            _ => {}
        }
    }
    if shown.placed.ends_paragraph() {
        let changed = marks.end_changed;
        paint("¶", marks.end, line.end_x(), false, changed, window, cx);
    }
}

/// Draws where a section ends, while formatting marks show: as in Word, two
/// dotted lines after the paragraph's text to the right margin, with where
/// the next section starts in their middle.
fn paint_section_break(
    start: SectionStart,
    look: MarkLook,
    shown: &Line<'_>,
    right: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let line = shown.placed.layout();
    let label = SharedString::from(match start {
        SectionStart::NextPage => "分节符(下一页)",
        SectionStart::Continuous => "分节符(连续)",
        SectionStart::EvenPage => "分节符(偶数页)",
        SectionStart::OddPage => "分节符(奇数页)",
    });
    let size = (look.size * shown.zoom * 0.85).max(px(1.));
    let run = TextRun {
        len: label.len(),
        font: window.text_style().font(),
        color: look.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(label, size, &[run], None);
    // After the paragraph mark, which is about as wide as it is tall.
    let left = shown.left + (line.end_x() + look.size) * shown.zoom;
    let label_left = left.max((left + right - shaped.width()) / 2.);
    let height = shaped.ascent + shaped.descent;
    let top = shown.baseline - shaped.ascent;
    let _ = shaped.paint(
        point(label_left, top),
        height,
        TextAlign::Left,
        None,
        window,
        cx,
    );
    let middle = top + height / 2.;
    let gap = size * 0.4;
    let label_right = label_left + shaped.width();
    for (from, to) in [(left, label_left - gap), (label_right + gap, right)] {
        let mut x = from;
        while x + px(1.) <= to {
            for y in [middle - px(1.5), middle + px(1.5)] {
                let dot = Bounds::new(point(x, y), gpui_kit::size(px(1.), px(1.)));
                window.paint_quad(fill(dot, look.color));
            }
            x += px(3.);
        }
    }
}

/// While headers and footers are edited: a dashed line where the body
/// starts or ends, with what is beyond it on its left, and on its right
/// whether that is the same as in the section before.
///
/// What they say stays as large when the page is shown small, and is then
/// wider than the margins: it goes beside the page in the window's `room`
/// if it fits there, so as not to cover the first words of the body.
fn paint_edge_mark(
    mark: &EdgeMark,
    page: Bounds<Pixels>,
    room: Bounds<Pixels>,
    view: PageView,
    window: &mut Window,
    cx: &mut App,
) {
    let color = guide_color(cx);
    let ink = ink_on(color, cx.theme().primary_foreground);
    let y = view.at(px(0.), mark.y).y;
    let mut x = page.left();
    while x < page.right() {
        let dash = px(4.).min(page.right() - x);
        window.paint_quad(fill(Bounds::new(point(x, y), size(dash, px(1.))), color));
        x += px(7.);
    }
    let mut tag = |text: SharedString, right: bool| {
        let font_size = px(11.);
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let size = size(shaped.width() + px(12.), px(20.));
        let left = match right {
            true => {
                let margin = page.right() - view.at(mark.body.1, px(0.)).x;
                let fits = page.right() + size.width <= room.right() - SCROLLBAR_WIDTH;
                match size.width > margin && fits {
                    true => page.right(),
                    false => page.right() - size.width,
                }
            }
            false => {
                let margin = view.at(mark.body.0, px(0.)).x - page.left();
                match size.width > margin && page.left() - size.width >= room.left() {
                    true => page.left() - size.width,
                    false => page.left(),
                }
            }
        };
        // On the body's side of the line, clear of the text being edited.
        let top = match mark.edge {
            PageEdge::Header => y,
            PageEdge::Footer => y + px(1.) - size.height,
        };
        let bounds = Bounds::new(point(left, top), size);
        window.paint_quad(fill(bounds, color));
        let line_height = px(14.);
        let at = bounds.origin + point(px(6.), (size.height - line_height) / 2.);
        let _ = shaped.paint(at, line_height, TextAlign::Left, None, window, cx);
    };
    tag(mark.label.clone(), false);
    if mark.linked {
        tag("与上一节相同".into(), true);
    }
}

/// Draws the edges of a table cell at `bounds` in the window: its top and
/// left ones, and its right and bottom ones
/// where no neighbour draws them, each one screen pixel wide and on whole
/// screen pixels, so that every line looks the same.
fn paint_cell_edges(cell: &CellBox, bounds: Bounds<Pixels>, dark: bool, window: &mut Window) {
    let color = if cell.borders {
        if dark && cell.tint.is_none() {
            rgb(0xa1afb0).into()
        } else {
            border_color()
        }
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
    let key = |pos: kernova_document::Position| {
        (
            frame.text.block_index(pos.block).unwrap_or(usize::MAX),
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
