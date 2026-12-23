//! Shapes drawn into pictures, and looked at dot by dot.

use kernova_drawing::presets::preset;
use kernova_drawing::raster::RasterCanvas;
use kernova_drawing::style::*;
use kernova_drawing::*;
use std::sync::Arc;

struct Photo(Arc<Bitmap>);

impl Pictures for Photo {
    fn picture(&self, _: PictureId) -> Option<Arc<Bitmap>> {
        Some(self.0.clone())
    }
}

/// Four squares: red and green over blue and white.
fn photo() -> Photo {
    let mut dots = Vec::new();
    for y in 0..20 {
        for x in 0..20 {
            dots.extend(match (x < 10, y < 10) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255; 4],
            });
        }
    }
    Photo(Arc::new(Bitmap::new(20, 20, dots).unwrap()))
}

/// Draws `name` 60 by 40 points large at (20, 20) on a clear picture 100 by
/// 80, a dot a point.
fn picture(name: &str, rotation: f64, style: &ShapeStyle, cache: Option<&PictureCache>) -> Bitmap {
    let photo = photo();
    let palette = Palette::default();
    let scene = Scene {
        palette: &palette,
        pictures: &photo,
        kept: cache,
    };
    let pt = 12_700;
    let mut frame = Frame::new(20 * pt, 20 * pt, 60 * pt, 40 * pt);
    frame.rotation = rotation;
    let mut canvas = RasterCanvas::new(100, 80, Affine::IDENTITY).unwrap();
    let drawn = preset(name).unwrap().draw(60.0, 40.0, []);
    draw_shape(
        &mut canvas,
        &drawn,
        frame.size(),
        frame.transform(),
        style,
        &scene,
    );
    canvas.finish().unwrap()
}

fn dot(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * bitmap.width() + x) * 4) as usize;
    bitmap.dots()[at..at + 4].try_into().unwrap()
}

fn filled(fill: impl Into<Fill>) -> ShapeStyle {
    ShapeStyle {
        fill: fill.into(),
        ..ShapeStyle::default()
    }
}

fn red() -> Color {
    Color::rgb(255, 0, 0)
}

fn near(a: [u8; 4], b: [u8; 4], within: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= within)
}

#[test]
fn a_fill_covers_the_shape_and_nothing_else() {
    let made = picture("ellipse", 0.0, &filled(red()), None);
    assert_eq!(dot(&made, 50, 40), [255, 0, 0, 255]);
    assert_eq!(dot(&made, 21, 21), [0; 4]);
    let turned = picture("rect", 90.0, &filled(red()), None);
    assert_eq!(dot(&turned, 50, 12), [255, 0, 0, 255]);
    assert_eq!(dot(&turned, 22, 40), [0; 4]);
}

#[test]
fn a_gradient_runs_from_its_first_colour_to_its_last() {
    let gradient = Gradient::linear(Color::rgb(0, 0, 0), Color::rgb(200, 100, 50), 0.0);
    let made = picture("rect", 0.0, &filled(Fill::Gradient(gradient)), None);
    assert!(near(dot(&made, 20, 40), [2, 1, 0, 255], 2));
    assert!(near(dot(&made, 50, 25), [101, 50, 25, 255], 3));
    assert!(near(dot(&made, 79, 55), [198, 99, 50, 255], 3));
}

#[test]
fn a_cropped_picture_shows_only_what_is_left() {
    let fill = |crop| {
        filled(Fill::Picture(PictureFill {
            crop,
            ..PictureId(1).into()
        }))
    };
    let whole = picture("rect", 0.0, &fill(Insets::default()), None);
    assert_eq!(dot(&whole, 30, 30), [255, 0, 0, 255]);
    assert_eq!(dot(&whole, 70, 30), [0, 255, 0, 255]);
    let right = picture(
        "rect",
        0.0,
        &fill(Insets {
            left: 0.5,
            ..Insets::default()
        }),
        None,
    );
    assert_eq!(dot(&right, 40, 30), [0, 255, 0, 255]);
    assert_eq!(dot(&right, 40, 50), [255; 4]);
}

/// The photo's own dots, dressed.
fn dressed(look: &PictureLook, crop: Insets) -> Bitmap {
    let palette = Palette::default();
    let scene = Scene {
        palette: &palette,
        pictures: &photo(),
        kept: None,
    };
    let mut canvas = RasterCanvas::new(120, 80, Affine::IDENTITY).unwrap();
    let place = Affine::translate(20.0, 10.0);
    draw_picture(
        &mut canvas,
        (PictureId(1), crop),
        look,
        (80.0, 60.0),
        place,
        &scene,
    );
    canvas.finish().unwrap()
}

#[test]
fn a_picture_s_line_goes_around_it() {
    let line = Outline::new(Color::BLACK, 12_700 * 8);
    let mut look = PictureLook {
        outline: Some(line),
        ..PictureLook::default()
    };
    for form in ["rect", "ellipse"] {
        look.form = Form::preset(form);
        let made = dressed(&look, Insets::default());
        // Up to the picture's edge, and nothing over it.
        assert_eq!(dot(&made, 16, 36), [0, 0, 0, 255], "{form}");
        assert_eq!(dot(&made, 23, 36), [255, 0, 0, 255], "{form}");
        assert_eq!(dot(&made, 8, 36), [0; 4], "{form}");
    }
    // Cut to an ellipse, its corners are gone.
    assert_eq!(dot(&dressed(&look, Insets::default()), 21, 11), [0; 4]);
}

#[test]
fn a_picture_s_colours_change_and_its_data_do_not() {
    let shown = |colors: PictureColors, alpha: f32| {
        let look = PictureLook {
            colors,
            alpha,
            ..PictureLook::default()
        };
        let made = dressed(&look, Insets::default());
        [dot(&made, 40, 25), dot(&made, 80, 25)]
    };
    let none = PictureColors::default();
    assert_eq!(shown(none, 1.0), [[255, 0, 0, 255], [0, 255, 0, 255]]);
    let half = shown(none, 0.5)[0];
    assert!(near(half, [128, 0, 0, 128], 1), "{half:?}");
    let grey = PictureColors {
        recolor: Some(Recolor::Grayscale),
        ..none
    };
    assert_eq!(shown(grey, 1.0), [[76, 76, 76, 255], [149, 149, 149, 255]]);
    let two = PictureColors {
        recolor: Some(Recolor::BlackAndWhite { threshold: 0.5 }),
        ..none
    };
    assert_eq!(shown(two, 1.0), [[0, 0, 0, 255], [255; 4]]);
    let blue = PictureColors {
        recolor: Some(Recolor::Duotone {
            dark: Color::rgb(0, 0, 200),
            light: Color::WHITE,
        }),
        ..none
    };
    let [dark, light] = shown(blue, 1.0);
    assert!(
        dark[2] > dark[0] + 100 && light[0] > dark[0],
        "{dark:?} {light:?}"
    );
    let bright = PictureColors {
        brightness: 0.4,
        ..none
    };
    assert_eq!(shown(bright, 1.0)[0], [255, 51, 51, 255]);
    let [pale, _] = shown(PictureColors::WASHOUT, 1.0);
    assert!(near(pale, [255, 179, 179, 255], 1), "{pale:?}");
}

#[test]
fn space_around_a_picture_shows_what_is_behind_it() {
    let look = PictureLook {
        fill: Color::rgb(0, 0, 255).into(),
        ..PictureLook::default()
    };
    let crop = Insets {
        left: -1.0,
        ..Insets::default()
    };
    let made = dressed(&look, crop);
    assert_eq!(dot(&made, 40, 25), [0, 0, 255, 255]);
    assert_eq!(dot(&made, 70, 25), [255, 0, 0, 255]);
}

#[test]
fn a_shadow_falls_beside_the_shape_and_under_it() {
    let mut style = filled(red());
    style.effects.shadow = Some(Shadow {
        color: Color::BLACK,
        blur: 0,
        distance: 10 * 12_700,
        direction: 0.0,
        ..Shadow::default()
    });
    let made = picture("rect", 0.0, &style, None);
    assert_eq!(dot(&made, 50, 40), [255, 0, 0, 255]);
    assert_eq!(dot(&made, 85, 40), [0, 0, 0, 255]);
    assert_eq!(dot(&made, 95, 40), [0; 4]);
    assert_eq!(dot(&made, 15, 40), [0; 4]);
}

#[test]
fn a_reflection_mirrors_the_foot_and_fades() {
    let mut style = filled(red());
    style.effects.reflection = Some(Reflection {
        blur: 0,
        distance: 0,
        start_alpha: 0.5,
        end_alpha: 0.0,
        end: 0.5,
    });
    let made = picture("rect", 0.0, &style, None);
    let (upper, lower) = (dot(&made, 50, 61)[3], dot(&made, 50, 75)[3]);
    assert!(
        (110..=128).contains(&upper) && lower < upper / 2,
        "{upper} {lower}"
    );
    assert!(dot(&made, 50, 79)[3] < 6);
}

#[test]
fn soft_edges_fade_inwards_and_leave_the_middle() {
    let mut style = filled(red());
    style.effects.soft_edge = Some(8 * 12_700);
    let made = picture("rect", 0.0, &style, None);
    assert_eq!(dot(&made, 50, 40), [255, 0, 0, 255]);
    let edge = dot(&made, 21, 40)[3];
    assert!(edge < 60, "{edge}");
    assert_eq!(dot(&made, 18, 40), [0; 4]);
}

#[test]
fn a_kept_effect_looks_as_when_it_was_made() {
    let cache = PictureCache::default();
    let mut style = filled(red());
    style.effects.glow = Some(Glow {
        color: Color::rgb(0, 0, 255).with_alpha(Share::of(0.5)),
        radius: 6 * 12_700,
    });
    let first = picture("star5", 30.0, &style, Some(&cache));
    let second = picture("star5", 30.0, &style, Some(&cache));
    let without = picture("star5", 30.0, &style, None);
    assert!(first.dots() == second.dots() && first.dots() == without.dots());
    // Another colour is another picture.
    style.effects.glow = Some(Glow {
        color: Color::rgb(0, 255, 0),
        radius: 6 * 12_700,
    });
    let other = picture("star5", 30.0, &style, Some(&cache));
    assert!(first.dots() != other.dots());
}

#[test]
fn nothing_breaks_on_shapes_without_size_or_sense() {
    let mut style = filled(red());
    style.outline = Some(Outline {
        head: LineEndKind::Arrow.into(),
        tail: LineEndKind::Oval.into(),
        dash: Dash::LongDashDotDot,
        compound: Compound::Triple,
        ..Outline::new(red(), 0)
    });
    style.effects = Effects {
        shadow: Some(Shadow {
            scale_x: 0.0,
            blur: i64::MAX,
            distance: i64::MIN,
            ..Shadow::default()
        }),
        inner_shadow: Some(InnerShadow::default()),
        glow: Some(Glow {
            color: red(),
            radius: -5,
        }),
        soft_edge: Some(40 * 12_700),
        reflection: Some(Reflection::default()),
    };
    let palette = Palette::default();
    let scene = Scene {
        palette: &palette,
        pictures: &NoPictures,
        kept: None,
    };
    for size in [
        (0.0, 0.0),
        (50.0, 0.0),
        (0.0, 50.0),
        (f32::NAN, 10.0),
        (0.01, 90.0),
    ] {
        for name in ["rect", "line", "cloud", "curvedConnector5", "gear9"] {
            let drawn = preset(name).unwrap().draw(size.0, size.1, []);
            let mut canvas = RasterCanvas::new(60, 60, Affine::IDENTITY).unwrap();
            draw_shape(&mut canvas, &drawn, size, Affine::IDENTITY, &style, &scene);
        }
    }
}
