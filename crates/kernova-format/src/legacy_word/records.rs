//! Supplemental formatting from Word 97–2003. rwml owns text extraction,
//! relationships and conversion. Missing or unfamiliar records leave its
//! results intact. All offsets here are byte offsets in the named stream.

use std::collections::HashMap;
use std::io::{Cursor, Read};
mod floating;
pub(super) mod lists;
mod review;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Faces {
    pub latin: Option<u16>,
    pub east_asia: Option<u16>,
    pub width: Option<u16>,
    pub spacing: Option<i16>,
    pub position: Option<i16>,
}

#[derive(Default)]
pub(super) struct Records {
    pub drawings: floating::Drawings,
    pub edge_drawings: floating::Drawings,
    pub review: Option<review::Review>,
    pub has_review: bool,
    /// Reference counts from PlcffndRef and PlcfendRef, respectively.
    pub note_counts: [usize; 2],
    pub main: Vec<Part>,
    pub margin: Option<Margin>,
    pub lists: lists::Lists,
    pub fonts: Vec<String>,
    pub default_faces: Faces,
    pub runs: HashMap<String, Option<Faces>>,
    pub pictures: Vec<Picture>,
    pub rows: Vec<Row>,
    data: Vec<u8>,
}

pub(super) struct Row {
    /// Explicit left margin positioning of a floating table (sprmTPc).
    pub position: Option<(i16, i16)>,
    /// Original widths in twips for rows with no cell borders.
    pub widths: Option<Vec<u16>>,
    /// The height of a row of vertical text, in twips.
    pub vertical_height: Option<u16>,
}

pub(super) enum Part {
    Text,
    Table,
    Blank { at: usize, size: u16, multiple: u16 },
}

pub(super) struct Margin {
    pub x: i32,
    pub y: i32,
    pub height: u32,
    pub text: String,
}

pub(super) struct Picture {
    pub cx: u32,
    pub cy: u32,
    range: std::ops::Range<usize>,
}

fn short(bytes: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(pos..)?.get(..2)?.try_into().ok()?,
    ))
}

fn offset(bytes: &[u8], pos: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(pos..)?.get(..4)?.try_into().ok()?) as usize)
}

fn utf16(bytes: &[u8]) -> Option<String> {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    char::decode_utf16(units).collect::<Result<_, _>>().ok()
}

impl Records {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).ok()?;
        let mut stream = |name| {
            let mut from = file.open_stream(name).ok()?;
            if from.len() > bytes.len() as u64 {
                return None;
            }
            let mut contents = Vec::new();
            from.read_to_end(&mut contents).ok()?;
            Some(contents)
        };
        let word = stream("/WordDocument")?;
        // [MS-DOC] FibBase, FibRgW97 and FibRgLw97. Do not assume the
        // location of the fc/lcb pairs for earlier versions of Word.
        if short(&word, 32)? != 14 || short(&word, 62)? != 22 || short(&word, 152)? < 16 {
            return None;
        }
        let table = stream(if short(&word, 10)? & 0x200 != 0 {
            "/1Table"
        } else {
            "/0Table"
        })?;
        let pairs = usize::from(short(&word, 152)?);
        let part = |index: usize| {
            if index >= pairs {
                return None;
            }
            let pos = 154 + 8 * index;
            table
                .get(offset(&word, pos)?..)?
                .get(..offset(&word, pos + 4)?)
        };
        let mut records = Self {
            fonts: part(15).and_then(font_names).unwrap_or_default(),
            // Stshi.rgftcStandardChpStsh: Latin, East Asian, other.
            default_faces: part(1)
                .filter(|style| short(style, 0).is_some_and(|n| n >= 18))
                .map(|style| Faces {
                    latin: short(style, 14),
                    east_asia: short(style, 16),
                    ..Faces::default()
                })
                .unwrap_or_default(),
            data: stream("/Data").unwrap_or_default(),
            ..Self::default()
        };
        // SttbfRMark is often populated even when there are no revisions.
        // Only the annotation story or actual change marks require repair.
        records.has_review = offset(&word, 92)? > 0;
        for (kind, ccp, index) in [(0, 80, 2), (1, 96, 46)] {
            if offset(&word, ccp)? > 0 {
                // Each PLC has n CPs and 2-byte descriptors plus a final CP.
                // A nonempty story without a usable PLC also merits a warning.
                records.note_counts[kind] = part(index)
                    .map_or(0, |p| p.len().saturating_sub(4) / 6)
                    .max(1);
            }
        }
        if let Some(clx) = part(33) {
            if let Some((at, main)) = piece(&word, clx, 0, offset(&word, 76)?) {
                records.main = body_parts(main, at);
                if let Some((plc, art)) = part(40).zip(part(50))
                    && !plc.is_empty()
                {
                    records.drawings =
                        floating::Drawings::read(&word, at, main, plc, art, 0).unwrap_or_default();
                }
            }
            if let Some((plc, art)) = part(41).zip(part(50))
                && !plc.is_empty()
                && let Some(cp) = offset(&word, 76)?.checked_add(offset(&word, 80)?)
                && let Some((at, text)) = piece(&word, clx, cp, offset(&word, 84)?)
            {
                records.edge_drawings =
                    floating::Drawings::read(&word, at, text, plc, art, 1).unwrap_or_default();
            }
            records.margin = part(40)
                .zip(part(56))
                .and_then(|(anchors, boxes)| margin_box(&word, clx, anchors, boxes));
        }
        records.lists = part(73)
            .zip(part(74))
            .and_then(|(defs, overrides)| {
                let levels = table
                    .get(offset(&word, 154 + 8 * 73)?..)?
                    .get(defs.len()..)?;
                lists::Lists::read(defs, levels, overrides)
            })
            .unwrap_or_default();
        let blanks: HashMap<usize, usize> = records
            .main
            .iter()
            .enumerate()
            .filter_map(|(i, part)| match part {
                Part::Blank { at, .. } => Some((*at, i)),
                _ => None,
            })
            .collect();
        if let Some(bins) = part(12) {
            let mut span = TextSpan::default();
            formatting(&word, bins, false, |at, text, props| {
                if let Some(&i) = blanks.get(&at)
                    && let Part::Blank { size, .. } = &mut records.main[i]
                    && let Some((_, value)) = properties(props).find(|(op, _)| *op == 0x4a43)
                {
                    *size = short(value, 0).unwrap_or_default();
                }
                let faces = records.read_sprms(text, props);
                span.feed(&word, at..at + text.len(), props, faces, &mut records);
            });
            span.flush(&word, &mut records);
        }
        if let Some(bins) = part(13) {
            formatting(&word, bins, true, |at, text, props| {
                records.lists.observe(text, props);
                let mut row = None;
                let mut height = 0;
                let mut anchors = None;
                let mut x = None;
                let mut y = 0;
                let mut vertical = false;
                let mut override_borders = false;
                for (op, value) in properties(props) {
                    match op {
                        0x6412 if short(value, 2) == Some(1) => {
                            if let Some(&i) = blanks.get(&at)
                                && let Part::Blank { multiple, .. } = &mut records.main[i]
                            {
                                *multiple = short(value, 0).unwrap_or_default();
                            }
                        }
                        0x9407 => height = (short(value, 0).unwrap_or(0) as i16).unsigned_abs(),
                        0x360d => anchors = value.first().copied(),
                        0x940e => x = short(value, 0).map(|n| n as i16),
                        0x940f => y = short(value, 0).unwrap_or_default() as i16,
                        0xd608 => {
                            // In a single-column TDefTable, the first TC80
                            // follows the count and the two cell boundaries.
                            vertical = value.first() == Some(&1)
                                && short(value, 5).is_some_and(|flags| flags & 4 != 0);
                            row = Some(borderless_row(value));
                        }
                        0xd605 | 0xd613 | 0xd620 | 0xd62f => override_borders = true,
                        _ => {}
                    }
                }
                if let Some(cells) = row {
                    records.rows.push(Row {
                        position: x
                            .filter(|x| *x < 0 && anchors == Some(0) && vertical)
                            .map(|x| (x, y)),
                        widths: cells.filter(|_| !override_borders),
                        vertical_height: vertical.then_some(height),
                    });
                }
            });
        }
        if records.has_review {
            records.review = review::Review::read(&word, &part);
        }
        Some(records)
    }

    fn read_sprms(&mut self, text: &[u8], props: &[u8]) -> Faces {
        let mut faces = Faces::default();
        for (op, value) in properties(props) {
            match op {
                0x0800 | 0x0801 if value == [1] => self.has_review = true,
                0x4a4f => faces.latin = short(value, 0),
                0x4a50 => faces.east_asia = short(value, 0),
                0x4852 => faces.width = short(value, 0).filter(|x| (1..=600).contains(x)),
                0x8840 => {
                    faces.spacing = short(value, 0)
                        .map(|v| v as i16)
                        .filter(|v| (-2000..=2000).contains(v))
                }
                0x4845 => {
                    faces.position = short(value, 0)
                        .map(|v| v as i16)
                        .filter(|v| (-3168..=3168).contains(v))
                }
                0x6a03 if !text.starts_with(&[8, 0]) => {
                    if let Some(picture) = offset(value, 0).and_then(|at| picture(&self.data, at)) {
                        self.pictures.push(picture);
                    }
                }
                _ => {}
            }
        }
        faces
    }

    fn remember(&mut self, text: &[u8], faces: Faces) {
        // Bound each individual run and split on paragraph/cell marks,
        // which may be included at either end of a CHPX.
        if !text.len().is_multiple_of(2) {
            return;
        }
        for units in text
            .as_chunks::<2>()
            .0
            .split(|unit| matches!(*unit, [13, 0] | [7, 0]))
        {
            if units.is_empty() || units.len() > 2048 {
                continue;
            }
            let Some(text) = utf16(units.as_flattened()) else {
                continue;
            };
            if text.chars().any(char::is_control) {
                continue;
            }
            // Conflicting occurrences are ambiguous regardless of order.
            let seen = self.runs.entry(text).or_insert(Some(faces));
            if *seen != Some(faces) {
                *seen = None;
            }
        }
    }

    #[cfg(test)]
    fn characters(&mut self, text: &[u8], props: &[u8]) {
        let faces = self.read_sprms(text, props);
        self.remember(text, faces);
    }

    pub fn matches(&self, picture: &Picture, image: &[u8]) -> bool {
        !image.is_empty() && self.data[picture.range.clone()].ends_with(image)
    }
}

/// LibreOffice starts a new CHPX at changes of script even if every
/// property is identical. The DOCX converter rejoins these into one w:t.
/// Keep byte offsets into WordDocument, never concatenate arbitrary strings.
#[derive(Default)]
struct TextSpan {
    range: std::ops::Range<usize>,
    properties: Vec<u8>,
    faces: Faces,
}
impl TextSpan {
    fn feed(
        &mut self,
        word: &[u8],
        range: std::ops::Range<usize>,
        props: &[u8],
        faces: Faces,
        records: &mut Records,
    ) {
        if self.range.end == range.start && self.properties == props && self.faces == faces {
            self.range.end = range.end;
        } else {
            self.flush(word, records);
            self.range = range;
            self.properties.clear();
            self.properties.extend_from_slice(props);
            self.faces = faces;
        }
    }
    fn flush(&self, word: &[u8], records: &mut Records) {
        if let Some(text) = word.get(self.range.clone()) {
            records.remember(text, self.faces);
        }
    }
}

/// SttbfFfn uses one-byte cbFfnM1 lengths. The name starts at byte
/// 40 of the FFN (including that length), before any alternate name.
fn font_names(bytes: &[u8]) -> Option<Vec<String>> {
    let count = short(bytes, 0)?;
    if short(bytes, 2)? != 0 {
        return None;
    }
    let mut tail = bytes.get(4..)?;
    let mut fonts = Vec::new();
    for _ in 0..count {
        let (entry, rest) = tail.split_at_checked(usize::from(*tail.first()?) + 1)?;
        let names = entry.get(40..)?;
        let read = |start: usize| {
            let bytes = names.get(2 * start..)?;
            let end = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .position(|unit| *unit == [0, 0])?;
            utf16(&bytes[..2 * end])
        };
        let name = read(0)?;
        if name.is_empty() || name.chars().any(char::is_control) {
            return None;
        }
        // The English Windows family name also works on systems where
        // font substitution does not recognize the local name. Use only
        // equivalent names, as an FFN alternate can be a different face.
        let alias = read(usize::from(entry[5])).filter(|alt| {
            matches!(
                (name.as_str(), alt.as_str()),
                ("宋体", "SimSun")
                    | ("黑体", "SimHei")
                    | ("等线", "DengXian")
                    | ("新宋体", "NSimSun")
                    | ("楷体", "KaiTi")
                    | ("仿宋", "FangSong")
                    | ("微软雅黑", "Microsoft YaHei")
            )
        });
        fonts.push(alias.unwrap_or(name));
        tail = rest;
    }
    Some(fonts)
}

/// PICF: target dimensions in twips, scaled in thousandths. Both
/// wp:extent and the picture transform use English Metric Units.
fn picture(data: &[u8], at: usize) -> Option<Picture> {
    let record = data.get(at..)?;
    let record = record.get(..offset(record, 0)?)?;
    if short(record, 4)? != 68 || short(record, 6)? != 100 || record.len() <= 68 {
        return None;
    }
    let extent = |pos| {
        let goal = short(record, pos)?;
        let scale = short(record, pos + 4)?;
        let emu = (u64::from(goal) * u64::from(scale) * 635 + 500) / 1000;
        (goal <= i16::MAX as u16 && (1..=i32::MAX as u64).contains(&emu)).then_some(emu as u32)
    };
    Some(Picture {
        cx: extent(28)?,
        cy: extent(30)?,
        range: at..at + record.len(),
    })
}

/// TDefTableOperand: cell boundaries followed by one TC80 per cell.
/// The four BRC80s occupy the last 16 bytes of each TC80.
fn borderless_row(value: &[u8]) -> Option<Vec<u16>> {
    let count = usize::from(*value.first()?);
    let cells = value.get(1 + 2 * (count + 1)..)?;
    if count == 0
        || cells.len() != count * 20
        || cells
            .as_chunks::<20>()
            .0
            .iter()
            .any(|cell| cell[4..].iter().any(|b| *b != 0))
    {
        return None;
    }
    let edge = |i: usize| short(value, 1 + i * 2).map(|v| v as i16);
    (0..count)
        .map(|i| {
            let width = edge(i + 1)?.checked_sub(edge(i)?)?;
            (width > 0).then_some(width as u16)
        })
        .collect()
}

/// PlcBteChpx/PlcBtePapx give 512-byte formatting pages. Their last
/// byte counts runs, their front maps file offsets to property records.
fn formatting(
    word: &[u8],
    bins: &[u8],
    paragraph: bool,
    mut visit: impl FnMut(usize, &[u8], &[u8]),
) -> Option<()> {
    let pages = bins.len().checked_sub(4)? / 8;
    if bins.len() != pages * 8 + 4 || pages > word.len() / 512 {
        return None;
    }
    let mut last = 0;
    for pn in bins[4 * (pages + 1)..].as_chunks::<4>().0 {
        let pos = (offset(pn, 0)? & 0x3fffff) * 512;
        let page = word.get(pos..)?.get(..512)?;
        let count = usize::from(page[511]);
        let stride = if paragraph { 13 } else { 1 };
        let entries = page.get(4 * (count + 1)..)?.get(..stride * count)?;
        for (index, entry) in entries.chunks_exact(stride).enumerate() {
            let start = offset(page, 4 * index)?;
            let end = offset(page, 4 * (index + 1))?;
            if start < last {
                return None;
            }
            let text = word.get(start..end)?;
            last = end;
            if entry[0] == 0 {
                continue;
            }
            let record = page.get(usize::from(entry[0]) * 2..)?;
            let n = usize::from(record[0]);
            let props = if !paragraph {
                record.get(1..1 + n)?
            } else {
                // PAPX lengths include the style index. Odd-length
                // records use the first byte, even ones the second.
                let papx = if n == 0 {
                    record.get(2..2 + usize::from(*record.get(1)?) * 2)?
                } else {
                    record.get(1..2 * n)?
                };
                papx.get(2..)?
            };
            visit(start, text, props);
        }
    }
    Some(())
}

/// Prl operands have fixed lengths by spra, except for variable-length
/// records. Stop on a truncated operand rather than scanning its payload.
fn properties(mut bytes: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let op = short(bytes, 0)?;
        let payload = &bytes[2..];
        let (prefix, n) = match op >> 13 {
            0 | 1 => (0, 1),
            2 | 4 | 5 => (0, 2),
            3 => (0, 4),
            7 => (0, 3),
            _ if op == 0xd608 => (2, usize::from(short(payload, 0)?.checked_sub(1)?)),
            _ => (1, usize::from(*payload.first()?)),
        };
        let (value, rest) = payload.get(prefix..)?.split_at_checked(n)?;
        bytes = rest;
        Some((op, value))
    })
}

/// Read a range only if its CPs are contiguous in one Unicode piece. Fast
/// saves, compressed pieces and nontrivial CLXs keep the converter's flow.
fn piece<'a>(word: &'a [u8], clx: &[u8], start: usize, len: usize) -> Option<(usize, &'a [u8])> {
    if *clx.first()? != 2 {
        return None;
    }
    let plc = clx.get(5..)?.get(..offset(clx, 1)?)?;
    let n = plc.len().checked_sub(4)? / 12;
    let end = start.checked_add(len)?;
    for i in 0..n {
        let cp = offset(plc, i * 4)?;
        if cp <= start && end <= offset(plc, i * 4 + 4)? {
            let fc = offset(plc, (n + 1) * 4 + i * 8 + 2)?;
            if fc & 0xc0000000 != 0 {
                return None;
            }
            let at = fc.checked_add((start - cp).checked_mul(2)?)?;
            return Some((at, word.get(at..)?.get(..len.checked_mul(2)?)?));
        }
    }
    None
}

/// A replacement with the same UTF-16 length needs no change to the
/// character positions of formatting runs, bookmarks or floating objects.
/// Only use complete, unique paragraphs in the live Unicode body piece.
pub(super) fn replace_text(bytes: &[u8], changes: &[(String, String)]) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom, Write};
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).ok()?;
    if file.walk().any(|entry| {
        matches!(
            entry.name().to_ascii_lowercase().as_str(),
            "macros"
                | "vba"
                | "_vba_project_cur"
                | "_signatures"
                | "digitalsignature"
                | "objectpool"
                | "kernovalayout1"
        ) || entry.name().to_ascii_lowercase().contains("signature")
    }) {
        return None;
    }
    let mut word = Vec::new();
    file.open_stream("/WordDocument")
        .ok()?
        .read_to_end(&mut word)
        .ok()?;
    let name = if short(&word, 10)? & 0x200 != 0 {
        "/1Table"
    } else {
        "/0Table"
    };
    let mut table = Vec::new();
    file.open_stream(name).ok()?.read_to_end(&mut table).ok()?;
    let pair = 154 + 33 * 8;
    let clx = table
        .get(offset(&word, pair)?..)?
        .get(..offset(&word, pair + 4)?)?;
    let (base, body) = piece(&word, clx, 0, offset(&word, 76)?)?;
    let mut pending = HashMap::new();
    for (before, after) in changes {
        if before.is_empty()
            || before.encode_utf16().count() != after.encode_utf16().count()
            || before
                .chars()
                .chain(after.chars())
                .any(|ch| ch.is_control() || ch == kernova_document::IMAGE_CHAR)
            || pending.insert(before, (after, None)).is_some()
        {
            return None;
        }
    }
    let mut start = 0;
    for (index, unit) in body.as_chunks::<2>().0.iter().enumerate() {
        if matches!(unit, [13, 0] | [7, 0]) {
            if let Some((_, at)) = pending.get_mut(&utf16(&body[start..index * 2])?)
                && at.replace(base + start).is_some()
            {
                return None;
            }
            start = (index + 1) * 2;
        }
    }
    {
        let mut stream = file.open_stream("/WordDocument").ok()?;
        for (text, at) in pending.into_values() {
            stream.seek(SeekFrom::Start(at? as u64)).ok()?;
            let raw: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            stream.write_all(&raw).ok()?;
        }
    }
    file.flush().ok()?;
    Some(file.into_inner().into_inner())
}

/// Empty paragraphs around tables are elided during conversion. Rebuild
/// only the block sequence, never the text, and verify it against the XML.
fn body_parts(bytes: &[u8], start: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut blank = true;
    let mut table = false;
    for (index, ch) in bytes.as_chunks::<2>().0.iter().enumerate() {
        if parts.len() >= 100_000 {
            return Vec::new();
        }
        match ch {
            [7, 0] => {
                table = true;
                blank = true;
            }
            [13, 0] => {
                if table {
                    parts.push(Part::Table);
                    table = false;
                }
                parts.push(if blank {
                    Part::Blank {
                        at: start + index * 2,
                        size: 0,
                        multiple: 0,
                    }
                } else {
                    Part::Text
                });
                blank = true;
            }
            _ => blank = false,
        }
    }
    parts
}

/// A single left-margin text box anchored to the start of the main story.
/// Require matching shape IDs in PlcSpaMom and PlcfTxbxTxt, and subsequently
/// verify its full text against the generated table before moving anything.
fn margin_box(word: &[u8], clx: &[u8], anchors: &[u8], boxes: &[u8]) -> Option<Margin> {
    if anchors.len() != 34
        || boxes.len() != 56
        || offset(anchors, 0)? != 0
        || offset(anchors, 8)? != offset(boxes, 26)?
        || offset(boxes, 0)? != 0
    {
        return None;
    }
    let x = offset(anchors, 12)? as i32;
    let y = offset(anchors, 16)? as i32;
    let right = offset(anchors, 20)? as i32;
    let bottom = offset(anchors, 24)? as i32;
    if x >= right || right > 0 || bottom <= y {
        return None;
    }
    let start = [76, 80, 84, 92, 96]
        .into_iter()
        .try_fold(0usize, |cp, pos| cp.checked_add(offset(word, pos)?))?;
    let len = offset(boxes, 4)?;
    // A leading paragraph mark can belong to the preceding piece.
    let (_, bytes) = piece(word, clx, start, len).or_else(|| {
        if piece(word, clx, start, 1)?.1 != [13, 0] {
            return None;
        }
        piece(word, clx, start.checked_add(1)?, len.checked_sub(1)?)
    })?;
    let text = utf16(bytes)?.replace(['\u{7}', '\r'], "");
    (!text.is_empty()).then_some(Margin {
        x,
        y,
        height: bottom.abs_diff(y),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_chinese_and_number_chpx_match_the_converted_text() {
        let word: Vec<u8> = "字号50\r字号180\r"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut records = Records::default();
        let mut span = TextSpan::default();
        for (range, width) in [
            (0..4, 50),
            (4..8, 50),
            (8..14, 180),
            (14..20, 180),
            (20..22, 180),
        ] {
            let props = [0x45, 0x48, 7, 0, 0x40, 0x88, 41, 0, 0x52, 0x48, width, 0];
            let faces = records.read_sprms(&word[range.clone()], &props);
            span.feed(&word, range, &props, faces, &mut records);
        }
        span.flush(&word, &mut records);
        for (key, width) in [("字号50", 50), ("字号180", 180)] {
            let face = records.runs[key].unwrap();
            assert_eq!(
                (face.width, face.position, face.spacing),
                (Some(width), Some(7), Some(41))
            );
        }
    }

    #[test]
    fn formatting_at_paragraph_and_cell_ends_is_only_used_for_unambiguous_text() {
        let mut records = Records {
            fonts: vec!["SimSun".into(), "KaiTi".into()],
            ..Records::default()
        };
        let utf16 = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let kai = [0x50, 0x4a, 1, 0];
        records.characters(&utf16("标题\r"), &kai);
        records.characters(&utf16("姓名\x07"), &kai);
        for name in ["标题", "姓名"] {
            assert_eq!(records.runs[name].unwrap().east_asia, Some(1));
        }
        records.characters(&utf16("标题"), &[]);
        records.characters(&utf16("正文"), &[]);
        records.characters(&utf16("正文\r"), &kai);
        assert!(records.runs["标题"].is_none() && records.runs["正文"].is_none());
        records.characters(&utf16("不要\x13拆分"), &kai);
        assert_eq!(records.runs.len(), 3);
    }

    #[test]
    fn picture_goals_have_independent_scales_and_checked_lengths() {
        let mut data = [0u8; 80];
        data[..4].copy_from_slice(&80u32.to_le_bytes());
        for (at, value) in [
            (4, 68u16),
            (6, 100),
            (28, 8000),
            (30, 4000),
            (32, 500),
            (34, 750),
        ] {
            data[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        let pic = picture(&data, 0).unwrap();
        assert_eq!((pic.cx, pic.cy), (200 * 12700, 150 * 12700));
        for n in 0..80 {
            assert!(picture(&data[..n], 0).is_none());
        }
        assert!(picture(&data, usize::MAX).is_none());
        data[32..34].fill(0);
        assert!(picture(&data, 0).is_none());
    }

    #[test]
    fn cell_edges_and_explicit_borders_are_distinct() {
        let mut row = vec![2, 0x9c, 0xff, 0x84, 0x03, 0x54, 0xb];
        row.resize(47, 0);
        assert_eq!(borderless_row(&row), Some(vec![1000, 2000]));
        row[11] = 1;
        assert_eq!(borderless_row(&row), None);
        assert_eq!(borderless_row(&row[..17]), None);
    }

    #[test]
    fn invalid_property_lengths_and_offsets_stop_at_the_record() {
        assert_eq!(properties(&[8, 0xd6, 0, 0]).count(), 0);
        assert_eq!(properties(&[3, 0x6a, 1, 2]).count(), 0);
        let mut word = [0u8; 512];
        word[511] = 200;
        assert!(formatting(&word, &[0; 12], true, |_, _, _| panic!()).is_none());
        for n in 0..word.len() {
            assert!(piece(&word, &word[..n], 0, usize::MAX).is_none());
        }
    }

    #[test]
    fn ffn_prefix_counts_the_length_byte() {
        let mut record = vec![1, 0, 0, 0, 45];
        record.resize(44, 0);
        for unit in "楷体\0".encode_utf16() {
            record.extend(unit.to_le_bytes());
        }
        assert_eq!(font_names(&record).unwrap(), ["楷体"]);
        record.pop();
        assert!(font_names(&record).is_none());
    }

    #[test]
    fn uses_only_equivalent_alternate_font_names() {
        let mut table = vec![2, 0, 0, 0];
        for text in ["宋体\0SimSun\0", "楷体\0Arial\0"] {
            let mut font = vec![0u8; 40];
            font[5] = 3;
            font.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            font[0] = (font.len() - 1) as u8;
            table.extend(font);
        }
        assert_eq!(font_names(&table).unwrap(), ["SimSun", "楷体"]);
    }
}
