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

/// Reads the file that was made for `now` from `source`.
pub(super) fn check(source: &[u8], bytes: &[u8], now: &Presentation) -> Result<(), PptxError> {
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
    if read.slide_size() != now.slide_size() {
        return fault("sldSz".into());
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
            return fault(place("transition"));
        }
        if squeezed(&back.notes) != squeezed(&slide.notes) {
            return fault(place("notes"));
        }
        let names = &mut Names::default();
        let background = written(Some(&read.background_of(back)), &read, names);
        if background != written(Some(&now.background_of(slide)), now, names) {
            return fault(place("bg"));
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
            if let Some(what) = difference(&read, back, now, shape, card) {
                return fault(place(&format!("{} {what}", shape.name)));
            }
        }
    }
    Ok(())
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

/// What of a shape is not as it should be. `card` if the file has something
/// there that Kernova has no shape for.
fn difference(
    read: &Presentation,
    back: &Shape,
    this: &Presentation,
    shape: &Shape,
    card: bool,
) -> Option<&'static str> {
    if distance(&back.frame, &shape.frame).is_none_or(|distance| distance > NEAR) {
        return Some("xfrm");
    }
    if back.placeholder.is_some() != shape.placeholder.is_some() {
        return Some("ph");
    }
    match (&back.kind, &shape.kind) {
        (ShapeKind::Geometry(back), ShapeKind::Geometry(now)) => {
            if back.preset != now.preset || back.adjustments != now.adjustments {
                return Some("prstGeom");
            }
            if back.custom != now.custom {
                return Some("custGeom");
            }
            let names = &mut Names::default();
            let fill = |fill, data, names: &mut Names| written(Some(fill), data, names);
            if fill(&back.fill, read, names) != fill(&now.fill, this, names) {
                return Some("fill");
            }
            let line = |of: &Geometry, data, names: &mut Names| {
                written_line(of.outline.as_ref(), data, names)
            };
            if line(back, read, names) != line(now, this, names) {
                return Some("ln");
            }
            if written_effects(&back.effects) != written_effects(&now.effects) {
                return Some("effectLst");
            }
            text(&back.text, &now.text)
        }
        (ShapeKind::Picture(_), ShapeKind::Picture(_)) if card => None,
        (ShapeKind::Picture(back), ShapeKind::Picture(shape)) => {
            let bytes = |presentation: &Presentation, id| {
                presentation.image(id).map(|image| image.bytes.clone())
            };
            if bytes(read, back.image) != bytes(this, shape.image) {
                return Some("blip");
            }
            let near = |a: f64, b: f64| (a - b).abs() < 0.0001;
            let (a, b) = (&back.crop, &shape.crop);
            let same = near(a.left, b.left)
                && near(a.top, b.top)
                && near(a.right, b.right)
                && near(a.bottom, b.bottom);
            (!same).then_some("srcRect")
        }
        (ShapeKind::Table(back), ShapeKind::Table(now)) => {
            if back.columns != now.columns || back.rows.len() != now.rows.len() {
                return Some("tblGrid");
            }
            for (back, now) in back.rows.iter().zip(&now.rows) {
                if back.height != now.height || back.cells.len() != now.cells.len() {
                    return Some("tr");
                }
                for (back, now) in back.cells.iter().zip(&now.cells) {
                    if back.row_span != now.row_span || back.column_span != now.column_span {
                        return Some("gridSpan");
                    }
                    let names = &mut Names::default();
                    if written(back.fill.as_ref(), read, names)
                        != written(now.fill.as_ref(), this, names)
                    {
                        return Some("tcPr");
                    }
                    let found = text(&back.text, &now.text);
                    if found.is_some() {
                        return found;
                    }
                }
            }
            None
        }
        _ => Some("kind"),
    }
}

/// What of some text is not as it should be. How it looks is not compared:
/// what the presentation leaves to the master is the file's to say.
fn text(back: &TextBody, now: &TextBody) -> Option<&'static str> {
    let same = back.paragraphs.len() == now.paragraphs.len()
        && back
            .paragraphs
            .iter()
            .zip(&now.paragraphs)
            .all(|(back, now)| squeezed(&back.text()) == squeezed(&now.text()));
    (!same).then_some("t")
}
