//! What the assistant may do when only a part of the document was brought
//! along: every tool, tried on what is outside.

use super::part::{DocumentPart, OUTSIDE};
use super::*;
use crate::tools::{Prepared, Reach, prepare, tools_for};
use kernova_document::{
    Comment, Origin, PageEdge, PageKind, Paragraph, Position, SectionId, SectionStart, StoryId,
    StoryKind,
};

fn letter() -> Document {
    let markdown =
        "# 标题\n\n第一段\n\n第二段\n\n第三段\n\n| 甲 | 乙 |\n| --- | --- |\n| 丙 | 丁 |\n\n尾巴";
    let mut doc = kernova_markdown::import(markdown).document;
    doc.edit(Origin::User, |tx| {
        let header = vec![Paragraph::with_text("机密")];
        tx.add_page_story(SectionId::LAST, PageEdge::Header, PageKind::Usual, header)?;
        tx.add_story(StoryKind::Footnote, vec![Paragraph::with_text("脚注")])
            .map(drop)
    })
    .unwrap();
    doc
}

fn at(doc: &Document, text: &str) -> BlockId {
    doc.paragraphs()
        .find(|(_, paragraph)| paragraph.text() == text)
        .map(|(id, _)| id)
        .expect(text)
}

fn whole(doc: &Document, first: &str, last: &str) -> Range {
    Range::new(
        Position::new(at(doc, first), 0),
        Position::new(at(doc, last), last.len()),
    )
}

/// Runs a tool as the window does for the part.
fn run(
    doc: &mut Document,
    part: &mut DocumentPart,
    tool: &str,
    args: Value,
) -> Result<Value, String> {
    let excerpt = part.excerpt(doc).ok_or(super::part::GONE)?;
    let open = Open::new(&excerpt, Range::collapsed(excerpt.start()));
    let edit = match prepare(tool, &args, &open).map_err(|error| error.message().to_owned())? {
        Prepared::Read(answer) => return Ok(answer),
        Prepared::Edit(edit) => edit,
        _ => panic!("{tool}"),
    };
    let before = doc.clone();
    let mut outside = false;
    let answer = doc
        .edit(Origin::Ai, |tx| {
            let answer = edit.apply(tx)?;
            outside = !part.holds(&before, tx.doc());
            match outside {
                true => Err(EditError::Mismatch),
                false => Ok(answer),
            }
        })
        .map_err(|error| match outside {
            true => OUTSIDE.to_owned(),
            false => error.to_string(),
        })?;
    part.grow(&before, doc);
    Ok(answer.0)
}

#[test]
fn a_selection_is_the_paragraphs_it_touches() {
    let doc = letter();
    let texts = |selection| {
        let part = DocumentPart::selected(&doc, selection);
        doc.paragraphs()
            .filter(|(id, _)| part.contains(*id))
            .map(|(_, paragraph)| paragraph.text())
            .collect::<Vec<_>>()
    };
    let (one, two, three) = (at(&doc, "第一段"), at(&doc, "第二段"), at(&doc, "第三段"));
    let range = |from, to| Range::new(from, to);
    let word = range(Position::new(two, 0), Position::new(two, 3));
    assert_eq!(texts(word), ["第二段"]);
    // Drawn upwards, and with the start of the next line or the end of the
    // one before.
    let up = range(Position::new(three, 0), Position::new(one, 9));
    assert_eq!(texts(up), ["第二段"]);
    let caret = Range::collapsed(Position::new(two, 9));
    assert_eq!(texts(caret), ["第二段"]);
}

#[test]
fn nothing_outside_the_part_can_be_read() {
    let mut doc = letter();
    let mut part = DocumentPart::selected(&doc, whole(&doc, "第二段", "第二段"));
    let before = doc.clone();
    let reads = tools_for::<Document>()
        .filter(|tool| tool.reach() == Reach::OpenFile && tool.is_read())
        .map(Tool::name);
    for tool in reads {
        let args = match tool {
            "search" => json!({ "query": "段" }),
            "read_table" => json!({ "table": "t1" }),
            _ => json!({}),
        };
        let answer = match run(&mut doc, &mut part, tool, args) {
            Ok(answer) => answer.to_string(),
            Err(refusal) => refusal,
        };
        for other in ["标题", "第一段", "第三段", "甲", "尾巴", "机密", "批注"] {
            assert!(!answer.contains(other), "{tool}: {answer}");
        }
    }
    let first = at(&doc, "第一段").to_string();
    for (tool, args) in [
        ("read_paragraphs", json!({ "from": first })),
        ("replace_paragraph", json!({ "id": first, "markdown": "x" })),
        ("delete_paragraphs", json!({ "ids": [first] })),
        ("replace_text", json!({ "find": "第一段", "replace": "x" })),
    ] {
        assert!(run(&mut doc, &mut part, tool, args).is_err(), "{tool}");
    }
    assert_eq!(
        serde_json::to_string(&doc).unwrap(),
        serde_json::to_string(&before).unwrap()
    );
}

#[test]
fn an_edit_that_reaches_past_the_part_is_undone() {
    let mut doc = letter();
    let mut part = DocumentPart::selected(&doc, whole(&doc, "丙", "丙"));
    let before = serde_json::to_string(&doc).unwrap();
    let other = at(&doc, "丁").to_string();
    for (tool, args) in [
        ("set_page_setup", json!({ "orientation": "landscape" })),
        ("set_header_footer", json!({ "footer": "页脚" })),
        ("set_page_numbering", json!({ "first": 3 })),
        (
            "insert_paragraphs",
            json!({ "after": "start", "markdown": "开头" }),
        ),
        (
            "edit_table",
            json!({ "table": "t1", "action": "insert_rows", "at": 1 }),
        ),
        ("edit_table", json!({ "table": "t1", "action": "delete" })),
        (
            "replace_paragraph",
            json!({ "id": other, "markdown": "改了" }),
        ),
    ] {
        let refused = run(&mut doc, &mut part, tool, args.clone()).unwrap_err();
        assert_eq!(refused, OUTSIDE, "{tool} {args}");
        assert_eq!(serde_json::to_string(&doc).unwrap(), before, "{tool}");
    }
}

#[test]
fn a_part_does_not_change_which_section_the_rest_is_in() {
    let mut doc = letter();
    let second = at(&doc, "第二段");
    let start = Position::new(at(&doc, "第三段"), 0);
    doc.edit(Origin::User, |tx| {
        tx.insert_section_break(start, SectionStart::NextPage)
    })
    .unwrap();
    // The section ends with the second paragraph, which was brought along.
    let mut part = DocumentPart::selected(&doc, whole(&doc, "第二段", "第二段"));
    let id = second.to_string();
    let before = doc.clone();
    for (tool, args) in [
        ("insert_section_break", json!({ "before": id })),
        ("remove_section_break", json!({ "section": 1 })),
        (
            "set_page_setup",
            json!({ "section": 1, "orientation": "landscape" }),
        ),
    ] {
        run(&mut doc, &mut part, tool, args).unwrap_err();
        assert_eq!(doc, before, "{tool}");
    }
    // Its words can change, and it still ends the section.
    let args = json!({ "id": id, "markdown": "新的第二段" });
    run(&mut doc, &mut part, "replace_paragraph", args).unwrap();
    assert_eq!(doc.section_spans(), before.section_spans());
    assert!(doc.section_end(doc.section_spans()[0].id) == Some(second));
}

#[test]
fn the_part_grows_with_what_is_added_to_it() {
    let mut doc = letter();
    let mut part = DocumentPart::selected(&doc, whole(&doc, "第二段", "第二段"));
    let id = at(&doc, "第二段").to_string();
    run(
        &mut doc,
        &mut part,
        "replace_paragraph",
        json!({ "id": id, "markdown": "新的第二段\n\n又一段" }),
    )
    .unwrap();
    // Without a place: after the part, not at the end of the document.
    run(
        &mut doc,
        &mut part,
        "insert_paragraphs",
        json!({ "markdown": "再一段" }),
    )
    .unwrap();
    let added = at(&doc, "又一段").to_string();
    run(
        &mut doc,
        &mut part,
        "delete_paragraphs",
        json!({ "ids": [added] }),
    )
    .unwrap();
    let texts: Vec<String> = doc.paragraphs().map(|(_, p)| p.text()).collect();
    assert_eq!(
        texts[..5],
        ["标题", "第一段", "新的第二段", "再一段", "第三段"]
    );
    assert_eq!(part.count(&doc), 2);
}

#[test]
fn an_edit_of_a_text_beside_the_body_reaches_past_the_part() {
    let doc = letter();
    let part = DocumentPart::selected(&doc, whole(&doc, "第二段", "第二段"));
    let (note, _) = doc.stories().next().unwrap();
    let words = Position::new(doc.story(note).unwrap()[0].id, 0);
    let mut typed = doc.clone();
    typed
        .edit(Origin::Ai, |tx| tx.insert_text(words, "改"))
        .unwrap();
    assert!(!part.holds(&doc, &typed));
    let mut removed = doc.clone();
    removed
        .edit(Origin::Ai, |tx| tx.remove_story(note))
        .unwrap();
    assert!(!part.holds(&doc, &removed));
    assert!(part.holds(&doc, &doc.clone()));
}

/// A comment on some of the letter, with a reply.
fn comment_on(doc: &mut Document, on: Range, says: &str) -> StoryId {
    let said = |text: &str| vec![Paragraph::with_text(text)];
    let (id, _) = doc
        .edit(Origin::User, |tx| {
            let id = tx.add_comment(on, Comment::default(), said(says))?;
            tx.reply_to_comment(id, Comment::default(), said("好"))?;
            Ok(id)
        })
        .unwrap();
    id
}

#[test]
fn comments_on_the_part_are_of_it_and_the_others_stay() {
    let mut doc = letter();
    let second = whole(&doc, "第二段", "第二段");
    let both = whole(&doc, "第二段", "第三段");
    let first = whole(&doc, "第一段", "第一段");
    let on_it = comment_on(&mut doc, second, "这句删掉");
    let across = comment_on(&mut doc, both, "两段合成一段");
    let beside = comment_on(&mut doc, first, "别动这句");
    let mut part = DocumentPart::selected(&doc, second);

    // Those on it alone are read with it, and no other.
    let read = run(&mut doc, &mut part, "get_comments", json!({})).unwrap();
    let list = read["comments"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{read}");
    assert_eq!(list[0]["comment"], "这句删掉");
    assert_eq!(list[0]["replies"][0]["comment"], "好");
    let paragraphs = run(&mut doc, &mut part, "read_paragraphs", json!({})).unwrap();
    let named = &paragraphs["paragraphs"][0]["comments"];
    assert_eq!(*named, json!([on_it.to_string()]));

    // It can be answered, resolved and commented on.
    let edits = [
        (
            "add_comment",
            json!({ "reply_to": on_it.to_string(), "comment": "改了" }),
        ),
        (
            "update_comment",
            json!({ "id": on_it.to_string(), "resolved": true }),
        ),
        (
            "add_comment",
            json!({ "id": at(&doc, "第二段").to_string(), "comment": "再看看" }),
        ),
    ];
    for (tool, args) in edits {
        run(&mut doc, &mut part, tool, args).unwrap();
    }
    assert!(doc.comment(on_it).unwrap().done);
    assert_eq!(doc.comments().len(), 8);
    for other in [across, beside] {
        let id = other.to_string();
        for (tool, args) in [
            ("add_comment", json!({ "reply_to": id, "comment": "好" })),
            ("update_comment", json!({ "id": id, "resolved": true })),
            ("delete_comment", json!({ "id": id })),
        ] {
            run(&mut doc, &mut part, tool, args).unwrap_err();
        }
    }
    let first = at(&doc, "第一段").to_string();
    let args = json!({ "id": first, "comment": "这里" });
    run(&mut doc, &mut part, "add_comment", args).unwrap_err();
    assert_eq!(doc.comments().len(), 8);

    // Whatever a tool meant to do.
    let check = |change: &dyn Fn(&mut Tx<'_>) -> Result<(), EditError>| {
        let mut after = doc.clone();
        after.edit(Origin::Ai, |tx| change(tx)).unwrap();
        part.holds(&doc, &after)
    };
    assert!(check(&|tx| tx.remove_comment(on_it)));
    let reply = |to| {
        move |tx: &mut Tx<'_>| {
            let said = vec![Paragraph::with_text("好")];
            tx.reply_to_comment(to, Comment::default(), said).map(drop)
        }
    };
    assert!(check(&reply(on_it)));
    for other in [across, beside] {
        assert!(!check(&|tx| tx.remove_comment(other)));
        assert!(!check(
            &|tx| tx.update_comment(other, |comment| comment.done = true)
        ));
        assert!(!check(&|tx| tx.rewrite_story(other, "改")));
        assert!(!check(&reply(other)));
    }

    let second = at(&doc, "第二段").to_string();
    let args = json!({ "id": second, "markdown": "第二段，改过" });
    run(&mut doc, &mut part, "replace_paragraph", args).unwrap();
    assert_eq!(doc.comments().len(), 8);

    // Removed to nothing it would leave the part empty, so with one more.
    let args = json!({ "after": second, "markdown": "新的一段" });
    run(&mut doc, &mut part, "insert_paragraphs", args).unwrap();
    let args = json!({ "ids": [second] });
    run(&mut doc, &mut part, "delete_paragraphs", args).unwrap();
    assert!(doc.comment(on_it).is_none());
    assert!(doc.comment(across).is_some() && doc.comment(beside).is_some());
    assert_eq!(doc.comments().len(), 4);
}
