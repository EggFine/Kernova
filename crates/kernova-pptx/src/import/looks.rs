//! How shapes, cells and backgrounds look: fills, lines and effects, their
//! own or by a number of the theme's.

use super::images::Images;
use super::theme::ColorContext;
use super::{Warning, Warnings};
use crate::package::{Parts, Relationships};
use crate::units::parse_number;
use crate::xml::Element;
use kernova_ooxml::shapes::{Line, Reader, is_fill};
use kernova_slides::{Color, Effects, Fill, Outline, PictureId, Placeholder};

/// What looks are read with.
pub(crate) struct Looks<'r> {
    pub parts: &'r mut dyn Parts,
    pub images: &'r mut Images,
    pub warnings: &'r mut Warnings,
    /// The colours where they are, and the relationships their pictures are
    /// found with.
    pub colors: ColorContext<'r>,
    pub rels: &'r Relationships,
}

/// Something of the theme's by its number, in a colour.
struct Styled<'e> {
    index: usize,
    color: Option<Color>,
    reference: &'e Element,
}

impl Looks<'_> {
    /// Reads with what is around the shape. What shows only nearly as it is
    /// gives the `warning`.
    fn read<T>(&mut self, warning: Warning, read: impl FnOnce(&mut Reader<'_>) -> T) -> T {
        let (colors, rels) = (self.colors, self.rels);
        self.read_with(&colors, rels, warning, read)
    }

    /// Reads something of the theme's, whose colour is the reference's.
    fn read_style<T>(
        &mut self,
        style: &Styled<'_>,
        warning: Warning,
        read: impl FnOnce(&mut Reader<'_>) -> T,
    ) -> T {
        let theme = self.colors.theme;
        let colors = ColorContext {
            placeholder: style.color,
            ..self.colors
        };
        self.read_with(&colors, &theme.rels, warning, read)
    }

    fn read_with<T>(
        &mut self,
        colors: &ColorContext<'_>,
        rels: &Relationships,
        warning: Warning,
        read: impl FnOnce(&mut Reader<'_>) -> T,
    ) -> T {
        let mut picture = |id: &str| {
            let rel = rels.by_id(id).filter(|rel| !rel.external)?;
            let image = self.images.get(self.parts, &rel.target, self.warnings)?;
            Some(PictureId(image.0))
        };
        let mut reader = Reader {
            color: &|elem| colors.resolve_in(elem),
            picture: &mut picture,
            nearly: false,
        };
        let read = read(&mut reader);
        if reader.nearly {
            self.warnings.add(warning);
        }
        read
    }

    fn styled<'e>(&self, reference: Option<&'e Element>) -> Option<Styled<'e>> {
        let reference = reference?;
        let index = reference.attr("idx").and_then(parse_number).unwrap_or(0.0);
        Some(Styled {
            index: index.clamp(0.0, 9999.0) as usize,
            color: self.colors.resolve_in(reference),
            reference,
        })
        .filter(|style| style.index > 0)
    }

    /// The fill that `props` gives, `None` when it leaves it to something
    /// else. `group` is that of the group around, for a fill that is its.
    pub fn fill(&mut self, props: &Element, group: Option<&Fill>) -> Option<Fill> {
        let fill = props
            .elements()
            .find(|elem| is_fill(&elem.name) || elem.is("a:grpFill"))?;
        if fill.is("a:grpFill") {
            let group = group.cloned().unwrap_or_default();
            if !matches!(group, Fill::None | Fill::Solid(_)) {
                // It goes over all of the group.
                self.warnings.add(Warning::Fills);
            }
            return Some(group);
        }
        Some(self.read(Warning::Fills, |reader| reader.fill(fill)))
    }

    /// One of the theme's fills, by an `a:fillRef` or an `a:bgRef`.
    pub fn style_fill(&mut self, reference: Option<&Element>) -> Option<Fill> {
        let style = self.styled(reference)?;
        let theme = self.colors.theme;
        let Some(element) = theme.fill(style.index) else {
            return style.color.map(Fill::Solid);
        };
        let warning = if style.reference.is("p:bgRef") {
            Warning::Backgrounds
        } else {
            Warning::Fills
        };
        let fill = self.read_style(&style, warning, |reader| reader.fill(element));
        Some(fill)
    }

    /// The fill of a `p:bgPr`.
    pub fn background(&mut self, props: &Element) -> Option<Fill> {
        self.read(Warning::Backgrounds, |reader| reader.fill_of(props))
    }

    /// A shape's outline from its `a:ln`, and from its style's line for what
    /// that does not say.
    pub fn outline(
        &mut self,
        line: Option<&Element>,
        reference: Option<&Element>,
    ) -> Option<Outline> {
        let theme = self.colors.theme;
        let mut base = Line::default();
        if let Some(style) = self.styled(reference) {
            if let Some(line) = theme.line(style.index) {
                base = self.read_style(&style, Warning::Fills, |reader| reader.line(line));
            }
            base.ink = base.ink.or(style.color.map(Fill::Solid));
        }
        let own = match line {
            Some(line) => self.read(Warning::Fills, |reader| reader.line(line)),
            None => Line::default(),
        };
        own.over(base).outline()
    }

    /// The effects of a shape, its own or its style's.
    pub fn effects(&mut self, props: Option<&Element>, reference: Option<&Element>) -> Effects {
        let has_depth = |props: &Element| {
            let depth = [props.child("a:scene3d"), props.child("a:sp3d")];
            depth
                .into_iter()
                .flatten()
                .any(|depth| depth.is("a:sp3d") && depth.elements().next().is_some())
        };
        if props.is_some_and(|props| {
            has_depth(props)
                || props.child("a:scene3d").is_some()
                || props.child("a:sp3d").is_some()
        }) {
            self.warnings.add(Warning::Effects);
        }
        if let Some(props) = props {
            if let Some(list) = props.child("a:effectLst") {
                return self.read(Warning::Effects, |reader| reader.effects(list));
            }
            if props.child("a:effectDag").is_some() {
                self.warnings.add(Warning::Effects);
                return Effects::default();
            }
        }
        let theme = self.colors.theme;
        let Some(style) = self.styled(reference) else {
            return Effects::default();
        };
        let Some(element) = theme.effect(style.index) else {
            return Effects::default();
        };
        if has_depth(element) {
            self.warnings.add(Warning::Effects);
        }
        match element.child("a:effectLst") {
            Some(list) => self.read_style(&style, Warning::Effects, |reader| reader.effects(list)),
            None => Effects::default(),
        }
    }
}

/// The colour that the text of a shape has where it says none: that of the
/// shape's style, or on a fill the slide's usual one. Kernova writes on a
/// filled shape in what can be read there; Office keeps to that colour, so
/// it is said. A placeholder's text is as its layout has it.
pub(crate) fn font_color(
    style: Option<&Element>,
    fill: &Fill,
    placeholder: Option<Placeholder>,
    colors: &ColorContext<'_>,
) -> Option<Color> {
    if placeholder.is_some() {
        return None;
    }
    style
        .and_then(|style| style.child("a:fontRef"))
        .and_then(|font| colors.resolve_in(font))
        .or_else(|| colors.scheme("tx1").filter(|_| settles_text(fill)))
}

/// The same for a table's cell with a fill of its own: the table's style
/// says what colour its text is.
pub(crate) fn cell_font_color(
    fill: Option<&Fill>,
    is_header: bool,
    colors: &ColorContext<'_>,
) -> Option<Color> {
    colors
        .scheme(if is_header { "bg1" } else { "tx1" })
        .filter(|_| fill.is_some_and(settles_text))
}

/// Whether Kernova picks a colour for text by this fill.
fn settles_text(fill: &Fill) -> bool {
    !matches!(fill, Fill::None | Fill::Picture(_))
}
