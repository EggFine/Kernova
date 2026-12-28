//! Writing the settings of sections, and their headers and footers.

use super::{Links, NumberingIds, Pictures, SidePart, Tracked, beside_the_body, write_paragraphs};
use crate::units::{twips, unsigned_twips};
use crate::vocab::{REL_FOOTER, REL_HEADER, number_format_name};
use crate::xml::Writer;
use kernova_document::{
    Block, BlockId, Document, PageEdge, PageKind, Paragraph, Section, SectionStart, StoryId,
};

/// The headers and footers of a document, each a part of the package.
pub(super) struct PageTexts {
    border: Option<u32>,
    pub mark: Option<SidePart>,
    pub parts: Vec<PageTextPart>,
}

pub(super) struct PageTextPart {
    story: StoryId,
    edge: PageEdge,
    pub part: SidePart,
}

const EDGES: [PageEdge; 2] = [PageEdge::Header, PageEdge::Footer];

impl PageTexts {
    /// Writes the headers and footers that the document's sections name.
    pub fn new(
        doc: &Document,
        numbering: &NumberingIds,
        tracked: &Tracked,
        pictures: &mut Pictures,
    ) -> Self {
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
                        let part = page_text(doc, blocks, edge, n, (numbering, tracked), pictures);
                        parts.push(PageTextPart { story, edge, part });
                    }
                }
            }
        }
        let paper = doc.settings().paper;
        let mark = paper.watermark.map(|_| {
            page_text(
                doc,
                &[],
                PageEdge::Header,
                parts.len() + 1,
                (numbering, tracked),
                pictures,
            )
        });
        PageTexts {
            parts,
            mark,
            border: paper.border,
        }
    }

    fn id(&self, story: StoryId, edge: PageEdge) -> Option<&str> {
        let mut parts = self.parts.iter();
        let part = parts.find(|part| part.story == story && part.edge == edge)?;
        Some(&part.part.id)
    }
}

fn page_text(
    doc: &Document,
    blocks: &[Block],
    edge: PageEdge,
    n: usize,
    (numbering, tracked): (&NumberingIds, &Tracked),
    pictures: &mut Pictures,
) -> SidePart {
    let (root, content, relation) = match edge {
        PageEdge::Header => ("w:hdr", "header", REL_HEADER),
        PageEdge::Footer => ("w:ftr", "footer", REL_FOOTER),
    };
    let paragraphs: Vec<(BlockId, &Paragraph)> = (blocks.iter())
        .filter_map(|block| Some((block.id, block.as_paragraph()?)))
        .collect();
    let mut links = Links::default();
    let mut w = Writer::new();
    w.open(root, &tracked.namespaces());
    if edge == PageEdge::Header
        && let Some(mark) = doc.settings().paper.watermark
    {
        write_watermark(&mut w, mark);
    }
    let mut context = beside_the_body(doc, numbering, tracked, &mut links, pictures);
    write_paragraphs(&mut w, &paragraphs, &mut context);
    w.close(root);

    let images = paragraphs
        .iter()
        .flat_map(|(_, paragraph)| paragraph.images());
    let images = images.map(|(_, image)| image.image).collect();
    SidePart {
        id: format!("rIdPage{n}"),
        name: format!("{content}{n}.xml"),
        content,
        relation,
        xml: w.finish(),
        rels: links.rels_with(images, pictures),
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
            let fallback = pages
                .mark
                .as_ref()
                .filter(|_| edge == PageEdge::Header && kind == PageKind::Usual)
                .map(|p| p.id.as_str());
            if let Some(id) = story.and_then(|story| pages.id(story, edge)).or(fallback) {
                w.empty(name, &[("w:type", which), ("r:id", id)]);
            }
        }
    }
    write_with_border(w, section, pages.border);
    w.close("w:sectPr");
}

/// What a `w:sectPr` says besides its headers and footers.
pub(crate) fn write_section_settings(w: &mut Writer, section: &Section) {
    write_with_border(w, section, None)
}
fn write_with_border(w: &mut Writer, section: &Section, border: Option<u32>) {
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
    if let Some(border) = border {
        write_border(w, border);
    }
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
    if let Some(columns) = section.columns.filter(|c| c.width(&section.page).is_some()) {
        w.empty(
            "w:cols",
            &[
                ("w:num", &columns.count.to_string()),
                ("w:space", &unsigned_twips(columns.gap).to_string()),
            ],
        );
    }
    if section.different_first_page {
        w.empty("w:titlePg", &[]);
    }
}

pub(crate) fn write_watermark(w: &mut Writer, mark: kernova_document::Watermark) {
    w.open("w:p", &[]);
    w.open("w:r", &[]);
    w.open("w:pict", &[]);
    w.open("v:shape",&[("xmlns:v","urn:schemas-microsoft-com:vml"),("id","KernovaWatermark"),("type","#_x0000_t136"),("fillcolor","#e1e7eb"),("stroked","f"),("style","position:absolute;width:250pt;height:92pt;z-index:-251654144;mso-position-horizontal:center;mso-position-horizontal-relative:page;mso-position-vertical:center;mso-position-vertical-relative:page")]);
    w.empty(
        "v:textpath",
        &[
            ("on", "t"),
            ("style", "font-family:SimSun;font-size:64pt"),
            ("string", mark.label()),
        ],
    );
    w.close("v:shape");
    w.close("w:pict");
    w.close("w:r");
    w.close("w:p");
}

pub(crate) fn write_border(w: &mut Writer, border: u32) {
    w.open("w:pgBorders", &[("w:offsetFrom", "page")]);
    let color = format!("{:06X}", border & 0xffffff);
    for side in ["w:top", "w:left", "w:bottom", "w:right"] {
        w.empty(
            side,
            &[
                ("w:val", "single"),
                ("w:color", &color),
                ("w:space", "18"),
                ("w:sz", "8"),
            ],
        );
    }
    w.close("w:pgBorders");
}
