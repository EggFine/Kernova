// A window program on Windows, so opening Kernova shows no console. Whoever
// starts it with pipes, such as `cargo run` or an agent starting
// `kernova mcp`, still gets its output, since they hand it their handles.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod agents;
mod assets;
mod assistant;
mod author;
mod charts;
mod colours;
mod desk;
mod entry;
mod extensions;
mod file_window;
mod frame_edit;
mod looks;
mod output;
mod preflight;
mod preview;
mod recovery;
mod settings;
mod shortcuts;
mod side_pane;
mod slides;
mod start;
mod state;
mod templates;
mod versions;
mod workbook;
mod workspace;

use gpui_kit::*;
use kernova_editor::layout::{Look, Markup};
use kernova_editor::pdf::{PdfOptions, PrintedComments};
use std::path::PathBuf;

fn main() {
    let argument = std::env::args_os().nth(1);
    // `kernova mcp` is the MCP server agents start; it relays their tool
    // calls to the open window and shows none of its own.
    if argument.as_deref() == Some(std::ffi::OsStr::new("mcp")) {
        // `--headless` works on files without ever looking for a window.
        let headless = std::env::args_os().skip(2).any(|arg| arg == "--headless");
        std::process::exit(kernova_mcp::serve_stdio(headless));
    }
    // `kernova export-pdf <document> <pdf>` writes a document as PDF, laid
    // out as the window would, without opening one.
    if argument.as_deref() == Some(std::ffi::OsStr::new("export-pdf")) {
        let paths: Vec<PathBuf> = std::env::args_os().skip(2).map(PathBuf::from).collect();
        export_pdf(paths);
    }
    // `kernova convert <in> <out>` saves a file in another format of the
    // same kind, without opening a window.
    if argument.as_deref() == Some(std::ffi::OsStr::new("convert")) {
        let paths: Vec<PathBuf> = std::env::args_os().skip(2).map(PathBuf::from).collect();
        convert(paths);
    }
    // A file passed on the command line, as when opened from Explorer.
    let path = argument.map(PathBuf::from);

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // The documents used lately, where the window was and the look.
            cx.set_global(state::StateStore::for_user());
            // neo-ui's look and text: Chinese, and the look chosen in 设置,
            // light or dark as the system is until one is picked.
            neo_i18n::set_locale("zh-CN");
            neo_look::choose(settings::starting_look(cx), cx);
            kernova_editor::init(cx);
            workspace::bind_keys(cx);
            workbook::bind_keys(cx);
            slides::bind_keys(cx);
            start::bind_keys(cx);
            settings::init(cx);
            output::cleanup_prints(cx);
            assistant::init(assistant::Keys::of_system(), cx);
            agents::init(cx);
            // Once a day, unless turned off in 设置 → 关于.
            settings::check_daily(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            // A workbook opens in a workbook window, a presentation in a
            // presentation window, anything else in a document window.
            if path
                .as_ref()
                .is_some_and(|path| slides::open_in_own_window(path, cx))
            {
                return;
            }
            // Without a file, the start page; but a window at once when a
            // file was left unsaved last time, of the newest one's kind,
            // which offers them all back.
            let Some(path) = path else {
                let newest = recovery::RecoveryDir::for_user()
                    .and_then(|dir| dir.orphans().first().map(|orphan| orphan.info().kind));
                match newest {
                    Some(
                        recovery::CopyKind::Document
                        | recovery::CopyKind::Markdown
                        | recovery::CopyKind::Text,
                    ) => workspace::open_window(cx).detach_and_log_err(cx),
                    Some(recovery::CopyKind::Workbook) => {
                        workbook::open_window(cx).detach_and_log_err(cx)
                    }
                    Some(recovery::CopyKind::Presentation) => {
                        slides::open_window(cx).detach_and_log_err(cx)
                    }
                    None => start::open_start_window(cx).detach_and_log_err(cx),
                }
                return;
            };
            let opening = workspace::open_window(cx);
            cx.spawn(async move |cx| {
                let (window, workspace) = opening.await?;
                window.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| workspace.open_path(path, window, cx));
                })?;
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        });
}

/// What `kernova export-pdf` writes as PDF.
enum Printable {
    Document(Box<kernova_document::Document>),
    Presentation(kernova_slides::Presentation),
    Workbook(kernova_sheet::Workbook),
}

/// Reads a document, a workbook or a presentation in any format Kernova
/// opens, telling them apart by the file's extension or content. Import
/// warnings go to stderr.
fn open_printable(path: &std::path::Path) -> Result<Printable, String> {
    use kernova_format::FileKind;
    let bytes = std::fs::read(path)
        .map_err(|error| kernova_format::FormatError::from(error).to_string())?;
    let warn = |warnings: &[String]| {
        for warning in warnings {
            eprintln!("{warning}");
        }
    };
    if FileKind::from_path(path).is_none()
        && kernova_text::raw_candidate(path)
        && !bytes.starts_with(b"%PDF-")
    {
        let source = kernova_text::Original::read(&bytes, None);
        if let Some(warning) = source.warning {
            return Err(warning);
        }
        return Ok(Printable::Document(Box::new(output::literal_document(
            &source.text,
        ))));
    }
    match FileKind::detect(path, &bytes) {
        Some(FileKind::Workbook) => {
            let (_, imported) =
                kernova_format::workbook::open(path).map_err(|error| error.to_string())?;
            if !imported.kept.is_empty() {
                eprintln!("PDF 里还没有：{}。", imported.kept.join("、"));
            }
            warn(&imported.warnings);
            Ok(Printable::Workbook(imported.workbook))
        }
        Some(FileKind::Presentation) => {
            let (_, imported) =
                kernova_format::presentation::open(path).map_err(|error| error.to_string())?;
            if !imported.kept.is_empty() {
                eprintln!("PDF 里还没有：{}。", imported.kept.join("、"));
            }
            warn(&imported.warnings);
            Ok(Printable::Presentation(imported.presentation))
        }
        _ => {
            let (_, imported) = kernova_format::open(path).map_err(|error| error.to_string())?;
            warn(&imported.warnings);
            Ok(Printable::Document(Box::new(imported.document)))
        }
    }
}

/// `kernova convert <in> <out>`: saves a file in another format of the same
/// kind, chosen by the output's extension: a document as `.knd`, `.doc`, `.docx` or
/// `.md` (also from a PDF's text), a workbook as `.kns`, `.xlsx` or
/// `.csv`, a presentation as `.knp` or `.pptx`. Exits 0 once written, 1
/// after saying on stderr what went wrong, 2 for wrong arguments.
fn convert(paths: Vec<PathBuf>) -> ! {
    use kernova_format::{FileKind, Format, PresentationFormat, WorkbookFormat};
    let [input, output] = paths.as_slice() else {
        eprintln!("用法：kernova convert <输入文件> <输出文件>");
        std::process::exit(2);
    };
    let fail = |message: String| -> ! {
        eprintln!("{message}");
        std::process::exit(1)
    };
    let warn = |warnings: &[String]| {
        for warning in warnings {
            eprintln!("{warning}");
        }
    };
    let bytes = std::fs::read(input).unwrap_or_else(|error| {
        fail(format!(
            "无法打开 {}：{}",
            input.display(),
            kernova_format::FormatError::from(error)
        ))
    });
    let is_pdf = input
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        || bytes.starts_with(b"%PDF-");
    let result = match FileKind::detect(input, &bytes) {
        Some(FileKind::Workbook) => {
            let Some(format) = WorkbookFormat::from_path(output) else {
                fail(format!(
                    "表格可以存为 .kns、.xlsx 或 .csv，不能存为 {}。",
                    output.display()
                ))
            };
            kernova_format::workbook::open(input).and_then(|(_, imported)| {
                let workbook = &imported.workbook;
                // An Excel file and a Kernova one take everything along.
                if format == WorkbookFormat::Csv {
                    warn(&imported.warnings);
                } else if kernova_format::workbook::loses_macros(output, format, workbook) {
                    eprintln!("宏没有写进去：只有 .xlsm 文件能带宏。");
                }
                let saved = kernova_format::workbook::save(output, format, workbook)?;
                tell(&saved, "kns");
                Ok(())
            })
        }
        Some(FileKind::Presentation) => {
            let Some(format) = PresentationFormat::from_path(output) else {
                fail(format!(
                    "演示文稿可以存为 .knp 或 .pptx，不能存为 {}。",
                    output.display()
                ))
            };
            kernova_format::presentation::open(input).and_then(|(_, imported)| {
                let presentation = &imported.presentation;
                // Both kinds of file take everything along.
                if kernova_format::presentation::loses_macros(output, format, presentation) {
                    eprintln!("宏没有写进去：只有 .pptm 和 .ppsm 文件能带宏。");
                }
                let saved = kernova_format::presentation::save(output, format, presentation)?;
                tell(&saved, "knp");
                Ok(())
            })
        }
        _ => {
            let Some(format) = Format::from_path(output) else {
                fail(format!(
                    "文档可以存为 .knd、.doc、.docx 或 .md，不能存为 {}；PDF 请用 export-pdf。",
                    output.display()
                ))
            };
            let imported = if is_pdf {
                kernova_format::import_pdf(&bytes)
            } else {
                kernova_format::open(input).map(|(_, imported)| imported)
            };
            imported.and_then(|imported| {
                if format == Format::Markdown && !imported.kept.is_empty() {
                    eprintln!("Markdown 里没有写进去：{}。", imported.kept.join("、"));
                }
                if matches!(format, Format::Doc | Format::Markdown)
                    || Format::from_path(input) != Some(Format::Docx)
                {
                    warn(&imported.warnings);
                }
                if kernova_format::loses_macros(output, format, &imported.document) {
                    eprintln!("宏没有写进去：只有 .docm 和 .dotm 文件能带宏。");
                }
                let saved = kernova_format::save(output, format, &imported.document)?;
                tell(&saved, "knd");
                Ok(())
            })
        }
    };
    match result {
        Ok(()) => std::process::exit(0),
        Err(error) => fail(error.to_string()),
    }
}

/// Says on stderr what there is to tell about a file that was saved.
/// `native` is the extension of the file that would keep everything.
fn tell(saved: &kernova_format::Saved, native: &str) {
    if saved.signature_removed {
        eprintln!("去掉了原文件的数字签名：内容改过，签名不再有效。");
    }
    if let Some(message) = saved.look_message(native) {
        eprintln!("{message}");
    }
}

/// `kernova export-pdf <file> <pdf>`: exits 0 once the PDF is written, or 1
/// after saying on stderr what went wrong. The file may be a document, a
/// presentation (one slide to a page) or a workbook (printed as Excel
/// prints it), in any format Kernova opens. `--comments` puts a document's
/// comments beside its pages, `--changes` marks its tracked changes, which
/// show as if they were accepted without it.
fn export_pdf(mut paths: Vec<PathBuf>) -> ! {
    let mut takes = |flag: &str| {
        let count = paths.len();
        paths.retain(|path| path.as_os_str() != flag);
        paths.len() < count
    };
    let (with_comments, with_changes) = (takes("--comments"), takes("--changes"));
    let [input, output] = paths.as_slice() else {
        eprintln!(
            "用法：kernova export-pdf [--comments] [--changes] <文档、演示文稿或工作簿> <输出的 PDF>"
        );
        std::process::exit(2);
    };
    if let Err(reason) = output::validate_pdf(input, output) {
        eprintln!("{reason}");
        std::process::exit(2);
    }
    let printable = match open_printable(input) {
        Ok(printable) => printable,
        Err(error) => {
            eprintln!("无法打开 {}：{error}", input.display());
            std::process::exit(1);
        }
    };
    let output = output.clone();
    gpui_kit::application().run(move |cx| {
        let text_system = WindowTextSystem::new(cx.text_system().clone());
        let fonts = kernova_editor::fonts::FontBook::new(text_system.all_font_names());
        let written = match &printable {
            Printable::Document(doc) => {
                let comments = with_comments.then_some(PrintedComments {
                    say_when: author::written_on_paper,
                });
                let look = with_changes.then(|| Look::of(doc, Markup::All));
                let options = PdfOptions {
                    comments,
                    look,
                    say_change: Some(workspace::describe_change),
                };
                kernova_editor::pdf::export_pdf(doc, options, &fonts, &text_system)
            }
            Printable::Presentation(presentation) => {
                kernova_editor::slides_pdf::export_presentation_pdf(
                    presentation,
                    &fonts,
                    &text_system,
                )
            }
            Printable::Workbook(workbook) => {
                kernova_editor::sheet_pdf::export_workbook_pdf(workbook, &fonts, &text_system)
            }
        };
        let code = match written {
            Ok(pdf) => match kernova_format::save_pdf(&output, pdf.bytes) {
                Ok(()) => {
                    // `kernova mcp --headless` reads the page count.
                    println!("pages: {}", pdf.pages);
                    0
                }
                Err(error) => {
                    eprintln!("无法写入 {}：{error}", output.display());
                    1
                }
            },
            Err(error) => {
                eprintln!("{error}");
                1
            }
        };
        std::process::exit(code);
    });
    std::process::exit(1)
}
