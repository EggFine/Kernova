//! What the view shows: where the pages are in it, the zoom, the scroll
//! position, and the frame the element paints.

use super::{
    Editor, EditorEvent, MAX_ZOOM, MIN_ZOOM, PAGE_GAP, SCROLLBAR_WIDTH, Selection,
    mouse::Drag,
    page_text::{PageTextKind, page_text_height},
};
use crate::actions::*;
use crate::element;
use crate::fonts::FontBook;
use crate::layout::{self, DocumentLayout, Scale};
use gpui_kit::{Bounds, Context, Hsla, Pixels, Point, Window, point, px};
use kernova_document::{BlockId, Document, ImageId, Paragraph, Position, Range, RunProps};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Everything the element needs to paint a frame.
pub(crate) struct Frame {
    pub layout: Rc<DocumentLayout>,
    pub scroll: Point<Pixels>,
    pub page_left: Pixels,
    pub selection: Selection,
    pub composition: Option<(Position, Position)>,
    pub content_size: gpui_kit::Size<Pixels>,
    /// The search matches to highlight, and which one is selected.
    pub matches: Option<(Rc<Vec<Range>>, Option<usize>)>,
    /// The ascent and descent of the text typed next, when the person chose
    /// its formatting before typing; the caret takes its height.
    pub caret_metrics: Option<(Pixels, Pixels)>,
    /// The pictures images show, ready for GPUI to decode and draw.
    pub images: Rc<HashMap<ImageId, Arc<gpui_kit::Image>>>,
    /// The header or footer being edited, and the page it is edited on,
    /// which shows it in an input instead of drawing it.
    pub page_text_edit: Option<(PageTextKind, usize)>,
    /// The height of a header or footer line, in pixels.
    pub page_text_height: Pixels,
    /// The header and footer of each page in view.
    pub page_texts: Vec<(usize, Vec<layout::PageTextLine>)>,
    /// Whether the pointer is on a table column's edge, to show a resize
    /// cursor.
    pub column_cursor: bool,
    /// Whether the pointer is on a link with Ctrl held, which a click opens.
    pub link_cursor: bool,
    /// Where a dragged column edge is: its page, its x from the page's left
    /// edge, and the table's top and bottom on the page.
    pub column_guide: Option<(usize, Pixels, Pixels, Pixels)>,
    /// The paragraphs' formatting marks, while they show.
    pub marks: Option<DocumentMarks>,
}

/// How to draw one formatting mark: at the size and in the colour of the
/// character it stands for, as Word draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkLook {
    pub size: Pixels,
    pub color: Hsla,
}

/// A paragraph's formatting marks, while they show.
#[derive(Clone, Debug)]
pub struct ParagraphMarks {
    pub text: String,
    /// The look of each space, tab and break, by byte offset.
    pub chars: HashMap<usize, MarkLook>,
    /// The paragraph mark's: the formatting the paragraph ends with, which
    /// for a paragraph of only a picture is the text's, not the picture's
    /// height.
    pub end: MarkLook,
}

/// Every paragraph's formatting marks, by its block.
pub type DocumentMarks = Rc<HashMap<BlockId, ParagraphMarks>>;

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
        self.layout.as_ref().map_or(1, |layout| layout.page_count)
    }

    /// The page the cursor is on, counted from 1.
    pub fn current_page(&self) -> usize {
        self.layout
            .as_ref()
            .and_then(|layout| layout.page_of(self.selection.head))
            .map_or(1, |page| page + 1)
    }

    /// Top of a page in content coordinates (before scrolling).
    pub(super) fn page_top(&self, layout: &DocumentLayout, page: usize) -> Pixels {
        PAGE_GAP + (layout.geometry.height + PAGE_GAP) * page as f32
    }

    /// Left of the pages in content coordinates.
    pub(super) fn page_left(&self, layout: &DocumentLayout) -> Pixels {
        let free = self.viewport.size.width - layout.geometry.width;
        if free > PAGE_GAP * 2. {
            free / 2.
        } else {
            PAGE_GAP
        }
    }

    pub(super) fn content_size(&self, layout: &DocumentLayout) -> gpui_kit::Size<Pixels> {
        gpui_kit::size(
            layout.geometry.width + PAGE_GAP * 2.,
            PAGE_GAP + (layout.geometry.height + PAGE_GAP) * layout.page_count as f32,
        )
    }

    /// The position under a point in content coordinates.
    pub(super) fn content_hit(
        &self,
        layout: &DocumentLayout,
        at: Point<Pixels>,
    ) -> Option<(Position, bool)> {
        let stride = layout.geometry.height + PAGE_GAP;
        let page = ((at.y - PAGE_GAP) / stride).floor().max(0.0) as usize;
        let page = page.min(layout.page_count.saturating_sub(1));
        let local = point(
            at.x - self.page_left(layout),
            at.y - self.page_top(layout, page),
        );
        layout.hit(page, local)
    }

    /// The position under a point in window coordinates.
    pub(super) fn window_hit(&self, at: Point<Pixels>) -> Option<(Position, bool)> {
        let layout = self.layout.clone()?;
        let content = at - self.viewport.origin + self.scroll;
        self.content_hit(&layout, content)
    }

    /// The cursor rectangle for a position, in window coordinates.
    pub(super) fn window_caret(&self, pos: Position) -> Option<Bounds<Pixels>> {
        self.window_caret_at(pos, false)
    }

    /// The cursor rectangle for a position, at the end of the line above
    /// when `upstream` and the position is where a line wraps.
    pub(super) fn window_caret_at(&self, pos: Position, upstream: bool) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let caret = layout.caret(pos, upstream)?;
        let origin = self.viewport.origin - self.scroll
            + point(
                self.page_left(layout) + caret.x,
                self.page_top(layout, caret.page) + caret.top,
            );
        Some(Bounds::new(origin, gpui_kit::size(px(1.), caret.height)))
    }

    pub(super) fn clamp_scroll(&mut self, layout: &DocumentLayout) {
        let content = self.content_size(layout);
        let max_x = (content.width - self.viewport.size.width).max(px(0.));
        let max_y = (content.height - self.viewport.size.height).max(px(0.));
        self.scroll.x = self.scroll.x.clamp(px(0.), max_x);
        self.scroll.y = self.scroll.y.clamp(px(0.), max_y);
    }

    /// Lays out the document if it changed and prepares a frame. Called by
    /// the element before painting.
    pub(crate) fn prepare_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let fonts = self
            .fonts
            .get_or_insert_with(|| FontBook::new(window.text_system().all_font_names()))
            .clone();
        self.viewport = bounds;
        let key = (self.revision, self.zoom.to_bits());
        if self.layout.is_none() || self.layout_key != Some(key) {
            let layout = layout::layout_document(
                &self.doc,
                &fonts,
                window.text_system(),
                Scale(self.zoom),
                &mut self.cache,
            );
            self.layout = Some(Rc::new(layout));
            self.layout_key = Some(key);
        }
        let layout = self.layout.clone().expect("laid out above");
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
                    Scale(self.zoom),
                    paragraph,
                    props,
                ))
            });
        if self.selection.head != self.clamp(self.selection.head)
            || self.selection.anchor != self.clamp(self.selection.anchor)
        {
            self.selection = Selection {
                anchor: self.clamp(self.selection.anchor),
                head: self.clamp(self.selection.head),
                upstream: false,
            };
        }
        if self.autoscroll {
            self.autoscroll = false;
            if let Some(caret) = layout.caret(self.selection.head, self.selection.upstream) {
                let top = self.page_top(&layout, caret.page) + caret.top;
                let bottom = top + caret.height;
                let margin = px(24.).min(self.viewport.size.height / 4.);
                if top - margin < self.scroll.y {
                    self.scroll.y = top - margin;
                } else if bottom + margin > self.scroll.y + self.viewport.size.height {
                    self.scroll.y = bottom + margin - self.viewport.size.height;
                }
                let x = self.page_left(&layout) + caret.x;
                if x < self.scroll.x + margin {
                    self.scroll.x = x - margin;
                } else if x + margin > self.scroll.x + self.viewport.size.width {
                    self.scroll.x = x + margin - self.viewport.size.width;
                }
            }
        }
        self.clamp_scroll(&layout);
        let pages = (layout.page_count, self.current_page());
        if pages != self.pages_reported {
            self.pages_reported = pages;
            cx.emit(EditorEvent::PagesChanged);
        }
        let composition = self.composition.as_ref().map(|composition| {
            (
                Position::new(composition.block, composition.range.start),
                Position::new(composition.block, composition.range.end),
            )
        });
        let page_texts = if self.doc.header_footer().is_empty() && self.page_text.is_none() {
            Vec::new()
        } else {
            let stride = layout.geometry.height + PAGE_GAP;
            let first = ((self.scroll.y - PAGE_GAP) / stride).floor().max(0.0) as usize;
            let last = ((self.scroll.y + self.viewport.size.height) / stride).ceil() as usize;
            (first..=last.min(layout.page_count.saturating_sub(1)))
                .map(|page| {
                    let lines = layout::page_texts(
                        &self.doc,
                        &fonts,
                        window.text_system(),
                        Scale(self.zoom),
                        page,
                        layout.page_count,
                    );
                    (page, lines)
                })
                .collect()
        };
        Frame {
            page_left: self.page_left(&layout),
            content_size: self.content_size(&layout),
            layout,
            scroll: self.scroll,
            selection: self.selection,
            composition,
            matches: self.search.as_ref().map(|search| {
                let current = self.current_match(&search.matches);
                (search.matches.clone(), current)
            }),
            caret_metrics,
            images: self.gpui_images(),
            page_text_edit: self.page_text.as_ref().map(|edit| (edit.kind, edit.page)),
            page_text_height: page_text_height(Scale(self.zoom)),
            page_texts,
            column_cursor: self.column_hover.is_some()
                || matches!(self.drag, Some(Drag::Column { .. })),
            link_cursor: self.hovered_link.as_ref().is_some_and(|link| link.ready),
            column_guide: match self.drag {
                Some(Drag::Column { border, x }) => {
                    Some((border.page, x, border.top, border.bottom))
                }
                _ => None,
            },
            marks: self.marks_text(),
        }
    }

    /// The paragraphs' formatting marks while they show, kept while the
    /// document and the zoom stay the same.
    fn marks_text(&mut self) -> Option<DocumentMarks> {
        if !self.show_marks {
            self.marks_text = None;
            return None;
        }
        if let Some((revision, zoom, marks)) = &self.marks_text
            && *revision == self.revision
            && *zoom == self.zoom
        {
            return Some(marks.clone());
        }
        let scale = Scale(self.zoom);
        let marks: HashMap<BlockId, ParagraphMarks> = self
            .doc
            .blocks()
            .iter()
            .filter_map(|block| {
                let paragraph = block.as_paragraph()?;
                Some((block.id, paragraph_marks(&self.doc, paragraph, scale)))
            })
            .collect();
        let marks = Rc::new(marks);
        self.marks_text = Some((self.revision, self.zoom, marks.clone()));
        Some(marks)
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
        let page = layout::Scale(1.0).pt(self.doc.page().width);
        if room > px(0.) && page > px(0.) {
            self.fit_zoom(room / page, cx);
        }
    }

    /// Zooms so that a whole page shows, as Word's 单页 does.
    pub fn zoom_to_whole_page(&mut self, cx: &mut Context<Self>) {
        let room = self.viewport.size - gpui_kit::size(PAGE_GAP * 2., PAGE_GAP * 2.);
        let page = self.doc.page();
        let (width, height) = (
            layout::Scale(1.0).pt(page.width),
            layout::Scale(1.0).pt(page.height),
        );
        if room.width > px(0.) && room.height > px(0.) && width > px(0.) && height > px(0.) {
            self.fit_zoom((room.width / width).min(room.height / height), cx);
        }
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

/// What a paragraph's formatting marks look like at a zoom.
pub(crate) fn paragraph_marks(
    doc: &Document,
    paragraph: &Paragraph,
    scale: Scale,
) -> ParagraphMarks {
    let look = |props: &RunProps| MarkLook {
        size: scale.pt(props.font_size.unwrap_or(layout::DEFAULT_FONT_SIZE_PT)),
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
    let text = paragraph.text();
    let end = look(&doc.effective_run_props(paragraph, &paragraph.props_at(text.len())));
    ParagraphMarks { text, chars, end }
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
        let scale = Scale(1.0);
        let paragraphs: Vec<&Paragraph> = doc
            .blocks()
            .iter()
            .filter_map(|block| block.as_paragraph())
            .collect();

        let text = paragraph_marks(&doc, paragraphs[0], scale);
        let black_space = text.chars[&"黑字".len()];
        assert_eq!(black_space.size, scale.pt(10.5));
        assert_eq!(black_space.color, element::mark_color(None));
        let red_space = text.chars[&"黑字 红".len()];
        assert_eq!(red_space.size, scale.pt(20.0));
        assert_eq!(red_space.color, element::mark_color(Some(red)));
        assert_eq!(text.end, red_space, "¶ as the paragraph ends");

        // A paragraph of only a picture: ¶ is the text's size, as in Word,
        // not the picture's height.
        let image = paragraph_marks(&doc, paragraphs[1], Scale(2.0));
        assert_eq!(image.end.size, Scale(2.0).pt(10.5));
        assert!(image.chars.is_empty());
    }
}
