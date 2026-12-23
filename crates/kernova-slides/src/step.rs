//! The smallest changes to a presentation.
//!
//! Each says what was there and what is there now, so that it turns into
//! the change that takes it back, and is refused by a presentation it does
//! not fit. Slides and shapes are named by their ids, settings are changed
//! one by one, and text letter by letter, so that changes to different
//! things do not touch each other.

use crate::attribute::{MetaAttribute, ShapeAttribute, SlideAttribute, ThemeAttribute};
use crate::lines::Place;
use crate::{
    CommentChange, CommentPlace, EditError, ImageData, ImageId, LineChange, Presentation, Shape,
    ShapeId, ShapeKind, Slide, SlideId, SlideSize, TextBody, TextParagraph, TextRun,
};
use kernova_history::{Attribute, Change, make};
use kernova_shapes::TextDelta;
use std::collections::HashSet;

/// What there is of something, and in which order.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed<I, T> {
    pub old: Vec<I>,
    pub new: Vec<I>,
    /// Those only `old` has, as they are when they go.
    pub removed: Vec<T>,
    /// Those only `new` has.
    pub added: Vec<T>,
}

/// Something with an id.
pub(crate) trait Known {
    type Id: Copy + Eq + std::hash::Hash;

    fn id(&self) -> Self::Id;
}

impl Known for Slide {
    type Id = SlideId;

    fn id(&self) -> SlideId {
        self.id
    }
}

impl Known for Shape {
    type Id = ShapeId;

    fn id(&self) -> ShapeId {
        self.id
    }
}

/// Where a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextPlace {
    /// A slide's notes, whose lines are line breaks in one paragraph.
    Notes,
    Shape(ShapeId),
    /// A cell of a table, by its row and column.
    Cell(ShapeId, usize, usize),
}

/// A change to a presentation that can be undone.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Puts slides in, takes them out and moves them.
    Slides(Box<Listed<SlideId, Slide>>),
    /// Puts shapes on a slide, takes them off it and moves them in front of
    /// or behind each other.
    Shapes {
        slide: SlideId,
        list: Box<Listed<ShapeId, Shape>>,
    },
    SetSlide {
        slide: SlideId,
        change: Box<Change<SlideAttribute>>,
    },
    SetShape {
        slide: SlideId,
        shape: ShapeId,
        change: Box<Change<ShapeAttribute>>,
    },
    Text {
        slide: SlideId,
        place: TextPlace,
        delta: TextDelta,
    },
    /// Puts a row or a column in a table, or takes one out.
    Line {
        slide: SlideId,
        shape: ShapeId,
        change: Box<LineChange>,
    },
    /// Puts a comment on a slide, changes it or takes it off.
    Comment {
        slide: SlideId,
        change: CommentChange<CommentPlace>,
    },
    SetSlideSize(Change<SlideSize>),
    SetMeta(Box<Change<MetaAttribute>>),
    SetTheme(Box<Change<ThemeAttribute>>),
    /// Adds (`old` is `None`) or removes (`new` is `None`) a picture's
    /// data.
    SetImage {
        id: ImageId,
        old: Option<Box<ImageData>>,
        new: Option<Box<ImageData>>,
    },
}

impl<I: Copy + PartialEq, T: Clone> Listed<I, T> {
    pub fn inverted(&self) -> Self {
        Listed {
            old: self.new.clone(),
            new: self.old.clone(),
            removed: self.added.clone(),
            added: self.removed.clone(),
        }
    }
}

// Only the crate makes lists of its own.
#[allow(private_bounds)]
impl<T: Known + Clone + PartialEq> Listed<T::Id, T> {
    /// The change that puts something in at a place.
    pub(crate) fn insertion(list: &[T], at: usize, one: T) -> Self {
        let mut change = Listed::arrangement(list, |ids| ids.insert(at, one.id()));
        change.added.push(one);
        change
    }

    /// The change that takes out what is at a place.
    pub(crate) fn removal(list: &[T], at: usize) -> Self {
        let mut change = Listed::arrangement(list, |ids| ids.retain(|id| *id != list[at].id()));
        change.removed.push(list[at].clone());
        change
    }

    /// The change that moves what is at one place so that it ends up at
    /// another.
    pub(crate) fn movement(list: &[T], from: usize, to: usize) -> Self {
        Listed::arrangement(list, |ids| {
            let id = ids.remove(from);
            ids.insert(to, id);
        })
    }

    fn arrangement(list: &[T], f: impl FnOnce(&mut Vec<T::Id>)) -> Self {
        let old: Vec<T::Id> = list.iter().map(T::id).collect();
        let mut new = old.clone();
        f(&mut new);
        Listed {
            old,
            new,
            removed: Vec::new(),
            added: Vec::new(),
        }
    }

    /// Makes the change, or leaves the list as it is and gives `false` if it
    /// is not the one it is for.
    pub(crate) fn make(&self, list: &mut Vec<T>) -> bool {
        if !list.iter().map(T::id).eq(self.old.iter().copied()) {
            return false;
        }
        let there = |id: T::Id| list.iter().find(|one| one.id() == id);
        let gone = |one: &T| there(one.id()) == Some(one) && !self.new.contains(&one.id());
        let known: HashSet<T::Id> = self.new.iter().copied().collect();
        let stays = self.old.iter().filter(|id| known.contains(id)).count();
        if known.len() != self.new.len()
            || !self.removed.iter().all(gone)
            || stays + self.removed.len() != self.old.len()
            || stays + self.added.len() != self.new.len()
            || !self.added.iter().all(|one| known.contains(&one.id()))
            || self.added.iter().any(|one| there(one.id()).is_some())
        {
            return false;
        }
        let mut all: Vec<Option<T>> = std::mem::take(list).into_iter().map(Some).collect();
        all.extend(self.added.iter().cloned().map(Some));
        for id in &self.new {
            let mut ones = all.iter_mut();
            let one = ones.find(|one| one.as_ref().is_some_and(|one| one.id() == *id));
            list.extend(one.and_then(Option::take));
        }
        true
    }
}

fn back<A: Clone>(change: &Change<A>) -> Box<Change<A>> {
    Box::new(change.clone().inverted())
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self {
            Step::Slides(list) => Step::Slides(Box::new(list.inverted())),
            Step::Shapes { slide, list } => Step::Shapes {
                slide: *slide,
                list: Box::new(list.inverted()),
            },
            Step::SetSlide { slide, change } => Step::SetSlide {
                slide: *slide,
                change: back(change),
            },
            Step::SetShape {
                slide,
                shape,
                change,
            } => Step::SetShape {
                slide: *slide,
                shape: *shape,
                change: back(change),
            },
            Step::Text {
                slide,
                place,
                delta,
            } => Step::Text {
                slide: *slide,
                place: *place,
                delta: delta.inverted(),
            },
            Step::Line {
                slide,
                shape,
                change,
            } => Step::Line {
                slide: *slide,
                shape: *shape,
                change: Box::new(change.inverted()),
            },
            Step::Comment { slide, change } => Step::Comment {
                slide: *slide,
                change: change.inverted(),
            },
            Step::SetSlideSize(change) => Step::SetSlideSize(change.clone().inverted()),
            Step::SetMeta(change) => Step::SetMeta(back(change)),
            Step::SetTheme(change) => Step::SetTheme(back(change)),
            Step::SetImage { id, old, new } => Step::SetImage {
                id: *id,
                old: new.clone(),
                new: old.clone(),
            },
        }
    }

    /// The pictures it needs to be there, but for those of a theme.
    pub(crate) fn images(&self) -> Vec<ImageId> {
        let fill = |fill: &Option<crate::Fill>| fill.as_ref().and_then(crate::image_of);
        match self {
            Step::Slides(list) => list.added.iter().flat_map(Slide::images).collect(),
            Step::Shapes { list, .. } => list.added.iter().flat_map(Shape::images).collect(),
            Step::SetShape { change, .. } => change.new.images(),
            Step::Line { change, .. } if change.put_in => {
                let cells = change.line.cells.iter();
                cells.filter_map(|cell| fill(&cell.fill)).collect()
            }
            Step::SetSlide { change, .. } => match &change.new {
                SlideAttribute::Background(background) => fill(background).into_iter().collect(),
                _ => Vec::new(),
            },
            Step::SetTheme(change) => match &change.new {
                ThemeAttribute::Background(background) => fill(background).into_iter().collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }
}

/// Puts a step at the end of others, as a part of the last one where it can
/// be: letters typed one by one are one change, and so is a shape dragged
/// about.
pub(crate) fn push_joined(steps: &mut Vec<Step>, step: Step) {
    let joined = match (steps.last_mut(), &step) {
        (
            Some(Step::Text {
                slide,
                place,
                delta,
            }),
            Step::Text {
                slide: other_slide,
                place: other_place,
                delta: next,
            },
        ) if (*slide, *place) == (*other_slide, *other_place) => {
            *delta = delta.then(next);
            Some(delta.is_empty())
        }
        (
            Some(Step::SetShape {
                slide: _,
                shape,
                change,
            }),
            Step::SetShape {
                shape: other,
                change: next,
                ..
            },
        ) if *shape == *other && change.new.is_same_setting(&next.new) => {
            change.new = next.new.clone();
            Some(change.old == change.new)
        }
        _ => None,
    };
    match joined {
        None => steps.push(step),
        Some(true) => drop(steps.pop()),
        Some(false) => {}
    }
}

/// The paragraphs that stand for a slide's notes.
pub(crate) fn notes_text(notes: &str) -> Vec<TextParagraph> {
    let run = |text: &str| TextRun::new(text);
    vec![TextParagraph {
        runs: (!notes.is_empty())
            .then(|| run(notes))
            .into_iter()
            .collect(),
        ..TextParagraph::default()
    }]
}

impl Slide {
    /// Every picture the slide shows.
    pub(crate) fn images(&self) -> Vec<ImageId> {
        let background = self.background.as_ref().and_then(crate::image_of);
        let shapes = self.shapes.iter().flat_map(Shape::images);
        background.into_iter().chain(shapes).collect()
    }

    /// Makes a change to the slide by itself, such as one that is taken out,
    /// if it is about it. Gives `false` for one it does not fit.
    pub(crate) fn make(&mut self, step: &Step) -> bool {
        match step {
            Step::Shapes { slide, list } => *slide == self.id && list.make(&mut self.shapes),
            Step::SetSlide { slide, change } => *slide == self.id && make(change, self),
            Step::Comment { slide, change } => *slide == self.id && self.make_comment(change),
            Step::SetShape { shape, change, .. } => {
                let shape = self.shapes.iter_mut().find(|one| one.id == *shape);
                shape.is_some_and(|shape| shape.make(change))
            }
            Step::Line { shape, change, .. } => {
                let shape = self.shapes.iter_mut().find(|one| one.id == *shape);
                shape.is_some_and(|shape| shape.make_line(change))
            }
            Step::Text { place, delta, .. } => match place {
                TextPlace::Notes => {
                    let made = delta.apply(&notes_text(&self.notes));
                    let plain = |text: Vec<TextParagraph>| {
                        <[TextParagraph; 1]>::try_from(text).ok().map(|[one]| one)
                    };
                    let Some(notes) = made.and_then(plain) else {
                        return false;
                    };
                    self.notes = notes.text();
                    true
                }
                TextPlace::Shape(shape) | TextPlace::Cell(shape, ..) => {
                    let shape = self.shapes.iter_mut().find(|one| one.id == *shape);
                    shape.is_some_and(|shape| shape.make_text(*place, delta))
                }
            },
            _ => false,
        }
    }
}

impl Shape {
    pub(crate) fn make(&mut self, change: &Change<ShapeAttribute>) -> bool {
        make(change, self)
    }

    pub(crate) fn make_line(&mut self, change: &LineChange) -> bool {
        match &mut self.kind {
            ShapeKind::Table(table) => table.make_line(change),
            _ => false,
        }
    }

    fn text_at(&mut self, place: TextPlace) -> Option<&mut TextBody> {
        match (&mut self.kind, place) {
            (ShapeKind::Geometry(geometry), TextPlace::Shape(_)) => Some(&mut geometry.text),
            (ShapeKind::Table(table), TextPlace::Cell(_, row, column)) => {
                let cell = table.rows.get_mut(row)?.cells.get_mut(column)?;
                Some(&mut cell.text)
            }
            _ => None,
        }
    }

    pub(crate) fn make_text(&mut self, place: TextPlace, delta: &TextDelta) -> bool {
        let Some(text) = self.text_at(place) else {
            return false;
        };
        let made = delta.apply(&text.paragraphs);
        let fits = made.is_some();
        text.paragraphs = made.unwrap_or_else(|| std::mem::take(&mut text.paragraphs));
        fits
    }

    /// The steps that turn the shape into another version of it.
    pub(crate) fn steps_to(&self, slide: SlideId, new: &Shape) -> Vec<Step> {
        let id = self.id;
        if let (ShapeKind::Table(old), ShapeKind::Table(to)) = (&self.kind, &new.kind) {
            // Its rows or columns first, and then what else changes.
            let mut table = old.clone();
            let lines = table.line_steps_to(Place { slide, shape: id }, to);
            if let Some(mut steps) = lines {
                let between = Shape {
                    kind: ShapeKind::Table(table),
                    ..self.clone()
                };
                steps.extend(between.steps_to(slide, new));
                return steps;
            }
        }
        let changes = ShapeAttribute::changes(self, new);
        let is_other = |change: &Change<_>| matches!(change.new, ShapeAttribute::Kind(_));
        let other = changes.iter().any(is_other);
        let mut steps: Vec<Step> = changes
            .into_iter()
            .map(|change| Step::SetShape {
                slide,
                shape: id,
                change: Box::new(change),
            })
            .collect();
        if other {
            return steps;
        }
        let mut text = |place: TextPlace, old: &TextBody, new: &TextBody| {
            if old.paragraphs != new.paragraphs {
                steps.push(Step::Text {
                    slide,
                    place,
                    delta: TextDelta::between(&old.paragraphs, &new.paragraphs),
                });
            }
        };
        match (&self.kind, &new.kind) {
            (ShapeKind::Geometry(old), ShapeKind::Geometry(new)) => {
                text(TextPlace::Shape(id), &old.text, &new.text);
            }
            (ShapeKind::Table(old), ShapeKind::Table(new)) => {
                for (r, (old, new)) in old.rows.iter().zip(&new.rows).enumerate() {
                    for (c, (old, new)) in old.cells.iter().zip(&new.cells).enumerate() {
                        text(TextPlace::Cell(id, r, c), &old.text, &new.text);
                    }
                }
            }
            _ => {}
        }
        steps
    }
}

impl Presentation {
    /// Applies steps in order, or none of them if one does not fit.
    pub(crate) fn apply_steps(&mut self, steps: &[Step]) -> Result<(), EditError> {
        for (applied, step) in steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step) {
                self.rollback(&steps[..applied]);
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted())
                .expect("the inverse of an applied step applies");
        }
    }

    pub(crate) fn apply_step(&mut self, step: &Step) -> Result<(), EditError> {
        let fits = |fits: bool| {
            if fits {
                Ok(())
            } else {
                Err(EditError::Mismatch)
            }
        };
        // Pictures keep their data, and ids stay unique.
        fits(step.images().iter().all(|id| self.image(*id).is_some()))?;
        match step {
            Step::Slides(list) => {
                let shapes = |slides: &[Slide]| -> Vec<ShapeId> {
                    let shapes = slides.iter().flat_map(|slide| &slide.shapes);
                    shapes.map(|shape| shape.id).collect()
                };
                fits(self.are_new(&shapes(&list.added), &shapes(&list.removed)))?;
                fits(list.make(self.slides_mut()))?;
                list.added.iter().for_each(|slide| self.note_slide(slide));
            }
            Step::Shapes { slide, list } => {
                let ids: Vec<ShapeId> = list.added.iter().map(|shape| shape.id).collect();
                fits(self.are_new(&ids, &[]))?;
                let slide = self.slide_mut(*slide).ok_or(EditError::Mismatch)?;
                fits(slide.make(step))?;
                list.added.iter().for_each(|shape| self.note_shape(shape));
            }
            Step::SetSlide { slide, .. }
            | Step::SetShape { slide, .. }
            | Step::Line { slide, .. }
            | Step::Comment { slide, .. }
            | Step::Text { slide, .. } => {
                let slide = self.slide_mut(*slide).ok_or(EditError::Mismatch)?;
                fits(slide.make(step))?;
            }
            Step::SetSlideSize(change) => {
                fits(self.slide_size() == change.old)?;
                self.set_slide_size_raw(change.new);
            }
            Step::SetMeta(change) => {
                let mut meta = self.meta().clone();
                fits(make(change, &mut meta))?;
                self.set_meta_raw(meta);
            }
            Step::SetTheme(change) => {
                fits(make(change, self.theme_mut()))?;
            }
            Step::SetImage { id, old, new } => {
                fits(self.image(*id) == old.as_deref())?;
                fits(new.is_some() || !self.referenced_images().contains(id))?;
                self.set_image_raw(*id, new.as_deref().cloned());
            }
        }
        self.resolve_colors_of(step);
        Ok(())
    }

    /// Whether no shape has one of the ids `new`, once those `gone` are.
    fn are_new(&self, new: &[ShapeId], gone: &[ShapeId]) -> bool {
        let mut ids = HashSet::new();
        new.iter().all(|id| ids.insert(*id))
            && (self.shapes())
                .all(|(_, shape)| !ids.contains(&shape.id) || gone.contains(&shape.id))
    }

    pub(crate) fn slide_mut(&mut self, id: SlideId) -> Option<&mut Slide> {
        self.slides_mut().iter_mut().find(|slide| slide.id == id)
    }
}
