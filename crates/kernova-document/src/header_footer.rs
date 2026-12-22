//! Headers and footers as a template writes them: a line of text at the top
//! or the bottom of the pages, which may show the page's number and the
//! number of pages. In a document they are [stories](crate::StoryId) of its
//! [sections](crate::Section).

use crate::{
    Alignment, Block, BlockContent, Document, FieldKind, PageEdge, Paragraph, ParagraphProps, Run,
    RunProps, SectionId, StoryId, StoryKind, StyleId, Styles,
};
use serde::{Deserialize, Serialize};

/// A piece of header or footer text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PagePart {
    Text(String),
    /// The number of the page it is on, from 1.
    PageNumber,
    /// How many pages the document has.
    PageCount,
}

/// A line of text with fields in it: what a header or footer mostly is, and
/// what a template says it is to be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageText {
    pub parts: Vec<PagePart>,
    #[serde(default, skip_serializing_if = "is_left")]
    pub alignment: Alignment,
}

fn is_left(alignment: &Alignment) -> bool {
    *alignment == Alignment::Left
}

/// How a template names the page number and the page count: in Chinese, as
/// the window shows them, or in English, as agents write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldNames {
    Chinese,
    English,
}

impl FieldNames {
    fn page(self) -> &'static str {
        match self {
            FieldNames::Chinese => "{页码}",
            FieldNames::English => "{page}",
        }
    }

    fn pages(self) -> &'static str {
        match self {
            FieldNames::Chinese => "{总页数}",
            FieldNames::English => "{pages}",
        }
    }
}

impl PageText {
    /// Text from a template in which `{页码}` or `{page}` stands for the page
    /// number and `{总页数}` or `{pages}` for the page count. Line breaks
    /// become spaces, since a header is one line.
    pub fn from_template(template: &str, alignment: Alignment) -> Self {
        let mut parts = Vec::new();
        let mut rest = template;
        let mut text = String::new();
        let fields: [(&str, PagePart); 4] = [
            ("{页码}", PagePart::PageNumber),
            ("{page}", PagePart::PageNumber),
            ("{总页数}", PagePart::PageCount),
            ("{pages}", PagePart::PageCount),
        ];
        'outer: while !rest.is_empty() {
            for (name, part) in &fields {
                if let Some(after) = rest.strip_prefix(name) {
                    if !text.is_empty() {
                        parts.push(PagePart::Text(std::mem::take(&mut text)));
                    }
                    parts.push(part.clone());
                    rest = after;
                    continue 'outer;
                }
            }
            let ch = rest.chars().next().expect("not empty");
            text.push(if ch.is_control() { ' ' } else { ch });
            rest = &rest[ch.len_utf8()..];
        }
        if !text.is_empty() {
            parts.push(PagePart::Text(text));
        }
        PageText { parts, alignment }
    }

    /// The template [`PageText::from_template`] reads back.
    pub fn template(&self, names: FieldNames) -> String {
        self.parts
            .iter()
            .map(|part| match part {
                PagePart::Text(text) => text.as_str(),
                PagePart::PageNumber => names.page(),
                PagePart::PageCount => names.pages(),
            })
            .collect()
    }

    /// The paragraph that shows it.
    pub fn to_paragraph(&self, style: StyleId) -> Paragraph {
        let mut paragraph = Paragraph::new().with_style(style);
        paragraph.props = ParagraphProps {
            alignment: Some(self.alignment),
            ..ParagraphProps::default()
        };
        for part in &self.parts {
            paragraph.push(match part {
                PagePart::Text(text) => Run::new(text),
                PagePart::PageNumber => Run::field(FieldKind::PageNumber, RunProps::default()),
                PagePart::PageCount => Run::field(FieldKind::PageCount, RunProps::default()),
            });
        }
        paragraph
    }

    /// What a header or footer says, in one line whatever it looks like.
    /// Pictures, and fields a template has no name for, are left out.
    pub fn of_story(doc: &Document, story: StoryId) -> Option<Self> {
        let blocks = doc.story(story)?;
        let first = blocks.first()?.as_paragraph()?;
        let mut text = PageText {
            parts: Vec::new(),
            alignment: doc
                .effective_paragraph_props(first)
                .alignment
                .unwrap_or_default(),
        };
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                text.push_text(" ");
            }
            for run in &block.as_paragraph()?.runs {
                let field = match run.props.field {
                    None if run.props.image.is_some() => continue,
                    None => {
                        text.push_text(&run.text.replace(char::is_control, " "));
                        continue;
                    }
                    Some(field) => match field.kind {
                        FieldKind::PageNumber => PagePart::PageNumber,
                        FieldKind::PageCount => PagePart::PageCount,
                        FieldKind::SectionPageCount | FieldKind::SectionNumber => continue,
                    },
                };
                let count = run.text.chars().count();
                text.parts.extend(std::iter::repeat_n(field, count));
            }
        }
        Some(text)
    }

    fn push_text(&mut self, text: &str) {
        match self.parts.last_mut() {
            _ if text.is_empty() => {}
            Some(PagePart::Text(last)) => last.push_str(text),
            _ => self.parts.push(PagePart::Text(text.into())),
        }
    }

    /// Whether it shows nothing.
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|part| match part {
            PagePart::Text(text) => text.trim().is_empty(),
            _ => false,
        })
    }
}

/// The header and footer of a document's pages, as Kernova 0.2 saved them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct OldHeaderFooter {
    header: Option<PageText>,
    footer: Option<PageText>,
    /// The first page, such as a cover, shows neither.
    different_first_page: bool,
}

impl OldHeaderFooter {
    /// Makes them the headers and footers of a document's last section.
    pub(crate) fn put_into(self, doc: &mut Document) {
        let texts = [
            (PageEdge::Header, StoryKind::Header, self.header),
            (PageEdge::Footer, StoryKind::Footer, self.footer),
        ];
        for (edge, kind, text) in texts {
            let Some(text) = text else { continue };
            let style = Styles::page_text(edge);
            let paragraph = text.to_paragraph(style.id.clone());
            if !doc.styles().contains(&style.id) {
                doc.styles_mut().insert(style);
            }
            let id = StoryId(doc.alloc_block_id());
            let block = Block {
                id: doc.alloc_block_id(),
                content: BlockContent::Paragraph(paragraph),
            };
            let head = Block {
                id: id.0,
                content: BlockContent::Story(kind),
            };
            doc.add_blocks(doc.all_blocks().len(), vec![head, block]);
            let section = doc.section_mut(SectionId::LAST);
            let section = section.expect("every document has a last section");
            section.stories_mut(edge).usual = Some(id);
            section.different_first_page = self.different_first_page;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_name_the_page_fields_in_either_language() {
        let text = PageText::from_template("第 {页码} 页，共 {pages} 页", Alignment::Center);
        assert_eq!(
            text.parts,
            [
                PagePart::Text("第 ".into()),
                PagePart::PageNumber,
                PagePart::Text(" 页，共 ".into()),
                PagePart::PageCount,
                PagePart::Text(" 页".into()),
            ]
        );
        assert_eq!(
            text.template(FieldNames::Chinese),
            "第 {页码} 页，共 {总页数} 页"
        );
        assert_eq!(
            text.template(FieldNames::English),
            "第 {page} 页，共 {pages} 页"
        );
        assert_eq!(
            PageText::from_template("a\nb {x}", Alignment::Left).template(FieldNames::English),
            "a b {x}"
        );
    }

    #[test]
    fn a_story_says_what_its_template_does() {
        let mut doc = Document::new();
        let text = PageText::from_template("第 {页码} 页，共 {pages} 页", Alignment::Right);
        let paragraph = text.to_paragraph(StyleId::NORMAL);
        let (story, _) = doc
            .edit(crate::Origin::User, |tx| {
                let paragraphs = vec![paragraph, Paragraph::with_text("第二行")];
                tx.add_page_story(
                    SectionId::LAST,
                    PageEdge::Footer,
                    crate::PageKind::Usual,
                    paragraphs,
                )
            })
            .unwrap();
        let read = PageText::of_story(&doc, story).unwrap();
        assert_eq!(read.alignment, Alignment::Right);
        assert_eq!(
            read.template(FieldNames::Chinese),
            "第 {页码} 页，共 {总页数} 页 第二行"
        );
    }

    #[test]
    fn headers_of_kernova_0_2_become_stories() {
        let json = r#"{"headerFooter":{
                "header":{"parts":[{"text":"年度报告"}],"alignment":"right"},
                "footer":{"parts":[{"text":"第 "},"pageNumber",{"text":" 页"}],"alignment":"center"},
                "differentFirstPage":true},
            "blocks":[{"id":7,"type":"paragraph","style":"Normal","runs":[{"text":"正文"}]}]}"#;
        let doc: Document = serde_json::from_str(json).unwrap();
        let section = doc.section(SectionId::LAST).unwrap();
        assert!(section.different_first_page);
        let read = |edge| {
            let story = section.stories(edge).usual.unwrap();
            let text = PageText::of_story(&doc, story).unwrap();
            (text.template(FieldNames::English), text.alignment)
        };
        assert_eq!(
            read(PageEdge::Header),
            ("年度报告".into(), Alignment::Right)
        );
        assert_eq!(
            read(PageEdge::Footer),
            ("第 {page} 页".into(), Alignment::Center)
        );
        assert_eq!(doc.blocks().len(), 1);

        let saved = serde_json::to_string(&doc).unwrap();
        assert!(!saved.contains("headerFooter"));
        assert_eq!(serde_json::from_str::<Document>(&saved).unwrap(), doc);
    }
}
