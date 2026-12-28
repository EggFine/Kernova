//! The presentation: its slides, its pictures and its size.

use crate::shape::{Shape, ShapeKind};
use crate::slide::Slide;
use crate::{EditError, FileOrigin, ShapeId, SlideId, Theme};
use kernova_document::{ImageData, ImageId, Metadata, SourceFile};
use kernova_drawing::style::Fill;
use kernova_shapes::{Frame, image_of};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// EMU in an inch.
pub const EMU_PER_INCH: i64 = 914_400;
/// EMU in a point.
pub const EMU_PER_POINT: i64 = 12_700;
/// EMU in a pixel at 96 pixels to the inch.
pub const EMU_PER_PIXEL: i64 = 9_525;
/// The shortest side a slide may have, in EMU: one inch.
pub const MIN_SLIDE_SIDE: i64 = 914_400;
/// The longest side a slide may have, in EMU: 56 inches.
pub const MAX_SLIDE_SIDE: i64 = 51_206_400;

/// The size of every slide, in EMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SlideSize {
    pub width: i64,
    pub height: i64,
}

impl Default for SlideSize {
    /// PowerPoint's widescreen 16:9 slide, 13.333 by 7.5 inches.
    fn default() -> Self {
        SlideSize::WIDESCREEN
    }
}

impl SlideSize {
    /// 16:9, 13.333 by 7.5 inches, PowerPoint's default.
    pub const WIDESCREEN: SlideSize = SlideSize {
        width: 12_192_000,
        height: 6_858_000,
    };
    /// 4:3, 10 by 7.5 inches, PowerPoint's default before 2013.
    pub const STANDARD: SlideSize = SlideSize {
        width: 9_144_000,
        height: 6_858_000,
    };

    pub fn is_valid(self) -> bool {
        let side = |v: i64| (MIN_SLIDE_SIDE..=MAX_SLIDE_SIDE).contains(&v);
        side(self.width) && side(self.height)
    }

    /// Clamps each side into the range a slide may have.
    pub fn clamped(self) -> SlideSize {
        SlideSize {
            width: self.width.clamp(MIN_SLIDE_SIDE, MAX_SLIDE_SIDE),
            height: self.height.clamp(MIN_SLIDE_SIDE, MAX_SLIDE_SIDE),
        }
    }

    /// A frame given for the widescreen slide, `(x, y, width, height)`,
    /// scaled to this size.
    pub fn scale_from_default(self, (x, y, width, height): (i64, i64, i64, i64)) -> Frame {
        let sx = |v: i64| scale(v, self.width, SlideSize::WIDESCREEN.width);
        let sy = |v: i64| scale(v, self.height, SlideSize::WIDESCREEN.height);
        Frame::new(sx(x), sy(y), sx(width), sy(height))
    }

    /// A frame that shows a picture of `width` by `height` EMU as large as
    /// it is, or smaller to fit the slide, centred on the slide.
    pub fn fit(self, width: i64, height: i64) -> Frame {
        let (mut width, mut height) = (width.max(1), height.max(1));
        if width > self.width || height > self.height {
            // Scale by the tighter of the two sides.
            if i128::from(width) * i128::from(self.height)
                >= i128::from(height) * i128::from(self.width)
            {
                height = scale(height, self.width, width).max(1);
                width = self.width;
            } else {
                width = scale(width, self.height, height).max(1);
                height = self.height;
            }
        }
        Frame::new(
            (self.width - width) / 2,
            (self.height - height) / 2,
            width,
            height,
        )
    }
}

/// `value * numerator / denominator`, rounded, without overflow. A
/// denominator that is not positive leaves the value as it is.
fn scale(value: i64, numerator: i64, denominator: i64) -> i64 {
    if denominator <= 0 {
        return value;
    }
    let product = i128::from(value).saturating_mul(i128::from(numerator));
    let half = i128::from(denominator) / 2;
    let rounded = if product >= 0 {
        product.saturating_add(half) / i128::from(denominator)
    } else {
        product.saturating_sub(half) / i128::from(denominator)
    };
    rounded.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// A slide's title, for an outline of the presentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineEntry {
    pub slide: SlideId,
    /// The slide's place, from 0.
    pub index: usize,
    /// The title's text, if the slide has a title that is not empty.
    pub title: Option<String>,
    pub hidden: bool,
}

/// A Kernova presentation.
///
/// Read it through the accessors and change it through
/// [`Presentation::edit`]. Slide ids and shape ids are unique within it,
/// and every picture shape's data is in [`Presentation::images`]. A
/// presentation may have no slides, as PowerPoint allows.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "PresentationData")]
pub struct Presentation {
    meta: Metadata,
    slide_size: SlideSize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(skip_serializing_if = "Theme::is_default")]
    theme: Theme,
    slides: Vec<Slide>,
    #[serde(skip)]
    next_slide_id: u64,
    #[serde(skip)]
    next_shape_id: u64,
    #[serde(skip)]
    source: Option<SourceFile>,
}

impl PartialEq for Presentation {
    fn eq(&self, other: &Self) -> bool {
        self.meta == other.meta
            && self.slide_size == other.slide_size
            && self.images == other.images
            && self.theme == other.theme
            && self.slides == other.slides
    }
}

impl Default for Presentation {
    fn default() -> Self {
        Presentation::new()
    }
}

impl Presentation {
    /// A presentation with no slides and the widescreen slide size.
    pub fn new() -> Self {
        Presentation::builder().build()
    }

    /// Starts building a presentation from imported or generated content.
    pub fn builder() -> PresentationBuilder {
        PresentationBuilder::default()
    }

    pub fn meta(&self) -> &Metadata {
        &self.meta
    }

    /// The PowerPoint file the presentation was opened from, which saving
    /// as one changes rather than writing a new one: it holds more than the
    /// presentation does. Slides and shapes say which of its they are: see
    /// [`Slide::origin`].
    pub fn source(&self) -> Option<&SourceFile> {
        self.source.as_ref()
    }

    /// Gives a presentation from one of Kernova's own files the PowerPoint
    /// file that was kept beside it. `slides` and `shapes` pair ids of the
    /// presentation with the numbers slides and shapes have in the file.
    pub fn restore_source(
        &mut self,
        source: SourceFile,
        slides: &HashMap<SlideId, u64>,
        shapes: &HashMap<ShapeId, u64>,
    ) {
        for slide in &mut self.slides {
            if let Some(id) = slides.get(&slide.id) {
                slide.origin = FileOrigin::new(source.clone(), *id);
            }
            for shape in &mut slide.shapes {
                if let Some(id) = shapes.get(&shape.id) {
                    shape.origin = FileOrigin::new(source.clone(), *id);
                }
            }
        }
        self.source = Some(source);
    }

    pub fn slide_size(&self) -> SlideSize {
        self.slide_size
    }

    /// The theme: the colours and fonts text, tables and new shapes take,
    /// and the background of slides without their own.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// What a slide shows behind its shapes: its own background, or the
    /// theme's.
    pub fn background_of(&self, slide: &Slide) -> Fill {
        slide
            .background
            .clone()
            .unwrap_or_else(|| self.theme.slide_background())
    }

    pub fn slides(&self) -> &[Slide] {
        &self.slides
    }

    pub fn slide(&self, id: SlideId) -> Option<&Slide> {
        self.slides.iter().find(|slide| slide.id == id)
    }

    /// The slide's place, from 0.
    pub fn slide_index(&self, id: SlideId) -> Option<usize> {
        self.slides.iter().position(|slide| slide.id == id)
    }

    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        let (slide, shape) = self.shape_location(id)?;
        Some(&self.slides[slide].shapes[shape])
    }

    /// The slide a shape is on.
    pub fn slide_of(&self, id: ShapeId) -> Option<&Slide> {
        let (slide, _) = self.shape_location(id)?;
        Some(&self.slides[slide])
    }

    /// The index of the slide a shape is on and of the shape in it.
    pub fn shape_location(&self, id: ShapeId) -> Option<(usize, usize)> {
        self.slides.iter().enumerate().find_map(|(index, slide)| {
            slide
                .shape_index(id)
                .map(|shape_index| (index, shape_index))
        })
    }

    /// The pictures the presentation holds, which picture shapes show.
    pub fn images(&self) -> &BTreeMap<ImageId, ImageData> {
        &self.images
    }

    /// Puts back a picture's bytes, which a presentation's JSON leaves out,
    /// after reading it from a file.
    pub fn set_image_bytes(&mut self, id: ImageId, bytes: impl Into<std::sync::Arc<[u8]>>) {
        if let Some(image) = self.images.get_mut(&id) {
            image.bytes = bytes.into();
        }
    }

    pub fn image(&self, id: ImageId) -> Option<&ImageData> {
        self.images.get(&id)
    }

    /// The pictures some shape shows, which are the ones worth saving.
    pub fn referenced_images(&self) -> BTreeSet<ImageId> {
        let backgrounds = self
            .slides
            .iter()
            .filter_map(|slide| slide.background.as_ref())
            .chain(self.theme.background.as_ref())
            .filter_map(image_of);
        self.shapes()
            .flat_map(|(_, shape)| shape.images())
            .chain(backgrounds)
            .collect()
    }

    /// The presentation without the pictures no shape shows, which edits
    /// may leave behind: what a file should hold.
    pub fn without_unused(&self) -> Presentation {
        let used = self.referenced_images();
        let mut presentation = self.clone();
        presentation.images.retain(|id, _| used.contains(id));
        presentation
    }

    /// Every shape with the slide it is on, slide by slide from back to
    /// front.
    pub fn shapes(&self) -> impl Iterator<Item = (&Slide, &Shape)> {
        self.slides
            .iter()
            .flat_map(|slide| slide.shapes.iter().map(move |shape| (slide, shape)))
    }

    /// The title of each slide, in order.
    pub fn outline(&self) -> Vec<OutlineEntry> {
        self.slides
            .iter()
            .enumerate()
            .map(|(index, slide)| OutlineEntry {
                slide: slide.id,
                index,
                title: slide.title(),
                hidden: slide.hidden,
            })
            .collect()
    }

    /// All the text of every slide, as [`Slide::plain_text`] gives it,
    /// slides separated by a line holding a form feed (`'\u{c}'`).
    pub fn plain_text(&self) -> String {
        let texts: Vec<String> = self.slides.iter().map(Slide::plain_text).collect();
        texts.join("\n\u{c}\n")
    }

    pub(crate) fn slides_mut(&mut self) -> &mut Vec<Slide> {
        &mut self.slides
    }

    pub(crate) fn set_meta_raw(&mut self, meta: Metadata) {
        self.meta = meta;
    }

    pub(crate) fn theme_mut(&mut self) -> &mut Theme {
        &mut self.theme
    }

    pub(crate) fn set_theme_raw(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub(crate) fn set_slide_size_raw(&mut self, size: SlideSize) {
        self.slide_size = size;
    }

    pub(crate) fn set_image_raw(&mut self, id: ImageId, image: Option<ImageData>) {
        match image {
            Some(image) => {
                self.images.insert(id, image);
            }
            None => {
                self.images.remove(&id);
            }
        }
    }

    /// An empty presentation that gives out the ids this one would.
    pub(crate) fn numbered_alike(&self) -> Presentation {
        Presentation {
            next_slide_id: self.next_slide_id,
            next_shape_id: self.next_shape_id,
            ..Presentation::new()
        }
    }

    pub(crate) fn alloc_slide_id(&mut self) -> SlideId {
        let id = SlideId(self.next_slide_id);
        self.next_slide_id += 1;
        id
    }

    pub(crate) fn alloc_shape_id(&mut self) -> ShapeId {
        let id = ShapeId(self.next_shape_id);
        self.next_shape_id += 1;
        id
    }

    /// Leaves out ids, as if someone else had given them.
    #[cfg(test)]
    pub(crate) fn skip_ids(&mut self, count: u64) {
        self.next_slide_id += count;
        self.next_shape_id += count;
    }

    pub(crate) fn next_image_id(&self) -> ImageId {
        ImageId(self.images.keys().next_back().map_or(1, |id| id.0 + 1))
    }

    /// Keeps the id counters ahead of ids a step brought back, as a redo
    /// does.
    pub(crate) fn note_slide(&mut self, slide: &Slide) {
        self.next_slide_id = self.next_slide_id.max(slide.id.0 + 1);
        for shape in &slide.shapes {
            self.note_shape(shape);
        }
    }

    pub(crate) fn note_shape(&mut self, shape: &Shape) {
        self.next_shape_id = self.next_shape_id.max(shape.id.0 + 1);
    }

    /// Checks a shape as an edit leaves it: its own content, and that its
    /// picture's data exists.
    pub(crate) fn check_shape(&self, shape: &Shape) -> Result<(), EditError> {
        shape.check()?;
        let mut images = shape.images().into_iter();
        match images.find(|image| !self.images.contains_key(image)) {
            Some(missing) => Err(EditError::UnknownImage(missing)),
            None => Ok(()),
        }
    }

    pub(crate) fn check_slide(&self, slide: &Slide) -> Result<(), EditError> {
        slide.check()?;
        self.check_background(slide.background.as_ref())?;
        slide
            .shapes
            .iter()
            .try_for_each(|shape| self.check_shape(shape))
    }

    /// Checks that a background's picture exists.
    pub(crate) fn check_background(&self, background: Option<&Fill>) -> Result<(), EditError> {
        match background.and_then(image_of) {
            Some(image) if !self.images.contains_key(&image) => Err(EditError::UnknownImage(image)),
            _ => Ok(()),
        }
    }

    /// Checks a theme as an edit leaves it.
    pub(crate) fn check_theme(&self, theme: &Theme) -> Result<(), EditError> {
        theme.check()?;
        self.check_background(theme.background.as_ref())
    }

    /// Checks every invariant: unique ids, valid content, existing
    /// pictures.
    pub(crate) fn check(&self) -> Result<(), String> {
        if !self.slide_size.is_valid() {
            return Err(EditError::InvalidSlideSize.to_string());
        }
        self.check_theme(&self.theme)
            .map_err(|error| error.to_string())?;
        let mut slides = HashSet::new();
        let mut shapes = HashSet::new();
        for slide in &self.slides {
            if !slides.insert(slide.id) {
                return Err(format!("slide id {} is used more than once", slide.id));
            }
            for shape in &slide.shapes {
                if !shapes.insert(shape.id) {
                    return Err(format!("shape id {} is used more than once", shape.id));
                }
            }
            self.check_slide(slide).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn recount(&mut self) {
        self.next_slide_id = self.slides.iter().map(|s| s.id.0).max().unwrap_or(0) + 1;
        self.next_shape_id = self
            .shapes()
            .map(|(_, shape)| shape.id.0)
            .max()
            .unwrap_or(0)
            + 1;
    }
}

/// Builds a presentation from imported or generated content.
///
/// [`PresentationBuilder::build`] numbers the slides and shapes afresh,
/// from 1 in order, whatever ids they came with, and repairs what an edit
/// would refuse: content is put in canonical form, values out of range are
/// clamped, unknown geometries become rectangles, broken table spans are
/// taken apart and pictures whose data is missing are dropped.
#[derive(Clone, Debug, Default)]
pub struct PresentationBuilder {
    pub meta: Metadata,
    pub slide_size: SlideSize,
    pub images: BTreeMap<ImageId, ImageData>,
    pub theme: Theme,
    pub slides: Vec<Slide>,
    /// See [`Presentation::source`].
    pub source: Option<SourceFile>,
}

impl PresentationBuilder {
    /// Adds a picture and returns its id.
    pub fn add_image(&mut self, image: ImageData) -> ImageId {
        let id = ImageId(self.images.keys().next_back().map_or(1, |id| id.0 + 1));
        self.images.insert(id, image);
        id
    }

    pub fn push(&mut self, slide: Slide) -> &mut Self {
        self.slides.push(slide);
        self
    }

    pub fn build(self) -> Presentation {
        let mut next_shape = 1;
        let mut slides = self.slides;
        let images = &self.images;
        let missing = |background: &Option<Fill>| {
            background
                .as_ref()
                .and_then(image_of)
                .is_some_and(|image| !images.contains_key(&image))
        };
        let mut theme = self.theme;
        theme.repair();
        if missing(&theme.background) {
            theme.background = None;
        }
        for (number, slide) in (1..).zip(&mut slides) {
            slide.id = SlideId(number);
            slide.normalize();
            if missing(&slide.background) {
                slide.background = None;
            }
            slide.shapes.retain(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => self.images.contains_key(&picture.image),
                _ => true,
            });
            let ids = slide
                .shapes
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id, ShapeId(next_shape + i as u64)))
                .collect();
            slide.remap_connectors(&ids);
            for shape in &mut slide.shapes {
                shape.id = ShapeId(next_shape);
                next_shape += 1;
                shape.repair();
                for fill in shape.fills_mut() {
                    if image_of(fill).is_some_and(|image| !images.contains_key(&image)) {
                        *fill = Fill::None;
                    }
                }
            }
        }
        let mut presentation = Presentation {
            meta: self.meta,
            slide_size: self.slide_size.clamped(),
            images: self.images,
            theme,
            slides,
            next_slide_id: 1,
            next_shape_id: 1,
            source: self.source,
        };
        presentation.recount();
        presentation.resolve_colors();
        debug_assert_eq!(presentation.check(), Ok(()));
        presentation
    }
}

/// The serialized form of a presentation, checked before it becomes one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresentationData {
    #[serde(default)]
    meta: Metadata,
    #[serde(default)]
    slide_size: SlideSize,
    #[serde(default)]
    images: BTreeMap<ImageId, ImageData>,
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    slides: Vec<Slide>,
}

impl TryFrom<PresentationData> for Presentation {
    type Error = String;

    fn try_from(data: PresentationData) -> Result<Self, Self::Error> {
        let mut presentation = Presentation {
            meta: data.meta,
            slide_size: data.slide_size,
            images: data.images,
            theme: data.theme,
            slides: data.slides,
            next_slide_id: 1,
            next_shape_id: 1,
            source: None,
        };
        for slide in &mut presentation.slides {
            slide.normalize();
        }
        presentation.check()?;
        presentation.recount();
        presentation.resolve_colors();
        Ok(presentation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_rounds() {
        assert_eq!(scale(10, 1, 3), 3);
        assert_eq!(scale(11, 1, 2), 6);
        assert_eq!(scale(-11, 1, 2), -6);
        assert_eq!(scale(i64::MAX, 2, 1), i64::MAX);
        let frame = SlideSize::STANDARD.scale_from_default((12_192_000, 0, 6_096_000, 6_858_000));
        assert_eq!(
            (frame.x, frame.width, frame.height),
            (9_144_000, 4_572_000, 6_858_000)
        );
    }

    #[test]
    fn pictures_fit_the_slide() {
        let size = SlideSize::WIDESCREEN;
        let frame = size.fit(1_000_000, 500_000);
        assert_eq!(frame, Frame::new(5_596_000, 3_179_000, 1_000_000, 500_000));
        // Too wide: scaled to the slide's width.
        let frame = size.fit(24_384_000, 1_000_000);
        assert_eq!((frame.width, frame.height), (12_192_000, 500_000));
        // Too tall: scaled to its height.
        let frame = size.fit(1_000_000, 13_716_000);
        assert_eq!(
            (frame.width, frame.height, frame.y),
            (500_000, 6_858_000, 0)
        );
    }

    #[test]
    fn slide_sizes() {
        assert!(SlideSize::default().is_valid());
        assert!(SlideSize::STANDARD.is_valid());
        let tiny = SlideSize {
            width: 10,
            height: i64::MAX,
        };
        assert!(!tiny.is_valid());
        assert!(tiny.clamped().is_valid());
    }
}
