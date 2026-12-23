//! Editing headers and footers on the page, with the same cursor as the
//! body.
//!
//! While one is edited the selection is in its story. The same story may
//! show on many pages; it is edited on one of them. A page with none gets
//! one to put the cursor in. If nothing is typed into that, it goes again
//! without a trace.

use super::{EditKind, Editor, Selection, input::delete_selection, text_view::TextView};
use crate::actions::*;
use crate::layout::{DocumentLayout, PageStory};
use gpui_kit::{Context, Pixels, Point, SharedString, Window, px};
use kernova_document::{
    EditError, Field, Origin, PageEdge, PageKind, Paragraph, Position, SectionId, StoryId,
    Transaction, Tx,
};
use std::rc::Rc;

/// The header or footer being edited.
pub(super) struct PageTextEdit {
    pub(super) story: StoryId,
    pub(super) edge: PageEdge,
    /// The page, from 0, on which it is edited.
    pub(super) page: usize,
    /// It as last laid out.
    pub(super) shown: Option<PageStory>,
    /// What added it, if that was done to edit it here and nothing has
    /// changed since. It is not in the history then.
    added: Option<Transaction>,
    /// The selection in the body, to go back to.
    pub(super) body: Selection,
}

/// Which header or footer is being edited, for the commands about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PageTextPlace {
    pub edge: PageEdge,
    /// The page it is edited on, from 0.
    pub page: usize,
    /// The section of that page, by its index, of how many.
    pub section: usize,
    pub sections: usize,
    /// Which of the section's pages show it.
    pub kind: PageKind,
    /// Whether it is that of the section before, so that a change to one is
    /// a change to both. `None` in the first section.
    pub linked: Option<bool>,
    pub different_first_page: bool,
    pub different_even_pages: bool,
}

/// What marks the edge of the body on a page while headers and footers are
/// edited.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeMark {
    pub edge: PageEdge,
    /// Where the body starts below a header or ends above a footer, from the
    /// page's top.
    pub y: Pixels,
    /// Where the body's lines start and end, from the page's left edge.
    pub body: (Pixels, Pixels),
    pub label: SharedString,
    /// Whether it is that of the section before.
    pub linked: bool,
}

impl Editor {
    /// The text the cursor is in, as last laid out.
    pub(super) fn text_view(&self) -> Option<TextView> {
        match &self.page_text {
            Some(edit) => Some(TextView::story(edit.page, edit.shown.as_ref()?)),
            None => Some(TextView::body(self.layout.clone()?)),
        }
    }

    /// The story the cursor is in.
    pub(super) fn story(&self) -> StoryId {
        (self.page_text.as_ref()).map_or(StoryId::BODY, |edit| edit.story)
    }

    /// The first position of the text the cursor is in.
    pub(super) fn text_start(&self) -> Position {
        let first = self.text_blocks().first();
        first.map_or(self.doc.start(), |block| Position::new(block.id, 0))
    }

    /// The last position of the text the cursor is in.
    pub(super) fn text_end(&self) -> Position {
        let last = self.text_blocks().last();
        last.map_or(self.doc.end(), |block| {
            let len = block.as_paragraph().map_or(0, Paragraph::len);
            Position::new(block.id, len)
        })
    }

    /// The section the cursor is in, whose pages show the text around it.
    pub(super) fn section_here(&self) -> SectionId {
        match (&self.page_text, &self.layout) {
            (Some(edit), Some(layout)) => {
                let spans = self.doc.section_spans();
                let index = layout.section_of_page(edit.page).min(spans.len() - 1);
                spans[index].id
            }
            _ => {
                let block = self.doc.index_of(self.selection.head.block);
                self.doc.section_of(block.unwrap_or(0))
            }
        }
    }

    /// The width of the text around the cursor, in points.
    pub(super) fn text_width(&self) -> f32 {
        let section = self.doc.section(self.section_here());
        section
            .map_or(self.doc.page(), |section| &section.page)
            .content_width()
    }

    /// The header or footer whose place, above or below the body of a page,
    /// holds a point in window coordinates, and the page.
    pub(super) fn page_edge_at(&self, at: Point<Pixels>) -> Option<(PageEdge, usize)> {
        let layout = self.layout.as_ref()?;
        let (page, Point { x, y }) = self.on_page(layout, self.to_content(at));
        let geometry = layout.pages[page].geometry;
        let body = layout.body(page);
        if x < px(0.) || x > geometry.width {
            None
        } else if y >= px(0.) && y < body.top() {
            Some((PageEdge::Header, page))
        } else if y > body.bottom() && y <= geometry.height {
            Some((PageEdge::Footer, page))
        } else {
            None
        }
    }

    /// Whether a header or footer is being edited.
    pub fn is_editing_page_text(&self) -> bool {
        self.page_text.is_some()
    }

    /// The header or footer being edited.
    pub fn page_text_place(&self) -> Option<PageTextPlace> {
        let edit = self.page_text.as_ref()?;
        let layout = self.layout.as_ref()?;
        let spans = self.doc.section_spans();
        let section = layout.section_of_page(edit.page).min(spans.len() - 1);
        let settings = self.doc.section(spans[section].id)?;
        let kind = layout.page_kind(edit.page);
        let own = settings.stories(edit.edge).get(kind).is_some();
        Some(PageTextPlace {
            edge: edit.edge,
            page: edit.page,
            section,
            sections: spans.len(),
            kind,
            linked: (section > 0).then_some(!own),
            different_first_page: settings.different_first_page,
            different_even_pages: self.doc.settings().different_even_pages,
        })
    }

    /// Starts editing the header or footer of page `page`, from 0, as
    /// double-clicking it does. A page without one gets one.
    pub fn edit_page_text(
        &mut self,
        edge: PageEdge,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        let layout = self.laid_out(window);
        let page = page.min(layout.page_count() - 1);
        let is_here = |edit: &PageTextEdit| edit.edge == edge && edit.page == page;
        if self.page_text.as_ref().is_some_and(is_here) {
            return;
        }
        let shown = layout.page_story(page, edge);
        let body = match &self.page_text {
            Some(edit) => edit.body,
            None => self.selection,
        };
        // One that was only looked at goes.
        self.drop_added_page_text();
        let (story, added) = match shown.filter(|story| self.doc.story(*story).is_some()) {
            Some(story) => (story, None),
            None => {
                // The sections after the first follow it, so that all pages
                // without a header get the same one, as in Word.
                let first = self.doc.section_spans()[0].id;
                let kind = layout.page_kind(page);
                let add = |tx: &mut Tx<'_>| tx.add_page_story(first, edge, kind, Vec::new());
                match self.doc.edit(Origin::User, add) {
                    Ok((story, added)) => {
                        self.follow(added.changes(&self.doc));
                        (story, Some(added))
                    }
                    Err(error) => {
                        log::warn!("could not add a header or footer: {error}");
                        return;
                    }
                }
            }
        };
        self.page_text = Some(PageTextEdit {
            story,
            edge,
            page,
            shown: None,
            added,
            body,
        });
        let start = self.text_start();
        self.select(Selection::collapsed(start), window, cx);
        self.laid_out(window);
    }

    /// Goes to the body, or to a page that shows a header or footer, to edit
    /// it. Returns false if none does.
    pub(super) fn show_story(
        &mut self,
        story: StoryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if story == StoryId::BODY {
            self.end_page_text_edit(window, cx);
            return true;
        }
        let near = self.current_page() - 1;
        let shown = self.laid_out(window).page_showing(story, near);
        if let Some((page, edge)) = shown {
            self.edit_page_text(edge, page, window, cx);
        }
        self.story() == story
    }

    /// Stops editing the header or footer, and goes back to where the cursor
    /// was in the body.
    pub fn end_page_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.drop_added_page_text();
        let Some(edit) = self.page_text.take() else {
            return;
        };
        let selection = Selection {
            anchor: self.clamp(edit.body.anchor),
            head: self.clamp(edit.body.head),
            upstream: false,
        };
        self.select(selection, window, cx);
        window.focus(&self.focus_handle, cx);
    }

    pub(super) fn end_page_text_action(
        &mut self,
        _: &EndPageTextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_page_text_edit(window, cx);
    }

    /// Takes away the header or footer that was added to be edited, if
    /// nothing was done to it.
    pub(super) fn drop_added_page_text(&mut self) {
        let added = |edit: &mut PageTextEdit| edit.added.take();
        let Some(added) = self.page_text.as_mut().and_then(added) else {
            return;
        };
        let removal = added.inverted();
        match self.doc.apply(&removal) {
            Ok(()) => self.follow(removal.changes(&self.doc)),
            Err(error) => log::warn!("could not take away an empty header: {error}"),
        }
    }

    /// Notes for undo that a header or footer was added, as something else
    /// is to be noted. Whether there was one, whose text that is part of.
    pub(super) fn keep_added_page_text(&mut self) -> bool {
        let added = |edit: &mut PageTextEdit| edit.added.take();
        let Some(mut added) = self.page_text.as_mut().and_then(added) else {
            return false;
        };
        if let Some(edit) = &self.page_text {
            added.selection_before = Some(edit.body.range());
        }
        self.history.record(added);
        true
    }

    /// Makes what is being edited follow the selection, which undo, a search
    /// or a change of the pages may have put elsewhere, and lays the header
    /// or footer out.
    pub(super) fn follow_page_text(&mut self, layout: &Rc<DocumentLayout>, window: &Window) {
        let head = self.selection.head.block;
        let story = self.doc.story_of(head).unwrap_or(StoryId::BODY);
        if story == StoryId::BODY {
            if self.page_text.is_some() {
                self.drop_added_page_text();
                self.page_text = None;
            }
            return;
        }
        let near = match &self.page_text {
            Some(edit) => edit.page,
            None => self.pages_reported.1.saturating_sub(1),
        };
        let Some((page, edge)) = layout.page_showing(story, near) else {
            // No page shows it any more.
            let body = self.page_text.take().map(|edit| edit.body);
            let start = Selection::collapsed(self.doc.start());
            self.selection = body.unwrap_or(start);
            self.selection.anchor = self.clamp(self.selection.anchor);
            self.selection.head = self.clamp(self.selection.head);
            return;
        };
        let stories = self.page_stories(layout, page, window);
        let shown = stories.into_iter().find(|story| story.edge == edge);
        match &mut self.page_text {
            Some(edit) => {
                (edit.story, edit.edge, edit.page) = (story, edge, page);
                edit.shown = shown;
            }
            None => {
                self.page_text = Some(PageTextEdit {
                    story,
                    edge,
                    page,
                    shown,
                    added: None,
                    body: Selection::collapsed(self.doc.start()),
                });
            }
        }
    }

    /// The header and footer of a page.
    pub(super) fn page_stories(
        &mut self,
        layout: &DocumentLayout,
        page: usize,
        window: &Window,
    ) -> Vec<PageStory> {
        let fonts = self.font_book(window);
        layout.page_stories(page, &self.doc, &fonts, window.text_system())
    }

    /// Goes on editing at the same edge of the same page after a change of
    /// which header or footer it shows.
    pub(super) fn edit_page_text_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.page_text.as_mut() else {
            return;
        };
        let (edge, page) = (edit.edge, edit.page);
        let layout = self.lay_out(window);
        let page = page.min(layout.page_count() - 1);
        let shown = layout.page_story(page, edge);
        if shown.is_some() && shown == self.page_text.as_ref().map(|edit| edit.story) {
            return;
        }
        // Whichever page this was on, it is another header now.
        if let Some(edit) = self.page_text.as_mut() {
            edit.page = usize::MAX;
        }
        self.edit_page_text(edge, page, window, cx);
    }

    /// Changes a header's or footer's section, or the settings of the
    /// document, as one step to undo.
    fn change_page_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    ) {
        self.edit(EditKind::Untracked, window, cx, |tx, selection| {
            f(tx)?;
            Ok(selection)
        });
        self.edit_page_text_again(window, cx);
    }

    /// Gives the first page of the section at the cursor a header and footer
    /// of its own, or not.
    pub fn set_different_first_page(
        &mut self,
        different: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = self.section_here();
        self.change_page_text(window, cx, |tx| {
            tx.update_section(section, |section| section.different_first_page = different)
        });
    }

    /// Gives pages with an even number headers and footers of their own, or
    /// not.
    pub fn set_different_even_pages(
        &mut self,
        different: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_page_text(window, cx, |tx| {
            tx.update_settings(|settings| settings.different_even_pages = different)
        });
    }

    /// Makes the header or footer being edited that of the section before,
    /// or one of its own, which starts with the same text.
    pub fn set_page_text_linked(
        &mut self,
        linked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.page_text_place() else {
            return;
        };
        if place.linked.is_none_or(|now| now == linked) {
            return;
        }
        let section = self.section_here();
        let blocks = self.doc.story(self.story()).unwrap_or_default();
        let copy: Vec<Paragraph> = (blocks.iter())
            .filter_map(|block| block.as_paragraph().cloned())
            .collect();
        self.change_page_text(window, cx, |tx| {
            if linked {
                tx.update_section(section, |section| {
                    *section.stories_mut(place.edge).get_mut(place.kind) = None;
                })
            } else {
                tx.add_page_story(section, place.edge, place.kind, copy)?;
                Ok(())
            }
        });
    }

    /// Goes to the header or footer of another section: the next one's or
    /// the one's before.
    pub fn go_to_section_page_text(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.page_text.as_ref() else {
            return;
        };
        let (edge, page) = (edit.edge, edit.page);
        let layout = self.laid_out(window);
        // The pages of a kind come one after another; go to the next page of
        // another kind or section.
        let look = |page: usize| (layout.section_of_page(page), layout.page_kind(page));
        let here = look(page);
        let target = match forward {
            true => (page + 1..layout.page_count()).find(|other| look(*other) != here),
            false => (0..page).rev().find(|other| look(*other) != here),
        };
        if let Some(page) = target {
            self.edit_page_text(edge, page, window, cx);
        }
    }

    /// Puts a field, such as the page number, in place of the selection.
    pub fn insert_field(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            Ok(Selection::collapsed(tx.insert_field(at, field)?))
        });
    }

    /// The marks at the edges of a page's body while headers and footers are
    /// edited.
    pub(super) fn edge_marks(&self, layout: &DocumentLayout, page: usize) -> Vec<EdgeMark> {
        let spans = self.doc.section_spans();
        let index = layout.section_of_page(page).min(spans.len() - 1);
        let Some(section) = self.doc.section(spans[index].id) else {
            return Vec::new();
        };
        let kind = layout.page_kind(page);
        let which = match kind {
            PageKind::First => "首页",
            PageKind::Even => "偶数页",
            PageKind::Usual if self.doc.settings().different_even_pages => "奇数页",
            PageKind::Usual => "",
        };
        let body = layout.body(page);
        let mark = |edge: PageEdge| {
            let (name, y) = match edge {
                PageEdge::Header => ("页眉", body.top()),
                PageEdge::Footer => ("页脚", body.bottom()),
            };
            let label = match spans.len() {
                1 => format!("{which}{name}"),
                _ => format!("{which}{name}，第 {} 节", index + 1),
            };
            EdgeMark {
                edge,
                y,
                body: (body.left(), body.right()),
                label: label.into(),
                linked: index > 0 && section.stories(edge).get(kind).is_none(),
            }
        };
        vec![mark(PageEdge::Header), mark(PageEdge::Footer)]
    }
}
