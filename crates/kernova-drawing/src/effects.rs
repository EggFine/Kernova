//! Shadows, glows, soft edges and reflections: made as pictures on the CPU,
//! and kept for as long as the shape does not change.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas};
use crate::color::Rgba;
use crate::draw::Scene;
use crate::path::Rect;
use crate::raster::RasterCanvas;
use crate::style::{self, Corner, Effects};
use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hasher};
use std::sync::{Arc, Mutex};

/// The most dots across an effect's picture; larger shapes are made more
/// coarsely, which a blur does not show.
const MOST_ACROSS: f32 = 2400.0;

/// The furthest an effect reaches, in points: well past what Office lets
/// one choose, and near enough for the arithmetic to hold.
const FURTHEST: f32 = 1600.0;

fn points(emu: i64) -> f32 {
    style::points(emu).clamp(-FURTHEST, FURTHEST)
}

/// The pictures of effects already made.
#[derive(Default)]
pub struct EffectCache {
    made: Mutex<Made>,
}

#[derive(Default)]
struct Made {
    pictures: HashMap<u64, (Arc<Layers>, u64)>,
    clock: u64,
    dots: usize,
}

/// How many dots of effects are kept, 16 bytes of memory to four of them.
const KEPT_DOTS: usize = 48_000_000;

impl EffectCache {
    fn get(&self, key: u64, make: impl FnOnce() -> Layers) -> Arc<Layers> {
        if let Ok(mut made) = self.made.lock() {
            made.clock += 1;
            let now = made.clock;
            if let Some((layers, used)) = made.pictures.get_mut(&key) {
                *used = now;
                return layers.clone();
            }
        }
        // Made without the lock, so that other shapes need not wait.
        let layers = Arc::new(make());
        if let Ok(mut made) = self.made.lock() {
            made.dots += layers.dots();
            let now = made.clock;
            made.pictures.insert(key, (layers.clone(), now));
            while made.dots > KEPT_DOTS && made.pictures.len() > 1 {
                let oldest = made
                    .pictures
                    .iter()
                    .min_by_key(|(_, (_, used))| *used)
                    .map(|(key, _)| *key);
                if let Some((layers, _)) = oldest.and_then(|key| made.pictures.remove(&key)) {
                    made.dots -= layers.dots();
                }
            }
        }
        layers
    }
}

/// The pictures an effect makes, and where they go on the canvas: under
/// the shape, instead of it, and over it.
#[derive(Default)]
struct Layers {
    under: Vec<(Arc<Bitmap>, Rect)>,
    instead: Option<(Arc<Bitmap>, Rect)>,
    over: Vec<(Arc<Bitmap>, Rect)>,
}

impl Layers {
    fn dots(&self) -> usize {
        self.under
            .iter()
            .chain(&self.instead)
            .chain(&self.over)
            .map(|(bitmap, _)| (bitmap.width() * bitmap.height()) as usize)
            .sum()
    }
}

/// Something with effects around and in it: a shape, a group, a piece of a
/// chart.
pub struct Subject<'a> {
    /// What it covers when drawn through a transform.
    pub bounds: &'a dyn Fn(Affine) -> Option<Rect>,
    /// Draws it, in its own coordinates.
    pub draw: &'a dyn Fn(&mut dyn Canvas),
    /// A number that is the same as long as it looks the same.
    pub key: u64,
}

/// Draws a subject through `place`, which takes its own coordinates to the
/// canvas's, with its effects: what is under it (shadow, glow, reflection),
/// itself, and what is on it (inner shadow).
pub fn draw_with_effects(
    canvas: &mut dyn Canvas,
    subject: &Subject,
    place: Affine,
    effects: &Effects,
    scene: &Scene,
) {
    // The pictures are made for the subject at the canvas's origin, so that
    // moving it does not make them again.
    let [a, b, c, d, e, f] = place.0;
    let turned = Affine([a, b, c, d, 0.0, 0.0]);
    let layers = if effects.is_none() {
        Arc::default()
    } else {
        let density = canvas.density().clamp(0.05, 16.0);
        let make = || make(subject, turned, density, effects, scene);
        match scene.effects {
            Some(cache) => {
                let palette = scene.palette;
                let look = (subject.key, turned, density, effects, palette);
                cache.get(look_key(&look), make)
            }
            None => Arc::new(make()),
        }
    };
    canvas.push_transform(Affine::translate(e, f));
    for (bitmap, at) in &layers.under {
        canvas.bitmap(bitmap, *at);
    }
    match &layers.instead {
        Some((bitmap, at)) => canvas.bitmap(bitmap, *at),
        None => {
            canvas.push_transform(turned);
            (subject.draw)(canvas);
            canvas.pop();
        }
    }
    for (bitmap, at) in &layers.over {
        canvas.bitmap(bitmap, *at);
    }
    canvas.pop();
}

/// A number that is the same for things that say the same of themselves.
pub fn look_key(look: &impl std::fmt::Debug) -> u64 {
    struct Hashed(DefaultHasher);
    impl Write for Hashed {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.write(text.as_bytes());
            Ok(())
        }
    }
    let mut hashed = Hashed(DefaultHasher::new());
    let _ = write!(hashed, "{look:?}");
    hashed.0.finish()
}

/// How opaque each dot of a picture is, from 0 to 1.
struct Mask {
    width: usize,
    height: usize,
    dots: Vec<f32>,
}

impl Mask {
    fn of(bitmap: &Bitmap) -> Self {
        Mask {
            width: bitmap.width() as usize,
            height: bitmap.height() as usize,
            dots: bitmap
                .dots()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|dot| f32::from(dot[3]) / 255.0)
                .collect(),
        }
    }

    /// Blurs as a Gaussian does whose standard deviation is `sigma` dots:
    /// three averages over a box one after another.
    fn blur(&mut self, sigma: f32) {
        if sigma < 0.3 {
            return;
        }
        // Boxes whose variances add up to the Gaussian's.
        let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
        let mut low = ideal.floor() as usize;
        if low.is_multiple_of(2) {
            low -= 1;
        }
        let low_f = low as f32;
        let small = ((12.0 * sigma * sigma - 3.0 * low_f * low_f - 12.0 * low_f - 9.0)
            / (-4.0 * low_f - 4.0))
            .round();
        for pass in 0..3 {
            let size = if (pass as f32) < small { low } else { low + 2 };
            self.box_blur(size / 2);
        }
    }

    fn box_blur(&mut self, radius: usize) {
        if radius == 0 {
            return;
        }
        let share = 1.0 / (2 * radius + 1) as f32;
        // Outside the picture there is nothing.
        let mut line = Vec::new();
        for y in 0..self.height {
            let row = &mut self.dots[y * self.width..(y + 1) * self.width];
            line.clear();
            line.extend_from_slice(row);
            average(&line, radius, share, |x, value| row[x] = value);
        }
        let mut column = vec![0.0; self.height];
        for x in 0..self.width {
            for (y, value) in column.iter_mut().enumerate() {
                *value = self.dots[y * self.width + x];
            }
            let (dots, width) = (&mut self.dots, self.width);
            average(&column, radius, share, |y, value| {
                dots[y * width + x] = value;
            });
        }
    }

    /// The mask with its edge `radius` dots further out (in, when
    /// negative), round corners rounded.
    fn grow(&mut self, radius: f32) {
        if radius.abs() < 0.25 {
            return;
        }
        let inside = radius < 0.0;
        // How far every dot is from the nearest one that is solid (or
        // clear, when shrinking), by Felzenszwalb and Huttenlocher's
        // transform; a dot half covered is half a dot further than a full one.
        let mut far: Vec<f32> = self
            .dots
            .iter()
            .map(|value| {
                let value = if inside { 1.0 - value } else { *value };
                if value <= 0.004 {
                    f32::INFINITY
                } else {
                    (1.0 - value) * (1.0 - value)
                }
            })
            .collect();
        if inside {
            // Beyond the picture everything is clear; its margin is too.
            for x in 0..self.width {
                far[x] = 0.0;
                far[(self.height - 1) * self.width + x] = 0.0;
            }
            for y in 0..self.height {
                far[y * self.width] = 0.0;
                far[y * self.width + self.width - 1] = 0.0;
            }
        }
        distances(&mut far, self.width, self.height);
        for (value, far) in self.dots.iter_mut().zip(far) {
            let reached = (radius.abs() + 1.0 - far.sqrt()).clamp(0.0, 1.0);
            *value = if inside { 1.0 - reached } else { reached };
        }
    }

    /// A picture of the mask in one colour.
    fn tinted(&self, color: Rgba) -> Option<Bitmap> {
        let mut dots = Vec::with_capacity(self.dots.len() * 4);
        let alpha = f32::from(color.a) / 255.0;
        for value in &self.dots {
            let a = (value * alpha).clamp(0.0, 1.0);
            let channel = |c: u8| (f32::from(c) * a).round() as u8;
            dots.extend_from_slice(&[
                channel(color.r),
                channel(color.g),
                channel(color.b),
                (a * 255.0).round() as u8,
            ]);
        }
        Bitmap::new(self.width as u32, self.height as u32, dots)
    }
}

/// The average of the values `radius` to either side of each.
fn average(line: &[f32], radius: usize, share: f32, mut set: impl FnMut(usize, f32)) {
    let count = line.len();
    let mut sum: f32 = line.iter().take(radius).sum();
    for i in 0..count {
        if i + radius < count {
            sum += line[i + radius];
        }
        if i > radius {
            sum -= line[i - radius - 1];
        }
        set(i, (sum * share).max(0.0));
    }
}

/// Squared distances to the nearest zero, starting from squared distances
/// known at some dots.
fn distances(far: &mut [f32], width: usize, height: usize) {
    let mut line = vec![0.0; width.max(height)];
    for x in 0..width {
        for y in 0..height {
            line[y] = far[y * width + x];
        }
        let nearest = nearest_parabola(&line[..height]);
        for y in 0..height {
            far[y * width + x] = nearest[y];
        }
    }
    for y in 0..height {
        line[..width].copy_from_slice(&far[y * width..(y + 1) * width]);
        let nearest = nearest_parabola(&line[..width]);
        far[y * width..(y + 1) * width].copy_from_slice(&nearest);
    }
}

/// For each place, the least over all others of their value and the squared
/// distance to them: the lower edge of parabolas standing on the values.
fn nearest_parabola(values: &[f32]) -> Vec<f32> {
    let count = values.len();
    let mut places: Vec<usize> = Vec::with_capacity(count);
    let mut starts: Vec<f32> = Vec::with_capacity(count);
    for q in 0..count {
        if !values[q].is_finite() {
            continue;
        }
        let mut start = f32::NEG_INFINITY;
        while let Some(&p) = places.last() {
            let square = |i: usize| (i * i) as f32;
            start = ((values[q] + square(q)) - (values[p] + square(p))) / (2 * (q - p)) as f32;
            if start > *starts.last().unwrap_or(&f32::NEG_INFINITY) {
                break;
            }
            places.pop();
            starts.pop();
            start = f32::NEG_INFINITY;
        }
        places.push(q);
        starts.push(start);
    }
    if places.is_empty() {
        return vec![f32::INFINITY; count];
    }
    let mut at = 0;
    (0..count)
        .map(|q| {
            while at + 1 < places.len() && starts[at + 1] < q as f32 {
                at += 1;
            }
            let p = places[at];
            let away = q as f32 - p as f32;
            values[p] + away * away
        })
        .collect()
}

/// How finely to make what is blurred by `sigma` points: past a few dots to
/// it, more of them cannot be told apart.
fn enough(density: f32, sigma: f32) -> f32 {
    density.min(8.0 / sigma.max(1e-3))
}

/// A square of the canvas to make a picture for, and how finely.
#[derive(Clone, Copy)]
struct Window {
    at: Rect,
    density: f32,
    width: u32,
    height: u32,
}

impl Window {
    fn new(at: Rect, density: f32) -> Option<Self> {
        let density = density.min(MOST_ACROSS / at.width.max(at.height).max(1.0));
        let width = (at.width * density).ceil().max(1.0) as u32;
        let height = (at.height * density).ceil().max(1.0) as u32;
        Some(Window {
            at: Rect::new(at.x, at.y, width as f32 / density, height as f32 / density),
            density,
            width,
            height,
        })
        .filter(|window| window.at.width.is_finite() && window.at.height.is_finite())
    }

    fn canvas(&self) -> Option<RasterCanvas<'static>> {
        RasterCanvas::new(
            self.width,
            self.height,
            Affine::scale(self.density, self.density)
                .then(Affine::translate(-self.at.x, -self.at.y)),
        )
    }
}

fn make(
    subject: &Subject,
    turned: Affine,
    density: f32,
    effects: &Effects,
    scene: &Scene,
) -> Layers {
    let mut layers = Layers::default();
    let Effects {
        shadow,
        inner_shadow,
        glow,
        soft_edge,
        reflection,
    } = effects;
    // What it covers as it stands: effects are placed by it.
    let Some(covered) = (subject.bounds)(turned) else {
        return layers;
    };
    let body = |window: &Window, through: Affine| -> Option<Bitmap> {
        let mut canvas = window.canvas()?;
        canvas.push_transform(through);
        (subject.draw)(&mut canvas);
        canvas.finish()
    };

    if let Some(shadow) = shadow {
        let blur = points(shadow.blur).max(0.0);
        let turn = if shadow.turns {
            turned.0[1].atan2(turned.0[0]).to_degrees()
        } else {
            0.0
        };
        let (sin, cos) = (shadow.direction + turn).to_radians().sin_cos();
        let distance = points(shadow.distance);
        let (ax, ay) = corner(shadow.align, covered);
        let through = Affine::translate(ax + cos * distance, ay + sin * distance)
            .then(Affine::skew(shadow.skew_x, shadow.skew_y))
            .then(Affine::scale(shadow.scale_x, shadow.scale_y))
            .then(Affine::translate(-ax, -ay));
        let at = covered.transformed(through).grow(blur + 1.0);
        let through = through.then(turned);
        let picture = Window::new(at, enough(density, blur / 3.0)).and_then(|window| {
            let mut mask = Mask::of(&body(&window, through)?);
            mask.blur(blur * window.density / 3.0);
            let bitmap = mask.tinted(shadow.color.resolve(scene.palette))?;
            Some((Arc::new(bitmap), window.at))
        });
        layers.under.extend(picture);
    }

    if let Some(glow) = glow {
        let radius = points(glow.radius).max(0.0);
        let at = covered.grow(radius + 1.0);
        let picture = Window::new(at, enough(density, radius / 4.4)).and_then(|window| {
            let mut mask = Mask::of(&body(&window, turned)?);
            // Half solid, half fading.
            mask.grow(radius / 2.0 * window.density);
            mask.blur(radius / 2.0 * window.density / 2.2);
            let bitmap = mask.tinted(glow.color.resolve(scene.palette))?;
            Some((Arc::new(bitmap), window.at))
        });
        layers.under.extend(picture);
    }

    let soften = |bitmap: Bitmap, window: &Window, radius: f32| -> Option<Bitmap> {
        let mut mask = Mask::of(&bitmap);
        let whole = Mask::of(&bitmap);
        mask.grow(-radius / 2.0 * window.density);
        mask.blur(radius / 2.0 * window.density / 2.2);
        let mut dots = bitmap.dots().to_vec();
        for ((dot, soft), hard) in dots
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&mask.dots)
            .zip(&whole.dots)
        {
            // The edge itself is gone already where the shape is thin.
            let share = if *hard > 0.0 {
                (soft / hard).min(1.0)
            } else {
                0.0
            };
            for channel in dot {
                *channel = (f32::from(*channel) * share).round() as u8;
            }
        }
        Bitmap::new(bitmap.width(), bitmap.height(), dots)
    };

    let soft = soft_edge.map(points).filter(|radius| *radius > 0.0);
    if let Some(radius) = soft {
        let at = covered.grow(1.0);
        layers.instead = Window::new(at, density).and_then(|window| {
            let bitmap = soften(body(&window, turned)?, &window, radius)?;
            Some((Arc::new(bitmap), window.at))
        });
    }

    if let Some(reflection) = reflection {
        // Mirrored at the foot of what the shape covers.
        let foot = covered.bottom() + points(reflection.distance) / 2.0;
        let through = Affine::translate(0.0, 2.0 * foot)
            .then(Affine::scale(1.0, -1.0))
            .then(turned);
        let blur = points(reflection.blur).max(0.0);
        let high = covered.height * reflection.end.clamp(0.0, 1.0);
        let top = 2.0 * foot - covered.bottom();
        let at = Rect::new(covered.x, top, covered.width, high.max(0.1)).grow(blur);
        let picture = Window::new(at, density).and_then(|window| {
            let mut bitmap = body(&window, through)?;
            if let Some(radius) = soft {
                bitmap = soften(bitmap, &window, radius)?;
            }
            let mut dots = bitmap.dots().to_vec();
            let row = window.width as usize * 4;
            for (y, line) in dots.chunks_exact_mut(row).enumerate() {
                let down = (window.at.y + (y as f32 + 0.5) / window.density - top) / high.max(0.1);
                let share = if (0.0..=1.0).contains(&down) {
                    reflection.start_alpha + (reflection.end_alpha - reflection.start_alpha) * down
                } else {
                    0.0
                };
                for channel in line {
                    *channel = (f32::from(*channel) * share.clamp(0.0, 1.0)).round() as u8;
                }
            }
            let bitmap = Bitmap::new(bitmap.width(), bitmap.height(), dots)?;
            let bitmap = blurred(&bitmap, blur * window.density / 3.0)?;
            Some((Arc::new(bitmap), window.at))
        });
        layers.under.extend(picture);
    }

    if let Some(inner) = inner_shadow {
        let blur = points(inner.blur).max(0.0);
        let distance = points(inner.distance);
        let at = covered.grow(1.0);
        let picture = Window::new(at, density).and_then(|window| {
            let within = Mask::of(&body(&window, turned)?);
            // The shadow of everything outside the shape, thrown inwards.
            let (sin, cos) = inner.direction.to_radians().sin_cos();
            let through = Affine::translate(-cos * distance, -sin * distance).then(turned);
            let wide = Window::new(window.at.grow(blur + distance.abs() + 1.0), window.density)?;
            let mut outside = Mask::of(&body(&wide, through)?);
            for value in &mut outside.dots {
                *value = 1.0 - *value;
            }
            outside.blur(blur * wide.density / 3.0);
            let margin = ((window.at.x - wide.at.x) * window.density).round() as usize;
            let mut mask = within;
            for y in 0..mask.height {
                for x in 0..mask.width {
                    let from = ((y + margin).min(outside.height - 1)) * outside.width
                        + (x + margin).min(outside.width - 1);
                    mask.dots[y * mask.width + x] *= outside.dots[from];
                }
            }
            let bitmap = mask.tinted(inner.color.resolve(scene.palette))?;
            Some((Arc::new(bitmap), window.at))
        });
        layers.over.extend(picture);
    }
    layers
}

fn corner(corner: Corner, of: Rect) -> (f32, f32) {
    let (across, down) = corner.shares();
    (of.x + of.width * across, of.y + of.height * down)
}

/// A whole picture blurred, colours and all.
fn blurred(bitmap: &Bitmap, sigma: f32) -> Option<Bitmap> {
    if sigma < 0.3 {
        return Some(bitmap.clone());
    }
    let mut dots = vec![0u8; bitmap.dots().len()];
    for channel in 0..4 {
        let mut mask = Mask {
            width: bitmap.width() as usize,
            height: bitmap.height() as usize,
            dots: bitmap
                .dots()
                .iter()
                .skip(channel)
                .step_by(4)
                .map(|value| f32::from(*value))
                .collect(),
        };
        mask.blur(sigma);
        for (dot, value) in dots.as_chunks_mut::<4>().0.iter_mut().zip(mask.dots) {
            dot[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
    // Rounding must not leave a colour above its alpha.
    for dot in dots.as_chunks_mut::<4>().0 {
        let a = dot[3];
        for channel in &mut dot[..3] {
            *channel = (*channel).min(a);
        }
    }
    Bitmap::new(bitmap.width(), bitmap.height(), dots)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: usize, from: usize, to: usize) -> Mask {
        let mut dots = vec![0.0; size * size];
        for y in from..to {
            for x in from..to {
                dots[y * size + x] = 1.0;
            }
        }
        Mask {
            width: size,
            height: size,
            dots,
        }
    }

    #[test]
    fn a_blur_keeps_how_much_there_is() {
        let mut mask = square(80, 30, 50);
        mask.blur(4.0);
        let sum: f32 = mask.dots.iter().sum();
        assert!((sum - 400.0).abs() < 2.0, "{sum}");
        // Half way at the edge, and still nearly solid in the middle.
        let at = |x: usize, y: usize| mask.dots[y * 80 + x];
        assert!((at(30, 40) + at(29, 40) - 1.0).abs() < 0.05);
        assert!(at(40, 40) > 0.95 && at(15, 40) < 0.01);
    }

    #[test]
    fn growing_moves_the_edge_by_its_radius() {
        let count = |mask: &Mask| mask.dots.iter().sum::<f32>();
        let mut mask = square(80, 30, 50);
        mask.grow(5.0);
        // A square 20 wide with a band of 5 around it and round corners.
        let wanted = 400.0 + 4.0 * 100.0 + std::f32::consts::PI * 25.0;
        assert!((count(&mask) - wanted).abs() < 25.0, "{}", count(&mask));
        let mut mask = square(80, 30, 50);
        mask.grow(-5.0);
        assert!((count(&mask) - 100.0).abs() < 25.0, "{}", count(&mask));
    }
}
