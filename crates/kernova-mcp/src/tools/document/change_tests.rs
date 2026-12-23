//! The tools on a document with tracked changes.

use super::*;
use crate::tools::{Prepared, prepare};
use kernova_document::{Moment, Position, Stamp, TrackedKind, View};

fn at(block: BlockId, offset: usize) -> Position {
    Position::new(block, offset)
}

fn part(block: BlockId, from: usize, to: usize) -> Range {
    Range::new(at(block, from), at(block, to))
}

fn by(name: &str) -> Stamp {
    let time: Moment = "2026-12-01T09:30:00+08:00".parse().unwrap();
    Stamp::new(name, time)
}

fn track(doc: &mut Document) {
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
}

/// `甲乙丙丁` with 乙 taken out by 张三 and 新 put in by 李四 after it;
/// `二二` and `三三`, which are one as 张三 took the mark between them out;
/// and `四四`, all of it taken out.
fn changed() -> (Document, Vec<BlockId>) {
    let mut doc = kernova_markdown::import("甲乙丙丁\n\n二二\n\n三三\n\n四四\n\n五五\n").document;
    let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
    track(&mut doc);
    let mut edit = |who: &str, f: &dyn Fn(&mut Tx<'_>)| {
        doc.edit_by(Origin::User, by(who), |tx| {
            f(tx);
            Ok(())
        })
        .unwrap();
    };
    edit("李四", &|tx| {
        tx.insert_text(at(ids[0], 6), "新").unwrap();
    });
    edit("张三", &|tx| {
        tx.delete(part(ids[0], 3, 6)).unwrap();
        tx.delete(Range::new(at(ids[1], 6), at(ids[2], 0))).unwrap();
        tx.delete(Range::new(at(ids[3], 0), at(ids[4], 0))).unwrap();
    });
    (doc, ids)
}

fn call(doc: &Document, tool: &str, args: Value) -> Result<Prepared<Document>, String> {
    let open = Open::new(doc, Range::collapsed(doc.start()));
    prepare(tool, &args, &open).map_err(|error| error.message().to_owned())
}

fn read(doc: &Document, tool: &str, args: Value) -> Value {
    match call(doc, tool, args) {
        Ok(Prepared::Read(answer)) => answer,
        Ok(_) => panic!("{tool} should only read"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

/// Makes an edit as the window makes an agent's.
fn edit(doc: &mut Document, tool: &str, args: Value) -> Value {
    match call(doc, tool, args) {
        Ok(Prepared::Edit(edit)) => {
            let made = doc.edit_by(Origin::Mcp, by("AI 助手"), |tx| edit.apply(tx));
            made.unwrap().0
        }
        Ok(_) => panic!("{tool} should edit"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

fn texts(doc: &Document) -> Vec<String> {
    doc.paragraphs().map(|(_, p)| p.text()).collect()
}

/// The text as it is with the changes, and as it was before them.
fn views(doc: &Document) -> (Vec<String>, Vec<String>) {
    (
        texts(&doc.shown(View::Final)),
        texts(&doc.shown(View::Original)),
    )
}

const BEFORE: [&str; 5] = ["甲乙丙丁", "二二", "三三", "四四", "五五"];

#[test]
fn an_agent_reads_the_text_as_it_is_with_the_changes() {
    let (doc, ids) = changed();
    let answer = read(&doc, "read_paragraphs", json!({}));
    let paragraphs = answer["paragraphs"].as_array().unwrap();
    let texts: Vec<&str> = paragraphs
        .iter()
        .map(|p| p["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["甲新丙丁", "二二三三", "五五"]);
    let found = read(&doc, "search", json!({ "query": "新丙" }));
    assert_eq!(found["matches"][0]["id"], ids[0].to_string());
    assert_eq!(found["matches"][0]["offset"], 1);
    assert_eq!(read(&doc, "search", json!({ "query": "乙" }))["total"], 0);
    let overview = read(&doc, "get_document", json!({}));
    assert_eq!(overview["characters"], 10);
    let told = &overview["tracked_changes"];
    assert_eq!(
        (&told["tracking"], &told["count"]),
        (&json!(true), &json!(4))
    );
    assert_eq!(told["authors"], json!(["张三", "李四"]));
}

#[test]
fn what_is_selected_is_told_of_the_text_as_it_is() {
    let (doc, ids) = changed();
    // 乙新丙, of which 乙 is gone.
    let open = Open::new(&doc, part(ids[0], 3, 12));
    let Ok(Prepared::Read(answer)) = prepare("get_selection", &json!({}), &open) else {
        panic!("it reads");
    };
    assert_eq!(answer["text"], "新丙");
    // From a paragraph that is gone into the next.
    let open = Open::new(&doc, Range::new(at(ids[3], 3), at(ids[4], 3)));
    let Ok(Prepared::Read(answer)) = prepare("get_selection", &json!({}), &open) else {
        panic!("it reads");
    };
    assert_eq!(answer["text"], "五");
}

#[test]
fn an_agents_edits_are_tracked_under_its_name() {
    let (mut doc, ids) = changed();
    let (first, last) = (ids[0].to_string(), ids[4].to_string());
    let replace = json!({ "find": "新丙", "replace": "好" });
    edit(&mut doc, "replace_text", replace);
    // Text on both sides of a mark that is gone.
    edit(
        &mut doc,
        "replace_text",
        json!({ "find": "二三", "replace": "" }),
    );
    let added = json!({ "after": last, "markdown": "六六" });
    edit(&mut doc, "insert_paragraphs", added);
    edit(&mut doc, "delete_paragraphs", json!({ "ids": [last] }));
    let (now, before) = views(&doc);
    assert_eq!(now, ["甲好丁", "二三", "六六"]);
    assert_eq!(before, BEFORE);
    let bold = json!({ "id": first, "text": "甲好", "bold": true });
    edit(&mut doc, "format_text", bold);
    assert_eq!(views(&doc).1, BEFORE);
    let changes = doc.tracked_changes();
    let formatted: Vec<_> = changes
        .iter()
        .filter(|c| c.kind == TrackedKind::Formatted)
        .collect();
    assert!(
        formatted
            .iter()
            .all(|change| change.by.author.name() == "AI 助手")
    );
    let comment = json!({ "id": first, "text": "好丁", "comment": "？" });
    edit(&mut doc, "add_comment", comment);
    let told = read(&doc, "get_comments", json!({}));
    assert_eq!(told["comments"][0]["on"], "好丁");
}

#[test]
fn changes_are_listed_with_what_they_did() {
    let (mut doc, ids) = changed();
    doc.edit_by(Origin::User, by("李四"), |tx| {
        tx.format_text(part(ids[4], 0, 6), |props| props.font_size = Some(18.))?;
        tx.update_paragraph(ids[4], |paragraph| {
            paragraph.props.alignment = Some(Alignment::Center);
        })
    })
    .unwrap();
    let answer = read(&doc, "get_changes", json!({}));
    assert_eq!(answer["total"], 6);
    let changes = answer["changes"].as_array().unwrap();
    let one = &changes[0];
    assert_eq!(
        (&one["kind"], &one["text"]),
        (&json!("deleted"), &json!("乙"))
    );
    assert_eq!(
        (&one["author"], &one["offset"]),
        (&json!("张三"), &json!(1))
    );
    assert_eq!(one["paragraph"], ids[0].to_string());
    assert_eq!(changes[2]["paragraph_mark"], true, "{}", changes[2]);
    assert_eq!(changes[2]["paragraph"], ids[1].to_string());
    let kinds: Vec<&Value> = changes.iter().map(|change| &change["kind"]).collect();
    let formatted = kinds.iter().position(|kind| **kind == "formatted").unwrap();
    assert_eq!(changes[formatted]["was"], json!({ "font_size": null }));
    assert_eq!(changes[formatted]["now"], json!({ "font_size": 18.0 }));
    let paragraph = kinds
        .iter()
        .position(|kind| **kind == "paragraph_formatted");
    assert_eq!(
        changes[paragraph.unwrap()]["now"],
        json!({ "alignment": "center" })
    );
    let by_one = read(&doc, "get_changes", json!({ "author": "张三" }));
    assert_eq!(by_one["total"], 3);
}

#[test]
fn changes_are_accepted_and_rejected() {
    let (doc, _) = changed();
    let all = |accept: bool| {
        let mut doc = doc.clone();
        let answer = edit(
            &mut doc,
            "resolve_changes",
            json!({ "accept": accept, "all": true }),
        );
        assert_eq!(answer["left"], 0);
        assert!(!doc.has_tracked_changes());
        texts(&doc)
    };
    assert_eq!(all(true), ["甲新丙丁", "二二三三", "五五"]);
    assert_eq!(all(false), BEFORE);
    // Those of one person, and then one by one.
    let mut doc = doc;
    let rejected = json!({ "accept": false, "author": "张三" });
    let answer = edit(&mut doc, "resolve_changes", rejected);
    assert_eq!(
        (&answer["rejected"], &answer["left"]),
        (&json!(3), &json!(1))
    );
    assert_eq!(texts(&doc)[1..], BEFORE[1..]);
    let id = read(&doc, "get_changes", json!({}))["changes"][0]["id"].clone();
    edit(
        &mut doc,
        "resolve_changes",
        json!({ "accept": true, "ids": [id] }),
    );
    assert_eq!(texts(&doc)[0], "甲乙新丙丁");
    assert!(!doc.has_tracked_changes());
    let refused = |args: Value| call(&doc, "resolve_changes", args).err().unwrap();
    assert!(refused(json!({ "accept": true, "ids": [id] })).contains("no tracked change"));
    assert!(refused(json!({ "accept": true })).contains("one of"));
    assert!(refused(json!({ "accept": true, "all": true })).contains("no tracked changes"));
}

#[test]
fn changes_on_the_same_text_are_resolved_whichever_come_first() {
    let mut doc = kernova_markdown::import("甲丁\n").document;
    let id = doc.blocks()[0].id;
    track(&mut doc);
    for (who, what) in [("李四", Some("乙丙")), ("张三", None)] {
        doc.edit_by(Origin::User, by(who), |tx| match what {
            Some(text) => tx.insert_text(at(id, 3), text).map(|_| ()),
            None => tx.delete(part(id, 6, 9)).map(|_| ()),
        })
        .unwrap();
    }
    let listed = read(&doc, "get_changes", json!({}));
    let ids: Vec<&Value> = listed["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| &change["id"])
        .collect();
    let args = json!({ "accept": false, "ids": ids });
    edit(&mut doc, "resolve_changes", args);
    assert_eq!(texts(&doc), ["甲丁"]);
    assert!(!doc.has_tracked_changes());
}

#[test]
fn tracking_is_turned_on_for_what_follows() {
    let mut doc = kernova_markdown::import("原文\n").document;
    assert_eq!(
        edit(&mut doc, "track_changes", json!({ "on": true }))["tracking"],
        true
    );
    edit(
        &mut doc,
        "replace_text",
        json!({ "find": "原", "replace": "新" }),
    );
    assert_eq!(views(&doc), (vec!["新文".into()], vec!["原文".into()]));
    edit(&mut doc, "track_changes", json!({ "on": false }));
    assert!(!doc.settings().track_changes);
}
