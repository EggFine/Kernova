//! What the view shows: where the pages are in it, the zoom, the scroll
//! position, and the frame the element paints.

use super::{
    CommentTint, EdgeMark, Editor, EditorEvent, MAX_ZOOM, MIN_ZOOM, PAGE_GAP, SCROLLBAR_WIDTH,
    Selection, TextView, mouse::Drag,
};
use crate::actions::*;
use crate::element;
use crate::layout::{self, DocumentLayout, Look, Markup, PageStory, pt};
use gpui_kit::{Bounds, Context, Hsla, Pixels, Point, Window, point, px};
use kernova_document::{
    BlockId, Document, ImageId, PageEdge, Paragraph, Position, Range, RunProps, SectionStart,
    TrackedKind,
};
use std::collections::{HashMap, hash_map::Entry};
use std::rc::Rc;
use std::sync::Arc;

/// Everything the element needs to paint a frame. Places on pages are at
/// 100%, as in the layout.
pub(crate) struct Frame {
    pub layout: Rc<DocumentLayout>,
    pub zoom: f32,
    pub scroll: Point<Pixels>,
    /// The pages in view.
    pub pages: std::ops::Range<usize>,
    /// Their top-left corners in the view, before scrolling.
    pub corners: Vec<Point<Pixels>>,
    /// The text the cursor is in.
    pub text: TextView,
    pub selection: Selection,
    pub composition: Option<(Position, Position)>,
    pub content_size: gpui_kit::Size<Pixels>,
    /// The search matches in view to highlight, without the selected one.
    pub matches: Vec<Range>,
    /// The text in view that has comments, but for that of resolved ones.
    pub comments: Vec<CommentTint>,
    /// The ascent and descent of the text typed next, when the person chose
    /// its formatting before typing; the caret takes its height.
    pub caret_metrics: Option<(Pixels, Pixels)>,
    /// The pictures images show, ready for GPUI to decode and draw.
    pub images: Rc<HashMap<ImageId, Arc<gpui_kit::Image>>>,
    /// The header or footer being edited, and the page it is edited on.
    pub editing: Option<(usize, PageEdge)>,
    /// The header and footer of each page in view.
    pub page_stories: Vec<Vec<PageStory>>,
    /// While one of them is edited, the edges of the body of each page in
    /// view.
    pub edge_marks: Vec<Vec<EdgeMark>>,
    /// Whether the pointer is on a table column's edge, to show a resize
    /// cursor.
    pub column_cursor: bool,
    /// Whether the pointer is on a link with Ctrl held, which a click opens.
    pub link_cursor: bool,
    /// Whether the pointer is on selected text or drags it, and if so whether
    /// that is to be copied.
    pub selected_cursor: Option<bool>,
    /// Where selected text goes that is being dragged.
    pub drops: Option<(Position, bool)>,
    /// Where a dragged column edge is: its page, its x from the page's left
    /// edge, and the table's top and bottom on the page.
    pub column_guide: Option<(usize, Pixels, Pixels, Pixels)>,
    /// The formatting marks of the paragraphs in view, while they show.
    pub marks: Option<HashMap<BlockId, ParagraphMarks>>,
}

/// How to draw one formatting mark: at the size, at 100%, and in the colour of the
/// character it stands for, as Word draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkLook {
    pub size: Pixels,
    pub color: Hsla,
}

/// A paragraph's formatting marks, while they show.
#[derive(Clone, Debug)]
pub struct ParagraphMarks {
    /// The look of each space, tab and break, by byte offset.
    pub chars: HashMap<usize, MarkLook>,
    /// The paragraph mark's: the formatting the paragraph ends with, which
    /// for a paragraph of only a picture is the text's, not the picture's
    /// height.
    pub end: MarkLook,
    /// Whether it was put in or taken out, in the colour of who did it,
    /// where that is marked.
    pub end_changed: Option<TrackedKind>,
    /// Where the next section starts, if one ends with the paragraph.
    pub section_break: Option<SectionStart>,
}

impl Editor {
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = (zoom * 20.0).round() / 20.0;
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if zoom != self.zoom {
            let ratio = zoom / self.zoom;
            self.scroll = point(self.scroll.x * ratio, self.scroll.y * ratio);
            self.zoom = zoom;
            self.autoscroll = true;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
    }

    pub fn page_count(&self) -> usize {
        self.layout.as_ref().map_or(1, |layout| layout.page_count())
    }

    /// The page the cursor is on, counted from 1.
    pub fn current_page(&self) -> usize {
        self.text_view()
            .and_then(|text| text.page_of(self.selection.head))
            .map_or(1, |page| page + 1)
    }

    /// Top of a page in content coordinates (before scrolling).
    fn page_top(&self, layout: &DocumentLayout, page: usize) -> Pixels {
        PAGE_GAP * (page + 1) as f32 + layout.page_top(page) * self.zoom
    }

    /// Left of a page in content coordinates: pages are centred in the view,
    /// or below the widest one if that does not fit.
    fn page_left(&self, layout: &DocumentLayout, page: usize) -> Pixels {
        let room = self
            .viewport
            .size
            .width
            .max(self.content_size(layout).width);
        let room = room - self.comment_room();
        (room - layout.pages[page].geometry.width * self.zoom) / 2.
    }

    pub(super) fn content_size(&self, layout: &DocumentLayout) -> gpui_kit::Size<Pixels> {
        gpui_kit::size(
            layout.width() * self.zoom + PAGE_GAP * 2. + self.comment_room(),
            self.pages_height(layout).max(self.comment_reach()),
        )
    }

    /// How high all the pages are, with the gaps around them.
    pub(super) fn pages_height(&self, layout: &DocumentLayout) -> Pixels {
        let gaps = PAGE_GAP * (layout.page_count() + 1) as f32;
        layout.height() * self.zoom + gaps
    }

    /// The last page that starts at or above a height in content
    /// coordinates, or the first page.
    fn page_at(&self, layout: &DocumentLayout, y: Pixels) -> usize {
        let (mut page, mut end) = (0, layout.page_count());
        while end - page > 1 {
            let middle = page + (end - page) / 2;
            if self.page_top(layout, middle) <= y {
                page = middle;
            } else {
                end = middle;
            }
        }
        page
    }

    /// The pages in view.
    pub(super) fn visible_pages(&self, layout: &DocumentLayout) -> std::ops::Range<usize> {
        let bottom = self.scroll.y + self.viewport.size.height;
        self.page_at(layout, self.scroll.y)..self.page_at(layout, bottom) + 1
    }

    /// A point in window coordinates in content coordinates.
    pub(super) fn to_content(&self, at: Point<Pixels>) -> Point<Pixels> {
        at - self.viewport.origin + self.scroll
    }

    /// The page nearest to a point in content coordinates, or the one above
    /// it if it is between two, and the point from that page's top-left
    /// corner, at 100%.
    pub(super) fn on_page(
        &self,
        layout: &DocumentLayout,
        at: Point<Pixels>,
    ) -> (usize, Point<Pixels>) {
        let page = self.page_at(layout, at.y);
        let corner = self.page_corner(layout, page);
        (page, (at - corner) * (1.0 / self.zoom))
    }

    /// The top-left corner of a page in window coordinates.
    pub(super) fn page_in_window(&self, layout: &DocumentLayout, page: usize) -> Point<Pixels> {
        self.viewport.origin - self.scroll + self.page_corner(layout, page)
    }

    /// How far right of a page's left edge a point in window coordinates is,
    /// at 100%, whichever page it is on.
    pub(super) fn x_on_page(
        &self,
        layout: &DocumentLayout,
        page: usize,
        at: Point<Pixels>,
    ) -> Pixels {
        (self.to_content(at).x - self.page_left(layout, page)) / self.zoom
    }

    /// The top-left corner of a page in content coordinates.
    fn page_corner(&self, layout: &DocumentLayout, page: usize) -> Point<Pixels> {
        point(self.page_left(layout, page), self.page_top(layout, page))
    }

    /// A point on a page, from its top-left corner at 100%, in content
    /// coordinates.
    pub(super) fn in_content(
        &self,
        layout: &DocumentLayout,
        page: usize,
        at: Point<Pixels>,
    ) -> Point<Pixels> {
        self.page_corner(layout, page) + at * self.zoom
    }

    /// The position under a point in content coordinates.
    pub(super) fn content_hit(
        &self,
        layout: &DocumentLayout,
        at: Point<Pixels>,
    ) -> Option<(Position, bool)> {
        let (page, at) = self.on_page(layout, at);
        self.text_view()?.hit(page, at)
    }

    /// The position under a point in window coordinates.
    pub(super) fn window_hit(&self, at: Point<Pixels>) -> Option<(Position, bool)> {
        let layout = self.layout.clone()?;
        self.content_hit(&layout, self.to_content(at))
    }

    /// The cursor rectangle for a position, in window coordinates.
    pub(super) fn window_caret(&self, pos: Position) -> Option<Bounds<Pixels>> {
        self.window_caret_at(pos, false)
    }

    /// The cursor rectangle for a position, at the end of the line above
    /// when `upstream` and the position is where a line wraps.
    pub(super) fn window_caret_at(&self, pos: Position, upstream: bool) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let caret = self.text_view()?.caret(pos, upstream)?;
        let at = self.in_content(layout, caret.page, point(caret.x, caret.top));
        let size = gpui_kit::size(px(1.), caret.height * self.zoom);
        Some(Bounds::new(self.viewport.origin - self.scroll + at, size))
    }

    pub(super) fn clamp_scroll(&mut self, layout: &DocumentLayout) {
        let content = self.content_size(layout);
        let max_x = (content.width - self.viewport.size.width).max(px(0.));
        let max_y = (content.height - self.viewport.size.height).max(px(0.));
        self.scroll.x = self.scroll.x.clamp(px(0.), max_x);
        self.scroll.y = self.scroll.y.clamp(px(0.), max_y);
    }

    /// Scrolls as far as it takes for a position to be in view, clear of the
    /// view's edges.
    pub(super) fn reveal(&mut self, layout: &DocumentLayout, at: Position, upstream: bool) {
        let caret = self.text_view().and_then(|text| text.caret(at, upstream));
        let Some(caret) = caret else {
            return;
        };
        let Point { x, y: top } = self.in_content(layout, caret.page, point(caret.x, caret.top));
        let bottom = top + caret.height * self.zoom;
        let margin = px(24.).min(self.viewport.size.height / 4.);
        if top - margin < self.scroll.y {
            self.scroll.y = top - margin;
        } else if bottom + margin > self.scroll.y + self.viewport.size.height {
            self.scroll.y = bottom + margin - self.viewport.size.height;
        }
        if x < self.scroll.x + margin {
            self.scroll.x = x - margin;
        } else if x + margin > self.scroll.x + self.viewport.size.width {
            self.scroll.x = x + margin - self.viewport.size.width;
        }
    }

    /// The layout of the document as it is now.
    pub(super) fn lay_out(&mut self, window: &Window) -> Rc<DocumentLayout> {
        let fonts = self.font_book(window);
        let changes = std::mem::take(&mut self.not_laid_out);
        let text_system = window.text_system();
        match &mut self.layout {
            Some(layout) => {
                if !changes.is_empty() || *layout.look() != self.look {
                    let layout = Rc::make_mut(layout);
                    layout.meet(&self.look.authors);
                    layout.update(&self.doc, &fonts, text_system, &changes);
                    layout.set_look(&self.doc, self.look.clone(), &fonts, text_system);
                }
                layout.clone()
            }
            None => {
                let look = self.look.clone();
                let layout = DocumentLayout::with_look(&self.doc, look, &fonts, text_system);
                self.layout.insert(Rc::new(layout)).clone()
            }
        }
    }

    /// The layout of the document as it is now, with the selection and the
    /// text it is in made to fit it.
    pub(super) fn laid_out(&mut self, window: &Window) -> Rc<DocumentLayout> {
        let layout = self.lay_out(window);
        let selection = self.selection;
        let (anchor, head) = (self.clamp(selection.anchor), self.clamp(selection.head));
        if (anchor, head) != (selection.anchor, selection.head) {
            self.selection = Selection {
                anchor,
                head,
                upstream: false,
            };
        }
        self.follow_page_text(&layout, window);
        layout
    }

    /// Lays out the document if it changed and prepares a frame. Called by
    /// the element before painting.
    pub(crate) fn prepare_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        self.viewport = bounds;
        let layout = self.laid_out(window);
        let fonts = self.font_book(window);
        let text = (self.text_view()).unwrap_or_else(|| TextView::body(layout.clone()));
        let caret_metrics = self
            .pending
            .as_ref()
            .filter(|_| self.selection.is_collapsed())
            .and_then(|props| {
                let paragraph = self.doc.paragraph(self.selection.head.block)?;
                Some(layout::text_metrics(
                    &self.doc,
                    &fonts,
                    window.text_system(),
                    paragraph,
                    props,
                ))
            });
        self.make_comment_room(&layout, window, cx);
        if self.autoscroll {
            self.autoscroll = false;
            self.reveal(&layout, self.selection.head, self.selection.upstream);
        }
        self.clamp_scroll(&layout);
        let pages = (layout.page_count(), self.current_page());
        if pages != self.pages_reported {
            self.pages_reported = pages;
            cx.emit(EditorEvent::PagesChanged);
        }
        let visible = self.visible_pages(&layout);
        self.describe_text(&layout, &visible, window);
        let composition = self.composition.as_ref().map(|composition| {
            (
                Position::new(composition.block, composition.range.start),
                Position::new(composition.block, composition.range.end),
            )
        });
        let page_stories: Vec<Vec<PageStory>> = (visible.clone())
            .map(|page| self.page_stories(&layout, page, window))
            .collect();
        let editing = self.page_text.as_ref().map(|edit| (edit.page, edit.edge));
        let edge_marks = match editing {
            Some(_) => (visible.clone())
                .map(|page| self.edge_marks(&layout, page))
                .collect(),
            None => Vec::new(),
        };
        let marks = self
            .show_marks
            .then(|| self.marks_on(&layout, visible.clone(), &page_stories));
        let corners = (visible.clone())
            .map(|page| self.page_corner(&layout, page))
            .collect();
        let matches = self.matches_on(&layout, visible.clone());
        let comments = self.comment_tints(&layout, &visible);
        Frame {
            zoom: self.zoom,
            content_size: self.content_size(&layout),
            layout,
            scroll: self.scroll,
            corners,
            pages: visible,
            text,
            selection: self.selection,
            composition,
            matches,
            comments,
            caret_metrics,
            images: self.gpui_images(),
            editing,
            page_stories,
            edge_marks,
            column_cursor: self.column_hover.is_some()
                || matches!(self.drag, Some(Drag::Column { .. })),
            selected_cursor: match self.drag {
                Some(Drag::Selected { copies, .. }) => Some(copies),
                Some(Drag::Held { .. }) => Some(false),
                Some(_) => None,
                None => self.selected_hover.then_some(false),
            },
            drops: match self.drag {
                Some(Drag::Selected { to, upstream, .. }) => Some((to, upstream)),
                _ => None,
            },
            link_cursor: self.bar_hover
                || self.hovered_link.as_ref().is_some_and(|link| link.ready),
            column_guide: match self.drag {
                Some(Drag::Column { border, x }) => {
                    Some((border.page, x, border.top, border.bottom))
                }
                _ => None,
            },
            marks,
        }
    }

    /// The formatting marks of the paragraphs on the pages `pages`.
    fn marks_on(
        &self,
        layout: &DocumentLayout,
        pages: std::ops::Range<usize>,
        stories: &[Vec<PageStory>],
    ) -> HashMap<BlockId, ParagraphMarks> {
        let mut marks = HashMap::new();
        let stories = stories.iter().flatten();
        let stories = stories.flat_map(|story| &story.layout.pages);
        for page in layout.pages[pages].iter().chain(stories) {
            let repeated = page.repeated.iter().flat_map(|rows| &rows.lines);
            for line in page.lines.iter().chain(repeated) {
                if let Entry::Vacant(entry) = marks.entry(line.block)
                    && let Some(paragraph) = layout
                        .shown_paragraph(line.block)
                        .or_else(|| self.doc.paragraph(line.block))
                {
                    let marks = entry.insert(paragraph_marks(&self.doc, paragraph));
                    if self.look.markup == Markup::All {
                        marks.show_change(paragraph, &self.look);
                    }
                    marks.section_break = paragraph.section.and_then(|id| {
                        let mut spans = self.doc.section_spans().into_iter();
                        let next = spans.find(|span| span.id == id).and(spans.next())?;
                        Some(self.doc.section(next.id)?.start)
                    });
                }
            }
        }
        marks
    }

    /// The search matches on the pages `pages`, but the selected one, which
    /// shows as the selection.
    fn matches_on(&self, layout: &DocumentLayout, pages: std::ops::Range<usize>) -> Vec<Range> {
        let Some(search) = &self.search else {
            return Vec::new();
        };
        let matches = &search.matches;
        let first = matches.partition_point(|found| {
            layout
                .page_of(found.end)
                .is_some_and(|page| page < pages.start)
        });
        let (start, end) = self.ordered_selection();
        let selected = Range::new(start, end);
        matches[first..]
            .iter()
            .take_while(|found| {
                layout
                    .page_of(found.start)
                    .is_some_and(|page| page < pages.end)
            })
            .filter(|found| **found != selected)
            .copied()
            .collect()
    }

    pub fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + 0.1, cx);
    }

    pub fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom - 0.1, cx);
    }

    pub fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(1.0, cx);
    }

    /// Zooms so that a page is as wide as the view, as Word's 页宽 does.
    pub fn zoom_to_page_width(&mut self, cx: &mut Context<Self>) {
        let room = self.viewport.size.width - PAGE_GAP * 2. - SCROLLBAR_WIDTH;
        let page = self.page_size_here().width;
        if room > px(0.) && page > px(0.) {
            self.fit_zoom(room / page, cx);
        }
    }

    /// Zooms so that a whole page shows, as Word's 单页 does.
    pub fn zoom_to_whole_page(&mut self, cx: &mut Context<Self>) {
        let room = self.viewport.size - gpui_kit::size(PAGE_GAP * 2., PAGE_GAP * 2.);
        let gpui_kit::Size { width, height } = self.page_size_here();
        if room.width > px(0.) && room.height > px(0.) && width > px(0.) && height > px(0.) {
            self.fit_zoom((room.width / width).min(room.height / height), cx);
        }
    }

    /// The size of the paper the cursor is on.
    fn page_size_here(&self) -> gpui_kit::Size<Pixels> {
        let section = self.doc.section(self.section_here());
        let page = section.map_or(self.doc.page(), |section| &section.page);
        gpui_kit::size(pt(page.width), pt(page.height))
    }

    /// Sets a zoom worked out to fit the view, a whole per cent below it so
    /// that what is meant to fit does.
    fn fit_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = ((zoom * 100.0).floor() / 100.0).clamp(MIN_ZOOM, MAX_ZOOM);
        if zoom != self.zoom {
            let ratio = zoom / self.zoom;
            self.scroll = point(self.scroll.x * ratio, self.scroll.y * ratio);
            self.zoom = zoom;
            self.autoscroll = true;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
    }
}

/// The characters that have a formatting mark.
fn has_mark(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{3000}' | '\t' | kernova_document::LINE_BREAK | kernova_document::PAGE_BREAK
    )
}

/// What a paragraph's formatting marks look like.
pub(crate) fn paragraph_marks(doc: &Document, paragraph: &Paragraph) -> ParagraphMarks {
    let look = |props: &RunProps| MarkLook {
        size: pt(props.font_size.unwrap_or(layout::DEFAULT_FONT_SIZE_PT)),
        color: element::mark_color(props.color),
    };
    let mut chars = HashMap::new();
    let mut start = 0;
    for run in &paragraph.runs {
        let props = doc.effective_run_props(paragraph, &run.props);
        for (index, c) in run.text.char_indices() {
            if has_mark(c) {
                chars.insert(start + index, look(&props));
            }
        }
        start += run.text.len();
    }
    let end = look(&doc.effective_run_props(paragraph, &paragraph.props_at(paragraph.len())));
    ParagraphMarks {
        chars,
        end,
        end_changed: None,
        section_break: None,
    }
}

impl ParagraphMarks {
    /// Shows what was done to the mark that ends a paragraph, as to text.
    fn show_change(&mut self, paragraph: &Paragraph, look: &Look) {
        let (inserted, deleted) = (paragraph.mark_inserted(), paragraph.mark_deleted());
        let done = match (deleted, inserted) {
            (Some(edit), _) => Some((TrackedKind::Deleted, edit)),
            (None, Some(edit)) => Some((TrackedKind::Inserted, edit)),
            (None, None) => None,
        };
        if let Some((kind, edit)) = done {
            self.end_changed = Some(kind);
            self.end.color = look.color_of(edit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Color, IMAGE_CHAR, InlineImage, Run};

    #[test]
    fn formatting_marks_take_their_characters_size_and_colour() {
        let red = Color::rgb(0xFF, 0, 0);
        let big_red = RunProps {
            font_size: Some(20.0),
            color: Some(red),
            ..RunProps::default()
        };
        let picture = RunProps {
            image: Some(InlineImage {
                image: ImageId(1),
                width: 300.0,
                height: 200.0,
            }),
            ..RunProps::default()
        };
        let mut builder = Document::builder();
        builder.push(
            Paragraph::new()
                .with_run(Run::new("黑字 "))
                .with_run(Run::styled("红 字", big_red)),
        );
        builder.push(Paragraph::new().with_run(Run::styled(IMAGE_CHAR.to_string(), picture)));
        let doc = builder.build();
        let paragraphs: Vec<&Paragraph> = doc
            .blocks()
            .iter()
            .filter_map(|block| block.as_paragraph())
            .collect();

        let text = paragraph_marks(&doc, paragraphs[0]);
        let black_space = text.chars[&"黑字".len()];
        assert_eq!(black_space.size, pt(10.5));
        assert_eq!(black_space.color, element::mark_color(None));
        let red_space = text.chars[&"黑字 红".len()];
        assert_eq!(red_space.size, pt(20.0));
        assert_eq!(red_space.color, element::mark_color(Some(red)));
        assert_eq!(text.end, red_space, "¶ as the paragraph ends");

        // A paragraph of only a picture: ¶ is the text's size, as in Word,
        // not the picture's height.
        let image = paragraph_marks(&doc, paragraphs[1]);
        assert_eq!(image.end.size, pt(10.5));
        assert!(image.chars.is_empty());
    }
}
