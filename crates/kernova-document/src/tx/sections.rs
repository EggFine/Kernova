//! What an edit can do to sections and their headers and footers.

use super::Tx;
use crate::step::{Part, Setting, Step, format_of};
use crate::{
    Attribute, Block, BlockId, Change, Document, EditError, PageEdge, PageKind, PageSetup,
    Paragraph, ParagraphAttribute, Position, Rare, Section, SectionAttribute, SectionId,
    SectionStart, Settings, SettingsAttribute, StoryId, StoryKind, StyleId, Styles,
};

impl Tx<'_> {
    /// Ends a section at a position in the body, and returns where the text
    /// after it starts. That is in the section that was there, which now
    /// starts as `start` says and shows the headers and footers of the new
    /// one before it.
    ///
    /// At the start of a paragraph, the section ends with the one before,
    /// without leaving an empty one behind. So it does at the start of a
    /// table, inside of which none can end.
    pub fn insert_section_break(
        &mut self,
        at: Position,
        start: SectionStart,
    ) -> Result<Position, EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        if index >= self.doc.blocks().len() {
            return Err(EditError::NoSectionHere);
        }
        let table = paragraph.cell.map(|cell| cell.table);
        let mut format = format_of(paragraph);
        if at.offset > 0 {
            format.props.page_break_before = None;
        }
        // Where the paragraph before can end the section, it does.
        let before = index
            .checked_sub(1)
            .map(|index| &self.doc.blocks()[index])
            .filter(|_| at.offset == 0)
            .filter(|block| {
                let paragraph = block.as_paragraph();
                paragraph.is_some_and(|p| p.cell.is_none() && p.section.is_none())
            })
            .map(|block| block.id);
        if table.is_some() && before.is_none() {
            return Err(EditError::NoSectionHere);
        }
        let after = self.doc.section_of(index);
        let section = self.doc.section(after);
        let section = section.ok_or(EditError::UnknownSection(after))?.clone();
        let id = self.doc.alloc_section_id();
        self.push(Step::Add(Box::new(Part::Section(id, section))))?;
        let (last, next) = match before {
            Some(before) => (before, at),
            None => (at.block, self.split(at, format, Rare::default())?),
        };
        self.end_section(last, Some(id))?;
        self.update_section(after, |section| {
            *section = Section {
                start,
                first_page_number: None,
                headers: Default::default(),
                footers: Default::default(),
                ..section.clone()
            };
        })?;
        Ok(next)
    }

    /// Gives paragraphs sections of their own, whose pages can be made unlike
    /// those of the text around them, and returns these: one, unless the
    /// paragraphs are in several already. They and the text after them start
    /// as `start` says. Tables go whole.
    ///
    /// Without a last paragraph, they go on to the end of the document.
    pub fn own_sections(
        &mut self,
        first: BlockId,
        last: Option<BlockId>,
        start: SectionStart,
    ) -> Result<Vec<SectionId>, EditError> {
        let index = |doc: &Document, id| doc.index_of(id).ok_or(EditError::NoSectionHere);
        let starts = |doc: &Document, at| {
            let mut spans = doc.section_spans().into_iter();
            spans.any(|span| span.blocks.start == at)
        };
        if let Some(last) = last {
            let mut after = self.doc.whole_table(index(self.doc, last)?).end;
            // An empty paragraph that only ends the section, as after a
            // table, goes with them.
            let next = self.doc.blocks().get(after).and_then(Block::as_paragraph);
            if next.is_some_and(|next| next.is_empty() && next.section.is_some()) {
                after += 1;
            }
            if after < self.doc.blocks().len() && !starts(self.doc, after) {
                let next = Position::new(self.doc.blocks()[after].id, 0);
                self.insert_section_break(next, start)?;
            }
        }
        let from = self.doc.whole_table(index(self.doc, first)?).start;
        if from > 0 && !starts(self.doc, from) {
            self.insert_section_break(Position::new(self.doc.blocks()[from].id, 0), start)?;
        }
        let first = index(self.doc, first)?;
        let end = self.doc.blocks().len() - 1;
        let last = last.map_or(Ok(end), |last| index(self.doc, last))?;
        let spans = self.doc.section_spans().into_iter();
        let touched = spans.filter(|s| s.blocks.start <= last && first < s.blocks.end);
        Ok(touched.map(|span| span.id).collect())
    }

    /// Takes away where a section ends: its text becomes part of the one
    /// after it.
    pub fn remove_section_break(&mut self, id: SectionId) -> Result<(), EditError> {
        let end = self.doc.section_end(id);
        self.end_section(end.ok_or(EditError::UnknownSection(id))?, None)
    }

    /// Makes a section end with a paragraph, or none.
    pub(crate) fn end_section(
        &mut self,
        block: BlockId,
        section: Option<SectionId>,
    ) -> Result<(), EditError> {
        let paragraph = self.doc.paragraph(block);
        let old = paragraph.ok_or(EditError::NotAParagraph(block))?.section;
        if old == section {
            return Ok(());
        }
        let change = Change::new(
            ParagraphAttribute::Section(old),
            ParagraphAttribute::Section(section),
        );
        self.push(Step::Set(Setting::Paragraph(block, change)))
    }

    /// Makes the section of a paragraph to be put in its own: it cannot end
    /// where another paragraph ends it, so it gets one like it. Where none
    /// can end, or if the document has no such section, it ends none.
    pub(super) fn own_section(
        &mut self,
        paragraph: &mut Paragraph,
        in_body: bool,
    ) -> Result<(), EditError> {
        let Some(id) = paragraph.section.take() else {
            return Ok(());
        };
        let Some(section) = self.doc.sections().get(&id) else {
            return Ok(());
        };
        if !in_body || paragraph.cell.is_some() {
            return Ok(());
        }
        let section = section.clone();
        paragraph.section = Some(match self.doc.section_end(id) {
            None => id,
            Some(_) => {
                let copy = self.doc.alloc_section_id();
                self.push(Step::Add(Box::new(Part::Section(copy, section))))?;
                copy
            }
        });
        Ok(())
    }

    /// Changes the settings of a section.
    pub fn update_section(
        &mut self,
        id: SectionId,
        f: impl FnOnce(&mut Section),
    ) -> Result<(), EditError> {
        let old = self.doc.section(id);
        let mut section = old.ok_or(EditError::UnknownSection(id))?.clone();
        f(&mut section);
        for story in section.headers.iter().chain(section.footers.iter()) {
            if self.doc.story(story).is_none() {
                return Err(EditError::StoryNotFound(story));
            }
        }
        let old = self.doc.section(id).expect("found above");
        let changes = SectionAttribute::changes(old, &section);
        self.set_all(changes, |change| Setting::Section(id, change))
    }

    /// Gives every section the same paper and margins.
    pub fn set_page(&mut self, page: PageSetup) -> Result<(), EditError> {
        for span in self.doc.section_spans() {
            self.update_section(span.id, |section| section.page = page)?;
        }
        Ok(())
    }

    /// Changes what holds for the document as a whole.
    pub fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) -> Result<(), EditError> {
        let mut settings = *self.doc.settings();
        f(&mut settings);
        let changes = SettingsAttribute::changes(self.doc.settings(), &settings);
        self.set_all(changes, Setting::Document)
    }

    /// Gives a section a header or footer of its own, for the pages of a
    /// kind, and returns the story it is in. Without paragraphs it starts
    /// empty, in the style for headers or footers.
    pub fn add_page_story(
        &mut self,
        section: SectionId,
        edge: PageEdge,
        kind: PageKind,
        mut paragraphs: Vec<Paragraph>,
    ) -> Result<StoryId, EditError> {
        let style = self.page_text_style(edge)?;
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new().with_style(style));
        }
        let story_kind = match edge {
            PageEdge::Header => StoryKind::Header,
            PageEdge::Footer => StoryKind::Footer,
        };
        let story = self.add_story(story_kind, paragraphs)?;
        self.update_section(section, |section| {
            *section.stories_mut(edge).get_mut(kind) = Some(story);
        })?;
        Ok(story)
    }

    /// The style of the text in headers or footers, which the document gets
    /// if it lacks it.
    pub fn page_text_style(&mut self, edge: PageEdge) -> Result<StyleId, EditError> {
        let style = Styles::page_text(edge);
        let id = style.id.clone();
        if !self.doc.styles().contains(&id) {
            self.set_style(style)?;
        }
        Ok(id)
    }
}
