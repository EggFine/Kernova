//! `kernova mcp --headless` and `kernova export-pdf`, the commands agents
//! run with no window, keep nothing of the window's: no list of recent
//! documents, no window position, no recovery copies.

use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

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

/// Runs `kernova mcp --headless` over messages, one to a line.
fn session(app_data: &PathBuf, messages: &[String]) -> Output {
    let mut child = kernova(app_data)
        .args(["mcp", "--headless"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start kernova mcp --headless");
    {
        let mut stdin = child.stdin.take().expect("its input");
        for message in messages {
            writeln!(stdin, "{message}").expect("send");
        }
    }
    child.wait_with_output().expect("it ends")
}

/// Workbooks and presentations too are made, saved and written as PDF with
/// no window.
#[test]
fn every_kind_of_file_is_worked_on_without_a_window() {
    let data = app_data("kinds");
    let in_folder = |name: &str| data.join(name).display().to_string();
    let calls = [
        (
            "set_cells",
            json!({ "cell": "A1", "rows": [["数量", 3], ["单价", 4], ["合计", "=B1*B2"]] }),
        ),
        ("save_workbook", json!({ "path": in_folder("预算.xlsx") })),
        ("export_pdf", json!({ "path": in_folder("预算.pdf") })),
        (
            "add_slides",
            json!({ "slides": [{ "title": "预算", "paragraphs": ["合计 12"] }] }),
        ),
        (
            "save_presentation",
            json!({ "path": in_folder("预算.pptx") }),
        ),
        ("export_pdf", json!({ "path": in_folder("演示.pdf") })),
        ("open_workbook", json!({ "path": in_folder("预算.xlsx") })),
        ("read_cells", json!({ "range": "A1:B3" })),
    ];
    let messages: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(id, (name, arguments))| {
            let params = json!({ "name": name, "arguments": arguments });
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })
                .to_string()
        })
        .collect();
    let output = session(&data, &messages);
    let answers: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("an answer"))
        .collect();
    assert_eq!(answers.len(), calls.len());
    let text = |index: usize| {
        let result = &answers[index]["result"];
        assert_eq!(result["isError"], false, "{}: {result}", calls[index].0);
        let text = result["content"][0]["text"].as_str().expect("text");
        serde_json::from_str::<Value>(text).expect("JSON")
    };
    let [book, deck] = [2, 5].map(text);
    assert_eq!(
        (&book["of"], &book["pages"]),
        (&json!("workbook"), &json!(1))
    );
    // The blank title slide and the new one.
    assert_eq!(
        (&deck["of"], &deck["pages"]),
        (&json!("presentation"), &json!(2))
    );
    assert!(text(7).to_string().contains("=B1*B2"));
    let _ = std::fs::remove_dir_all(data);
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
    let output = session(&data, &messages);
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

#[test]
fn doc97_convert_writes_binary_word_and_can_convert_back() {
    use kernova_format::{Format, open};
    let data = app_data("doc97");
    let md = data.join("记录.md");
    let doc = data.join("旧版.DOC");
    let docx = data.join("新版.docx");
    std::fs::write(&md, "# 记录\n\n第一行 **核对** 明细\n").unwrap();
    for (from, to) in [(&md, &doc), (&doc, &docx)] {
        let result = kernova(&data)
            .arg("convert")
            .arg(from)
            .arg(to)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(
        Format::sniff(&std::fs::read(&doc).unwrap()),
        Some(Format::Doc)
    );
    for path in [&doc, &docx] {
        let document = open(path).unwrap().1.document;
        assert!(document.plain_text().contains("第一行 核对 明细"));
        assert!(document.paragraphs().any(|(_, p)| {
            p.runs
                .iter()
                .any(|r| r.text == "核对" && r.props.bold == Some(true))
        }));
    }
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn pdf_export_refuses_an_input_path_or_alias_before_opening_the_renderer() {
    let dir = app_data("pdf-aliases");
    for ext in ["docx", "xlsx", "pptx", "knp", "csv", "md", "yaml", "pdf"] {
        let input = dir.join(format!("example.{ext}"));
        let alias = dir.join(format!("{ext}-alias.pdf"));
        std::fs::write(&input, b"original").unwrap();
        std::fs::hard_link(&input, &alias).unwrap();
        for output in [&input, &alias] {
            let result = kernova(&dir)
                .arg("export-pdf")
                .arg(&input)
                .arg(output)
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2));
            assert_eq!(std::fs::read(&input).unwrap(), b"original");
            assert_eq!(std::fs::read(output).unwrap(), b"original");
        }
        #[cfg(unix)]
        {
            let link = dir.join(format!("{ext}-symlink.pdf"));
            std::os::unix::fs::symlink(&input, &link).unwrap();
            let result = kernova(&dir)
                .arg("export-pdf")
                .arg(&input)
                .arg(&link)
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2));
            assert!(link.is_symlink());
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
