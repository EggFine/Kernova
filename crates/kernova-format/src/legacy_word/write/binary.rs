//! [MS-DOC] Fib97, a single Unicode piece, and CHPX/PAPX formatting pages.
//! CPs count UTF-16 code units. FCs count bytes in WordDocument.
use super::{BTreeMap, Error, ImageId, Result};

pub(super) const TEXT: usize = 1024;
pub(super) const LIMIT: Error =
    Error::WriteDoc("已超过旧版 Word 的格式容量，请另存为 .docx 或 .knd。");

pub(super) trait Bytes {
    fn word(&mut self, n: u16);
    fn long(&mut self, n: u32);
    fn utf16(&mut self, s: &str);
    fn property(&mut self, code: u16, value: impl AsRef<[u8]>);
}

impl Bytes for Vec<u8> {
    fn word(&mut self, n: u16) {
        self.extend(n.to_le_bytes());
    }
    fn long(&mut self, n: u32) {
        self.extend(n.to_le_bytes());
    }
    fn utf16(&mut self, s: &str) {
        self.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    }
    fn property(&mut self, code: u16, value: impl AsRef<[u8]>) {
        self.word(code);
        self.extend(value.as_ref());
    }
}

pub(super) fn put16(bytes: &mut [u8], at: usize, n: u16) {
    bytes[at..at + 2].copy_from_slice(&n.to_le_bytes());
}
pub(super) fn put32(bytes: &mut [u8], at: usize, n: u32) {
    bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

/// Existing inline references are two-element arrays in the layout stream.
/// Delayed OfficeArt blips instead have offsets in WordDocument.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum ImageLocation {
    Data(usize, usize),
    Word { at: usize, len: usize },
}

#[derive(Default)]
pub(super) struct File {
    pub images: BTreeMap<ImageId, ImageLocation>,
    pub spans: BTreeMap<u64, Vec<(usize, usize)>>,
    pub word: Vec<u8>,
    pub table: Vec<u8>,
    pub data: Vec<u8>,
}

impl File {
    pub fn new() -> Self {
        // FibBase, FibRgW97, FibRgLw97 and FibRgFcLcb97.
        let mut fib = vec![0; TEXT];
        for (offset, value) in [
            (0, 0xa5ec),
            (2, 0x00c1),
            (6, 0x0409),
            (10, 0x1200),
            (12, 0x00bf),
            (32, 14),
            (60, 0x0409),
            (62, 22),
            (152, 93),
        ] {
            put16(&mut fib, offset, value);
        }
        put32(&mut fib, 24, TEXT as u32);
        Self {
            word: fib,
            ..Self::default()
        }
    }

    pub fn cp(&self) -> u32 {
        ((self.word.len() - TEXT) / 2) as u32
    }

    pub fn part(&mut self, index: usize, data: &[u8]) {
        let pair = 154 + index * 8;
        put32(&mut self.word, pair, self.table.len() as u32);
        put32(&mut self.word, pair + 4, data.len() as u32);
        self.table.extend_from_slice(data);
    }

    pub fn finish_text(&mut self, main: u32, headers: u32) {
        let end = self.word.len() as u32;
        put32(&mut self.word, 28, end);
        put32(&mut self.word, 76, main);
        put32(&mut self.word, 84, headers);
        let mut clx = vec![2];
        clx.long(16);
        clx.long(0);
        clx.long(self.cp());
        clx.word(0);
        clx.long(TEXT as u32);
        clx.word(0);
        self.part(33, &clx);
    }

    pub fn finish(&mut self) -> Result<()> {
        let len = self.word.len();
        put32(&mut self.word, 64, len as u32);
        if len + self.data.len() + self.table.len() > super::MAX_FILE_SIZE as usize {
            return Err(LIMIT);
        }
        Ok(())
    }
}

/// Each entry ends at the given file offset. A formatting page grows
/// forward for the FCs and descriptors, backward for their property data.
#[derive(Default)]
pub(super) struct Runs(Vec<(u32, Vec<u8>)>);

impl Runs {
    pub fn push(&mut self, end: usize, props: Vec<u8>) {
        self.0.push((end as u32, props));
    }

    pub fn write(self, file: &mut File, paragraph: bool) -> Result<()> {
        let mut first = TEXT as u32;
        let mut bins = Vec::new();
        let mut page_numbers = Vec::new();
        let stride = if paragraph { 13 } else { 1 };
        let mut runs = self.0.into_iter().peekable();
        while runs.peek().is_some() {
            let mut page = [0u8; 512];
            let mut descriptors = Vec::new();
            let mut room: usize = 511;
            bins.long(first);
            put32(&mut page, 0, first);
            while let Some((end, props)) = runs.peek() {
                let size = props.len();
                let prefix = if paragraph && size.is_multiple_of(2) {
                    2
                } else {
                    1
                };
                let count = descriptors.len() / stride + 1;
                let at = room.saturating_sub(size + prefix) & !1;
                if at < (count + 1) * 4 + count * stride || count > if paragraph { 29 } else { 101 }
                {
                    if count == 1 {
                        return Err(LIMIT);
                    }
                    break;
                }
                let len = if paragraph { size.div_ceil(2) } else { size };
                page[at + prefix - 1] = u8::try_from(len).map_err(|_| LIMIT)?;
                page[at + prefix..at + prefix + size].copy_from_slice(props);
                room = at;
                descriptors.push((at / 2) as u8);
                descriptors.resize(count * stride, 0);
                put32(&mut page, count * 4, *end);
                first = *end;
                runs.next();
            }
            let count = descriptors.len() / stride;
            let pos = 4 * (count + 1);
            page[pos..pos + descriptors.len()].copy_from_slice(&descriptors);
            page[511] = count as u8;
            let number = file.word.len().div_ceil(512);
            if number >= 1 << 22 {
                return Err(LIMIT);
            }
            file.word.resize(number * 512, 0);
            page_numbers.long(number as u32);
            file.word.extend(page);
        }
        bins.long(first);
        bins.extend(page_numbers);
        file.part(if paragraph { 13 } else { 12 }, &bins);
        Ok(())
    }
}

/// STSH. Reserve Word's built-in paragraph styles and supply Normal and
/// Default Paragraph Font. Direct formatting goes into the FKPs.
pub(super) fn styles() -> Vec<u8> {
    let mut buf = Vec::new();
    for n in [18, 15, 10, 1, 91, 15, 0, 0, 1, 0] {
        buf.word(n);
    }
    for id in 0..15 {
        let (name, kind) = match id {
            0 => ("Normal", 1),
            10 => ("Default Paragraph Font", 2),
            _ => {
                buf.word(0);
                continue;
            }
        };
        let mut std = Vec::new();
        std.word(id | 0x1000);
        std.word(0xfff0 | kind);
        std.word(if kind == 1 { 2 } else { 1 });
        std.long(0);
        std.word(name.len() as u16);
        std.utf16(name);
        std.word(0);
        if kind == 1 {
            std.word(2);
            std.word(id);
        }
        std.word(0);
        let len = std.len() as u16;
        put16(&mut std, 6, len);
        buf.word(len);
        buf.extend(std);
    }
    buf
}

pub(super) fn fonts(names: &[String]) -> Result<Vec<u8>> {
    let mut table = Vec::new();
    table.word(u16::try_from(names.len()).map_err(|_| LIMIT)?);
    table.word(0);
    for name in names {
        let mut font = vec![0; 40];
        font[1] = 0x16;
        put16(&mut font, 2, 400);
        if !name.is_ascii() || matches!(name.as_str(), "SimSun" | "KaiTi" | "SimHei") {
            font[4] = 134;
        }
        font.utf16(name);
        font.word(0);
        font[0] = u8::try_from(font.len() - 1).map_err(|_| LIMIT)?;
        table.extend(font);
    }
    Ok(table)
}
