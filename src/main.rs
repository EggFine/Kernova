// A window program on Windows, so opening Kernova shows no console. Whoever
// starts it with pipes, such as `cargo run` or an agent starting
// `kernova mcp`, still gets its output, since they hand it their handles.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod assets;
mod workspace;

use gpui_kit::*;
use std::path::PathBuf;
use workspace::Workspace;

fn main() {
    let argument = std::env::args_os().nth(1);
    // `kernova mcp` is the MCP server agents start; it relays their tool
    // calls to the open window and shows none of its own.
    if argument.as_deref() == Some(std::ffi::OsStr::new("mcp")) {
        // `--headless` works on files without ever looking for a window.
        let headless = std::env::args_os().skip(2).any(|arg| arg == "--headless");
        std::process::exit(kernova_mcp::serve_stdio(headless));
    }
    // A file passed on the command line, as when opened from Explorer.
    let path = argument.map(PathBuf::from);

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            kernova_editor::init(cx);
            workspace::bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(820.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Kernova".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(480.), px(320.))),
                app_id: Some("kernova".into()),
                ..Default::default()
            };

            let opening = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            });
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
