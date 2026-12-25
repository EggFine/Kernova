//! Drawing whole shapes: fill, outline and effects over a geometry.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas, Paint};
use crate::color::Rgba;
use crate::effects::{Subject, draw_with_effects, look_key};
use crate::geometry::{Drawn, Shade, ShapePath};
use crate::kept::PictureCache;
use crate::line;
use crate::path::{Path, Rect};
use crate::pattern;
use crate::style::{
    Fill, Gradient, GradientShape, Insets, Mirror, PictureFill, PictureId, PictureMode, ShapeStyle,
    points,
};
use kernova_theme::{Color, Palette};
use std::cell::OnceCell;
use std::sync::Arc;

/// Where the pictures that fill shapes come from.
pub trait Pictures {
    /// The picture's dots; `None` when it cannot be read.
    fn picture(&self, picture: PictureId) -> Option<Arc<Bitmap>>;

    /// The picture's own size in points, for laying it side by side.
    fn size(&self, picture: PictureId) -> Option<(f32, f32)> {
        self.picture(picture).map(|bitmap| {
            (
                bitmap.width() as f32 * pattern::DOT,
                bitmap.height() as f32 * pattern::DOT,
            )
        })
    }
}

/// No pictures at all.
pub struct NoPictures;

impl Pictures for NoPictures {
    fn picture(&self, _: PictureId) -> Option<Arc<Bitmap>> {
        None
    }
}

/// What shapes are drawn with beside their own style.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub palette: &'a Palette,
    pub pictures: &'a dyn Pictures,
    /// Keeps the pictures that effects, patterns and gradients make, so
    /// that they are not made again for a shape that has not changed.
    pub kept: Option<&'a PictureCache>,
}

/// Draws a shape `size` points large through `place`, which takes its own
/// coordinates to the canvas's: what is under it (shadow, glow,
/// reflection), its fill and outline, and what is on it (inner shadow).
pub fn draw_shape(
    canvas: &mut dyn Canvas,
    drawn: &Drawn,
    size: (f32, f32),
    place: Affine,
    style: &ShapeStyle,
    scene: &Scene,
) {
    if style.effects.is_none() {
        canvas.push_transform(place);
        draw_body(canvas, drawn, size, style, scene);
        canvas.pop();
        return;
    }
    let reach = style.outline.as_ref().map_or(0.0, |outline| {
        let outside = if style.line_outside {
            line::width(outline) / 2.0
        } else {
            0.0
        };
        line::reach(outline) + outside
    });
    let bounds = |through: Affine| {
        let paths = drawn.paths.iter();
        paths
            .filter_map(|part| part.path.transformed(through).bounds())
            .reduce(Rect::union)
            .map(|bounds| bounds.grow(reach * through.uniform_scale()))
    };
    let subject = Subject {
        bounds: &bounds,
        draw: &|canvas| draw_body(canvas, drawn, size, style, scene),
        key: match scene.kept {
            Some(_) => {
                // A picture that is not read yet looks unlike itself.
                let read = style
                    .fill
                    .picture()
                    .and_then(|own| scene.pictures.picture(own));
                let line = (&style.outline, style.line_outside);
                let read = read.map(|bitmap| bitmap.id());
                look_key(&(&drawn.paths, size, &style.fill, &style.behind, line, read))
            }
            None => 0,
        },
    };
    draw_with_effects(canvas, &subject, place, &style.effects, scene);
}

/// A shape's fill and outline, in its own coordinates.
pub(crate) fn draw_body(
    canvas: &mut dyn Canvas,
    drawn: &Drawn,
    (width, height): (f32, f32),
    style: &ShapeStyle,
    scene: &Scene,
) {
    let whole = Rect::new(0.0, 0.0, width, height);
    let ink = style.outline.as_ref().and_then(|outline| {
        let around = whole.grow(line::width(outline) / 2.0);
        paint_of(&outline.ink, around, canvas.density(), None, scene).map(|ink| (outline, ink))
    });
    for part in &drawn.paths {
        fill_part(canvas, part, whole, &style.behind, scene);
        fill_part(canvas, part, whole, &style.fill, scene);
        if let (true, Some((outline, ink))) = (part.outlined, &ink) {
            match style.line_outside {
                true => line::draw_outside(canvas, &part.path, outline, ink),
                false => line::draw(canvas, &part.path, outline, ink),
            }
        }
    }
}

fn fill_part(canvas: &mut dyn Canvas, part: &ShapePath, whole: Rect, fill: &Fill, scene: &Scene) {
    // Lighter and darker parts are the fill with white or black over it.
    let (toward, share) = match part.shade {
        Shade::None => return,
        Shade::Normal => (Rgba::BLACK, 0.0),
        Shade::Lighten => (Rgba::WHITE, 0.4),
        Shade::LightenLess => (Rgba::WHITE, 0.2),
        Shade::Darken => (Rgba::BLACK, 0.4),
        Shade::DarkenLess => (Rgba::BLACK, 0.2),
        Shade::Percent(more) if more >= 0 => (Rgba::WHITE, f32::from(more) / 100.0),
        Shade::Percent(less) => (Rgba::BLACK, f32::from(less) / -100.0),
    };
    let Some(mut paint) = paint_of(fill, whole, canvas.density(), Some(&part.path), scene) else {
        return;
    };
    let mut veil = None;
    if share > 0.0 {
        let shaded = |color: Rgba| Rgba {
            a: color.a,
            ..color.mix(toward, share)
        };
        match &mut paint {
            Paint::Solid(color) => *color = shaded(*color),
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
                for (_, color) in stops {
                    *color = shaded(*color);
                }
            }
            Paint::Picture { .. } => veil = Some(Paint::Solid(toward.faded(share))),
        }
    }
    // Around a picture that does not reach the shape's sides is nothing.
    let around = match (fill, &paint) {
        (
            Fill::Picture(_),
            Paint::Picture {
                bitmap,
                place,
                tiled: false,
                ..
            },
        ) => {
            let (wide, high) = (bitmap.width() as f32, bitmap.height() as f32);
            let covered = Rect::new(0.0, 0.0, wide, high).transformed(*place);
            let slack = covered.grow(0.01);
            let covers =
                slack.contains(whole.x, whole.y) && slack.contains(whole.right(), whole.bottom());
            (!covers).then_some(covered)
        }
        _ => None,
    };
    if let Some(covered) = around {
        canvas.push_clip(&Path::rect(covered));
    }
    canvas.fill(&part.path, &paint);
    if let Some(veil) = veil {
        canvas.fill(&part.path, &veil);
    }
    if around.is_some() {
        canvas.pop();
    }
}

/// A fill over the box `whole`, ready to paint with; `None` for no fill.
/// `density` says how finely to make what is made of dots, and `outline` is
/// the path being filled, for gradients that follow it.
pub fn paint_of(
    fill: &Fill,
    whole: Rect,
    density: f32,
    outline: Option<&Path>,
    scene: &Scene,
) -> Option<Paint> {
    let color = |color: &Color| Rgba::of(*color, scene.palette);
    match fill {
        Fill::None => None,
        Fill::Solid(solid) => Some(Paint::Solid(color(solid))),
        Fill::Gradient(gradient) => gradient_paint(gradient, whole, density, outline, scene),
        Fill::Pattern(hatch) => {
            let (ink, paper) = (color(&hatch.ink), color(&hatch.paper));
            let bitmap = kept(scene, &("pattern", hatch.pattern, ink, paper), || {
                hatch.pattern.tile(ink, paper)
            })?;
            // A whole number of the surface's dots, as Office has it: other
            // sizes would make a pattern of their own over it.
            let dot = match density > 0.0 {
                true => (pattern::DOT * density).round().max(1.0) / density,
                false => pattern::DOT,
            };
            Some(Paint::Picture {
                bitmap,
                place: Affine::translate(whole.x, whole.y).then(Affine::scale(dot, dot)),
                tiled: true,
                smooth: false,
                alpha: 1.0,
            })
        }
        Fill::Picture(picture) => picture_paint(picture, whole, density, scene),
    }
}

/// A picture as the scene keeps it, made if it does not have it yet.
fn kept(
    scene: &Scene,
    look: &impl std::fmt::Debug,
    make: impl FnOnce() -> Option<Bitmap>,
) -> Option<Arc<Bitmap>> {
    match scene.kept {
        Some(cache) => cache.bitmap(look_key(look), make),
        None => make().map(Arc::new),
    }
}

fn gradient_paint(
    gradient: &Gradient,
    whole: Rect,
    density: f32,
    outline: Option<&Path>,
    scene: &Scene,
) -> Option<Paint> {
    let mut stops: Vec<(f32, Rgba)> = gradient
        .stops
        .iter()
        .map(|stop| (stop.at.clamp(0.0, 1.0), Rgba::of(stop.color, scene.palette)))
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if stops.len() < 2 {
        return stops.first().map(|(_, color)| Paint::Solid(*color));
    }
    let (cx, cy) = whole.center();
    let dotted = |outline: Option<&Path>, along: &dyn Fn(f32, f32) -> f32| {
        // Colours run smoothly enough that a few hundred dots will do.
        let dots = |length: f32| (length * density).ceil().clamp(2.0, 512.0) as u32;
        let size = (dots(whole.width), dots(whole.height));
        let look = (gradient.shape, &stops, whole, size, outline);
        let bitmap = kept(scene, &look, || dotted_gradient(size, &stops, along))?;
        Some(Paint::Picture {
            place: Affine::translate(whole.x, whole.y).then(Affine::scale(
                whole.width / size.0 as f32,
                whole.height / size.1 as f32,
            )),
            bitmap,
            tiled: false,
            smooth: true,
            alpha: 1.0,
        })
    };
    match gradient.shape {
        GradientShape::Linear { angle, scaled } => {
            let angle = if scaled && whole.width > 0.0 && whole.height > 0.0 {
                let (sin, cos) = angle.to_radians().sin_cos();
                (sin * whole.height).atan2(cos * whole.width)
            } else {
                angle.to_radians()
            };
            let (sin, cos) = angle.sin_cos();
            // Far enough that the first and last colours touch the box's
            // corners.
            let half = (whole.width * cos.abs() + whole.height * sin.abs()) / 2.0;
            Some(Paint::Linear {
                from: (cx - cos * half, cy - sin * half),
                to: (cx + cos * half, cy + sin * half),
                stops,
            })
        }
        GradientShape::Circle { focus } if is_point(&focus) => {
            let center = (
                whole.x + whole.width * focus.left,
                whole.y + whole.height * focus.top,
            );
            let far = |at: f32, start: f32, length: f32| {
                (at - start).abs().max((start + length - at).abs())
            };
            let radius =
                far(center.0, whole.x, whole.width).hypot(far(center.1, whole.y, whole.height));
            Some(Paint::Radial {
                center,
                radius,
                stops,
            })
        }
        GradientShape::Circle { focus } => dotted(None, &|x, y| {
            let (nx, ny) = nearest_in(&focus, x, y);
            let corner = |x: f32, y: f32| {
                let (nx, ny) = nearest_in(&focus, x, y);
                ((x - nx) * whole.width).hypot((y - ny) * whole.height)
            };
            let most = corner(0.0, 0.0)
                .max(corner(1.0, 0.0))
                .max(corner(0.0, 1.0))
                .max(corner(1.0, 1.0));
            ((x - nx) * whole.width).hypot((y - ny) * whole.height) / most.max(1e-6)
        }),
        GradientShape::Rectangle { focus } => dotted(None, &|x, y| {
            let side = |at: f32, low: f32, high: f32| {
                if at < low {
                    (low - at) / low.max(1e-6)
                } else if at > high {
                    (at - high) / (1.0 - high).max(1e-6)
                } else {
                    0.0
                }
            };
            side(x, focus.left, 1.0 - focus.right).max(side(y, focus.top, 1.0 - focus.bottom))
        }),
        GradientShape::Path { focus } => {
            // From the focus's middle outwards, reaching the end where the
            // outline is in that direction.
            let middle = (
                (focus.left + 1.0 - focus.right) / 2.0,
                (focus.top + 1.0 - focus.bottom) / 2.0,
            );
            let found = OnceCell::new();
            dotted(outline, &|x, y| {
                let dx = (x - middle.0) * whole.width;
                let dy = (y - middle.1) * whole.height;
                let reaches = found.get_or_init(|| {
                    outline.map_or_else(Vec::new, |path| reaches(path, whole, middle))
                });
                let count = reaches.len();
                if count == 0 {
                    return (2.0 * (x - middle.0).abs().max((y - middle.1).abs())).min(1.0);
                }
                let turn = dy.atan2(dx).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU
                    * count as f32;
                let (at, part) = (turn as usize % count, turn.fract());
                let reach = reaches[at] * (1.0 - part) + reaches[(at + 1) % count] * part;
                dx.hypot(dy) / reach.max(1e-6)
            })
        }
    }
}

fn is_point(focus: &Insets) -> bool {
    (focus.left + focus.right - 1.0).abs() < 1e-3 && (focus.top + focus.bottom - 1.0).abs() < 1e-3
}

fn nearest_in(focus: &Insets, x: f32, y: f32) -> (f32, f32) {
    let within = |at: f32, low: f32, high: f32| at.max(low).min(high.max(low));
    (
        within(x, focus.left, 1.0 - focus.right),
        within(y, focus.top, 1.0 - focus.bottom),
    )
}

/// How far a path reaches from a point of its box in each of 360
/// directions, in points.
fn reaches(path: &Path, whole: Rect, middle: (f32, f32)) -> Vec<f32> {
    const DIRECTIONS: usize = 360;
    let center = (
        whole.x + whole.width * middle.0,
        whole.y + whole.height * middle.1,
    );
    let lines = path.flatten(0.1);
    (0..DIRECTIONS)
        .map(|i| {
            let (sin, cos) = (i as f32 / DIRECTIONS as f32 * std::f32::consts::TAU).sin_cos();
            let mut most = 0.0f32;
            for (points, _) in &lines {
                let mut previous = points[points.len() - 1];
                for &point in points {
                    let (ax, ay) = (previous.0 - center.0, previous.1 - center.1);
                    let (bx, by) = (point.0 - center.0, point.1 - center.1);
                    // Across the direction, on either side of it.
                    let (a, b) = (ay * cos - ax * sin, by * cos - bx * sin);
                    if (a > 0.0) != (b > 0.0) {
                        let t = a / (a - b);
                        let along = (ax + (bx - ax) * t) * cos + (ay + (by - ay) * t) * sin;
                        most = most.max(along);
                    }
                    previous = point;
                }
            }
            most
        })
        .collect()
}

/// A gradient made dot by dot: `along` says how far a place is, both as
/// shares of the box.
fn dotted_gradient(
    (width, height): (u32, u32),
    stops: &[(f32, Rgba)],
    along: &dyn Fn(f32, f32) -> f32,
) -> Option<Bitmap> {
    let mut picture = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = along(
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            );
            let color = color_at(stops, at);
            picture.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }
    }
    Bitmap::from_straight(width, height, picture)
}

/// The colour `at` a place along sorted stops.
pub fn color_at(stops: &[(f32, Rgba)], at: f32) -> Rgba {
    let after = stops.partition_point(|(place, _)| *place <= at);
    match (
        after.checked_sub(1).and_then(|i| stops.get(i)),
        stops.get(after),
    ) {
        (Some((a, first)), Some((b, second))) => first.mix(*second, (at - a) / (b - a).max(1e-6)),
        (Some((_, color)), None) | (None, Some((_, color))) => *color,
        (None, None) => Rgba::BLACK,
    }
}

/// The picture with its colours as the fill changes them, made no finer
/// than `wanted` dots call for.
fn coloured(
    fill: &PictureFill,
    bitmap: Arc<Bitmap>,
    wanted: (f32, f32),
    scene: &Scene,
) -> Option<Arc<Bitmap>> {
    if fill.colors.is_none() {
        return Some(bitmap);
    }
    let mut bitmap = bitmap;
    while bitmap.width().min(bitmap.height()) > 1
        && (bitmap.width() / 2) as f32 >= wanted.0
        && (bitmap.height() / 2) as f32 >= wanted.1
    {
        bitmap = kept(scene, &("half", &bitmap), || Some(bitmap.halved()))?;
    }
    let mut look = fill.colors;
    let mut colors = Vec::new();
    look.each_color(&mut |color| colors.push(Rgba::of(*color, scene.palette)));
    kept(scene, &("coloured", &bitmap, look, colors), || {
        fill.colors.applied(&bitmap, scene.palette)
    })
}

fn picture_paint(fill: &PictureFill, whole: Rect, density: f32, scene: &Scene) -> Option<Paint> {
    let bitmap = scene.pictures.picture(fill.picture)?;
    match fill.mode {
        PictureMode::Stretch { into } => {
            let at = Rect::new(
                whole.x + whole.width * into.left,
                whole.y + whole.height * into.top,
                whole.width * (1.0 - into.left - into.right),
                whole.height * (1.0 - into.top - into.bottom),
            );
            // What the crop leaves fills the place, so the whole picture
            // reaches past it.
            let kept_x = (1.0 - fill.crop.left - fill.crop.right).max(1e-3);
            let kept_y = (1.0 - fill.crop.top - fill.crop.bottom).max(1e-3);
            let (width, height) = (at.width / kept_x, at.height / kept_y);
            let wanted = (width.abs() * density, height.abs() * density);
            let bitmap = coloured(fill, bitmap, wanted, scene)?;
            let (dots_x, dots_y) = (bitmap.width() as f32, bitmap.height() as f32);
            Some(Paint::Picture {
                place: Affine::translate(
                    at.x - fill.crop.left * width,
                    at.y - fill.crop.top * height,
                )
                .then(Affine::scale(width / dots_x, height / dots_y)),
                bitmap,
                tiled: false,
                smooth: true,
                alpha: fill.alpha,
            })
        }
        PictureMode::Tile {
            x,
            y,
            scale_x,
            scale_y,
            mirror,
            align,
        } => {
            let (own_width, own_height) = scene.pictures.size(fill.picture)?;
            let (width, height) = (own_width * scale_x, own_height * scale_y);
            if !(width.abs() > 0.1 && height.abs() > 0.1) {
                return None;
            }
            let (dots_x, dots_y) = (bitmap.width() as f32, bitmap.height() as f32);
            let bitmap = coloured(fill, bitmap, (f32::INFINITY, f32::INFINITY), scene)?;
            let bitmap = match mirror {
                Mirror::None => bitmap,
                _ => kept(scene, &(&bitmap, mirror), || mirrored(&bitmap, mirror))?,
            };
            let (across, down) = align.shares();
            Some(Paint::Picture {
                place: Affine::translate(
                    whole.x + points(x) + (whole.width - width) * across,
                    whole.y + points(y) + (whole.height - height) * down,
                )
                .then(Affine::scale(width / dots_x, height / dots_y)),
                bitmap,
                tiled: true,
                smooth: true,
                alpha: fill.alpha,
            })
        }
    }
}

/// The picture beside or over its mirror image, to repeat as one.
fn mirrored(bitmap: &Bitmap, mirror: Mirror) -> Option<Bitmap> {
    let (width, height) = (bitmap.width() as usize, bitmap.height() as usize);
    let across = matches!(mirror, Mirror::Horizontal | Mirror::Both);
    let down = matches!(mirror, Mirror::Vertical | Mirror::Both);
    let (wide, high) = (
        if across { width * 2 } else { width },
        if down { height * 2 } else { height },
    );
    let mut dots = Vec::with_capacity(wide * high * 4);
    for y in 0..high {
        let from_y = if y < height { y } else { 2 * height - 1 - y };
        for x in 0..wide {
            let from_x = if x < width { x } else { 2 * width - 1 - x };
            let at = (from_y * width + from_x) * 4;
            dots.extend_from_slice(&bitmap.dots()[at..at + 4]);
        }
    }
    Bitmap::new(wide as u32, high as u32, dots)
}
