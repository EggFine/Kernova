//! Reading the header and footer of the last section, which may come from
//! an earlier one: their text, with the page number and page count fields.

use super::props::{RawParagraph, on_off};
use super::styles::StyleSheet;
use super::{Warning, Warnings};
use crate::package::{Package, Relationships};
use crate::xml::{Element, Node};
use kernova_document::{Alignment, HeaderFooter, PagePart, PageText};

/// The header and footer the last of `sections` shows on its pages.
/// `sections` are the document's `w:sectPr`s in order; a section that names
/// no header or footer of a type shows the one of the section before it.
/// What does not fit one line of text, such as pictures, tables, a first
/// page's own header or the headers of even pages, is reported as lost.
pub(crate) fn read(
    package: &mut Package,
    rels: &Relationships,
    sections: &[&Element],
    styles: &StyleSheet,
    warnings: &mut Warnings,
) -> HeaderFooter {
    let Some(last) = sections.last() else {
        return HeaderFooter::default();
    };
    let first_page = last.child("w:titlePg").and_then(on_off).unwrap_or(false);
    let mut lossy = false;
    let mut read_part = |kind: &str, which: &str| -> Option<Read> {
        let reference = sections.iter().rev().find_map(|section| {
            section.elements().find(|reference| {
                reference.is(kind) && reference.attr("w:type").map_or("default", str::trim) == which
            })
        })?;
        let target = rels.by_id(reference.attr("r:id")?.trim())?.target.clone();
        let root = package.read_xml(&target).ok()??;
        Some(read_text(&root, styles))
    };
    let mut part = |kind: &str| {
        let default = read_part(kind, "default");
        for other in ["first", "even"] {
            let shown = other == "even" || first_page;
            if shown && read_part(kind, other).is_some_and(|read| !read.text.is_empty()) {
                lossy = true;
            }
        }
        default.map(|read| {
            lossy |= read.lossy;
            read.text
        })
    };
    let header = part("w:headerReference");
    let footer = part("w:footerReference");
    if lossy {
        warnings.add(Warning::HeadersFooters);
    }
    HeaderFooter {
        header,
        footer,
        different_first_page: first_page,
    }
    .normalized()
}

/// The text of a header or footer part.
struct Read {
    text: PageText,
    /// Whether it held more than one line of text.
    lossy: bool,
}

fn read_text(root: &Element, styles: &StyleSheet) -> Read {
    let mut reader = Reader {
        styles,
        paragraphs: Vec::new(),
        fields: Vec::new(),
        lossy: false,
    };
    reader.walk(root);
    let mut lines = reader.paragraphs.into_iter().filter(|(parts, _)| {
        !PageText {
            parts: parts.clone(),
            alignment: Alignment::Left,
        }
        .is_empty()
    });
    let Some((mut parts, alignment)) = lines.next() else {
        return Read {
            text: PageText::default(),
            lossy: reader.lossy,
        };
    };
    // Further lines join the first, two spaces apart.
    let mut lossy = reader.lossy;
    for (more, _) in lines {
        lossy = true;
        parts.push(PagePart::Text("  ".into()));
        parts.extend(more);
    }
    Read {
        text: PageText {
            parts: merge_text(parts),
            alignment,
        },
        lossy,
    }
}

/// Joins neighbouring pieces of text.
fn merge_text(parts: Vec<PagePart>) -> Vec<PagePart> {
    let mut merged: Vec<PagePart> = Vec::with_capacity(parts.len());
    for part in parts {
        match (merged.last_mut(), part) {
            (Some(PagePart::Text(text)), PagePart::Text(more)) => text.push_str(&more),
            (_, part) => merged.push(part),
        }
    }
    merged
}

/// A complex field being read.
struct Field {
    instruction: String,
    /// Past `separate`: its result is showing.
    in_result: bool,
    /// The page field it is, once known; its result is then left out.
    page_field: Option<PagePart>,
    shown: bool,
}

struct Reader<'a> {
    styles: &'a StyleSheet,
    /// Each paragraph's parts and alignment.
    paragraphs: Vec<(Vec<PagePart>, Alignment)>,
    fields: Vec<Field>,
    lossy: bool,
}

impl Reader<'_> {
    fn walk(&mut self, parent: &Element) {
        for node in &parent.children {
            let Node::Element(child) = node else {
                continue;
            };
            match child.name.as_str() {
                "w:p" => {
                    let alignment = self.alignment(child);
                    self.paragraphs.push((Vec::new(), alignment));
                    self.walk(child);
                }
                "w:tbl" => {
                    self.lossy = true;
                    self.walk(child);
                }
                "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" => self.lossy = true,
                "w:del" | "w:moveFrom" | "w:pPr" | "w:rPr" | "w:sectPr" => {}
                "w:t" => {
                    let text = child.text();
                    self.text(&text);
                }
                "w:tab" | "w:ptab" => self.text("  "),
                "w:br" | "w:cr" => self.text(" "),
                "w:fldSimple" => match child.attr("w:instr").and_then(page_field) {
                    Some(part) => self.push(part),
                    None => self.walk(child),
                },
                "w:fldChar" => self.field_char(child),
                "w:instrText" => {
                    if let Some(field) = self.fields.last_mut()
                        && !field.in_result
                    {
                        field.instruction.push_str(&child.text());
                    }
                }
                _ => self.walk(child),
            }
        }
    }

    fn field_char(&mut self, element: &Element) {
        match element.attr("w:fldCharType").map(str::trim) {
            Some("begin") => self.fields.push(Field {
                instruction: String::new(),
                in_result: false,
                page_field: None,
                shown: false,
            }),
            Some("separate") => {
                if let Some(field) = self.fields.last_mut() {
                    field.in_result = true;
                    field.page_field = page_field(&field.instruction);
                }
                if let Some(part) = self.fields.last().and_then(|f| f.page_field.clone()) {
                    self.push(part);
                    if let Some(field) = self.fields.last_mut() {
                        field.shown = true;
                    }
                }
            }
            Some("end") => {
                if let Some(field) = self.fields.pop()
                    && !field.shown
                    && let Some(part) = page_field(&field.instruction)
                {
                    self.push(part);
                }
            }
            _ => {}
        }
    }

    /// Whether field instructions or a page field's result hide text here.
    fn hidden(&self) -> bool {
        self.fields
            .iter()
            .any(|field| !field.in_result || field.page_field.is_some())
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() || self.hidden() {
            return;
        }
        let clean: String = text
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        self.push(PagePart::Text(clean));
    }

    fn push(&mut self, part: PagePart) {
        if self.paragraphs.is_empty() {
            self.paragraphs.push((Vec::new(), Alignment::Left));
        }
        if let Some((parts, _)) = self.paragraphs.last_mut() {
            parts.push(part);
        }
    }

    /// A paragraph's alignment, its own or its style's.
    fn alignment(&self, paragraph: &Element) -> Alignment {
        let raw = paragraph
            .child("w:pPr")
            .map(RawParagraph::parse)
            .unwrap_or_default();
        let alignment = raw.props.alignment.or_else(|| {
            let style = self.styles.paragraph_style(raw.style.as_deref());
            self.styles
                .styles
                .resolve_paragraph(&style)
                .paragraph
                .alignment
        });
        match alignment {
            Some(Alignment::Center) => Alignment::Center,
            Some(Alignment::Right) => Alignment::Right,
            _ => Alignment::Left,
        }
    }
}

/// The page field a field instruction is: `PAGE`, or `NUMPAGES` and
/// `SECTIONPAGES` for the page count.
fn page_field(instruction: &str) -> Option<PagePart> {
    let keyword = instruction.split_whitespace().next()?;
    if keyword.eq_ignore_ascii_case("PAGE") {
        Some(PagePart::PageNumber)
    } else if keyword.eq_ignore_ascii_case("NUMPAGES")
        || keyword.eq_ignore_ascii_case("SECTIONPAGES")
    {
        Some(PagePart::PageCount)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(xml: &str) -> Read {
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        read_text(&root, &StyleSheet::fallback(Default::default()))
    }

    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    #[test]
    fn page_fields_become_page_numbers() {
        let footer = read(&format!(
            r#"<w:ftr {NS}><w:p><w:pPr><w:jc w:val="center"/></w:pPr>
            <w:r><w:t xml:space="preserve">第 </w:t></w:r>
            <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE  \* MERGEFORMAT </w:instrText></w:r>
            <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>2</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
            <w:r><w:t xml:space="preserve"> 页 共 </w:t></w:r>
            <w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>9</w:t></w:r></w:fldSimple>
            <w:r><w:t xml:space="preserve"> 页</w:t></w:r></w:p></w:ftr>"#
        ));
        assert!(!footer.lossy);
        assert_eq!(footer.text.alignment, Alignment::Center);
        assert_eq!(footer.text.render(2, 9), "第 2 页 共 9 页");
        assert_eq!(
            footer.text.parts[1..4],
            [
                PagePart::PageNumber,
                PagePart::Text(" 页 共 ".into()),
                PagePart::PageCount
            ]
        );
    }

    #[test]
    fn more_than_a_line_of_text_is_lossy() {
        let header = read(&format!(
            r#"<w:hdr {NS}><w:p><w:r><w:t>甲</w:t></w:r></w:p><w:p/>
            <w:p><w:r><w:t>乙</w:t></w:r><w:r><w:drawing/></w:r></w:p></w:hdr>"#
        ));
        assert!(header.lossy);
        assert_eq!(header.text.render(1, 1), "甲  乙");
    }
}
