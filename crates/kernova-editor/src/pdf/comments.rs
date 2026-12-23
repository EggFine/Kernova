//! The comments in a PDF: cards in a column beside each page, which is made
//! smaller to leave room for it, as Word prints them. The sheets stay the
//! size they are.
//!
//! A line leads from a text to its card. Where the card is far from its text
//! a number says which it belongs to instead, for lines that run far over the
//! page cross what they pass and are hard to follow. Cards that find no room
//! beside their page follow on a sheet of their own after it, so none is left
//! out, and have numbers as well.

use super::{Writer, fill, pt, rect};
use crate::card_stack::{GAP, fit_between, stack};
use crate::editor::text_beside;
use crate::fonts::FontBook;
use crate::layout::{DocumentLayout, PageGeometry};
use crate::text_box::{BoxParagraph, BoxRun, BoxStyle, TextBox, draw_text_box, layout_text_box};
use gpui_kit::{Bounds, Hsla, Pixels, WindowTextSystem, px, rgb, white};
use kernova_document::{
    Author, Color, Document, IMAGE_CHAR, Moment, Range, StoryId, TrackedChange, TrackedKind,
};
use krilla::geom::{Path, PathBuilder, Transform};
use krilla::paint::Stroke;
use krilla::surface::Surface;
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

/// How a PDF shows comments.
#[derive(Clone, Copy, Debug)]
pub struct PrintedComments {
    /// Says when a comment was written.
    pub say_when: fn(Moment) -> String,
}

/// Says what a tracked change did.
type SayChange = fn(&Document, &TrackedChange) -> String;

// Lengths in points, before the page and its cards are made smaller.

/// The column beside a page, and a card in it.
const COLUMN: f32 = 204.;
const CARD: f32 = 183.;
/// From a card's edge to what it says.
const INSET: f32 = 8.;
const INSIDE: f32 = CARD - INSET * 2.;
/// From the sheet's top and bottom to the cards.
const MARGIN: f32 = 20.;
const CORNER: f32 = 3.;
/// Between a line of text and the line to its card.
const OFF_TEXT: f32 = 4.5;
/// How far from the page's edge the line to a card turns towards it.
const TURN: f32 = 30.;
/// The furthest up or down that a line leads to a card.
const FAR: f32 = 54.;
/// How high the number is that a card far from its text has, and what its
/// place on the card takes of the width.
const NUMBER: f32 = 11.;
const NUMBER_ROOM: f32 = 24.;
/// From a note's edge to what it says, and how large the dot before that is.
const NOTE_INSET: f32 = 3.;
const DOT: f32 = 4.;
/// How strong the tint of commented text is.
const TINT: f32 = 0.18;
/// The least room to start a card in that no column has room for.
const WORTH_STARTING: f32 = 100.;
/// How many characters say which text a card is on, away from it.
const QUOTED: usize = 24;

const BAND: u32 = 0xF4F4F5;
const BORDER: u32 = 0xD4D4D8;
const MUTED: Color = Color::rgb(0x5F, 0x5F, 0x66);

/// The comments of a document, laid out for its PDF.
pub(super) struct Cards<'a> {
    doc: &'a Document,
    fonts: &'a FontBook,
    text_system: &'a WindowTextSystem,
    /// Those of each page.
    pages: Vec<OnPage>,
    /// How many cards have a number so far.
    numbered: Cell<usize>,
}

#[derive(Default)]
struct OnPage {
    tints: Vec<(Bounds<Pixels>, Hsla)>,
    cards: Vec<Card>,
    notes: Vec<Note>,
}

/// What was formatted anew, by its text where the cards leave room.
struct Note {
    color: Hsla,
    /// The middle of the line its text starts on.
    middle: f32,
    says: Row,
}

impl Note {
    fn height(&self) -> f32 {
        self.says.height + NOTE_INSET * 2.
    }
}

/// The cards of a page that found no room beside it.
pub(super) struct Overflow(VecDeque<Card>);

impl Overflow {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A thread, as rows from its top to its bottom.
#[derive(Clone)]
struct Card {
    color: Hsla,
    on: Range,
    /// Where the line to it starts, on its page.
    from: (f32, f32),
    /// The number it has in place of a line, here and at its text.
    number: Option<usize>,
    rows: Vec<Row>,
}

#[derive(Clone)]
struct Row {
    height: f32,
    shows: Shows,
    /// Whether it says what the next one is, and stays with it.
    leads: bool,
}

#[derive(Clone)]
enum Shows {
    Words(Rc<TextBox>),
    /// Lines of a comment's text, and where the first of them starts in it.
    Lines(Rc<DocumentLayout>, std::ops::Range<usize>, f32),
    /// What parts two comments.
    Rule,
}

/// How a page and the column beside it fit on the sheet.
#[derive(Clone, Copy)]
struct Fit {
    scale: f32,
    page_width: f32,
    /// The sheet's size, before anything is made smaller.
    width: f32,
    height: f32,
    /// Where the page's top is on it.
    page_top: f32,
}

impl Fit {
    fn new(page: &PageGeometry) -> Self {
        let (page_width, page_height) = (pt(page.width), pt(page.height));
        let width = page_width + COLUMN;
        let scale = page_width / width;
        let height = page_height / scale;
        Fit {
            scale,
            page_width,
            width,
            height,
            page_top: (height - page_height) / 2.,
        }
    }

    fn room(&self) -> std::ops::Range<f32> {
        MARGIN..self.height - MARGIN
    }
}

impl Card {
    fn height(&self) -> f32 {
        INSET * 2. + self.rows.iter().map(|row| row.height).sum::<f32>()
    }

    /// The card cut in two, the first part at most `room` high unless one
    /// row alone is higher.
    fn split(mut self, room: f32) -> (Card, Option<Card>) {
        let mut height = INSET * 2.;
        let fitting = self.rows.iter().take_while(|row| {
            height += row.height;
            height <= room
        });
        let mut at = fitting.count();
        while at > 0 && self.rows[at - 1].leads {
            at -= 1;
        }
        if at == 0 {
            let first = self.rows.iter().position(|row| !row.leads);
            at = first.map_or(self.rows.len(), |first| first + 1);
        }
        let mut rows = self.rows.split_off(at);
        if matches!(rows.first(), Some(row) if matches!(row.shows, Shows::Rule)) {
            rows.remove(0);
        }
        let rest = (!rows.is_empty()).then(|| Card {
            rows,
            ..self.clone()
        });
        (self, rest)
    }
}

/// Takes the cards that fit in a column `room` high, of which `whole` is all
/// a column can have. One that fits in no column is cut.
fn take_column(cards: &mut VecDeque<Card>, room: f32, whole: f32) -> Vec<Card> {
    let mut left = room;
    let mut column = Vec::new();
    while let Some(card) = cards.pop_front() {
        let height = card.height();
        if height <= left {
            left -= height + GAP;
            column.push(card);
            continue;
        }
        if !column.is_empty() && (height <= whole || left < WORTH_STARTING) {
            cards.push_front(card);
        } else {
            let (first, rest) = card.split(left);
            column.push(first);
            if let Some(rest) = rest {
                cards.push_front(rest);
            }
        }
        break;
    }
    column
}

impl<'a> Cards<'a> {
    /// The comments on the body, and notes of what was formatted anew that
    /// are said by a function. None if there are none of either.
    pub fn new(
        doc: &'a Document,
        layout: &DocumentLayout,
        (look, say_change): (Option<PrintedComments>, Option<SayChange>),
        fonts: &'a FontBook,
        text_system: &'a WindowTextSystem,
    ) -> Option<Self> {
        let threads = look.map(|look| (look, doc.comment_threads()));
        let threads = threads.filter(|(_, threads)| !threads.is_empty());
        let noted = say_change.map(|say| {
            let changes = doc.tracked_changes().into_iter().filter(|change| {
                matches!(
                    change.kind,
                    TrackedKind::Formatted | TrackedKind::ParagraphFormatted
                ) && doc.story_of(change.range.start.block) == Some(StoryId::BODY)
            });
            (say, changes.collect::<Vec<_>>())
        });
        let noted = noted.filter(|(_, changes)| !changes.is_empty());
        if threads.is_none() && noted.is_none() {
            return None;
        }
        let mut cards = Cards {
            doc,
            fonts,
            text_system,
            pages: Vec::new(),
            numbered: Cell::new(0),
        };
        let page_count = layout.pages.len();
        cards.pages.resize_with(page_count, OnPage::default);
        let authors = &layout.look().authors;
        let color_of = |author: &Author| authors.color(author);
        for (say, change) in noted.iter().flat_map(|(say, changes)| {
            let say = *say;
            changes.iter().map(move |change| (say, change))
        }) {
            let Some(beside) = text_beside(layout, change.range) else {
                continue;
            };
            let said = vec![(say(doc, change), small(7.5))];
            let says = cards.words(said, CARD - INSET * 2. - DOT * 2., 0.);
            cards.pages[beside.page].notes.push(Note {
                color: color_of(&change.by.author),
                middle: pt(beside.top + beside.height / 2.),
                says,
            });
        }
        let threads = threads.into_iter();
        let threads = threads.flat_map(|(look, threads)| {
            let threads = threads.into_iter();
            threads.map(move |thread| (look, thread))
        });
        for (look, thread) in threads {
            let (Some(comment), Some(beside)) =
                (doc.comment(thread.id), text_beside(layout, thread.on))
            else {
                continue;
            };
            let color = color_of(&comment.by.author);
            if !comment.done {
                let on = layout.range_rects(thread.on.start, thread.on.end, 0..page_count);
                for (page, tinted) in on {
                    let tint = (tinted, color.opacity(TINT));
                    cards.pages[page].tints.push(tint);
                }
            }
            let mut rows = Vec::new();
            for id in std::iter::once(thread.id).chain(thread.replies.iter().copied()) {
                if !rows.is_empty() {
                    rows.push(Row {
                        height: 11.,
                        shows: Shows::Rule,
                        leads: true,
                    });
                }
                cards.comment(id, look, &color_of, &mut rows);
            }
            cards.pages[beside.page].cards.push(Card {
                color,
                on: thread.on,
                from: (
                    pt(beside.right) + OFF_TEXT,
                    pt(beside.top + beside.height / 2.),
                ),
                number: None,
                rows,
            });
        }
        Some(cards)
    }

    /// The rows of one comment: who wrote it and when, then what it says.
    fn comment(
        &self,
        id: StoryId,
        look: PrintedComments,
        color_of: &dyn Fn(&Author) -> Hsla,
        rows: &mut Vec<Row>,
    ) {
        let Some(comment) = self.doc.comment(id) else {
            return;
        };
        let name = match comment.by.author.name().trim() {
            "" => "未署名",
            name => name,
        };
        let who = BoxStyle {
            bold: true,
            color: color(color_of(&comment.by.author)),
            ..small(9.)
        };
        let mut head = vec![(name.to_owned(), who)];
        let when = comment.by.at.map(look.say_when);
        let done = comment.done.then(|| "已解决".to_owned());
        for said in [when, done].into_iter().flatten() {
            head.push((format!("  {said}"), small(7.5)));
        }
        rows.push(Row {
            leads: true,
            ..self.words(head, INSIDE - NUMBER_ROOM, 3.)
        });
        let width = px(INSIDE / pt(px(1.)));
        let Some(text) =
            DocumentLayout::of_story(self.doc, id, width, self.fonts, self.text_system)
        else {
            return;
        };
        let text = Rc::new(text);
        let page = &text.pages[0];
        // Lines beside each other, as in a table's cells, are one row.
        let mut starts: Vec<(usize, Pixels)> = Vec::new();
        let mut bottom = None;
        for (at, line) in page.lines.iter().enumerate() {
            if bottom.is_none_or(|bottom| line.at.y >= bottom) {
                starts.push((at, line.at.y));
            }
            let ends = line.at.y + line.layout().height;
            bottom = Some(bottom.map_or(ends, |bottom: Pixels| bottom.max(ends)));
        }
        let ends = starts.iter().skip(1).copied();
        let ends = ends.chain([(page.lines.len(), text.height())]);
        for ((first, top), (end, bottom)) in starts.iter().copied().zip(ends) {
            rows.push(Row {
                height: pt(bottom - top),
                shows: Shows::Lines(text.clone(), first..end, pt(top)),
                leads: false,
            });
        }
    }

    /// A row of words of our own, with `below` under them.
    fn words(&self, runs: Vec<(String, BoxStyle)>, width: f32, below: f32) -> Row {
        let runs = runs.into_iter().map(|(text, style)| BoxRun { text, style });
        let paragraph = BoxParagraph {
            runs: runs.collect(),
            end_style: small(7.5),
            ..BoxParagraph::default()
        };
        let text = layout_text_box(&[paragraph], width, true, self.fonts, self.text_system);
        Row {
            height: text.height + below,
            shows: Shows::Words(Rc::new(text)),
            leads: false,
        }
    }

    /// Puts what follows where a page is on its sheet: the band its cards go
    /// on, and the tints of its text. [`Cards::end_page`] ends it.
    pub fn begin_page(&self, surface: &mut Surface<'_>, index: usize, page: &PageGeometry) {
        let fit = Fit::new(page);
        surface.push_transform(&Transform::from_scale(fit.scale, fit.scale));
        let band = fill(rgb(BAND).into());
        rect(surface, fit.page_width, 0., COLUMN, fit.height, band);
        surface.push_transform(&Transform::from_translate(0., fit.page_top));
        for (tinted, color) in &self.pages[index].tints {
            let (at, size) = (tinted.origin, tinted.size);
            let (width, height) = (pt(size.width), pt(size.height));
            rect(surface, pt(at.x), pt(at.y), width, height, fill(*color));
        }
    }

    /// Draws a page's cards and leaves its sheet. The cards that found no
    /// room come back.
    pub fn end_page(
        &self,
        writer: &mut Writer<'_>,
        surface: &mut Surface<'_>,
        index: usize,
        page: &PageGeometry,
    ) -> Overflow {
        surface.pop();
        let fit = Fit::new(page);
        let room = fit.room();
        let whole = room.end - room.start;
        let mut waiting: VecDeque<Card> = self.pages[index].cards.iter().cloned().collect();
        let heights = waiting.iter().map(Card::height);
        let all = heights.sum::<f32>() + GAP * waiting.len().saturating_sub(1) as f32;
        let more = (all > whole).then(|| {
            let said = vec![("其余批注在下一页".to_owned(), small(8.))];
            self.words(said, CARD, 0.)
        });
        let end = room.end - more.as_ref().map_or(0., |more| more.height + GAP);
        let count = waiting.len();
        let mut cards = take_column(&mut waiting, end - room.start, whole);
        let is_cut = cards.len() + waiting.len() > count;
        let heights: Vec<f32> = cards.iter().map(Card::height).collect();
        // The name on the card is level with the line the text starts on.
        let head = |card: &Card| INSET + (card.rows[0].height - 3.) / 2.;
        let wanted: Vec<f32> = (cards.iter())
            .map(|card| fit.page_top + card.from.1 - head(card))
            .collect();
        let tops = stack(&wanted, &heights, None, room.start..end);
        let count = cards.len();
        let apart = |at: usize| {
            let is_far = (tops[at] - wanted[at]).abs() > FAR;
            is_far || (is_cut && at + 1 == count)
        };
        // Where most have a number, a line here and there would only disturb.
        let parted = usize::from(is_cut);
        let numbered = (0..count).filter(|at| apart(*at)).count() + waiting.len() - parted;
        let all = numbered * 2 > count + waiting.len() - parted;
        for (at, card) in cards.iter_mut().enumerate() {
            if all || apart(at) {
                card.number = Some(self.next_number());
            }
        }
        for (at, card) in waiting.iter_mut().enumerate() {
            card.number = match at == 0 && is_cut {
                true => cards.last().and_then(|card| card.number),
                false => Some(self.next_number()),
            };
        }
        let left = fit.page_width + (COLUMN - CARD) / 2.;
        // Of the texts on one line the numbers come first, beside each other,
        // and then the lines.
        let mut beside: Vec<(f32, f32)> = Vec::new();
        for card in cards.iter().chain(waiting.iter().skip(parted)) {
            let (x, y) = card.from;
            let at = beside.iter().position(|(known, _)| *known == y);
            let at = at.unwrap_or_else(|| {
                beside.push((y, x));
                beside.len() - 1
            });
            if let Some(number) = card.number {
                let number = self.number(number, card.color);
                let top = fit.page_top + y - NUMBER / 2.;
                self.pill(writer, surface, &number, card.color, beside[at].1, top);
                beside[at].1 += pill_width(&number) + 2.;
            }
        }
        let mut last = None;
        for (card, top) in cards.iter().zip(&tops) {
            if card.number.is_some() {
                continue;
            }
            let from = beside.iter().find(|(y, _)| *y == card.from.1);
            let x = from.map_or(card.from.0, |(_, x)| *x);
            let y = fit.page_top + card.from.1;
            // Lines from the same line of text run beside each other.
            let lower = match last {
                Some((at, lower)) if at == y => lower + 1.5,
                _ => 0.,
            };
            last = Some((y, lower));
            let turn = (fit.page_width - TURN).max(x);
            let line = [(x, y + lower), (turn, y + lower), (left, top + head(card))];
            stroke(surface, polyline(&line), 0.6, card.color.opacity(0.7));
        }
        for (card, top) in cards.iter().zip(&tops) {
            self.card(writer, surface, card, left, *top);
        }
        let taken: Vec<_> = (tops.iter().zip(&heights))
            .map(|(top, height)| *top..top + height)
            .collect();
        let notes = &self.pages[index].notes;
        let heights_of_notes: Vec<f32> = notes.iter().map(Note::height).collect();
        let wanted: Vec<f32> = (notes.iter().zip(&heights_of_notes))
            .map(|(note, height)| fit.page_top + note.middle - height / 2.)
            .collect();
        let places = fit_between(&wanted, &heights_of_notes, &taken, room.start..end);
        for (note, top) in notes.iter().zip(places) {
            if let Some(top) = top {
                self.note(writer, surface, note, left, top);
            }
        }
        if let (Some(more), Some(last)) = (more, tops.len().checked_sub(1)) {
            let y = tops[last] + heights[last] + GAP;
            self.row(writer, surface, &more, left, y);
        }
        surface.pop();
        // Away from their text the cards say what they are on.
        for (at, card) in waiting.iter_mut().enumerate() {
            let on = match at == 0 && is_cut {
                true => "（接上一页）".to_owned(),
                false => self.quoted(card.on),
            };
            if !on.is_empty() {
                let row = self.words(vec![(on, small(7.5))], INSIDE - NUMBER_ROOM, 4.);
                card.rows.insert(0, Row { leads: true, ..row });
            }
        }
        Overflow(waiting)
    }

    /// Fills one more sheet with the cards that found no room beside their
    /// page, which is numbered `number`.
    pub fn overflow(
        &self,
        writer: &mut Writer<'_>,
        surface: &mut Surface<'_>,
        overflow: &mut Overflow,
        number: u32,
        page: &PageGeometry,
    ) {
        let fit = Fit::new(page);
        surface.push_transform(&Transform::from_scale(fit.scale, fit.scale));
        let columns = ((fit.width - MARGIN * 2. + GAP) / (CARD + GAP)).floor();
        let columns = columns.max(1.);
        let taken = columns * (CARD + GAP) - GAP;
        let left = (fit.width - taken) / 2.;
        let title = BoxStyle {
            bold: true,
            color: Color::BLACK,
            ..small(11.)
        };
        let title = vec![(format!("第 {number} 页的批注（接上一页）"), title)];
        let title = self.words(title, taken, GAP);
        self.row(writer, surface, &title, left, MARGIN);
        let top = MARGIN + title.height;
        let whole = fit.height - MARGIN - top;
        for column in 0..columns as usize {
            let x = left + column as f32 * (CARD + GAP);
            let mut y = top;
            for card in take_column(&mut overflow.0, whole, whole) {
                self.card(writer, surface, &card, x, y);
                y += card.height() + GAP;
            }
        }
        surface.pop();
    }

    fn next_number(&self) -> usize {
        self.numbered.set(self.numbered.get() + 1);
        self.numbered.get()
    }

    /// The digits of a number.
    fn number(&self, number: usize, on: Hsla) -> Rc<TextBox> {
        let look = BoxStyle {
            bold: true,
            color: color(on),
            ..small(8.)
        };
        let row = self.words(vec![(number.to_string(), look)], INSIDE, 0.);
        match row.shows {
            Shows::Words(text) => text,
            _ => unreachable!("words are words"),
        }
    }

    /// Draws a number on a tint of its author's colour.
    fn pill(
        &self,
        writer: &mut Writer<'_>,
        surface: &mut Surface<'_>,
        number: &TextBox,
        color: Hsla,
        x: f32,
        y: f32,
    ) {
        let width = pill_width(number);
        if let Some(ground) = rounded(x, y, width, NUMBER, NUMBER / 2.) {
            surface.set_stroke(None);
            surface.set_fill(Some(fill(color.opacity(TINT))));
            surface.draw_path(&ground);
        }
        let (x, y) = (
            x + (width - number.width) / 2.,
            y + (NUMBER - number.height) / 2.,
        );
        draw_text_box(&mut writer.glyphs, surface, number, x, y);
    }

    /// The start of the text a comment is on.
    fn quoted(&self, on: Range) -> String {
        let paragraph = self.doc.paragraph(on.start.block);
        let text = paragraph.map(|paragraph| paragraph.text());
        let text = text.unwrap_or_default();
        let end = match on.end.block == on.start.block {
            true => on.end.offset,
            false => text.len(),
        };
        let on = text.get(on.start.offset..end).unwrap_or_default();
        let on = on.replace(IMAGE_CHAR, "[图片]");
        let on = on.trim();
        match on.char_indices().nth(QUOTED) {
            Some((end, _)) => format!("“{}…”", &on[..end]),
            None if on.is_empty() => String::new(),
            None => format!("“{on}”"),
        }
    }

    fn card(
        &self,
        writer: &mut Writer<'_>,
        surface: &mut Surface<'_>,
        card: &Card,
        x: f32,
        y: f32,
    ) {
        let height = card.height();
        let paper = rounded(x, y, CARD, height, CORNER);
        if let Some(paper) = &paper {
            surface.set_stroke(None);
            surface.set_fill(Some(fill(white())));
            surface.draw_path(paper);
        }
        stroke(surface, paper, 0.5, rgb(BORDER).into());
        let side = height - CORNER * 2.;
        rect(surface, x, y + CORNER, 2., side, fill(card.color));
        if let Some(number) = card.number {
            let number = self.number(number, card.color);
            let x = x + CARD - INSET - pill_width(&number);
            self.pill(writer, surface, &number, card.color, x, y + INSET);
        }
        let mut top = y + INSET;
        for row in &card.rows {
            self.row(writer, surface, row, x + INSET, top);
            top += row.height;
        }
    }

    fn note(
        &self,
        writer: &mut Writer<'_>,
        surface: &mut Surface<'_>,
        note: &Note,
        x: f32,
        y: f32,
    ) {
        let words = match &note.says.shows {
            Shows::Words(text) => text.width,
            _ => INSIDE,
        };
        let (width, height) = (words + INSET * 2. + DOT * 2., note.height());
        let paper = rounded(x, y, width, height, CORNER);
        if let Some(paper) = &paper {
            surface.set_stroke(None);
            surface.set_fill(Some(fill(white())));
            surface.draw_path(paper);
        }
        stroke(surface, paper, 0.5, rgb(BORDER).into());
        let middle = y + (height - DOT) / 2.;
        if let Some(dot) = rounded(x + INSET, middle, DOT, DOT, DOT / 2.) {
            surface.set_stroke(None);
            surface.set_fill(Some(fill(note.color)));
            surface.draw_path(&dot);
        }
        let left = x + INSET + DOT * 2.;
        self.row(writer, surface, &note.says, left, y + NOTE_INSET);
    }

    fn row(&self, writer: &mut Writer<'_>, surface: &mut Surface<'_>, row: &Row, x: f32, y: f32) {
        match &row.shows {
            Shows::Words(text) => draw_text_box(&mut writer.glyphs, surface, text, x, y),
            Shows::Rule => {
                let middle = y + (row.height - 4.) / 2.;
                rect(surface, x, middle, INSIDE, 0.5, fill(rgb(BORDER).into()));
            }
            Shows::Lines(text, lines, top) => {
                let page = &text.pages[0];
                let lines = &page.lines[lines.clone()];
                let cells: Vec<_> = (lines.iter().filter_map(|line| line.cell))
                    .filter_map(|cell| page.cells.get(cell))
                    .filter(|cell| pt(cell.bounds.top()) >= top - 0.1)
                    .cloned()
                    .collect();
                surface.push_transform(&Transform::from_translate(x, y - top));
                writer.lines(surface, &cells, lines);
                surface.pop();
            }
        }
    }
}

/// How wide the tint is that a number is on.
fn pill_width(number: &TextBox) -> f32 {
    (number.width + 6.).max(NUMBER)
}

/// How our own words on the cards look.
fn small(size: f32) -> BoxStyle {
    BoxStyle {
        size,
        color: MUTED,
        ..BoxStyle::default()
    }
}

fn color(color: Hsla) -> Color {
    let rgba = color.to_rgb();
    let byte = |value: f32| (value * 255.).round() as u8;
    Color::rgb(byte(rgba.r), byte(rgba.g), byte(rgba.b))
}

fn stroke(surface: &mut Surface<'_>, path: Option<Path>, width: f32, color: Hsla) {
    let Some(path) = path else {
        return;
    };
    let paint = fill(color);
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: paint.paint,
        opacity: paint.opacity,
        width,
        ..Stroke::default()
    }));
    surface.draw_path(&path);
    surface.set_stroke(None);
}

fn polyline(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (at, (x, y)) in points.iter().enumerate() {
        match at {
            0 => path.move_to(*x, *y),
            _ => path.line_to(*x, *y),
        }
    }
    path.finish()
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let (right, bottom, r) = (x + width, y + height, radius);
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(right - r, y);
    path.quad_to(right, y, right, y + r);
    path.line_to(right, bottom - r);
    path.quad_to(right, bottom, right - r, bottom);
    path.line_to(x + r, bottom);
    path.quad_to(x, bottom, x, bottom - r);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.close();
    path.finish()
}
