//! Reading and writing spreadsheets: Kernova's own `.kns`, Excel's XLSX and
//! CSV.

use crate::{FileStamp, FormatError, ImportedWorkbook, PackageKind, Saved, native, save_with};
use kernova_ooxml::OfficeKind;
use kernova_sheet::Workbook;
use kernova_sheet::csv::{export_csv, import_csv};
use std::fmt;
use std::fs;
use std::path::Path;

/// A spreadsheet file format Kernova reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkbookFormat {
    /// Kernova's own format, `.kns`; keeps everything.
    Native,
    /// Excel's Office Open XML format. `.xlsm` files are read without
    /// their macros.
    Xlsx,
    /// Comma-separated values: one sheet's displayed values.
    Csv,
}

impl WorkbookFormat {
    pub const ALL: [WorkbookFormat; 3] = [
        WorkbookFormat::Native,
        WorkbookFormat::Xlsx,
        WorkbookFormat::Csv,
    ];

    /// The extension new files get, without a dot.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// Every extension recognized as this format, without dots.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            WorkbookFormat::Native => &["kns"],
            WorkbookFormat::Xlsx => &["xlsx", "xlsm"],
            WorkbookFormat::Csv => &["csv"],
        }
    }

    /// The format with this extension, ignoring case and a leading dot.
    pub fn from_extension(extension: &str) -> Option<WorkbookFormat> {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        WorkbookFormat::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }

    /// The format of a file, judged by its extension.
    pub fn from_path(path: &Path) -> Option<WorkbookFormat> {
        WorkbookFormat::from_extension(path.extension()?.to_str()?)
    }

    /// The format of a file, judged by its content: a Kernova spreadsheet
    /// package or an Excel package. CSV is known only by its extension.
    pub fn sniff(bytes: &[u8]) -> Option<WorkbookFormat> {
        if native::sniff(bytes) == Some(PackageKind::Spreadsheet) {
            Some(WorkbookFormat::Native)
        } else if kernova_ooxml::office_kind(bytes) == Some(OfficeKind::Excel) {
            Some(WorkbookFormat::Xlsx)
        } else {
            None
        }
    }

    /// The name shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            WorkbookFormat::Native => PackageKind::Spreadsheet.name(),
            WorkbookFormat::Xlsx => "Excel 工作簿",
            WorkbookFormat::Csv => "CSV",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            WorkbookFormat::Native => PackageKind::Spreadsheet.mime_type(),
            WorkbookFormat::Xlsx => {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            }
            WorkbookFormat::Csv => "text/csv",
        }
    }

    /// Whether saving in this format keeps everything in the workbook.
    pub fn is_lossless(self) -> bool {
        self == WorkbookFormat::Native
    }
}

impl fmt::Display for WorkbookFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Reads a workbook from bytes in the given format. `name` names the sheet
/// of a CSV file, which has none of its own; the file's name without its
/// extension is the usual choice.
pub fn import(
    format: WorkbookFormat,
    bytes: &[u8],
    name: &str,
) -> Result<ImportedWorkbook, FormatError> {
    match format {
        WorkbookFormat::Native => {
            let (workbook, warnings) = native::import_workbook(bytes)?;
            Ok(ImportedWorkbook {
                workbook,
                warnings,
                kept: Vec::new(),
            })
        }
        WorkbookFormat::Xlsx => Ok(kernova_xlsx::import(bytes)?),
        WorkbookFormat::Csv => Ok(ImportedWorkbook {
            workbook: import_csv(bytes, name)?,
            warnings: Vec::new(),
            kept: Vec::new(),
        }),
    }
}

/// Writes a workbook as bytes in the given format. A CSV file holds the
/// active sheet only.
pub fn export(format: WorkbookFormat, workbook: &Workbook) -> Result<Vec<u8>, FormatError> {
    match format {
        WorkbookFormat::Native => Ok(native::export_workbook(workbook)?),
        WorkbookFormat::Xlsx => Ok(kernova_xlsx::export(workbook)?),
        WorkbookFormat::Csv => Ok(export_csv(workbook, workbook.active())
            .unwrap_or_default()
            .into_bytes()),
    }
}

/// Opens a spreadsheet, choosing the format by extension, or by content
/// when the extension is not one Kernova knows. A format judged by content
/// comes with a warning, as documents' do.
pub fn open(path: &Path) -> Result<(WorkbookFormat, ImportedWorkbook), FormatError> {
    open_bytes(path, &fs::read(path)?)
}

/// As `open`, also retaining the fingerprint of the imported file.
pub fn open_for_editing(
    path: &Path,
) -> Result<(WorkbookFormat, ImportedWorkbook, FileStamp), FormatError> {
    let (stamp, bytes) = FileStamp::read(path)?;
    let (format, imported) = open_bytes(path, &bytes)?;
    Ok((format, imported, stamp))
}

fn open_bytes(
    path: &Path,
    bytes: &[u8],
) -> Result<(WorkbookFormat, ImportedWorkbook), FormatError> {
    let (format, guessed) = match WorkbookFormat::from_path(path) {
        Some(format) => (format, false),
        None => match WorkbookFormat::sniff(bytes) {
            Some(format) => (format, true),
            None => return Err(FormatError::NotAWorkbook(path.to_owned())),
        },
    };
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    // An empty .kns is a blank workbook, saved back over it.
    if bytes.is_empty() && format == WorkbookFormat::Native && !guessed {
        return Ok((
            format,
            ImportedWorkbook {
                workbook: kernova_sheet::Workbook::new(),
                warnings: Vec::new(),
                kept: Vec::new(),
            },
        ));
    }
    let mut imported = import(format, bytes, &name)?;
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

/// Saves a workbook in the given format, the way [`crate::save`] saves a
/// document: written beside the target and moved over it.
///
/// A file named `.xlsm` is written as a macro-enabled workbook, which is
/// the only kind Excel opens under that name.
pub fn save(
    path: &Path,
    format: WorkbookFormat,
    workbook: &Workbook,
) -> Result<Saved, FormatError> {
    save_checked(path, format, workbook, None)
}

pub fn save_checked(
    path: &Path,
    format: WorkbookFormat,
    workbook: &Workbook,
    expected: Option<&FileStamp>,
) -> Result<Saved, FormatError> {
    let mut saved = Saved::default();
    crate::save_as(path, false, expected, || {
        if format != WorkbookFormat::Xlsx {
            return export(format, workbook);
        }
        let kind = if is_macro_enabled(path) {
            kernova_xlsx::FileKind::MacroWorkbook
        } else {
            kernova_xlsx::FileKind::Workbook
        };
        let file = kernova_xlsx::export_as(workbook, kind)?;
        saved.signature_removed = file.signature_removed;
        Ok(file.bytes)
    })?;
    Ok(saved)
}

/// Whether saving under this name leaves out macros of the Excel file the
/// workbook came from: only a file named `.xlsm` may hold them.
pub fn loses_macros(path: &Path, format: WorkbookFormat, workbook: &Workbook) -> bool {
    format == WorkbookFormat::Xlsx && !is_macro_enabled(path) && kernova_xlsx::has_macros(workbook)
}

/// One entry per affected sheet and feature. The save warning and
/// compatibility inspector use the same list, even for otherwise blank sheets.
pub fn csv_losses(workbook: &Workbook) -> impl Iterator<Item = (&str, &'static str)> {
    workbook.sheets().iter().flat_map(|sheet| {
        let props = sheet.props();
        let mut formulas = false;
        let mut styles = false;
        for (_, cell) in sheet.cells() {
            formulas |= cell.formula_text().is_some();
            styles |= !cell.style.is_default();
            if formulas && styles {
                break;
            }
        }
        [
            (sheet.id() != workbook.active(), "CSV 不包含其他工作表。"),
            (
                !props.notes.is_empty() || !props.comments.is_empty(),
                "CSV 不包含批注和备注。",
            ),
            (formulas, "CSV 只写入公式结果。"),
            (styles, "CSV 不包含单元格格式。"),
            (
                !props.highlights.is_empty() || !props.visuals.is_empty(),
                "CSV 不包含条件格式。",
            ),
            (!props.merges.is_empty(), "CSV 不保留合并单元格。"),
            (!sheet.objects().is_empty(), "CSV 不包含图表或插图。"),
            (
                !props.tables.is_empty() || props.pivot.is_some() || props.filter.is_some(),
                "CSV 不保留表格结构、数据透视表和筛选规则。",
            ),
            (
                !props.columns.is_empty() || !props.rows.is_empty() || props.frozen.is_some(),
                "CSV 不保留行高、列宽和冻结窗格。",
            ),
        ]
        .into_iter()
        .filter_map(move |(lost, message)| lost.then_some((sheet.name(), message)))
    })
}

pub fn loses_in_csv(workbook: &Workbook) -> bool {
    csv_losses(workbook).next().is_some()
}

/// Saves a workbook as a `.kns` file to read back after a crash; see
/// [`native::export_workbook_copy`].
pub fn save_copy(path: &Path, workbook: &Workbook) -> Result<(), FormatError> {
    save_with(path, || Ok(native::export_workbook_copy(workbook)?))
}

/// Whether the file's name says it is a macro-enabled Excel workbook.
fn is_macro_enabled(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsm"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_sheet::{CellRef, Origin, Value};

    fn sample() -> Workbook {
        let mut workbook = Workbook::new();
        let sheet = workbook.sheets()[0].id();
        workbook
            .edit(Origin::User, |tx| {
                tx.set_input(sheet, CellRef::new(0, 0), "数量")?;
                tx.set_input(sheet, CellRef::new(1, 0), "3")?;
                tx.set_input(sheet, CellRef::new(2, 0), "4")?;
                tx.set_input(sheet, CellRef::new(3, 0), "=SUM(A2:A3)")
            })
            .unwrap();
        workbook
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kernova-format-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extensions_and_sniffing() {
        assert_eq!(
            WorkbookFormat::from_extension("KNS"),
            Some(WorkbookFormat::Native)
        );
        assert_eq!(
            WorkbookFormat::from_extension("xlsm"),
            Some(WorkbookFormat::Xlsx)
        );
        assert_eq!(
            WorkbookFormat::from_extension(".csv"),
            Some(WorkbookFormat::Csv)
        );
        assert_eq!(WorkbookFormat::from_extension("knd"), None);
        let workbook = sample();
        let native = export(WorkbookFormat::Native, &workbook).unwrap();
        let xlsx = export(WorkbookFormat::Xlsx, &workbook).unwrap();
        assert_eq!(WorkbookFormat::sniff(&native), Some(WorkbookFormat::Native));
        assert_eq!(WorkbookFormat::sniff(&xlsx), Some(WorkbookFormat::Xlsx));
        assert_eq!(crate::Format::sniff(&native), None);
        assert_eq!(crate::Format::sniff(&xlsx), None);
    }

    #[test]
    fn csv_warns_for_each_feature_even_in_isolation() {
        use kernova_sheet::{
            Anchor, CellRange, CellStyle, EditError, Object, ObjectKind, SheetId, Tx,
            analysis::{Comparison, Highlight},
        };

        fn check(label: &str, edit: impl FnOnce(&mut Tx<'_>, SheetId) -> Result<(), EditError>) {
            let mut book = Workbook::new();
            let sheet = book.active();
            book.edit(Origin::User, |tx| edit(tx, sheet)).unwrap();
            let warnings: Vec<_> = csv_losses(&book).map(|(_, message)| message).collect();
            assert_eq!(warnings.len(), 1, "{label}: {warnings:?}");
            assert!(warnings[0].contains(label), "{label}: {warnings:?}");
            assert!(loses_in_csv(&book));
        }

        let at = CellRef::new(0, 0);
        let range = CellRange::new(at, CellRef::new(1, 1));
        let mut plain = Workbook::new();
        let id = plain.active();
        plain
            .edit(Origin::User, |tx| tx.set_input(id, at, "text"))
            .unwrap();
        assert!(!loses_in_csv(&plain));
        check("其他工作表", |tx, _| {
            tx.add_sheet(None, None).map(|_| ())
        });
        check("公式结果", |tx, id| tx.set_input(id, at, "=2+3"));
        check("单元格格式", |tx, id| {
            tx.set_style(
                id,
                range,
                CellStyle {
                    number_format: Some("0.00".into()),
                    ..Default::default()
                },
            )
        });
        check("合并单元格", |tx, id| tx.merge(id, range));
        check("列宽", |tx, id| tx.set_column_width(id, 0, Some(18.0)));
        check("冻结窗格", |tx, id| tx.freeze(id, Some(range.end)));
        check("筛选规则", |tx, id| tx.set_auto_filter(id, Some(range)));
        check("条件格式", |tx, id| {
            tx.highlights(
                id,
                vec![Highlight {
                    range,
                    comparison: Comparison::AtLeast,
                    threshold: 1.0,
                    rgb: 0xabcdef,
                }],
            )
        });
        check("插图", |tx, id| {
            let anchor = Anchor::Page {
                x: 0,
                y: 0,
                width: 120000,
                height: 120000,
            };
            let object = Object::new("test", anchor, ObjectKind::Shape(Box::default()));
            tx.add_object(id, object).map(|_| ())
        });
    }

    #[test]
    fn every_format_saves_and_opens() {
        let dir = temp_dir("workbook");
        let workbook = sample();
        for format in WorkbookFormat::ALL {
            let path = dir.join(format!("表格.{}", format.extension()));
            save(&path, format, &workbook).unwrap();
            let (opened_as, imported) = open(&path).unwrap();
            assert_eq!(opened_as, format);
            let sheet = &imported.workbook.sheets()[0];
            let total = imported.workbook.value(sheet.id(), CellRef::new(3, 0));
            assert_eq!(total, Value::Number(7.0), "{format}");
            if format == WorkbookFormat::Native {
                assert_eq!(imported.workbook, workbook);
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Excel refuses a file whose name and content type disagree.
    #[test]
    fn the_content_type_follows_the_extension() {
        use std::io::Read;
        let dir = temp_dir("xlsm");
        for (name, marker) in [
            ("表格.xlsx", "spreadsheetml.sheet.main+xml"),
            ("表格.xlsm", "ms-excel.sheet.macroEnabled.main+xml"),
            ("表格.XLSM", "ms-excel.sheet.macroEnabled.main+xml"),
        ] {
            let path = dir.join(name);
            save(&path, WorkbookFormat::Xlsx, &sample()).unwrap();
            let mut archive = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
            let mut types = String::new();
            archive
                .by_name("[Content_Types].xml")
                .unwrap()
                .read_to_string(&mut types)
                .unwrap();
            assert_eq!(types.matches(".main+xml").count(), 1, "{name}");
            assert!(types.contains(marker), "{name}: {types}");
            let (format, imported) = open(&path).unwrap();
            assert_eq!(format, WorkbookFormat::Xlsx);
            assert_eq!(imported.workbook.sheets().len(), 1);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_document_is_not_a_workbook() {
        let dir = temp_dir("not-a-workbook");
        let path = dir.join("文档.knd");
        crate::save(
            &path,
            crate::Format::Native,
            &kernova_document::Document::new(),
        )
        .unwrap();
        let renamed = dir.join("文档.bin");
        fs::rename(&path, &renamed).unwrap();
        assert!(matches!(open(&renamed), Err(FormatError::NotAWorkbook(_))));
        // Named as a workbook, it is refused as the wrong kind of package.
        let misnamed = dir.join("文档.kns");
        fs::rename(&renamed, &misnamed).unwrap();
        let error = open(&misnamed).unwrap_err();
        assert!(error.to_string().contains("不是 Kernova 表格"), "{error}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
