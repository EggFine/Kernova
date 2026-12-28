//! Texts beside the body, laid out where they show: headers and footers.

use super::fields::FieldValues;
use super::markup::Look;
use super::sections::PAGE_KINDS;
use super::update::Source;
use super::{DocumentLayout, PageGeometry};
use crate::fonts::FontBook;
use gpui_kit::{Pixels, Point, SharedString, WindowTextSystem, point, px};
use kernova_document::{Block, Changes, Document, PageEdge, Paragraph, StoryId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The most layouts of headers and footers that are kept.
const MOST_KEPT: usize = 256;

/// A header or footer on a page.
#[derive(Clone, Debug)]
pub struct PageStory {
    pub story: StoryId,
    pub edge: PageEdge,
    /// Where its top-left corner is on the page.
    pub at: Point<Pixels>,
    /// Its text, on a page of its own that is as wide and as tall as it is.
    pub layout: Rc<DocumentLayout>,
}

/// Stories as they were laid out: each for a width and for what its fields
/// show.
#[derive(Clone, Debug, Default)]
pub(super) struct Stories(RefCell<HashMap<Shown, Rc<DocumentLayout>>>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Shown {
    story: StoryId,
    edge: PageEdge,
    // A shared header may appear on sheets of equal text width but
    // different heights, page margins and distances from the paper edge.
    geometry: [u32; 8],
    fields: Vec<SharedString>,
}

impl Stories {
    /// Forgets those that a change touched.
    pub fn forget(&mut self, changes: &Changes) {
        let kept = self.0.get_mut();
        if !changes.styles.is_empty() || !changes.lists.is_empty() {
            kept.clear();
        }
        kept.retain(|shown, layout| {
            !changes.stories.contains(&shown.story)
                && !changes
                    .tables
                    .iter()
                    .any(|table| layout.tables.contains_key(table))
        });
    }

    /// A story laid out for a page with these values.
    pub fn get(
        &self,
        story: StoryId,
        edge: PageEdge,
        geometry: &PageGeometry,
        values: FieldValues,
        source: Source<'_>,
    ) -> Option<Rc<DocumentLayout>> {
        let blocks = source.doc.story(story)?;
        let paragraphs = blocks.iter().filter_map(Block::as_paragraph);
        let shown = Shown {
            story,
            edge,
            geometry: [
                geometry.width,
                geometry.height,
                geometry.margin_left,
                geometry.margin_top,
                geometry.content_width,
                geometry.content_height,
                geometry.header,
                geometry.footer,
            ]
            .map(|length| f32::from(length).to_bits()),
            fields: paragraphs
                .flat_map(|paragraph: &Paragraph| values.texts(paragraph))
                .collect(),
        };
        if let Some(layout) = self.0.borrow().get(&shown) {
            return Some(layout.clone());
        }
        let layout = Rc::new(source.story(blocks, geometry, values, Some(edge)));
        let mut kept = self.0.borrow_mut();
        if kept.len() >= MOST_KEPT {
            kept.clear();
        }
        kept.insert(shown, layout.clone());
        Some(layout)
    }
}

impl Source<'_> {
    fn on_its_own(self, blocks: &[Block], width: Pixels) -> DocumentLayout {
        let page = PageGeometry {
            content_width: width,
            ..PageGeometry::new(self.doc.page())
        };
        self.story(blocks, &page, FieldValues::SAMPLE, None)
    }
}

impl DocumentLayout {
    /// A text beside the body on its own, in lines `width` wide at most.
    pub fn of_story(
        doc: &Document,
        story: StoryId,
        width: Pixels,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Option<DocumentLayout> {
        let source = Source {
            doc,
            fonts,
            text_system,
            look: &Look::default(),
        };
        Some(source.on_its_own(doc.story(story)?, width))
    }

    /// The body on its own, in lines `width` wide at most, whatever its
    /// pages are.
    pub fn of_body(
        doc: &Document,
        width: Pixels,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> DocumentLayout {
        let source = Source {
            doc,
            fonts,
            text_system,
            look: &Look::default(),
        };
        source.on_its_own(doc.blocks(), width)
    }

    /// The header and the footer of a page. `doc` is the document this is
    /// the layout of.
    pub fn page_stories(
        &self,
        page: usize,
        doc: &Document,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Vec<PageStory> {
        let sheet = self.sheets[page];
        let section = &self.sections[sheet.section];
        let edges = section.edges(sheet.kind);
        let geometry = &section.geometry;
        let mut stories = Vec::new();
        for edge in [PageEdge::Header, PageEdge::Footer] {
            let Some(story) = edges.get(edge) else {
                continue;
            };
            let values = self.field_values(page);
            let source = Source {
                doc,
                fonts,
                text_system,
                look: &self.look,
            };
            let Some(layout) = self.stories.get(story, edge, geometry, values, source) else {
                continue;
            };
            let top = match edge {
                PageEdge::Header => geometry.header,
                PageEdge::Footer => geometry.height - geometry.footer - layout.height(),
            };
            stories.push(PageStory {
                story,
                edge,
                at: point(geometry.margin_left, top),
                layout,
            });
        }
        let footer = stories
            .iter()
            .find(|s| s.edge == PageEdge::Footer)
            .map(|s| s.at.y);
        if let Some(notes) = Self::notes(
            &self.pages[page],
            page + 1 == self.pages.len(),
            doc,
            fonts,
            text_system,
            footer,
        ) {
            stories.push(notes);
        }
        stories
    }

    // Reuse the normal paragraph shaper for both print and screen. Anchors
    // determine the sheet of a footnote. Endnotes follow the final page.
    pub(super) fn notes(
        page: &super::Page,
        last: bool,
        doc: &Document,
        fonts: &FontBook,
        system: &WindowTextSystem,
        footer: Option<Pixels>,
    ) -> Option<PageStory> {
        use kernova_document::{DocumentBuilder, NumberFormat, Run, RunProps, scholar::Content};
        let geometry = page.geometry;
        let mut paragraphs = Vec::new();
        let mut foot = 0;
        let mut tail = 0;
        let mut push = |run: &Run, end: bool, here: bool| {
            let Some(Content::Note { end: kind, spans }) = run.props.content() else {
                return;
            };
            if *kind != end {
                return;
            }
            let label = if end {
                tail += 1;
                NumberFormat::LowerRoman.write(tail)
            } else {
                foot += 1;
                if !here {
                    return;
                }
                foot.to_string()
            };
            let mut p = Paragraph::new();
            p.push(Run::styled(
                format!("{label}  "),
                RunProps {
                    font_size: Some(8.),
                    bold: Some(true),
                    ..Default::default()
                },
            ));
            for span in spans {
                p.push(Run::styled(
                    &span.text,
                    RunProps {
                        bold: Some(span.bold),
                        italic: Some(span.italic),
                        underline: Some(span.underline),
                        font_size: Some(9.),
                        ..Default::default()
                    },
                ));
            }
            paragraphs.push(p);
        };
        // Reference marks are numbered through the document. Only count
        // earlier references when this sheet has one. A paragraph spanning
        // multiple pages contributes only the marks on its visible lines.
        let mut ranges = HashMap::new();
        let mut any = false;
        for line in &page.lines {
            let range = &line.layout().range;
            let section = ranges.entry(line.block).or_insert_with(|| {
                any |= doc.paragraph(line.block).is_some_and(|p| {
                    p.runs.iter().any(|r| {
                        matches!(r.props.content(), Some(Content::Note { end: false, .. }))
                    })
                });
                range.clone()
            });
            section.end = section.end.max(range.end);
        }
        if any {
            for (block, p) in doc.paragraphs() {
                let mut offset = 0;
                for run in &p.runs {
                    push(
                        run,
                        false,
                        ranges.get(&block).is_some_and(|r| r.contains(&offset)),
                    );
                    offset += run.text.len();
                }
            }
        }
        if last {
            for (_, p) in doc.paragraphs() {
                for run in &p.runs {
                    push(run, true, true);
                }
            }
        }
        if paragraphs.is_empty() {
            return None;
        }
        let notes = DocumentBuilder {
            paragraphs,
            ..Default::default()
        }
        .build();
        let layout = Rc::new(Self::of_body(&notes, geometry.content_width, fonts, system));
        let end = footer.map_or(geometry.height - px(15.), |at| at - px(5.));
        let top =
            (geometry.margin_top + geometry.content_height + px(4.)).min(end - layout.height());
        Some(PageStory {
            story: StoryId::BODY,
            edge: PageEdge::Footer,
            at: point(geometry.margin_left, top),
            layout,
        })
    }

    /// Whether any page has a header or a footer.
    pub fn has_page_stories(&self) -> bool {
        self.sections.iter().any(|section| {
            PAGE_KINDS.iter().any(|kind| {
                let edges = section.edges(*kind);
                edges.header.is_some() || edges.footer.is_some()
            })
        })
    }

    /// The height a story takes at a page's edge.
    pub(super) fn story_height(
        &self,
        story: StoryId,
        edge: PageEdge,
        geometry: &PageGeometry,
        source: Source<'_>,
    ) -> Pixels {
        let layout = (self.stories).get(story, edge, geometry, FieldValues::SAMPLE, source);
        layout.map_or(px(0.), |layout| layout.height())
    }
}
