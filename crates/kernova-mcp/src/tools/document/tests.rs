use super::*;
use crate::tools::{PdfMarks, Prepared, definitions, is_tool, prepare};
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
    let open = Open::new(doc, selection).file_name(Some("报告.knd".into()));
    match prepare(tool, &args, &open) {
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
        let open = Open::new(doc, Range::collapsed(doc.start()));
        prepare(tool, &args, &open)
    };
    match prepared {
        Ok(Prepared::Edit(edit)) => doc.edit(Origin::Mcp, |tx| edit.apply(tx)).unwrap(),
        Ok(Prepared::Read(_)) => panic!("{tool} should edit"),
        Ok(Prepared::Undo | Prepared::ExportPdf { .. }) => panic!("{tool} should edit"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

fn refusal(doc: &Document, tool: &str, args: Value) -> String {
    let open = Open::new(doc, Range::collapsed(doc.start()));
    match prepare(tool, &args, &open) {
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
    let ids = ids(&doc);
    let sections = answer["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0]["page"]["paper"], "A4");
    assert_eq!(sections[0]["page"]["margins_cm"]["top"], 2.54);
    assert_eq!(sections[0]["first_paragraph"], json!(ids[0]));
    assert_eq!(sections[0]["last_paragraph"], json!(ids[3]));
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
    for refused in [
        "accent7",
        "accent1 lighter",
        "accent1 lighter 140%",
        "text1 brighter 5%",
    ] {
        let refused = refusal(&doc, "format_text", json!({ "id": id, "color": refused }));
        assert!(refused.contains("accent1"), "{refused}");
    }
    assert!(refusal(&doc, "format_text", json!({ "id": id })).contains("Nothing to change"));
}

#[test]
fn text_takes_the_themes_colours_and_a_highlight() {
    use kernova_document::{ThemeColor, ThemeSlot};
    let mut doc = doc("请注意这一句。\n");
    let id = doc.blocks()[0].id.to_string();
    for (asked, color) in [
        ("accent1", ThemeColor::from(ThemeSlot::Accent1)),
        (
            "text2 lighter 40%",
            ThemeColor::lighter(ThemeSlot::Text2, 0.4),
        ),
        (
            "Accent 6 darker 25 %",
            ThemeColor::darker(ThemeSlot::Accent6, 0.25),
        ),
    ] {
        edit(&mut doc, "format_text", json!({ "id": id, "color": asked }));
        let run = &doc.blocks()[0].as_paragraph().unwrap().runs[0];
        let shown = run.props.color.unwrap();
        assert_eq!(shown.theme_color(), Some(color), "{asked}");
    }
    let light = json!({ "id": id, "text": "注意", "highlight": "#FFFF00" });
    edit(&mut doc, "format_text", light);
    let highlighted = |doc: &Document| -> String {
        let runs = doc.blocks()[0].as_paragraph().unwrap().runs.iter();
        let lit = runs.filter(|run| run.props.highlight.is_some());
        lit.map(|run| run.text.as_str()).collect()
    };
    assert_eq!(highlighted(&doc), "注意");
    edit(
        &mut doc,
        "format_text",
        json!({ "id": id, "highlight": "" }),
    );
    assert_eq!(highlighted(&doc), "");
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
    let page = &answer["sections"][0]["page"];
    assert_eq!(page["paper"], "A3");
    assert_eq!(page["orientation"], "landscape");
    assert_eq!(page["width_cm"], 42.0);
    assert_eq!(page["margins_cm"]["left"], 2.0);
    // Turning the page moved Word's 2.54 cm top margin to the right.
    assert_eq!(page["margins_cm"]["right"], 2.54);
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
    let open = Open::new(&doc, Range::collapsed(doc.start()));
    assert!(matches!(
        prepare("undo", &json!({}), &open),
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

/// A chart of a Word file is a picture Kernova drew, which says so to an
/// agent, and stays that picture when the agent writes the paragraph anew.
#[test]
fn a_picture_that_stands_for_something_says_for_what() {
    let mut doc = doc("正文\n");
    let card = kernova_ooxml::cards::draw(kernova_format::Card::Chart, (60, 40), "1");
    let data = kernova_document::base64::encode(&card);
    edit(
        &mut doc,
        "insert_image",
        json!({ "data": data, "after": "start" }),
    );
    let format = json!({ "format": "markdown" });
    let first = &read(&doc, "read_paragraphs", format.clone())["paragraphs"][0];
    assert_eq!(first["markdown"], "![chart](kernova:img1)");
    assert_eq!(first["images"][0]["stands_for"], "chart");

    let after = json!({ "markdown": "见图 ![chart](kernova:img1)" });
    edit(&mut doc, "insert_paragraphs", after);
    let last = read(&doc, "read_paragraphs", format)["paragraphs"][2].clone();
    assert_eq!(last["markdown"], "见图 ![chart](kernova:img1)");
    assert_eq!(doc.images().len(), 1);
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
    let set = |doc: &mut Document, args: Value| edit(doc, "set_header_footer", args).0;
    let answer = set(
        &mut doc,
        json!({ "footer": "第 {page} 页，共 {pages} 页", "different_first_page": true }),
    );
    let texts = &answer["sections"][0]["header_footer"];
    assert_eq!(
        texts["usual"]["footer"]["text"],
        "第 {page} 页，共 {pages} 页"
    );
    assert_eq!(texts["usual"]["footer"]["alignment"], "center");
    assert_eq!(texts["usual"]["header"], Value::Null);
    // The cover shows nothing.
    assert_eq!(texts["first"], json!({}));
    set(
        &mut doc,
        json!({ "header": "报告\n初稿", "header_alignment": "right" }),
    );
    let overview = read(&doc, "get_document", json!({}));
    let header = &overview["sections"][0]["header_footer"]["usual"]["header"];
    assert_eq!(header["alignment"], "right");
    assert_eq!(header["text"], "报告\n初稿");

    // Its paragraphs take the tools for paragraphs and characters.
    let ids: Vec<String> = serde_json::from_value(header["paragraphs"].clone()).unwrap();
    assert_eq!(ids.len(), 2);
    let lines = read(&doc, "read_paragraphs", json!({ "from": ids[0] }));
    assert_eq!(lines["total"], 2);
    assert_eq!(lines["paragraphs"][1]["text"], "初稿");
    edit(
        &mut doc,
        "format_text",
        json!({ "text": "报告", "id": ids[0], "bold": true }),
    );
    edit(&mut doc, "delete_paragraphs", json!({ "ids": [ids[1]] }));
    let refused = refusal(&doc, "delete_paragraphs", json!({ "ids": [ids[0]] }));
    assert!(refused.contains("header or footer keeps"), "{refused}");
    // Other text keeps the look, the alignment and the first paragraph's id.
    let answer = set(
        &mut doc,
        json!({ "header": "年报 {section}/{section_pages}" }),
    );
    let header = &answer["sections"][0]["header_footer"]["usual"]["header"];
    assert_eq!(header["text"], "年报 {section}/{section_pages}");
    assert_eq!(header["alignment"], "right");
    assert_eq!(header["paragraphs"], json!([ids[0]]));
    let id: kernova_document::BlockId = ids[0].parse().unwrap();
    let paragraph = doc.paragraph(id).unwrap();
    assert!(
        paragraph
            .runs
            .iter()
            .all(|run| run.props.bold == Some(true))
    );
    assert_eq!(paragraph.fields().count(), 2);

    set(&mut doc, json!({ "header": "", "footer": "" }));
    let overview = read(&doc, "get_document", json!({}));
    let texts = &overview["sections"][0]["header_footer"];
    assert_eq!(texts, &json!({ "first": {} }));
    let refused = refusal(&doc, "set_header_footer", json!({}));
    assert!(refused.contains("Nothing to change"));
}

#[test]
fn sections_have_pages_headers_and_numbers_of_their_own() {
    let mut doc = doc("封面\n\n宽表\n\n正文\n");
    let ids = ids(&doc);
    let set = |doc: &mut Document, tool: &str, args: Value| edit(doc, tool, args).0;
    set(&mut doc, "set_header_footer", json!({ "header": "年报" }));
    let start = "insert_section_break";
    let answer = set(&mut doc, start, json!({ "before": ids[1] }));
    assert_eq!(answer["new_section"], 2);
    let answer = set(
        &mut doc,
        start,
        json!({ "before": ids[2], "starts": "odd_page" }),
    );
    assert_eq!(answer["new_section"], 3);
    assert_eq!(answer["sections"][2]["starts"], "odd_page");
    assert_eq!(texts(&doc), ["封面", "宽表", "正文"]);
    assert!(refusal(&doc, start, json!({ "before": ids[2] })).contains("starts at"));

    // The one between turns, and nothing else does.
    let answer = set(
        &mut doc,
        "set_page_setup",
        json!({ "section": 2, "orientation": "landscape", "starts": "even_page" }),
    );
    let turned = |answer: &Value| {
        let sections = answer["sections"].as_array().unwrap();
        let of = sections
            .iter()
            .map(|s| s["page"]["orientation"] == "landscape");
        of.collect::<Vec<_>>()
    };
    assert_eq!(turned(&answer), [false, true, false]);
    assert_eq!(answer["sections"][1]["starts"], "even_page");
    // All of them get a margin, and keep how they are turned.
    let answer = set(&mut doc, "set_page_setup", json!({ "margin_left_cm": 2 }));
    assert_eq!(turned(&answer), [false, true, false]);
    assert_eq!(answer["sections"][1]["page"]["margins_cm"]["left"], 2.0);

    // The header of the first is that of the others until they have theirs.
    let header = |answer: &Value, section: usize| {
        let header = &answer["sections"][section]["header_footer"]["usual"]["header"];
        let same = header["same_as_previous"] == true;
        (header["text"].as_str().unwrap_or_default().to_owned(), same)
    };
    assert_eq!(header(&answer, 2), ("年报".into(), true));
    let answer = set(
        &mut doc,
        "set_header_footer",
        json!({ "section": 2, "header": "附表" }),
    );
    let headers = [0, 1, 2].map(|section| header(&answer, section));
    assert_eq!(
        headers,
        [
            ("年报".into(), false),
            ("附表".into(), false),
            ("附表".into(), true)
        ]
    );
    // None is something of its own as well.
    let answer = set(
        &mut doc,
        "set_header_footer",
        json!({ "section": 3, "header": "" }),
    );
    assert_eq!(header(&answer, 2), (String::new(), false));
    let answer = set(
        &mut doc,
        "set_header_footer",
        json!({ "section": 3, "same_as_previous": true }),
    );
    assert_eq!(header(&answer, 2), ("附表".into(), true));
    // Text for the even pages makes them different.
    let answer = set(
        &mut doc,
        "set_header_footer",
        json!({ "pages": "even", "footer": "{page}" }),
    );
    assert_eq!(answer["different_even_pages"], true);
    let even = &answer["sections"][2]["header_footer"]["even"]["footer"];
    assert_eq!(even["text"], "{page}");

    let numbering = "set_page_numbering";
    let answer = set(
        &mut doc,
        numbering,
        json!({ "first": 1, "format": "lowerRoman" }),
    );
    assert_eq!(answer["sections"][0]["first_page_number"], 1);
    assert_eq!(answer["sections"][2]["first_page_number"], Value::Null);
    assert_eq!(answer["sections"][2]["page_number_format"], "lowerRoman");
    let answer = set(
        &mut doc,
        numbering,
        json!({ "section": 3, "first": 1, "format": "decimal" }),
    );
    assert_eq!(answer["sections"][2]["first_page_number"], 1);
    assert_eq!(answer["sections"][2]["page_number_format"], Value::Null);
    let answer = set(
        &mut doc,
        numbering,
        json!({ "section": 3, "continues": true }),
    );
    assert_eq!(answer["sections"][2]["first_page_number"], Value::Null);

    // Joined, the text has the pages of the section after it.
    let answer = set(&mut doc, "remove_section_break", json!({ "section": 1 }));
    assert_eq!(turned(&answer), [true, false]);
    assert_eq!(answer["sections"][0]["first_paragraph"], json!(ids[0]));
    let refused = refusal(&doc, "remove_section_break", json!({ "section": 2 }));
    assert!(refused.contains("last section"));
    for (tool, args) in [
        ("set_page_setup", json!({ "section": 3, "paper": "A4" })),
        (
            "set_page_setup",
            json!({ "section": 1, "starts": "odd_page" }),
        ),
        ("set_page_setup", json!({ "starts": "odd_page" })),
        ("set_header_footer", json!({ "same_as_previous": true })),
        (numbering, json!({ "first": 1, "continues": true })),
        (numbering, json!({ "format": "klingon" })),
        (numbering, json!({})),
    ] {
        refusal(&doc, tool, args);
    }
}

#[test]
fn page_numbers_go_into_text() {
    let mut doc = doc("共页\n\n**第**");
    let ids = ids(&doc);
    let field = |doc: &mut Document, args: Value| edit(doc, "insert_field", args).0;
    let answer = field(
        &mut doc,
        json!({ "id": ids[0], "after": "共", "shows": "pages" }),
    );
    assert_eq!(answer["text"], "共{pages}页");
    let answer = field(&mut doc, json!({ "id": ids[1], "shows": "page" }));
    assert_eq!(answer["text"], "第{page}");
    let runs = &doc.blocks()[1].as_paragraph().unwrap().runs;
    assert!(runs.iter().all(|run| run.props.bold == Some(true)));
    let described = read(&doc, "read_paragraphs", json!({}));
    assert_eq!(described["paragraphs"][0]["fields"], json!(["pages"]));
    let refused = refusal(
        &doc,
        "insert_field",
        json!({ "id": ids[0], "shows": "date" }),
    );
    assert!(refused.contains("section_pages"), "{refused}");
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
    let open = Open::new(&doc, Range::collapsed(doc.start()));
    let prepared = prepare("export_pdf", &json!({ "path": here.to_str() }), &open);
    assert!(
        matches!(prepared, Ok(Prepared::ExportPdf { path, marks }) if path == here && marks == PdfMarks::default())
    );
    assert!(refusal(&doc, "export_pdf", json!({ "path": "报告.docx" })).contains(".pdf"));
    assert!(refusal(&doc, "export_pdf", json!({ "path": "相对.pdf" })).contains("absolute"));
    std::fs::write(&here, b"%PDF").unwrap();
    assert!(refusal(&doc, "export_pdf", json!({ "path": here.to_str() })).contains("overwrite"));
    let replacing = prepare(
        "export_pdf",
        &json!({ "path": here.to_str(), "overwrite": true }),
        &open,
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

#[test]
fn comments_are_written_answered_resolved_and_removed() {
    let mut doc = doc("第一段有些文字。\n\n第二段。\n");
    let first = ids(&doc)[0].clone();
    let add = json!({ "id": first, "text": "有些", "comment": "哪些？\n说清楚" });
    let (answer, _) = edit(&mut doc, "add_comment", add);
    let id = answer["id"].as_str().unwrap().to_owned();
    let reply = json!({ "reply_to": id, "comment": "全部" });
    let (answer, _) = edit(&mut doc, "add_comment", reply);
    let reply = answer["id"].as_str().unwrap().to_owned();
    let whole = json!({ "id": ids(&doc)[1], "comment": "整段" });
    edit(&mut doc, "add_comment", whole);

    assert_eq!(texts(&doc), ["第一段有些文字。", "第二段。"], "as it was");
    let answer = read(&doc, "get_comments", json!({}));
    let one = &answer["comments"][0];
    assert_eq!(one["id"], *id);
    assert_eq!(one["author"], "AI 助手");
    assert!(one["time"].is_string());
    assert_eq!(one["comment"], "哪些？\n说清楚");
    assert_eq!((&one["on"], &one["offset"]), (&json!("有些"), &json!(3)));
    assert_eq!(one["paragraph"], *first);
    assert_eq!(one["resolved"], false);
    assert_eq!(one["replies"][0]["comment"], "全部");
    assert_eq!(answer["comments"][1]["on"], "第二段。");
    let paragraphs = read(&doc, "read_paragraphs", json!({}));
    assert_eq!(paragraphs["paragraphs"][0]["comments"], json!([id]));

    let resolve = json!({ "id": id, "resolved": true });
    edit(&mut doc, "update_comment", resolve);
    let open = read(&doc, "get_comments", json!({ "include_resolved": false }));
    assert_eq!(open["comments"].as_array().unwrap().len(), 1);
    let change = json!({ "id": reply, "comment": "一部分" });
    edit(&mut doc, "update_comment", change);
    let answer = read(&doc, "get_comments", json!({}));
    assert_eq!(answer["comments"][0]["resolved"], true);
    assert_eq!(answer["comments"][0]["replies"][0]["comment"], "一部分");

    // An answer to a reply joins its thread.
    edit(
        &mut doc,
        "add_comment",
        json!({ "reply_to": reply, "comment": "好" }),
    );
    edit(&mut doc, "delete_comment", json!({ "id": reply }));
    let answer = read(&doc, "get_comments", json!({}));
    assert_eq!(answer["comments"][0]["replies"][0]["comment"], "好");
    edit(&mut doc, "delete_comment", json!({ "id": id }));
    let answer = read(&doc, "get_comments", json!({}));
    assert_eq!(answer["comments"].as_array().unwrap().len(), 1);
}

#[test]
fn comment_calls_that_cannot_be_are_refused_with_what_to_do() {
    let mut doc = doc("一段。\n");
    let first = ids(&doc)[0].clone();
    let refused = |doc: &Document, tool: &str, args: Value, said: &str| {
        let refusal = refusal(doc, tool, args);
        assert!(refusal.contains(said), "{refusal}");
    };
    refused(
        &doc,
        "add_comment",
        json!({ "comment": "x" }),
        "Say what to comment on",
    );
    refused(
        &doc,
        "add_comment",
        json!({ "id": first, "comment": " " }),
        "must say something",
    );
    let missing = json!({ "id": first, "text": "没有", "comment": "x" });
    refused(&doc, "add_comment", missing, "is not in paragraph");
    refused(
        &doc,
        "delete_comment",
        json!({ "id": "s99" }),
        "call get_comments",
    );
    let (answer, _) = edit(
        &mut doc,
        "add_comment",
        json!({ "id": first, "comment": "一" }),
    );
    let id = answer["id"].clone();
    let (answer, _) = edit(
        &mut doc,
        "add_comment",
        json!({ "reply_to": id, "comment": "二" }),
    );
    let reply = answer["id"].clone();
    let resolve = json!({ "id": reply, "resolved": true });
    refused(&doc, "update_comment", resolve, "is a reply");
    refused(
        &doc,
        "update_comment",
        json!({ "id": id }),
        "Nothing to change",
    );
    // A comment has paragraphs of its own, which cannot be commented on.
    let own = doc.story(*doc.comments().keys().next().unwrap()).unwrap()[0].id;
    let on = json!({ "id": own.to_string(), "comment": "x" });
    refused(&doc, "add_comment", on, "Only the document's own text");
}

#[test]
fn styles_are_read_made_and_changed() {
    let mut doc = Document::builder();
    doc.push(Paragraph::with_text("第一章").with_style(StyleId::heading(1)));
    doc.push(Paragraph::with_text("正文"));
    let mut doc = doc.build();
    let styles = |doc: &Document, args: Value| -> Vec<Value> {
        let answer = read(doc, "get_styles", args);
        answer["styles"].as_array().unwrap().clone()
    };
    let used = styles(&doc, json!({ "used_only": true }));
    let ids: Vec<&str> = used
        .iter()
        .map(|style| style["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["Heading1", "Normal"]);
    assert_eq!(used[0]["says"]["font_size"], 18.0);
    assert_eq!(used[0]["says"]["keep_with_next"], true);
    assert_eq!(used[0]["used_in"], 1);

    // A heading changes for all that is in it.
    let args = json!({
        "style": "heading 1", "color": "#C00000", "font_east_asia": "黑体",
        "alignment": "center", "space_before_pt": 24,
    });
    let (answer, _) = edit(&mut doc, "set_style", args);
    assert_eq!(
        answer,
        json!({ "style": "Heading1", "made": false, "used_in": 1 })
    );
    let (_, heading) = doc.paragraphs().next().unwrap();
    let run = doc.effective_run_props(heading, &heading.runs[0].props);
    assert_eq!(run.color, Some(kernova_document::Color::rgb(0xC0, 0, 0)));
    assert_eq!(run.font_family_east_asia.as_deref(), Some("黑体"));
    assert_eq!(run.bold, Some(true), "what was not given stays");

    // A new one, then given to a paragraph and to text.
    let args = json!({
        "new_name": "图注", "font_size": 9, "first_line_indent_chars": 2, "next": "Normal",
    });
    let (answer, _) = edit(&mut doc, "set_style", args);
    assert_eq!(answer["style"], "Style1");
    let made = doc.styles().get(&StyleId::new("Style1")).unwrap();
    assert_eq!(
        (made.name.as_str(), made.based_on.as_ref()),
        ("图注", Some(&StyleId::NORMAL))
    );
    assert_eq!(made.paragraph.first_line_indent, Some(18.0));
    let second = doc.paragraphs().nth(1).unwrap().0.to_string();
    edit(
        &mut doc,
        "set_paragraph_format",
        json!({ "ids": [second], "style": "图注" }),
    );
    let args = json!({ "new_name": "Term", "kind": "character", "bold": true });
    edit(&mut doc, "set_style", args);
    edit(
        &mut doc,
        "format_text",
        json!({ "id": second, "text": "正", "style": "Term" }),
    );
    let (_, paragraph) = doc.paragraphs().nth(1).unwrap();
    assert_eq!(paragraph.style.as_str(), "Style1");
    assert_eq!(paragraph.runs[0].props.style, Some(StyleId::new("Term")));
    edit(
        &mut doc,
        "format_text",
        json!({ "id": second, "style": "", "font": "Arial" }),
    );
    let (_, paragraph) = doc.paragraphs().nth(1).unwrap();
    assert_eq!(paragraph.runs[0].props.style, None);
    assert_eq!(
        paragraph.runs[0].props.font_family.as_deref(),
        Some("Arial")
    );
}

#[test]
fn styles_that_cannot_be_are_refused() {
    let doc = Document::builder().build();
    let refused = |args: Value| refusal(&doc, "set_style", args);
    assert!(refused(json!({ "bold": true })).contains("new_name"));
    assert!(refused(json!({ "style": "Heading1", "new_name": "x" })).contains("not both"));
    assert!(refused(json!({ "style": "没有" })).contains("get_styles"));
    assert!(refused(json!({ "new_name": "Heading 1" })).contains("already"));
    assert!(refused(json!({ "new_name": "a,b" })).contains("commas"));
    assert!(refused(json!({ "style": "Normal", "based_on": "Heading1" })).contains("itself"));
    assert!(refused(json!({ "style": "Heading1" })).contains("Nothing to change"));
    let character = json!({ "new_name": "x", "kind": "character", "alignment": "center" });
    assert!(refused(character).contains("character style"));
    assert!(refused(json!({ "style": "Heading1", "kind": "character" })).contains("kind"));
}

#[test]
fn academic_sections_use_existing_headings_and_unique_citations() {
    let mut d = doc("# 开始\n\n## 试验\n\n正文");
    let tool = "insert_academic_section";
    assert!(refusal(&d, tool, json!({"section":"references"})).contains("No embedded"));
    let id = d.blocks()[2].id;
    let source = kernova_document::scholar::Content::Reference {
        author: "作者".into(),
        title: "[题名](本地)".into(),
        year: "2025".into(),
    };
    d.edit(Origin::User, |tx| {
        tx.update_paragraph(id, |p| {
            for _ in 0..2 {
                let mut run = kernova_document::Run::new("（作者）");
                run.props.typography_mut().content = Some(source.clone());
                p.runs.push(run);
            }
        })
    })
    .unwrap();
    edit(&mut d, tool, json!({"section":"contents"}));
    assert_eq!(texts(&d)[..3], ["目录", "开始", "　试验"]);
    edit(
        &mut d,
        tool,
        json!({"section":"abstract","abstract":"**原文**"}),
    );
    assert_eq!(texts(&d)[..2], ["摘要", "**原文**"]);
    let (reply, _) = edit(&mut d, tool, json!({"section":"references"}));
    assert_eq!(reply["inserted"].as_array().unwrap().len(), 2);
    assert!(texts(&d).last().unwrap().contains("[题名](本地)"));
}
