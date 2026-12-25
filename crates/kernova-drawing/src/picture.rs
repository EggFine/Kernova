//! Pictures as Office dresses them: cut to a shape, with a line around,
//! effects, and their colours changed while their data stay as they are.

use crate::affine::Affine;
use crate::canvas::{Bitmap, Canvas};
use crate::color::Rgba;
use crate::custom::Freeform;
use crate::draw::{Scene, draw_shape};
use crate::geometry::Drawn;
use crate::presets;
use crate::style::{
    Effects, Fill, Insets, Outline, PictureColors, PictureFill, PictureId, Recolor, ShapeStyle,
};
use kernova_theme::{Color, Palette};
use serde::{Deserialize, Deserializer, Serialize};

/// A value that changes a preset geometry, such as how round a rounded
/// rectangle's corners are: DrawingML's `a:gd` with a `val` formula. What
/// a value means, and its usual range, depends on the preset; `adj` of a
/// `roundRect` is the corner radius in 1/100000 of the shorter side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adjustment {
    /// The guide's name, such as `adj` or `adj1`: 1 to 16 ASCII letters and
    /// digits.
    pub name: String,
    pub value: i32,
}

/// A form without its look: a preset with its adjustments, or a freeform.
/// Adjustments only mean something with the preset they adjust, and a
/// preset only where there is no freeform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Form {
    /// Such as `rect` or `ellipse`; `rect` for a freeform.
    pub preset: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "freeform_if_sound"
    )]
    pub custom: Option<Freeform>,
}

/// Reads a freeform; one whose formulas cannot be read is none, so that the
/// rest of the file still opens.
pub fn freeform_if_sound<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Freeform>, D::Error> {
    let custom = Option::<crate::custom::CustomGeometry>::deserialize(deserializer)?;
    Ok(custom.and_then(|custom| Freeform::new(custom).ok()))
}

impl Default for Form {
    fn default() -> Self {
        Form::preset("rect")
    }
}

impl Form {
    /// A preset with its own proportions.
    pub fn preset(name: &str) -> Self {
        Form {
            preset: name.to_owned(),
            adjustments: Vec::new(),
            custom: None,
        }
    }

    /// Whether it is the rectangle everything is unless said otherwise.
    pub fn is_rectangle(&self) -> bool {
        self.preset == "rect" && self.custom.is_none()
    }

    /// What it draws at a size.
    pub fn draw(&self, size: (f32, f32)) -> Drawn {
        draw_form(&self.preset, &self.adjustments, self.custom.as_ref(), size)
    }

    /// Whether a file can keep it.
    pub fn is_sound(&self) -> bool {
        let named = |own: &Adjustment| {
            (1..=16).contains(&own.name.len())
                && own.name.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        presets::preset(&self.preset).is_some()
            && self.adjustments.len() <= 16
            && self.adjustments.iter().all(named)
            && (self.custom.is_none() || self.preset == "rect" && self.adjustments.is_empty())
    }
}

/// What a freeform, or a preset with its adjustments, draws at a size; a
/// preset Kernova does not know is drawn as its rectangle.
pub fn draw_form(
    preset: &str,
    adjustments: &[Adjustment],
    custom: Option<&Freeform>,
    (width, height): (f32, f32),
) -> Drawn {
    if let Some(custom) = custom {
        return custom.definition().draw(width, height, []);
    }
    let adjustments = adjustments.iter();
    let adjustments = adjustments.map(|own| (own.name.as_str(), own.value));
    presets::preset(preset)
        .or_else(|| presets::preset("rect"))
        .map(|definition| definition.draw(width, height, adjustments))
        .unwrap_or_default()
}

/// How a picture looks beside its crop: what 图片格式 changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PictureLook {
    /// What it is cut to: 裁剪为形状.
    #[serde(skip_serializing_if = "Form::is_rectangle")]
    pub form: Form,
    /// What shows through where the picture does not cover.
    #[serde(skip_serializing_if = "Fill::is_none")]
    pub fill: Fill,
    /// The line around it, which covers nothing of the picture; `None` is
    /// no line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "Effects::is_none")]
    pub effects: Effects,
    #[serde(skip_serializing_if = "PictureColors::is_none")]
    pub colors: PictureColors,
    /// How opaque it is.
    #[serde(skip_serializing_if = "is_opaque")]
    pub alpha: f32,
}

fn is_opaque(alpha: &f32) -> bool {
    *alpha == 1.0
}

impl Default for PictureLook {
    fn default() -> Self {
        PictureLook {
            form: Form::default(),
            fill: Fill::None,
            outline: None,
            effects: Effects::default(),
            colors: PictureColors::default(),
            alpha: 1.0,
        }
    }
}

impl PictureLook {
    /// Whether the picture is only itself.
    pub fn is_plain(&self) -> bool {
        self.form.is_rectangle()
            && self.fill.is_none()
            && self.outline.is_none()
            && self.effects.is_none()
            && self.colors.is_none()
            && self.alpha == 1.0
    }

    /// What is behind it and what its line is made of.
    pub fn fills(&self) -> impl Iterator<Item = &Fill> {
        std::iter::once(&self.fill).chain(self.outline.as_ref().map(|outline| &outline.ink))
    }

    pub fn fills_mut(&mut self) -> impl Iterator<Item = &mut Fill> {
        std::iter::once(&mut self.fill).chain(self.outline.as_mut().map(|outline| &mut outline.ink))
    }

    /// Goes through its colours.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        for fill in self.fills_mut() {
            fill.each_color(f);
        }
        self.effects.each_color(f);
        self.colors.each_color(f);
    }

    /// The picture as what fills a shape.
    pub fn picture_fill(&self, picture: PictureId, crop: Insets) -> PictureFill {
        PictureFill {
            crop,
            alpha: self.alpha,
            colors: self.colors,
            ..picture.into()
        }
    }
}

/// Draws a picture `size` points large through `place`, which takes its own
/// coordinates to the canvas's: what `crop` leaves of it, looking as `look`
/// says.
pub fn draw_picture(
    canvas: &mut dyn Canvas,
    (picture, crop): (PictureId, Insets),
    look: &PictureLook,
    size: (f32, f32),
    place: Affine,
    scene: &Scene,
) {
    let drawn = look.form.draw(size);
    let style = ShapeStyle {
        fill: look.picture_fill(picture, crop).into(),
        behind: look.fill.clone(),
        outline: look.outline.clone(),
        line_outside: true,
        effects: look.effects.clone(),
    };
    draw_shape(canvas, &drawn, size, place, &style, scene);
}

impl PictureColors {
    /// What each level of a channel becomes.
    fn tones(&self) -> [u8; 256] {
        // A contrast of 1 leaves black and white; of -1, one grey.
        let slope = match self.contrast {
            up if up > 0.0 => 1.0 / (1.0 - up.min(0.999)),
            down => 1.0 + down.max(-1.0),
        };
        std::array::from_fn(|level| {
            let level = level as f32 / 255.0;
            let toned = (level - 0.5) * slope + 0.5 + self.brightness / 2.0;
            (toned.clamp(0.0, 1.0) * 255.0).round() as u8
        })
    }

    /// The picture with its colours changed; itself unchanged for none.
    pub fn applied(&self, bitmap: &Bitmap, palette: &Palette) -> Option<Bitmap> {
        let tones = self.tones();
        // What each grey becomes, where the picture is made of greys first.
        let greys: Option<[[u8; 3]; 256]> = self.recolor.map(|recolor| {
            let ends = match recolor {
                Recolor::Duotone { dark, light } => {
                    [Rgba::of(dark, palette), Rgba::of(light, palette)]
                }
                _ => [Rgba::BLACK, Rgba::WHITE],
            };
            std::array::from_fn(|grey| {
                let share = grey as f32 / 255.0;
                let share = match recolor {
                    Recolor::BlackAndWhite { threshold } => f32::from(share >= threshold),
                    _ => share,
                };
                let color = ends[0].mix(ends[1], share);
                [color.r, color.g, color.b]
            })
        });
        let mut dots = bitmap.dots().to_vec();
        for dot in dots.as_chunks_mut::<4>().0 {
            let a = u32::from(dot[3]);
            if a == 0 {
                continue;
            }
            let straight = |channel: u8| match a {
                255 => channel,
                _ => ((u32::from(channel) * 255 + a / 2) / a).min(255) as u8,
            };
            let [r, g, b] = [dot[0], dot[1], dot[2]].map(|own| tones[usize::from(straight(own))]);
            let color = match &greys {
                Some(greys) => {
                    let grey = u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29;
                    greys[(grey >> 8) as usize]
                }
                None => [r, g, b],
            };
            for (channel, own) in dot[..3].iter_mut().zip(color) {
                *channel = match a {
                    255 => own,
                    _ => ((u32::from(own) * a + 127) / 255) as u8,
                };
            }
        }
        Bitmap::new(bitmap.width(), bitmap.height(), dots)
    }
}
