//! Sections: stretches of the text whose pages are alike.
//!
//! A section ends with a paragraph that names it ([`Paragraph::section`]),
//! as in Word, and takes in all the text from the one before. What follows
//! the last of those paragraphs is the last section, which every document
//! has: [`SectionId::LAST`]. Taking such a paragraph's mark away makes its
//! text part of the section after it.
//!
//! [`Paragraph::section`]: crate::Paragraph::section

use crate::{Block, BlockId, Document, NumberFormat, PageSetup, StoryId};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Range;

/// Identifier of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SectionId(pub u64);

impl SectionId {
    /// The section at the end of the document.
    pub const LAST: SectionId = SectionId(0);
}

impl fmt::Display for SectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self == SectionId::LAST {
            true => f.write_str("the last section"),
            false => write!(f, "section {}", self.0),
        }
    }
}

/// Where a section starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionStart {
    #[default]
    NextPage,
    /// On the page the section before it ends on, if both have the same
    /// paper.
    Continuous,
    /// On the next page with an even number.
    EvenPage,
    /// On the next page with an odd number.
    OddPage,
}

/// Equal-width text columns. The gap between neighbours is in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextColumns {
    pub count: u8,
    pub gap: f32,
}

impl TextColumns {
    /// Word supports at most 45 columns. Fall back to a single column
    /// when the margins or the gaps leave no room for text.
    pub fn width(self, page: &PageSetup) -> Option<f32> {
        if !(2..=45).contains(&self.count) || self.gap < 0.0 {
            return None;
        }
        let count = f32::from(self.count);
        let width = (page.content_width() - self.gap * (count - 1.0)) / count;
        (width >= 1.0 && width.is_finite()).then_some(width)
    }
}

/// What the pages of a section are like.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Section {
    /// Paper and margins.
    pub page: PageSetup,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<TextColumns>,
    #[serde(rename = "sectionStart", skip_serializing_if = "is_default")]
    pub start: SectionStart,
    /// The number of its first page. `None` goes on from the section before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_page_number: Option<u32>,
    #[serde(skip_serializing_if = "is_default")]
    pub page_number_format: NumberFormat,
    /// Whether its first page has a header and footer of its own.
    #[serde(skip_serializing_if = "is_default")]
    pub different_first_page: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub headers: PageStories,
    #[serde(skip_serializing_if = "is_default")]
    pub footers: PageStories,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The headers, or the footers, of a section, each a story of the document.
/// `None` shows what the section before shows, and nothing in the first one:
/// Word's "Link to previous".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PageStories {
    /// On every page that has none of the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual: Option<StoryId>,
    /// On the first page, if that is different.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<StoryId>,
    /// On pages with an even number, if those are different.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub even: Option<StoryId>,
}

/// Which of a section's headers and footers a page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageKind {
    #[default]
    Usual,
    First,
    Even,
}

/// A header or a footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageEdge {
    Header,
    Footer,
}

impl PageStories {
    pub fn get(&self, kind: PageKind) -> Option<StoryId> {
        match kind {
            PageKind::Usual => self.usual,
            PageKind::First => self.first,
            PageKind::Even => self.even,
        }
    }

    pub fn get_mut(&mut self, kind: PageKind) -> &mut Option<StoryId> {
        match kind {
            PageKind::Usual => &mut self.usual,
            PageKind::First => &mut self.first,
            PageKind::Even => &mut self.even,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = StoryId> {
        [self.usual, self.first, self.even].into_iter().flatten()
    }
}

impl Section {
    pub fn stories(&self, edge: PageEdge) -> &PageStories {
        match edge {
            PageEdge::Header => &self.headers,
            PageEdge::Footer => &self.footers,
        }
    }

    pub fn stories_mut(&mut self, edge: PageEdge) -> &mut PageStories {
        match edge {
            PageEdge::Header => &mut self.headers,
            PageEdge::Footer => &mut self.footers,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PaperDesign {
    pub background: Option<u32>,
    pub border: Option<u32>,
    pub watermark: Option<Watermark>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Watermark {
    Draft,
    Confidential,
    Sample,
}
impl Watermark {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "草稿",
            Self::Confidential => "机密",
            Self::Sample => "样本",
        }
    }
}

/// What holds for a document as a whole, whatever the section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    #[serde(skip_serializing_if = "is_default")]
    pub paper: PaperDesign,
    /// Whether pages with an even number have headers and footers of their
    /// own.
    #[serde(skip_serializing_if = "is_default")]
    pub different_even_pages: bool,
    /// Whether what is changed from now on is tracked: see
    /// [`Document::edit_by`](crate::Document::edit_by).
    #[serde(skip_serializing_if = "is_default")]
    pub track_changes: bool,
    /// Whether files are written without the names and times of those who
    /// commented and changed something. The document still has them.
    #[serde(skip_serializing_if = "is_default")]
    pub remove_personal_information: bool,
}

/// A section where it stands in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionSpan {
    pub id: SectionId,
    /// Its blocks, as indices into [`Document::blocks`].
    pub blocks: Range<usize>,
}

impl Document {
    /// The settings of a section.
    pub fn section(&self, id: SectionId) -> Option<&Section> {
        match id {
            SectionId::LAST => Some(self.last_section()),
            _ => self.sections().get(&id),
        }
    }

    /// The document's sections in the order they stand in the text: at least
    /// the last one.
    pub fn section_spans(&self) -> Vec<SectionSpan> {
        let mut spans = Vec::new();
        let mut start = 0;
        let ends = |(index, block): (usize, &Block)| {
            let id = block.as_paragraph()?.section?;
            Some((id, index + 1))
        };
        for (id, end) in self.blocks().iter().enumerate().filter_map(ends) {
            if self.sections().contains_key(&id) {
                spans.push(SectionSpan {
                    id,
                    blocks: start..end,
                });
                start = end;
            }
        }
        spans.push(SectionSpan {
            id: SectionId::LAST,
            blocks: start..self.blocks().len(),
        });
        spans
    }

    /// The paragraph a section ends with. The last section has none.
    pub fn section_end(&self, id: SectionId) -> Option<BlockId> {
        let mut paragraphs = self.paragraphs();
        let (block, _) = paragraphs.find(|(_, paragraph)| paragraph.section == Some(id))?;
        Some(block)
    }

    /// The section a block of the body is in, by its index.
    pub fn section_of(&self, block: usize) -> SectionId {
        let ends = self.blocks().get(block..).unwrap_or_default().iter();
        ends.filter_map(|block| block.as_paragraph()?.section)
            .find(|id| self.sections().contains_key(id))
            .unwrap_or(SectionId::LAST)
    }

    /// The paper and margins of the pages a block of the body is on, or
    /// those of the last section for one that is not in the body.
    pub fn page_of(&self, block: BlockId) -> &PageSetup {
        let section = self.index_of(block).map(|index| self.section_of(index));
        let section = section.and_then(|id| self.section(id));
        section.map_or(self.page(), |section| &section.page)
    }

    /// The header or footer the pages of a kind show in the section at
    /// `index` of `spans`: its own, or that of the last one before with one.
    pub fn page_story(
        &self,
        spans: &[SectionSpan],
        index: usize,
        edge: PageEdge,
        kind: PageKind,
    ) -> Option<StoryId> {
        (spans.get(..=index)?.iter().rev())
            .filter_map(|span| self.section(span.id)?.stories(edge).get(kind))
            .next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditError, Origin, Paragraph, Position, TableDef, Tx};

    fn document(texts: &[&str]) -> Document {
        let mut builder = Document::builder();
        for text in texts {
            builder.push(Paragraph::with_text(*text));
        }
        builder.build()
    }

    fn edit<T>(doc: &mut Document, f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>) -> T {
        let before = doc.clone();
        let (result, transaction) = doc.edit(Origin::User, f).unwrap();
        // Whatever it did comes undone.
        let mut undone = doc.clone();
        undone.apply(&transaction.inverted()).unwrap();
        assert_eq!(undone, before);
        result
    }

    /// Each section's text, one line per paragraph.
    fn texts(doc: &Document) -> Vec<String> {
        let spans = doc.section_spans().into_iter();
        spans
            .map(|span| {
                let blocks = doc.blocks()[span.blocks].iter();
                let texts = blocks.map(|block| block.as_paragraph().unwrap().text());
                texts.collect::<Vec<_>>().join("|")
            })
            .collect()
    }

    #[test]
    fn a_break_cuts_a_section_in_two() {
        let mut doc = document(&["封面", "目录", "正文"]);
        let (first, third) = (doc.blocks()[0].id, doc.blocks()[2].id);
        edit(&mut doc, |tx| {
            tx.update_section(SectionId::LAST, |section| {
                section.first_page_number = Some(5)
            })?;
            tx.add_page_story(SectionId::LAST, PageEdge::Header, PageKind::Usual, vec![])
        });
        // Before a paragraph, no empty one is left behind.
        let next = edit(&mut doc, |tx| {
            tx.insert_section_break(Position::new(third, 0), SectionStart::OddPage)
        });
        assert_eq!(next, Position::new(third, 0));
        assert_eq!(texts(&doc), ["封面|目录", "正文"]);
        // Within one, it is cut.
        let at = Position::new(first, "封".len());
        edit(&mut doc, |tx| {
            tx.insert_section_break(at, SectionStart::NextPage)
        });
        assert_eq!(texts(&doc), ["封", "面|目录", "正文"]);

        // The first goes on as the whole was; the others follow it and show
        // its header until they get their own.
        let spans = doc.section_spans();
        let sections: Vec<&Section> = spans.iter().map(|s| doc.section(s.id).unwrap()).collect();
        assert_eq!(
            sections
                .iter()
                .map(|s| (s.start, s.first_page_number))
                .collect::<Vec<_>>(),
            [
                (SectionStart::NextPage, Some(5)),
                (SectionStart::NextPage, None),
                (SectionStart::OddPage, None),
            ]
        );
        let header = sections[0].headers.usual;
        assert!(header.is_some() && sections[1].headers.usual.is_none());
        let shown = |doc: &Document, index| {
            doc.page_story(&spans, index, PageEdge::Header, PageKind::Usual)
        };
        assert_eq!(shown(&doc, 2), header);
        let own = edit(&mut doc, |tx| {
            tx.add_page_story(spans[1].id, PageEdge::Header, PageKind::Usual, vec![])
        });
        assert_eq!(
            [0, 1, 2].map(|index| shown(&doc, index)),
            [header, Some(own), Some(own)]
        );
        assert_eq!(
            doc.page_story(&spans, 2, PageEdge::Footer, PageKind::Usual),
            None
        );
    }

    #[test]
    fn text_without_the_mark_of_its_section_is_in_the_next() {
        let mut doc = document(&["一二", "三四", "五"]);
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        let at = |block: usize, offset: usize| Position::new(ids[block], offset * 3);
        edit(&mut doc, |tx| {
            tx.insert_section_break(at(1, 0), SectionStart::NextPage)?;
            tx.insert_section_break(at(2, 0), SectionStart::Continuous)
        });
        let second = doc.section_spans()[1].id;
        assert_eq!(texts(&doc), ["一二", "三四", "五"]);

        // Enter leaves the section's end with the rest of the paragraph.
        edit(&mut doc, |tx| tx.split_block(at(1, 1)));
        assert_eq!(texts(&doc), ["一二", "三|四", "五"]);
        // Joined with the paragraph after its mark, text goes to that one's.
        edit(&mut doc, |tx| {
            tx.delete(crate::Range::new(at(0, 1), at(1, 1)))
        });
        assert_eq!(texts(&doc), ["一|四", "五"]);
        assert_eq!(doc.section_spans()[0].id, second);
        edit(&mut doc, |tx| tx.remove_section_break(second));
        assert_eq!(texts(&doc), ["一|四|五"]);
        // What was left behind is not saved.
        assert_eq!(doc.sections().len(), 2);
        assert!(doc.without_unused().sections().is_empty());
    }

    #[test]
    fn pasted_sections_are_their_own() {
        let mut doc = document(&["一", "二", "三"]);
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        edit(&mut doc, |tx| {
            tx.insert_section_break(Position::new(ids[1], 0), SectionStart::NextPage)
        });
        let both = crate::Range::new(doc.start(), Position::new(ids[1], 3));
        let copied = doc.copy_fragment(both).unwrap();
        edit(&mut doc, |tx| {
            tx.insert_fragment(Position::new(ids[2], 0), copied.clone())
        });
        assert_eq!(texts(&doc), ["一", "二|一", "二三"]);
        let spans = doc.section_spans();
        assert_ne!(spans[0].id, spans[1].id);
        assert_eq!(doc.section(spans[0].id), doc.section(spans[1].id));
        // Beside the body there are none.
        let story = edit(&mut doc, |tx| {
            tx.add_story(crate::StoryKind::Comment, copied.clone())
        });
        let mut paragraphs = doc
            .story(story)
            .unwrap()
            .iter()
            .filter_map(Block::as_paragraph);
        assert!(paragraphs.all(|paragraph| paragraph.section.is_none()));
    }

    #[test]
    fn sections_end_outside_tables_only() {
        let mut doc = document(&["前"]);
        let start = doc.start();
        edit(&mut doc, |tx| {
            tx.insert_table(start, TableDef::new(1, 1, 100.0))
        });
        let cell = doc
            .blocks()
            .iter()
            .find(|b| b.as_paragraph().unwrap().cell.is_some());
        let cell = Position::new(cell.unwrap().id, 0);
        let refused = doc.edit(Origin::User, |tx| {
            tx.insert_section_break(cell, SectionStart::NextPage)
        });
        assert_eq!(refused.unwrap_err(), EditError::NoSectionHere);
        // Right after a table, an empty paragraph ends the section.
        let after = doc.blocks().last().unwrap().id;
        edit(&mut doc, |tx| {
            tx.insert_section_break(Position::new(after, 0), SectionStart::NextPage)
        });
        assert_eq!(doc.section_spans().len(), 2);
        assert_eq!(doc.section_end(doc.section_spans()[0].id), Some(after));
    }

    #[test]
    fn a_table_gets_pages_of_its_own() {
        let mut doc = document(&["前", "后"]);
        let before = Position::new(doc.blocks()[0].id, 3);
        edit(&mut doc, |tx| {
            tx.insert_table(before, TableDef::new(2, 2, 100.0))
        });
        let table = *doc.tables().keys().next().unwrap();
        let cells = doc.table_blocks(table).unwrap();
        // A cell in its middle stands for the table.
        let cell = doc.blocks()[cells.start + 1].id;
        let own = edit(&mut doc, |tx| {
            tx.own_sections(cell, Some(cell), SectionStart::NextPage)
        });
        let spans = doc.section_spans();
        assert_eq!(texts(&doc), ["前", "||||", "后"]);
        assert_eq!(own, [spans[1].id]);
        assert_eq!(
            doc.table_blocks(table).unwrap().start,
            spans[1].blocks.start
        );
        // It has them now, and nothing more is cut.
        let first = doc.blocks()[0].id;
        let all = edit(&mut doc, |tx| {
            tx.own_sections(first, Some(cell), SectionStart::NextPage)
        });
        assert_eq!(all, [spans[0].id, spans[1].id]);
        assert_eq!(doc.section_spans(), spans);
    }

    #[test]
    fn text_from_the_cursor_on_gets_pages_of_its_own() {
        let mut doc = document(&["一", "二", "三"]);
        let second = doc.blocks()[1].id;
        let own = edit(&mut doc, |tx| {
            tx.own_sections(second, None, SectionStart::NextPage)
        });
        assert_eq!(texts(&doc), ["一", "二|三"]);
        assert_eq!(own, [SectionId::LAST]);
        // From the start of a section on is the section.
        let own = edit(&mut doc, |tx| {
            tx.own_sections(second, None, SectionStart::NextPage)
        });
        assert_eq!(own, [SectionId::LAST]);
        assert_eq!(doc.section_spans().len(), 2);
    }

    #[test]
    fn headers_no_section_shows_are_not_saved() {
        let mut doc = document(&["一"]);
        let add = |tx: &mut Tx<'_>, text: &str| {
            let new = vec![Paragraph::with_text(text)];
            tx.add_page_story(SectionId::LAST, PageEdge::Header, PageKind::First, new)
        };
        edit(&mut doc, |tx| add(tx, "旧"));
        let new = edit(&mut doc, |tx| add(tx, "新"));
        assert_eq!(doc.stories().count(), 2);
        let saved = doc.without_unused();
        assert_eq!(saved.stories().map(|(id, _)| id).collect::<Vec<_>>(), [new]);
    }
}
