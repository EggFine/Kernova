// A window program on Windows, so opening Kernova shows no console. Whoever
// starts it with pipes, such as `cargo run` or an agent starting
// `kernova mcp`, still gets its output, since they hand it their handles.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod assets;
mod recovery;
mod state;
mod workspace;

use gpui_kit::*;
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
    // A file passed on the command line, as when opened from Explorer.
    let path = argument.map(PathBuf::from);

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // neo-ui's look and text: Chinese, light or dark as the system is.
            neo_i18n::set_locale("zh-CN");
            neo_look::choose(
                neo_look::Look::default().with_mode(workspace::system_mode(cx.window_appearance())),
                cx,
            );
            kernova_editor::init(cx);
            workspace::bind_keys(cx);
            // The documents used lately and where the window was.
            cx.set_global(state::StateStore::for_user());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let opening = workspace::open_window(cx);
            cx.spawn(async move |cx| {
                let (window, workspace) = opening.await?;
                if let Some(path) = path {
                    window.update(cx, |_, window, cx| {
                        workspace.update(cx, |workspace, cx| workspace.open_path(path, window, cx));
                    })?;
                }
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        });
}

/// `kernova export-pdf <document> <pdf>`: exits 0 once the PDF is written,
/// or 1 after saying on stderr what went wrong.
fn export_pdf(paths: Vec<PathBuf>) -> ! {
    let [input, output] = paths.as_slice() else {
        eprintln!("用法：kernova export-pdf <文档> <输出的 PDF>");
        std::process::exit(2);
    };
    let doc = match kernova_format::open(input) {
        Ok((_, imported)) => imported.document,
        Err(error) => {
            eprintln!("无法打开 {}：{error}", input.display());
            std::process::exit(1);
        }
    };
    let output = output.clone();
    gpui_kit::application().run(move |cx| {
        let text_system = WindowTextSystem::new(cx.text_system().clone());
        let fonts = kernova_editor::fonts::FontBook::new(text_system.all_font_names());
        let code = match kernova_editor::pdf::export_pdf(&doc, &fonts, &text_system) {
            Ok(pdf) => match std::fs::write(&output, pdf.bytes) {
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
