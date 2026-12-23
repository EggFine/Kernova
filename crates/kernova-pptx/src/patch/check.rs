//! A look at a file before it takes the place of the one it was made from:
//! does it hold together, and does it say what the presentation says?

use super::frames::distance;
use crate::PptxError;
use crate::import::import;
use crate::transition::milliseconds;
use crate::xml::Writer;
use kernova_ooxml::edit::new_faults;
use kernova_ooxml::shapes::{self, Spelled};
use kernova_slides::{
    Effects, Fill, Geometry, ImageId, Outline, PictureId, Presentation, Shape, ShapeKind, Slide,
    SourceFile, TextBody,
};
use std::sync::Arc;

/// How far a shape may be from its place, in EMU: a point, lost in groups
/// that count in larger units.
const NEAR: i64 = 12_700;

/// Reads the file that was made for `now` from `source`, and tells the first
/// thing that looks otherwise than it is to, if something does. It is an
/// error if the file does not hold together or something is not in it. That
/// something only looks otherwise is no reason to keep a person from saving
/// their work.
pub(super) fn check(
    source: &[u8],
    bytes: &[u8],
    now: &Presentation,
) -> Result<Option<String>, PptxError> {
    let fault = |message: String| Err(PptxError::Check(message));
    if let Some(found) = new_faults(source, bytes)?.first() {
        return fault(found.clone());
    }
    let (read, sources) = match import(&SourceFile::new(bytes.to_vec())) {
        Ok(read) => (read.presentation, read.slides),
        Err(error) => return fault(error.to_string()),
    };
    if read.slides().len() != now.slides().len() {
        return fault(format!("{} != {}", read.slides().len(), now.slides().len()));
    }
    let mut look = None;
    if read.slide_size() != now.slide_size() {
        look = Some("sldSz".into());
    }
    for (at, (back, slide)) in read.slides().iter().zip(now.slides()).enumerate() {
        let place = |what: &str| format!("{}: {what}", at + 1);
        if back.hidden != slide.hidden {
            return fault(place("show"));
        }
        let time = |slide: &Slide| {
            let transition = slide
                .transition
                .map(|t| (t.effect, milliseconds(t.seconds)));
            let after = slide.advance.after.map(milliseconds);
            (transition, slide.advance.on_click, after)
        };
        if time(back) != time(slide) {
            look.get_or_insert_with(|| place("transition"));
        }
        if squeezed(&back.notes) != squeezed(&slide.notes) {
            return fault(place("notes"));
        }
        let names = &mut Names::default();
        let background = written(Some(&read.background_of(back)), &read, names);
        if background != written(Some(&now.background_of(slide)), now, names) {
            look.get_or_insert_with(|| place("bg"));
        }
        if back.shapes.len() != slide.shapes.len() {
            return fault(place(&format!(
                "{} != {}",
                back.shapes.len(),
                slide.shapes.len()
            )));
        }
        let cards = sources[at].shapes.iter().map(|source| source.card);
        for ((back, shape), card) in back.shapes.iter().zip(&slide.shapes).zip(cards) {
            let found = difference(&read, back, now, shape, card);
            if let Some(what) = found.lost {
                return fault(place(&format!("{} {what}", shape.name)));
            }
            if let Some(what) = found.look {
                look.get_or_insert_with(|| place(&format!("{} {what}", shape.name)));
            }
        }
    }
    Ok(look)
}

/// How a fill is written, with the colours that it looks like. A picture is
/// named by its data in the presentation it is in.
fn written(fill: Option<&Fill>, data: &Presentation, names: &mut Names) -> String {
    let mut w = Writer::fragment();
    if let Some(fill) = fill {
        shapes::fill(&mut w, fill, &Spelled::fixed, &mut |id| names.of(data, id));
    }
    w.finish()
}

fn written_line(line: Option<&Outline>, data: &Presentation, names: &mut Names) -> String {
    let mut w = Writer::fragment();
    if let Some(line) = line {
        shapes::outline(&mut w, line, &Spelled::fixed, &mut |id| names.of(data, id));
    }
    w.finish()
}

fn written_effects(effects: &Effects) -> String {
    let mut w = Writer::fragment();
    shapes::effects(&mut w, effects, &Spelled::fixed);
    w.finish()
}

/// Names for the pictures that fill things: the same for the same data.
#[derive(Default)]
struct Names(Vec<Arc<[u8]>>);

impl Names {
    fn of(&mut self, data: &Presentation, id: PictureId) -> Option<String> {
        let bytes = &data.image(ImageId(id.0))?.bytes;
        let known = self.0.iter().position(|known| known == bytes);
        let place = known.unwrap_or_else(|| {
            self.0.push(bytes.clone());
            self.0.len() - 1
        });
        Some(format!("rId{place}"))
    }
}

/// Text without what XML has no place for.
fn squeezed(text: &str) -> String {
    text.chars()
        .filter(|ch| *ch == '\n' || !ch.is_control())
        .collect()
}

/// What two that should be the same differ in: the first thing that one of
/// them does not have, and the first that only looks otherwise.
#[derive(Default)]
struct Difference {
    lost: Option<&'static str>,
    look: Option<&'static str>,
}

impl Difference {
    fn lost(what: &'static str) -> Self {
        Difference {
            lost: Some(what),
            look: None,
        }
    }

    /// Takes note of something that is `there` or not.
    fn has(&mut self, what: &'static str, there: bool) {
        if !there {
            self.lost.get_or_insert(what);
        }
    }

    /// Takes note of something that looks the `same` or not.
    fn looks(&mut self, what: &'static str, same: bool) {
        if !same {
            self.look.get_or_insert(what);
        }
    }
}

/// What of a shape is not as it should be. `card` if the file has something
/// there that Kernova has no shape for.
fn difference(
    read: &Presentation,
    back: &Shape,
    this: &Presentation,
    shape: &Shape,
    card: bool,
) -> Difference {
    let mut found = Difference::default();
    let is_near = distance(&back.frame, &shape.frame).is_some_and(|distance| distance <= NEAR);
    found.looks("xfrm", is_near);
    found.has(
        "ph",
        back.placeholder.is_some() == shape.placeholder.is_some(),
    );
    match (&back.kind, &shape.kind) {
        (ShapeKind::Geometry(back), ShapeKind::Geometry(now)) => {
            let same = back.preset == now.preset && back.adjustments == now.adjustments;
            found.looks("prstGeom", same);
            found.looks("custGeom", back.custom == now.custom);
            let names = &mut Names::default();
            let fill = |fill, data, names: &mut Names| written(Some(fill), data, names);
            let same = fill(&back.fill, read, names) == fill(&now.fill, this, names);
            found.looks("fill", same);
            let line = |of: &Geometry, data, names: &mut Names| {
                written_line(of.outline.as_ref(), data, names)
            };
            found.looks("ln", line(back, read, names) == line(now, this, names));
            let same = written_effects(&back.effects) == written_effects(&now.effects);
            found.looks("effectLst", same);
            found.has("t", is_same_text(&back.text, &now.text));
        }
        (ShapeKind::Picture(_), ShapeKind::Picture(_)) if card => {}
        (ShapeKind::Picture(back), ShapeKind::Picture(shape)) => {
            let bytes = |presentation: &Presentation, id| {
                presentation.image(id).map(|image| image.bytes.clone())
            };
            found.has("blip", bytes(read, back.image) == bytes(this, shape.image));
            let near = |a: f64, b: f64| (a - b).abs() < 0.0001;
            let (a, b) = (&back.crop, &shape.crop);
            let same = near(a.left, b.left)
                && near(a.top, b.top)
                && near(a.right, b.right)
                && near(a.bottom, b.bottom);
            found.looks("srcRect", same);
        }
        (ShapeKind::Table(back), ShapeKind::Table(now)) => {
            if back.columns.len() != now.columns.len() || back.rows.len() != now.rows.len() {
                return Difference::lost("tblGrid");
            }
            found.looks("tblGrid", back.columns == now.columns);
            for (back, now) in back.rows.iter().zip(&now.rows) {
                if back.cells.len() != now.cells.len() {
                    return Difference::lost("tr");
                }
                found.looks("tr", back.height == now.height);
                for (back, now) in back.cells.iter().zip(&now.cells) {
                    let same = back.row_span == now.row_span && back.column_span == now.column_span;
                    found.has("gridSpan", same);
                    let names = &mut Names::default();
                    let was = written(back.fill.as_ref(), read, names);
                    found.looks("tcPr", was == written(now.fill.as_ref(), this, names));
                    found.has("t", is_same_text(&back.text, &now.text));
                }
            }
        }
        _ => return Difference::lost("kind"),
    }
    found
}

/// Whether some text says the same. How it looks is not compared: what the
/// presentation leaves to the master is the file's to say.
fn is_same_text(back: &TextBody, now: &TextBody) -> bool {
    back.paragraphs.len() == now.paragraphs.len()
        && back
            .paragraphs
            .iter()
            .zip(&now.paragraphs)
            .all(|(back, now)| squeezed(&back.text()) == squeezed(&now.text()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileKind, export_as};
    use kernova_slides::{Frame, Layout, Origin};

    /// What a check says of a file with `was` in it that is to have `now`.
    fn checked(was: &Presentation, now: &Presentation) -> Result<Option<String>, PptxError> {
        let bytes = export_as(was, FileKind::Presentation).unwrap().bytes;
        check(&bytes, &bytes, now)
    }

    #[test]
    fn only_what_is_gone_keeps_a_file_from_being_saved() {
        let frame = Frame::new(0, 0, 4_000_000, 1_000_000);
        let mut deck = Presentation::new();
        deck.edit(Origin::User, |tx| {
            tx.add_slide(0, Layout::Blank)?;
            let slide = tx.presentation().slides()[0].id;
            tx.add_text_box(slide, frame, "一二三")
        })
        .unwrap();
        let shape = deck.slides()[0].shapes[0].id;
        assert_eq!(checked(&deck, &deck).unwrap(), None);

        let mut moved = deck.clone();
        let there = Frame::new(1_000_000, 0, 4_000_000, 1_000_000);
        moved
            .edit(Origin::User, |tx| tx.set_frame(shape, there))
            .unwrap();
        let found = checked(&deck, &moved).unwrap().unwrap();
        assert!(found.starts_with("1: ") && found.ends_with(" xfrm"));

        // Text that is gone is told, also of a shape that is elsewhere.
        let mut less = moved.clone();
        less.edit(Origin::User, |tx| tx.set_text(shape, "一二"))
            .unwrap();
        for (was, now) in [(&deck, &less), (&less, &deck), (&less, &moved)] {
            let Err(PptxError::Check(found)) = checked(was, now) else {
                panic!("text went missing without a word");
            };
            assert!(found.ends_with(" t"));
        }
        let mut none = deck.clone();
        none.edit(Origin::User, |tx| tx.remove_shape(shape))
            .unwrap();
        assert!(checked(&none, &deck).is_err() && checked(&deck, &none).is_err());
    }
}
