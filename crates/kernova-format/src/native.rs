//! Kernova's own file formats: `.knd` documents, `.kns` spreadsheets and
//! `.knp` presentations.
//!
//! All three are the same kind of ZIP package, like DOCX and ODF, with these
//! entries:
//!
//! - `mimetype`: the first entry, stored uncompressed, holding the kind's
//!   media type ([`PackageKind::mime_type`]). Placed first so the type shows
//!   in the file's first bytes, and a file is known by its content, not only
//!   by its name.
//! - `manifest.json`: `{"format": "kernova", "kind": "document", "version":
//!   1, "generator": ...}`.
//! - `document.json`, `workbook.json` or `presentation.json`: the model, as
//!   serialized by `kernova-document`, `kernova-sheet` or `kernova-slides`.
//! - `media/…`: the pictures the model shows, stored as they are.
//! - `office/…`: for a file that began as an Office one, that file with
//!   every edit since, so that saving as an Office file again still finds
//!   what Kernova does not show; and notes on how the two belong together.
//!
//! Later versions add entries (comments, AI conversations and suggestions)
//! rather than change these, and readers skip entries they do not know. The
//! manifest's `version` goes up only when a reader of an older version
//! would misread the file; such a file is refused, not guessed at.

use kernova_document::{Document, ImageData, ImageId, Imported};
use kernova_ooxml::{OfficeKind, office_kind};
use kernova_sheet::{CellRef, Change, SheetId, SourceFile, StyleId, Workbook};
use kernova_slides::Presentation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read, Seek, Write};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The media type in a document package's `mimetype` entry.
pub const MIME_TYPE: &str = PackageKind::Document.mime_type();

/// The newest package version this build reads. It writes the oldest that
/// can hold what is in the file, so that older versions of Kernova open what
/// they can.
///
/// - 1: the first.
/// - 2: Kernova 0.3. Texts beside a document's body: footnotes, comments,
///   text boxes. Tracked changes. Themes, and colors and fonts that follow them. A workbook
///   whose first style, which cells without one of their own have, is not
///   the plain one.
pub const FORMAT_VERSION: u32 = 2;

/// Entries bigger than this are refused, so a damaged or hostile file cannot
/// exhaust memory.
const MAX_ENTRY_SIZE: u64 = 512 * 1024 * 1024;

const FORMAT_NAME: &str = "kernova";

/// What a Kernova package holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageKind {
    /// A document, `.knd`.
    Document,
    /// A spreadsheet workbook, `.kns`.
    Spreadsheet,
    /// A presentation, `.knp`.
    Presentation,
}

impl PackageKind {
    pub const ALL: [PackageKind; 3] = [
        PackageKind::Document,
        PackageKind::Spreadsheet,
        PackageKind::Presentation,
    ];

    /// The extension of files of this kind, without a dot.
    pub const fn extension(self) -> &'static str {
        match self {
            PackageKind::Document => "knd",
            PackageKind::Spreadsheet => "kns",
            PackageKind::Presentation => "knp",
        }
    }

    pub const fn mime_type(self) -> &'static str {
        match self {
            PackageKind::Document => "application/vnd.kernova.document+zip",
            PackageKind::Spreadsheet => "application/vnd.kernova.spreadsheet+zip",
            PackageKind::Presentation => "application/vnd.kernova.presentation+zip",
        }
    }

    /// The name shown to the user, such as “Kernova 文档”.
    pub const fn name(self) -> &'static str {
        match self {
            PackageKind::Document => "Kernova 文档",
            PackageKind::Spreadsheet => "Kernova 表格",
            PackageKind::Presentation => "Kernova 演示文稿",
        }
    }

    /// The entry holding the model.
    const fn entry(self) -> &'static str {
        match self {
            PackageKind::Document => "document.json",
            PackageKind::Spreadsheet => "workbook.json",
            PackageKind::Presentation => "presentation.json",
        }
    }

    fn from_mime_type(mime_type: &[u8]) -> Option<PackageKind> {
        let mime_type = mime_type.trim_ascii();
        PackageKind::ALL
            .into_iter()
            .find(|kind| kind.mime_type().as_bytes() == mime_type)
    }
}

impl fmt::Display for PackageKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}（.{}）", self.name(), self.extension())
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    /// Missing in packages written before there was more than one kind,
    /// which were all documents.
    #[serde(default = "document_kind")]
    kind: PackageKind,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generator: Option<String>,
}

/// The entries with the Word file of a document.
const OFFICE_DOCUMENT: &str = "office/document.docx";
const OFFICE_DOCUMENT_NOTES: &str = "office/document.json";

/// The entries with the Excel file of a workbook.
const OFFICE_WORKBOOK: &str = "office/workbook.xlsx";
const OFFICE_NOTES: &str = "office/workbook.json";

/// The entries with the PowerPoint file of a presentation.
const OFFICE_DECK: &str = "office/presentation.pptx";
const OFFICE_DECK_NOTES: &str = "office/presentation.json";

/// How a model and the Office file beside it belong together.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OfficeNotes {
    /// The ids in the model of the file's parts, in the file's order.
    ids: Vec<u64>,
    /// The file's cell format that a style of the model is from.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    formats: BTreeMap<u32, u32>,
    /// The same for single cells of a sheet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cells: Vec<(SheetId, CellRef, u32)>,
    /// The edits that moved cells since the file was as it is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    trail: Vec<Change>,
}

/// The numbers in a document of what is in the Word file beside it.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DocumentNotes {
    ids: Vec<u64>,
}

/// Which slides and shapes of the PowerPoint file beside a presentation its
/// own are.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DeckNotes {
    slides: Vec<SlideNotes>,
}

/// A slide's number among those of the file, from 1, and the numbers of its
/// shapes among all shapes of the file. What is not in the file has none.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SlideNotes {
    from: Option<u64>,
    shapes: Vec<Option<u64>>,
}

fn document_kind() -> PackageKind {
    PackageKind::Document
}

/// Why a Kernova file could not be read or written. The messages are
/// written for the person using Kernova, and name the kind of file that
/// was expected; details follow on a second line.
#[derive(Debug, thiserror::Error)]
pub enum NativeError {
    #[error("这个文件不是有效的 {kind}，可能已经损坏。\n详细信息：{source}")]
    Zip { kind: PackageKind, source: ZipError },
    #[error("这个文件不是 {kind}。\n详细信息：{detail}")]
    NotKernova { kind: PackageKind, detail: String },
    /// A Kernova package of another kind, such as a spreadsheet opened as a
    /// document.
    #[error("这个文件是 {found}，不是 {expected}。")]
    WrongKind {
        expected: PackageKind,
        found: PackageKind,
    },
    #[error(
        "这个文件是用更新版本的 Kernova 保存的（格式版本 {found}，当前版本最高能读取 {supported}），\
         请升级 Kernova 后再打开。"
    )]
    TooNew { found: u32, supported: u32 },
    #[error("{kind} 的数据已经损坏。\n详细信息：{detail}")]
    Damaged { kind: PackageKind, detail: String },
    #[error("读写 Kernova 文件时出错：{0}")]
    Io(#[from] std::io::Error),
}

/// Writes a document as a `.knd` package. The output depends only on the
/// document, so saving an unchanged document gives the same bytes.
///
/// A document that came from a Word file takes that file along with the
/// edits made since, so that nothing deleted is still in it.
pub fn export(doc: &Document) -> Result<Vec<u8>, NativeError> {
    let doc = doc.for_file().without_unused();
    let office = match kernova_docx::export_source(&doc) {
        Ok(file) => file.map(|(file, ids)| (file.bytes, DocumentNotes { ids })),
        // This file is where the work is safe when the Word file cannot be
        // written.
        Err(_) => document_as_it_was(&doc),
    };
    write_document(&doc, office)
}

/// Writes a document as a `.knd` package for Kernova to read back after a
/// crash, which is quick: the Word file it came from goes in as it was.
pub fn export_copy(doc: &Document) -> Result<Vec<u8>, NativeError> {
    let doc = doc.without_unused();
    let office = document_as_it_was(&doc);
    write_document(&doc, office)
}

fn document_as_it_was(doc: &Document) -> Option<(Vec<u8>, DocumentNotes)> {
    let source = doc.source()?;
    let ids = source.ids().to_vec();
    Some((source.bytes().to_vec(), DocumentNotes { ids }))
}

fn write_document(
    doc: &Document,
    office: Option<(Vec<u8>, DocumentNotes)>,
) -> Result<Vec<u8>, NativeError> {
    let kind = PackageKind::Document;
    let mut extra = Vec::new();
    if let Some((bytes, notes)) = office {
        let notes = serde_json::to_vec(&notes).map_err(|error| damaged(kind, error))?;
        extra.push((OFFICE_DOCUMENT_NOTES, notes));
        extra.push((OFFICE_DOCUMENT, bytes));
    }
    write_package(kind, doc.format_version(), doc, doc.images(), &extra)
}

/// Reads a `.knd` package.
pub fn import(bytes: &[u8]) -> Result<Imported, NativeError> {
    let kind = PackageKind::Document;
    let (mut archive, json) = read_package(kind, bytes)?;
    let mut document: Document =
        serde_json::from_slice(&json).map_err(|error| damaged(kind, error))?;
    let images = read_images(kind, &mut archive, document.images())?;
    let missing = images.missing;
    for (id, bytes) in images.found {
        document.set_image_bytes(id, bytes);
    }
    if let Some(file) = read_entry(kind, &mut archive, OFFICE_DOCUMENT)?
        && office_kind(&file) == Some(OfficeKind::Word)
        && let Some(notes) = read_entry(kind, &mut archive, OFFICE_DOCUMENT_NOTES)?
        && let Ok(notes) = serde_json::from_slice::<DocumentNotes>(&notes)
    {
        document.set_source(Some(SourceFile::with_ids(file, notes.ids)));
    }
    Ok(Imported {
        document,
        warnings: missing_pictures(missing),
        kept: Vec::new(),
    })
}

/// Writes a workbook as a `.kns` package. Formula results are saved with
/// their formulas, so a reader shows them without recalculating.
///
/// A workbook that came from an Excel file takes that file along with the
/// edits made since, so that nothing deleted is still in it.
pub fn export_workbook(workbook: &Workbook) -> Result<Vec<u8>, NativeError> {
    let office = match kernova_xlsx::export_source(workbook) {
        Ok(file) => file.map(|file| {
            let notes = OfficeNotes {
                ids: file.ids.iter().map(|id| id.0).collect(),
                formats: file.formats.iter().map(|(id, f)| (id.0, *f)).collect(),
                cells: file.cells,
                trail: Vec::new(),
            };
            (file.bytes, notes)
        }),
        // This file is where the work is safe when the Excel file cannot be
        // written.
        Err(_) => source_as_it_was(workbook),
    };
    write_workbook(workbook, office)
}

/// Writes a workbook as a `.kns` package for Kernova to read back after a
/// crash, which is quick: the Excel file it came from goes in as it was,
/// with a list of what became of its cells.
pub fn export_workbook_copy(workbook: &Workbook) -> Result<Vec<u8>, NativeError> {
    write_workbook(workbook, source_as_it_was(workbook))
}

fn source_as_it_was(workbook: &Workbook) -> Option<(Vec<u8>, OfficeNotes)> {
    let source = workbook.source()?;
    let formats = workbook.styles().iter().enumerate();
    let notes = OfficeNotes {
        ids: source.ids().to_vec(),
        formats: formats
            .filter_map(|(id, style)| Some((id as u32, style.file_format?)))
            .collect(),
        cells: Vec::new(),
        trail: workbook.trail().to_vec(),
    };
    Some((source.bytes().to_vec(), notes))
}

fn write_workbook(
    workbook: &Workbook,
    office: Option<(Vec<u8>, OfficeNotes)>,
) -> Result<Vec<u8>, NativeError> {
    let kind = PackageKind::Spreadsheet;
    let mut extra = Vec::new();
    if let Some((bytes, notes)) = office {
        let notes = serde_json::to_vec(&notes).map_err(|error| damaged(kind, error))?;
        extra.push((OFFICE_NOTES, notes));
        extra.push((OFFICE_WORKBOOK, bytes));
    }
    let version = workbook.format_version();
    let workbook = workbook.without_unused();
    write_package(kind, version, &workbook, workbook.images(), &extra)
}

/// Reads a `.kns` package, with notes on pictures whose data is missing. The
/// workbook is recalculated as it is read.
pub fn import_workbook(bytes: &[u8]) -> Result<(Workbook, Vec<String>), NativeError> {
    let kind = PackageKind::Spreadsheet;
    let (mut archive, json) = read_package(kind, bytes)?;
    let mut workbook: Workbook =
        serde_json::from_slice(&json).map_err(|error| damaged(kind, error))?;
    let images = read_images(kind, &mut archive, workbook.images())?;
    for (id, bytes) in images.found {
        workbook.set_image_bytes(id, bytes);
    }
    if let Some(file) = read_entry(kind, &mut archive, OFFICE_WORKBOOK)?
        && office_kind(&file) == Some(OfficeKind::Excel)
        && let Some(notes) = read_entry(kind, &mut archive, OFFICE_NOTES)?
        && let Ok(notes) = serde_json::from_slice::<OfficeNotes>(&notes)
        && workbook.restore_source(SourceFile::with_ids(file, notes.ids), notes.trail)
    {
        workbook.set_file_formats(|StyleId(id)| notes.formats.get(&id).copied());
        for (sheet, at, format) in notes.cells {
            workbook.set_cell_format(sheet, at, format);
        }
    }
    Ok((workbook, missing_pictures(images.missing)))
}

/// Writes a presentation as a `.knp` package, with its pictures beside it.
///
/// A presentation that came from a PowerPoint file takes that file along
/// with the edits made since, so that nothing deleted is still in it.
pub fn export_presentation(presentation: &Presentation) -> Result<Vec<u8>, NativeError> {
    let presentation = presentation.without_unused();
    let office = deck_with_edits(&presentation);
    write_presentation(&presentation, office)
}

/// Writes a presentation as a `.knp` package for Kernova to read back after
/// a crash, which is quick: the PowerPoint file it came from goes in as it
/// was.
pub fn export_presentation_copy(presentation: &Presentation) -> Result<Vec<u8>, NativeError> {
    let presentation = presentation.without_unused();
    let source = presentation.source();
    let origins = presentation.slides().iter().flat_map(|slide| {
        let shapes = slide.shapes.iter().map(|shape| &shape.origin);
        std::iter::once(&slide.origin).chain(shapes)
    });
    // What was pasted from another file takes more than the one file.
    let is_mixed = source.is_some_and(|source| {
        let mut sources = origins.filter_map(|origin| origin.source());
        sources.any(|other| !other.is(source))
    });
    let office = if is_mixed {
        deck_with_edits(&presentation)
    } else {
        deck_as_it_was(&presentation)
    };
    write_presentation(&presentation, office)
}

fn deck_with_edits(presentation: &Presentation) -> Option<(Vec<u8>, DeckNotes)> {
    match kernova_pptx::export_source(presentation) {
        // The file has the same slides and shapes, one for one.
        Ok(file) => file.map(|file| {
            let mut shapes = 0;
            let slides = presentation.slides().iter().zip(1..);
            let slides = slides.map(|(slide, number)| SlideNotes {
                from: Some(number),
                shapes: slide
                    .shapes
                    .iter()
                    .map(|_| {
                        shapes += 1;
                        Some(shapes)
                    })
                    .collect(),
            });
            let slides = slides.collect();
            (file.bytes, DeckNotes { slides })
        }),
        // This file is where the work is safe when the PowerPoint file
        // cannot be written.
        Err(_) => deck_as_it_was(presentation),
    }
}

fn deck_as_it_was(presentation: &Presentation) -> Option<(Vec<u8>, DeckNotes)> {
    let source = presentation.source()?;
    let slides = presentation.slides().iter().map(|slide| SlideNotes {
        from: slide.origin.within(source),
        shapes: slide
            .shapes
            .iter()
            .map(|shape| shape.origin.within(source))
            .collect(),
    });
    let slides = slides.collect();
    Some((source.bytes().to_vec(), DeckNotes { slides }))
}

fn write_presentation(
    presentation: &Presentation,
    office: Option<(Vec<u8>, DeckNotes)>,
) -> Result<Vec<u8>, NativeError> {
    let kind = PackageKind::Presentation;
    let mut extra = Vec::new();
    if let Some((bytes, notes)) = office {
        let notes = serde_json::to_vec(&notes).map_err(|error| damaged(kind, error))?;
        extra.push((OFFICE_DECK_NOTES, notes));
        extra.push((OFFICE_DECK, bytes));
    }
    let version = presentation.format_version();
    write_package(kind, version, presentation, presentation.images(), &extra)
}

/// Reads a `.knp` package, with notes on pictures whose data is missing.
pub fn import_presentation(bytes: &[u8]) -> Result<(Presentation, Vec<String>), NativeError> {
    let kind = PackageKind::Presentation;
    let (mut archive, json) = read_package(kind, bytes)?;
    let mut presentation: Presentation =
        serde_json::from_slice(&json).map_err(|error| damaged(kind, error))?;
    let images = read_images(kind, &mut archive, presentation.images())?;
    for (id, bytes) in images.found {
        presentation.set_image_bytes(id, bytes);
    }
    if let Some(file) = read_entry(kind, &mut archive, OFFICE_DECK)?
        && office_kind(&file) == Some(OfficeKind::PowerPoint)
        && let Some(notes) = read_entry(kind, &mut archive, OFFICE_DECK_NOTES)?
        && let Ok(notes) = serde_json::from_slice::<DeckNotes>(&notes)
    {
        restore_deck(&mut presentation, file, &notes);
    }
    Ok((presentation, missing_pictures(images.missing)))
}

/// Gives a presentation its PowerPoint file, unless the notes on it are
/// about another one.
fn restore_deck(presentation: &mut Presentation, file: Vec<u8>, notes: &DeckNotes) {
    let slides = presentation.slides();
    let fits = slides.len() == notes.slides.len()
        && slides
            .iter()
            .zip(&notes.slides)
            .all(|(slide, notes)| slide.shapes.len() == notes.shapes.len());
    if !fits {
        return;
    }
    let slides = || slides.iter().zip(&notes.slides);
    let slide_numbers = slides()
        .filter_map(|(slide, notes)| Some((slide.id, notes.from?)))
        .collect();
    let shape_numbers = slides()
        .flat_map(|(slide, notes)| slide.shapes.iter().zip(&notes.shapes))
        .filter_map(|(shape, number)| Some((shape.id, (*number)?)))
        .collect();
    presentation.restore_source(SourceFile::new(file), &slide_numbers, &shape_numbers);
}

/// What a ZIP archive holds, judged by its `mimetype`, if it is a Kernova
/// package.
pub fn package_kind<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Option<PackageKind> {
    // Any kind works for reading the entry; it only names the file in errors.
    match read_entry(PackageKind::Document, archive, "mimetype") {
        Ok(Some(mimetype)) => PackageKind::from_mime_type(&mimetype),
        _ => None,
    }
}

/// What the bytes hold, if they are a Kernova package.
pub fn sniff(bytes: &[u8]) -> Option<PackageKind> {
    if !bytes.starts_with(b"PK\x03\x04") {
        return None;
    }
    package_kind(&mut ZipArchive::new(Cursor::new(bytes)).ok()?)
}

/// Writes a package that a reader of `version` or newer reads right, with
/// further entries, by name, after the pictures.
fn write_package<T: Serialize>(
    kind: PackageKind,
    version: u32,
    model: &T,
    images: &BTreeMap<ImageId, ImageData>,
    extra: &[(&str, Vec<u8>)],
) -> Result<Vec<u8>, NativeError> {
    let zip_error = |source| NativeError::Zip { kind, source };
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let manifest = Manifest {
        format: FORMAT_NAME.into(),
        kind,
        version,
        generator: Some(format!("Kernova {}", env!("CARGO_PKG_VERSION"))),
    };

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("mimetype", stored).map_err(zip_error)?;
    zip.write_all(kind.mime_type().as_bytes())?;
    zip.start_file("manifest.json", deflated)
        .map_err(zip_error)?;
    serde_json::to_writer_pretty(&mut zip, &manifest).map_err(|error| damaged(kind, error))?;
    zip.start_file(kind.entry(), deflated).map_err(zip_error)?;
    serde_json::to_writer(&mut zip, model).map_err(|error| damaged(kind, error))?;
    // Pictures are compressed already.
    for (id, image) in images {
        zip.start_file(media_entry(*id, image), stored)
            .map_err(zip_error)?;
        zip.write_all(&image.bytes)?;
    }
    for (name, bytes) in extra {
        // An Office file is a ZIP package itself.
        let options = if name.ends_with(".json") {
            deflated
        } else {
            stored
        };
        zip.start_file(*name, options).map_err(zip_error)?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish().map_err(zip_error)?.into_inner())
}

/// An opened package and its model's JSON.
type Opened<'a> = (ZipArchive<Cursor<&'a [u8]>>, Vec<u8>);

/// Opens a package of the given kind and reads its model's JSON.
fn read_package(kind: PackageKind, bytes: &[u8]) -> Result<Opened<'_>, NativeError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|source| NativeError::Zip { kind, source })?;

    let mimetype =
        read_entry(kind, &mut archive, "mimetype")?.ok_or_else(|| NativeError::NotKernova {
            kind,
            detail: "文件中没有 mimetype 条目".into(),
        })?;
    match PackageKind::from_mime_type(&mimetype) {
        Some(found) if found == kind => {}
        Some(found) => {
            return Err(NativeError::WrongKind {
                expected: kind,
                found,
            });
        }
        None => {
            return Err(NativeError::NotKernova {
                kind,
                detail: format!("文件类型是 {:?}", String::from_utf8_lossy(&mimetype).trim()),
            });
        }
    }

    let manifest =
        read_entry(kind, &mut archive, "manifest.json")?.ok_or_else(|| NativeError::Damaged {
            kind,
            detail: "缺少 manifest.json".into(),
        })?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest).map_err(|error| damaged(kind, error))?;
    if manifest.format != FORMAT_NAME {
        return Err(NativeError::NotKernova {
            kind,
            detail: format!("清单中的格式是 {:?}", manifest.format),
        });
    }
    if manifest.version > FORMAT_VERSION {
        return Err(NativeError::TooNew {
            found: manifest.version,
            supported: FORMAT_VERSION,
        });
    }
    if manifest.kind != kind {
        return Err(NativeError::Damaged {
            kind,
            detail: format!("清单说这是 {}，文件类型却是 {kind}", manifest.kind.name()),
        });
    }

    let json =
        read_entry(kind, &mut archive, kind.entry())?.ok_or_else(|| NativeError::Damaged {
            kind,
            detail: format!("缺少 {}", kind.entry()),
        })?;
    Ok((archive, json))
}

/// The pictures' bytes, read from their entries.
struct Pictures {
    found: Vec<(ImageId, Vec<u8>)>,
    missing: usize,
}

fn read_images<R: Read + Seek>(
    kind: PackageKind,
    archive: &mut ZipArchive<R>,
    images: &BTreeMap<ImageId, ImageData>,
) -> Result<Pictures, NativeError> {
    let mut pictures = Pictures {
        found: Vec::new(),
        missing: 0,
    };
    for (id, image) in images {
        match read_entry(kind, archive, &media_entry(*id, image))? {
            Some(bytes) => pictures.found.push((*id, bytes)),
            None => pictures.missing += 1,
        }
    }
    Ok(pictures)
}

fn missing_pictures(missing: usize) -> Vec<String> {
    if missing == 0 {
        Vec::new()
    } else {
        vec![format!("有 {missing} 张图片的数据缺失，显示为空白。")]
    }
}

/// The entry that holds a picture's bytes, such as `media/img3.png`.
fn media_entry(id: ImageId, image: &ImageData) -> String {
    format!("media/{id}.{}", image.format.extension())
}

fn read_entry<R: Read + Seek>(
    kind: PackageKind,
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, NativeError> {
    let too_big = || NativeError::Damaged {
        kind,
        detail: format!("{name} 太大"),
    };
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(source) => return Err(NativeError::Zip { kind, source }),
    };
    if entry.size() > MAX_ENTRY_SIZE {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    entry.take(MAX_ENTRY_SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ENTRY_SIZE {
        return Err(too_big());
    }
    Ok(Some(bytes))
}

fn damaged(kind: PackageKind, error: serde_json::Error) -> NativeError {
    NativeError::Damaged {
        kind,
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{
        Color, Comment, LineSpacing, ListDef, ListRef, Moment, Origin, PageSetup, Paragraph,
        Position, Range, Run, RunProps, Stamp, StoryKind, StyleId,
    };

    fn rich_document() -> Document {
        let mut builder = Document::builder();
        builder.meta.title = Some("季度报告".into());
        builder.meta.author = Some("Kernova".into());
        builder.last_section.page = PageSetup::letter().rotated();
        let list = builder.add_list(ListDef::ordered(3));
        let mut body = Paragraph::with_text("正文，").with_run(Run::styled(
            "加粗红字",
            RunProps {
                bold: Some(true),
                color: Some(Color::rgb(0xC0, 0, 0)),
                font_family_east_asia: Some("宋体".into()),
                font_size: Some(12.0),
                ..Default::default()
            },
        ));
        body.props.first_line_indent = Some(21.0);
        body.props.line_spacing = Some(LineSpacing::Exact(18.0));
        builder
            .push(Paragraph::with_text("标题").with_style(StyleId::heading(1)))
            .push(body)
            .push(Paragraph::with_text("第一项").with_list(ListRef { list, level: 0 }))
            .push(Paragraph::with_text("line\nbreak\ttab\u{c}page"));
        builder.build()
    }

    #[test]
    fn round_trip_keeps_everything() {
        let doc = rich_document();
        let bytes = export(&doc).unwrap();
        let imported = import(&bytes).unwrap();
        assert_eq!(imported.document, doc);
        assert!(imported.warnings.is_empty());
    }

    /// Text put in, taken out and formatted anew, and a paragraph cut.
    fn track_changes(doc: &mut Document) {
        let by = Stamp::new("张三", Moment::new(1_766_000_000, 480));
        let start = doc.start();
        let body = doc.blocks()[1].id;
        let word = Range::new(Position::new(body, 0), Position::new(body, 6));
        doc.edit(Origin::User, |tx| {
            tx.update_settings(|settings| settings.track_changes = true)
        })
        .unwrap();
        doc.edit_by(Origin::User, by, |tx| {
            tx.format_text(word, |props| props.italic = Some(true))?;
            tx.delete(Range::new(start, Position::new(start.block, 3)))?;
            tx.split_block(Position::new(body, 9))?;
            tx.insert_text(Position::new(body, 0), "新")
        })
        .unwrap();
    }

    #[test]
    fn tracked_changes_are_kept() {
        let mut doc = rich_document();
        track_changes(&mut doc);
        let changes = doc.tracked_changes();
        assert!(changes.len() > 3, "{changes:?}");
        let imported = import(&export(&doc).unwrap()).unwrap().document;
        assert_eq!(imported, doc);
        assert_eq!(imported.tracked_changes(), changes);
        // Files keep saying it like this.
        let run = serde_json::to_string(&doc.paragraph(doc.start().block).unwrap().runs[0]);
        assert_eq!(
            run.unwrap(),
            r#"{"text":"标","props":{"tracked":{"deleted":{"author":"张三","at":"2025-12-18T03:33:00+08:00"}}}}"#
        );
    }

    #[test]
    fn a_file_without_personal_information_names_no_one() {
        let mut doc = rich_document();
        track_changes(&mut doc);
        let body = Range::new(doc.start(), doc.end());
        let by = Stamp::new("李四", Moment::new(1_766_000_000, 480));
        doc.edit(Origin::User, |tx| {
            let text = vec![Paragraph::with_text("好")];
            tx.add_comment(body, Comment::new(by), text)?;
            tx.update_settings(|settings| settings.remove_personal_information = true)
        })
        .unwrap();
        let saved = import(&export(&doc).unwrap()).unwrap().document;
        assert!(saved.settings().remove_personal_information);
        assert_eq!(saved.meta().author, None);
        let stamps = saved.tracked_changes().into_iter().map(|change| change.by);
        let stamps = stamps.chain(saved.comments().values().map(|comment| comment.by.clone()));
        for stamp in stamps {
            assert_eq!((stamp.author.name(), stamp.at), ("作者", None));
        }
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("张三") && !json.contains("李四"), "{json}");
        // The document still knows.
        assert_eq!(doc.tracked_changes()[0].by.author.name(), "张三");
    }

    #[test]
    fn pictures_are_stored_beside_the_document() {
        let mut doc = rich_document();
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 3, 8, 6, 0, 0, 0]);
        let start = doc.start();
        doc.edit(kernova_document::Origin::User, |tx| {
            let image = tx.add_image(ImageData::from_bytes(png.clone()).unwrap())?;
            // A picture no text shows is not saved.
            tx.add_image(ImageData::from_bytes(png.clone()).unwrap())?;
            tx.insert_image(
                start,
                kernova_document::InlineImage {
                    placement: None,
                    image,
                    width: 3.0,
                    height: 2.25,
                },
            )
        })
        .unwrap();
        let imported = import(&export(&doc).unwrap()).unwrap();
        assert!(imported.warnings.is_empty());
        assert_eq!(imported.document, doc.without_unused());
        assert_eq!(imported.document.images().len(), 1);
        let (_, image) = imported.document.images().iter().next().unwrap();
        assert_eq!(&image.bytes[..], &png[..]);
        assert_eq!((image.width, image.height), (4, 3));
    }

    #[test]
    fn tables_are_kept() {
        let mut doc = rich_document();
        let start = doc.start();
        doc.edit(kernova_document::Origin::User, |tx| {
            let (table, first) =
                tx.insert_table(start, kernova_document::TableDef::new(2, 2, 200.0))?;
            tx.insert_text(first, "格")?;
            tx.update_table(table, |grid| {
                grid.rows[0].header = true;
                grid.borders = false;
            })?;
            // A table no paragraph is in any more is not saved.
            let (gone, _) = tx.insert_table(start, kernova_document::TableDef::new(1, 1, 50.0))?;
            tx.remove_table(gone)?;
            Ok(())
        })
        .unwrap();
        let imported = import(&export(&doc).unwrap()).unwrap();
        assert!(imported.warnings.is_empty());
        assert_eq!(imported.document, doc.without_unused());
        assert_eq!(imported.document.tables().len(), 1);
        let (_, table) = imported.document.tables().iter().next().unwrap();
        assert!(table.rows[0].header && !table.borders);
    }

    #[test]
    fn mimetype_comes_first_uncompressed() {
        let bytes = export(&Document::new()).unwrap();
        // Local file header: 30 fixed bytes, then the name, then the data.
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MIME_TYPE.len()], MIME_TYPE.as_bytes());
    }

    #[test]
    fn export_is_deterministic() {
        let doc = rich_document();
        assert_eq!(export(&doc).unwrap(), export(&doc).unwrap());
    }

    fn package(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn the_version_says_who_can_read_the_file() {
        let version = |doc: &Document| {
            let bytes = export(doc).unwrap();
            let mut archive = ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
            let kind = PackageKind::Document;
            let manifest = read_entry(kind, &mut archive, "manifest.json");
            let manifest: Manifest = serde_json::from_slice(&manifest.unwrap().unwrap()).unwrap();
            assert_eq!(import(&bytes).unwrap().document, *doc);
            manifest.version
        };
        // What older versions of Kernova would lose, they must not open.
        let mut doc = rich_document();
        assert_eq!(version(&doc), 1);
        let new = vec![Paragraph::with_text("脚注")];
        let add = |tx: &mut kernova_document::Tx<'_>| tx.add_story(StoryKind::Footnote, new);
        doc.edit(Origin::User, add).unwrap();
        assert_eq!(version(&doc), 2);
        // Sections and fields are new as well, without any header.
        type Edit = fn(&mut kernova_document::Tx<'_>) -> Result<(), kernova_document::EditError>;
        let edits: [Edit; 5] = [
            |tx| {
                let start = tx.doc().start();
                tx.insert_section_break(start, Default::default())?;
                Ok(())
            },
            |tx| {
                tx.update_section(kernova_document::SectionId::LAST, |last| {
                    last.first_page_number = Some(3)
                })
            },
            |tx| tx.update_settings(|settings| settings.different_even_pages = true),
            |tx| tx.update_settings(|settings| settings.track_changes = true),
            |tx| {
                let start = tx.doc().start();
                tx.insert_field(start, kernova_document::FieldKind::PageNumber.into())?;
                Ok(())
            },
        ];
        for edit in edits {
            let mut doc = rich_document();
            doc.edit(Origin::User, edit).unwrap();
            assert_eq!(version(&doc), 2);
        }
        // So are tracked changes, once no more are.
        let mut doc = rich_document();
        track_changes(&mut doc);
        doc.edit(Origin::User, |tx| {
            tx.update_settings(|settings| settings.track_changes = false)
        })
        .unwrap();
        assert_eq!(version(&doc), 2);
    }

    #[test]
    fn refuses_newer_versions() {
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            ("manifest.json", r#"{"format":"kernova","version":99}"#),
            ("document.json", "{}"),
        ]);
        assert!(matches!(
            import(&bytes),
            Err(NativeError::TooNew {
                found: 99,
                supported: FORMAT_VERSION
            })
        ));
    }

    #[test]
    fn refuses_other_files() {
        assert!(matches!(import(b"not a zip"), Err(NativeError::Zip { .. })));
        let docx_like = package(&[("[Content_Types].xml", "<Types/>")]);
        assert!(matches!(
            import(&docx_like),
            Err(NativeError::NotKernova { .. })
        ));
        let wrong_type = package(&[("mimetype", "application/epub+zip")]);
        assert!(matches!(
            import(&wrong_type),
            Err(NativeError::NotKernova { .. })
        ));
    }

    #[test]
    fn reports_damaged_documents() {
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            (
                "manifest.json",
                r#"{"format":"kernova","kind":"document","version":1}"#,
            ),
            ("document.json", r#"{"blocks":[]}"#),
        ]);
        assert!(matches!(import(&bytes), Err(NativeError::Damaged { .. })));
        let missing = package(&[
            ("mimetype", MIME_TYPE),
            (
                "manifest.json",
                r#"{"format":"kernova","kind":"document","version":1}"#,
            ),
        ]);
        assert!(matches!(import(&missing), Err(NativeError::Damaged { .. })));
    }

    #[test]
    fn ignores_unknown_entries() {
        let doc = Document::new();
        let json = serde_json::to_string(&doc).unwrap();
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            (
                "manifest.json",
                r#"{"format":"kernova","kind":"document","version":1}"#,
            ),
            ("document.json", &json),
            ("ai/conversations.json", "[]"),
        ]);
        assert_eq!(import(&bytes).unwrap().document, doc);
    }

    #[test]
    fn each_kind_has_its_own_type_and_is_known_by_it() {
        let packages = [
            (PackageKind::Document, export(&Document::new()).unwrap()),
            (
                PackageKind::Spreadsheet,
                export_workbook(&Workbook::new()).unwrap(),
            ),
            (
                PackageKind::Presentation,
                export_presentation(&Presentation::new()).unwrap(),
            ),
        ];
        for (kind, bytes) in &packages {
            assert_eq!(&bytes[30..38], b"mimetype");
            assert_eq!(
                &bytes[38..38 + kind.mime_type().len()],
                kind.mime_type().as_bytes()
            );
            assert_eq!(sniff(bytes), Some(*kind));
        }
        let (_, sheet) = &packages[1];
        let error = import(sheet).unwrap_err();
        assert!(matches!(
            error,
            NativeError::WrongKind {
                expected: PackageKind::Document,
                found: PackageKind::Spreadsheet
            }
        ));
        assert_eq!(
            error.to_string(),
            "这个文件是 Kernova 表格（.kns），不是 Kernova 文档（.knd）。"
        );
        assert!(import_presentation(sheet).is_err());
        assert!(import_workbook(&packages[0].1).is_err());
        assert_eq!(sniff(b"not a zip"), None);
    }

    #[test]
    fn a_manifest_that_disagrees_with_the_type_is_damage() {
        let bytes = package(&[
            ("mimetype", MIME_TYPE),
            (
                "manifest.json",
                r#"{"format":"kernova","kind":"presentation","version":1}"#,
            ),
            ("document.json", "{}"),
        ]);
        assert!(matches!(import(&bytes), Err(NativeError::Damaged { .. })));
    }
}
