//! Keeping colours that follow the theme looking as the theme has them.
//!
//! A [`Color`] of the theme carries what it looks like, which drawing and
//! the exports go by. Whatever puts such a colour into the presentation, or
//! changes the theme, makes it look right here, so that it always does.

use crate::step::{Step, TextPlace};
use crate::{Advance, Presentation, Shape, ShapeId, ShapeKind, TextBody};
use kernova_drawing::style::{Fill, Outline};
use kernova_theme::Color;

impl Shape {
    /// Goes through every colour of the shape, its text and its cells.
    fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        for fill in self.fills_mut() {
            fill.each_color(f);
        }
        if let ShapeKind::Geometry(geometry) = &mut self.kind {
            geometry.effects.each_color(f);
        }
        for text in self.text_bodies_mut() {
            text.each_color(f);
        }
    }

    /// Whether its surfaces are all as shapes first were: filled with a
    /// colour or nothing, lined with a colour, and without effects.
    fn is_plain(&self) -> bool {
        let plain = |fill: &Fill| fill.is_none() || fill.color().is_some();
        match &self.kind {
            ShapeKind::Geometry(geometry) => {
                plain(&geometry.fill)
                    && geometry.outline.iter().all(Outline::is_plain)
                    && geometry.effects.is_none()
            }
            ShapeKind::Table(table) => {
                let mut cells = table.rows.iter().flat_map(|row| &row.cells);
                cells.all(|cell| cell.fill.iter().all(|fill| fill.color().is_some()))
            }
            ShapeKind::Picture(_) => true,
        }
    }
}

impl TextBody {
    fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        let runs = self.paragraphs.iter_mut().flat_map(|p| &mut p.runs);
        runs.filter_map(|run| run.format.color.as_mut()).for_each(f);
    }
}

impl Presentation {
    /// Goes through every colour of the slides and their backgrounds, and
    /// of the theme's background.
    fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        for slide in self.slides_mut() {
            if let Some(background) = &mut slide.background {
                background.each_color(f);
            }
            slide
                .shapes
                .iter_mut()
                .for_each(|shape| shape.each_color(f));
        }
        if let Some(background) = &mut self.theme_mut().background {
            background.each_color(f);
        }
    }

    /// Makes every colour that follows the theme look as in this one.
    pub(crate) fn resolve_colors(&mut self) {
        let palette = self.theme().palette();
        self.each_color(&mut |color| *color = color.resolved(&palette));
    }

    /// Makes the colours right that a step put in or changed.
    pub(crate) fn resolve_colors_of(&mut self, step: &Step) {
        let palette = self.theme().palette();
        let mut resolve = |color: &mut Color| *color = color.resolved(&palette);
        match step {
            Step::Slides(list) => {
                let added = |slide: &&mut crate::Slide| list.added.iter().any(|s| s.id == slide.id);
                for slide in self.slides_mut().iter_mut().filter(added) {
                    if let Some(background) = &mut slide.background {
                        background.each_color(&mut resolve);
                    }
                    for shape in &mut slide.shapes {
                        shape.each_color(&mut resolve);
                    }
                }
            }
            Step::Shapes { slide, list } => {
                let ids: Vec<ShapeId> = list.added.iter().map(|shape| shape.id).collect();
                let shapes = self
                    .slide_mut(*slide)
                    .into_iter()
                    .flat_map(|s| &mut s.shapes);
                for shape in shapes.filter(|shape| ids.contains(&shape.id)) {
                    shape.each_color(&mut resolve);
                }
            }
            Step::SetShape { slide, shape, .. }
            | Step::Text {
                slide,
                place: TextPlace::Shape(shape) | TextPlace::Cell(shape, ..),
                ..
            } => {
                let shapes = self
                    .slide_mut(*slide)
                    .into_iter()
                    .flat_map(|s| &mut s.shapes);
                for shape in shapes.filter(|one| one.id == *shape) {
                    shape.each_color(&mut resolve);
                }
            }
            Step::SetSlide { slide, .. } => {
                let slide = self.slide_mut(*slide);
                if let Some(background) = slide.and_then(|slide| slide.background.as_mut()) {
                    background.each_color(&mut resolve);
                }
            }
            Step::SetTheme(_) => self.resolve_colors(),
            Step::Text { .. }
            | Step::SetSlideSize(_)
            | Step::SetMeta(_)
            | Step::SetImage { .. } => {}
        }
    }

    /// The oldest version of Kernova's file format that can hold the
    /// presentation whole: 1, or 2 for a theme, fills, lines and backgrounds
    /// of more than one colour, effects, colours that follow the theme, and
    /// how slides come on in the show.
    pub fn format_version(&self) -> u32 {
        let backgrounds = self
            .slides()
            .iter()
            .filter_map(|slide| slide.background.as_ref());
        let mut backgrounds = backgrounds.chain(&self.theme().background);
        let mut is_new = !self.theme().is_default()
            || backgrounds.any(|background| background.color().is_none())
            || self
                .slides()
                .iter()
                .any(|slide| slide.transition.is_some() || slide.advance != Advance::default())
            || !self.shapes().all(|(_, shape)| shape.is_plain());
        let mut copy = self.clone();
        copy.each_color(&mut |color| is_new |= !color.is_plain());
        if is_new { 2 } else { 1 }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn shape_with(fill: Color, text: Color) -> Shape {
        let mut body = TextBody::from_text("主题色");
        for run in body.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            run.format.color = Some(text);
        }
        let geometry = Geometry {
            fill: fill.into(),
            outline: Some(Outline::new(fill, 12_700)),
            text: body,
            ..Geometry::default()
        };
        let frame = Frame::new(0, 0, 1_000_000, 1_000_000);
        Shape::new(ShapeId(1), "", frame, ShapeKind::Geometry(geometry))
    }

    /// What the first shape's fill, line and text look like.
    fn look(pres: &Presentation) -> [String; 3] {
        let ShapeKind::Geometry(geometry) = &pres.slides()[0].shapes[0].kind else {
            panic!("a shape")
        };
        let text = geometry.text.paragraphs[0].runs[0].format.color.unwrap();
        let line = geometry.outline.as_ref().and_then(Outline::color).unwrap();
        [geometry.fill.color().unwrap(), line, text].map(Color::to_hex)
    }

    #[test]
    fn colours_follow_the_theme_through_edits_undo_and_files() {
        let fill = Color::theme(ThemeSlot::Accent1);
        let text = Color::theme(ThemeSlot::Background1);
        let mut builder = Presentation::builder();
        let mut slide = Slide::new(SlideId(1), Layout::Blank);
        slide.shapes.push(shape_with(fill, text));
        slide.background = Some(Color::theme(ThemeSlot::Background1).into());
        builder.push(slide);
        let mut pres = builder.build();
        assert_eq!(look(&pres), ["4472C4", "4472C4", "FFFFFF"]);
        assert_eq!(pres.format_version(), 2);

        // A dark theme changes text and background over.
        let mut dark = Theme {
            dark: true,
            ..Theme::default()
        };
        dark.colors.accents[0] = Color::rgb(0x1F, 0x8A, 0x70);
        let (_, tx) = pres.edit(Origin::User, |tx| tx.set_theme(dark)).unwrap();
        assert_eq!(look(&pres), ["1F8A70", "1F8A70", "000000"]);
        let background = pres.slides()[0].background.clone().unwrap();
        assert_eq!(background.color().unwrap().to_hex(), "000000");

        let json = serde_json::to_string(&pres).unwrap();
        let back: Presentation = serde_json::from_str(&json).unwrap();
        assert_eq!((look(&back), &back), (look(&pres), &pres));

        // A colour put in later looks right too, whatever it looked like.
        let shape = pres.slides()[0].shapes[0].id;
        let ink = Color::theme(ThemeSlot::Text1);
        pres.edit(Origin::User, |tx| tx.set_fill(shape, ink))
            .unwrap();
        assert_eq!(
            (ink.to_hex(), look(&pres)[0].clone()),
            ("000000".into(), "FFFFFF".into())
        );
        pres.edit(Origin::User, |tx| tx.set_fill(shape, fill))
            .unwrap();
        pres.apply(&tx.inverted()).unwrap();
        assert_eq!(look(&pres), ["4472C4", "4472C4", "FFFFFF"]);
    }

    #[test]
    fn what_was_there_before_keeps_the_old_format() {
        let mut builder = Presentation::builder();
        let mut slide = Slide::new(SlideId(1), Layout::Blank);
        slide.shapes.push(shape_with(Color::BLACK, Color::WHITE));
        slide.background = Some(Color::BLACK.into());
        builder.push(slide);
        assert_eq!(builder.build().format_version(), 1);
    }
}
