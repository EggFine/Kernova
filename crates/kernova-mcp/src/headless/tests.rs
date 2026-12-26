use super::*;
use kernova_document::Origin;
use std::io::{Cursor, Read as _, Write as _};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-headless-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ok(result: (Result<Value, String>, bool)) -> Value {
    result.0.unwrap_or_else(|error| panic!("refused: {error}"))
}

fn refused(result: (Result<Value, String>, bool)) -> String {
    result.0.expect_err("should have been refused")
}

#[test]
fn a_session_opens_edits_and_saves_files() {
    let dir = dir("files");
    let source = dir.join("草稿.md");
    std::fs::write(&source, "# 标题\n\n第一段。\n").unwrap();
    let mut session = HeadlessFiles::new();

    let opened = ok(session.call("open_document", &json!({ "path": source.to_str() })));
    assert_eq!(opened["format"], "md");
    let overview = ok(session.call("get_document", &json!({})));
    assert_eq!(overview["mode"], "headless");
    assert_eq!(overview["file"], "草稿.md");
    assert_eq!(overview["modified"], false);

    let (answer, changed) = session.call(
        "replace_text",
        &json!({ "find": "第一段", "replace": "**第一部分**" }),
    );
    assert!(answer.is_ok() && changed);
    // Unsaved changes keep another file from replacing them.
    assert!(refused(session.call("new_document", &json!({}))).contains("unsaved"));

    let target = dir.join("报告.docx");
    let saved = ok(session.call("save_document", &json!({ "path": target.to_str() })));
    assert_eq!(saved["format"], "docx");
    assert!(saved.get("note").is_none(), "{saved}");
    // Saving again goes to the same file, which is now the document's own.
    ok(session.call("save_document", &json!({})));
    ok(session.call("save_document", &json!({ "path": target.to_str() })));
    // Another existing file is not replaced without asking.
    assert!(
        refused(session.call("save_document", &json!({ "path": source.to_str() })))
            .contains("already exists")
    );

    let mut reader = HeadlessFiles::new();
    ok(reader.call("open_document", &json!({ "path": target.to_str() })));
    let text = ok(reader.call("read_paragraphs", &json!({})));
    assert_eq!(text["paragraphs"][1]["text"], "**第一部分**。");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn binary_word_opens_writable_and_saves_to_either_word_format() {
    let dir = dir("word97");
    let source = dir.join("报告.DOC");
    let bytes = include_bytes!("../../../kernova-format/tests/fixtures/word97.doc");
    std::fs::write(&source, bytes).unwrap();
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_document", &json!({ "path": source })));
    assert_eq!(opened["format"], "doc");
    assert!(opened["note"].as_str().unwrap().contains(".docx"));
    ok(session.call("save_document", &json!({})));
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    let binary = dir.join("copy.doc");
    ok(session.call("save_document", &json!({"path":binary})));
    assert_eq!(std::fs::read(&binary).unwrap(), bytes);
    let output = source.with_extension("docx");
    ok(session.call("save_document", &json!({ "path": output })));
    assert!(
        kernova_format::open(&output)
            .unwrap()
            .1
            .document
            .plain_text()
            .contains("会议纪要")
    );
    assert_eq!(std::fs::read(source).unwrap(), bytes);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pdf_opens_as_a_new_document_to_save_elsewhere() {
    let dir = dir("pdf");
    let pdf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kernova-pdf/tests/fixtures/libreoffice-mixed.pdf");
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_document", &json!({ "path": pdf.to_str() })));
    assert_eq!(opened["format"], "pdf");
    assert!(opened["paragraphs"].as_u64().unwrap() > 1);
    // It has no file of its own, and isn't dropped without asking.
    assert!(refused(session.call("save_document", &json!({}))).contains("no file yet"));
    assert!(refused(session.call("new_document", &json!({}))).contains("unsaved"));
    let target = dir.join("从 PDF.knd");
    ok(session.call("save_document", &json!({ "path": target.to_str() })));
    let (_, reopened) = kernova_format::open(&target).unwrap();
    assert_eq!(reopened.document, session.document.content);
    // A damaged PDF is refused and leaves the document as it was.
    let broken = dir.join("坏的.pdf");
    std::fs::write(&broken, b"%PDF-1.7 not really").unwrap();
    assert!(
        refused(session.call("open_document", &json!({ "path": broken.to_str() })))
            .contains("Could not open")
    );
    assert_eq!(reopened.document, session.document.content);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_over_a_file_that_lost_content_must_be_asked_for() {
    let dir = dir("lossy");
    let source = dir.join("有脚注.md");
    std::fs::write(&source, "正文[^1]\n\n[^1]: 脚注内容\n").unwrap();
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_document", &json!({ "path": source.to_str() })));
    assert!(!opened["warnings"].as_array().unwrap().is_empty());

    let refusal = refused(session.call("save_document", &json!({})));
    assert!(refusal.contains("would lose"), "{refusal}");
    ok(session.call("save_document", &json!({ "overwrite": true })));
    // Once written, the file holds what Kernova wrote.
    ok(session.call("save_document", &json!({})));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn edits_undo_and_new_documents_start_empty() {
    let mut session = HeadlessFiles::new();
    assert!(refused(session.call("undo", &json!({}))).contains("nothing to undo"));
    ok(session.call("insert_paragraphs", &json!({ "markdown": "一\n\n二" })));
    ok(session.call("undo", &json!({})));
    let overview = ok(session.call("get_document", &json!({})));
    assert_eq!(overview["characters"], 0);

    ok(session.call("insert_paragraphs", &json!({ "markdown": "改过" })));
    assert!(refused(session.call("save_document", &json!({}))).contains("no file yet"));
    assert!(
        refused(session.call("save_document", &json!({ "path": "报告.txt" })))
            .contains(".knd, .doc, .docx, .docm, .dotx, .dotm or .md")
    );
    ok(session.call("new_document", &json!({ "discard_changes": true })));
    let overview = ok(session.call("get_document", &json!({})));
    assert_eq!(overview["paragraphs"], 1);
    assert_eq!(overview["modified"], false);
}

#[test]
fn a_file_whose_format_was_guessed_is_not_saved_over_unasked() {
    let dir = dir("guessed");
    let source = dir.join("notes.txt");
    std::fs::write(&source, "# 标题\n").unwrap();
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_document", &json!({ "path": source.to_str() })));
    assert_eq!(opened["format"], "md");
    assert_eq!(opened["warnings"].as_array().unwrap().len(), 1);
    let refusal = refused(session.call("save_document", &json!({})));
    assert!(refusal.contains("would lose"), "{refusal}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn file_tools_check_their_arguments() {
    let mut session = HeadlessFiles::new();
    for (tool, arguments, expected) in [
        ("open_document", json!({ "path": 5 }), "`path` must be"),
        ("open_document", json!({}), "`path`"),
        (
            "open_document",
            json!({ "path": "x.md", "discard": true }),
            "Unknown argument `discard`",
        ),
        (
            "new_document",
            json!({ "discard_changes": "yes" }),
            "`discard_changes` must be true or false",
        ),
        ("new_document", json!([]), "must be a JSON object"),
        (
            "save_document",
            json!({ "path": "x.md", "overwite": true }),
            "Unknown argument `overwite`",
        ),
        (
            "save_document",
            json!({ "overwrite": 1 }),
            "`overwrite` must be true or false",
        ),
    ] {
        let (answer, changed) = session.call(tool, &arguments);
        let error = answer.expect_err(tool);
        assert!(error.contains(expected), "{tool} {arguments}: {error}");
        assert!(!changed);
    }
    // Well-formed calls still work.
    ok(session.call("new_document", &json!({ "discard_changes": false })));
}

#[test]
fn reads_do_not_count_as_changes() {
    let mut session = HeadlessFiles::new();
    let (_, changed) = session.call("get_document", &json!({}));
    assert!(!changed);
    let (answer, changed) = session.call("open_document", &json!({ "path": "no-such-file.knd" }));
    assert!(answer.is_err() && !changed);
}

/// A file another crate tests with.
fn fixture(path: &str) -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    crates.join(path)
}

#[test]
fn a_workbook_is_opened_edited_and_saved() {
    let dir = dir("workbook");
    let source = dir.join("销售.csv");
    std::fs::write(&source, "产品,数量\n笔,12\n本子,30\n").unwrap();
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_workbook", &json!({ "path": source.to_str() })));
    assert_eq!(
        (&opened["format"], &opened["sheets"]),
        (&json!("csv"), &json!(["销售"]))
    );
    let overview = ok(session.call("get_workbook", &json!({})));
    assert_eq!(overview["mode"], "headless");
    assert_eq!(overview["file"], "销售.csv");
    assert_eq!(overview["modified"], false);

    let total = json!({ "cell": "A4", "rows": [["合计", "=SUM(B2:B3)"]] });
    let (answer, worked) = session.call("set_cells", &total);
    assert!(worked);
    assert!(answer.unwrap().to_string().contains("42"));
    assert!(refused(session.call("new_workbook", &json!({}))).contains("save_workbook"));

    // Its own file, a CSV, holds the values and not the formula.
    let saved = ok(session.call("save_workbook", &json!({})));
    assert!(saved["note"].as_str().unwrap().contains("\"销售\""));
    let csv = std::fs::read_to_string(&source).unwrap();
    assert!(csv.contains("合计,42"), "{csv}");
    let target = dir.join("销售.xlsx");
    let saved = ok(session.call("save_workbook", &json!({ "path": target.to_str() })));
    assert_eq!(saved["note"], Value::Null);
    assert!(
        refused(session.call("save_workbook", &json!({ "path": "销售.docx" }))).contains(".xlsx")
    );

    let mut reader = HeadlessFiles::new();
    ok(reader.call("open_workbook", &json!({ "path": target.to_str() })));
    let cells = ok(reader.call("read_cells", &json!({ "range": "A4:B4" })));
    assert!(cells.to_string().contains("=SUM(B2:B3)"), "{cells}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_presentation_is_opened_edited_and_saved() {
    let dir = dir("presentation");
    let mut session = HeadlessFiles::new();
    // A new one starts as the window starts it.
    ok(session.call("new_presentation", &json!({})));
    let overview = ok(session.call("get_presentation", &json!({})));
    assert_eq!(overview["mode"], "headless");
    assert_eq!(overview["slides_total"], 1);
    assert_eq!(overview["modified"], false);
    assert!(refused(session.call("save_presentation", &json!({}))).contains("pitch.pptx"));

    let more = json!({ "slides": [{ "layout": "title_and_content", "title": "计划" }] });
    ok(session.call("add_slides", &more));
    let target = dir.join("计划.pptx");
    let saved = ok(session.call("save_presentation", &json!({ "path": target.to_str() })));
    assert_eq!(saved["format"], "pptx");

    let mut reader = HeadlessFiles::new();
    let opened = ok(reader.call("open_presentation", &json!({ "path": target.to_str() })));
    assert_eq!(opened["slides"], 2);
    let slides = ok(reader.call("read_slides", &json!({})));
    assert!(slides.to_string().contains("计划"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_of_each_kind_are_worked_on_side_by_side() {
    let mut session = HeadlessFiles::new();
    ok(session.call("insert_paragraphs", &json!({ "markdown": "报告" })));
    ok(session.call("set_cells", &json!({ "cell": "A1", "rows": [[1]] })));
    ok(session.call("set_cells", &json!({ "cell": "A1", "rows": [[2]] })));
    ok(session.call("insert_paragraphs", &json!({ "markdown": "第二段" })));
    // Reading one does not change what was changed last.
    ok(session.call("read_cells", &json!({ "range": "A1" })));
    let mut undone = Vec::new();
    for _ in 0..4 {
        undone.push(ok(session.call("undo", &json!({})))["in"].clone());
    }
    assert_eq!(undone, ["document", "workbook", "workbook", "document"]);
    assert!(refused(session.call("undo", &json!({}))).contains("nothing to undo"));
    // Undone all the way, they are as they were opened.
    for tool in ["get_document", "get_workbook"] {
        assert_eq!(ok(session.call(tool, &json!({})))["modified"], false);
    }

    // A new workbook takes the old one's changes along, not the document's.
    ok(session.call("insert_paragraphs", &json!({ "markdown": "报告" })));
    ok(session.call("set_cells", &json!({ "cell": "A1", "rows": [[1]] })));
    ok(session.call("new_workbook", &json!({ "discard_changes": true })));
    assert_eq!(ok(session.call("undo", &json!({})))["in"], "document");
}

#[test]
fn a_file_of_another_kind_is_not_opened_as_this_one() {
    let dir = dir("kinds");
    let book = dir.join("表.csv");
    std::fs::write(&book, "1,2\n").unwrap();
    // Told by its content where the name says nothing.
    let unnamed = dir.join("备份.bak");
    std::fs::copy(
        fixture("kernova-pptx/tests/fixtures/python-pptx-sample.pptx"),
        &unnamed,
    )
    .unwrap();
    let mut session = HeadlessFiles::new();
    for (tool, path, instead) in [
        (
            "open_document",
            &book,
            "is a workbook. Open it with open_workbook",
        ),
        ("open_presentation", &book, "open_workbook"),
        ("open_document", &unnamed, "open_presentation"),
        ("open_workbook", &unnamed, "open_presentation"),
    ] {
        let refusal = refused(session.call(tool, &json!({ "path": path.to_str() })));
        assert!(refusal.contains(instead), "{tool}: {refusal}");
    }
    // Its own tool opens it, and saving over it has to be asked for: the
    // name does not say it is a PowerPoint file.
    ok(session.call("open_presentation", &json!({ "path": unnamed.to_str() })));
    assert!(refused(session.call("save_presentation", &json!({}))).contains("would lose"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An Excel file with a rule that colours cells, which Kernova keeps and
/// does not show.
fn with_conditional_format() -> Vec<u8> {
    let sample = fixture("kernova-xlsx/tests/fixtures/libreoffice-sample.xlsx");
    let mut from = zip::ZipArchive::new(std::fs::File::open(sample).unwrap()).unwrap();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..from.len() {
        let mut part = from.by_index(index).unwrap();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        let name = part.name().unwrap().into_owned();
        if name == "xl/worksheets/sheet1.xml" {
            let rule = r#"</sheetData><conditionalFormatting sqref="A1:A9"><cfRule type="duplicateValues" priority="1"/></conditionalFormatting>"#;
            let sheet = String::from_utf8(bytes).unwrap();
            assert!(sheet.contains("</sheetData>") && !sheet.contains("<conditionalFormatting"));
            bytes = sheet.replace("</sheetData>", rule).into_bytes();
        }
        to.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        to.write_all(&bytes).unwrap();
    }
    to.finish().unwrap().into_inner()
}

#[test]
fn what_a_file_holds_beyond_kernova_is_told_and_stays_in_it() {
    let dir = dir("kept");
    let path = dir.join("条件格式.xlsx");
    std::fs::write(&path, with_conditional_format()).unwrap();
    let mut session = HeadlessFiles::new();
    let opened = ok(session.call("open_workbook", &json!({ "path": path.to_str() })));
    assert_eq!(opened["not_shown"], json!(["条件格式 1 条"]));
    ok(session.call("set_cells", &json!({ "cell": "A30", "rows": [["新"]] })));
    ok(session.call("save_workbook", &json!({})));
    let again = ok(session.call("open_workbook", &json!({ "path": path.to_str() })));
    assert_eq!(again["not_shown"], opened["not_shown"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_by_another_program_is_not_saved_over_unasked() {
    let dir = dir("changed");
    let path = dir.join("报告.md");
    std::fs::write(&path, "原来的\n").unwrap();
    let mut session = HeadlessFiles::new();
    ok(session.call("open_document", &json!({ "path": path.to_str() })));
    ok(session.call("insert_paragraphs", &json!({ "markdown": "代理写的" })));
    std::fs::write(&path, "用户后来写的\n").unwrap();
    assert!(refused(session.call("save_document", &json!({}))).contains("Another program"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "用户后来写的\n");
    ok(session.call("save_document", &json!({ "overwrite": true })));
    // Its own saving is no other program's.
    ok(session.call("insert_paragraphs", &json!({ "markdown": "再写" })));
    ok(session.call("save_document", &json!({})));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_an_agent_writes_is_signed_by_it_and_tracked_as_the_document_says() {
    let dir = dir("signed");
    let path = dir.join("合同.knd");
    let mut doc = Document::new();
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)?;
        tx.insert_text(tx.doc().start(), "甲方付款")
    })
    .unwrap();
    kernova_format::save(&path, <Document as OnDisk>::NATIVE, &doc).unwrap();

    let mut session = HeadlessFiles::new();
    session.work_for("claude-code");
    ok(session.call("open_document", &json!({ "path": path.to_str() })));
    let overview = ok(session.call("get_document", &json!({})));
    assert_eq!(overview["track_changes"], true);
    let replace = json!({ "find": "甲方", "replace": "乙方" });
    ok(session.call("replace_text", &replace));
    let id = session.document.content.start().block.to_string();
    let comment = json!({ "id": id, "comment": "按邮件改的" });
    ok(session.call("add_comment", &comment));
    ok(session.call("save_document", &json!({})));

    let saved = kernova_format::open(&path).unwrap().1.document;
    let changes = saved.tracked_changes();
    let by: Vec<_> = changes.iter().map(|it| it.by.author.name()).collect();
    assert_eq!(by, ["Claude Code"; 2]);
    let (story, _) = saved.stories().next().unwrap();
    let comment = saved.comment(story).unwrap();
    assert_eq!(comment.by.author.name(), "Claude Code");
    // It reads the text as it is to be.
    let mut reader = HeadlessFiles::new();
    ok(reader.call("open_document", &json!({ "path": path.to_str() })));
    let text = ok(reader.call("read_paragraphs", &json!({})));
    assert_eq!(text["paragraphs"][0]["text"], "乙方付款");
    std::fs::remove_dir_all(&dir).unwrap();
}
