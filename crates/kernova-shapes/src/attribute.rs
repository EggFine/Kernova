//! The settings of a shape and its text, as edits record them: one by one.
//! See [`Attribute`].

use crate::text::{Bullet, RunFormat, Spacing, TextBody, TextParagraph, VerticalAnchor};
use crate::{Crop, Frame, Geometry, Picture, image_of};
use kernova_document::{Alignment, Color, ImageId, VerticalAlign};
use kernova_drawing::style::{Effects, Fill, Outline, PictureColors, Recolor};
use kernova_drawing::{Form, PictureLook};
use kernova_history::{Attribute, Change, attributes};
use std::mem::discriminant;

attributes! {
    /// A setting of text.
    RunAttribute of RunFormat, all RunFormat {
        bold, italic, underline, strike, vertical_align, size, color, font, font_east_asian, link,
    } =>
    Bold(Option<bool>) = bold;
    Italic(Option<bool>) = italic;
    Underline(Option<bool>) = underline;
    Strike(Option<bool>) = strike;
    VerticalAlign(Option<VerticalAlign>) = vertical_align;
    Size(Option<f32>) = size;
    Color(Option<Color>) = color;
    Font(Option<String>) = font;
    FontEastAsian(Option<String>) = font_east_asian;
    Link(Option<String>) = link;
}

attributes! {
    /// A setting of a paragraph.
    ParagraphAttribute of TextParagraph, all TextParagraph {
        runs: _, alignment, level, bullet, line_spacing, space_before, space_after,
    } =>
    Alignment(Option<Alignment>) = alignment;
    Level(u8) = level;
    Bullet(Option<Bullet>) = bullet;
    LineSpacing(Option<Spacing>) = line_spacing;
    SpaceBefore(Option<Spacing>) = space_before;
    SpaceAfter(Option<Spacing>) = space_after;
}

attributes! {
    /// A setting of a text box as a whole.
    BodyAttribute of TextBody, all TextBody { paragraphs: _, anchor, wrap } =>
    Anchor(Option<VerticalAnchor>) = anchor;
    Wrap(bool) = wrap;
}

attributes! {
    /// A setting of a picture.
    PictureAttribute of Picture, all Picture {
        image,
        crop,
        look: PictureLook {
            form,
            fill,
            outline,
            effects,
            colors: PictureColors { brightness, contrast, recolor },
            alpha,
        },
    } =>
    Image(ImageId) = image;
    Crop(Crop) = crop;
    Form(Form) = look.form;
    Fill(Fill) = look.fill;
    Outline(Option<Outline>) = look.outline;
    Effects(Effects) = look.effects;
    Brightness(f32) = look.colors.brightness;
    Contrast(f32) = look.colors.contrast;
    Recolor(Option<Recolor>) = look.colors.recolor;
    Alpha(f32) = look.alpha;
}

impl PictureAttribute {
    /// The picture it is set to, or fills something with.
    pub fn image(&self) -> Option<ImageId> {
        match self {
            PictureAttribute::Image(image) => Some(*image),
            PictureAttribute::Fill(fill) => image_of(fill),
            PictureAttribute::Outline(Some(outline)) => image_of(&outline.ink),
            _ => None,
        }
    }
}

/// A setting of where a shape is.
#[derive(Clone, Debug, PartialEq)]
pub enum FrameAttribute {
    /// Where its top left corner is.
    Position(i64, i64),
    /// How wide and how high it is.
    Size(i64, i64),
    Rotation(f64),
    FlipH(bool),
    FlipV(bool),
}

/// What a [`Geometry`] is drawn as.
fn form_of(geometry: &Geometry) -> Form {
    Form {
        preset: geometry.preset.clone(),
        adjustments: geometry.adjustments.clone(),
        custom: geometry.custom.clone(),
    }
}

/// A setting of a [`Geometry`]. Its text is recorded by itself, see
/// [`TextDelta`](crate::TextDelta).
#[derive(Clone, Debug, PartialEq)]
pub enum GeometryAttribute {
    Form(Form),
    Fill(Fill),
    Outline(Option<Outline>),
    Effects(Effects),
    TextBox(bool),
    Body(BodyAttribute),
}

/// Adds a change if the two values differ.
fn note<T: PartialEq, A>(old: T, new: T, setting: impl Fn(T) -> A, changes: &mut Vec<Change<A>>) {
    if old != new {
        changes.push(Change::new(setting(old), setting(new)));
    }
}

impl FrameAttribute {
    /// Whether it turns or mirrors the shape.
    pub fn turns(&self) -> bool {
        match self {
            FrameAttribute::Rotation(rotation) => *rotation != 0.0,
            FrameAttribute::FlipH(flip) | FrameAttribute::FlipV(flip) => *flip,
            _ => false,
        }
    }
}

impl Attribute for FrameAttribute {
    type Owner = Frame;

    fn compare(old: &Frame, new: &Frame, changes: &mut Vec<Change<Self>>) {
        use FrameAttribute as A;
        let Frame {
            x,
            y,
            width,
            height,
            rotation,
            flip_h,
            flip_v,
        } = *old;
        note((x, y), (new.x, new.y), |(x, y)| A::Position(x, y), changes);
        let sizes = ((width, height), (new.width, new.height));
        note(
            sizes.0,
            sizes.1,
            |(width, height)| A::Size(width, height),
            changes,
        );
        note(rotation, new.rotation, A::Rotation, changes);
        note(flip_h, new.flip_h, A::FlipH, changes);
        note(flip_v, new.flip_v, A::FlipV, changes);
    }

    fn of(&self, frame: &Frame) -> Self {
        use FrameAttribute as A;
        match self {
            A::Position(..) => A::Position(frame.x, frame.y),
            A::Size(..) => A::Size(frame.width, frame.height),
            A::Rotation(_) => A::Rotation(frame.rotation),
            A::FlipH(_) => A::FlipH(frame.flip_h),
            A::FlipV(_) => A::FlipV(frame.flip_v),
        }
    }

    fn put(&self, frame: &mut Frame) {
        use FrameAttribute as A;
        match *self {
            A::Position(x, y) => (frame.x, frame.y) = (x, y),
            A::Size(width, height) => (frame.width, frame.height) = (width, height),
            A::Rotation(rotation) => frame.rotation = rotation,
            A::FlipH(flip) => frame.flip_h = flip,
            A::FlipV(flip) => frame.flip_v = flip,
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        discriminant(self) == discriminant(other)
    }
}

impl GeometryAttribute {
    /// The picture it fills the shape or its line with.
    pub fn image(&self) -> Option<ImageId> {
        match self {
            GeometryAttribute::Fill(fill) => image_of(fill),
            GeometryAttribute::Outline(Some(outline)) => image_of(&outline.ink),
            _ => None,
        }
    }
}

impl Attribute for GeometryAttribute {
    type Owner = Geometry;

    fn compare(old: &Geometry, new: &Geometry, changes: &mut Vec<Change<Self>>) {
        use GeometryAttribute as A;
        let Geometry {
            preset: _,
            adjustments: _,
            custom: _,
            fill,
            outline,
            effects,
            text,
            text_box,
        } = old;
        note(form_of(old), form_of(new), A::Form, changes);
        note(fill, &new.fill, |fill| A::Fill(fill.clone()), changes);
        let line = |outline: &Option<Outline>| A::Outline(outline.clone());
        note(outline, &new.outline, line, changes);
        let effect = |effects: &Effects| A::Effects(effects.clone());
        note(effects, &new.effects, effect, changes);
        note(*text_box, new.text_box, A::TextBox, changes);
        let body = BodyAttribute::changes(text, &new.text).into_iter();
        changes.extend(body.map(|change| Change::new(A::Body(change.old), A::Body(change.new))));
    }

    fn of(&self, geometry: &Geometry) -> Self {
        use GeometryAttribute as A;
        match self {
            A::Form(_) => A::Form(form_of(geometry)),
            A::Fill(_) => A::Fill(geometry.fill.clone()),
            A::Outline(_) => A::Outline(geometry.outline.clone()),
            A::Effects(_) => A::Effects(geometry.effects.clone()),
            A::TextBox(_) => A::TextBox(geometry.text_box),
            A::Body(body) => A::Body(body.of(&geometry.text)),
        }
    }

    fn put(&self, geometry: &mut Geometry) {
        use GeometryAttribute as A;
        match self {
            A::Form(form) => {
                geometry.preset.clone_from(&form.preset);
                geometry.adjustments.clone_from(&form.adjustments);
                geometry.custom.clone_from(&form.custom);
            }
            A::Fill(fill) => geometry.fill.clone_from(fill),
            A::Outline(outline) => geometry.outline.clone_from(outline),
            A::Effects(effects) => geometry.effects.clone_from(effects),
            A::TextBox(text_box) => geometry.text_box = *text_box,
            A::Body(body) => body.put(&mut geometry.text),
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        match (self, other) {
            (GeometryAttribute::Body(a), GeometryAttribute::Body(b)) => a.is_same_setting(b),
            _ => discriminant(self) == discriminant(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextRun;

    #[test]
    fn a_shape_is_recorded_setting_by_setting() {
        let old = Geometry::default();
        let mut new = old.clone();
        new.fill = Color::rgb(1, 2, 3).into();
        new.text.anchor = Some(VerticalAnchor::Bottom);
        let changes = GeometryAttribute::changes(&old, &new);
        assert_eq!(changes.len(), 2);

        // The line someone else drew stays when the two are taken back.
        new.outline = Some(Outline::new(Color::BLACK, 12_700));
        for change in &changes {
            change.old.put(&mut new);
        }
        assert_eq!(new.outline, Some(Outline::new(Color::BLACK, 12_700)));
        assert_eq!((&new.fill, new.text.anchor), (&old.fill, old.text.anchor));
    }

    #[test]
    fn text_is_no_setting() {
        let old = Geometry::default();
        let mut new = old.clone();
        new.text.paragraphs[0].runs.push(TextRun::new("a"));
        assert_eq!(GeometryAttribute::changes(&old, &new), []);
    }

    #[test]
    fn moving_is_not_sizing() {
        let old = Frame::new(0, 0, 10, 10);
        let new = Frame::new(5, 0, 10, 10);
        let changes = FrameAttribute::changes(&old, &new);
        let position = FrameAttribute::Position;
        assert_eq!(changes, [Change::new(position(0, 0), position(5, 0))]);
    }
}
