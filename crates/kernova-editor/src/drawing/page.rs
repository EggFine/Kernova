//! A slide as one picture, for what needs the whole of it at once: slide
//! transitions, pictures of slides, frames of a video.
//!
//! Laying a slide out needs the window's text system and is quick; drawing
//! it is not. So [`SlideDrawing::new`] takes the slide down on the main
//! thread, and [`SlideDrawing::draw`] draws it on any other, reading the
//! slide's pictures there too:
//!
//! ```ignore
//! let size = (bounds.size, window.scale_factor());
//! let (texts, svg) = (window.text_system(), cx.svg_renderer());
//! let drawing = SlideDrawing::new(&presentation, index, size, &fonts, &pictures, texts, svg);
//! let image = cx.background_executor().spawn(async move { drawing?.draw() });
//! ```

use super::faces::face_of;
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::shape_draw::ShapeCanvas;
use crate::slide_draw::SlidePainter;
use crate::slide_view::{SlidePictures, slide_points};
use crate::text_box::TextBox;
use gpui_kit::{
    Image, Pixels, RenderImage, ShapedLine, Size, SvgRenderer, TextRun, WindowTextSystem,
};
use kernova_drawing::canvas::{Bitmap, Canvas};
use kernova_drawing::letters::{FontFiles, Placed};
use kernova_drawing::raster::RasterCanvas;
use kernova_drawing::{Affine, LatePicture, Path, PictureCache, Recording, Rect, Rgba};
use kernova_slides::{ImageId, Presentation};
use std::sync::{Arc, Mutex};

/// A slide taken down, ready to be drawn into a picture on any thread.
pub struct SlideDrawing {
    recording: Recording,
    /// Dots of the picture, and how many a point has across and down.
    dots: (u32, u32),
    scale: (f32, f32),
}

impl SlideDrawing {
    /// Takes down the slide at `index` as [`crate::slide_view::paint_slide`]
    /// draws it `size` large in a window whose pixels have `device` of the
    /// screen's dots: the picture has one dot for each of them.
    pub fn new(
        presentation: &Presentation,
        index: usize,
        (size, device): (Size<Pixels>, f32),
        fonts: &FontBook,
        pictures: &SlidePictures,
        text_system: &WindowTextSystem,
        svg: SvgRenderer,
    ) -> Option<Self> {
        let slide = presentation.slides().get(index)?;
        let (width, height) = slide_points(presentation);
        let (wide, high) = (
            f32::from(size.width) * device,
            f32::from(size.height) * device,
        );
        if !(width > 0.0 && height > 0.0 && wide >= 1.0 && high >= 1.0) {
            return None;
        }
        let kept = PictureCache::default();
        let painter = SlidePainter {
            presentation,
            fonts,
            text_system,
            moved: None,
            prompts: false,
            editing: None,
            kept: Some(&kept),
        };
        let mut canvas = SlideRecorder {
            recording: Recording::new(wide / width),
            // Laid out as on the screen, or lines could break elsewhere.
            text_scale: f32::from(size.width) / width / PX_PER_PT,
            text_system,
            pictures,
            svg,
        };
        painter.slide(&mut canvas, slide, index + 1, (width, height));
        Some(SlideDrawing {
            recording: canvas.recording,
            dots: (wide.round() as u32, high.round() as u32),
            scale: (wide / width, high / height),
        })
    }

    /// Draws the slide. This takes some milliseconds, and the first time
    /// longer: leave it to another thread.
    pub fn draw(&self) -> Option<SlideImage> {
        let place = Affine::scale(self.scale.0, self.scale.1);
        let mut canvas = RasterCanvas::new(self.dots.0, self.dots.1, place)?.as_on_screen();
        // Slides are opaque, whatever their background is.
        canvas.clear(Rgba::WHITE);
        self.recording.draw(&mut canvas);
        let bitmap = canvas.finish()?;
        Some(SlideImage {
            image: render_image(&bitmap)?,
            bitmap: Arc::new(bitmap),
        })
    }
}

/// A slide as a picture.
#[derive(Clone)]
pub struct SlideImage {
    /// To paint with `Window::paint_image` or show in an `img`. Painted in
    /// strips or squares, each with the whole picture's bounds moved, it
    /// turns, folds and scatters.
    pub image: Arc<RenderImage>,
    /// Its dots, to work with or to save.
    pub bitmap: Arc<Bitmap>,
}

impl SlideImage {
    /// The slide as a PNG file.
    pub fn png(&self) -> Option<Vec<u8>> {
        kernova_drawing::raster::png(&self.bitmap)
    }
}

/// A bitmap as a window takes it: blue first, and colours not times alpha.
pub(crate) fn render_image(bitmap: &Bitmap) -> Option<Arc<RenderImage>> {
    let mut dots = bitmap.dots().to_vec();
    for dot in dots.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *dot;
        let straight = |channel: u8| match a {
            0 | 255 => channel,
            _ => ((u32::from(channel) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        *dot = [straight(b), straight(g), straight(r), a];
    }
    let buffer = image::RgbaImage::from_raw(bitmap.width(), bitmap.height(), dots)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// Decodes a picture's file into dots.
pub(crate) fn decoded(image: &RenderImage) -> Option<Bitmap> {
    let size = image.size(0);
    let mut dots = image.as_bytes(0)?.to_vec();
    for dot in dots.as_chunks_mut::<4>().0 {
        dot.swap(0, 2);
    }
    let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    Bitmap::from_straight(width, height, dots)
}

/// A picture of the presentation, decoded where it is first needed and
/// kept.
pub(crate) struct PictureFile {
    pub(crate) image: Arc<Image>,
    /// `Some(None)` once it is found that it cannot be read.
    dots: Mutex<Option<Option<Arc<Bitmap>>>>,
    /// The same small, for the galleries of what can be done to it.
    small: Mutex<Option<Arc<Bitmap>>>,
}

impl PictureFile {
    pub(crate) fn new(image: Image) -> Self {
        PictureFile {
            image: Arc::new(image),
            dots: Mutex::default(),
            small: Mutex::default(),
        }
    }

    /// It with as few dots as a picture `size` dots large needs, `None`
    /// until it is decoded.
    pub(crate) fn sample(&self, size: (u32, u32)) -> Option<Arc<Bitmap>> {
        let mut small = self.small.lock().ok()?;
        if small.is_none() {
            let mut sample = self.dots.lock().ok()?.clone().flatten()?;
            while sample.width() / 2 >= size.0 && sample.height() / 2 >= size.1 {
                sample = Arc::new(sample.halved());
            }
            *small = Some(sample);
        }
        small.clone()
    }

    /// Its dots, decoded if they are not here yet.
    pub(crate) fn dots(&self, decode: impl FnOnce() -> Option<Bitmap>) -> Option<Arc<Bitmap>> {
        // One thread decodes, and others wait for it.
        let mut dots = self.dots.lock().ok()?;
        dots.get_or_insert_with(|| decode().map(Arc::new)).clone()
    }
}

struct LateFile {
    file: Arc<PictureFile>,
    svg: SvgRenderer,
}

impl LatePicture for LateFile {
    fn read(&self) -> Option<Arc<Bitmap>> {
        self.file.dots(|| {
            let image = self.file.image.to_image_data(self.svg.clone()).ok()?;
            decoded(&image)
        })
    }
}

/// Takes a slide down.
struct SlideRecorder<'a> {
    recording: Recording,
    text_scale: f32,
    text_system: &'a WindowTextSystem,
    pictures: &'a SlidePictures,
    svg: SvgRenderer,
}

impl ShapeCanvas for SlideRecorder<'_> {
    fn canvas(&mut self) -> &mut dyn Canvas {
        &mut self.recording
    }

    fn text_scale(&self) -> f32 {
        self.text_scale
    }

    fn picture(&mut self, image: ImageId, shown: (f32, f32), whole: Rect, clipped: bool) {
        let Some(file) = self.pictures.file(image) else {
            return;
        };
        if clipped {
            let shown = Rect::new(0.0, 0.0, shown.0, shown.1);
            self.recording.push_clip(&Path::rect(shown));
        }
        let picture = LateFile {
            file,
            svg: self.svg.clone(),
        };
        self.recording.late_picture(Arc::new(picture), whole);
        if clipped {
            self.recording.pop();
        }
    }

    fn dots(&mut self, image: ImageId) -> Option<Arc<Bitmap>> {
        let picture = LateFile {
            file: self.pictures.file(image)?,
            svg: self.svg.clone(),
        };
        picture.read()
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        let scale = self.text_scale;
        let place = self.recording.place();
        // Windows put upright text's baselines on whole dots.
        let baseline = |own: f32| match place.is_upright() {
            true => {
                let (_, dot) = place.apply(0.0, y + own / scale);
                own + (dot.round() - dot) / place.uniform_scale() * scale
            }
            false => own,
        };
        let recording = &mut self.recording;
        write_text_box(recording, text, (x, y, scale), baseline, self.text_system);
    }
}

/// Writes laid out text as the outlines of its letters, with its box's top
/// left corner at `(x, y)`. It was laid out `scale` times larger, and
/// `baseline` moves its baselines to where they are wanted.
pub(crate) fn write_text_box(
    canvas: &mut dyn Canvas,
    text: &TextBox,
    (x, y, scale): (f32, f32, f32),
    baseline: impl Fn(f32) -> f32,
    text_system: &WindowTextSystem,
) {
    let scale = scale.max(f32::EPSILON);
    canvas.push_transform(Affine([1.0 / scale, 0.0, 0.0, 1.0 / scale, x, y]));
    let points = |pixels: Pixels| f32::from(pixels) / PX_PER_PT;
    for line in &text.lines {
        let markers = line.marker.iter().map(|(at, marker)| (*at, marker));
        for (left, piece) in markers.chain(line.fragments.iter().map(|piece| (line.x, piece))) {
            let at = (
                left + points(piece.x),
                baseline(line.baseline - points(piece.baseline_shift)),
            );
            write_shaped(canvas, &piece.shaped, &piece.runs, at, text_system);
        }
    }
    canvas.pop();
}

/// Writes shaped text whose start is at `x` and baseline at `y`, in points.
fn write_shaped(
    canvas: &mut dyn Canvas,
    shaped: &ShapedLine,
    runs: &[TextRun],
    (x, y): (f32, f32),
    text_system: &WindowTextSystem,
) {
    let points = |pixels: Pixels| f32::from(pixels) / PX_PER_PT;
    let rgba = |color: gpui_kit::Hsla| {
        let color = color.to_rgb();
        let byte = |share: f32| (share.clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgba {
            r: byte(color.r),
            g: byte(color.g),
            b: byte(color.b),
            a: byte(color.a),
        }
    };
    let (ascent, descent) = (points(shaped.ascent), points(shaped.descent));
    let files = FontFiles::system();
    let mut start = 0;
    for run in runs {
        let end = start + run.len;
        let color = rgba(run.color);
        let (from, to) = (
            x + points(shaped.x_for_index(start)),
            x + points(shaped.x_for_index(end.min(shaped.text.len()))),
        );
        let mut bar = |top: f32, height: f32, color: Rgba| {
            let bar = Rect::new(from, top, to - from, height);
            canvas.fill(&Path::rect(bar), &color.into());
        };
        if let Some(background) = run.background_color {
            bar(y - ascent, ascent + descent, rgba(background));
        }
        // Where the window draws them.
        if let Some(line) = &run.underline {
            let color = line.color.map_or(color, rgba);
            bar(y + descent * 0.618, points(line.thickness), color);
        }
        for (index, piece) in shaped.runs.iter().enumerate() {
            let mut inside = piece.glyphs.iter().map(|glyph| glyph.index);
            if !inside.any(|index| (start..end).contains(&index)) {
                continue;
            }
            let Some(mut face) = face_of(&shaped.text, shaped, index, &run.font, text_system)
            else {
                continue;
            };
            // Only Windows makes up a bold its fonts do not have.
            face.embolden &= cfg!(windows);
            let glyphs = piece
                .glyphs
                .iter()
                .filter(|glyph| (start..end).contains(&glyph.index));
            let letters = glyphs.filter_map(|glyph| {
                Some(Placed {
                    glyph: u16::try_from(glyph.id.0).ok()?,
                    x: x + points(glyph.position.x),
                    y: y + points(glyph.position.y),
                })
            });
            files.draw(canvas, face, points(shaped.font_size), color, letters);
        }
        if let Some(line) = &run.strikethrough {
            let color = line.color.map_or(color, rgba);
            let top = y - ascent * 0.25;
            let bar = Rect::new(from, top, to - from, points(line.thickness));
            canvas.fill(&Path::rect(bar), &color.into());
        }
        start = end;
    }
}
