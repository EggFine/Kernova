//! Letters out of the system's font files, for drawing shaped text where no
//! window and no PDF draws it: their outlines, and the pictures and layers
//! of emoji. The `fonts` feature turns it on.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas, Paint, Stroke};
use crate::color::Rgba;
use crate::path::{Path, Rect, Segment};
use crate::raster;
use fontdb::{Database, Family, ID, Query, Style, Weight};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RasterImageFormat, colr};

/// How far synthetic italic leans: the tangent of about 12 degrees.
pub const SLANT: f32 = 0.21;
/// How much synthetic bold adds around letters, as a share of their size.
pub const EMBOLDEN: f32 = 0.035;
/// The most letters kept ready.
const KEPT_LETTERS: usize = 20_000;

/// The system's font files, and the letters read from them.
pub struct FontFiles {
    fonts: Database,
    chosen: Mutex<HashMap<(String, u16, bool), Option<Chosen>>>,
    letters: Mutex<HashMap<(ID, u16), Arc<Letter>>>,
    /// Faces found by the letters they gave.
    recognized: Mutex<HashMap<(char, u16), Option<ID>>>,
}

/// Fonts for what few others have, tried first when a letter's font is not
/// known by name.
const RARE: [&str; 12] = [
    "Segoe UI Emoji",
    "Segoe UI Symbol",
    "Apple Color Emoji",
    "Noto Color Emoji",
    "DejaVu Sans",
    "Microsoft YaHei",
    "PingFang SC",
    "Noto Sans CJK SC",
    "WenQuanYi Zen Hei",
    "Segoe UI",
    "SimSun-ExtB",
    "Noto Sans Symbols2",
];

/// The face that stands for a font, and what it lacks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chosen {
    pub face: ID,
    /// Bold was asked for and the file is not: letters are drawn thicker.
    pub embolden: bool,
    /// Italic was asked for and the file is not: letters are slanted.
    pub slant: bool,
}

/// A letter one unit high, with its baseline starting at the origin and y
/// going down.
enum Letter {
    Outline(Path),
    /// An emoji that is a picture.
    Picture(Arc<Bitmap>, Rect),
    /// An emoji that is shapes over each other.
    Layers(Vec<Layer>),
}

enum Layer {
    /// Clipped to paths one inside the other.
    Fill(Vec<Path>, Paint),
    /// In the text's own colour.
    Ink(Path),
}

/// A letter to draw: its number in its font, and where its baseline starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub glyph: u16,
    pub x: f32,
    pub y: f32,
}

impl FontFiles {
    /// The fonts of this computer, listed on first use, which takes a
    /// moment.
    pub fn system() -> &'static FontFiles {
        static FILES: OnceLock<FontFiles> = OnceLock::new();
        FILES.get_or_init(|| {
            let mut fonts = Database::new();
            fonts.load_system_fonts();
            FontFiles {
                fonts,
                chosen: Mutex::default(),
                letters: Mutex::default(),
                recognized: Mutex::default(),
            }
        })
    }

    pub fn database(&self) -> &Database {
        &self.fonts
    }

    /// The face for a family at a weight, 400 for regular and 700 for bold.
    pub fn find(&self, family: &str, weight: u16, italic: bool) -> Option<Chosen> {
        let key = (family.to_owned(), weight, italic);
        let mut chosen = self.chosen.lock().ok()?;
        *chosen.entry(key).or_insert_with(|| {
            let face = self.fonts.query(&Query {
                families: &[Family::Name(family)],
                weight: Weight(weight),
                style: if italic { Style::Italic } else { Style::Normal },
                ..Query::default()
            })?;
            self.styled(face, weight, italic)
        })
    }

    fn styled(&self, face: ID, weight: u16, italic: bool) -> Option<Chosen> {
        let info = self.fonts.face(face)?;
        Some(Chosen {
            face,
            embolden: weight >= 600 && info.weight.0 < 600,
            slant: italic && info.style == Style::Normal,
        })
    }

    /// The face that gives these letters these glyphs: for text a window
    /// took from a font it does not name, as it does for emoji.
    pub fn recognize(&self, letters: &[(char, u16)], weight: u16, italic: bool) -> Option<Chosen> {
        let first = *letters.first()?;
        let mut recognized = self.recognized.lock().ok()?;
        let face = *recognized.entry(first).or_insert_with(|| {
            let gives = |face: &ID| {
                self.with(*face, |face| {
                    letters
                        .iter()
                        .all(|(letter, glyph)| face.glyph_index(*letter) == Some(GlyphId(*glyph)))
                }) == Some(true)
            };
            let likely = RARE.iter().filter_map(|family| {
                self.fonts.query(&Query {
                    families: &[Family::Name(family)],
                    ..Query::default()
                })
            });
            let all = self.fonts.faces().map(|info| info.id);
            likely.chain(all).find(gives)
        });
        self.styled(face?, weight, italic)
    }

    /// Reads from a face's file.
    pub(crate) fn with<T>(&self, face: ID, read: impl FnOnce(&Face) -> T) -> Option<T> {
        self.fonts
            .with_face_data(face, |data, index| {
                Face::parse(data, index).ok().map(|face| read(&face))
            })
            .flatten()
    }

    fn letter(&self, face: ID, glyph: u16) -> Option<Arc<Letter>> {
        let key = (face, glyph);
        if let Some(letter) = self.letters.lock().ok()?.get(&key) {
            return Some(letter.clone());
        }
        let letter = Arc::new(self.with(face, |face| read(face, GlyphId(glyph)))?);
        let mut letters = self.letters.lock().ok()?;
        if letters.len() >= KEPT_LETTERS {
            letters.clear();
        }
        letters.insert(key, letter.clone());
        Some(letter)
    }

    /// Draws letters of one font, `size` points large, in one colour.
    pub fn draw(
        &self,
        canvas: &mut dyn Canvas,
        font: Chosen,
        size: f32,
        color: Rgba,
        letters: impl IntoIterator<Item = Placed>,
    ) {
        let lean = if font.slant { SLANT } else { 0.0 };
        let mut together = Path::new();
        for placed in letters {
            let Some(letter) = self.letter(font.face, placed.glyph) else {
                continue;
            };
            let place = Affine([size, 0.0, -lean * size, size, placed.x, placed.y]);
            match &*letter {
                Letter::Outline(path) => {
                    together.extend(&path.transformed(place));
                }
                Letter::Picture(bitmap, at) => {
                    canvas.push_transform(place);
                    canvas.bitmap(bitmap, *at);
                    canvas.pop();
                }
                Letter::Layers(layers) => {
                    canvas.push_transform(place);
                    for layer in layers {
                        match layer {
                            Layer::Ink(path) => canvas.letters(path, &color.into()),
                            Layer::Fill(paths, paint) => {
                                let Some((last, outer)) = paths.split_last() else {
                                    continue;
                                };
                                for path in outer {
                                    canvas.push_clip(path);
                                }
                                canvas.letters(last, paint);
                                for _ in outer {
                                    canvas.pop();
                                }
                            }
                        }
                    }
                    canvas.pop();
                }
            }
        }
        if together.is_empty() {
            return;
        }
        canvas.letters(&together, &color.into());
        if font.embolden {
            canvas.stroke(&together, &Stroke::new(size * EMBOLDEN), &color.into());
        }
    }
}

fn read(face: &Face, glyph: GlyphId) -> Letter {
    let em = f32::from(face.units_per_em().max(1));
    if face.is_color_glyph(glyph) {
        let mut painter = Painter {
            face,
            path: Path::new(),
            places: vec![Affine::scale(1.0 / em, -1.0 / em)],
            clips: Vec::new(),
            layers: Vec::new(),
        };
        // A colour no font has, for telling the text's own colour apart.
        let ink = ttf_parser::RgbaColor::new(1, 2, 3, 254);
        if face
            .paint_color_glyph(glyph, 0, ink, &mut painter)
            .is_some()
            && !painter.layers.is_empty()
        {
            return Letter::Layers(painter.layers);
        }
    }
    if let Some(image) = face.glyph_raster_image(glyph, u16::MAX)
        && image.format == RasterImageFormat::PNG
        && let Some(bitmap) = raster::read_png(image.data)
    {
        let scale = 1.0 / f32::from(image.pixels_per_em.max(1));
        let (width, height) = (f32::from(image.width), f32::from(image.height));
        let at = Rect::new(
            f32::from(image.x) * scale,
            -(f32::from(image.y) + height) * scale,
            width * scale,
            height * scale,
        );
        return Letter::Picture(Arc::new(bitmap), at);
    }
    let mut builder = Builder::default();
    face.outline_glyph(glyph, &mut builder);
    let upright = Affine::scale(1.0 / em, -1.0 / em);
    Letter::Outline(builder.path.transformed(upright))
}

#[derive(Default)]
pub(crate) struct Builder {
    pub(crate) path: Path,
    at: (f32, f32),
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.segments.push(Segment::MoveTo(x, y));
        self.at = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.segments.push(Segment::LineTo(x, y));
        self.at = (x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let toward = |from: f32, to: f32| from + (to - from) * 2.0 / 3.0;
        self.curve_to(
            toward(self.at.0, cx),
            toward(self.at.1, cy),
            toward(x, cx),
            toward(y, cy),
            x,
            y,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path
            .segments
            .push(Segment::CubicTo(x1, y1, x2, y2, x, y));
        self.at = (x, y);
    }

    fn close(&mut self) {
        self.path.segments.push(Segment::Close);
    }
}

fn color(color: ttf_parser::RgbaColor) -> Rgba {
    Rgba {
        r: color.red,
        g: color.green,
        b: color.blue,
        a: color.alpha,
    }
}

fn sorted(stops: impl Iterator<Item = colr::ColorStop>) -> Vec<(f32, Rgba)> {
    let mut stops: Vec<(f32, Rgba)> = stops
        .map(|stop| (stop.stop_offset, color(stop.color)))
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops
}

/// Takes down the layers of an emoji.
struct Painter<'a> {
    face: &'a Face<'a>,
    path: Path,
    places: Vec<Affine>,
    clips: Vec<Path>,
    layers: Vec<Layer>,
}

impl Painter<'_> {
    fn place(&self) -> Affine {
        self.places.last().copied().unwrap_or_default()
    }
}

impl<'a> colr::Painter<'a> for Painter<'a> {
    fn outline_glyph(&mut self, glyph: GlyphId) {
        let mut builder = Builder::default();
        self.face.outline_glyph(glyph, &mut builder);
        self.path = builder.path.transformed(self.place());
    }

    fn paint(&mut self, paint: colr::Paint<'a>) {
        let place = self.place();
        // Glyphs without a path of their own fill what they are clipped to.
        let mut paths = self.clips.clone();
        if !self.path.is_empty() {
            paths.push(std::mem::take(&mut self.path));
        }
        let paint = match paint {
            colr::Paint::Solid(solid) if (solid.red, solid.green, solid.blue) == (1, 2, 3) => {
                if let Some(path) = paths.pop() {
                    self.layers.push(Layer::Ink(path));
                }
                return;
            }
            colr::Paint::Solid(solid) => Paint::Solid(color(solid)),
            colr::Paint::LinearGradient(line) => {
                // The colours run at right angles to the line from the
                // first point to the third.
                let (dx, dy) = (line.x1 - line.x0, line.y1 - line.y0);
                let (sx, sy) = (line.x2 - line.x0, line.y2 - line.y0);
                let (nx, ny) = (sy, -sx);
                let share = (dx * nx + dy * ny) / (nx * nx + ny * ny).max(1e-6);
                let to = (line.x0 + nx * share, line.y0 + ny * share);
                Paint::Linear {
                    from: place.apply(line.x0, line.y0),
                    to: place.apply(to.0, to.1),
                    stops: sorted(line.stops(0, self.face.variation_coordinates())),
                }
            }
            colr::Paint::RadialGradient(circle) => Paint::Radial {
                center: place.apply(circle.x1, circle.y1),
                radius: circle.r1 * place.uniform_scale(),
                stops: sorted(circle.stops(0, self.face.variation_coordinates())),
            },
            colr::Paint::SweepGradient(sweep) => {
                let stops = sorted(sweep.stops(0, self.face.variation_coordinates()));
                let Some((_, middle)) = stops.get(stops.len() / 2) else {
                    return;
                };
                Paint::Solid(*middle)
            }
        };
        self.layers.push(Layer::Fill(paths, paint));
    }

    fn push_clip(&mut self) {
        self.clips.push(std::mem::take(&mut self.path));
    }

    fn push_clip_box(&mut self, at: colr::ClipBox) {
        let bounds = Rect::new(at.x_min, at.y_min, at.x_max - at.x_min, at.y_max - at.y_min);
        self.clips
            .push(Path::rect(bounds).transformed(self.place()));
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, _: colr::CompositeMode) {}

    fn pop_layer(&mut self) {}

    fn push_transform(&mut self, t: ttf_parser::Transform) {
        let own = Affine([t.a, t.b, t.c, t.d, t.e, t.f]);
        self.places.push(self.place().then(own));
    }

    fn pop_transform(&mut self) {
        if self.places.len() > 1 {
            self.places.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::RasterCanvas;

    /// Any font this computer has for Latin letters.
    fn some_font() -> Option<(Chosen, u16)> {
        let files = FontFiles::system();
        files.database().faces().find_map(|info| {
            let glyph = files.with(info.id, |face| {
                let glyph = face.glyph_index('H')?;
                face.glyph_bounding_box(glyph).map(|_| glyph.0)
            })??;
            let font = Chosen {
                face: info.id,
                embolden: false,
                slant: false,
            };
            Some((font, glyph))
        })
    }

    #[test]
    fn letters_stand_on_their_baseline() {
        let Some((font, glyph)) = some_font() else {
            return;
        };
        let ink = |font: Chosen| {
            let mut canvas = RasterCanvas::new(60, 60, Affine::translate(0.0, 0.0)).unwrap();
            let placed = Placed {
                glyph,
                x: 10.0,
                y: 40.0,
            };
            FontFiles::system().draw(&mut canvas, font, 32.0, Rgba::BLACK, [placed]);
            let bitmap = canvas.finish().unwrap();
            let dots = bitmap.dots().as_chunks::<4>().0.to_vec();
            let rows: Vec<bool> = dots
                .chunks(60)
                .map(|row| row.iter().any(|dot| dot[3] > 128))
                .collect();
            let sum: u32 = dots.iter().map(|dot| u32::from(dot[3])).sum();
            (rows, sum)
        };
        let (rows, plain) = ink(font);
        assert!(rows[30] && !rows[42] && !rows[2]);
        let (_, bold) = ink(Chosen {
            embolden: true,
            ..font
        });
        assert!(bold > plain);
    }
}
