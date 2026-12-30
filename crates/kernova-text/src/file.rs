use anyhow::{Result, bail, ensure};
use encoding_rs::{GB18030, GBK};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::Duration,
};

pub const MAX_EDIT: u64 = 32 * 1024 * 1024;
pub const PAGE: u64 = 128 * 1024;
pub const MAX_LINE: usize = 1024 * 1024;

/// Recognise minified, single-line files before loading their entire contents.
pub fn needs_pages(path: &Path) -> std::io::Result<bool> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    if len > MAX_EDIT {
        return Ok(true);
    }
    if len <= MAX_LINE as u64 {
        return Ok(false);
    }
    let mut first = Vec::with_capacity(MAX_LINE + 1);
    file.take((MAX_LINE + 1) as u64).read_to_end(&mut first)?;
    Ok(first.len() > MAX_LINE && !first.iter().any(|b| matches!(b, b'\r' | b'\n')))
}
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    Bom,
    Le,
    Be,
    Gbk,
    Gb18030,
}
impl Encoding {
    pub const ALL: [Self; 6] = [
        Self::Utf8,
        Self::Bom,
        Self::Le,
        Self::Be,
        Self::Gbk,
        Self::Gb18030,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Bom => "UTF-8 BOM",
            Self::Le => "UTF-16 LE",
            Self::Be => "UTF-16 BE",
            Self::Gbk => "GBK",
            Self::Gb18030 => "GB18030",
        }
    }
    pub fn detect(raw: &[u8]) -> Self {
        if raw.starts_with(b"\xef\xbb\xbf") {
            Self::Bom
        } else if raw.starts_with(b"\xff\xfe") {
            Self::Le
        } else if raw.starts_with(b"\xfe\xff") {
            Self::Be
        } else if std::str::from_utf8(raw).is_ok() {
            Self::Utf8
        } else {
            Self::Gb18030
        }
    }
    fn bom(self) -> &'static [u8] {
        match self {
            Self::Bom => b"\xef\xbb\xbf",
            Self::Le => b"\xff\xfe",
            Self::Be => b"\xfe\xff",
            _ => b"",
        }
    }
    pub fn encode(self, text: &str, bom: bool) -> Result<Vec<u8>> {
        let mut bytes = if bom { self.bom().to_vec() } else { Vec::new() };
        match self {
            Self::Utf8 | Self::Bom => bytes.extend_from_slice(text.as_bytes()),
            Self::Le | Self::Be => {
                for word in text.encode_utf16() {
                    bytes.extend(if self == Self::Le {
                        word.to_le_bytes()
                    } else {
                        word.to_be_bytes()
                    })
                }
            }
            Self::Gbk | Self::Gb18030 => {
                let enc = if self == Self::Gbk { GBK } else { GB18030 };
                let (raw, _, errors) = enc.encode(text);
                if errors {
                    let (pos, ch) = text
                        .char_indices()
                        .find(|(_, ch)| enc.encode(&ch.to_string()).2)
                        .unwrap_or((0, '?'));
                    bail!(
                        "{} 无法表示第 {} 行的“{}”，请改用 UTF-8 另存",
                        self.name(),
                        text[..pos].matches('\n').count() + 1,
                        ch
                    )
                }
                ensure!(
                    enc.decode_without_bom_handling_and_without_replacement(&raw)
                        .as_deref()
                        == Some(text),
                    "{} 无法无损往返，请改用 UTF-8",
                    self.name()
                );
                bytes.extend_from_slice(&raw);
            }
        }
        Ok(bytes)
    }
    pub(crate) fn valid_prefix(self, bytes: &[u8]) -> bool {
        match self {
            Self::Utf8 | Self::Bom => std::str::from_utf8(bytes).is_ok(),
            _ => self.decode(bytes).is_some(),
        }
    }
    fn decode(self, bytes: &[u8]) -> Option<String> {
        match self {
            Self::Utf8 | Self::Bom => std::str::from_utf8(bytes).ok().map(str::to_owned),
            Self::Le | Self::Be => {
                let enc = if self == Self::Le {
                    encoding_rs::UTF_16LE
                } else {
                    encoding_rs::UTF_16BE
                };
                enc.decode_without_bom_handling_and_without_replacement(bytes)
                    .map(|v| v.into_owned())
            }
            Self::Gbk | Self::Gb18030 => GB18030
                .decode_without_bom_handling_and_without_replacement(bytes)
                .map(|v| v.into_owned()),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    Lf,
    CrLf,
    Cr,
}
impl Ending {
    pub const ALL: [Self; 3] = [Self::Lf, Self::CrLf, Self::Cr];
    pub fn name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }
    pub fn raw(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Original {
    pub text: String,
    pub encoding: Encoding,
    bom: bool,
    ends: Vec<Ending>,
    #[serde(default)]
    mixed: bool,
    pub warning: Option<String>,
}
impl Original {
    pub fn read(raw: &[u8], requested: Option<Encoding>) -> Self {
        let encoding = requested.unwrap_or_else(|| Encoding::detect(raw));
        let bom = !encoding.bom().is_empty() && raw.starts_with(encoding.bom());
        let bytes = raw.strip_prefix(encoding.bom()).unwrap_or(raw);
        let decoded = encoding.decode(bytes);
        let warning = match &decoded {
            None => Some("编码损坏或无法识别，预览中的替换字符不会写入文件"),
            Some(t) if binary(t) => Some("检测到二进制数据，已禁止编辑"),
            Some(t)
                if matches!(encoding, Encoding::Gbk | Encoding::Gb18030)
                    && encoding.encode(t, false).as_deref().ok() != Some(bytes) =>
            {
                Some("编码存在多重映射，无法无损写回")
            }
            _ if requested.is_none() && encoding == Encoding::Gb18030 => {
                Some("可能是 GBK / GB18030，确认编码后重新打开")
            }
            _ => None,
        }
        .map(str::to_owned);
        let raw = decoded.unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned());
        let mut ends = Vec::new();
        let mut text = String::with_capacity(raw.len());
        let mut i = 0;
        for (at, b) in raw.bytes().enumerate() {
            if at < i || !matches!(b, b'\r' | b'\n') {
                continue;
            }
            text.push_str(&raw[i..at]);
            text.push('\n');
            let end = if b == b'\n' {
                Ending::Lf
            } else if raw.as_bytes().get(at + 1) == Some(&b'\n') {
                Ending::CrLf
            } else {
                Ending::Cr
            };
            ends.push(end);
            i = at + end.raw().len();
        }
        text.push_str(&raw[i..]);
        Self {
            text,
            encoding,
            bom,
            mixed: ends
                .first()
                .is_some_and(|first| ends.iter().any(|e| e != first)),
            ends,
            warning,
        }
    }
    pub fn eol(&self) -> &'static str {
        match self.ends.first() {
            Some(_) if self.mixed => "混合",
            Some(e) => e.name(),
            None => "LF",
        }
    }
    pub fn expanded(&self, text: &str, all: Option<Ending>) -> String {
        if let Some(e) = all {
            return text.replace('\n', e.raw());
        }
        if self.ends.is_empty() || self.ends.iter().all(|e| *e == Ending::Lf) {
            return text.to_owned();
        }
        if self.ends.iter().all(|e| e == &self.ends[0]) {
            return text.replace('\n', self.ends[0].raw());
        }
        let mut out = String::with_capacity(text.len());
        let mut near = self.ends[0];
        let mut emit = |line: &str, n: usize| {
            if let Some(s) = line.strip_suffix('\n') {
                near = self.ends.get(n).copied().unwrap_or(near);
                out.push_str(s);
                out.push_str(near.raw());
            } else {
                out.push_str(line)
            }
        };
        if text == self.text {
            for (n, line) in text.split_inclusive('\n').enumerate() {
                emit(line, n)
            }
        } else {
            let old: Vec<_> = self.text.split_inclusive('\n').collect();
            let new: Vec<_> = text.split_inclusive('\n').collect();
            let diff = similar::TextDiff::configure()
                .timeout(Duration::from_millis(150))
                .diff_slices(&old, &new);
            for op in diff.ops() {
                let r = op.old_range();
                for (j, i) in op.new_range().enumerate() {
                    emit(new[i], if j < r.len() { r.start + j } else { usize::MAX })
                }
            }
        }
        out
    }
    pub fn bytes(&self, text: &str, encoding: Encoding, end: Option<Ending>) -> Result<Vec<u8>> {
        ensure!(self.warning.is_none(), "只读预览不能保存");
        encoding.encode(
            &self.expanded(text, end),
            if self.encoding == encoding {
                self.bom
            } else {
                true
            },
        )
    }
}
pub fn binary(text: &str) -> bool {
    text.contains('\0')
        || text
            .bytes()
            .take(8192)
            .filter(|b| matches!(b,1..=6|14..=26|28..=31))
            .count()
            > 3
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Page {
    pub start: u64,
    pub end: u64,
    pub total: u64,
}
pub fn page(path: &Path, at: u64, enc: Option<Encoding>) -> Result<(Original, Page)> {
    let mut file = File::open(path)?;
    let total = file.metadata()?.len();
    let mut start = at.min(total);
    let mut head = [0; 3];
    let n = file.read(&mut head)?;
    let encoding = enc.unwrap_or_else(|| match Encoding::detect(&head[..n]) {
        Encoding::Gb18030 => Encoding::Utf8,
        other => other,
    });
    if matches!(encoding, Encoding::Le | Encoding::Be) {
        start &= !1
    }
    let chunk_start = start;
    file.seek(SeekFrom::Start(start))?;
    let mut chunk = Vec::new();
    file.take(PAGE + 4).read_to_end(&mut chunk)?;
    let mut sliced = &chunk[..chunk.len().min(PAGE as usize)];
    if matches!(encoding, Encoding::Utf8 | Encoding::Bom) {
        let skip = sliced
            .iter()
            .take(3)
            .take_while(|b| **b & 192 == 128)
            .count();
        start += skip as u64;
        sliced = &sliced[skip..];
        if let Err(e) = std::str::from_utf8(sliced)
            && e.valid_up_to() > 0
            && start + (sliced.len() as u64) < total
            && e.error_len().is_none()
        {
            sliced = &sliced[..e.valid_up_to()]
        }
    } else if matches!(encoding, Encoding::Gbk | Encoding::Gb18030)
        && start + (sliced.len() as u64) < total
    {
        // A GB18030 character can occupy four bytes. Finish it on the
        // current page and start the next read at a known code point.
        for end in sliced.len()..=chunk.len().min(sliced.len() + 3) {
            let candidate = &chunk[..end];
            if encoding.decode(candidate).is_some() {
                sliced = candidate;
                break;
            }
        }
    } else if matches!(encoding, Encoding::Le | Encoding::Be) && sliced.len() >= 2 {
        let pair = sliced[sliced.len() - 2..].try_into().unwrap();
        let unit = if encoding == Encoding::Le {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        };
        if sliced.len() > 2 && (0xd800..=0xdbff).contains(&unit) {
            sliced = &sliced[..sliced.len() - 2]
        }
    }
    // The next read must decode both halves of a CRLF together.
    let (cr, lf): (&[u8], &[u8]) = match encoding {
        Encoding::Le => (b"\r\0", b"\n\0"),
        Encoding::Be => (b"\0\r", b"\0\n"),
        _ => (b"\r", b"\n"),
    };
    let end = (start - chunk_start) as usize + sliced.len();
    if sliced.ends_with(cr) && chunk.get(end..).is_some_and(|tail| tail.starts_with(lf)) {
        sliced = &sliced[..sliced.len() - cr.len()];
    }
    let mut original = Original::read(sliced, Some(encoding));
    original.warning = Some(format!(
        "分块只读（{}–{} / {} 字节），已暂停结构分析",
        start,
        start + sliced.len() as u64,
        total
    ));
    Ok((
        original,
        Page {
            start,
            end: start + sliced.len() as u64,
            total,
        },
    ))
}
