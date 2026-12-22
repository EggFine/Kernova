//! The sections of a document as its pages are filled: what their pages are
//! like, and which page of the document each is.

use super::pages::{FlowPoint, PageGeometry};
use gpui_kit::{Bounds, Pixels, Size, px, size};
use kernova_document::{NumberFormat, PageEdge, PageKind, SectionStart, StoryId};
use std::ops::Range;
use std::rc::Rc;

/// The least height left for text between a page's header and footer.
const LEAST_BODY: Pixels = px(20.);
/// The height of a page that text never gets to the end of.
const ENDLESS: Pixels = px(1e6);

/// A stretch of the blocks whose pages are alike.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SectionLayout {
    pub blocks: Range<usize>,
    /// The paper and margins of its pages.
    pub geometry: PageGeometry,
    pub start: SectionStart,
    /// The left and right edges of its columns, from the left margin.
    pub columns: Rc<[Range<Pixels>]>,
    pub first_page_number: Option<u32>,
    pub number_format: NumberFormat,
    pub different_first_page: bool,
    /// The header and the footer of its pages of each kind.
    pub stories: [Edges; 3],
    /// The part of its pages of each kind between header and footer.
    pub bodies: [Bounds<Pixels>; 3],
}

/// The header and the footer of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Edges {
    pub header: Option<StoryId>,
    pub footer: Option<StoryId>,
}

impl Edges {
    pub fn get(&self, edge: PageEdge) -> Option<StoryId> {
        match edge {
            PageEdge::Header => self.header,
            PageEdge::Footer => self.footer,
        }
    }
}

pub(super) const PAGE_KINDS: [PageKind; 3] = [PageKind::Usual, PageKind::First, PageKind::Even];

fn index(kind: PageKind) -> usize {
    match kind {
        PageKind::Usual => 0,
        PageKind::First => 1,
        PageKind::Even => 2,
    }
}

impl SectionLayout {
    /// A section of one column without headers or footers, which starts a
    /// page.
    pub fn new(blocks: Range<usize>, geometry: PageGeometry) -> Self {
        SectionLayout {
            blocks,
            geometry,
            start: SectionStart::NextPage,
            columns: Rc::new([px(0.)..geometry.content_width]),
            first_page_number: None,
            number_format: NumberFormat::Decimal,
            different_first_page: false,
            stories: Default::default(),
            bodies: [geometry.body(); 3],
        }
    }

    /// Text beside the body, such as a header: on one page of its own, as
    /// tall as it takes.
    pub fn endless(blocks: Range<usize>, width: Pixels) -> Self {
        let geometry = PageGeometry {
            width,
            height: ENDLESS,
            margin_top: px(0.),
            margin_left: px(0.),
            content_width: width,
            content_height: ENDLESS,
            header: px(0.),
            footer: px(0.),
        };
        SectionLayout::new(blocks, geometry)
    }

    pub fn body(&self, kind: PageKind) -> Bounds<Pixels> {
        self.bodies[index(kind)]
    }

    pub fn edges(&self, kind: PageKind) -> Edges {
        self.stories[index(kind)]
    }

    /// Gives its pages of a kind a header and a footer, which take these
    /// heights. One taller than its margin pushes the text away.
    pub fn set_edges(&mut self, kind: PageKind, edges: Edges, header: Pixels, footer: Pixels) {
        let geometry = &self.geometry;
        let mut body = geometry.body();
        if edges.header.is_some() {
            let more = (geometry.header + header - body.top()).max(px(0.));
            body.origin.y += more;
            body.size.height -= more;
        }
        if edges.footer.is_some() {
            let bottom = geometry.height - geometry.footer - footer;
            body.size.height -= (body.bottom() - bottom).max(px(0.));
        }
        body.size.height = body.size.height.max(LEAST_BODY);
        self.stories[index(kind)] = edges;
        self.bodies[index(kind)] = body;
    }

    /// What a page of a kind gives the text on it.
    pub fn frame(&self, kind: PageKind) -> PageFrame {
        PageFrame {
            geometry: self.geometry,
            body: self.body(kind),
            columns: self.columns.clone(),
        }
    }

    /// The width its text is laid out in, and the height a picture can take.
    pub fn room(&self) -> Size<Pixels> {
        let column = &self.columns[0];
        size(column.end - column.start, self.geometry.content_height)
    }

    /// Whether it is the same as another, wherever it stands.
    pub fn is_like(&self, other: &SectionLayout) -> bool {
        *self
            == SectionLayout {
                blocks: self.blocks.clone(),
                ..other.clone()
            }
    }
}

/// The place for text on a page.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PageFrame {
    pub geometry: PageGeometry,
    pub body: Bounds<Pixels>,
    pub columns: Rc<[Range<Pixels>]>,
}

/// Which page of the document one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sheet {
    /// The section at its top, whose paper and headers it has.
    pub section: usize,
    pub kind: PageKind,
    pub number: u32,
}

impl Sheet {
    /// What the page that starts at `from` is, given the one before it.
    pub fn at(
        sections: &[SectionLayout],
        different_even: bool,
        from: FlowPoint,
        before: Option<Sheet>,
    ) -> Sheet {
        let section = section_at(sections, from.block);
        let settings = &sections[section];
        let starts = from.line == 0 && from.block == settings.blocks.start;
        let next = before.map_or(1, |sheet| sheet.number + 1);
        let number = match (before, settings.first_page_number) {
            (Some(before), _) if !starts && before.section == section => next,
            // It started below another on the page before.
            (Some(_), Some(first)) if !starts => first + 1,
            (_, Some(first)) => first,
            (_, None) => next,
        };
        let skipped = match settings.start {
            _ if !starts || before.is_none() => false,
            SectionStart::EvenPage => number % 2 == 1,
            SectionStart::OddPage => number % 2 == 0,
            SectionStart::NextPage | SectionStart::Continuous => false,
        };
        let number = number + u32::from(skipped);
        let kind = if starts && settings.different_first_page {
            PageKind::First
        } else if different_even && number % 2 == 0 {
            PageKind::Even
        } else {
            PageKind::Usual
        };
        Sheet {
            section,
            kind,
            number,
        }
    }
}

/// The section a block is in.
pub(super) fn section_at(sections: &[SectionLayout], block: usize) -> usize {
    sections
        .partition_point(|section| section.blocks.end <= block)
        .min(sections.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::PageSetup;

    /// Sections that start at each block of `starts`, of ten blocks each.
    fn sections(starts: &[SectionStart]) -> Vec<SectionLayout> {
        let geometry = PageGeometry::new(&PageSetup::a4());
        let sections = starts.iter().enumerate().map(|(index, start)| {
            let blocks = index * 10..(index + 1) * 10;
            let mut section = SectionLayout::new(blocks, geometry);
            section.start = *start;
            section
        });
        sections.collect()
    }

    /// The number and kind of each page, given where they start.
    fn sheets(
        sections: &[SectionLayout],
        different_even: bool,
        starts: &[(usize, usize)],
    ) -> Vec<(u32, PageKind)> {
        let mut before = None;
        let sheets = starts.iter().map(|&(block, line)| {
            let sheet = Sheet::at(sections, different_even, FlowPoint { block, line }, before);
            before = Some(sheet);
            (sheet.number, sheet.kind)
        });
        sheets.collect()
    }

    #[test]
    fn pages_are_numbered_through_sections() {
        use PageKind::*;
        use SectionStart::*;
        let mut sections = sections(&[NextPage, OddPage, NextPage]);
        sections[0].different_first_page = true;
        let starts = [(0, 0), (0, 5), (10, 0), (15, 0), (20, 0), (21, 3)];
        assert_eq!(
            sheets(&sections, true, &starts),
            [
                (1, First),
                (2, Even),
                (3, Usual),
                (4, Even),
                (5, Usual),
                (6, Even)
            ]
        );
        // The second starts on an odd page, whatever it takes; the third
        // starts over.
        let starts = [(0, 0), (10, 0), (15, 0), (20, 0), (21, 3)];
        sections[2].first_page_number = Some(1);
        assert_eq!(
            sheets(&sections, false, &starts),
            [(1, First), (3, Usual), (4, Usual), (1, Usual), (2, Usual)]
        );
        // One that starts below another numbers from the page after it.
        sections[2].start = Continuous;
        assert_eq!(
            sheets(&sections, false, &[(0, 0), (10, 0), (22, 0), (25, 1)]),
            [(1, First), (3, Usual), (2, Usual), (3, Usual)]
        );
    }

    #[test]
    fn a_tall_header_pushes_the_text_down() {
        let mut section = sections(&[SectionStart::NextPage]).remove(0);
        let story = Some(StoryId::BODY);
        let (plain, geometry) = (geometry_body(&section), section.geometry);
        let edges = Edges {
            header: story,
            footer: story,
        };
        section.set_edges(PageKind::Usual, edges, px(10.), px(10.));
        assert_eq!(section.body(PageKind::Usual), plain);
        section.set_edges(PageKind::First, edges, px(200.), px(100.));
        let body = section.body(PageKind::First);
        assert_eq!(body.top(), geometry.header + px(200.));
        let bottom = geometry.height - geometry.footer - px(100.);
        assert!((body.bottom() - bottom).abs() < px(0.01));
        assert_eq!(section.body(PageKind::Usual), plain);
        section.set_edges(PageKind::Even, edges, px(5000.), px(0.));
        assert_eq!(section.body(PageKind::Even).size.height, LEAST_BODY);
    }

    fn geometry_body(section: &SectionLayout) -> Bounds<Pixels> {
        section.geometry.body()
    }
}
