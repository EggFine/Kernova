//! Recover ungrouped bitmap drawings in body, headers and footers. Match SPA records
//! to shape IDs, then to blip indices. Text boxes also have an SPA and must
//! never be interpreted as pictures.
use super::{offset, short};
use kernova_document::{
    ImageData, ImageId, InlineImage, PictureOffset, PicturePlacement, PictureReference,
    PictureWrap, WrapPolygon, WrapSide,
};
use kernova_ooxml::{
    OpcError,
    edit::Editor,
    tree::{Elem, Item, fragment},
};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Seek, SeekFrom, Write};

#[derive(Default)]
pub(in crate::legacy_word) struct Drawings {
    anchors: Vec<(usize, char, InlineImage, Option<WrapPolygon>)>,
    images: HashMap<ImageId, ImageData>,
}

fn record(bytes: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let length = offset(bytes, 4)?;
    let (content, next) = bytes.get(8..)?.split_at_checked(length)?;
    Some((short(bytes, 2)?, content, next))
}

fn children(mut bytes: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let (kind, data, rest) = record(bytes)?;
        bytes = rest;
        Some((kind, data))
    })
}

fn child(bytes: &[u8], kind: u16) -> Option<&[u8]> {
    children(bytes)
        .find(|(tag, _)| *tag == kind)
        .map(|(_, data)| data)
}

fn bitmap<'a>(store: &'a [u8], word: &'a [u8]) -> Option<&'a [u8]> {
    let at = offset(store, 28)?;
    let delayed = if store.len() > 36 {
        store.get(36 + usize::from(store[33])..)?
    } else {
        word.get(at..)?
    };
    let (kind, blip, _) = record(delayed)?;
    if !matches!(kind, 0xf01d | 0xf01e | 0xf029) {
        return None;
    }
    let dual_uid = (short(delayed, 0)? >> 4) & 1;
    blip.get(17 + 16 * usize::from(dual_uid)..)
}

/// OfficeArt IMsoArray. Some writers use truncated signed 16-bit pairs.
fn vertices(bytes: &[u8]) -> Option<WrapPolygon> {
    let count = usize::from(short(bytes, 0)?);
    if !(3..=WrapPolygon::MAX_POINTS).contains(&count) {
        return None;
    }
    let stride = match short(bytes, 4)? {
        8 => 8,
        4 | 0xfff0 => 4,
        _ => return None,
    };
    let coordinate = |pos| {
        if stride == 8 {
            Some(offset(bytes, pos)? as i32)
        } else {
            Some(i32::from(short(bytes, pos)? as i16))
        }
    };
    let mut points = Vec::with_capacity(count);
    for i in 0..count {
        let start = 6 + i * stride;
        points.push((coordinate(start)?, coordinate(start + stride / 2)?));
    }
    WrapPolygon::try_from(points).ok()
}

fn picture(spa: &[u8], mut shape: &[u8]) -> Option<(InlineImage, Option<WrapPolygon>)> {
    let mut props = HashMap::new();
    let mut behind = false;
    let mut outline = None;
    while !shape.is_empty() {
        let count = usize::from(short(shape, 0)? >> 4);
        let (kind, data, rest) = record(shape)?;
        shape = rest;
        if matches!(kind, 0xf00b | 0xf121 | 0xf122) {
            // Only the first recInstance entries are property headers.
            // Variable-length values follow all of them.
            let mut complex = data.get(count * 6..)?;
            for item in data.get(..count * 6)?.as_chunks::<6>().0 {
                let key = short(item, 0)?;
                let value = offset(item, 2)?;
                if key & 0x8000 != 0 {
                    // A damaged optional path must not hide the image.
                    if let Some((part, rest)) = complex.split_at_checked(value) {
                        if key & 0x3fff == 0x0383 {
                            outline = vertices(part);
                        }
                        complex = rest;
                    } else {
                        complex = &[];
                    }
                    continue;
                }
                // Each Group Shape Boolean Properties record only sets
                // the flags it masks in the high word. LibreOffice also
                // writes one in the tertiary table for layoutInCell.
                if key == 0x03bf && value & 0x0020_0000 != 0 {
                    behind = value & 0x20 != 0;
                }
                props.insert(key, value);
            }
        }
    }
    let image = ImageId(*props.get(&0x4104)? as u64);
    let flags = short(spa, 20)?;
    let wrap = match (flags >> 5) & 15 {
        1 => PictureWrap::TopBottom,
        3 if (flags & 0x4000) != 0 || behind => PictureWrap::Behind,
        3 => PictureWrap::Front,
        4 => PictureWrap::Tight,
        5 => PictureWrap::Through,
        _ => PictureWrap::Square,
    };
    let axis = |key, at| {
        let align = props.get(&key).copied().unwrap_or(0);
        let reference = match props.get(&(key + 1)).copied().unwrap_or(1) {
            0 => PictureReference::Margin,
            2 if at == 4 => PictureReference::Column,
            2 => PictureReference::Paragraph,
            3 if at == 4 => PictureReference::Character,
            3 => PictureReference::Line,
            _ => PictureReference::Page,
        };
        let first = offset(spa, at)? as i32;
        let last = offset(spa, at + 8)? as i32;
        let width = last.checked_sub(first)?.checked_add(1)?;
        if !(1..=31680).contains(&width) {
            return None;
        }
        let side = match align {
            1 | 4 => PictureOffset::Start,
            2 => PictureOffset::Center,
            3 | 5 => PictureOffset::End,
            _ => PictureOffset::Points(first as f32 / 20.),
        };
        Some(((reference, side), width as f32 / 20.))
    };
    let (horizontal, width) = axis(0x038f, 4)?;
    let (vertical, height) = axis(0x0391, 8)?;
    let mut pos = PicturePlacement::on_page(0., 0., wrap);
    pos.side = match (flags >> 9) & 15 {
        1 => WrapSide::Left,
        2 => WrapSide::Right,
        3 => WrapSide::Largest,
        _ => WrapSide::Both,
    };
    pos.horizontal = horizontal;
    pos.vertical = vertical;
    for (index, gap) in pos.distances.iter_mut().enumerate() {
        if let Some(n) = props.get(&(0x0384 + index as u16)) {
            *gap = *n as f32 / 12700.;
        }
    }
    Some((
        InlineImage {
            image,
            width,
            height,
            placement: Some(pos),
        },
        outline.filter(|_| wrap.uses_contour()),
    ))
}

impl Drawings {
    pub(super) fn read(
        word: &[u8],
        start: usize,
        main: &[u8],
        plc: &[u8],
        art: &[u8],
        story: u8,
    ) -> Option<Self> {
        let (kind, group, rest) = record(art)?;
        if kind != 0xf000 {
            return None;
        }
        let store = child(group, 0xf001)?;
        let blips = children(store)
            .take(4095)
            .map(|(kind, data)| (kind == 0xf007).then(|| bitmap(data, word)).flatten())
            .collect::<Vec<_>>();
        let mut shapes = HashMap::new();
        let mut rest = rest;
        while let Some((&label, data)) = rest.split_first() {
            let (tag, dg, more) = record(data)?;
            rest = more;
            if label != story || tag != 0xf002 {
                continue;
            }
            for (tag, shape) in children(child(dg, 0xf003)?).take(4096) {
                if tag == 0xf004
                    && let Some(id) = child(shape, 0xf00a).and_then(|sp| offset(sp, 0))
                {
                    shapes.insert(id, (shapes.len(), shape));
                }
            }
        }
        let n = plc.len().checked_sub(4)? / 30;
        if plc.len() != 4 + n * 30 || n > 4095 || shapes.is_empty() {
            return None;
        }
        let occupied: HashSet<_> = main
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .filter(|unit| (0xe000..=0xf8ff).contains(unit))
            .collect();
        let mut markers = (0xe000..=0xf8ff).filter(|c| !occupied.contains(c));
        let mut found = Self::default();
        let mut budget = word.len() + art.len();
        let mut previous = None;
        let mut layers = Vec::new();
        for i in 0..n {
            let cp = offset(plc, 4 * i)?;
            let spa = plc.get((n + 1) * 4 + i * 26..)?.get(..26)?;
            if previous.is_some_and(|p| cp <= p) || short(main, cp.checked_mul(2)?) != Some(8) {
                continue;
            }
            previous = Some(cp);
            let Some(&(layer, shape)) = shapes.get(&offset(spa, 0)?) else {
                continue;
            };
            let Some((pic, outline)) = picture(spa, shape) else {
                continue;
            };
            let Some(&Some(bytes)) = blips.get((pic.image.0 as usize).wrapping_sub(1)) else {
                continue;
            };
            if let std::collections::hash_map::Entry::Vacant(entry) = found.images.entry(pic.image)
            {
                budget = budget.checked_sub(bytes.len())?;
                let Some(data) = ImageData::from_bytes(bytes) else {
                    continue;
                };
                entry.insert(data);
            }
            let marker = char::from_u32(u32::from(markers.next()?))?;
            found.anchors.push((start + 2 * cp, marker, pic, outline));
            layers.push(layer);
        }
        if !layers.is_sorted() {
            for ((_, _, pic, _), layer) in found.anchors.iter_mut().zip(layers) {
                if let Some(pos) = &mut pic.placement {
                    pos.layer = PicturePlacement::default_layer() + layer as u32;
                }
            }
        }
        Some(found)
    }

    /// The converter drops drawing characters. Replace only identified
    /// Unicode anchors in a temporary copy with unused, same-width markers.
    pub(in crate::legacy_word) fn marked(&self, source: &[u8], edges: &Self) -> Option<Vec<u8>> {
        if self.anchors.is_empty() && edges.anchors.is_empty() {
            return None;
        }
        let mut file = cfb::CompoundFile::open(Cursor::new(source.to_vec())).ok()?;
        {
            let mut stream = file.open_stream("WordDocument").ok()?;
            for &(at, marker, _, _) in self.anchors.iter().chain(&edges.anchors) {
                stream.seek(SeekFrom::Start(at as u64)).ok()?;
                stream.write_all(&(marker as u16).to_le_bytes()).ok()?;
            }
        }
        file.flush().ok()?;
        Some(file.into_inner().into_inner())
    }

    pub(in crate::legacy_word) fn restore(
        &self,
        editor: &mut Editor,
        body: &mut Elem,
    ) -> Result<bool, OpcError> {
        let mut markers = self.anchors.iter().map(|v| v.1).collect();
        self.restore_part(editor, "word/document.xml", body, &mut markers)?;
        Ok(markers.is_empty())
    }

    pub(in crate::legacy_word) fn restore_edges(
        &self,
        editor: &mut Editor,
    ) -> Result<bool, OpcError> {
        if self.anchors.is_empty() {
            return Ok(true);
        }
        let mut markers = self.anchors.iter().map(|v| v.1).collect::<HashSet<_>>();
        for rel in editor.relationships("word/document.xml")? {
            if !rel.external
                && (rel.kind.ends_with("/header") || rel.kind.ends_with("/footer"))
                && let Some(mut tree) = editor.tree(&rel.target, &[])?
            {
                let before = markers.len();
                self.restore_part(editor, &rel.target, &mut tree.root, &mut markers)?;
                if markers.len() != before {
                    editor.put_tree(&rel.target, &tree)?;
                }
                if markers.is_empty() {
                    break;
                }
            }
        }
        Ok(markers.is_empty())
    }

    fn restore_part(
        &self,
        editor: &mut Editor,
        part: &str,
        body: &mut Elem,
        markers: &mut HashSet<char>,
    ) -> Result<(), OpcError> {
        if markers.is_empty() {
            return Ok(());
        }
        let mut present = HashSet::new();
        body.walk(&mut |text| {
            if text.is("w:t") {
                present.extend(text.text().chars().filter(|c| markers.contains(c)));
            }
        });
        if present.is_empty() {
            return Ok(());
        }
        let mut links = HashMap::new();
        let mut drawings = HashMap::new();
        for (i, &(_, marker, pic, ref outline)) in self.anchors.iter().enumerate() {
            if !present.contains(&marker) {
                continue;
            }
            let data = &self.images[&pic.image];
            let name = format!(
                "word/media/floating{}.{}",
                pic.image.0,
                data.format.extension()
            );
            if let std::collections::hash_map::Entry::Vacant(entry) = links.entry(pic.image) {
                let target = editor.add(&name, data.format.mime_type(), data.bytes.to_vec())?;
                entry.insert(editor.relate(
                    part,
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                    &target,
                    false,
                )?);
            }
            let xml = kernova_docx::picture_drawing(
                &pic,
                &links[&pic.image],
                &name,
                1_000_000 + i as u32,
                outline.as_ref(),
            );
            drawings.insert(marker, fragment(&xml, "", body.scope()));
        }
        body.walk_mut(&mut |run| {
            if !run.is("w:r")
                || !run
                    .children_named("w:t")
                    .any(|t| t.text().chars().any(|c| drawings.contains_key(&c)))
            {
                return;
            }
            let mut items = Vec::new();
            for item in std::mem::take(run.items_mut()) {
                let Some(t) = item.as_elem().filter(|e| e.is("w:t")) else {
                    items.push(item);
                    continue;
                };
                let text = t.text();
                let mut start = 0;
                let append = |items: &mut Vec<Item>, s: &str| {
                    if !s.is_empty() {
                        let mut part = t.clone();
                        part.set_attr("xml:space", "preserve");
                        part.set_text(s);
                        items.push(part.into());
                    }
                };
                for (at, c) in text.char_indices() {
                    if let Some(drawing) = drawings.remove(&c) {
                        markers.remove(&c);
                        append(&mut items, &text[start..at]);
                        items.extend(drawing);
                        start = at + c.len_utf8();
                    }
                }
                append(&mut items, &text[start..]);
            }
            *run.items_mut() = items;
        });
        Ok(())
    }
}
