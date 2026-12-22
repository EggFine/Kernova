//! Reading the pictures the body shows, when it shows them.
//!
//! A relationship costs a few dozen bytes while the picture it points to
//! may unpack to a hundred megabytes, so pictures are read only when a
//! drawing shows them, once per part however many relationships point to
//! it, and only up to a total size.

use super::{Warning, Warnings};
use crate::package::{Package, Relationships, rel_type};
use kernova_document::ImageData;
use std::collections::HashMap;

/// The part a part's picture relationship `id` points to, which identifies the
/// picture however many relationships share it.
pub(crate) fn picture_part<'r>(rels: &'r Relationships, id: &str) -> Option<&'r str> {
    let rel = rels.by_id(id.trim())?;
    (!rel.external && rel.kind.ends_with(rel_type::IMAGE)).then_some(rel.target.as_str())
}

/// The most picture data a document may unpack to, in bytes. Pictures past
/// it are left out with a warning.
pub(crate) const MAX_PICTURE_BYTES: u64 = 512 * 1024 * 1024;

/// The pictures of a package, read as they are shown.
pub(crate) struct Pictures<'p, 'b> {
    pub package: &'p mut Package<'b>,
    /// Each part read so far, by part name; `None` for one that is missing
    /// or not a picture.
    parts: HashMap<String, Option<ImageData>>,
    /// The bytes read so far.
    total: u64,
    limit: u64,
    /// Whether a picture was left out for the limit.
    over_limit: bool,
}

impl<'p, 'b> Pictures<'p, 'b> {
    pub fn new(package: &'p mut Package<'b>) -> Self {
        Pictures::with_limit(package, MAX_PICTURE_BYTES)
    }

    pub fn with_limit(package: &'p mut Package<'b>, limit: u64) -> Self {
        Pictures {
            package,
            parts: HashMap::new(),
            total: 0,
            limit,
            over_limit: false,
        }
    }

    /// The picture a part relates to as `id`, read the first time it is asked
    /// for. `None` if there is no such picture, it cannot be read, or the
    /// pictures read so far already reach the limit.
    pub fn get(
        &mut self,
        rels: &Relationships,
        id: &str,
        warnings: &mut Warnings,
    ) -> Option<ImageData> {
        self.over_limit = false;
        let part = picture_part(rels, id)?;
        if let Some(read) = self.parts.get(part) {
            return read.clone();
        }
        let read = self.read(part, warnings);
        self.parts.insert(part.to_owned(), read.clone());
        read
    }

    /// Whether the last picture asked for was left out for the limit,
    /// which its own warning reports.
    pub fn over_limit(&self) -> bool {
        self.over_limit
    }

    fn read(&mut self, part: &str, warnings: &mut Warnings) -> Option<ImageData> {
        self.over_limit = self.total >= self.limit;
        if self.over_limit {
            warnings.add(Warning::PictureLimit);
            return None;
        }
        let bytes = self.package.read(part).ok()??;
        let size = bytes.len() as u64;
        self.over_limit = self.total + size > self.limit;
        if self.over_limit {
            warnings.add(Warning::PictureLimit);
            return None;
        }
        self.total += size;
        ImageData::from_bytes(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::PackageWriter;

    fn png(padding: usize) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
        png.resize(png.len() + padding, 0);
        png
    }

    const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/a.png"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/a.png"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/b.png"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

    fn package() -> Vec<u8> {
        let mut writer = PackageWriter::new();
        writer.add("word/_rels/document.xml.rels", RELS).unwrap();
        writer.add_stored("word/media/a.png", &png(60)).unwrap();
        writer.add_stored("word/media/b.png", &png(60)).unwrap();
        writer.add("word/styles.xml", "<x/>").unwrap();
        writer.finish().unwrap()
    }

    #[test]
    fn reads_each_part_once_and_stops_at_the_limit() {
        let bytes = package();
        let mut package = Package::open(&bytes).unwrap();
        let rels = package.relationships("word/document.xml").unwrap();
        let mut warnings = Warnings::default();
        // Room for one picture of 89 bytes, not two.
        let mut pictures = Pictures::with_limit(&mut package, 150);
        assert!(pictures.get(&rels, "rId1", &mut warnings).is_some());
        assert_eq!(pictures.total, 89);
        // Another relationship to the same part reads nothing more.
        assert!(pictures.get(&rels, "rId2", &mut warnings).is_some());
        assert_eq!(pictures.total, 89);
        assert_eq!(picture_part(&rels, "rId1"), picture_part(&rels, "rId2"));
        assert!(warnings.into_messages().is_empty());

        let mut warnings = Warnings::default();
        assert!(pictures.get(&rels, "rId3", &mut warnings).is_none());
        assert!(pictures.over_limit());
        assert_eq!(pictures.total, 89);
        assert_eq!(
            warnings.into_messages(),
            [Warning::PictureLimit.message().to_owned()]
        );
        // Neither a missing relationship nor one that is not a picture
        // reads anything.
        let mut warnings = Warnings::default();
        assert!(pictures.get(&rels, "rId4", &mut warnings).is_none());
        assert!(pictures.get(&rels, "rId9", &mut warnings).is_none());
        assert!(!pictures.over_limit());
        assert!(warnings.into_messages().is_empty());
    }
}
