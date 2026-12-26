//! Inline PICF followed by OfficeArtInlineSpContainer and a single
//! OfficeArtFBSE with its embedded blip. The actual encoded bytes follow
//! the tag, without recompression or a link to a local file.
use super::{
    Error, Result,
    binary::{Bytes, LIMIT, put16, put32},
    formatting::twips,
};
use kernova_document::{ImageData, ImageFormat, InlineImage};
use md5::{Digest, Md5};
use std::io::Cursor;

/// Word 97 has no GIF or WebP blip. Convert static pictures to lossless
/// PNG, including BMPs with their file header. Never discard animation.
pub(super) fn compatible(image: &ImageData) -> Result<ImageData> {
    use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat as Codec};
    const BAD: Error = Error::WriteDoc("图片无法完整转换为 PNG，请检查图片或另存为 .docx。");
    const MAX_ALLOC: u64 = 128 * 1024 * 1024;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    let input = Cursor::new(image.bytes.as_ref());
    let decoded = match image.format {
        ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(input).map_err(|_| BAD)?;
            decoder.set_limits(limits).map_err(|_| BAD)?;
            let mut frames = decoder.into_frames();
            let frame = frames.next().ok_or(BAD)?.map_err(|_| BAD)?;
            if frames.next().is_some() {
                return Err(BAD);
            }
            DynamicImage::ImageRgba8(frame.into_buffer())
        }
        ImageFormat::Webp => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(input).map_err(|_| BAD)?;
            if decoder.has_animation() || decoder.total_bytes() > MAX_ALLOC {
                return Err(BAD);
            }
            decoder.set_limits(limits).map_err(|_| BAD)?;
            DynamicImage::from_decoder(decoder).map_err(|_| BAD)?
        }
        ImageFormat::Bmp => {
            let mut reader = image::ImageReader::with_format(input, Codec::Bmp);
            reader.limits(limits);
            reader.decode().map_err(|_| BAD)?
        }
        _ => return Ok(image.clone()),
    };
    let mut output = Cursor::new(Vec::new());
    decoded.write_to(&mut output, Codec::Png).map_err(|_| BAD)?;
    Ok(ImageData::new(ImageFormat::Png, output.into_inner()))
}

pub(super) fn header(dst: &mut Vec<u8>, version: u16, instance: u16, kind: u16, size: usize) {
    dst.word((instance << 4) | version);
    dst.word(kind);
    dst.long(size as u32);
}

pub(super) fn encoding(image: &ImageData) -> Result<(u8, u16, u16)> {
    Ok(match image.format {
        ImageFormat::Jpeg => (5u8, 0xf01d, 0x46a),
        ImageFormat::Png => (6, 0xf01e, 0x6e0),
        ImageFormat::Tiff => (17, 0xf029, 0x6e4),
        _ => {
            return Err(Error::WriteDoc(
                "此图片格式无法直接写入旧版 Word，请改用 PNG、JPEG 或另存为 .docx。",
            ));
        }
    })
}

pub(super) fn picture(
    dst: &mut Vec<u8>,
    id: u32,
    image: &ImageData,
    place: InlineImage,
) -> Result<usize> {
    let (kind, tag, instance) = encoding(image)?;
    let bytes = &image.bytes;
    if bytes.is_empty() || dst.len() + bytes.len() + 256 > super::MAX_FILE_SIZE as usize {
        return Err(LIMIT);
    }
    let start = dst.len();
    dst.resize(start + 68, 0);
    put16(dst, start + 4, 68);
    put16(dst, start + 6, 100);
    for (index, points) in [(0, place.width), (1, place.height)] {
        put16(dst, start + 28 + index * 2, twips(points).max(1));
        put16(dst, start + 32 + index * 2, 1000);
    }

    let mut shape = Vec::new();
    header(&mut shape, 2, 75, 0xf00a, 8);
    shape.long(1024 + id);
    shape.long(0xa00);
    header(&mut shape, 3, 3, 0xf00b, 18);
    for (key, value) in [(0x4104, 1), (0x01bf, 0x100000), (0x01ff, 0x80000)] {
        shape.word(key);
        shape.long(value);
    }
    header(&mut shape, 0, 0, 0xf010, 4);
    shape.long(0x80000000);
    header(dst, 15, 0, 0xf004, shape.len());
    dst.extend(shape);
    // The OfficeArt UID identifies the blip for the reader's image cache.
    let uid = Md5::digest(bytes);
    let size = 25 + bytes.len();
    header(dst, 2, u16::from(kind), 0xf007, 36 + size);
    dst.extend([kind, kind]);
    dst.extend_from_slice(&uid);
    dst.word(0xff);
    dst.long(size as u32);
    dst.long(1);
    dst.long(0);
    dst.long(0);
    header(dst, 0, instance, tag, 17 + bytes.len());
    dst.extend_from_slice(&uid);
    dst.push(0xff);
    let at = dst.len();
    dst.extend_from_slice(bytes);
    let len = (dst.len() - start) as u32;
    put32(dst, start, len);
    Ok(at)
}
