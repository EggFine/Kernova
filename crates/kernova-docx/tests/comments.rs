//! Comments to and from Word files.

mod common;

use common::{Docx, W, part, unzip, with_parts};
use kernova_document::{
    CellRef, Comment, Document, Moment, Paragraph, Position, Range, Run, RunProps, Stamp, StoryId,
    StyleId, TableDef,
};

const RELS: &str = r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/><Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/><Relationship Id="rId10" Type="http://schemas.microsoft.com/office/2016/09/relationships/commentsIds" Target="commentsIds.xml"/><Relationship Id="rId11" Type="http://schemas.microsoft.com/office/2018/08/relationships/commentsExtensible" Target="commentsExtensible.xml"/>"#;

const NAMES: &str = r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w16du="http://schemas.microsoft.com/office/word/2023/wordml/word16du""#;

/// A file with a body and comments, as Word writes them.
fn docx(body: &str, comments: &str) -> Vec<u8> {
    let docx = Docx {
        body,
        styles: None,
        numbering: None,
        extra_rels: RELS,
        core: None,
    };
    let comments = format!(r#"<w:comments xmlns:w="{W}" {NAMES}>{comments}</w:comments>"#);
    with_parts(&docx.build(), &[("word/comments.xml", comments.as_bytes())])
}

/// One comment, whose only paragraph is `paragraph`.
fn comment(id: usize, author: &str, paragraph: &str, text: &str) -> String {
    format!(
        r#"<w:comment w:id="{id}" w:author="{author}" w:date="2026-12-01T09:30:00Z" w:initials="x"><w:p w14:paraId="{paragraph}"><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:annotationRef/></w:r><w:r><w:t>{text}</w:t></w:r></w:p></w:comment>"#
    )
}

/// Each thread as `text it is on: author says; author replies`.
fn threads(doc: &Document) -> Vec<String> {
    let says = |id: StoryId| {
        let blocks = doc.story(id).unwrap();
        let texts = blocks.iter().filter_map(|block| block.as_paragraph());
        let texts: Vec<String> = texts.map(Paragraph::text).collect();
        let author = doc.comment(id).unwrap().by.author.clone();
        format!("{author} {}", texts.join("|"))
    };
    let threads = doc.comment_threads().into_iter().map(|thread| {
        let on = doc.copy_fragment(thread.on).unwrap();
        let on: Vec<String> = on.iter().map(Paragraph::text).collect();
        let done = if doc.comment(thread.id).unwrap().done {
            " (done)"
        } else {
            ""
        };
        let said: Vec<String> = thread.comments().map(says).collect();
        format!("{}: {}{done}", on.join("|"), said.join("; "))
    });
    threads.collect()
}

fn read(bytes: &[u8]) -> Document {
    let imported = kernova_docx::import(bytes).unwrap();
    assert_eq!(imported.warnings, [""; 0]);
    imported.document
}

fn start(id: usize) -> String {
    format!(r#"<w:commentRangeStart w:id="{id}"/>"#)
}

fn end(id: usize) -> String {
    format!(
        r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{id}"/></w:r>"#
    )
}

fn text(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

#[test]
fn threads_are_read_with_their_replies() {
    let (s, e, t) = (start, end, text);
    let body = format!(
        "<w:p>{}{}{}{}{}{}{}</w:p>",
        t("开头"),
        s(0),
        s(1),
        t("中间"),
        e(0),
        e(1),
        t("结尾")
    );
    let comments = [
        comment(0, "张三", "0000000A", "这里不对"),
        comment(1, "李四", "0000000B", "改好了"),
    ];
    let bytes = docx(&body, &comments.concat());
    // Without the parts that say so, it is not known to be a reply.
    let doc = read(&bytes);
    assert_eq!(threads(&doc), ["中间: 张三 这里不对", "中间: 李四 改好了"]);

    let extended = r#"<w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:commentEx w15:paraId="0000000A" w15:done="1"/><w15:commentEx w15:paraId="0000000b" w15:paraIdParent="0000000A" w15:done="0"/></w15:commentsEx>"#;
    let ids = r#"<w16cid:commentsIds xmlns:w16cid="http://schemas.microsoft.com/office/word/2016/wordml/cid"><w16cid:commentId w16cid:paraId="0000000A" w16cid:durableId="11111111"/><w16cid:commentId w16cid:paraId="0000000B" w16cid:durableId="22222222"/></w16cid:commentsIds>"#;
    let extensible = r#"<w16cex:commentsExtensible xmlns:w16cex="http://schemas.microsoft.com/office/word/2018/wordml/cex"><w16cex:commentExtensible w16cex:durableId="11111111" w16cex:dateUtc="2026-12-01T01:30:00Z"/></w16cex:commentsExtensible>"#;
    let bytes = with_parts(
        &bytes,
        &[
            ("word/commentsExtended.xml", extended.as_bytes()),
            ("word/commentsIds.xml", ids.as_bytes()),
            ("word/commentsExtensible.xml", extensible.as_bytes()),
        ],
    );
    let doc = read(&bytes);
    assert_eq!(threads(&doc), ["中间: 张三 这里不对; 李四 改好了 (done)"]);
    let thread = doc.comment_threads().remove(0);
    let first = doc.comment(thread.id).unwrap();
    let at = |id: StoryId| doc.comment(id).unwrap().by.at.unwrap().to_string();
    assert_eq!(first.initials, "x");
    assert_eq!(at(thread.id), "2026-12-01T09:30:00+08:00");
    assert_eq!(at(thread.replies[0]), "2026-12-01T09:30:00");
}

#[test]
fn a_comment_is_found_wherever_its_marks_are() {
    let (s, e, t) = (start, end, text);
    let p = |content: String| format!("<w:p>{content}</w:p>");
    let cell = |content: String| format!("<w:tc>{content}</w:tc>");
    let said = |ids: std::ops::Range<usize>| -> String {
        ids.map(|id| comment(id, "a", &format!("000000{:02X}", id + 16), &format!("{id}")))
            .collect()
    };
    let read = |body: &str, ids: std::ops::Range<usize>| {
        let imported = kernova_docx::import(&docx(body, &said(ids))).unwrap();
        threads(&imported.document)
    };
    // Over paragraphs, and between them.
    let body = [
        p(t("一") + &s(0) + &t("二")),
        s(1),
        p(t("三") + &e(0)),
        r#"<w:commentRangeEnd w:id="1"/>"#.into(),
        p(t("四")),
    ];
    assert_eq!(read(&body.concat(), 0..2), ["二|三: a 0", "三: a 1"]);
    // At a point: on the character before, or after, or on the paragraph.
    let reference = r#"<w:r><w:commentReference w:id="0"/></w:r>"#.to_owned();
    assert_eq!(
        read(&p(t("一二") + &reference + &t("三")), 0..1),
        ["二: a 0"]
    );
    assert_eq!(read(&p(reference.clone() + &t("一二")), 0..1), ["一: a 0"]);
    assert_eq!(
        read(&p(t("一") + &s(0) + &e(0) + &t("二")), 0..1),
        ["一: a 0"]
    );
    let body = p(t("一")) + &p(s(0) + &e(0)) + &p(t("二"));
    assert_eq!(read(&body, 0..1), [": a 0"]);
    // One whose range never ends is at a point too.
    let body = p(t("一") + &s(0) + &t("二")) + &p(t("三"));
    assert_eq!(read(&body, 0..1), ["一: a 0"]);
    // In links, content controls and revisions.
    let body = p(format!(
        r#"<w:hyperlink w:anchor="x">{}{}</w:hyperlink><w:ins w:id="7" w:author="b">{}{}</w:ins><w:del w:id="8" w:author="b">{}<w:r><w:delText>没了</w:delText></w:r></w:del>{}{}"#,
        s(0),
        t("一"),
        t("二"),
        e(0),
        s(1),
        t("三"),
        e(1)
    ));
    assert_eq!(read(&body, 0..2), ["一二: a 0", "没了三: a 1"]);
    // Between the cells of a table, and in cells a merge covers.
    let covered = r#"<w:tc><w:tcPr><w:vMerge/></w:tcPr>"#.to_owned();
    let body = format!(
        r#"<w:tbl><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr>{}</w:tc>{}{}</w:tr><w:tr>{covered}{}</w:tc>{}{}</w:tr></w:tbl>{}"#,
        p(t("一")),
        s(0),
        cell(p(t("二"))),
        p(e(0) + &s(1)),
        cell(p(t("三"))),
        r#"<w:commentRangeEnd w:id="1"/>"#,
        p(t("四")),
    );
    assert_eq!(read(&body, 0..2), ["二: a 0", "三: a 1"]);
    // What the body does not name is not there.
    assert_eq!(read(&p(t("一")), 0..3), [""; 0]);
}

#[test]
fn broken_comments_leave_the_text() {
    let body = format!("<w:p>{}{}{}</w:p>", start(0), text("一"), end(0));
    let whole = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: RELS,
        core: None,
    };
    let imported = kernova_docx::import(&whole.build()).unwrap();
    assert_eq!(imported.document.plain_text(), "一");
    assert!(imported.document.comments().is_empty());
    let bytes = with_parts(&whole.build(), &[("word/comments.xml", b"<w:comments")]);
    let imported = kernova_docx::import(&bytes).unwrap();
    assert_eq!(imported.document.plain_text(), "一");
    assert_eq!(imported.warnings, ["无法读取批注，先不显示。"]);

    // Replies that reply to one another, and to one that is not there.
    let extended = r#"<w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w15:commentEx w15:paraId="0000000A" w15:paraIdParent="0000000B"/><w15:commentEx w15:paraId="0000000B" w15:paraIdParent="0000000A"/></w15:commentsEx>"#;
    let comments = comment(0, "a", "0000000A", "x") + &comment(1, "b", "0000000B", "y");
    let bytes = with_parts(
        &docx(&body, &comments),
        &[("word/commentsExtended.xml", extended.as_bytes())],
    );
    assert_eq!(threads(&read(&bytes)), ["一: a x; b y"]);
}

fn said(author: &str, at: &str) -> Comment {
    let at: Moment = at.parse().unwrap();
    Comment::new(Stamp::new(author, at))
}

/// A document with threads on text, across paragraphs and a table, on a link
/// and on a paragraph without text.
fn commented() -> Document {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("第一段有些文字。"));
    let link = RunProps {
        link: Some("https://example.com/".into()),
        ..RunProps::default()
    };
    let linked = Paragraph::with_text("看").with_run(Run::styled("这个链接", link));
    builder.push(linked);
    let table = builder.add_table(TableDef::new(1, 2, 100.0));
    for column in 0..2 {
        let mut paragraph = Paragraph::with_text(format!("格子{column}"));
        paragraph.cell = Some(CellRef {
            table,
            row: 0,
            column,
        });
        builder.push(paragraph);
    }
    builder.push(Paragraph::new());
    builder.push(Paragraph::with_text("最后"));
    let mut doc = builder.build();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    let at = |block: usize, offset: usize| Position::new(blocks[block], offset);
    let (_, tx) = doc
        .edit(kernova_document::Origin::User, |tx| {
            let style = StyleId::COMMENT_TEXT;
            let text = |text: &str| Paragraph {
                style: style.clone(),
                ..Paragraph::with_text(text)
            };
            let first = tx.add_comment(
                Range::new(at(0, 0), at(0, 9)),
                said("张三", "2026-12-01T09:30:00+08:00"),
                vec![text("第一条"), text("还有一段")],
            )?;
            tx.reply_to_comment(first, said("李四", "2026-12-01T10:00:00+08:00"), {
                vec![text("好的")]
            })?;
            tx.reply_to_comment(first, said("张三", "2026-12-01T10:05:00+08:00"), {
                vec![text("谢谢")]
            })?;
            tx.update_comment(first, |comment| comment.done = true)?;
            tx.add_comment(
                Range::new(at(0, 6), at(1, 9)),
                said("Ann Lee", "2026-12-02T09:30:00"),
                vec![text("overlaps")],
            )?;
            tx.add_comment(
                Range::new(at(2, 0), at(3, 3)),
                Comment::default(),
                vec![text("没有名字")],
            )?;
            tx.add_comment(
                Range::new(at(4, 0), at(4, 0)),
                said("a<b>&\"c\"", "2026-12-02T09:30:00Z"),
                vec![text("空段")],
            )
        })
        .unwrap();
    drop(tx);
    doc
}

#[test]
fn comments_come_back_as_they_were() {
    let doc = commented();
    let bytes = kernova_docx::export(&doc).unwrap();
    let back = read(&bytes);
    assert_eq!(threads(&back), threads(&doc));
    let of = |doc: &Document| -> Vec<(Comment, Vec<Paragraph>)> {
        let threads = doc.comment_threads();
        let all = threads.iter().flat_map(|thread| thread.comments());
        all.map(|id| {
            let comment = Comment {
                reply_to: None,
                ..doc.comment(id).unwrap().clone()
            };
            let blocks = doc.story(id).unwrap().iter();
            let paragraphs = blocks.filter_map(|block| block.as_paragraph().cloned());
            (comment, paragraphs.collect())
        })
        .collect()
    };
    assert_eq!(of(&back), of(&doc));
    assert_eq!(back.plain_text(), doc.plain_text());
    assert_eq!(
        back.styles().get(&StyleId::COMMENT_TEXT),
        doc.styles().get(&StyleId::COMMENT_TEXT)
    );
    // Saving again changes nothing.
    let again = kernova_docx::export(&back).unwrap();
    assert_eq!(
        part(&again, "word/document.xml"),
        part(&bytes, "word/document.xml")
    );
}

#[test]
fn the_parts_are_as_word_writes_them() {
    let bytes = kernova_docx::export(&commented()).unwrap();
    for (name, xml) in unzip(&bytes) {
        common::assert_well_formed(&name, &xml);
    }
    let types = part(&bytes, "[Content_Types].xml").unwrap();
    let rels = part(&bytes, "word/_rels/document.xml.rels").unwrap();
    for name in [
        "comments",
        "commentsExtended",
        "commentsIds",
        "commentsExtensible",
        "people",
    ] {
        assert!(
            part(&bytes, &format!("word/{name}.xml")).is_some(),
            "{name}"
        );
        assert!(
            types.contains(&format!("wordprocessingml.{name}+xml")),
            "{name}"
        );
        assert!(rels.contains(&format!("Target=\"{name}.xml\"")), "{name}");
    }
    let body = part(&bytes, "word/document.xml").unwrap();
    assert!(body.contains(
        "<w:p><w:commentRangeStart w:id=\"0\"/><w:commentRangeStart w:id=\"1\"/>\
         <w:commentRangeStart w:id=\"2\"/><w:r><w:t xml:space=\"preserve\">第一</w:t></w:r>\
         <w:commentRangeStart w:id=\"3\"/>"
    ));
    assert!(body.contains(
        "<w:commentRangeEnd w:id=\"2\"/><w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr>\
         <w:commentReference w:id=\"2\"/></w:r>"
    ));
    let comments = part(&bytes, "word/comments.xml").unwrap();
    assert!(comments.contains(
        "<w:comment w:id=\"0\" w:author=\"张三\" w:date=\"2026-12-01T09:30:00Z\" \
         w:initials=\"张三\" w16du:dateUtc=\"2026-12-01T01:30:00Z\">"
    ));
    assert_eq!(comments.matches("<w:annotationRef/>").count(), 6);
    let extended = part(&bytes, "word/commentsExtended.xml").unwrap();
    assert_eq!(extended.matches("w15:paraIdParent").count(), 2);
    assert_eq!(extended.matches("w15:done=\"1\"").count(), 3);
    let people = part(&bytes, "word/people.xml").unwrap();
    assert_eq!(people.matches("<w15:person ").count(), 4);
    let styles = part(&bytes, "word/styles.xml").unwrap();
    assert!(styles.contains("<w:name w:val=\"annotation reference\"/>"));
    assert!(styles.contains("<w:name w:val=\"annotation text\"/>"));

    // Without comments there is nothing of them.
    let bytes = kernova_docx::export(&Document::new()).unwrap();
    assert!(part(&bytes, "word/comments.xml").is_none());
    let styles = part(&bytes, "word/styles.xml").unwrap();
    assert!(!styles.contains("annotation"));
}
