//! Editable pictures. The small recipe is absolute, never a series of
//! re-encodes. Rendering it produces a regular image for print and display.
use crate::{ImageData, ImageFormat};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{io::Cursor, sync::Arc};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    #[serde(with = "encoded")]
    pub original: Arc<[u8]>,
    pub effects: Effects,
}
mod encoded {
    use super::*;
    pub fn serialize<S: serde::Serializer>(b: &Arc<[u8]>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::base64::encode(b))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Arc<[u8]>, D::Error> {
        let text = String::deserialize(d)?;
        let bytes =
            crate::base64::decode(&text).ok_or_else(|| serde::de::Error::custom("bad original"))?;
        if bytes.len() > 128 * 1024 * 1024 || ImageFormat::sniff(&bytes).is_none() {
            return Err(serde::de::Error::custom("invalid original picture"));
        }
        Ok(bytes.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mask {
    #[default]
    Rectangle,
    Ellipse,
    RoundRect,
    Diamond,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Frame {
    #[default]
    None,
    Ink,
    White,
    Teal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// Fractions removed from left, top, right and bottom in source space.
    pub trim: [f32; 4],
    pub degrees: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub brightness: i16,
    pub contrast: i16,
    pub saturation: i16,
    pub sharpen: u8,
    pub mask: Mask,
    pub frame: Frame,
}

impl Effects {
    pub fn valid(self) -> bool {
        let [l, t, r, b] = self.trim;
        self.degrees.is_finite()
            && self.trim.iter().all(|v| (0.0..1.0).contains(v))
            && l + r < 1.0
            && t + b < 1.0
            && [self.brightness, self.contrast, self.saturation]
                .iter()
                .all(|v| (-100..=100).contains(v))
            && self.sharpen <= 100
    }
    pub fn turned(self) -> bool {
        (45.0..135.0).contains(&self.degrees.rem_euclid(180.0))
    }
    /// Size occupied by a rotated rectangle, in its caller's units. Use
    /// exact quarter turns so multiple rotations do not accumulate drift.
    pub fn bounds(self, width: f32, height: f32) -> (f32, f32) {
        match self.degrees.rem_euclid(180.) {
            0. => (width, height),
            90. => (height, width),
            deg => {
                let (s, c) = deg.to_radians().sin_cos();
                (
                    c.abs() * width + s.abs() * height,
                    s.abs() * width + c.abs() * height,
                )
            }
        }
    }
    /// DrawingML stores an unrotated shape inside its outer extent. Recover
    /// it from the rotated dimensions. At diagonal angles both equations
    /// coincide, so retain the cropped source aspect in that case.
    pub fn unrotated(self, width: f32, height: f32, source: (f32, f32)) -> (f32, f32) {
        let deg = self.degrees.rem_euclid(180.);
        if deg == 0. || deg == 90. {
            return self.bounds(width, height);
        }
        let (s, c) = deg.to_radians().sin_cos();
        let (s, c) = (s.abs(), c.abs());
        let determinant = c * c - s * s;
        if determinant.abs() > 0.005 {
            let (w, h) = (
                (width * c - height * s) / determinant,
                (height * c - width * s) / determinant,
            );
            if w > 0. && h > 0. {
                return (w, h);
            }
        }
        let [l, t, r, b] = self.trim;
        let (w, h) = (source.0 * (1. - l - r), source.1 * (1. - t - b));
        let (tw, th) = self.bounds(w, h);
        let scale = (width + height) / (tw + th).max(f32::EPSILON);
        (w * scale, h * scale)
    }

    pub fn word_native(self) -> bool {
        self.sharpen == 0 && self.saturation == 0 && self.frame == Frame::None && self.valid()
    }
}

impl ImageData {
    pub fn effects(&self) -> Effects {
        self.editing.as_ref().map(|p| p.effects).unwrap_or_default()
    }
    pub fn original(&self) -> Self {
        self.editing
            .as_ref()
            .and_then(|p| Self::from_bytes(p.original.clone()))
            .unwrap_or_else(|| self.clone())
    }
    /// Formats without a particular effect receive the visible pixels once.
    pub fn word_source(&self) -> (Self, Effects) {
        if self.editing.is_some() && self.effects().word_native() {
            (self.original(), self.effects())
        } else {
            (self.clone(), Effects::default())
        }
    }

    pub fn with_effects(&self, mut fx: Effects) -> Option<Self> {
        if !fx.valid() {
            return None;
        }
        fx.degrees = fx.degrees.rem_euclid(360.);
        let original = self.original();
        if fx == Effects::default() {
            return Some(original);
        }
        let mut img = decode(&original)?;
        let (w, h) = (img.width() as f32, img.height() as f32);
        let [l, t, r, b] = fx.trim;
        let (x, y) = ((w * l).round() as u32, (h * t).round() as u32);
        let width = (((1. - r) * w).round() as u32).checked_sub(x)?;
        let height = (((1. - b) * h).round() as u32).checked_sub(y)?;
        if width == 0 || height == 0 {
            return None;
        }
        if width != img.width() || height != img.height() {
            img = img.crop_imm(x, y, width, height)
        }
        if fx.flip_h {
            img = img.fliph()
        }
        if fx.flip_v {
            img = img.flipv()
        }
        let mut img = img.into_rgba8();
        if fx.sharpen > 0 {
            let blurred = image::imageops::blur(&img, 1.25);
            for (p, b) in img.pixels_mut().zip(blurred.pixels()) {
                for c in 0..3 {
                    p[c] = (p[c] as f32 + (p[c] as f32 - b[c] as f32) * fx.sharpen as f32 / 40.)
                        .round() as u8
                }
            }
        }
        if fx.mask != Mask::Rectangle
            || fx.frame != Frame::None
            || [fx.brightness, fx.contrast, fx.saturation] != [0; 3]
        {
            let border = (width.min(height) as f32 * 0.022).max(1.);
            let (w, h) = (width as f32, height as f32);
            for (x, y, p) in img.enumerate_pixels_mut() {
                let u = (2. * (x as f32 + 0.5) / w - 1.).abs();
                let v = (2. * (y as f32 + 0.5) / h - 1.).abs();
                let edge = match fx.mask {
                    Mask::Rectangle => ((1. - u) * w).min((1. - v) * h) * 0.5,
                    Mask::Ellipse => (1. - u.hypot(v)) * w.min(h) * 0.5,
                    Mask::Diamond => (1. - u - v) * w.min(h) * 0.5,
                    Mask::RoundRect => {
                        let radius = w.min(h) * 0.14;
                        radius
                            - (radius - (1. - u) * w * 0.5)
                                .max(0.)
                                .hypot((radius - (1. - v) * h * 0.5).max(0.))
                    }
                };
                if edge < 0. {
                    p[3] = 0;
                    continue;
                }
                if edge < border && fx.frame != Frame::None {
                    *p = Rgba(match fx.frame {
                        Frame::Teal => [0, 124, 128, 255],
                        Frame::White => [255; 4],
                        _ => [34, 44, 54, 255],
                    });
                    continue;
                }
                let gray = p[0] as f32 * 0.2126 + p[1] as f32 * 0.7152 + p[2] as f32 * 0.0722;
                for c in 0..3 {
                    let saturated =
                        gray + (p[c] as f32 - gray) * (1. + fx.saturation as f32 / 100.);
                    p[c] = ((saturated - 127.5) * (1. + fx.contrast as f32 / 100.)
                        + 127.5
                        + fx.brightness as f32 * 2.55)
                        .round() as u8;
                }
            }
        }
        let result = rotate(img, fx.degrees);
        let mut data = encode(&DynamicImage::ImageRgba8(result), false)?;
        data.editing = Some(Arc::new(Photo {
            original: original.bytes,
            effects: fx,
        }));
        Some(data)
    }

    /// Explicit flattening for sharing. Never replace transparency with black.
    pub fn compressed(&self, max_edge: u32) -> Option<Self> {
        let mut image = decode(self)?;
        if max_edge == 0 {
            return None;
        }
        if image.width().max(image.height()) > max_edge {
            image = image.thumbnail(max_edge, max_edge);
        }
        let opaque = !image.color().has_alpha() || image.to_rgba8().pixels().all(|p| p[3] == 255);
        let encoded = encode(&image, opaque)?;
        if encoded.bytes.len() >= self.bytes.len() && self.width.max(self.height) <= max_edge {
            let mut copy = self.clone();
            copy.editing = None;
            return Some(copy);
        }
        Some(encoded)
    }
}
fn encode(img: &DynamicImage, jpeg: bool) -> Option<ImageData> {
    let mut out = Cursor::new(Vec::new());
    if jpeg {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84)
            .encode_image(&img.to_rgb8())
            .ok()?;
    } else {
        img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    }
    ImageData::from_bytes(out.into_inner())
}
fn decode(data: &ImageData) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    let bytes = Cursor::new(&*data.bytes);
    fn oriented(mut decoder: impl ImageDecoder) -> Option<DynamicImage> {
        if decoder.total_bytes() > 128 * 1024 * 1024
            || u64::from(decoder.dimensions().0) * u64::from(decoder.dimensions().1) > 24_000_000
        {
            return None;
        }
        let orientation = decoder.orientation().ok()?;
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        Some(image)
    }
    match data.format {
        ImageFormat::Png => {
            let decoder = image::codecs::png::PngDecoder::with_limits(bytes, limits).ok()?;
            if decoder.is_apng().ok()? {
                return None;
            }
            oriented(decoder)
        }
        ImageFormat::Jpeg | ImageFormat::Bmp => {
            let mut reader = ImageReader::new(bytes).with_guessed_format().ok()?;
            reader.limits(limits);
            oriented(reader.into_decoder().ok()?)
        }
        _ => None,
    }
}
fn rotate(img: RgbaImage, degrees: f32) -> RgbaImage {
    use image::imageops;
    if degrees == 0. {
        return img;
    }
    if degrees == 90. {
        return imageops::rotate90(&img);
    }
    if degrees == 180. {
        return imageops::rotate180(&img);
    }
    if degrees == 270. {
        return imageops::rotate270(&img);
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (mut tw, mut th) = (w * cos.abs() + h * sin.abs(), h * cos.abs() + w * sin.abs());
    let scale = (tw * th / 24_000_000.)
        .sqrt()
        .max(1.)
        .max(tw.max(th) / 16384.);
    tw = (tw / scale).ceil();
    th = (th / scale).ceil();
    RgbaImage::from_fn(tw as u32, th as u32, |x, y| {
        let dx = (x as f32 + 0.5 - tw / 2.) * scale;
        let dy = (y as f32 + 0.5 - th / 2.) * scale;
        imageops::interpolate_bilinear(
            &img,
            dx * cos + dy * sin + w / 2. - 0.5,
            dy * cos - dx * sin + h / 2. - 0.5,
        )
        .unwrap_or(Rgba([0; 4]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_geometry_is_continuous_and_reversible() {
        for degrees in [
            -90., 0., 15., 44.9, 45., 45.1, 89., 90., 120., 135., 270., 350.,
        ] {
            let fx = Effects {
                degrees,
                ..Default::default()
            };
            let (w, h) = fx.bounds(72., 36.);
            let (x, y) = fx.unrotated(w, h, (400., 200.));
            assert!(
                (x - 72.).abs() < 0.001 && (y - 36.).abs() < 0.001,
                "{degrees} {x} {y}"
            );
        }
    }
    #[test]
    fn geometry_adjustments_and_reset_do_not_accumulate_encoding_loss() {
        let source = encode(
            &DynamicImage::ImageRgba8(RgbaImage::from_fn(12, 8, |x, y| {
                Rgba([x as u8 * 8, 160, y as u8, 255])
            })),
            false,
        )
        .unwrap();
        let fx = Effects {
            degrees: 90.,
            mask: Mask::Ellipse,
            trim: [0.25, 0., 0.25, 0.],
            saturation: -100,
            ..Default::default()
        };
        let preview = source.with_effects(fx).unwrap();
        assert_eq!((preview.width, preview.height), (8, 6));
        let pixels = decode(&preview).unwrap().to_rgba8();
        assert_eq!(pixels[(0, 0)][3], 0);
        assert_eq!(pixels[(4, 3)][0], pixels[(4, 3)][1]);
        let round: ImageData =
            serde_json::from_slice(&serde_json::to_vec(&preview).unwrap()).unwrap();
        assert_eq!(round.with_effects(Default::default()).unwrap(), source);
        assert_eq!(preview.with_effects(fx).unwrap(), preview);
        let small = preview.compressed(4).unwrap();
        assert!(small.editing.is_none());
        assert_eq!(small.width, 4);
        assert!(
            source
                .with_effects(Effects {
                    trim: [0.8; 4],
                    ..fx
                })
                .is_none()
        );
        assert!(
            source
                .with_effects(Effects {
                    degrees: f32::NAN,
                    ..fx
                })
                .is_none()
        );
    }
}
