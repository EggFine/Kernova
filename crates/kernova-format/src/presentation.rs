//! Reading and writing presentations: Kernova's own `.knp` and
//! PowerPoint's PPTX.

use crate::{FileStamp, FormatError, ImportedPresentation, PackageKind, Saved, native, save_with};
use kernova_ooxml::OfficeKind;
use kernova_pptx::FileKind;
use kernova_slides::Presentation;
use std::fmt;
use std::fs;
use std::path::Path;

/// A presentation file format Kernova reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PresentationFormat {
    /// Kernova's own format, `.knp`; keeps everything.
    Native,
    /// PowerPoint's Office Open XML format. A `.pptm` may hold macros,
    /// which Kernova keeps and does not run; a `.ppsx` or `.ppsm` starts as
    /// a show in PowerPoint.
    Pptx,
}

impl PresentationFormat {
    pub const ALL: [PresentationFormat; 2] = [PresentationFormat::Native, PresentationFormat::Pptx];

    /// The extension new files get, without a dot.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// Every extension recognized as this format, without dots.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            PresentationFormat::Native => &["knp"],
            PresentationFormat::Pptx => &["pptx", "pptm", "ppsx", "ppsm"],
        }
    }

    /// The format with this extension, ignoring case and a leading dot.
    pub fn from_extension(extension: &str) -> Option<PresentationFormat> {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        PresentationFormat::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }

    /// The format of a file, judged by its extension.
    pub fn from_path(path: &Path) -> Option<PresentationFormat> {
        PresentationFormat::from_extension(path.extension()?.to_str()?)
    }

    /// The format of a file, judged by its content.
    pub fn sniff(bytes: &[u8]) -> Option<PresentationFormat> {
        if native::sniff(bytes) == Some(PackageKind::Presentation) {
            Some(PresentationFormat::Native)
        } else if kernova_ooxml::office_kind(bytes) == Some(OfficeKind::PowerPoint) {
            Some(PresentationFormat::Pptx)
        } else {
            None
        }
    }

    /// The name shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            PresentationFormat::Native => PackageKind::Presentation.name(),
            PresentationFormat::Pptx => "PowerPoint 演示文稿",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            PresentationFormat::Native => PackageKind::Presentation.mime_type(),
            PresentationFormat::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
        }
    }

    /// Whether saving in this format keeps everything in the presentation.
    pub fn is_lossless(self) -> bool {
        self == PresentationFormat::Native
    }
}

impl fmt::Display for PresentationFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A blank presentation: one title slide, as PowerPoint's has.
pub fn blank() -> Presentation {
    let mut presentation = Presentation::new();
    let _ = presentation.edit(kernova_slides::Origin::System, |tx| {
        tx.add_slide(0, kernova_slides::Layout::Title)
    });
    presentation
}

/// Reads a presentation from bytes in the given format.
pub fn import(
    format: PresentationFormat,
    bytes: &[u8],
) -> Result<ImportedPresentation, FormatError> {
    match format {
        PresentationFormat::Native => {
            let (presentation, warnings) = native::import_presentation(bytes)?;
            Ok(ImportedPresentation {
                presentation,
                warnings,
                kept: Vec::new(),
            })
        }
        PresentationFormat::Pptx => Ok(kernova_pptx::import(bytes)?),
    }
}

/// Writes a presentation as bytes in the given format.
pub fn export(
    format: PresentationFormat,
    presentation: &Presentation,
) -> Result<Vec<u8>, FormatError> {
    match format {
        PresentationFormat::Native => Ok(native::export_presentation(presentation)?),
        PresentationFormat::Pptx => Ok(kernova_pptx::export(presentation)?),
    }
}

/// Opens a presentation, choosing the format by extension, or by content
/// when the extension is not one Kernova knows.
pub fn open(path: &Path) -> Result<(PresentationFormat, ImportedPresentation), FormatError> {
    open_bytes(path, &fs::read(path)?)
}

/// As `open`, also retaining the fingerprint of the imported file.
pub fn open_for_editing(
    path: &Path,
) -> Result<(PresentationFormat, ImportedPresentation, FileStamp), FormatError> {
    let (stamp, bytes) = FileStamp::read(path)?;
    let (format, imported) = open_bytes(path, &bytes)?;
    Ok((format, imported, stamp))
}

fn open_bytes(
    path: &Path,
    bytes: &[u8],
) -> Result<(PresentationFormat, ImportedPresentation), FormatError> {
    let (format, guessed) = match PresentationFormat::from_path(path) {
        Some(format) => (format, false),
        None => match PresentationFormat::sniff(bytes) {
            Some(format) => (format, true),
            None => return Err(FormatError::NotAPresentation(path.to_owned())),
        },
    };
    // An empty .knp, as made by hand or by a file manager's 新建, is a
    // blank presentation, saved back over it.
    if bytes.is_empty() && format == PresentationFormat::Native && !guessed {
        return Ok((
            format,
            ImportedPresentation {
                presentation: blank(),
                warnings: Vec::new(),
                kept: Vec::new(),
            },
        ));
    }
    let mut imported = import(format, bytes)?;
    if guessed {
        imported.warnings.insert(
            0,
            format!(
                "Kernova 不认识这个文件的扩展名，已按内容作为“{0}”格式打开；保存时会写成“{0}”格式。",
                format.name()
            ),
        );
    }
    Ok((format, imported))
}

/// Saves a presentation in the given format, the way [`crate::save`]
/// saves a document.
///
/// A PowerPoint file says of itself what kind it is, and PowerPoint opens
/// it only if its name says the same, so the kind is that of the name.
pub fn save(
    path: &Path,
    format: PresentationFormat,
    presentation: &Presentation,
) -> Result<Saved, FormatError> {
    save_checked(path, format, presentation, None)
}

pub fn save_checked(
    path: &Path,
    format: PresentationFormat,
    presentation: &Presentation,
    expected: Option<&FileStamp>,
) -> Result<Saved, FormatError> {
    let mut saved = Saved::default();
    crate::save_as(path, false, expected, || {
        if format != PresentationFormat::Pptx {
            return export(format, presentation);
        }
        let file = kernova_pptx::export_as(presentation, kind_of(path))?;
        saved.signature_removed = file.signature_removed;
        saved.look_lost = file.look_lost;
        Ok(file.bytes)
    })?;
    Ok(saved)
}

/// Whether saving under this name leaves out macros of the PowerPoint file
/// the presentation came from: only `.pptm` and `.ppsm` may hold them.
pub fn loses_macros(path: &Path, format: PresentationFormat, presentation: &Presentation) -> bool {
    format == PresentationFormat::Pptx
        && !kind_of(path).has_macros()
        && kernova_pptx::has_macros(presentation)
}

/// Saves a presentation as a `.knp` file to read back after a crash; see
/// [`native::export_presentation_copy`].
pub fn save_copy(path: &Path, presentation: &Presentation) -> Result<(), FormatError> {
    save_with(path, || Ok(native::export_presentation_copy(presentation)?))
}

/// The kind of PowerPoint file a name says a file is.
fn kind_of(path: &Path) -> FileKind {
    let extension = path.extension().and_then(|extension| extension.to_str());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("pptm") => FileKind::MacroPresentation,
        Some("ppsx") => FileKind::Show,
        Some("ppsm") => FileKind::MacroShow,
        _ => FileKind::Presentation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_slides::{Layout, Origin};

    fn sample() -> Presentation {
        let mut presentation = Presentation::new();
        presentation
            .edit(Origin::User, |tx| {
                let slide = tx.add_slide(0, Layout::Title)?;
                tx.set_notes(slide, "讲稿")?;
                let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
                png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 3, 8, 6, 0, 0, 0]);
                tx.insert_picture(slide, png, None)?;
                Ok(())
            })
            .unwrap();
        presentation
    }

    #[test]
    fn both_formats_save_and_open() {
        let dir = std::env::temp_dir().join(format!("kernova-format-deck-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let presentation = sample();
        for format in PresentationFormat::ALL {
            let path = dir.join(format!("演示.{}", format.extension()));
            save(&path, format, &presentation).unwrap();
            let (opened_as, imported) = open(&path).unwrap();
            assert_eq!(opened_as, format);
            assert_eq!(imported.presentation.slides().len(), 1);
            assert_eq!(imported.presentation.slides()[0].notes, "讲稿");
            assert_eq!(imported.presentation.images().len(), 1, "{format}");
            if format == PresentationFormat::Native {
                assert!(imported.warnings.is_empty());
                assert_eq!(imported.presentation, presentation.without_unused());
                let (_, image) = imported.presentation.images().iter().next().unwrap();
                assert_eq!(image.bytes.len(), 29);
            }
            assert_eq!(
                PresentationFormat::sniff(&fs::read(&path).unwrap()),
                Some(format)
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
