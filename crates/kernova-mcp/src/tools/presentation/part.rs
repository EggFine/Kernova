//! A part of a presentation: the slides or the shapes the user brought
//! along to a question to the assistant, and what it has added to them
//! since.

use super::super::scope::{Alone, Scope, Untold, others_kept};
use kernova_slides::{Presentation, Shape, ShapeId, Slide, SlideId};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// How much of a presentation the assistant may work on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresentationPart {
    Whole,
    Slides(BTreeSet<SlideId>),
    /// Shapes of one slide.
    Shapes(SlideId, BTreeSet<ShapeId>),
}

/// Said to the model when an edit would have reached past the part.
const OUTSIDE: &str = "Not done: that would change something the user did not bring along. If the task needs more, ask the user to choose 这一页 or 整份演示文稿 below the message box.";

/// Said to the model when nothing of the part is left.
const GONE: &str = "What the user brought along is not in the presentation any more. Tell them.";

impl Scope<Presentation> for PresentationPart {
    fn alone(&self, presentation: &Presentation) -> Alone<Presentation> {
        let part = match self {
            PresentationPart::Whole => return Alone::Whole,
            PresentationPart::Slides(slides) => {
                Some(presentation.only_slides(|id| slides.contains(&id)))
            }
            PresentationPart::Shapes(slide, shapes) => {
                presentation.only_shapes(*slide, |id| shapes.contains(&id))
            }
        };
        match part {
            Some(part) if !part.slides().is_empty() => Alone::Part(Box::new(part)),
            _ => Alone::Gone(GONE),
        }
    }

    fn check(
        &self,
        before: &Presentation,
        after: &Presentation,
        alone: Option<&Presentation>,
    ) -> Result<(), &'static str> {
        let whole_kept = before.meta() == after.meta()
            && before.slide_size() == after.slide_size()
            && before.theme() == after.theme();
        let kept = match self {
            PresentationPart::Whole => true,
            PresentationPart::Slides(slides) => {
                whole_kept
                    && others_kept(
                        before.slides(),
                        after.slides(),
                        |slide: &Slide| slide.id,
                        |id| slides.contains(id),
                    )
                    && alone.is_some_and(|alone| {
                        let own = |slide: &&Slide| {
                            slides.contains(&slide.id) || before.slide(slide.id).is_none()
                        };
                        after.slides().iter().filter(own).eq(alone.slides())
                    })
            }
            PresentationPart::Shapes(on, shapes) => {
                let others = others_kept(
                    before.slides(),
                    after.slides(),
                    |slide: &Slide| slide.id,
                    |id| id == on,
                );
                let slides = |presentation: &Presentation| presentation.slides().len();
                let own = before.slide(*on).zip(after.slide(*on));
                whole_kept
                    && others
                    && slides(before) == slides(after)
                    && before.slide_index(*on) == after.slide_index(*on)
                    && own.is_some_and(|(was, now)| {
                        shapes_kept(was, now, shapes)
                            && alone
                                .and_then(|alone| alone.slide(*on))
                                .is_some_and(|alone| {
                                    let own = |shape: &&Shape| {
                                        shapes.contains(&shape.id)
                                            || was.shape_index(shape.id).is_none()
                                    };
                                    now.shapes.iter().filter(own).eq(&alone.shapes)
                                })
                    })
            }
        };
        if kept { Ok(()) } else { Err(OUTSIDE) }
    }

    fn untold(&self, before: &Presentation, _: &Presentation) -> Untold {
        let slides = before.slides().iter();
        let outside: HashSet<String> = match self {
            PresentationPart::Whole => return Untold::NOTHING,
            PresentationPart::Slides(own) => slides
                .filter(|slide| !own.contains(&slide.id))
                .map(|slide| slide.id.to_string())
                .collect(),
            PresentationPart::Shapes(on, own) => slides
                .flat_map(|slide| {
                    let shapes = slide.shapes.iter().map(|shape| shape.id);
                    let shapes = shapes.filter(|id| !own.contains(id));
                    let other = (slide.id != *on).then(|| slide.id.to_string());
                    shapes.map(|id| id.to_string()).chain(other)
                })
                .collect(),
        };
        Untold::entries(move |entry| {
            let id = entry.get("id").and_then(Value::as_str);
            id.is_some_and(|id| outside.contains(id))
        })
    }

    fn grow(&mut self, before: &Presentation, after: &Presentation) {
        match self {
            PresentationPart::Whole => {}
            PresentationPart::Slides(slides) => {
                let new = after.slides().iter().map(|slide| slide.id);
                slides.extend(new.filter(|id| before.slide(*id).is_none()));
            }
            PresentationPart::Shapes(on, shapes) => {
                let new = after.slide(*on).into_iter().flat_map(|slide| &slide.shapes);
                shapes.extend(
                    new.map(|shape| shape.id)
                        .filter(|id| before.shape(*id).is_none()),
                );
            }
        }
    }
}

/// Whether a slide is as it was but for some of its shapes.
fn shapes_kept(was: &Slide, now: &Slide, shapes: &BTreeSet<ShapeId>) -> bool {
    let rest = |slide: &Slide| Slide {
        shapes: Vec::new(),
        ..slide.clone()
    };
    rest(was) == rest(now)
        && others_kept(
            &was.shapes,
            &now.shapes,
            |shape: &Shape| shape.id,
            |id| shapes.contains(id),
        )
}
