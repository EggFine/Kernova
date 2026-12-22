//! What fields such as the page number show.

use super::places::LineRef;
use super::{BlockLayout, DocumentLayout};
use gpui_kit::SharedString;
use kernova_document::{Field, FieldKind, NumberFormat, Paragraph};

/// What the fields on a page show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FieldValues {
    pub page: u32,
    /// How page numbers are written in the page's section.
    pub page_format: NumberFormat,
    pub pages: u32,
    pub section: u32,
    pub section_pages: u32,
}

impl FieldValues {
    /// The values text is measured with, whichever page it is on.
    pub const SAMPLE: FieldValues = FieldValues {
        page: 1,
        page_format: NumberFormat::Decimal,
        pages: 1,
        section: 1,
        section_pages: 1,
    };

    fn text(&self, field: Field) -> SharedString {
        let (value, usual) = match field.kind {
            FieldKind::PageNumber => (self.page, self.page_format),
            FieldKind::PageCount => (self.pages, NumberFormat::Decimal),
            FieldKind::SectionPageCount => (self.section_pages, NumberFormat::Decimal),
            FieldKind::SectionNumber => (self.section, NumberFormat::Decimal),
        };
        field.format.unwrap_or(usual).write(value).into()
    }

    /// What each of a paragraph's fields shows, in order.
    pub fn texts(&self, paragraph: &Paragraph) -> Vec<SharedString> {
        let fields = paragraph.fields();
        fields.map(|(_, field)| self.text(field)).collect()
    }
}

impl DocumentLayout {
    /// What fields on a page show.
    pub(super) fn field_values(&self, page: usize) -> FieldValues {
        let sheet = self.sheets[page];
        let first = self
            .sheets
            .partition_point(|other| other.section < sheet.section);
        let end = self
            .sheets
            .partition_point(|other| other.section <= sheet.section);
        FieldValues {
            page: sheet.number,
            page_format: self.sections[sheet.section].number_format,
            pages: self.pages.len() as u32,
            section: sheet.section as u32 + 1,
            section_pages: (end - first) as u32,
        }
    }

    /// What each of a block's fields shows where the block is now.
    pub(super) fn field_texts(
        &self,
        block: &BlockLayout,
        paragraph: &Paragraph,
    ) -> Vec<SharedString> {
        let lines = &block.paragraph.lines;
        let texts = paragraph.fields().map(|(offset, field)| {
            let line = lines.partition_point(|line| line.range.end <= offset);
            let LineRef { page, .. } = self.line_of(block, line.min(lines.len() - 1));
            self.field_values(page).text(field)
        });
        texts.collect()
    }
}
