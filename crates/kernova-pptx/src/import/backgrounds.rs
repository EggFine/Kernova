//! Backgrounds of slides, layouts and masters: `p:bg`.

use super::Tools;
use super::looks::Looks;
use super::theme::ColorContext;
use crate::package::Relationships;
use crate::xml::Element;
use kernova_slides::Fill;

/// Whether two backgrounds look the same. A colour of the theme is another
/// one than the fixed colour it is.
pub(crate) fn looks_alike(a: &Fill, b: &Fill) -> bool {
    match (a, b) {
        (Fill::Solid(a), Fill::Solid(b)) => a.fixed() == b.fixed(),
        (a, b) => a == b,
    }
}

/// The background a slide, layout or master sets itself; `None` leaves it
/// to what it takes after. `rels` are its part's relationships.
pub(crate) fn own(
    root: &Element,
    colors: &ColorContext<'_>,
    rels: &Relationships,
    tools: &mut Tools<'_>,
) -> Option<Fill> {
    let bg = root.child("p:cSld")?.child("p:bg")?;
    let mut looks = Looks {
        parts: &mut *tools.parts,
        images: &mut *tools.images,
        warnings: &mut *tools.warnings,
        colors: *colors,
        rels,
    };
    let fill = match bg.child("p:bgPr") {
        Some(props) => looks.background(props),
        // One of the theme's fills, in a colour given here.
        None => looks.style_fill(bg.child("p:bgRef")),
    };
    fill.filter(|fill| !fill.is_none())
}
