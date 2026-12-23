//! Sections and their pages: where one ends, its paper and margins, and how
//! its pages are numbered.

use super::{EditKind, Editor, Selection, input::delete_selection};
use gpui_kit::{Context, Window};
use kernova_document::{
    Document, FieldKind, NumberFormat, PageEdge, PageKind, PageSetup, PageText, Paragraph,
    Position, Section, SectionId, SectionStart, StoryId,
};

/// Which pages a change of the paper, the margins and the like is for:
/// Word's 应用于.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageScope {
    /// 本节: those of the sections the selection is in.
    #[default]
    Section,
    /// 整篇文档.
    Document,
    /// 插入点之后: those from the cursor on, which starts a section.
    FromCursor,
    /// 所选文字: those of the selected paragraphs, which get a section of
    /// their own.
    Selection,
}

/// What Word's 页面设置 dialog sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSettings {
    pub page: PageSetup,
    pub start: SectionStart,
    pub different_first_page: bool,
    pub different_even_pages: bool,
}

impl Editor {
    /// Ends the section at the cursor, in place of the selection. What
    /// follows starts as `start` says. Nothing happens within a table or a
    /// header.
    pub fn insert_section_break(
        &mut self,
        start: SectionStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_insert_section_break() {
            return;
        }
        self.edit(EditKind::Untracked, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            Ok(Selection::collapsed(tx.insert_section_break(at, start)?))
        });
    }

    /// Whether a section can end where the cursor is.
    pub fn can_insert_section_break(&self) -> bool {
        let paragraph = self.doc.paragraph(self.selection.head.block);
        !self.is_editing_page_text() && paragraph.is_some_and(|p| p.cell.is_none())
    }

    /// The settings of the section the cursor is in.
    pub fn section(&self) -> &Section {
        let section = self.doc.section(self.section_here());
        let last = || self.doc.section(SectionId::LAST);
        section
            .or_else(last)
            .expect("every document has a last section")
    }

    /// What the page setup dialog shows for the section the cursor is in.
    pub fn page_settings(&self) -> PageSettings {
        let section = self.section();
        PageSettings {
            page: section.page,
            start: section.start,
            different_first_page: section.different_first_page,
            different_even_pages: self.doc.settings().different_even_pages,
        }
    }

    /// What a change can be for as things stand, in Word's order, and which
    /// of them the dialog starts with.
    pub fn page_scopes(&self) -> (Vec<PageScope>, PageScope) {
        let several = !self.doc.sections().is_empty();
        let mut scopes = Vec::new();
        if several {
            scopes.push(PageScope::Section);
        }
        if !self.is_editing_page_text() {
            scopes.push(match self.selection.is_collapsed() {
                true => PageScope::FromCursor,
                false => PageScope::Selection,
            });
        }
        scopes.push(PageScope::Document);
        let usual = match several {
            true => PageScope::Section,
            false => PageScope::Document,
        };
        (scopes, usual)
    }

    /// Changes the paper or the margins of the sections the selection is in,
    /// as one step to undo.
    pub fn change_page(
        &mut self,
        change: impl Fn(PageSetup) -> PageSetup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = SectionStart::default();
        self.change_sections(PageScope::Section, start, None, window, cx, |section| {
            section.page = change(section.page);
        });
    }

    /// Sets up pages as Word's 页面设置 dialog does, as one step to undo.
    pub fn set_page_settings(
        &mut self,
        scope: PageScope,
        settings: PageSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, even) = (settings.start, settings.different_even_pages);
        self.change_sections(scope, start, Some(even), window, cx, |section| {
            section.page = settings.page;
            section.different_first_page = settings.different_first_page;
            // The sections of a whole document keep where they start.
            if scope != PageScope::Document {
                section.start = start;
            }
        });
    }

    fn change_sections(
        &mut self,
        scope: PageScope,
        start: SectionStart,
        different_even_pages: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Section),
    ) {
        let scope = match scope {
            // Both are about the body.
            PageScope::FromCursor | PageScope::Selection if self.is_editing_page_text() => {
                PageScope::Section
            }
            scope => scope,
        };
        let here = self.section_here();
        let (from, to) = self.ordered_selection();
        self.edit(EditKind::Untracked, window, cx, |tx, mut selection| {
            let sections = match scope {
                PageScope::Document => {
                    let spans = tx.doc().section_spans().into_iter();
                    spans.map(|span| span.id).collect()
                }
                PageScope::Section => sections_touched(tx.doc(), here, from, to),
                PageScope::Selection => tx.own_sections(from.block, Some(to.block), start)?,
                PageScope::FromCursor => {
                    let in_table = tx.doc().paragraph(from.block);
                    let in_table = in_table.is_some_and(|p| p.cell.is_some());
                    let mut at = from;
                    if at.offset > 0 && !in_table {
                        at = tx.insert_section_break(at, start)?;
                        selection = Selection::collapsed(at);
                    }
                    tx.own_sections(at.block, None, start)?
                }
            };
            for id in sections {
                tx.update_section(id, &change)?;
            }
            if let Some(different) = different_even_pages {
                tx.update_settings(|settings| settings.different_even_pages = different)?;
            }
            Ok(selection)
        });
        self.edit_page_text_again(window, cx);
    }

    /// Makes `text`, with a page number in it, the header or footer of the
    /// page the cursor is on, as Word's 页码 gallery does, and goes on in it.
    pub fn insert_page_number(
        &mut self,
        edge: PageEdge,
        text: &PageText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.current_page() - 1;
        self.edit_page_text(edge, page, window, cx);
        let story = self.story();
        if story == StoryId::BODY {
            return;
        }
        self.edit(EditKind::Untracked, window, cx, |tx, selection| {
            let paragraph = text.to_paragraph(tx.page_text_style(edge)?);
            let len = paragraph.len();
            tx.replace_story(story, vec![paragraph])?;
            let first = tx.doc().story(story).and_then(|blocks| blocks.first());
            Ok(first.map_or(selection, |first| {
                Selection::collapsed(Position::new(first.id, len))
            }))
        });
    }

    /// Whether the headers or footers of the section the cursor is in show
    /// page numbers.
    pub fn has_page_numbers(&self) -> bool {
        let stories = page_texts(&self.doc, self.section_here());
        stories.iter().any(|(story, _)| {
            let mut paragraphs = paragraphs(&self.doc, *story);
            paragraphs.any(|(_, paragraph)| paragraph.fields().any(|(_, f)| is_number(f.kind)))
        })
    }

    /// Takes the page numbers out of the headers and footers of the section
    /// the cursor is in, with the words that only go with them, as Word's
    /// 删除页码 does. A header left without text goes, if no section before
    /// has one that would show instead.
    pub fn remove_page_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = page_texts(&self.doc, self.section_here());
        self.edit(EditKind::Untracked, window, cx, |tx, selection| {
            for (story, owner) in texts {
                let numbered: Vec<_> = paragraphs(tx.doc(), story)
                    .filter(|(_, p)| p.fields().any(|(_, field)| is_number(field.kind)))
                    .map(|(id, _)| id)
                    .collect();
                if numbered.is_empty() {
                    continue;
                }
                for id in numbered {
                    tx.update_paragraph(id, without_number)?;
                }
                let empty = paragraphs(tx.doc(), story).all(|(_, p)| p.is_empty());
                if let Some((section, edge, kind)) = owner.filter(|_| empty) {
                    tx.update_section(section, |section| {
                        *section.stories_mut(edge).get_mut(kind) = None;
                    })?;
                }
            }
            Ok(selection)
        });
        self.edit_page_text_again(window, cx);
    }

    /// Sets how the pages of the section at the cursor are numbered: from
    /// which number, or on from the section before, and in what form.
    pub fn set_page_numbering(
        &mut self,
        first: Option<u32>,
        format: NumberFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = self.section_here();
        self.edit(EditKind::Untracked, window, cx, |tx, selection| {
            tx.update_section(section, |section| {
                section.first_page_number = first;
                section.page_number_format = format;
            })?;
            Ok(selection)
        });
    }
}

/// The sections a selection is in: that of the page a header is edited on,
/// if it is in one.
fn sections_touched(
    doc: &Document,
    here: SectionId,
    from: Position,
    to: Position,
) -> Vec<SectionId> {
    let (Some(from), Some(to)) = (doc.index_of(from.block), doc.index_of(to.block)) else {
        return vec![here];
    };
    let spans = doc.section_spans().into_iter();
    let touched = spans.filter(|span| span.blocks.start <= to && from < span.blocks.end);
    touched.map(|span| span.id).collect()
}

/// Where a header or footer is a section's own.
type Owner = (SectionId, PageEdge, PageKind);

/// The headers and footers a section shows, each with where it is the first
/// section's own: there it can go without another showing instead.
fn page_texts(doc: &Document, section: SectionId) -> Vec<(StoryId, Option<Owner>)> {
    let spans = doc.section_spans();
    let index = spans.iter().position(|span| span.id == section);
    let index = index.unwrap_or(spans.len() - 1);
    let mut texts = Vec::new();
    for edge in [PageEdge::Header, PageEdge::Footer] {
        for kind in [PageKind::Usual, PageKind::First, PageKind::Even] {
            let Some(story) = doc.page_story(&spans, index, edge, kind) else {
                continue;
            };
            let first = doc.section(spans[0].id).map(|s| s.stories(edge).get(kind));
            let owner = (first == Some(Some(story))).then_some((spans[0].id, edge, kind));
            texts.push((story, owner));
        }
    }
    texts
}

fn paragraphs(
    doc: &Document,
    story: StoryId,
) -> impl Iterator<Item = (kernova_document::BlockId, &Paragraph)> {
    let blocks = doc.story(story).unwrap_or_default().iter();
    blocks.filter_map(|block| Some((block.id, block.as_paragraph()?)))
}

fn is_number(field: FieldKind) -> bool {
    field == FieldKind::PageNumber
}

/// Takes the page number out of a paragraph; and all else, if that is only
/// what a page number is given with, as in 第 3 页，共 9 页.
fn without_number(paragraph: &mut Paragraph) {
    let words: String = (paragraph.runs.iter())
        .filter(|run| run.props.field.is_none())
        .map(|run| run.text.replace("Page", "").replace("of", ""))
        .collect();
    let only_number = |c: char| c.is_whitespace() || "第页共，,/-–—|~".contains(c);
    if words.chars().all(only_number) {
        paragraph.runs.clear();
        return;
    }
    paragraph
        .runs
        .retain(|run| !run.props.field.is_some_and(|field| is_number(field.kind)));
    paragraph.normalize();
}
