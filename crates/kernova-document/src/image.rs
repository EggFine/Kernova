//! Pictures: their data, kept once per picture in the document, and the
//! inline images in text that show them.
//!
//! An inline image is one [`IMAGE_CHAR`] in a run whose
//! [`RunProps::image`](crate::RunProps::image) names the picture and the
//! size to show it at, so it moves, copies and undoes with the text around
//! it.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// The character that stands for an inline image in run text: U+FFFC
/// OBJECT REPLACEMENT CHARACTER.
pub const IMAGE_CHAR: char = '\u{FFFC}';

/// Identifier of a picture in [`Document::images`](crate::Document::images).
/// Displayed and parsed as `img<number>`, for example `img3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImageId(pub u64);

impl fmt::Display for ImageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "img{}", self.0)
    }
}

impl FromStr for ImageId {
    type Err = std::num::ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix("img").unwrap_or(s).parse().map(ImageId)
    }
}

/// How a picture's bytes are encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Webp,
    Tiff,
    Svg,
}

impl ImageFormat {
    /// The format of the bytes, judged by their signature.
    pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
        let starts = |signature: &[u8]| bytes.starts_with(signature);
        if starts(b"\x89PNG\r\n\x1a\n") {
            Some(ImageFormat::Png)
        } else if starts(b"\xFF\xD8\xFF") {
            Some(ImageFormat::Jpeg)
        } else if starts(b"GIF87a") || starts(b"GIF89a") {
            Some(ImageFormat::Gif)
        } else if starts(b"BM") && bytes.len() > 26 {
            Some(ImageFormat::Bmp)
        } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            Some(ImageFormat::Webp)
        } else if starts(b"II*\0") || starts(b"MM\0*") {
            Some(ImageFormat::Tiff)
        } else {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
            head.contains("<svg").then_some(ImageFormat::Svg)
        }
    }

    /// The format a file extension names, ignoring case.
    pub fn from_extension(extension: &str) -> Option<ImageFormat> {
        match extension.to_ascii_lowercase().as_str() {
            "png" => Some(ImageFormat::Png),
            "jpg" | "jpeg" | "jpe" => Some(ImageFormat::Jpeg),
            "gif" => Some(ImageFormat::Gif),
            "bmp" => Some(ImageFormat::Bmp),
            "webp" => Some(ImageFormat::Webp),
            "tif" | "tiff" => Some(ImageFormat::Tiff),
            "svg" => Some(ImageFormat::Svg),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpeg",
            ImageFormat::Gif => "gif",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Webp => "webp",
            ImageFormat::Tiff => "tiff",
            ImageFormat::Svg => "svg",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Gif => "image/gif",
            ImageFormat::Bmp => "image/bmp",
            ImageFormat::Webp => "image/webp",
            ImageFormat::Tiff => "image/tiff",
            ImageFormat::Svg => "image/svg+xml",
        }
    }
}

/// A picture's data. A document keeps each picture once, however often its
/// text shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure: Option<Arc<crate::figure::Figure>>,
    /// Original and recipe for this preview. A copy of the picture can be
    /// edited independently without changing other uses of the same image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editing: Option<Arc<crate::photo::Photo>>,
    pub format: ImageFormat,
    /// Width in pixels, or 0 if the data does not say.
    pub width: u32,
    /// Height in pixels, or 0 if the data does not say.
    pub height: u32,
    /// The encoded picture. A document's JSON leaves it out; file formats
    /// store it beside the JSON.
    #[serde(skip)]
    pub bytes: Arc<[u8]>,
}

impl ImageData {
    /// A picture in the given format, its size read from the data.
    pub fn new(format: ImageFormat, bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes = bytes.into();
        let (width, height) = pixel_size(format, &bytes).unwrap_or((0, 0));
        ImageData {
            figure: None,
            editing: None,
            format,
            width,
            height,
            bytes,
        }
    }

    /// A picture in whatever format its signature shows, or `None` for data
    /// Kernova does not know as a picture.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Option<Self> {
        let bytes = bytes.into();
        Some(ImageData::new(ImageFormat::sniff(&bytes)?, bytes))
    }

    /// The size to show the picture at when nothing else says, in points:
    /// its pixels at 96 per inch, as Word places a picture.
    pub fn natural_size(&self) -> (f32, f32) {
        if let Some(figure) = &self.figure {
            return figure.size();
        }
        if self.width == 0 || self.height == 0 {
            return (144.0, 108.0);
        }
        (self.width as f32 * 0.75, self.height as f32 * 0.75)
    }
}

/// How the text flows around a picture anchored to a character in the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureWrap {
    Square,
    /// Exclude each row's outer silhouette, filling holes.
    Tight,
    /// Leave wide enough transparent gaps within the silhouette available.
    Through,
    TopBottom,
    Behind,
    Front,
}

impl PictureWrap {
    pub fn uses_contour(self) -> bool {
        matches!(self, Self::Tight | Self::Through)
    }

    pub fn wraps_text(self) -> bool {
        !matches!(self, Self::Behind | Self::Front)
    }
}

/// Side of a square, tight or through drawing on which Word permits text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WrapSide {
    #[default]
    Both,
    Left,
    Right,
    Largest,
}

/// An outline edited in Word, in 21600ths of the picture dimensions. The
/// vertices are relative to the frame, so moving and resizing preserve them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<(i32, i32)>")]
pub struct WrapPolygon(Vec<(i32, i32)>);

impl WrapPolygon {
    pub const MAX_POINTS: usize = 4096;

    pub fn points(&self) -> &[(i32, i32)] {
        &self.0
    }
}

impl TryFrom<Vec<(i32, i32)>> for WrapPolygon {
    type Error = &'static str;

    fn try_from(mut points: Vec<(i32, i32)>) -> Result<Self, Self::Error> {
        if !(3..=Self::MAX_POINTS).contains(&points.len()) {
            return Err("invalid wrap polygon length");
        }
        if points.first() != points.last() {
            if points.len() == Self::MAX_POINTS {
                return Err("too many wrap points");
            }
            points.push(points[0]);
        }
        let (x, y) = points[0];
        let Some(&(a, b)) = points.iter().find(|&&p| p != (x, y)) else {
            return Err("empty wrap polygon");
        };
        let diff = |u: i32, v: i32| i128::from(u) - i128::from(v);
        if points
            .iter()
            .all(|&(u, v)| diff(u, x) * diff(b, y) == diff(v, y) * diff(a, x))
        {
            return Err("collinear wrap points");
        }
        Ok(Self(points))
    }
}

/// Reference for one axis of a Word drawing. Interactive placement uses the
/// page. Imported drawings can also follow their paragraph, line or column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureReference {
    Page,
    Margin,
    Column,
    Paragraph,
    Character,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PictureOffset {
    Points(f32),
    Start,
    Center,
    End,
}

/// All lengths are in points. Offsets and distances belong to an occurrence,
/// never to the shared bitmap. The anchor stays in the text for undo and copy.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PicturePlacement {
    pub horizontal: (PictureReference, PictureOffset),
    pub vertical: (PictureReference, PictureOffset),
    pub wrap: PictureWrap,
    #[serde(default)]
    pub side: WrapSide,
    /// DrawingML relativeHeight. Equal values are ordered by anchor.
    #[serde(default = "PicturePlacement::default_layer")]
    pub layer: u32,
    /// A nonzero id joins floating pictures on the same page.
    #[serde(default)]
    pub group: u64,
    /// Clearances on the left, top, right and bottom, respectively.
    pub distances: [f32; 4],
}

impl PicturePlacement {
    pub const fn default_layer() -> u32 {
        251_658_240
    }

    pub fn moves_with_text(&self) -> bool {
        matches!(
            self.vertical.0,
            PictureReference::Paragraph | PictureReference::Line
        )
    }

    pub fn on_page(x: f32, y: f32, wrap: PictureWrap) -> Self {
        Self {
            horizontal: (PictureReference::Page, PictureOffset::Points(x)),
            vertical: (PictureReference::Page, PictureOffset::Points(y)),
            wrap,
            side: WrapSide::Both,
            layer: Self::default_layer(),
            group: 0,
            distances: [9., 0., 9., 0.],
        }
    }
}

/// A picture occurrence and its size in points. Without a placement it
/// occupies space on the baseline, as in older native documents.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct InlineImage {
    pub image: ImageId,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<PicturePlacement>,
}

impl InlineImage {
    /// The picture at its natural size, made smaller to fit `max_width`
    /// points if it is wider.
    pub fn fitting(image: ImageId, data: &ImageData, max_width: f32) -> Self {
        let (mut width, mut height) = data.natural_size();
        if width > max_width && max_width > 0.0 {
            height *= max_width / width;
            width = max_width;
        }
        InlineImage {
            placement: None,
            image,
            width,
            height,
        }
    }
}

/// The size in pixels that a picture's header gives.
fn pixel_size(format: ImageFormat, bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let le16 = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let le32 = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let le24 = |at: usize| {
        let b = bytes.get(at..at + 3)?;
        Some(u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16))
    };
    match format {
        ImageFormat::Png => Some((be32(16)?, be32(20)?)),
        ImageFormat::Gif => Some((u32::from(le16(6)?), u32::from(le16(8)?))),
        ImageFormat::Bmp => {
            let width = i32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
            let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?);
            Some((width.unsigned_abs(), height.unsigned_abs()))
        }
        ImageFormat::Jpeg => {
            // Walk the segments to the frame header (SOF0 to SOF15, apart
            // from DHT, JPG and DAC).
            let mut at = 2;
            loop {
                while bytes.get(at) == Some(&0xFF) && bytes.get(at + 1) == Some(&0xFF) {
                    at += 1;
                }
                if bytes.get(at) != Some(&0xFF) {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    return Some((u32::from(be16(at + 7)?), u32::from(be16(at + 5)?)));
                }
                at += 2 + usize::from(be16(at + 2)?);
            }
        }
        ImageFormat::Webp => match bytes.get(12..16)? {
            b"VP8 " => Some((u32::from(le16(26)? & 0x3FFF), u32::from(le16(28)? & 0x3FFF))),
            b"VP8L" => {
                let bits = le32(21)?;
                Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        },
        ImageFormat::Tiff | ImageFormat::Svg => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 3 × 2 PNG, for tests that need a real picture.
    pub(crate) fn tiny_png() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&3u32.to_be_bytes());
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn sizes_are_read_from_headers() {
        let png = ImageData::from_bytes(tiny_png()).unwrap();
        assert_eq!(
            (png.format, png.width, png.height),
            (ImageFormat::Png, 3, 2)
        );
        assert_eq!(png.natural_size(), (2.25, 1.5));

        let gif = b"GIF89a\x05\x00\x04\x00rest".to_vec();
        let gif = ImageData::from_bytes(gif).unwrap();
        assert_eq!((gif.width, gif.height), (5, 4));

        // SOI, an APP0 segment of 4 bytes, then SOF0 of 600 × 400.
        let jpeg: Vec<u8> = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01,
            0x90, 0x02, 0x58, 0x03,
        ];
        let jpeg = ImageData::from_bytes(jpeg).unwrap();
        assert_eq!(
            (jpeg.format, jpeg.width, jpeg.height),
            (ImageFormat::Jpeg, 600, 400)
        );

        assert!(ImageData::from_bytes(b"plain text".to_vec()).is_none());
        assert_eq!("img7".parse::<ImageId>(), Ok(ImageId(7)));
        assert_eq!(ImageId(7).to_string(), "img7");
    }

    #[test]
    fn wide_pictures_fit_the_text() {
        let data = ImageData {
            width: 1600,
            height: 800,
            ..ImageData::from_bytes(tiny_png()).unwrap()
        };
        let image = InlineImage::fitting(ImageId(1), &data, 400.0);
        assert_eq!((image.width, image.height), (400.0, 200.0));
    }
}
