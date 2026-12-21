use super::*;
use kernova_document::{
    Alignment, History, ImageId, LineSpacing, ListKind, Origin, Position, StyleId, VerticalAlign,
};

fn doc(markdown: &str) -> Document {
    kernova_markdown::import(markdown).document
}

fn ids(doc: &Document) -> Vec<String> {
    doc.blocks()
        .iter()
        .map(|block| block.id.to_string())
        .collect()
}

fn texts(doc: &Document) -> Vec<String> {
    doc.paragraphs().map(|(_, p)| p.text()).collect()
}

fn read_with(doc: &Document, selection: Range, tool: &str, args: Value) -> Value {
    let context = DocumentContext::new(doc, selection).file_name(Some("报告.knd".into()));
    match prepare(tool, &args, &context) {
        Ok(Prepared::Read(answer)) => answer,
        Ok(Prepared::Edit(_)) => panic!("{tool} should only read"),
        Ok(Prepared::Undo | Prepared::ExportPdf { .. }) => panic!("{tool} should only read"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

fn read(doc: &Document, tool: &str, args: Value) -> Value {
    read_with(doc, Range::collapsed(doc.start()), tool, args)
}

/// Prepares and applies an edit, returning its answer and the transaction.
fn edit(doc: &mut Document, tool: &str, args: Value) -> (Value, kernova_document::Transaction) {
    let prepared = {
        let context = DocumentContext::new(doc, Range::collapsed(doc.start()));
        prepare(tool, &args, &context)
    };
    match prepared {
        Ok(Prepared::Edit(edit)) => doc.edit(Origin::Mcp, |tx| edit.apply(tx)).unwrap(),
        Ok(Prepared::Read(_)) => panic!("{tool} should edit"),
        Ok(Prepared::Undo | Prepared::ExportPdf { .. }) => panic!("{tool} should edit"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

fn refusal(doc: &Document, tool: &str, args: Value) -> String {
    let context = DocumentContext::new(doc, Range::collapsed(doc.start()));
    match prepare(tool, &args, &context) {
        Err(error) => error.message().to_owned(),
        Ok(_) => panic!("{tool} should have been refused"),
    }
}

#[test]
fn every_definition_is_a_tool_with_a_schema() {
    let definitions = definitions();
    let mut names: Vec<&str> = definitions
        .iter()
        .map(|definition| definition["name"].as_str().unwrap())
        .collect();
    for definition in &definitions {
        assert!(definition["description"].as_str().unwrap().len() > 20);
        assert_eq!(definition["inputSchema"]["type"], "object");
        for required in definition["inputSchema"]["required"].as_array().unwrap() {
            let name = required.as_str().unwrap();
            assert!(definition["inputSchema"]["properties"].get(name).is_some());
        }
    }
    assert!(names.iter().all(|name| is_tool(name)));
    assert!(!is_tool("format_disk"));
    names.sort();
    names.dedup();
    assert_eq!(names.len(), definitions.len());

    let doc = Document::new();
    assert!(refusal(&doc, "format_disk", json!({})).contains("no tool"));
}

#[test]
fn get_document_gives_the_outline_and_styles() {
    let doc = doc("# 第一章\n\n正文\n\n## 第一节\n\n更多正文\n");
    let answer = read(&doc, "get_document", json!({}));
    assert_eq!(answer["file"], "报告.knd");
    assert_eq!(answer["paragraphs"], 4);
    assert_eq!(answer["characters"], 12);
    assert_eq!(answer["page"]["paper"], "A4");
    assert_eq!(answer["page"]["margins_cm"]["top"], 2.54);
    let ids = ids(&doc);
    assert_eq!(
        answer["outline"],
        json!([
            { "id": ids[0], "level": 1, "text": "第一章" },
            { "id": ids[2], "level": 2, "text": "第一节" },
        ])
    );
    let styles = answer["paragraph_styles"].as_array().unwrap();
    assert!(styles.iter().any(|style| style["id"] == "Heading1"));
    assert!(refusal(&doc, "get_document", json!({ "x": 1 })).contains("no arguments"));
}

#[test]
fn read_paragraphs_pages_through_text_or_markdown() {
    let doc = doc("# 标题\n\n有 **加粗** 的正文\n\n- 一项\n- 二项\n");
    let ids = ids(&doc);
    let first = read(&doc, "read_paragraphs", json!({ "count": 2 }));
    assert_eq!(first["total"], 4);
    assert_eq!(first["next"], ids[2]);
    assert_eq!(
        first["paragraphs"],
        json!([
            { "id": ids[0], "style": "Heading1", "text": "标题" },
            { "id": ids[1], "style": "Normal", "text": "有 加粗 的正文" },
        ])
    );
    let rest = read(
        &doc,
        "read_paragraphs",
        json!({ "from": ids[1], "format": "markdown" }),
    );
    assert_eq!(rest["next"], Value::Null);
    assert_eq!(rest["paragraphs"][0]["markdown"], "有 **加粗** 的正文");
    assert_eq!(
        rest["paragraphs"][1]["list"],
        json!({ "kind": "bullet", "level": 0 })
    );
    assert!(
        refusal(&doc, "read_paragraphs", json!({ "from": "b99" })).contains("no paragraph b99")
    );
    assert!(refusal(&doc, "read_paragraphs", json!({ "count": 0 })).contains("from 1"));
    assert!(
        refusal(&doc, "read_paragraphs", json!({ "form": "x" }))
            .contains("Unknown argument `form`")
    );
}

#[test]
fn numbered_items_show_the_numbers_the_user_sees() {
    let doc = doc("1. 甲\n2. 乙\n   1. 子\n   2. 丑\n3. 丙\n");
    let answer = read(&doc, "read_paragraphs", json!({ "format": "markdown" }));
    let markdown: Vec<&str> = answer["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["markdown"].as_str().unwrap())
        .collect();
    // Each paragraph stands alone, so nesting shows in `list.level`.
    assert_eq!(markdown, ["1. 甲", "2. 乙", "1. 子", "2. 丑", "3. 丙"]);
    assert_eq!(answer["paragraphs"][2]["list"]["level"], 1);
    let text = read(&doc, "read_paragraphs", json!({}));
    assert_eq!(
        text["paragraphs"][4]["list"],
        json!({ "kind": "numbered", "level": 0, "number": 3 })
    );
}

#[test]
fn search_lists_matches_with_context() {
    let doc = doc("Kernova 是一个编辑器。\n\n我们用 kernova 写文档。\n");
    let ids = ids(&doc);
    let answer = read(&doc, "search", json!({ "query": "KERNOVA" }));
    assert_eq!(answer["total"], 2);
    assert_eq!(answer["matches"][1]["id"], ids[1]);
    assert_eq!(answer["matches"][1]["offset"], 4);
    assert_eq!(answer["matches"][1]["text"], "我们用 kernova 写文档。");
    let exact = read(
        &doc,
        "search",
        json!({ "query": "KERNOVA", "case_sensitive": true }),
    );
    assert_eq!(exact["total"], 0);
}

#[test]
fn get_selection_returns_the_selected_text_and_its_paragraphs() {
    let doc = doc("第一段文字\n\n第二段文字\n\n第三段\n");
    let blocks = doc.blocks();
    let selection = Range::new(
        Position::new(blocks[1].id, "第二段".len()),
        Position::new(blocks[0].id, "第一".len()),
    );
    let answer = read_with(&doc, selection, "get_selection", json!({}));
    assert_eq!(answer["empty"], false);
    assert_eq!(answer["text"], "段文字\n第二段");
    assert_eq!(
        answer["start"],
        json!({ "id": blocks[0].id.to_string(), "offset": 2 })
    );
    assert_eq!(
        answer["end"],
        json!({ "id": blocks[1].id.to_string(), "offset": 3 })
    );
    assert_eq!(answer["paragraphs"].as_array().unwrap().len(), 2);
}

#[test]
fn insert_paragraphs_places_markdown_and_joins_lists() {
    let mut doc = doc("开头\n\n- 甲\n- 乙\n\n结尾\n");
    let before = ids(&doc);
    let (answer, _) = edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "markdown": "- 丙\n\n## 小节\n\n**新**内容", "after": before[2] }),
    );
    let inserted = answer["inserted"].as_array().unwrap();
    assert_eq!(inserted.len(), 3);
    assert_eq!(
        texts(&doc),
        ["开头", "甲", "乙", "丙", "小节", "新内容", "结尾"]
    );
    let list_of = |doc: &Document, i: usize| doc.blocks()[i].as_paragraph().unwrap().list;
    assert_eq!(
        list_of(&doc, 3).unwrap().list,
        list_of(&doc, 2).unwrap().list
    );
    assert_eq!(
        doc.blocks()[4].as_paragraph().unwrap().style,
        StyleId::heading(2)
    );

    edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "markdown": "最前", "after": "start" }),
    );
    edit(&mut doc, "insert_paragraphs", json!({ "markdown": "最后" }));
    let texts = texts(&doc);
    assert_eq!(texts.first().unwrap(), "最前");
    assert_eq!(texts.last().unwrap(), "最后");
}

#[test]
fn replace_paragraph_keeps_the_id_and_adds_the_rest_after_it() {
    let mut doc = doc("旧的一段\n\n后面\n");
    let target = doc.blocks()[0].id;
    let (answer, _) = edit(
        &mut doc,
        "replace_paragraph",
        json!({ "id": target.to_string(), "markdown": "# 新标题\n\n新的正文" }),
    );
    assert_eq!(answer["id"], target.to_string());
    assert_eq!(answer["inserted"].as_array().unwrap().len(), 1);
    assert_eq!(texts(&doc), ["新标题", "新的正文", "后面"]);
    assert_eq!(doc.blocks()[0].id, target);
    assert_eq!(doc.paragraph(target).unwrap().style, StyleId::heading(1));
}

#[test]
fn replace_text_needs_a_unique_match_and_keeps_formatting() {
    let mut doc = doc("这是 **重要** 的事，重要的事说三遍。\n\n不重要\n");
    let first = doc.blocks()[0].id;
    assert!(
        refusal(
            &doc,
            "replace_text",
            json!({ "find": "重要", "replace": "关键" })
        )
        .contains("3 times")
    );
    assert!(
        refusal(
            &doc,
            "replace_text",
            json!({ "find": "没有", "replace": "x" })
        )
        .contains("not in the document")
    );

    edit(
        &mut doc,
        "replace_text",
        json!({ "find": "这是 重要", "replace": "这是 关键", "id": first.to_string() }),
    );
    let paragraph = doc.paragraph(first).unwrap();
    assert_eq!(paragraph.text(), "这是 关键 的事，重要的事说三遍。");
    // The replacement takes the formatting of the first character it
    // replaced, which is plain.
    assert!(
        paragraph
            .runs
            .iter()
            .all(|run| run.props.bold != Some(true))
    );

    let (answer, _) = edit(
        &mut doc,
        "replace_text",
        json!({ "find": "重要", "replace": "要紧", "all": true }),
    );
    assert_eq!(answer["replaced"], 2);
    assert_eq!(texts(&doc), ["这是 关键 的事，要紧的事说三遍。", "不要紧"]);
}

#[test]
fn replacing_formatted_text_keeps_its_formatting() {
    let mut doc = doc("普通 **加粗词** 普通\n");
    edit(
        &mut doc,
        "replace_text",
        json!({ "find": "加粗词", "replace": "新词" }),
    );
    let paragraph = doc.blocks()[0].as_paragraph().unwrap();
    let bold: Vec<&str> = paragraph
        .runs
        .iter()
        .filter(|run| run.props.bold == Some(true))
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(bold, ["新词"]);
}

#[test]
fn delete_paragraphs_keeps_one() {
    let mut doc = doc("一\n\n二\n\n三\n");
    let ids = ids(&doc);
    assert!(refusal(&doc, "delete_paragraphs", json!({ "ids": ids })).contains("at least one"));
    edit(
        &mut doc,
        "delete_paragraphs",
        json!({ "ids": [ids[2], ids[0], ids[2]] }),
    );
    assert_eq!(texts(&doc), ["二"]);
}

#[test]
fn set_paragraph_format_changes_style_alignment_and_lists() {
    let mut doc = doc("1. 第一\n\n第二\n\n第三\n");
    let ids = ids(&doc);
    edit(
        &mut doc,
        "set_paragraph_format",
        json!({ "ids": [ids[1]], "list": "numbered" }),
    );
    let list_of = |doc: &Document, i: usize| doc.blocks()[i].as_paragraph().unwrap().list;
    assert_eq!(
        list_of(&doc, 1).unwrap().list,
        list_of(&doc, 0).unwrap().list
    );

    edit(
        &mut doc,
        "set_paragraph_format",
        json!({ "ids": [ids[2]], "style": "heading 2", "alignment": "center" }),
    );
    let third = doc.blocks()[2].as_paragraph().unwrap();
    assert_eq!(third.style, StyleId::heading(2));
    assert_eq!(third.props.alignment, Some(Alignment::Center));

    edit(
        &mut doc,
        "set_paragraph_format",
        json!({ "ids": [ids[0], ids[1]], "list": "none" }),
    );
    assert!(list_of(&doc, 0).is_none() && list_of(&doc, 1).is_none());
    assert!(
        refusal(
            &doc,
            "set_paragraph_format",
            json!({ "ids": [ids[0]], "list_level": 1 })
        )
        .contains("not in a list")
    );
    assert!(
        refusal(
            &doc,
            "set_paragraph_format",
            json!({ "ids": [ids[0]], "style": "Fancy" })
        )
        .contains("no paragraph style")
    );
    assert!(
        refusal(&doc, "set_paragraph_format", json!({ "ids": [ids[0]] }))
            .contains("Nothing to change")
    );
    let kinds: Vec<ListKind> = doc.lists().values().map(|def| def.kind).collect();
    assert!(kinds.contains(&ListKind::Ordered));
}

#[test]
fn format_text_formats_a_match_or_the_paragraph() {
    let mut doc = doc("请注意这一句。\n");
    let id = doc.blocks()[0].id.to_string();
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "注意", "bold": true, "color": "#C00000" }),
    );
    let paragraph = doc.blocks()[0].as_paragraph().unwrap();
    let bold: Vec<&str> = paragraph
        .runs
        .iter()
        .filter(|run| run.props.bold == Some(true))
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(bold, ["注意"]);

    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "font_size": 14 }),
    );
    let paragraph = doc.blocks()[0].as_paragraph().unwrap();
    assert!(
        paragraph
            .runs
            .iter()
            .all(|run| run.props.font_size == Some(14.0))
    );
    assert!(refusal(&doc, "format_text", json!({ "id": id, "color": "red" })).contains("#RRGGBB"));
    assert!(refusal(&doc, "format_text", json!({ "id": id })).contains("Nothing to change"));
}

#[test]
fn format_text_sets_superscript_and_subscript() {
    let mut doc = doc("H2O 和 x2\n");
    let id = doc.blocks()[0].id.to_string();
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "2O", "vertical_align": "subscript" }),
    );
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "x2", "vertical_align": "superscript" }),
    );
    let aligned = |doc: &Document, align: VerticalAlign| -> Vec<String> {
        doc.blocks()[0]
            .as_paragraph()
            .unwrap()
            .runs
            .iter()
            .filter(|run| run.props.vertical_align == Some(align))
            .map(|run| run.text.clone())
            .collect()
    };
    assert_eq!(aligned(&doc, VerticalAlign::Subscript), ["2O"]);
    assert_eq!(aligned(&doc, VerticalAlign::Superscript), ["x2"]);
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "x2", "vertical_align": "baseline" }),
    );
    assert!(aligned(&doc, VerticalAlign::Superscript).is_empty());
    assert!(
        refusal(
            &doc,
            "format_text",
            json!({ "id": id, "vertical_align": "up" })
        )
        .contains("superscript")
    );
}

#[test]
fn an_edit_is_one_undoable_transaction() {
    let mut doc = doc("一\n\n二\n");
    let before = doc.clone();
    let mut history = History::default();
    let (_, tx) = edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "markdown": "- 列表\n\n# 标题\n", "after": "start" }),
    );
    assert_eq!(tx.origin, Origin::Mcp);
    history.record(tx);
    history.undo(&mut doc).unwrap();
    assert_eq!(doc, before);
}

#[test]
fn set_page_setup_changes_paper_orientation_and_margins() {
    let mut doc = doc("正文\n");
    let (answer, _) = edit(
        &mut doc,
        "set_page_setup",
        json!({ "paper": "a3", "orientation": "landscape", "margin_left_cm": 2 }),
    );
    assert_eq!(answer["paper"], "A3");
    assert_eq!(answer["orientation"], "landscape");
    assert_eq!(answer["width_cm"], 42.0);
    assert_eq!(answer["margins_cm"]["left"], 2.0);
    // Turning the page moved Word's 2.54 cm top margin to the right.
    assert_eq!(answer["margins_cm"]["right"], 2.54);
    assert!(doc.page().is_landscape());

    assert!(refusal(&doc, "set_page_setup", json!({})).contains("Nothing to change"));
    assert!(refusal(&doc, "set_page_setup", json!({ "paper": "A6" })).contains("Unknown paper"));
    assert!(
        refusal(
            &doc,
            "set_page_setup",
            json!({ "margin_left_cm": 30, "margin_right_cm": 30 })
        )
        .contains("less than 2 cm")
    );
}

#[test]
fn undo_is_prepared_and_file_tools_belong_to_headless_work() {
    let doc = Document::new();
    let context = DocumentContext::new(&doc, Range::collapsed(doc.start()));
    assert!(matches!(
        prepare("undo", &json!({}), &context),
        Ok(Prepared::Undo)
    ));
    for tool in ["open_document", "new_document", "save_document"] {
        assert!(is_tool(tool));
        assert!(refusal(&doc, tool, json!({})).contains("--headless"));
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

#[test]
fn pictures_are_inserted_read_and_shown_again_by_markdown() {
    let mut doc = doc("正文\n");
    let data = kernova_document::base64::encode(&png(400, 200));
    let (answer, _) = edit(
        &mut doc,
        "insert_image",
        json!({ "data": data, "after": "start", "width_cm": 5 }),
    );
    assert_eq!(answer["image"], "img1");
    assert_eq!(answer["width_cm"], 5.0);
    assert_eq!(answer["height_cm"], 2.5);

    let read_back = read(&doc, "read_paragraphs", json!({ "format": "markdown" }));
    assert_eq!(read_back["paragraphs"][0]["markdown"], "![](kernova:img1)");
    assert_eq!(read_back["paragraphs"][0]["images"][0]["id"], "img1");
    assert_eq!(read(&doc, "get_document", json!({}))["images"], 1);

    // Markdown naming the picture shows it again rather than copying it.
    edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "markdown": "再看一次 ![](kernova:img1)" }),
    );
    assert_eq!(doc.images().len(), 1);
    let last = doc.blocks().last().unwrap().as_paragraph().unwrap();
    assert_eq!(last.images().next().unwrap().1.image, ImageId(1));

    assert!(
        refusal(
            &doc,
            "insert_image",
            json!({ "data": "bm90IGEgcGljdHVyZQ==" })
        )
        .contains("not a picture")
    );
    assert!(refusal(&doc, "insert_image", json!({})).contains("`path` is required"));
}

#[test]
fn tables_are_inserted_read_changed_and_deleted() {
    let mut doc = doc("开头\n\n结尾");
    let first = ids(&doc)[0].clone();
    let (answer, _) = edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "after": first, "markdown": "| 项目 | 金额 |\n| --- | --: |\n| 房租 | 3000 |" }),
    );
    assert_eq!(answer["inserted"].as_array().unwrap().len(), 4);
    let overview = read(&doc, "get_document", json!({}));
    let table = overview["tables"][0].clone();
    assert_eq!(table["table"], "t1");
    assert_eq!(
        (table["rows"].as_u64(), table["columns"].as_u64()),
        (Some(2), Some(2))
    );
    assert_eq!(table["header_rows"], 1);
    // The table is as wide as the text of the page.
    let widths: f64 = table["column_widths_cm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_f64().unwrap())
        .sum();
    assert!(
        (widths - cm(doc.page().content_width())).abs() < 0.05,
        "{widths}"
    );

    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["cells"][1]["cells"][1]["text"], "3000");
    let rent = grid["cells"][1]["cells"][0]["paragraphs"][0].clone();
    let paragraphs = read(&doc, "read_paragraphs", json!({ "from": rent, "count": 1 }));
    assert_eq!(
        paragraphs["paragraphs"][0]["cell"],
        json!({ "table": "t1", "row": 1, "column": 0 })
    );

    // A paragraph inserted after one in a cell joins the cell; a table
    // cannot go there.
    edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "after": rent, "markdown": "（每月）" }),
    );
    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["cells"][1]["cells"][0]["text"], "房租\n（每月）");
    assert!(
        refusal(
            &doc,
            "insert_paragraphs",
            json!({ "after": rent, "markdown": "| a |\n| - |" })
        )
        .contains("inside a table cell")
    );
    // After the table's id, outside it.
    edit(
        &mut doc,
        "insert_paragraphs",
        json!({ "after": "t1", "markdown": "表后" }),
    );
    assert_eq!(texts(&doc).last().unwrap(), "结尾");
    assert_eq!(texts(&doc)[texts(&doc).len() - 2], "表后");

    let (answer, _) = edit(
        &mut doc,
        "edit_table",
        json!({ "table": "t1", "action": "insert_rows", "count": 1 }),
    );
    assert_eq!(answer["rows"], 3);
    let new_cells = answer["new_cells"][0].as_array().unwrap().clone();
    assert_eq!(new_cells.len(), 2);
    edit(
        &mut doc,
        "replace_paragraph",
        json!({ "id": new_cells[0], "markdown": "水电\n\n另计" }),
    );
    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["cells"][2]["cells"][0]["text"], "水电\n另计");

    // Deleting all of a cell's paragraphs empties it; deleting a whole
    // table removes it.
    let cell = grid["cells"][2]["cells"][0]["paragraphs"].clone();
    let (answer, _) = edit(&mut doc, "delete_paragraphs", json!({ "ids": cell }));
    assert_eq!(answer["emptied"].as_array().unwrap().len(), 1);
    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["cells"][2]["cells"][0]["text"], "");

    edit(
        &mut doc,
        "edit_table",
        json!({ "table": "t1", "action": "set_column_widths", "widths_cm": [3, 4] }),
    );
    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["column_widths_cm"], json!([3.0, 4.0]));
    assert!(
        refusal(
            &doc,
            "edit_table",
            json!({ "table": "t1", "action": "set_column_widths", "widths_cm": [3] })
        )
        .contains("all 2 columns")
    );

    let (answer, _) = edit(
        &mut doc,
        "edit_table",
        json!({ "table": "t1", "action": "delete_rows", "indices": [0, 1, 2] }),
    );
    assert_eq!(answer["deleted_table"], "t1");
    assert_eq!(texts(&doc), ["开头", "表后", "结尾"]);
    assert!(refusal(&doc, "read_table", json!({ "table": "t1" })).contains("no table"));
}

#[test]
fn markdown_starting_with_a_table_replaces_a_paragraph() {
    let mut doc = doc("占位\n\n后文");
    let placeholder = ids(&doc)[0].clone();
    let (answer, _) = edit(
        &mut doc,
        "replace_paragraph",
        json!({ "id": placeholder, "markdown": "| 甲 | 乙 |\n| - | - |\n| 1 | 2 |\n\n说明" }),
    );
    assert_eq!(answer["removed"], placeholder);
    assert_eq!(texts(&doc), ["甲", "乙", "1", "2", "说明", "后文"]);
    assert_eq!(doc.tables().len(), 1);
    // In Markdown, the table reads back as a table.
    let markdown = kernova_markdown::export(&doc);
    assert!(
        markdown.starts_with("| 甲 | 乙 |\n| --- | --- |\n| 1 | 2 |\n"),
        "{markdown}"
    );
}

#[test]
fn headers_and_footers_are_set_and_reported() {
    let mut doc = doc("正文");
    let (answer, _) = edit(
        &mut doc,
        "set_header_footer",
        json!({ "footer": "第 {page} 页，共 {pages} 页", "different_first_page": true }),
    );
    assert_eq!(answer["footer"]["text"], "第 {page} 页，共 {pages} 页");
    assert_eq!(answer["footer"]["alignment"], "center");
    assert_eq!(answer["header"], Value::Null);
    edit(
        &mut doc,
        "set_header_footer",
        json!({ "header": "报告", "header_alignment": "right" }),
    );
    let overview = read(&doc, "get_document", json!({}));
    assert_eq!(overview["header_footer"]["header"]["alignment"], "right");
    assert_eq!(overview["header_footer"]["different_first_page"], true);
    let footer = doc.header_footer().footer.as_ref().unwrap();
    assert_eq!(footer.render(2, 5), "第 2 页，共 5 页");
    edit(
        &mut doc,
        "set_header_footer",
        json!({ "header": "", "footer": "" }),
    );
    assert!(doc.header_footer().is_empty());
    assert!(refusal(&doc, "set_header_footer", json!({})).contains("Nothing to change"));
}

#[test]
fn cells_are_merged_and_split_by_agents() {
    let mut doc = doc("| a | b | c |\n| - | - | - |\n| d | e | f |\n\n后文");
    let (answer, _) = edit(
        &mut doc,
        "edit_table",
        json!({ "table": "t1", "action": "merge_cells", "rows": [0, 1], "columns": [0, 1] }),
    );
    assert_eq!(answer["merged_cell"].as_array().unwrap().len(), 4);
    let grid = read(&doc, "read_table", json!({ "table": "t1" }));
    assert_eq!(grid["cells"][0]["cells"][0]["text"], "a\nb\nd\ne");
    assert_eq!(grid["cells"][0]["cells"][0]["row_span"], 2);
    assert_eq!(
        grid["cells"][1]["cells"][1]["merged_into"],
        json!({ "row": 0, "column": 0 })
    );
    assert!(
        refusal(
            &doc,
            "edit_table",
            json!({ "table": "t1", "action": "split_cell", "row": 0, "column": 2 })
        )
        .contains("not a merged cell")
    );
    edit(
        &mut doc,
        "edit_table",
        json!({ "table": "t1", "action": "split_cell", "row": 1, "column": 1 }),
    );
    assert!(doc.tables().values().next().unwrap().merges.is_empty());
}

#[test]
fn pdf_targets_are_checked_before_anything_is_written() {
    let doc = Document::new();
    let here = std::env::temp_dir().join("kernova-pdf-target-test.pdf");
    let _ = std::fs::remove_file(&here);
    let context = DocumentContext::new(&doc, Range::collapsed(doc.start()));
    let prepared = prepare("export_pdf", &json!({ "path": here.to_str() }), &context);
    assert!(matches!(prepared, Ok(Prepared::ExportPdf { path }) if path == here));
    assert!(refusal(&doc, "export_pdf", json!({ "path": "报告.docx" })).contains(".pdf"));
    assert!(refusal(&doc, "export_pdf", json!({ "path": "相对.pdf" })).contains("absolute"));
    std::fs::write(&here, b"%PDF").unwrap();
    assert!(refusal(&doc, "export_pdf", json!({ "path": here.to_str() })).contains("overwrite"));
    let replacing = prepare(
        "export_pdf",
        &json!({ "path": here.to_str(), "overwrite": true }),
        &context,
    );
    assert!(matches!(replacing, Ok(Prepared::ExportPdf { .. })));
    let _ = std::fs::remove_file(&here);
}

#[test]
fn set_paragraph_format_sets_indents_and_spacing_read_paragraphs_shows() {
    let mut doc = doc("第一段\n\n第二段\n");
    let ids = ids(&doc);
    edit(
        &mut doc,
        "set_paragraph_format",
        json!({
            "ids": [ids[0]],
            "first_line_indent_chars": 2,
            "space_after_pt": 6,
            "line_spacing": 1.5,
            "keep_with_next": true,
        }),
    );
    let first = doc.blocks()[0].as_paragraph().unwrap();
    let width = character_width(&doc, first);
    assert_eq!(first.props.first_line_indent, Some(2.0 * width));
    assert_eq!(first.props.line_spacing, Some(LineSpacing::Multiple(1.5)));
    // Read back by the same names; a paragraph without its own formatting
    // shows none.
    let read = read(&doc, "read_paragraphs", json!({}));
    assert_eq!(
        read["paragraphs"][0]["paragraph_format"],
        json!({
            "first_line_indent_chars": 2.0,
            "space_after_pt": 6.0,
            "line_spacing": 1.5,
            "keep_with_next": true,
        })
    );
    assert_eq!(read["paragraphs"][1].get("paragraph_format"), None);

    edit(
        &mut doc,
        "set_paragraph_format",
        json!({ "ids": [ids[1]], "exact_line_spacing_pt": 20, "indent_left_chars": 4 }),
    );
    let second = doc.blocks()[1].as_paragraph().unwrap();
    assert_eq!(second.props.line_spacing, Some(LineSpacing::Exact(20.0)));
    assert_eq!(second.props.indent_left, Some(4.0 * width));
    assert!(
        refusal(
            &doc,
            "set_paragraph_format",
            json!({ "ids": [ids[1]], "line_spacing": 2, "min_line_spacing_pt": 12 })
        )
        .contains("only one of")
    );
    assert!(
        refusal(
            &doc,
            "set_paragraph_format",
            json!({ "ids": [ids[1]], "space_before_pt": -3 })
        )
        .contains("must be from 0")
    );
}

#[test]
fn format_text_makes_and_removes_links() {
    let mut doc = doc("访问官网了解更多\n");
    let id = ids(&doc)[0].clone();
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "官网", "link": "https://a.example" }),
    );
    let runs = |doc: &Document| -> Vec<(String, Option<String>)> {
        doc.blocks()[0]
            .as_paragraph()
            .unwrap()
            .runs
            .iter()
            .map(|run| (run.text.clone(), run.props.link.clone()))
            .collect()
    };
    assert_eq!(
        runs(&doc),
        [
            ("访问".into(), None),
            ("官网".into(), Some("https://a.example".into())),
            ("了解更多".into(), None),
        ]
    );
    let linked = &doc.blocks()[0].as_paragraph().unwrap().runs[1];
    assert_eq!(linked.props.style, Some(StyleId::HYPERLINK));
    // The link shows when the paragraph is read as Markdown.
    let read = read(&doc, "read_paragraphs", json!({ "format": "markdown" }));
    assert!(
        read["paragraphs"][0]["markdown"]
            .as_str()
            .unwrap()
            .contains("[官网](https://a.example)")
    );
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "text": "官网", "link": "" }),
    );
    assert_eq!(runs(&doc), [("访问官网了解更多".into(), None)]);
    assert!(
        refusal(
            &doc,
            "format_text",
            json!({ "id": id, "text": "官网", "link": "www.example.com" })
        )
        .contains("not a full address")
    );
}
