//! Small pictures of how a shape could look, for the galleries 形状格式
//! offers: a shape with a shadow, a reflection, a glow or soft edges, and
//! squares of a fill such as a pattern. They are drawn as the slide draws
//! shapes, so a gallery shows exactly what picking it gives.

use crate::drawing::page::render_image;
use gpui_kit::RenderImage;
use kernova_drawing::raster::RasterCanvas;
use kernova_drawing::style::{Effects, Fill, Insets, Outline, PictureId, ShapeStyle};
use kernova_drawing::{
    Affine, Bitmap, Color, NoPictures, Palette, PictureLook, Pictures, Rgba, Scene, draw_picture,
    draw_shape, presets,
};
use std::sync::Arc;

pub use kernova_drawing::look_key;

/// A picture `size` points large, with `scale` dots to the point, of a
/// rectangle filled with `fill` and drawn with `effects`, on `paper`: a
/// tile of 形状效果's galleries.
pub fn effect_image(
    fill: Color,
    effects: &Effects,
    palette: &Palette,
    paper: Color,
    size: (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    let style = ShapeStyle {
        fill: fill.into(),
        outline: None,
        effects: effects.clone(),
        ..ShapeStyle::default()
    };
    look_image(
        "rect",
        &style,
        palette,
        Rgba::of(paper, palette),
        size,
        scale,
    )
}

/// A picture `size` points large, with `scale` dots to the point, of the
/// preset shape `preset` in `style` on `paper`. The shape keeps to the
/// middle, with room around it for a shadow or a glow, and room under it
/// for a reflection.
pub fn look_image(
    preset: &str,
    style: &ShapeStyle,
    palette: &Palette,
    paper: Rgba,
    (width, height): (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    let reflected = style.effects.reflection.is_some();
    let (wide, high) = (width * 0.56, height * if reflected { 0.4 } else { 0.56 });
    let left = (width - wide) / 2.0;
    let top = if reflected {
        height * 0.12
    } else {
        (height - high) / 2.0
    };
    picture((width, height), scale, paper, |canvas| {
        let definition = presets::preset(preset).or_else(|| presets::preset("rect"))?;
        let drawn = definition.draw(wide, high, std::iter::empty());
        let scene = Scene {
            palette,
            pictures: &NoPictures,
            kept: None,
        };
        let place = Affine::translate(left, top);
        draw_shape(canvas, &drawn, (wide, high), place, style, &scene);
        Some(())
    })
}

/// A picture `size` points large, with `scale` dots to the point, of a
/// line drawn across it as `outline` says, on `paper`: a tile of
/// 复合类型 or of a line's look.
pub fn line_image(
    outline: &Outline,
    palette: &Palette,
    paper: Color,
    (width, height): (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    picture((width, height), scale, Rgba::of(paper, palette), |canvas| {
        let long = width * 0.8;
        let drawn = presets::preset("line")?.draw(long, 0.0, std::iter::empty());
        let style = ShapeStyle {
            fill: Fill::None,
            outline: Some(outline.clone()),
            ..ShapeStyle::default()
        };
        let scene = Scene {
            palette,
            pictures: &NoPictures,
            kept: None,
        };
        let place = Affine::translate(width * 0.1, height / 2.0);
        draw_shape(canvas, &drawn, (long, 0.0), place, &style, &scene);
        Some(())
    })
}

/// A picture `size` points large, with `scale` dots to the point, filled
/// all over with `fill`, with no line.
pub fn fill_image(
    fill: &Fill,
    palette: &Palette,
    (width, height): (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    picture((width, height), scale, Rgba::WHITE, |canvas| {
        let drawn = presets::preset("rect")?.draw(width, height, std::iter::empty());
        let style = ShapeStyle {
            fill: fill.clone(),
            ..ShapeStyle::default()
        };
        let scene = Scene {
            palette,
            pictures: &NoPictures,
            kept: None,
        };
        draw_shape(
            canvas,
            &drawn,
            (width, height),
            Affine::IDENTITY,
            &style,
            &scene,
        );
        Some(())
    })
}

/// A picture `size` points large, with `scale` dots to the point, of
/// `sample` looking as `look` says, on `paper`: a tile of the galleries for
/// pictures. It covers the tile, whatever is cut off its sides.
pub fn picture_image(
    sample: &Arc<Bitmap>,
    look: &PictureLook,
    palette: &Palette,
    paper: Color,
    (width, height): (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    struct Only<'a>(&'a Arc<Bitmap>);
    impl Pictures for Only<'_> {
        fn picture(&self, _: PictureId) -> Option<Arc<Bitmap>> {
            Some(self.0.clone())
        }
    }
    let own = sample.width() as f32 / sample.height() as f32;
    // How much of its width and height the tile has room for.
    let (wide, high) = (
        (width / height / own).min(1.0),
        (own * height / width).min(1.0),
    );
    let crop = Insets {
        left: (1.0 - wide) / 2.0,
        right: (1.0 - wide) / 2.0,
        top: (1.0 - high) / 2.0,
        bottom: (1.0 - high) / 2.0,
    };
    picture((width, height), scale, Rgba::of(paper, palette), |canvas| {
        let scene = Scene {
            palette,
            pictures: &Only(sample),
            kept: None,
        };
        let shown = (PictureId(0), crop);
        draw_picture(
            canvas,
            shown,
            look,
            (width, height),
            Affine::IDENTITY,
            &scene,
        );
        Some(())
    })
}

fn picture(
    (width, height): (f32, f32),
    scale: f32,
    paper: Rgba,
    draw: impl FnOnce(&mut RasterCanvas) -> Option<()>,
) -> Option<Arc<RenderImage>> {
    let dots = |points: f32| (points * scale).round().max(1.0) as u32;
    let mut canvas = RasterCanvas::new(dots(width), dots(height), Affine::scale(scale, scale))?;
    canvas.clear(paper);
    draw(&mut canvas)?;
    render_image(&canvas.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_drawing::style::{Glow, Pattern, PatternFill, Shadow};
    use kernova_drawing::{Color, ThemeSlot};

    #[test]
    fn a_shadow_and_a_glow_are_drawn_around_the_shape() {
        let palette = Palette::default();
        let mut style = ShapeStyle {
            fill: Color::theme(ThemeSlot::Accent1).into(),
            ..ShapeStyle::default()
        };
        let plain = look_image("rect", &style, &palette, Rgba::WHITE, (60.0, 44.0), 2.0)
            .expect("a picture");
        assert_eq!(plain.size(0).width.0, 120);
        style.effects.shadow = Some(Shadow::default());
        style.effects.glow = Some(Glow {
            color: Color::theme(ThemeSlot::Accent2),
            radius: 63_500,
        });
        let shaded = look_image("rect", &style, &palette, Rgba::WHITE, (60.0, 44.0), 2.0);
        assert!(shaded.is_some());
    }

    #[test]
    fn a_pattern_fills_its_square() {
        let fill = Fill::Pattern(PatternFill {
            pattern: Pattern::Cross,
            ink: Color::BLACK,
            paper: Color::rgb(0xFF, 0xFF, 0xFF),
        });
        let image = fill_image(&fill, &Palette::default(), (24.0, 16.0), 2.0).expect("a picture");
        assert_eq!(image.size(0).height.0, 32);
    }
}
