//! Headers and footers: a line of text at the top and the bottom of every
//! page, which may show the page's number and the number of pages.

use crate::Alignment;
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

/// The text of a header or footer.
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

    /// The text shown on page `page` (from 1) of `pages`.
    pub fn render(&self, page: usize, pages: usize) -> String {
        self.parts
            .iter()
            .map(|part| match part {
                PagePart::Text(text) => text.clone(),
                PagePart::PageNumber => page.to_string(),
                PagePart::PageCount => pages.to_string(),
            })
            .collect()
    }

    /// Whether it shows nothing.
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|part| match part {
            PagePart::Text(text) => text.trim().is_empty(),
            _ => false,
        })
    }
}

/// The header and footer of a document's pages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HeaderFooter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<PageText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footer: Option<PageText>,
    /// The first page, such as a cover, shows neither.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub different_first_page: bool,
}

impl HeaderFooter {
    pub fn is_empty(&self) -> bool {
        self.header.is_none() && self.footer.is_none()
    }

    /// The header and footer to show on page `page`, from 0.
    pub fn on_page(&self, page: usize) -> (Option<&PageText>, Option<&PageText>) {
        if page == 0 && self.different_first_page {
            return (None, None);
        }
        (self.header.as_ref(), self.footer.as_ref())
    }

    /// Drops a header or footer that shows nothing.
    pub fn normalized(mut self) -> Self {
        self.header = self.header.filter(|text| !text.is_empty());
        self.footer = self.footer.filter(|text| !text.is_empty());
        if self.is_empty() {
            self.different_first_page = false;
        }
        self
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
        assert_eq!(text.render(3, 12), "第 3 页，共 12 页");
        assert_eq!(
            text.template(FieldNames::Chinese),
            "第 {页码} 页，共 {总页数} 页"
        );
        assert_eq!(
            text.template(FieldNames::English),
            "第 {page} 页，共 {pages} 页"
        );
        assert_eq!(
            PageText::from_template("a\nb {x}", Alignment::Left).render(1, 1),
            "a b {x}"
        );
    }

    #[test]
    fn the_first_page_can_go_without() {
        let both = HeaderFooter {
            header: Some(PageText::from_template("标题", Alignment::Left)),
            footer: Some(PageText::from_template("{page}", Alignment::Center)),
            different_first_page: true,
        };
        assert_eq!(both.on_page(0), (None, None));
        assert!(both.on_page(1).0.is_some() && both.on_page(1).1.is_some());
        let blank = HeaderFooter {
            header: Some(PageText::from_template("  ", Alignment::Left)),
            footer: None,
            different_first_page: true,
        };
        assert_eq!(blank.normalized(), HeaderFooter::default());
    }
}
