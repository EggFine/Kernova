//! `kernova mcp --headless` and `kernova export-pdf`, the commands agents
//! run with no window, keep nothing of the window's: no list of recent
//! documents, no window position, no recovery copies.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A scratch folder that stands for the user's application data.
fn app_data(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-headless-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    dir
}

fn kernova(app_data: &PathBuf) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kernova"));
    command
        .env("LOCALAPPDATA", app_data)
        .env("XDG_STATE_HOME", app_data)
        .env("HOME", app_data);
    command
}

#[test]
fn headless_work_keeps_no_state_of_the_window() {
    let data = app_data("mcp");
    let document = data.join("草稿.md");
    let pdf = data.join("草稿.pdf");
    let path = |path: &PathBuf| path.display().to_string().replace('\\', "\\\\");
    let messages = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"new_document","arguments":{}}}"#.to_owned(),
        r##"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"insert_paragraphs","arguments":{"markdown":"# 草稿\n\n正文"}}}"##.to_owned(),
        format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"save_document","arguments":{{"path":"{}"}}}}}}"#,
            path(&document)
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"export_pdf","arguments":{{"path":"{}"}}}}}}"#,
            path(&pdf)
        ),
    ];
    let mut child = kernova(&data)
        .args(["mcp", "--headless"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start kernova mcp --headless");
    {
        let mut stdin = child.stdin.take().expect("its input");
        for message in &messages {
            writeln!(stdin, "{message}").expect("send");
        }
    }
    let output = child.wait_with_output().expect("it ends");
    let answers = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{answers}");
    assert_eq!(answers.lines().count(), 5, "{answers}");
    assert!(!answers.contains("\"isError\":true"), "{answers}");
    assert!(document.is_file(), "the document was saved");
    assert!(pdf.is_file(), "the PDF was written");
    // Nothing went into the application data: neither the backstage's
    // list, nor the window's place, nor recovery copies.
    let kept: Vec<_> = std::fs::read_dir(&data)
        .expect("read the folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "草稿.md" && name != "草稿.pdf")
        .collect();
    assert!(kept.is_empty(), "headless work left {kept:?}");
    let _ = std::fs::remove_dir_all(data);
}
