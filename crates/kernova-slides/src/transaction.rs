//! Undoable edits: [`Presentation::edit`], its [`Tx`] and the [`Step`]s it
//! records.

use crate::shape::{Shape, ShapeKind, Table};
use crate::slide::{Layout, Slide, SlideProps};
use crate::{EditError, Presentation, ShapeId, SlideId, SlideSize, Theme};
use kernova_document::{ImageData, ImageId, Metadata, Origin};
use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_shapes::text::{RunFormat, TextBody, TextParagraph, paragraphs_from_text};
use kernova_shapes::{Crop, Frame, Geometry, Picture, check_fill};
use kernova_theme::{Color, Share, ThemeColor, ThemeSlot};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// One reversible change. Each step records the state it replaces, so
/// [`Step::inverted`] undoes it exactly.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Replaces `removed`, the slides starting at `index`, with `inserted`.
    ReplaceSlides {
        index: usize,
        removed: Vec<Slide>,
        inserted: Vec<Slide>,
    },
    /// Replaces `removed`, the shapes of a slide starting at `index` in its
    /// z-order, with `inserted`.
    ReplaceShapes {
        slide: SlideId,
        index: usize,
        removed: Vec<Shape>,
        inserted: Vec<Shape>,
    },
    /// Changes a slide's layout, notes, background or visibility.
    SetSlideProps {
        slide: SlideId,
        old: Box<SlideProps>,
        new: Box<SlideProps>,
    },
    SetSlideSize {
        old: SlideSize,
        new: SlideSize,
    },
    SetMeta {
        old: Box<Metadata>,
        new: Box<Metadata>,
    },
    SetTheme {
        old: Box<Theme>,
        new: Box<Theme>,
    },
    /// Adds (`old` is `None`) or removes (`new` is `None`) a picture's
    /// data.
    SetImage {
        id: ImageId,
        old: Option<Box<ImageData>>,
        new: Option<Box<ImageData>>,
    },
}

impl Step {
    pub fn inverted(&self) -> Step {
        match self {
            Step::ReplaceSlides {
                index,
                removed,
                inserted,
            } => Step::ReplaceSlides {
                index: *index,
                removed: inserted.clone(),
                inserted: removed.clone(),
            },
            Step::ReplaceShapes {
                slide,
                index,
                removed,
                inserted,
            } => Step::ReplaceShapes {
                slide: *slide,
                index: *index,
                removed: inserted.clone(),
                inserted: removed.clone(),
            },
            Step::SetSlideProps { slide, old, new } => Step::SetSlideProps {
                slide: *slide,
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetSlideSize { old, new } => Step::SetSlideSize {
                old: *new,
                new: *old,
            },
            Step::SetMeta { old, new } => Step::SetMeta {
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetTheme { old, new } => Step::SetTheme {
                old: new.clone(),
                new: old.clone(),
            },
            Step::SetImage { id, old, new } => Step::SetImage {
                id: *id,
                old: new.clone(),
                new: old.clone(),
            },
        }
    }
}

/// The steps of one edit, applied together and undone together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transaction {
    pub origin: Origin,
    pub steps: Vec<Step>,
}

impl Transaction {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The transaction that undoes this one.
    pub fn inverted(&self) -> Transaction {
        Transaction {
            origin: self.origin,
            steps: self.steps.iter().rev().map(Step::inverted).collect(),
        }
    }

    /// Ids of the slides this transaction wrote, added or changed the
    /// shapes or properties of, in the order it did, without repeats. Some
    /// may have been removed again by a later step.
    pub fn written_slides(&self) -> Vec<SlideId> {
        let mut ids = Vec::new();
        let mut add = |id: SlideId| {
            if !ids.contains(&id) {
                ids.push(id);
            }
        };
        for step in &self.steps {
            match step {
                Step::ReplaceSlides { inserted, .. } => {
                    inserted.iter().for_each(|slide| add(slide.id));
                }
                Step::ReplaceShapes { slide, .. } | Step::SetSlideProps { slide, .. } => {
                    add(*slide)
                }
                _ => {}
            }
        }
        ids
    }
}

impl Presentation {
    /// Makes an edit. The closure changes the presentation through [`Tx`];
    /// if it returns an error, every change it made is rolled back.
    ///
    /// Returns the closure's result and the transaction to record in
    /// [`History`](crate::History).
    pub fn edit<T>(
        &mut self,
        origin: Origin,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        let mut tx = Tx {
            pres: self,
            steps: Vec::new(),
        };
        match f(&mut tx) {
            Ok(value) => Ok((
                value,
                Transaction {
                    origin,
                    steps: tx.steps,
                },
            )),
            Err(error) => {
                let steps = std::mem::take(&mut tx.steps);
                self.rollback(&steps);
                Err(error)
            }
        }
    }

    /// Applies a recorded transaction, such as an undo. If a step does not
    /// match the presentation, nothing is changed.
    pub fn apply(&mut self, transaction: &Transaction) -> Result<(), EditError> {
        for (applied, step) in transaction.steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step) {
                self.rollback(&transaction.steps[..applied]);
                return Err(error);
            }
        }
        Ok(())
    }

    fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted())
                .expect("the inverse of an applied step applies");
        }
    }

    fn apply_step(&mut self, step: &Step) -> Result<(), EditError> {
        match step {
            Step::ReplaceSlides {
                index,
                removed,
                inserted,
            } => {
                let slides = self.slides();
                let end = index
                    .checked_add(removed.len())
                    .filter(|&end| end <= slides.len())
                    .ok_or(EditError::Mismatch)?;
                if slides[*index..end] != removed[..] {
                    return Err(EditError::Mismatch);
                }
                // Ids stay unique, and pictures keep their data.
                let outside = slides[..*index].iter().chain(&slides[end..]);
                let mut slide_ids = HashSet::new();
                let mut shape_ids = HashSet::new();
                for slide in outside {
                    slide_ids.insert(slide.id);
                    shape_ids.extend(slide.shapes.iter().map(|shape| shape.id));
                }
                for slide in inserted {
                    if !slide_ids.insert(slide.id) {
                        return Err(EditError::Mismatch);
                    }
                    for shape in &slide.shapes {
                        if !shape_ids.insert(shape.id) {
                            return Err(EditError::Mismatch);
                        }
                        self.check_picture_data(shape)?;
                    }
                }
                self.slides_mut()
                    .splice(*index..end, inserted.iter().cloned());
                for slide in inserted {
                    self.note_slide(slide);
                }
            }
            Step::ReplaceShapes {
                slide,
                index,
                removed,
                inserted,
            } => {
                let slide_index = self.slide_index(*slide).ok_or(EditError::Mismatch)?;
                let shapes = &self.slides()[slide_index].shapes;
                let end = index
                    .checked_add(removed.len())
                    .filter(|&end| end <= shapes.len())
                    .ok_or(EditError::Mismatch)?;
                if shapes[*index..end] != removed[..] {
                    return Err(EditError::Mismatch);
                }
                let removed_ids: HashSet<ShapeId> = removed.iter().map(|s| s.id).collect();
                let mut ids: HashSet<ShapeId> = self
                    .shapes()
                    .map(|(_, shape)| shape.id)
                    .filter(|id| !removed_ids.contains(id))
                    .collect();
                for shape in inserted {
                    if !ids.insert(shape.id) {
                        return Err(EditError::Mismatch);
                    }
                    self.check_picture_data(shape)?;
                }
                self.slides_mut()[slide_index]
                    .shapes
                    .splice(*index..end, inserted.iter().cloned());
                for shape in inserted {
                    self.note_shape(shape);
                }
            }
            Step::SetSlideProps { slide, old, new } => {
                let index = self.slide_index(*slide).ok_or(EditError::Mismatch)?;
                if self.slides()[index].props() != **old {
                    return Err(EditError::Mismatch);
                }
                self.check_background(new.background.as_ref())
                    .map_err(|_| EditError::Mismatch)?;
                self.slides_mut()[index].set_props((**new).clone());
            }
            Step::SetSlideSize { old, new } => {
                if self.slide_size() != *old {
                    return Err(EditError::Mismatch);
                }
                self.set_slide_size_raw(*new);
            }
            Step::SetMeta { old, new } => {
                if self.meta() != &**old {
                    return Err(EditError::Mismatch);
                }
                self.set_meta_raw((**new).clone());
            }
            Step::SetTheme { old, new } => {
                if self.theme() != &**old {
                    return Err(EditError::Mismatch);
                }
                self.check_theme(new).map_err(|_| EditError::Mismatch)?;
                self.set_theme_raw((**new).clone());
            }
            Step::SetImage { id, old, new } => {
                if self.image(*id) != old.as_deref() {
                    return Err(EditError::Mismatch);
                }
                if new.is_none() && self.referenced_images().contains(id) {
                    return Err(EditError::Mismatch);
                }
                self.set_image_raw(*id, new.as_deref().cloned());
            }
        }
        self.resolve_colors_of(step);
        Ok(())
    }

    fn check_picture_data(&self, shape: &Shape) -> Result<(), EditError> {
        match &shape.kind {
            ShapeKind::Picture(picture) if self.image(picture.image).is_none() => {
                Err(EditError::Mismatch)
            }
            _ => Ok(()),
        }
    }
}

/// Moves for a shape in its slide's z-order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZOrder {
    /// In front of every other shape.
    Front,
    /// Behind every other shape.
    Back,
    /// One place forward.
    Forward,
    /// One place back.
    Backward,
}

/// An edit in progress, handed to the closure of [`Presentation::edit`].
/// Each method changes the presentation at once and records the step.
pub struct Tx<'a> {
    pres: &'a mut Presentation,
    steps: Vec<Step>,
}

impl Tx<'_> {
    /// The presentation as changed so far.
    pub fn presentation(&self) -> &Presentation {
        self.pres
    }

    pub fn set_meta(&mut self, meta: Metadata) -> Result<(), EditError> {
        let old = self.pres.meta().clone();
        if old == meta {
            return Ok(());
        }
        self.push(Step::SetMeta {
            old: Box::new(old),
            new: Box::new(meta),
        })
    }

    /// Sets the size of every slide. Shapes keep their frames.
    pub fn set_slide_size(&mut self, size: SlideSize) -> Result<(), EditError> {
        if !size.is_valid() {
            return Err(EditError::InvalidSlideSize);
        }
        let old = self.pres.slide_size();
        if old == size {
            return Ok(());
        }
        self.push(Step::SetSlideSize { old, new: size })
    }

    /// Adds a picture's data for picture shapes to show, and returns its id.
    pub fn add_image(&mut self, image: ImageData) -> Result<ImageId, EditError> {
        let id = self.pres.next_image_id();
        self.push(Step::SetImage {
            id,
            old: None,
            new: Some(Box::new(image)),
        })?;
        Ok(id)
    }

    /// Adds a slide of `layout` at `index` (the number of slides puts it at
    /// the end), with the layout's placeholders, empty, at their usual
    /// places scaled to the slide size. Returns its id.
    pub fn add_slide(&mut self, index: usize, layout: Layout) -> Result<SlideId, EditError> {
        self.check_insert_index(index)?;
        let id = self.pres.alloc_slide_id();
        let size = self.pres.slide_size();
        let pres = &mut *self.pres;
        let slide = Slide::from_layout(id, layout, size, || pres.alloc_shape_id());
        self.replace_slides(index, 0, vec![slide])?;
        Ok(id)
    }

    /// Inserts a slide at `index`, such as one copied from another
    /// presentation, giving it and its shapes new ids. Its pictures' data
    /// must be in this presentation. Returns its id.
    pub fn insert_slide(&mut self, index: usize, mut slide: Slide) -> Result<SlideId, EditError> {
        self.check_insert_index(index)?;
        slide.normalize();
        self.pres.check_slide(&slide)?;
        slide.id = self.pres.alloc_slide_id();
        for shape in &mut slide.shapes {
            shape.id = self.pres.alloc_shape_id();
        }
        let id = slide.id;
        self.replace_slides(index, 0, vec![slide])?;
        Ok(id)
    }

    pub fn delete_slide(&mut self, id: SlideId) -> Result<(), EditError> {
        let index = self.slide_index(id)?;
        self.replace_slides(index, 1, Vec::new())
    }

    /// Moves a slide so that it ends up at `to`, counted in the order after
    /// the move.
    pub fn move_slide(&mut self, id: SlideId, to: usize) -> Result<(), EditError> {
        let from = self.slide_index(id)?;
        if to >= self.pres.slides().len() {
            return Err(EditError::InvalidIndex(to));
        }
        if from == to {
            return Ok(());
        }
        let slide = self.pres.slides()[from].clone();
        self.replace_slides(from, 1, Vec::new())?;
        self.replace_slides(to, 0, vec![slide])
    }

    /// Copies a slide, with new ids for it and its shapes, and puts the copy
    /// right after it. Returns the copy's id.
    pub fn duplicate_slide(&mut self, id: SlideId) -> Result<SlideId, EditError> {
        let index = self.slide_index(id)?;
        let copy = self.pres.slides()[index].clone();
        self.insert_slide(index + 1, copy)
    }

    /// Sets the speaker notes, as plain text.
    pub fn set_notes(&mut self, slide: SlideId, notes: &str) -> Result<(), EditError> {
        let notes = kernova_shapes::text::clean_plain_text(notes, true);
        self.update_props(slide, |props| props.notes = notes)
    }

    /// Gives the slide a background of its own, or with `None` the
    /// theme's.
    pub fn set_background(
        &mut self,
        slide: SlideId,
        background: Option<Fill>,
    ) -> Result<(), EditError> {
        if let Some(background) = &background {
            check_fill(background)?;
        }
        self.pres.check_background(background.as_ref())?;
        self.update_props(slide, |props| props.background = background)
    }

    /// Changes the theme, and nothing else.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), EditError> {
        self.pres.check_theme(&theme)?;
        let old = self.pres.theme().clone();
        if old == theme {
            return Ok(());
        }
        self.push(Step::SetTheme {
            old: Box::new(old),
            new: Box::new(theme),
        })
    }

    /// Changes the theme as PowerPoint's 设计 tab does: what is coloured in
    /// the old theme's colours takes the new theme's, in shapes, their
    /// text, tables and slides' backgrounds, and text set in the old
    /// theme's fonts takes the new one's.
    ///
    /// `shades` pairs more colours of the old theme with the new theme's:
    /// the lighter and darker rows a colour menu offers under each theme
    /// colour, so a colour picked from them follows the theme too.
    pub fn apply_theme(
        &mut self,
        theme: Theme,
        shades: &[(Color, Color)],
    ) -> Result<(), EditError> {
        let old = self.pres.theme().clone();
        let mut recolor = old.recolor(&theme);
        for &(from, to) in shades {
            if from != to {
                for map in [
                    &mut recolor.colors,
                    &mut recolor.text,
                    &mut recolor.background,
                ] {
                    map.entry(from).or_insert(to);
                }
            }
        }
        let fonts: Vec<(String, String)> = [
            (&old.fonts.heading.latin, &theme.fonts.heading.latin),
            (
                &old.fonts.heading.east_asian,
                &theme.fonts.heading.east_asian,
            ),
            (&old.fonts.body.latin, &theme.fonts.body.latin),
            (&old.fonts.body.east_asian, &theme.fonts.body.east_asian),
        ]
        .into_iter()
        .filter(|(from, to)| from != to && !from.is_empty())
        .map(|(from, to)| (from.clone(), to.clone()))
        .collect();
        self.set_theme(theme)?;
        let slides: Vec<(SlideId, Option<Fill>)> = self
            .pres
            .slides()
            .iter()
            .map(|slide| (slide.id, slide.background.clone()))
            .collect();
        for (slide, background) in slides {
            let mut recolored = background.clone();
            if let Some(fill) = &mut recolored {
                fill.each_color(&mut |color| swap(&recolor.background, color));
            }
            if recolored != background {
                self.update_props(slide, |props| props.background = recolored)?;
            }
        }
        let ids: Vec<ShapeId> = self.pres.shapes().map(|(_, shape)| shape.id).collect();
        for id in ids {
            self.update_shape(id, |shape| recolor_shape(shape, &recolor, &fonts))?;
        }
        Ok(())
    }

    /// Hides the slide from the slide show, or shows it again.
    pub fn set_hidden(&mut self, slide: SlideId, hidden: bool) -> Result<(), EditError> {
        self.update_props(slide, |props| props.hidden = hidden)
    }

    /// Changes which layout the slide says it uses. Its shapes stay as they
    /// are.
    pub fn set_layout(&mut self, slide: SlideId, layout: Layout) -> Result<(), EditError> {
        self.update_props(slide, |props| props.layout = layout)
    }

    /// Gives a slide another layout, as PowerPoint's 版式 does. Each of
    /// the layout's placeholders takes the slide's placeholder of the same
    /// part, a title for a title and text or other content for text or
    /// content, moved to the layout's place with what it holds kept; where
    /// the slide has none, an empty one is added. The slide's placeholders
    /// the layout has no place for stay where they are if they hold
    /// something, and go if they are empty. Shapes that are not
    /// placeholders are left alone. Giving a slide its own layout puts its
    /// placeholders back in their places, PowerPoint's 重设.
    pub fn apply_layout(&mut self, slide: SlideId, layout: Layout) -> Result<(), EditError> {
        let index = self.slide_index(slide)?;
        let size = self.pres.slide_size();
        let placeholders: Vec<(ShapeId, crate::Placeholder, bool)> = self.pres.slides()[index]
            .shapes
            .iter()
            .filter_map(|shape| {
                let placeholder = shape.placeholder?;
                Some((shape.id, placeholder, holds_something(shape)))
            })
            .collect();
        let mut taken = vec![false; placeholders.len()];
        let mut number = self.pres.slides()[index].shapes.len() + 2;
        for template in layout.placeholders(size) {
            let wanted = template.placeholder;
            // The same kind and index first, then the same part.
            let found = placeholders
                .iter()
                .enumerate()
                .position(|(i, (_, held, _))| !taken[i] && *held == wanted)
                .or_else(|| {
                    placeholders
                        .iter()
                        .enumerate()
                        .position(|(i, (_, held, _))| {
                            !taken[i] && part(held.kind) == part(wanted.kind)
                        })
                });
            match found {
                Some(i) => {
                    taken[i] = true;
                    self.update_shape(placeholders[i].0, |shape| {
                        shape.frame = template.frame;
                        shape.placeholder = Some(wanted);
                    })?;
                }
                None => {
                    let mut shape = Shape::new(
                        ShapeId(0),
                        format!("{} {number}", template.name),
                        template.frame,
                        ShapeKind::Geometry(Geometry {
                            text: TextBody::default(),
                            ..Geometry::default()
                        }),
                    );
                    number += 1;
                    shape.placeholder = Some(wanted);
                    self.add_shape(slide, shape)?;
                }
            }
        }
        for (i, (id, _, holds)) in placeholders.iter().enumerate() {
            if !taken[i] && !holds {
                self.remove_shape(*id)?;
            }
        }
        self.set_layout(slide, layout)
    }

    /// Adds a shape in front of the slide's others, giving it a new id, and
    /// returns that id.
    pub fn add_shape(&mut self, slide: SlideId, shape: Shape) -> Result<ShapeId, EditError> {
        let index = self.slide_index(slide)?;
        let top = self.pres.slides()[index].shapes.len();
        self.insert_shape(slide, top, shape)
    }

    /// Adds a shape at a place in the slide's z-order, 0 being the back,
    /// giving it a new id, and returns that id.
    pub fn insert_shape(
        &mut self,
        slide: SlideId,
        z_index: usize,
        mut shape: Shape,
    ) -> Result<ShapeId, EditError> {
        let index = self.slide_index(slide)?;
        if z_index > self.pres.slides()[index].shapes.len() {
            return Err(EditError::InvalidIndex(z_index));
        }
        shape.normalize();
        self.pres.check_shape(&shape)?;
        shape.id = self.pres.alloc_shape_id();
        let id = shape.id;
        self.push(Step::ReplaceShapes {
            slide,
            index: z_index,
            removed: Vec::new(),
            inserted: vec![shape],
        })?;
        Ok(id)
    }

    /// Adds a text box holding plain text (see [`TextBody::from_text`]).
    pub fn add_text_box(
        &mut self,
        slide: SlideId,
        frame: Frame,
        text: &str,
    ) -> Result<ShapeId, EditError> {
        let number = self.shape_number(slide)?;
        let shape = Shape::new(
            ShapeId(0),
            format!("TextBox {number}"),
            frame,
            ShapeKind::Geometry(Geometry {
                text: TextBody::from_text(text),
                text_box: true,
                ..Geometry::default()
            }),
        );
        self.add_shape(slide, shape)
    }

    /// Adds a shape of a preset geometry, such as `rect` or `ellipse`,
    /// filled and outlined as PowerPoint's default shape style is: in the
    /// theme's first accent, with a darker line.
    pub fn add_geometry(
        &mut self,
        slide: SlideId,
        preset: &str,
        frame: Frame,
    ) -> Result<ShapeId, EditError> {
        let number = self.shape_number(slide)?;
        let line = preset == "line" || preset.contains("Connector");
        let darker = ThemeColor {
            shade: Share(50_000),
            ..ThemeSlot::Accent1.into()
        };
        let shape = Shape::new(
            ShapeId(0),
            format!("{} {number}", if line { "Connector" } else { "Shape" }),
            frame,
            ShapeKind::Geometry(Geometry {
                preset: preset.to_owned(),
                fill: (!line).then(|| Color::theme(ThemeSlot::Accent1)).into(),
                outline: Some(Outline::new(Color::theme(darker), 12_700)),
                ..Geometry::default()
            }),
        );
        self.add_shape(slide, shape)
    }

    /// Adds an empty table of `rows` by `columns` filling the frame, in
    /// PowerPoint's default table style.
    pub fn add_table(
        &mut self,
        slide: SlideId,
        rows: usize,
        columns: usize,
        frame: Frame,
    ) -> Result<ShapeId, EditError> {
        let size = 1..=crate::MAX_TABLE_SIZE;
        if !size.contains(&rows) || !size.contains(&columns) {
            return Err(EditError::Invalid(
                "a table must have 1 to 1000 rows and 1 to 1000 columns",
            ));
        }
        let number = self.shape_number(slide)?;
        let table = Table::new(rows, columns, frame.width, frame.height);
        let shape = Shape::new(
            ShapeId(0),
            format!("Table {number}"),
            frame,
            ShapeKind::Table(table),
        );
        self.add_shape(slide, shape)
    }

    /// Adds a picture from its encoded bytes, in front of the slide's other
    /// shapes. Without a frame it is shown at its size at 96 pixels to the
    /// inch, made smaller to fit the slide, in the slide's centre.
    pub fn insert_picture(
        &mut self,
        slide: SlideId,
        bytes: impl Into<Arc<[u8]>>,
        frame: Option<Frame>,
    ) -> Result<ShapeId, EditError> {
        let number = self.shape_number(slide)?;
        let data = ImageData::from_bytes(bytes).ok_or(EditError::NotAPicture)?;
        let frame = frame.unwrap_or_else(|| {
            let (width, height) = data.natural_size();
            let emu =
                |points: f32| (f64::from(points) * crate::EMU_PER_POINT as f64).round() as i64;
            self.pres.slide_size().fit(emu(width), emu(height))
        });
        let image = self.add_image(data)?;
        let shape = Shape::new(
            ShapeId(0),
            format!("Picture {number}"),
            frame,
            ShapeKind::Picture(Picture {
                image,
                crop: Crop::default(),
            }),
        );
        self.add_shape(slide, shape)
    }

    pub fn remove_shape(&mut self, id: ShapeId) -> Result<(), EditError> {
        let (slide_index, index) = self.locate(id)?;
        let slide = &self.pres.slides()[slide_index];
        let (slide, removed) = (slide.id, vec![slide.shapes[index].clone()]);
        self.push(Step::ReplaceShapes {
            slide,
            index,
            removed,
            inserted: Vec::new(),
        })
    }

    /// Moves a shape in its slide's z-order.
    pub fn reorder_shape(&mut self, id: ShapeId, order: ZOrder) -> Result<(), EditError> {
        let (slide_index, from) = self.locate(id)?;
        let slide = &self.pres.slides()[slide_index];
        let last = slide.shapes.len() - 1;
        let to = match order {
            ZOrder::Front => last,
            ZOrder::Back => 0,
            ZOrder::Forward => (from + 1).min(last),
            ZOrder::Backward => from.saturating_sub(1),
        };
        if to == from {
            return Ok(());
        }
        let slide_id = slide.id;
        let shape = slide.shapes[from].clone();
        self.push(Step::ReplaceShapes {
            slide: slide_id,
            index: from,
            removed: vec![shape.clone()],
            inserted: Vec::new(),
        })?;
        self.push(Step::ReplaceShapes {
            slide: slide_id,
            index: to,
            removed: Vec::new(),
            inserted: vec![shape],
        })
    }

    /// Changes a shape as a whole. The change is checked as other edits
    /// are; the shape's id cannot change.
    pub fn update_shape(
        &mut self,
        id: ShapeId,
        f: impl FnOnce(&mut Shape),
    ) -> Result<(), EditError> {
        let (slide_index, index) = self.locate(id)?;
        let current = &self.pres.slides()[slide_index].shapes[index];
        let mut shape = current.clone();
        f(&mut shape);
        if shape.id != id {
            return Err(EditError::IdChanged);
        }
        shape.normalize();
        if shape == *current {
            return Ok(());
        }
        self.pres.check_shape(&shape)?;
        let slide = self.pres.slides()[slide_index].id;
        let removed = vec![current.clone()];
        self.push(Step::ReplaceShapes {
            slide,
            index,
            removed,
            inserted: vec![shape],
        })
    }

    pub fn set_frame(&mut self, id: ShapeId, frame: Frame) -> Result<(), EditError> {
        self.update_shape(id, |shape| shape.frame = frame)
    }

    pub fn set_name(&mut self, id: ShapeId, name: &str) -> Result<(), EditError> {
        self.update_shape(id, |shape| shape.name = name.to_owned())
    }

    /// Replaces a shape's text with plain text: each line becomes a
    /// paragraph (see [`TextBody::from_text`]). The new paragraphs take the
    /// paragraph formatting of the first paragraph the shape had, and their
    /// runs the formatting of its first run, so a formatted title keeps its
    /// look.
    pub fn set_text(&mut self, id: ShapeId, text: &str) -> Result<(), EditError> {
        let body = self.text_of(id)?;
        let first = body.paragraphs.first().cloned().unwrap_or_default();
        let format = first
            .runs
            .first()
            .map(|run| run.format.clone())
            .unwrap_or_default();
        let paragraphs = paragraphs_from_text(text, &first, &format);
        self.set_paragraphs(id, paragraphs)
    }

    /// Replaces a shape's paragraphs. No paragraphs at all leaves one empty
    /// paragraph.
    pub fn set_paragraphs(
        &mut self,
        id: ShapeId,
        paragraphs: Vec<TextParagraph>,
    ) -> Result<(), EditError> {
        self.text_of(id)?;
        self.update_shape(id, |shape| {
            if let Some(text) = shape.text_mut() {
                text.paragraphs = paragraphs;
            }
        })
    }

    /// Changes the formatting of every run of a shape's text, or of every
    /// cell of a table.
    pub fn format_text(
        &mut self,
        id: ShapeId,
        mut f: impl FnMut(&mut RunFormat),
    ) -> Result<(), EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        if shape.text_bodies().is_empty() {
            return Err(EditError::WrongShapeKind(id, "text"));
        }
        self.update_shape(id, |shape| {
            for text in shape.text_bodies_mut() {
                for paragraph in &mut text.paragraphs {
                    for run in &mut paragraph.runs {
                        f(&mut run.format);
                    }
                }
            }
        })
    }

    /// Changes every paragraph of a shape's text, or of every cell of a
    /// table: their alignment, level, bullets or spacing, say.
    pub fn format_paragraphs(
        &mut self,
        id: ShapeId,
        mut f: impl FnMut(&mut TextParagraph),
    ) -> Result<(), EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        if shape.text_bodies().is_empty() {
            return Err(EditError::WrongShapeKind(id, "text"));
        }
        self.update_shape(id, |shape| {
            for text in shape.text_bodies_mut() {
                text.paragraphs.iter_mut().for_each(&mut f);
            }
        })
    }

    /// Fills a shape: with a colour, a gradient, a pattern or a picture, or
    /// with [`Fill::None`] nothing.
    pub fn set_fill(&mut self, id: ShapeId, fill: impl Into<Fill>) -> Result<(), EditError> {
        self.geometry_of(id)?;
        let fill = fill.into();
        self.update_shape(id, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.fill = fill;
            }
        })
    }

    /// Sets a shape's line, or with `None` takes it away.
    pub fn set_outline(&mut self, id: ShapeId, outline: Option<Outline>) -> Result<(), EditError> {
        self.geometry_of(id)?;
        self.update_shape(id, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.outline = outline;
            }
        })
    }

    /// Gives a shape a shadow, a glow and the other effects, in place of
    /// those it has.
    pub fn set_effects(&mut self, id: ShapeId, effects: Effects) -> Result<(), EditError> {
        self.geometry_of(id)?;
        self.update_shape(id, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.effects = effects;
            }
        })
    }

    /// Crops a picture.
    pub fn set_crop(&mut self, id: ShapeId, crop: Crop) -> Result<(), EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        if !matches!(shape.kind, ShapeKind::Picture(_)) {
            return Err(EditError::WrongShapeKind(id, "picture"));
        }
        self.update_shape(id, |shape| {
            if let ShapeKind::Picture(picture) = &mut shape.kind {
                picture.crop = crop;
            }
        })
    }

    /// Replaces a table cell's text with plain text, formatted like the
    /// cell's first paragraph and run, as [`Tx::set_text`] does.
    pub fn set_cell_text(
        &mut self,
        id: ShapeId,
        row: usize,
        column: usize,
        text: &str,
    ) -> Result<(), EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        let ShapeKind::Table(table) = &shape.kind else {
            return Err(EditError::WrongShapeKind(id, "table"));
        };
        let cell = table.cell(row, column).ok_or(EditError::CellOutOfRange {
            shape: id,
            row,
            column,
        })?;
        let first = cell.text.paragraphs.first().cloned().unwrap_or_default();
        let format = first
            .runs
            .first()
            .map(|run| run.format.clone())
            .unwrap_or_default();
        let paragraphs = paragraphs_from_text(text, &first, &format);
        self.update_shape(id, |shape| {
            if let ShapeKind::Table(table) = &mut shape.kind {
                table.rows[row].cells[column].text.paragraphs = paragraphs;
            }
        })
    }

    /// Replaces a table cell's paragraphs. No paragraphs at all leaves one
    /// empty paragraph.
    pub fn set_cell_paragraphs(
        &mut self,
        id: ShapeId,
        row: usize,
        column: usize,
        paragraphs: Vec<TextParagraph>,
    ) -> Result<(), EditError> {
        self.update_cell(id, row, column, |cell| cell.text.paragraphs = paragraphs)
    }

    /// Changes a table cell: its text, its fill or its spans.
    pub fn update_cell(
        &mut self,
        id: ShapeId,
        row: usize,
        column: usize,
        f: impl FnOnce(&mut crate::TableCell),
    ) -> Result<(), EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        let ShapeKind::Table(table) = &shape.kind else {
            return Err(EditError::WrongShapeKind(id, "table"));
        };
        table.cell(row, column).ok_or(EditError::CellOutOfRange {
            shape: id,
            row,
            column,
        })?;
        self.update_shape(id, |shape| {
            if let ShapeKind::Table(table) = &mut shape.kind {
                f(&mut table.rows[row].cells[column]);
            }
        })
    }

    fn slide_index(&self, id: SlideId) -> Result<usize, EditError> {
        self.pres
            .slide_index(id)
            .ok_or(EditError::SlideNotFound(id))
    }

    fn locate(&self, id: ShapeId) -> Result<(usize, usize), EditError> {
        self.pres
            .shape_location(id)
            .ok_or(EditError::ShapeNotFound(id))
    }

    fn text_of(&self, id: ShapeId) -> Result<&TextBody, EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        shape.text().ok_or(EditError::WrongShapeKind(id, "text"))
    }

    fn geometry_of(&self, id: ShapeId) -> Result<&Geometry, EditError> {
        let shape = self.pres.shape(id).ok_or(EditError::ShapeNotFound(id))?;
        match &shape.kind {
            ShapeKind::Geometry(geometry) => Some(geometry),
            _ => None,
        }
        .ok_or(EditError::WrongShapeKind(id, "fill, outline or effects"))
    }

    /// The number for a new shape's name, one more than the slide has
    /// shapes, as PowerPoint numbers them.
    fn shape_number(&self, slide: SlideId) -> Result<usize, EditError> {
        let index = self.slide_index(slide)?;
        Ok(self.pres.slides()[index].shapes.len() + 2)
    }

    fn check_insert_index(&self, index: usize) -> Result<(), EditError> {
        if index > self.pres.slides().len() {
            return Err(EditError::InvalidIndex(index));
        }
        Ok(())
    }

    pub(crate) fn update_props(
        &mut self,
        slide: SlideId,
        f: impl FnOnce(&mut SlideProps),
    ) -> Result<(), EditError> {
        let index = self.slide_index(slide)?;
        let old = self.pres.slides()[index].props();
        let mut new = old.clone();
        f(&mut new);
        if new == old {
            return Ok(());
        }
        self.push(Step::SetSlideProps {
            slide,
            old: Box::new(old),
            new: Box::new(new),
        })
    }

    fn replace_slides(
        &mut self,
        index: usize,
        count: usize,
        inserted: Vec<Slide>,
    ) -> Result<(), EditError> {
        let removed = self.pres.slides()[index..index + count].to_vec();
        self.push(Step::ReplaceSlides {
            index,
            removed,
            inserted,
        })
    }

    fn push(&mut self, step: Step) -> Result<(), EditError> {
        self.pres.apply_step(&step)?;
        self.steps.push(step);
        Ok(())
    }
}

/// A colour as `map` has it, if it does.
fn swap(map: &HashMap<Color, Color>, color: &mut Color) {
    if let Some(next) = map.get(color) {
        *color = *next;
    }
}

/// A shape with its colours mapped through `recolor` and its fonts
/// through `fonts`: its fill and line, its text's colours and fonts, and
/// its table's cells. Text on a filled shape or in a table keeps to its
/// slot's colour; text over the slide follows the themes' text colours.
fn recolor_shape(shape: &mut Shape, recolor: &crate::Recolor, fonts: &[(String, String)]) {
    let text = |body: &mut TextBody, map: &HashMap<Color, Color>| {
        for run in body.paragraphs.iter_mut().flat_map(|p| p.runs.iter_mut()) {
            if let Some(color) = &mut run.format.color {
                swap(map, color);
            }
            for font in [&mut run.format.font, &mut run.format.font_east_asian]
                .into_iter()
                .flatten()
            {
                if let Some((_, next)) = fonts.iter().find(|(from, _)| from == font) {
                    *font = next.clone();
                }
            }
        }
    };
    for fill in shape.fills_mut() {
        fill.each_color(&mut |color| swap(&recolor.colors, color));
    }
    match &mut shape.kind {
        ShapeKind::Geometry(geometry) => {
            let filled = !geometry.fill.is_none();
            geometry
                .effects
                .each_color(&mut |color| swap(&recolor.colors, color));
            let map = if filled {
                &recolor.colors
            } else {
                &recolor.text
            };
            text(&mut geometry.text, map);
        }
        ShapeKind::Table(table) => {
            for cell in table.rows.iter_mut().flat_map(|row| row.cells.iter_mut()) {
                text(&mut cell.text, &recolor.colors);
            }
        }
        ShapeKind::Picture(_) => {}
    }
}

/// The part of a slide a placeholder is for, which a new layout keeps:
/// its title, its text or other content, or one of the footers.
fn part(kind: crate::PlaceholderKind) -> u8 {
    use crate::PlaceholderKind::*;
    match kind {
        Title | CenterTitle => 0,
        Date => 2,
        Footer => 3,
        SlideNumber => 4,
        Header => 5,
        SlideImage => 6,
        Subtitle | Body | Object | Picture | Table | Chart | Diagram | Media | ClipArt => 1,
    }
}

/// Whether a placeholder holds something: text, a picture or a table.
fn holds_something(shape: &Shape) -> bool {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => !geometry.text.is_empty(),
        ShapeKind::Picture(_) | ShapeKind::Table(_) => true,
    }
}
