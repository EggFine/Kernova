//! Slides and the layouts they start from.

use crate::shape::{Placeholder, PlaceholderKind, Shape, ShapeKind};
use crate::{
    Advance, CommentPlace, EditError, FileOrigin, ShapeId, SlideId, SlideSize, Transition,
};
use kernova_drawing::style::Fill;
use kernova_review::{Comment, CommentId};
use kernova_shapes::text::TextBody;
use kernova_shapes::{Frame, Geometry, check_fill};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The layout a slide was made from, which says what placeholders it
/// started with. A PPTX file gets one slide layout for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    /// A centred title and a subtitle.
    Title,
    /// A title and one content placeholder.
    #[default]
    TitleAndContent,
    /// A section's title and a line of text under it.
    SectionHeader,
    /// A title and two content placeholders side by side.
    TwoContent,
    /// A title alone.
    TitleOnly,
    /// No placeholders.
    Blank,
}

impl Layout {
    /// Every layout, in the order PPTX files list them.
    pub const ALL: [Layout; 6] = [
        Layout::Title,
        Layout::TitleAndContent,
        Layout::SectionHeader,
        Layout::TwoContent,
        Layout::TitleOnly,
        Layout::Blank,
    ];

    /// The layout's name, as PowerPoint calls it.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Title => "Title Slide",
            Layout::TitleAndContent => "Title and Content",
            Layout::SectionHeader => "Section Header",
            Layout::TwoContent => "Two Content",
            Layout::TitleOnly => "Title Only",
            Layout::Blank => "Blank",
        }
    }

    /// The placeholders a new slide of this layout gets, with their frames
    /// on a slide of the given size: PowerPoint's default layouts, scaled
    /// from its 16:9 slide.
    pub fn placeholders(self, size: SlideSize) -> Vec<PlaceholderTemplate> {
        use PlaceholderKind::*;
        let title = (838_200, 365_125, 10_515_600, 1_325_563);
        let content = (838_200, 1_825_625, 10_515_600, 4_351_338);
        let list: &[(PlaceholderKind, u32, &str, Rect)] = match self {
            Layout::Title => &[
                (
                    CenterTitle,
                    0,
                    "Title",
                    (1_524_000, 1_122_363, 9_144_000, 2_387_600),
                ),
                (
                    Subtitle,
                    1,
                    "Subtitle",
                    (1_524_000, 3_602_038, 9_144_000, 1_655_762),
                ),
            ],
            Layout::TitleAndContent => &[
                (Title, 0, "Title", title),
                (Object, 1, "Content Placeholder", content),
            ],
            Layout::SectionHeader => &[
                (
                    Title,
                    0,
                    "Title",
                    (831_850, 1_709_738, 10_515_600, 2_852_737),
                ),
                (
                    Body,
                    1,
                    "Text Placeholder",
                    (831_850, 4_589_463, 10_515_600, 1_500_187),
                ),
            ],
            Layout::TwoContent => &[
                (Title, 0, "Title", title),
                (
                    Object,
                    1,
                    "Content Placeholder",
                    (838_200, 1_825_625, 5_181_600, 4_351_338),
                ),
                (
                    Object,
                    2,
                    "Content Placeholder",
                    (6_172_200, 1_825_625, 5_181_600, 4_351_338),
                ),
            ],
            Layout::TitleOnly => &[(Title, 0, "Title", title)],
            Layout::Blank => &[],
        };
        list.iter()
            .map(|&(kind, index, name, frame)| PlaceholderTemplate {
                placeholder: Placeholder { kind, index },
                name,
                frame: size.scale_from_default(frame),
            })
            .collect()
    }
}

/// A frame as `(x, y, width, height)`.
type Rect = (i64, i64, i64, i64);

/// A placeholder a layout gives new slides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceholderTemplate {
    pub placeholder: Placeholder,
    /// The start of the shape's name; a new shape adds a number.
    pub name: &'static str,
    pub frame: Frame,
}

/// A slide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    pub id: SlideId,
    #[serde(default)]
    pub layout: Layout,
    /// The shapes, from the back to the front.
    #[serde(default)]
    pub shapes: Vec<Shape>,
    /// The speaker notes, as plain text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The slide's own background; `None` shows the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Fill>,
    /// Left out of the slide show.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// How the slide comes on in the show; `None` at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// When the show goes on from the slide.
    #[serde(default, skip_serializing_if = "Advance::is_default")]
    pub advance: Advance,
    /// Reveal the slide's content, in stacking order, on successive clicks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrance: Option<crate::Entrance>,
    #[serde(default, skip_serializing_if = "crate::Timeline::is_default")]
    pub timeline: crate::Timeline,
    /// Use this slide's background and placeholder frames for this layout.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layout_master: bool,
    /// What people say about the slide and reply to that.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub comments: BTreeMap<CommentId, Comment<CommentPlace>>,
    /// The slide of a PowerPoint file it was read from.
    #[serde(skip)]
    pub origin: FileOrigin,
}

/// The properties of a slide apart from its shapes, as they are changed
/// together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideProps {
    pub layout: Layout,
    pub notes: String,
    pub background: Option<Fill>,
    pub hidden: bool,
    pub transition: Option<Transition>,
    pub advance: Advance,
    pub entrance: Option<crate::Entrance>,
    pub timeline: crate::Timeline,
    pub layout_master: bool,
}

impl Slide {
    /// An empty slide of the given layout, without its placeholders.
    pub fn new(id: SlideId, layout: Layout) -> Self {
        Slide {
            id,
            layout,
            shapes: Vec::new(),
            notes: String::new(),
            background: None,
            hidden: false,
            transition: None,
            advance: Advance::default(),
            entrance: None,
            timeline: Default::default(),
            layout_master: false,
            comments: BTreeMap::new(),
            origin: FileOrigin::default(),
        }
    }

    pub fn props(&self) -> SlideProps {
        SlideProps {
            layout: self.layout,
            notes: self.notes.clone(),
            background: self.background.clone(),
            hidden: self.hidden,
            transition: self.transition,
            advance: self.advance,
            entrance: self.entrance,
            timeline: self.timeline,
            layout_master: self.layout_master,
        }
    }

    pub(crate) fn set_props(&mut self, props: SlideProps) {
        self.layout = props.layout;
        self.notes = props.notes;
        self.background = props.background;
        self.hidden = props.hidden;
        self.transition = props.transition;
        self.advance = props.advance;
        self.entrance = props.entrance;
        self.timeline = props.timeline;
        self.layout_master = props.layout_master;
    }

    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find(|shape| shape.id == id)
    }

    /// The shape's place in the z-order, 0 being the back.
    pub fn shape_index(&self, id: ShapeId) -> Option<usize> {
        self.shapes.iter().position(|shape| shape.id == id)
    }

    /// The title placeholder, if the slide has one.
    pub fn title_shape(&self) -> Option<&Shape> {
        self.shapes.iter().find(|shape| shape.is_title())
    }

    /// The title's text, or `None` when the slide has no title placeholder
    /// or it is empty.
    pub fn title(&self) -> Option<String> {
        let text = self.title_shape()?.plain_text();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// All the slide's text: the title first, then the other shapes from
    /// back to front, one shape's text after another separated by blank
    /// lines. Empty shapes are left out. The notes are not included.
    pub fn plain_text(&self) -> String {
        let title = self.title_shape();
        let shapes = title.into_iter().chain(
            self.shapes
                .iter()
                .filter(|s| Some(s.id) != title.map(|t| t.id)),
        );
        let texts: Vec<String> = shapes
            .map(Shape::plain_text)
            .filter(|text| !text.trim().is_empty())
            .collect();
        texts.join("\n\n")
    }

    /// A slide of `layout` with its placeholders, empty, taking ids from
    /// `next_shape_id`.
    pub(crate) fn from_layout(
        id: SlideId,
        layout: Layout,
        size: SlideSize,
        mut next_shape_id: impl FnMut() -> ShapeId,
    ) -> Slide {
        let mut slide = Slide::new(id, layout);
        for (number, template) in (2..).zip(layout.placeholders(size)) {
            let mut shape = Shape::new(
                next_shape_id(),
                format!("{} {number}", template.name),
                template.frame,
                ShapeKind::Geometry(Geometry {
                    text: TextBody::default(),
                    ..Geometry::default()
                }),
            );
            shape.placeholder = Some(template.placeholder);
            slide.shapes.push(shape);
        }
        slide
    }

    /// Puts the slide in canonical form: see [`Shape::normalize`].
    /// The notes lose control characters other than tabs and line breaks.
    pub fn normalize(&mut self) {
        self.notes = crate::text::clean_plain_text(&self.notes, true);
        if let Some(transition) = &mut self.transition {
            transition.repair();
        }
        self.advance.repair();
        if let Some(background) = &mut self.background {
            background.repair();
        }
        for shape in &mut self.shapes {
            shape.normalize();
        }
        self.normalize_comments();
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        self.background.iter().try_for_each(check_fill)?;
        if let Some(transition) = &self.transition {
            transition.check()?;
        }
        self.advance.check()?;
        for comment in self.comments.values() {
            if let CommentPlace::Shape(id) = comment.on
                && !self.shapes.iter().any(|shape| shape.id == id)
            {
                return Err(EditError::ShapeNotFound(id));
            }
        }
        self.shapes.iter().try_for_each(Shape::check)
    }
}
