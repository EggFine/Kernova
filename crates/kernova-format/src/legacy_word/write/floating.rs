//! [MS-DOC] PlcSpaMom locates each floating drawing at a character in the
//! main story. DggInfo contains the corresponding OfficeArt shapes and
//! a shared blip store. Delayed blips follow the SEPX records in WordDocument.
use super::binary::{Bytes, File, ImageLocation, LIMIT};
use super::pictures::{encoding, header};
use super::{COMPLEX, Document, MAX_FILE_SIZE, Result};
use kernova_document::{
    InlineImage, PictureOffset, PicturePlacement, PictureReference, PictureWrap, WrapPolygon,
    WrapSide,
};
use md5::{Digest, Md5};
use std::collections::BTreeMap;

pub(super) struct Drawing {
    pub cp: u32,
    pub pic: InlineImage,
    pub pos: PicturePlacement,
    pub outline: Option<std::sync::Arc<WrapPolygon>>,
}

fn container(dst: &mut Vec<u8>, kind: u16, children: Vec<u8>) {
    header(dst, 15, 0, kind, children.len());
    dst.extend(children);
}

fn axis((reference, align): (PictureReference, PictureOffset)) -> (u32, u32, i32) {
    let origin = match reference {
        PictureReference::Margin => 0,
        PictureReference::Page => 1,
        PictureReference::Paragraph | PictureReference::Column => 2,
        PictureReference::Line | PictureReference::Character => 3,
    };
    let (alignment, offset) = match align {
        PictureOffset::Points(points) => (0, (points * 20.).round() as i32),
        PictureOffset::Start => (1, 0),
        PictureOffset::Center => (2, 0),
        PictureOffset::End => (3, 0),
    };
    (origin, alignment, offset)
}

impl Drawing {
    fn properties(
        &self,
        id: u32,
        blip: u32,
        bytes: &std::sync::Arc<[u8]>,
        spa: &mut Vec<u8>,
        group: &mut Vec<u8>,
    ) {
        let (from_x, align_x, x) = axis(self.pos.horizontal);
        let (from_y, align_y, y) = axis(self.pos.vertical);
        let (wrap, behind) = match self.pos.wrap {
            PictureWrap::Square => (2, false),
            PictureWrap::Tight => (4, false),
            PictureWrap::Through => (5, false),
            PictureWrap::TopBottom => (1, false),
            PictureWrap::Front => (3, false),
            PictureWrap::Behind => (3, true),
        };
        // The right and bottom edges in an SPA are inclusive twips.
        spa.long(id);
        spa.long(x as u32);
        spa.long(y as u32);
        for (origin, length) in [(x, self.pic.width), (y, self.pic.height)] {
            let n = ((length * 20.).round() as i32).max(1);
            spa.long(origin.saturating_add(n - 1) as u32);
        }
        let side = match self.pos.side {
            WrapSide::Both => 0,
            WrapSide::Left => 1,
            WrapSide::Right => 2,
            WrapSide::Largest => 3,
        };
        let in_header = u16::from(id >= 2048);
        spa.word(in_header | 0x14 | (wrap << 5) | (side << 9) | if behind { 0x4000 } else { 0 });
        spa.long(0);
        let mut shape = Vec::new();
        header(&mut shape, 2, 75, 0xf00a, 8);
        shape.long(id);
        shape.long(0xa00);
        let [l, t, r, b] = self.pos.distances.map(|v| (v * 12700.).round() as u32);
        let mut properties = vec![
            (0x4104, blip),
            (0x01bf, 0x100010),
            (0x01ff, 0x80000),
            (0x0384, l),
            (0x0385, t),
            (0x0386, r),
            (0x0387, b),
            (0x03bf, if behind { 0x200020 } else { 0x200000 }),
        ];
        let mut polygon = Vec::new();
        if self.pos.wrap.uses_contour() {
            // OfficeArt pWrapPolygonVertices is an array of signed pairs.
            let generated;
            let path = if let Some(poly) = &self.outline {
                poly.points()
            } else {
                generated = kernova_ooxml::wrap::polygon(
                    Some(bytes),
                    self.pos.wrap == PictureWrap::Through,
                );
                &generated
            };
            polygon.word(path.len() as u16);
            polygon.word(path.len() as u16);
            polygon.word(8);
            for &(x, y) in path {
                polygon.long(x as u32);
                polygon.long(y as u32);
            }
            properties.insert(3, (0x8383, polygon.len() as u32));
        }
        header(
            &mut shape,
            3,
            properties.len() as u16,
            0xf00b,
            properties.len() * 6 + polygon.len(),
        );
        for (key, value) in properties {
            shape.word(key);
            shape.long(value);
        }
        shape.extend(polygon);
        header(&mut shape, 3, 5, 0xf122, 30);
        for (key, value) in [
            (0x038f, align_x),
            (0x0390, from_x),
            (0x0391, align_y),
            (0x0392, from_y),
            (0x03bf, 0x80000000),
        ] {
            shape.word(key);
            shape.long(value);
        }
        header(&mut shape, 0, 0, 0xf010, 4);
        shape.long(0);
        header(&mut shape, 0, 0, 0xf011, 4);
        shape.long(1);
        container(group, 0xf004, shape);
    }
}

pub(super) fn write(
    file: &mut File,
    doc: &Document,
    drawings: &[Drawing],
    main_count: usize,
    header_start: u32,
    limit: u32,
) -> Result<()> {
    if drawings.is_empty() {
        return Ok(());
    }
    // One ID cluster per story, each including its group patriarch.
    let (body, edges) = drawings.split_at(main_count);
    if body.len() > 1023 || edges.len() > 1023 {
        return Err(LIMIT);
    }
    let mut store = Vec::new();
    let mut ids = BTreeMap::new();
    for drawing in drawings {
        *ids.entry(drawing.pic.image).or_insert(0u32) += 1;
    }
    for (index, (&id, number)) in ids.iter_mut().enumerate() {
        let image = doc.image(id).ok_or(COMPLEX)?;
        let (kind, tag, instance) = encoding(image)?;
        let bytes = &image.bytes;
        if bytes.is_empty() || file.word.len() + bytes.len() + 25 > MAX_FILE_SIZE as usize {
            return Err(LIMIT);
        }
        let uid = Md5::digest(bytes);
        header(&mut store, 2, u16::from(kind), 0xf007, 36);
        store.extend([kind, kind]);
        store.extend_from_slice(&uid);
        store.word(0xff);
        store.long((25 + bytes.len()) as u32);
        store.long(*number);
        store.long(file.word.len() as u32);
        store.long(0);
        *number = index as u32 + 1;
        header(&mut file.word, 0, instance, tag, 17 + bytes.len());
        file.word.extend_from_slice(&uid);
        file.word.push(0xff);
        file.images.insert(
            id,
            ImageLocation::Word {
                at: file.word.len(),
                len: bytes.len(),
            },
        );
        file.word.extend_from_slice(bytes);
    }
    let mut dgg = Vec::new();
    let mut groups = vec![(body, 0u32)];
    if !edges.is_empty() {
        groups.push((edges, header_start));
    }
    let n = groups.len() as u32;
    let next = n * 1024 + groups[n as usize - 1].0.len() as u32 + 1;
    header(&mut dgg, 0, 0, 0xf006, 16 + groups.len() * 8);
    for n in [next, n + 1, drawings.len() as u32 + n, n] {
        dgg.long(n);
    }
    for (i, (items, _)) in groups.iter().enumerate() {
        dgg.long(i as u32 + 1);
        dgg.long(items.len() as u32 + 1);
    }
    header(&mut dgg, 15, ids.len() as u16, 0xf001, store.len());
    dgg.extend(store);
    let mut content = Vec::new();
    container(&mut content, 0xf000, dgg);
    for (i, (drawings, start)) in groups.into_iter().enumerate() {
        // OfficeArtWordDrawing 0 is the main story, 1 is the combined header
        // and footer story. Each PLC has its own character-position origin.
        content.push(i as u8);
        let base = 1024 * (i as u32 + 1);
        let count = drawings.len() as u32 + 1;
        let mut dg = Vec::new();
        header(&mut dg, 0, i as u16 + 1, 0xf008, 8);
        dg.long(count);
        dg.long(base + count - 1);
        let mut group = Vec::new();
        let mut root = Vec::new();
        header(&mut root, 1, 0, 0xf009, 16);
        root.extend([0; 16]);
        header(&mut root, 2, 0, 0xf00a, 8);
        root.long(base);
        root.long(5);
        container(&mut group, 0xf004, root);
        let mut spa = Vec::new();
        for drawing in drawings {
            spa.long(drawing.cp - start);
        }
        spa.long(limit + 1);
        // SPA records must be in text order. Shape containers, linked by
        // their IDs, give the paint order independently of the anchors.
        let mut layers = Vec::with_capacity(drawings.len());
        for (index, drawing) in drawings.iter().enumerate() {
            let mut shape = Vec::new();
            drawing.properties(
                base + 1 + index as u32,
                ids[&drawing.pic.image],
                &doc.image(drawing.pic.image).ok_or(COMPLEX)?.bytes,
                &mut spa,
                &mut shape,
            );
            layers.push((drawing.pos.layer, shape));
        }
        layers.sort_by_key(|(layer, _)| *layer);
        for (_, shape) in layers {
            group.extend(shape);
        }
        container(&mut dg, 0xf003, group);
        container(&mut content, 0xf002, dg);
        if !drawings.is_empty() {
            file.part(40 + i, &spa);
        }
    }
    file.part(50, &content);
    Ok(())
}
