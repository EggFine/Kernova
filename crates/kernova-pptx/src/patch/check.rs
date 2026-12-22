//! A look at a file before it takes the place of the one it was made from:
//! does it hold together, and does it say what the presentation says?

use super::frames::distance;
use crate::PptxError;
use crate::import::import;
use kernova_ooxml::edit::new_faults;
use kernova_slides::{
    Background, Color, Presentation, Shape, ShapeKind, SourceFile, TextBody,
};

/// How far a shape may be from its place, in EMU: a hundredth of a point,
/// lost where the frames of groups are rounded.
const NEAR: i64 = 127;

/// Reads the file that was made for `now` from `source`.
pub(super) fn check(source: &[u8], bytes: &[u8], now: &Presentation) -> Result<(), PptxError> {
    let fault = |message: String| Err(PptxError::Check(message));
    if let Some(found) = new_faults(source, bytes)?.first() {
        return fault(found.clone());
    }
    let read = match import(&SourceFile::new(bytes.to_vec())) {
        Ok(read) => read.presentation,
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
        if squeezed(&back.notes) != squeezed(&slide.notes) {
            return fault(place("notes"));
        }
        if !is_like(
            &read.background_of(back),
            &now.background_of(slide),
        ) {
            return fault(place("bg"));
        }
        if back.shapes.len() != slide.shapes.len() {
            return fault(place(&format!(
                "{} != {}",
                back.shapes.len(),
                slide.shapes.len()
            )));
        }
        for (back, shape) in back.shapes.iter().zip(&slide.shapes) {
            if let Some(what) = difference(&read, back, now, shape) {
                return fault(place(&format!("{} {what}", shape.name)));
            }
        }
    }
    Ok(())
}

fn is_like(a: &Background, b: &Background) -> bool {
    match (a, b) {
        (Background::Picture(a), Background::Picture(b)) => a.tile == b.tile,
        (Background::Solid(a), Background::Solid(b)) => a == b,
        (Background::Gradient(a), Background::Gradient(b)) => a.stops.len() == b.stops.len(),
        _ => false,
    }
}

/// Text without what XML has no place for.
fn squeezed(text: &str) -> String {
    text.chars()
        .filter(|ch| *ch == '\n' || !ch.is_control())
        .collect()
}

/// What of a shape is not as it should be.
fn difference(
    read: &Presentation,
    back: &Shape,
    now: &Presentation,
    shape: &Shape,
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
            if back.fill != now.fill {
                return Some("fill");
            }
            if back.outline != now.outline {
                return Some("ln");
            }
            text(&back.text, &now.text)
        }
        (ShapeKind::Picture(back), ShapeKind::Picture(shape)) => {
            let bytes = |presentation: &Presentation, id| {
                presentation.image(id).map(|image| image.bytes.clone())
            };
            if bytes(read, back.image) != bytes(now, shape.image) {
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
                    if back.fill != now.fill {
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

/// What of some text is not as it should be: where the presentation leaves
/// something to the master, the file may say it.
fn text(back: &TextBody, now: &TextBody) -> Option<&'static str> {
    if back.paragraphs.len() != now.paragraphs.len() {
        return Some("p");
    }
    if back.anchor != now.anchor || back.wrap != now.wrap {
        return Some("bodyPr");
    }
    for (back, now) in back.paragraphs.iter().zip(&now.paragraphs) {
        if squeezed(&back.text()) != squeezed(&now.text()) {
            return Some("t");
        }
        let says = now.alignment.is_some() && back.alignment != now.alignment;
        if says || back.level != now.level {
            return Some("pPr");
        }
        let colors = |runs: &[kernova_slides::TextRun]| -> Vec<(Option<Color>, Option<bool>, bool)> {
            runs.iter()
                .flat_map(|run| {
                    let look = (
                        run.format.color,
                        run.format.bold,
                        run.format.link.is_some(),
                    );
                    run.text.chars().filter(|ch| !ch.is_control()).map(move |_| look)
                })
                .collect()
        };
        let looks = colors(&back.runs).into_iter().zip(colors(&now.runs));
        for ((color, bold, link), (now_color, now_bold, now_link)) in looks {
            let differs = (now_color.is_some() && now_color != color)
                || (now_bold.is_some() && now_bold != bold)
                || link != now_link;
            if differs {
                return Some("rPr");
            }
        }
    }
    None
}
