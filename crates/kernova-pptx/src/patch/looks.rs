//! Changing how a shape, a cell or a background looks: only what is another
//! way than it was read is written, into what the file has.

use super::{Out, Pictures};
use crate::PptxError;
use crate::export::slide::SlideRels;
use crate::import::theme::ColorContext;
use crate::xml::Writer;
use kernova_ooxml::shapes::{self, PictureRels, Spelling};
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Color, Effects, Fill, Outline, PictureId, Shape, ShapeKind, TextBody, Theme};
use std::borrow::Cow;

/// One side of how something looks.
#[derive(Clone, Copy)]
pub(super) enum Look<'l> {
    /// `None` leaves it to something else.
    Fill(Option<&'l Fill>),
    /// `None` is no line.
    Line(Option<&'l Outline>),
    Effects(&'l Effects),
}

impl Look<'_> {
    /// Writes all of it, also what goes without saying: the shape's style
    /// can say otherwise.
    fn write(self, w: &mut Writer, spell: Spelling, pictures: PictureRels) {
        match self {
            Look::Fill(None) => {}
            Look::Fill(Some(fill)) => shapes::fill(w, fill, spell, pictures),
            Look::Line(Some(line)) => shapes::whole_outline(w, line, spell, pictures),
            Look::Line(None) => {
                w.open("a:ln", &[]);
                w.empty("a:noFill", &[]);
                w.close("a:ln");
            }
            Look::Effects(effects) => shapes::whole_effects(w, effects, spell),
        }
    }
}

impl Out<'_, '_> {
    /// Changes the look in `holder`, such as `p:spPr`, from what it was read
    /// as to what it is now. `order` is that of the holder's children.
    pub fn change_look(
        &mut self,
        holder: &mut Elem,
        was: Look<'_>,
        now: Look<'_>,
        order: &[&str],
        colors: &ColorContext<'_>,
    ) -> Result<(), PptxError> {
        // The same picture has the same number in both; those that are used
        // get their own relationships after. One that was there and is not
        // any more has a name of its own.
        let mut rels = SlideRels::from(1_000_000_000);
        let mut written = |look: Look<'_>, gone: Option<&str>| {
            let mut w = Writer::fragment();
            w.open(holder.name(), &[]);
            let spell = |color| colors.spell(color);
            let mut known = rels.pictures(self.now);
            let mut picture = |id| known(id).or(gone.map(str::to_owned));
            look.write(&mut w, &spell, &mut picture);
            w.close(holder.name());
            match holder.fragment(&w.finish(), "").into_iter().next() {
                Some(Item::Elem(elem)) => elem,
                _ => Elem::new(holder.scope(), holder.name()),
            }
        };
        let (was, now) = (written(was, Some("gone")), written(now, None));
        shapes::merge(holder, &was, &now, order);
        self.settle(holder, &rels)
    }
}

/// `was` with the numbers that its pictures have now, where `now` shows the
/// same ones, and numbers of no picture for others.
pub(super) fn aligned<'w>(
    was: &'w ShapeKind,
    now: &ShapeKind,
    pictures: &Pictures<'_>,
) -> Cow<'w, ShapeKind> {
    match (was, now) {
        (ShapeKind::Geometry(was_geometry), ShapeKind::Geometry(now)) => {
            let line = was_geometry.outline.as_ref().map(|line| &line.ink);
            let fills = [Some(&was_geometry.fill), line];
            if fills.iter().flatten().all(|fill| fill.picture().is_none()) {
                return Cow::Borrowed(was);
            }
            let mut geometry = was_geometry.clone();
            align(&mut geometry.fill, &now.fill, pictures);
            if let (Some(was), Some(now)) = (&mut geometry.outline, &now.outline) {
                align(&mut was.ink, &now.ink, pictures);
            }
            Cow::Owned(ShapeKind::Geometry(geometry))
        }
        (ShapeKind::Table(was_table), ShapeKind::Table(now)) => {
            let cells = was_table.rows.iter().flat_map(|row| &row.cells);
            let mut fills = cells.filter_map(|cell| cell.fill.as_ref());
            if fills.all(|fill| fill.picture().is_none()) {
                return Cow::Borrowed(was);
            }
            // Cells can have moved: any that shows the same picture will do.
            let shown: Vec<PictureId> = now
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .filter_map(|cell| cell.fill.as_ref()?.picture())
                .collect();
            let mut table = was_table.clone();
            for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                if let Some(Fill::Picture(was)) = &mut cell.fill {
                    let same = shown
                        .iter()
                        .find(|now| pictures.is_same(image(was.picture), image(**now)));
                    was.picture = same.copied().unwrap_or(NONE);
                }
            }
            Cow::Owned(ShapeKind::Table(table))
        }
        _ => Cow::Borrowed(was),
    }
}

/// The number of no picture.
const NONE: PictureId = PictureId(u64::MAX);

fn image(picture: PictureId) -> kernova_slides::ImageId {
    kernova_slides::ImageId(picture.0)
}

/// Gives the picture of a fill the number it has now, if it is the same.
pub(super) fn align(was: &mut Fill, now: &Fill, pictures: &Pictures<'_>) {
    if let Fill::Picture(was) = was {
        let same = now
            .picture()
            .filter(|now| pictures.is_same(image(was.picture), image(*now)));
        was.picture = same.unwrap_or(NONE);
    }
}

/// Gives the text of a shape that has no colour of its own the one Kernova
/// shows it in on the shape's fill, which Office would not.
pub(super) fn color_text(shape: &mut Shape, theme: &Theme) {
    let give = |text: &mut TextBody, color: Color| {
        for run in text.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            if run.format.color.is_none() && run.format.link.is_none() {
                run.format.color = Some(color);
            }
        }
    };
    let color = shape.text_color(theme);
    match &mut shape.kind {
        ShapeKind::Geometry(geometry) => {
            if let Some(color) = color {
                give(&mut geometry.text, color);
            }
        }
        ShapeKind::Table(table) => {
            for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                let fill = cell.fill.as_ref();
                if let Some(color) = fill.and_then(|fill| theme.text_color_on(fill)) {
                    give(&mut cell.text, color);
                }
            }
        }
        ShapeKind::Picture(_) => {}
    }
}
