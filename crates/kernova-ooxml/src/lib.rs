//! The Office Open XML plumbing that Kernova's DOCX, XLSX and PPTX crates
//! share: reading and writing the ZIP package and its relationships
//! ([`package`]), a small XML tree with canonical namespace prefixes
//! ([`xml`]), and how shapes look in DrawingML ([`shapes`]).
//!
//! Errors here are generic; each format crate turns them into messages that
//! name its own kind of file.

pub mod cards;
pub mod diff;
pub mod edit;
pub mod merge;
pub mod package;
pub mod shapes;
pub mod theme;
pub mod tree;
pub mod values;
pub mod wrap;
pub mod xml;

pub use package::{Package, PackageWriter, Parts, Relationship, Relationships, is_legacy_office};

/// Which Office application a package belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OfficeKind {
    /// A Word document (WordprocessingML).
    Word,
    /// An Excel workbook (SpreadsheetML).
    Excel,
    /// A PowerPoint presentation (PresentationML).
    PowerPoint,
}

/// Why a package could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum OpcError {
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    /// A part is not well-formed XML.
    #[error("the {part} part is not well-formed XML: {message}")]
    Xml { part: String, message: String },
    /// A part is bigger than a package part may be when unpacked.
    #[error("the {0} part is too large")]
    TooLarge(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Which Office application wrote the package, judged by the content type
/// of its main part, or by where the main part is when the content types
/// don't say. `None` for bytes that are not an Office package.
pub fn office_kind(bytes: &[u8]) -> Option<OfficeKind> {
    let mut package = Package::open(bytes).ok()?;
    let main = package.relationships("").ok().and_then(|rels| {
        rels.part_of_type(package::rel_type::OFFICE_DOCUMENT)
            .map(str::to_owned)
    });
    let content_type = main.as_deref().and_then(|main| {
        let types = package.read_xml("[Content_Types].xml").ok()??;
        types
            .elements()
            .filter(|element| element.name.ends_with("Override"))
            .find(|element| {
                element
                    .attr("PartName")
                    .is_some_and(|name| name.trim_start_matches('/').eq_ignore_ascii_case(main))
            })
            .and_then(|element| element.attr("ContentType"))
            .map(str::to_owned)
    });
    if let Some(content_type) = content_type {
        for (marker, kind) in [
            ("wordprocessingml", OfficeKind::Word),
            ("spreadsheetml", OfficeKind::Excel),
            ("presentationml", OfficeKind::PowerPoint),
        ] {
            if content_type.contains(marker) {
                return Some(kind);
            }
        }
    }
    let main = main.unwrap_or_default();
    [
        ("word/document.xml", OfficeKind::Word),
        ("xl/workbook.xml", OfficeKind::Excel),
        ("ppt/presentation.xml", OfficeKind::PowerPoint),
    ]
    .into_iter()
    .find(|(part, _)| main.eq_ignore_ascii_case(part) || package.has_part(part))
    .map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = PackageWriter::new();
        for (name, content) in parts {
            writer.add(name, content).unwrap();
        }
        writer.finish().unwrap()
    }

    const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="MAIN"/></Relationships>"#;

    #[test]
    fn tells_the_kinds_apart_by_content_type() {
        for (main, content_type, kind) in [
            (
                "word/document.xml",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
                OfficeKind::Word,
            ),
            (
                "xl/workbook.xml",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                OfficeKind::Excel,
            ),
            (
                "custom/deck.xml",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
                OfficeKind::PowerPoint,
            ),
        ] {
            let types = format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/{main}" ContentType="{content_type}"/></Types>"#
            );
            let bytes = package(&[
                ("[Content_Types].xml", &types),
                ("_rels/.rels", &RELS.replace("MAIN", main)),
                (main, "<x/>"),
            ]);
            assert_eq!(office_kind(&bytes), Some(kind), "{main}");
        }
    }

    #[test]
    fn falls_back_to_the_usual_part_names() {
        let bytes = package(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<x/>"),
        ]);
        assert_eq!(office_kind(&bytes), Some(OfficeKind::Excel));
        let bytes = package(&[("[Content_Types].xml", "<Types/>")]);
        assert_eq!(office_kind(&bytes), None);
        assert_eq!(office_kind(b"not a zip"), None);
    }
}
