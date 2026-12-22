//! Writing the settings of sections, and their headers and footers.

use super::{Context, Links, NAMESPACES, NumberingIds, Pictures, relationships, write_paragraphs};
use crate::units::{twips, unsigned_twips};
use crate::vocab::{REL_IMAGE, number_format_name};
use crate::xml::Writer;
use kernova_document::{
    Block, Document, ImageId, PageEdge, PageKind, Paragraph, Section, SectionStart, StoryId,
};
use std::collections::BTreeSet;

/// The headers and footers of a document, each a part of the package.
pub(super) struct PageTexts {
    pub parts: Vec<PageTextPart>,
}

pub(super) struct PageTextPart {
    story: StoryId,
    /// The id the main document names it by.
    pub id: String,
    pub name: String,
    pub edge: PageEdge,
    pub xml: String,
    /// Its own relationships, for its pictures and links.
    pub rels: Option<String>,
}

pub(super) fn edge_name(edge: PageEdge) -> &'static str {
    match edge {
        PageEdge::Header => "header",
        PageEdge::Footer => "footer",
    }
}

const EDGES: [PageEdge; 2] = [PageEdge::Header, PageEdge::Footer];

impl PageTexts {
    /// Writes the headers and footers that the document's sections name.
    pub fn new(doc: &Document, numbering: &NumberingIds, pictures: &mut Pictures) -> Self {
        let mut parts: Vec<PageTextPart> = Vec::new();
        for span in doc.section_spans() {
            let Some(section) = doc.section(span.id) else {
                continue;
            };
            for edge in EDGES {
                for story in section.stories(edge).iter() {
                    let known = parts.iter().any(|p| p.story == story && p.edge == edge);
                    if known {
                        continue;
                    }
                    if let Some(blocks) = doc.story(story) {
                        let n = parts.len() + 1;
                        let part = page_text(doc, story, blocks, edge, n, numbering, pictures);
                        parts.push(part);
                    }
                }
            }
        }
        PageTexts { parts }
    }

    fn id(&self, story: StoryId, edge: PageEdge) -> Option<&str> {
        let mut parts = self.parts.iter();
        let part = parts.find(|part| part.story == story && part.edge == edge)?;
        Some(&part.id)
    }
}

fn page_text(
    doc: &Document,
    story: StoryId,
    blocks: &[Block],
    edge: PageEdge,
    n: usize,
    numbering: &NumberingIds,
    pictures: &mut Pictures,
) -> PageTextPart {
    let root = match edge {
        PageEdge::Header => "w:hdr",
        PageEdge::Footer => "w:ftr",
    };
    let paragraphs: Vec<&Paragraph> = blocks.iter().filter_map(Block::as_paragraph).collect();
    let mut links = Links::default();
    let mut w = Writer::new();
    w.open(root, &NAMESPACES);
    let mut context = Context {
        doc,
        numbering,
        links: &mut links,
        pictures,
        pages: None,
    };
    write_paragraphs(&mut w, &paragraphs, &mut context);
    w.close(root);

    let images: BTreeSet<ImageId> = (paragraphs.iter())
        .flat_map(|paragraph| paragraph.images())
        .map(|(_, image)| image.image)
        .collect();
    let images = images.iter().filter_map(|image| {
        let (id, part) = pictures.parts.get(image)?;
        Some((id.as_str(), REL_IMAGE, part.as_str(), false))
    });
    let links = links.rels();
    let links = links
        .iter()
        .map(|(id, kind, target, external)| (*id, *kind, target.as_str(), *external));
    let rels: Vec<_> = links.chain(images).collect();
    PageTextPart {
        story,
        id: format!("rIdPage{n}"),
        name: format!("{}{n}.xml", edge_name(edge)),
        edge,
        xml: w.finish(),
        rels: (!rels.is_empty()).then(|| relationships(rels)),
    }
}

/// A `w:sectPr`, in the child order the schema demands.
pub(super) fn write_section(w: &mut Writer, section: &Section, pages: &PageTexts) {
    w.open("w:sectPr", &[]);
    for edge in EDGES {
        let name = match edge {
            PageEdge::Header => "w:headerReference",
            PageEdge::Footer => "w:footerReference",
        };
        for (kind, which) in [
            (PageKind::Even, "even"),
            (PageKind::Usual, "default"),
            (PageKind::First, "first"),
        ] {
            let story = section.stories(edge).get(kind);
            if let Some(id) = story.and_then(|story| pages.id(story, edge)) {
                w.empty(name, &[("w:type", which), ("r:id", id)]);
            }
        }
    }
    let start = match section.start {
        SectionStart::NextPage => None,
        SectionStart::Continuous => Some("continuous"),
        SectionStart::EvenPage => Some("evenPage"),
        SectionStart::OddPage => Some("oddPage"),
    };
    if let Some(start) = start {
        w.empty("w:type", &[("w:val", start)]);
    }
    let page = &section.page;
    let side = |length: f32| unsigned_twips(length).max(1).to_string();
    let (width, height) = (side(page.width), side(page.height));
    let mut size = vec![("w:w", width.as_str()), ("w:h", height.as_str())];
    if page.is_landscape() {
        size.push(("w:orient", "landscape"));
    }
    w.empty("w:pgSz", &size);
    let m = page.margins;
    let margins = [
        ("w:top", twips(m.top)),
        ("w:right", unsigned_twips(m.right)),
        ("w:bottom", twips(m.bottom)),
        ("w:left", unsigned_twips(m.left)),
        ("w:header", unsigned_twips(m.header)),
        ("w:footer", unsigned_twips(m.footer)),
        ("w:gutter", 0),
    ]
    .map(|(name, value)| (name, value.to_string()));
    let margins: Vec<(&str, &str)> = margins.iter().map(|(k, v)| (*k, v.as_str())).collect();
    w.empty("w:pgMar", &margins);
    let first = section.first_page_number.map(|first| first.to_string());
    let mut numbers = Vec::new();
    if section.page_number_format != Default::default() {
        numbers.push(("w:fmt", number_format_name(section.page_number_format)));
    }
    if let Some(first) = &first {
        numbers.push(("w:start", first.as_str()));
    }
    if !numbers.is_empty() {
        w.empty("w:pgNumType", &numbers);
    }
    if section.different_first_page {
        w.empty("w:titlePg", &[]);
    }
    w.close("w:sectPr");
}
