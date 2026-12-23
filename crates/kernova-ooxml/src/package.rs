//! The Open Packaging Conventions layer: parts in a ZIP archive and the
//! relationships between them.

use crate::OpcError;
use crate::xml::{self, Element};
use std::io::{Cursor, Read, Write};
use zip::ZipArchive;
use zip::write::{SimpleFileOptions, ZipWriter};

/// Parts larger than this when unpacked are refused, so a small malicious
/// file cannot exhaust memory.
const MAX_PART_SIZE: u64 = 128 * 1024 * 1024;

/// Whether the bytes are an OLE compound file: a Word, Excel or PowerPoint
/// 97-2003 file (.doc, .xls, .ppt), or an Office file with an open password,
/// which Office encrypts into the same container.
pub fn is_legacy_office(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

/// Relationship type suffixes. Transitional and Strict OOXML use different
/// URI prefixes but the same final segment.
pub mod rel_type {
    pub const OFFICE_DOCUMENT: &str = "/officeDocument";
    pub const STYLES: &str = "/styles";
    pub const NUMBERING: &str = "/numbering";
    pub const SETTINGS: &str = "/settings";
    pub const CORE_PROPERTIES: &str = "/core-properties";
    pub const IMAGE: &str = "/image";
    pub const THEME: &str = "/theme";
    pub const WORKSHEET: &str = "/worksheet";
    pub const SHARED_STRINGS: &str = "/sharedStrings";
    pub const SLIDE: &str = "/slide";
    pub const SLIDE_LAYOUT: &str = "/slideLayout";
    pub const SLIDE_MASTER: &str = "/slideMaster";
    pub const NOTES_SLIDE: &str = "/notesSlide";
}

/// A relationship from one part to another part or to an external resource.
#[derive(Clone, Debug, PartialEq)]
pub struct Relationship {
    pub id: String,
    pub kind: String,
    /// For internal targets, the part name without a leading `/`; for
    /// external ones, the target as written.
    pub target: String,
    pub external: bool,
}

/// The relationships of one part.
#[derive(Clone, Debug, Default)]
pub struct Relationships {
    pub list: Vec<Relationship>,
}

impl Relationships {
    pub fn by_id(&self, id: &str) -> Option<&Relationship> {
        self.list.iter().find(|rel| rel.id == id)
    }

    /// The first internal relationship whose type ends with `suffix`.
    pub fn part_of_type(&self, suffix: &str) -> Option<&str> {
        self.list
            .iter()
            .find(|rel| !rel.external && rel.kind.ends_with(suffix))
            .map(|rel| rel.target.as_str())
    }
}

/// What a package can be read from: a file, or one being changed.
pub trait Parts {
    fn has_part(&self, part: &str) -> bool;
    /// The bytes of a part, or `None` if there is no such part.
    fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, OpcError>;
    /// The relationships of a part; `""` names the package itself.
    fn relationships(&mut self, part: &str) -> Result<Relationships, OpcError>;
    fn content_type_of(&mut self, part: &str) -> Result<Option<String>, OpcError>;

    /// A part parsed as XML, or `None` if there is no such part.
    fn read_xml(&mut self, part: &str) -> Result<Option<Element>, OpcError> {
        let Some(bytes) = self.read(part)? else {
            return Ok(None);
        };
        xml::parse(&bytes)
            .map(Some)
            .map_err(|message| OpcError::Xml {
                part: part.trim_start_matches('/').to_owned(),
                message,
            })
    }
}

impl Parts for Package<'_> {
    fn has_part(&self, part: &str) -> bool {
        Package::has_part(self, part)
    }

    fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, OpcError> {
        Package::read(self, part)
    }

    fn relationships(&mut self, part: &str) -> Result<Relationships, OpcError> {
        Package::relationships(self, part)
    }

    fn content_type_of(&mut self, part: &str) -> Result<Option<String>, OpcError> {
        let Some(types) = Package::read_xml(self, "[Content_Types].xml")? else {
            return Ok(None);
        };
        let part = part.trim_start_matches('/');
        let extension = part.rsplit_once('.').map_or("", |(_, extension)| extension);
        let same = |elem: &&Element, name: &str, value: &str| {
            elem.attr(name)
                .is_some_and(|known| known.trim_start_matches('/').eq_ignore_ascii_case(value))
        };
        Ok(types
            .children_named("ct:Override")
            .find(|elem| same(elem, "PartName", part))
            .or_else(|| {
                types
                    .children_named("ct:Default")
                    .find(|elem| same(elem, "Extension", extension))
            })
            .and_then(|elem| elem.attr("ContentType"))
            .map(str::to_owned))
    }
}

/// A package opened for reading.
pub struct Package<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    names: Vec<String>,
}

impl<'a> Package<'a> {
    /// Opens a ZIP package. Callers check [`is_legacy_office`] first, to
    /// explain an old binary Office file in their own words.
    pub fn open(bytes: &'a [u8]) -> Result<Self, OpcError> {
        let archive = ZipArchive::new(Cursor::new(bytes))?;
        let names = archive
            .file_names()
            .filter_map(Result::ok)
            .map(|name| name.into_owned())
            .collect();
        Ok(Package { archive, names })
    }

    /// The archive entry holding a part. Part names are compared without
    /// regard to case, as the packaging conventions require.
    pub(crate) fn entry_name(&self, part: &str) -> Option<String> {
        let part = part.trim_start_matches('/');
        let decoded = percent_decode(part);
        [part, decoded.as_str()].into_iter().find_map(|wanted| {
            self.names
                .iter()
                .find(|name| *name == wanted)
                .or_else(|| {
                    self.names
                        .iter()
                        .find(|name| name.eq_ignore_ascii_case(wanted))
                })
                .cloned()
        })
    }

    pub fn has_part(&self, part: &str) -> bool {
        self.entry_name(part).is_some()
    }

    /// The names of the archive's entries, in order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Copies an entry into another archive as it is, without unpacking
    /// it.
    pub(crate) fn copy_entry(
        &mut self,
        name: &str,
        to: &mut ZipWriter<Cursor<Vec<u8>>>,
    ) -> Result<(), OpcError> {
        let index = self
            .archive
            .index_for_name(name)
            .ok_or(zip::result::ZipError::FileNotFound)?;
        to.raw_copy_file(self.archive.by_index_raw(index)?)?;
        Ok(())
    }

    /// What tells the content of a part from another without reading it.
    pub(crate) fn checksum(&mut self, part: &str) -> Option<(u32, u64)> {
        let name = self.entry_name(part)?;
        let file = self.archive.by_name(&name).ok()?;
        Some((file.crc32(), file.size()))
    }

    /// The bytes of a part, or `None` if the package has no such part.
    pub fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, OpcError> {
        let Some(name) = self.entry_name(part) else {
            return Ok(None);
        };
        let file = self.archive.by_name(&name)?;
        let mut bytes = Vec::new();
        file.take(MAX_PART_SIZE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_PART_SIZE {
            return Err(OpcError::TooLarge(name));
        }
        Ok(Some(bytes))
    }

    /// A part parsed as XML, or `None` if the package has no such part.
    pub fn read_xml(&mut self, part: &str) -> Result<Option<Element>, OpcError> {
        let Some(bytes) = self.read(part)? else {
            return Ok(None);
        };
        xml::parse(&bytes)
            .map(Some)
            .map_err(|message| OpcError::Xml {
                part: part.trim_start_matches('/').to_owned(),
                message,
            })
    }

    /// The relationships of a part; `""` names the package itself.
    pub fn relationships(&mut self, source: &str) -> Result<Relationships, OpcError> {
        let (dir, _) = split_part(source);
        let rels_part = rels_part(source);
        let Some(root) = self.read_xml(&rels_part)? else {
            return Ok(Relationships::default());
        };
        let list = root
            .children_named("rel:Relationship")
            .chain(root.children_named("Relationship"))
            .filter_map(|rel| {
                let id = rel.attr("Id")?.to_owned();
                let kind = rel.attr("Type").unwrap_or_default().to_owned();
                let target = rel.attr("Target")?.trim();
                let external = rel
                    .attr("TargetMode")
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
                let target = if external {
                    target.to_owned()
                } else {
                    resolve(dir, target)
                };
                Some(Relationship {
                    id,
                    kind,
                    target,
                    external,
                })
            })
            .collect();
        Ok(Relationships { list })
    }
}

/// The part that holds the relationships of `source`; `""` names the
/// package itself.
pub(crate) fn rels_part(source: &str) -> String {
    let (dir, file) = split_part(source);
    if source.is_empty() {
        "_rels/.rels".to_owned()
    } else {
        join(dir, &format!("_rels/{file}.rels"))
    }
}

/// Splits a part name into its folder and file name.
pub(crate) fn split_part(part: &str) -> (&str, &str) {
    let part = part.trim_start_matches('/');
    match part.rsplit_once('/') {
        Some((dir, file)) => (dir, file),
        None => ("", part),
    }
}

fn join(dir: &str, path: &str) -> String {
    if dir.is_empty() {
        path.to_owned()
    } else {
        format!("{dir}/{path}")
    }
}

/// Resolves a relationship target against the folder of its source part.
pub(crate) fn resolve(dir: &str, target: &str) -> String {
    let target = target.split(['#', '?']).next().unwrap_or_default();
    let combined = match target.strip_prefix('/') {
        Some(absolute) => absolute.to_owned(),
        None => join(dir, target),
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in combined.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    segments.join("/")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Writes parts into a ZIP archive.
pub struct PackageWriter {
    zip: ZipWriter<Cursor<Vec<u8>>>,
}

impl Default for PackageWriter {
    fn default() -> Self {
        PackageWriter::new()
    }
}

impl PackageWriter {
    pub fn new() -> Self {
        PackageWriter {
            zip: ZipWriter::new(Cursor::new(Vec::new())),
        }
    }

    pub fn add(&mut self, name: &str, content: &str) -> Result<(), OpcError> {
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        self.zip.start_file(name, options)?;
        self.zip.write_all(content.as_bytes())?;
        Ok(())
    }

    /// Adds a part that is compressed already, such as a picture.
    pub fn add_stored(&mut self, name: &str, content: &[u8]) -> Result<(), OpcError> {
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        self.zip.start_file(name, options)?;
        self.zip.write_all(content)?;
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>, OpcError> {
        Ok(self.zip.finish()?.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_and_absolute_targets() {
        assert_eq!(resolve("word", "styles.xml"), "word/styles.xml");
        assert_eq!(resolve("word", "/word/styles.xml"), "word/styles.xml");
        assert_eq!(
            resolve("word", "../customXml/item1.xml"),
            "customXml/item1.xml"
        );
        assert_eq!(resolve("", "word/document.xml"), "word/document.xml");
        assert_eq!(resolve("a/b", "./c.xml"), "a/b/c.xml");
        assert_eq!(resolve("", "../../x.xml"), "x.xml");
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(percent_decode("a%20b%e4%b8%ad"), "a b中");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn writes_and_reads_parts() {
        let mut writer = PackageWriter::new();
        writer.add("Word/Document.xml", "<a>1</a>").unwrap();
        let bytes = writer.finish().unwrap();
        let mut package = Package::open(&bytes).unwrap();
        assert!(package.has_part("/word/document.xml"));
        let root = package.read_xml("word/document.xml").unwrap().unwrap();
        assert_eq!(root.text(), "1");
        assert!(package.read("missing.xml").unwrap().is_none());
    }

    #[test]
    fn recognizes_legacy_office_files() {
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0];
        assert!(is_legacy_office(&ole));
        assert!(!is_legacy_office(b"PK\x03\x04"));
        assert!(matches!(Package::open(&ole), Err(OpcError::Zip(_))));
    }
}
