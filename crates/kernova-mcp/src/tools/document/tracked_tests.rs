//! The tools on a document with tracked changes: they see it as it is once
//! those are accepted, and change it as they would then.

use super::part::DocumentPart;
use super::*;
use crate::agent;
use crate::tools::{Prepared, prepare};
use kernova_document::{Author, Moment, Position, Stamp, TrackedKind, View};

const GONE: [&str; 3] = ["旧的", "不要了", "划掉"];

fn person() -> Stamp {
    Stamp::new(Author::new("小王"), Moment::new(0, 0))
}

fn id_of(doc: &Document, text: &str) -> BlockId {
    let mut paragraphs = doc.paragraphs();
    let found = paragraphs.find(|(_, paragraph)| paragraph.text().contains(text));
    found.expect(text).0
}

/// A letter somebody has worked over with 修订 on: words changed, a whole
/// paragraph taken out, and two run together.
fn worked_over() -> Document {
    let markdown = "# 标题\n\n第一段是旧的说法，旧的写法。\n\n这一段不要了\n\n第二段划掉\n\n接着的第三段\n\n尾巴";
    let mut doc = kernova_markdown::import(markdown).document;
    let at = |id, offset: &str| Position::new(id, offset.len());
    let (first, gone) = (id_of(&doc, "第一段"), id_of(&doc, "不要了"));
    let (two, three) = (id_of(&doc, "第二段"), id_of(&doc, "第三段"));
    doc.edit_tracked(Origin::User, person(), |tx| {
        for before in ["第一段是旧的说法，", "第一段是"] {
            let start = at(first, before);
            tx.delete(Range::new(start, Position::new(first, start.offset + 6)))?;
            let after = tx.doc().after_deleted(start);
            tx.insert_text(after, "新的")?;
        }
        tx.remove_block(gone)?;
        tx.delete(Range::new(at(two, "第二段"), Position::new(three, 0)))
    })
    .unwrap();
    doc
}

fn texts(doc: &Document) -> Vec<String> {
    doc.paragraphs().map(|(_, p)| p.text()).collect()
}

fn open(doc: &Document) -> Open<'_, Document> {
    Open::new(doc, Range::collapsed(doc.start()))
}

fn read(open: &Open<'_, Document>, tool: &str, args: Value) -> Value {
    match prepare(tool, &args, open) {
        Ok(Prepared::Read(answer)) => answer,
        Err(error) => panic!("{tool}: {error}"),
        _ => panic!("{tool}"),
    }
}

/// Makes a tool's edit, tracked or not.
fn make(doc: &mut Document, tool: &str, args: &Value, by: Option<Stamp>) -> Value {
    let edit = match prepare(tool, args, &open(doc)) {
        Ok(Prepared::Edit(edit)) => edit,
        Err(error) => panic!("{tool} {args}: {error}"),
        _ => panic!("{tool}"),
    };
    let made = match by {
        Some(by) => doc.edit_tracked(Origin::Mcp, by, |tx| edit.apply(tx)),
        None => doc.edit(Origin::Mcp, |tx| edit.apply(tx)),
    };
    made.unwrap_or_else(|error| panic!("{tool} {args}: {error}"))
        .0
}

#[test]
fn what_was_taken_out_is_not_read() {
    let doc = worked_over();
    assert_eq!(texts(&doc).len(), 6, "all of it is still there");
    let seen = [
        "标题",
        "第一段是新的说法，新的写法。",
        "第二段接着的第三段",
        "尾巴",
    ];
    let open = open(&doc);
    let answer = read(&open, "read_paragraphs", json!({}));
    let paragraphs = answer["paragraphs"].as_array().unwrap();
    let read_texts: Vec<_> = paragraphs.iter().map(|p| p["text"].as_str()).collect();
    assert_eq!(read_texts, seen.map(Some));
    let overview = read(&open, "get_document", json!({}));
    assert_eq!(overview["paragraphs"], 4);
    let found = |query| read(&open, "search", json!({ "query": query }))["matches"].clone();
    for gone in GONE {
        assert_eq!(found(gone), json!([]), "{gone}");
        for answer in [&answer, &overview] {
            assert!(!answer.to_string().contains(gone), "{gone}");
        }
    }
    // What runs together is found as one.
    let id = id_of(&doc, "第二段").to_string();
    assert_eq!(found("段接着")[0]["id"], json!(id));
}

#[test]
fn a_selection_is_read_as_it_shows() {
    let doc = worked_over();
    let (first, three) = (id_of(&doc, "第一段"), id_of(&doc, "第三段"));
    let gone = id_of(&doc, "不要了");
    let selected = |start: Position, end: Position| {
        let open = Open::new(&doc, Range::new(start, end));
        read(&open, "get_selection", json!({}))["text"].clone()
    };
    let len = |id| doc.paragraph(id).map_or(0, |p| p.len());
    let start = Position::new(first, 0);
    assert_eq!(
        selected(start, Position::new(first, len(first))),
        "第一段是新的说法，新的写法。"
    );
    assert_eq!(
        selected(start, Position::new(gone, len(gone))),
        "第一段是新的说法，新的写法。\n"
    );
    let within = Position::new(three, "接着".len());
    assert_eq!(
        selected(Position::new(id_of(&doc, "第二段"), 0), within),
        "第二段接着"
    );
}

/// Whatever a tool does leaves the same document, whether it is given one
/// with tracked changes or the one those lead to, and whether what it does
/// is tracked or not.
#[test]
fn edits_do_what_they_would_with_everything_accepted() {
    let doc = worked_over();
    let id = |text| id_of(&doc, text).to_string();
    let (first, second, tail) = (id("第一段"), id("第二段"), id("尾巴"));
    let calls = [
        (
            "replace_text",
            json!({ "find": "新的", "replace": "最新的", "all": true }),
        ),
        (
            "replace_text",
            json!({ "find": "段接着的", "replace": "、" }),
        ),
        (
            "format_text",
            json!({ "id": first, "text": "是新的说", "bold": true }),
        ),
        (
            "format_text",
            json!({ "id": second, "text": "段接着", "italic": true }),
        ),
        ("format_text", json!({ "id": second, "bold": true })),
        (
            "replace_paragraph",
            json!({ "id": second, "markdown": "全新的**一段**\n\n又一段" }),
        ),
        (
            "insert_paragraphs",
            json!({ "after": second, "markdown": "- 一\n- 二" }),
        ),
        ("insert_paragraphs", json!({ "markdown": "最后" })),
        ("delete_paragraphs", json!({ "ids": [first, tail] })),
        ("delete_paragraphs", json!({ "ids": [second] })),
        (
            "set_paragraph_format",
            json!({ "ids": [second], "style": "Heading 2", "alignment": "center" }),
        ),
        (
            "insert_field",
            json!({ "id": second, "shows": "page", "after": "第二段" }),
        ),
    ];
    let shown = |doc: &Document| {
        let doc = doc.shown(View::Final);
        let paragraphs = doc.paragraphs().map(|(_, p)| p.clone());
        paragraphs.collect::<Vec<Paragraph>>()
    };
    for (tool, args) in calls {
        let mut accepted = doc.shown(View::Final);
        make(&mut accepted, tool, &args, None);
        let wanted = shown(&accepted);
        for by in [None, Some(agent::stamp("Claude Code"))] {
            let is_tracked = by.is_some();
            let mut worked = doc.clone();
            make(&mut worked, tool, &args, by);
            let got = shown(&worked);
            assert_eq!(got, wanted, "{tool} {args}, tracked: {is_tracked}");
            // What the person did before is still theirs to decide on.
            let original = |doc: &Document| texts(&doc.shown(View::Original));
            if is_tracked && tool != "insert_field" {
                assert_eq!(original(&worked), original(&doc), "{tool} {args}");
            }
        }
    }
}

/// A table with a row in the middle taken out, and another put in.
fn with_rows_gone() -> (Document, TableId) {
    let markdown =
        "| 名字 | 数 |\n| --- | --- |\n| 甲 | 1 |\n| 不要的 | 2 |\n| 丙 | 3 |\n| 丁 | 4 |\n\n后面";
    let mut doc = kernova_markdown::import(markdown).document;
    let (&id, table) = doc.tables().iter().next().unwrap();
    let gone = table.rows[2].id;
    doc.edit_tracked(Origin::User, person(), |tx| {
        tx.remove_rows(id, &[gone])?;
        tx.insert_rows(id, 1, 1)
    })
    .unwrap();
    assert_eq!(doc.table(id).unwrap().rows.len(), 6);
    (doc, id)
}

#[test]
fn rows_are_counted_as_they_show() {
    let (doc, id) = with_rows_gone();
    let table = id.to_string();
    let grid = |doc: &Document| {
        let mut read = read(&open(doc), "read_table", json!({ "table": table }));
        for cell in read["cells"].as_array_mut().unwrap() {
            for cell in cell["cells"].as_array_mut().unwrap() {
                cell.as_object_mut().unwrap().remove("paragraphs");
            }
        }
        read
    };
    let before = grid(&doc);
    assert_eq!(before["rows"], 5);
    assert!(!before.to_string().contains("不要的"));
    assert_eq!(before["cells"][3]["cells"][0]["text"], "丙");

    let calls = [
        json!({ "action": "insert_rows", "at": 3 }),
        json!({ "action": "insert_rows", "count": 2 }),
        json!({ "action": "insert_columns", "at": 1 }),
        json!({ "action": "delete_rows", "indices": [3] }),
        json!({ "action": "set_header_rows", "header_rows": 4 }),
        json!({ "action": "merge_cells", "rows": [2, 3], "columns": [0, 0] }),
        json!({ "action": "merge_cells", "rows": [3, 4], "columns": [0, 1] }),
    ];
    for mut args in calls {
        args["table"] = json!(table);
        let mut accepted = doc.shown(View::Final);
        let wanted = make(&mut accepted, "edit_table", &args, None);
        for by in [None, Some(agent::stamp("Claude Code"))] {
            let mut worked = doc.clone();
            let got = make(&mut worked, "edit_table", &args, by);
            assert_eq!(grid(&worked), grid(&accepted), "{args}");
            assert_eq!(got["rows"], wanted["rows"], "{args}");
            let cells = |answer: &Value| answer["new_cells"].as_array().map(Vec::len);
            assert_eq!(cells(&got), cells(&wanted), "{args}");
        }
    }

    // Splitting what was merged over the row that is gone.
    let mut merged = doc.clone();
    let merge =
        json!({ "table": table, "action": "merge_cells", "rows": [2, 3], "columns": [0, 0] });
    make(&mut merged, "edit_table", &merge, None);
    let split = json!({ "table": table, "action": "split_cell", "row": 3, "column": 0 });
    make(&mut merged, "edit_table", &split, None);
    assert!(!grid(&merged).to_string().contains("row_span"));

    // What the user selects over it is as many paragraphs as show.
    let part = |from, to| {
        let at = |text| Position::new(id_of(&doc, text), 0);
        let end = Position::new(at(to).block, 1);
        DocumentPart::selected(&doc, Range::new(at(from), end)).count(&doc)
    };
    assert_eq!(part("甲", "丙"), 3);
    assert_eq!(part("不要的", "不要的"), 0);
}

#[test]
fn comments_are_on_the_text_that_shows_and_signed_by_the_agent() {
    let mut doc = worked_over();
    let id = id_of(&doc, "第一段").to_string();
    let args = json!({ "id": id, "text": "新的说法", "comment": "改得好" });
    let edit = match prepare("add_comment", &args, &open(&doc).agent("Codex")) {
        Ok(Prepared::Edit(edit)) => edit,
        _ => panic!("refused"),
    };
    doc.edit(Origin::Mcp, |tx| edit.apply(tx)).unwrap();
    let answer = read(&open(&doc), "get_comments", json!({}));
    let comment = &answer["comments"][0];
    assert_eq!(comment["on"], "新的说法", "{comment}");
    assert_eq!(comment["author"], "Codex");
}

#[test]
fn a_part_takes_in_what_a_paragraph_runs_on_in() {
    let mut doc = worked_over();
    let tail = id_of(&doc, "尾巴");
    let whole = |id| Range::new(Position::new(id, 0), Position::new(id, 3));
    for text in ["第二段", "第三段"] {
        let part = DocumentPart::selected(&doc, whole(id_of(&doc, text)));
        assert_eq!(part.count(&doc), 1);
        for text in ["第二段", "第三段"] {
            assert!(part.contains(id_of(&doc, text)), "{text}");
        }
        assert!(!part.contains(tail));
    }
    // The last paragraph goes with the mark that ends the one before.
    let part = DocumentPart::selected(&doc, whole(tail));
    let before = doc.clone();
    let args = json!({ "ids": [tail.to_string()] });
    make(
        &mut doc,
        "delete_paragraphs",
        &args,
        Some(agent::stamp("AI")),
    );
    assert!(part.holds(&before, &doc));
    let changes = doc.tracked_changes();
    let last = changes.last().unwrap();
    assert_eq!(last.kind, TrackedKind::Deleted);
    // One before it that is changed in any other way is not of the part.
    let second = id_of(&doc, "第二段").to_string();
    let args = json!({ "id": second, "bold": true });
    make(&mut doc, "format_text", &args, Some(agent::stamp("AI")));
    assert!(!part.holds(&before, &doc));
}
