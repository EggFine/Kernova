//! Reading a DOCX package into a document.

mod body;
mod numbering;
mod props;
mod styles;

use crate::DocxError;
use crate::package::{Package, rel_type};
use crate::units::parse_length;
use crate::xml::Element;
use body::BodyReader;
use kernova_document::{Document, Imported, Metadata, PageSetup};
use numbering::Numbering;
use styles::StyleSheet;

/// A kind of content that was dropped or approximated. Each is reported
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    Tables,
    Images,
    Objects,
    Sections,
    HeadersFooters,
    TrackedChanges,
    Notes,
    Comments,
    Equations,
    HiddenText,
    UnreadableStyles,
    UnreadableNumbering,
    UnreadableProperties,
}

impl Warning {
    fn message(self) -> &'static str {
        match self {
            Warning::Tables => "Tables were converted to plain paragraphs, one per cell.",
            Warning::Images => "Images, shapes, charts and text boxes were left out.",
            Warning::Objects => {
                "Embedded objects, such as MathType equations or embedded documents, were left out."
            }
            Warning::Sections => {
                "The document has several sections; only the page setup of the last one was kept."
            }
            Warning::HeadersFooters => "Headers and footers were left out.",
            Warning::TrackedChanges => "Tracked changes were accepted.",
            Warning::Notes => "Footnotes and endnotes were left out.",
            Warning::Comments => "Comments were left out.",
            Warning::Equations => "Equations were converted to plain text.",
            Warning::HiddenText => "Hidden text was imported as visible text.",
            Warning::UnreadableStyles => {
                "The style definitions could not be read, so default styles were used."
            }
            Warning::UnreadableNumbering => {
                "The list definitions could not be read, so list formatting was dropped."
            }
            Warning::UnreadableProperties => {
                "The document properties (title, author and so on) could not be read."
            }
        }
    }
}

/// Warnings in the order they first came up.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    seen: Vec<Warning>,
}

impl Warnings {
    pub fn add(&mut self, warning: Warning) {
        if !self.seen.contains(&warning) {
            self.seen.push(warning);
        }
    }

    fn into_messages(self) -> Vec<String> {
        self.seen
            .into_iter()
            .map(|warning| warning.message().to_owned())
            .collect()
    }
}

/// Line height assumed for spacing given in lines when the document has no
/// grid: Chinese Word's default grid of 15.6 points.
const DEFAULT_LINE_PITCH: f32 = 15.6;

pub(crate) fn import(bytes: &[u8]) -> Result<Imported, DocxError> {
    let mut package = Package::open(bytes)?;
    let mut warnings = Warnings::default();

    let package_rels = package.relationships("").unwrap_or_default();
    let main = match package_rels.part_of_type(rel_type::OFFICE_DOCUMENT) {
        Some(part) if package.has_part(part) => part.to_owned(),
        // Files from careless generators may lack `_rels/.rels`.
        _ if package.has_part("word/document.xml") => "word/document.xml".to_owned(),
        _ => {
            return Err(DocxError::Invalid(
                "the package has no main document part".into(),
            ));
        }
    };
    let root = package
        .read_xml(&main)?
        .ok_or_else(|| DocxError::Invalid("the package has no main document part".into()))?;
    if !root.is("w:document") {
        return Err(DocxError::Invalid(
            "the main part is not a WordprocessingML document".into(),
        ));
    }
    let body = root
        .child("w:body")
        .ok_or_else(|| DocxError::Invalid("the document has no body".into()))?;
    let rels = package.relationships(&main).unwrap_or_default();

    let final_section = body.elements().filter(|e| e.is("w:sectPr")).last();
    let line_pitch = final_section
        .and_then(|section| section.child("w:docGrid"))
        .and_then(|grid| grid.attr("w:linePitch"))
        .and_then(|pitch| parse_length(pitch, 20.0))
        .filter(|pitch| *pitch > 0.0)
        .unwrap_or(DEFAULT_LINE_PITCH);

    let styles = match rels.part_of_type(rel_type::STYLES) {
        Some(part) => match package.read_xml(part) {
            Ok(Some(root)) => StyleSheet::parse(&root, line_pitch),
            Ok(None) => StyleSheet::fallback(),
            Err(_) => {
                warnings.add(Warning::UnreadableStyles);
                StyleSheet::fallback()
            }
        },
        None => StyleSheet::fallback(),
    };
    let numbering = match rels.part_of_type(rel_type::NUMBERING) {
        Some(part) => match package.read_xml(part) {
            Ok(root) => root.map(|root| Numbering::parse(&root)),
            Err(_) => {
                warnings.add(Warning::UnreadableNumbering);
                None
            }
        },
        None => None,
    };

    let core_part = package_rels
        .part_of_type(rel_type::CORE_PROPERTIES)
        .unwrap_or("docProps/core.xml")
        .to_owned();
    let meta = match package.read_xml(&core_part) {
        Ok(Some(root)) => metadata(&root),
        Ok(None) => Metadata::default(),
        Err(_) => {
            warnings.add(Warning::UnreadableProperties);
            Metadata::default()
        }
    };

    let mut builder = Document::builder();
    builder.meta = meta;
    builder.page = final_section.map(page_setup).unwrap_or_default();
    BodyReader::new(
        &mut builder,
        &styles,
        numbering.as_ref(),
        &rels,
        &mut warnings,
        line_pitch,
    )
    .read(body, final_section);
    builder.styles = styles.styles;

    Ok(Imported {
        document: builder.build(),
        warnings: warnings.into_messages(),
    })
}

fn metadata(root: &Element) -> Metadata {
    let mut meta = Metadata::default();
    for child in root.elements() {
        let field = match child.name.as_str() {
            "dc:title" => &mut meta.title,
            "dc:creator" => &mut meta.author,
            "dc:subject" => &mut meta.subject,
            "cp:keywords" => &mut meta.keywords,
            "dc:description" => &mut meta.description,
            _ => continue,
        };
        let text = child.text();
        if !text.trim().is_empty() {
            *field = Some(text);
        }
    }
    meta
}

/// Page size and margins from a `w:sectPr`; what it leaves out stays as in
/// the default A4 page.
fn page_setup(section: &Element) -> PageSetup {
    let mut page = PageSetup::default();
    let length = |element: &Element, name: &str| {
        element
            .attr(name)
            .and_then(|value| parse_length(value, 20.0))
    };
    if let Some(size) = section.child("w:pgSz") {
        if let Some(width) = length(size, "w:w").filter(|w| *w > 0.0) {
            page.width = width;
        }
        if let Some(height) = length(size, "w:h").filter(|h| *h > 0.0) {
            page.height = height;
        }
    }
    if let Some(margins) = section.child("w:pgMar") {
        let m = &mut page.margins;
        // Negative top and bottom margins only say that text may not move
        // the margin; their size is what counts.
        for (name, field) in [
            ("w:top", &mut m.top),
            ("w:right", &mut m.right),
            ("w:bottom", &mut m.bottom),
            ("w:left", &mut m.left),
            ("w:header", &mut m.header),
            ("w:footer", &mut m.footer),
        ] {
            if let Some(value) = length(margins, name) {
                *field = value.abs();
            }
        }
        if let Some(gutter) = length(margins, "w:gutter").filter(|g| *g > 0.0) {
            m.left += gutter;
        }
    }
    page
}
