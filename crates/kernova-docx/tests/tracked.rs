//! Tracked changes to and from Word files.

mod common;

use common::{Docx, part, with_parts};
use kernova_document::{
    Alignment, BlockId, Document, Moment, MoveId, Origin, Paragraph, Position, Range, RunProps,
    Settings, Stamp, StyleId, TrackedChange, TrackedKind, View,
};

fn docx(body: &str) -> Vec<u8> {
    let docx = Docx {
        body,
        styles: None,
        numbering: None,
        extra_rels: "",
        core: None,
    };
    docx.build()
}

fn read(bytes: &[u8]) -> Document {
    let imported = kernova_docx::import(bytes).unwrap();
    assert_eq!(imported.warnings, [""; 0]);
    imported.document
}

/// Who made a change and when, as Word writes it.
fn by(author: &str) -> String {
    format!(r#"w:id="7" w:author="{author}" w:date="2026-12-01T09:30:00Z""#)
}

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn gone(text: &str) -> String {
    format!("<w:r><w:delText>{text}</w:delText></w:r>")
}

/// Each change as `kind author: the text it is on`.
fn changes(doc: &Document) -> Vec<String> {
    let said = |change: TrackedChange| {
        let on = doc.copy_fragment(change.range).unwrap();
        let on: Vec<String> = on.iter().map(Paragraph::text).collect();
        format!("{:?} {}: {}", change.kind, change.by.author, on.join("|"))
    };
    doc.tracked_changes().into_iter().map(said).collect()
}

fn text(doc: &Document) -> Vec<String> {
    doc.paragraphs().map(|(_, p)| p.text()).collect()
}

#[test]
fn text_put_in_and_taken_out_is_read() {
    let (z, l) = (by("张三"), by("李四"));
    let body = format!(
        "<w:p>{}<w:ins {z}>{}</w:ins><w:del {l}>{}</w:del>\
         <w:ins {z}>{}<w:del {l}>{}</w:del></w:ins></w:p>",
        run("原文"),
        run("新的"),
        gone("旧的"),
        run("留下"),
        gone("又删"),
    );
    let doc = read(&docx(&body));
    assert_eq!(text(&doc), ["原文新的旧的留下又删"]);
    assert_eq!(
        changes(&doc),
        [
            "Inserted 张三: 新的",
            "Deleted 李四: 旧的",
            "Inserted 张三: 留下又删",
            "Deleted 李四: 又删",
        ]
    );
    assert_eq!(text(&doc.shown(View::Final)), ["原文新的留下"]);
    assert_eq!(text(&doc.shown(View::Original)), ["原文旧的"]);
    let change = &doc.tracked_changes()[0];
    let at: Moment = "2026-12-01T09:30:00".parse().unwrap();
    assert_eq!(change.by.at, Some(at));
}

#[test]
fn marks_that_end_paragraphs_are_read() {
    let z = by("张三");
    let body = format!(
        "<w:p><w:pPr><w:rPr><w:ins {z}/></w:rPr></w:pPr>{}</w:p>\
         <w:p><w:pPr><w:rPr><w:del {z}/></w:rPr></w:pPr>{}</w:p><w:p>{}</w:p>",
        run("一"),
        run("二"),
        run("三"),
    );
    let doc = read(&docx(&body));
    assert_eq!(text(&doc.shown(View::Final)), ["一", "二三"]);
    assert_eq!(text(&doc.shown(View::Original)), ["一二", "三"]);
}

#[test]
fn what_was_formatted_before_is_read() {
    let z = by("张三");
    let body = format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange {z}><w:pPr><w:keepNext/></w:pPr></w:pPrChange></w:pPr>
        <w:r><w:rPr><w:b/><w:rPrChange {z}><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t>字</w:t></w:r></w:p>"#
    );
    let doc = read(&docx(&body));
    let kinds: Vec<TrackedKind> = doc.tracked_changes().iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [TrackedKind::Formatted, TrackedKind::ParagraphFormatted]
    );
    let look = |doc: &Document| {
        let (_, p) = doc.paragraphs().next().unwrap();
        let run = &p.runs[0].props;
        (
            p.props.alignment,
            p.props.keep_with_next,
            run.bold,
            run.italic,
        )
    };
    let final_look = (Some(Alignment::Center), None, Some(true), None);
    assert_eq!(look(&doc.shown(View::Final)), final_look);
    let original = (None, Some(true), None, Some(true));
    assert_eq!(look(&doc.shown(View::Original)), original);
}

#[test]
fn moved_text_keeps_its_two_ends() {
    let z = by("张三");
    let body = format!(
        r#"<w:p><w:moveFromRangeStart {z} w:name="move1"/><w:moveFrom {z}>{}</w:moveFrom><w:moveFromRangeEnd w:id="7"/>{}</w:p>
        <w:p><w:moveToRangeStart w:id="8" w:name="move1"/><w:moveTo {z}>{}</w:moveTo></w:p><w:moveToRangeEnd w:id="8"/>
        <w:p><w:moveTo {z}>{}</w:moveTo></w:p>"#,
        run("这句").replace("w:t>", "w:delText>"),
        run("别的"),
        run("这句"),
        run("没有范围"),
    );
    let doc = read(&docx(&body));
    let moved = |doc: &Document| -> Vec<[Option<MoveId>; 2]> {
        let paragraphs = doc.paragraphs();
        let runs = paragraphs.flat_map(|(_, p)| p.runs.clone());
        runs.map(|run| {
            let id = |edit: Option<&kernova_document::TrackedEdit>| edit.and_then(|e| e.moved);
            [id(run.props.deleted()), id(run.props.inserted())]
        })
        .collect()
    };
    let one = Some(MoveId(1));
    let expected = [[one, None], [None, None], [None, one], [None, None]];
    assert_eq!(moved(&doc), expected);
    let file = docx(&body);
    assert!(kernova_docx::export(&doc).unwrap() == file);

    // On its own, not in the file it came from.
    let mut doc = doc;
    doc.set_source(None);
    let bytes = kernova_docx::export(&doc).unwrap();
    assert_eq!(moved(&read(&bytes)), expected);
    let xml = part(&bytes, "word/document.xml").unwrap();
    for (name, count) in [
        ("<w:moveFromRangeStart ", 1),
        ("<w:moveFromRangeEnd ", 1),
        ("<w:moveToRangeStart ", 1),
        ("<w:moveToRangeEnd ", 1),
        ("w:name=\"move1\"", 2),
        ("<w:ins ", 1),
    ] {
        assert_eq!(xml.matches(name).count(), count, "{name} in {xml}");
    }
}

#[test]
fn fields_and_links_taken_out_are_still_there() {
    let z = by("张三");
    let body = format!(
        r#"<w:p><w:del {z}><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:delInstrText> PAGE </w:delInstrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:del>
        <w:hyperlink w:anchor="a"><w:ins {z}>{}</w:ins></w:hyperlink></w:p>"#,
        gone("3"),
        run("链接"),
    );
    let doc = read(&docx(&body));
    let again = read(&kernova_docx::export(&doc).unwrap());
    for doc in [&doc, &again] {
        let (_, p) = doc.paragraphs().next().unwrap();
        assert!(p.runs[0].props.field.is_some() && p.runs[0].props.deleted().is_some());
        assert_eq!(p.runs[1].props.link.as_deref(), Some("#a"));
        assert!(p.runs[1].props.inserted().is_some());
    }
}

#[test]
fn the_settings_go_there_and_back() {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("字"));
    builder.settings = Settings {
        track_changes: true,
        remove_personal_information: true,
        ..Settings::default()
    };
    let mut doc = builder.build();
    let first = doc.start();
    doc.edit_by(Origin::User, stamp(0), |tx| tx.insert_text(first, "新"))
        .unwrap();
    let bytes = kernova_docx::export(&doc).unwrap();
    let again = read(&bytes);
    assert_eq!(again.settings(), doc.settings());
    // The names stay out of the file.
    let xml = part(&bytes, "word/document.xml").unwrap();
    assert!(xml.contains("w:author=\"作者\"") && !xml.contains("张三"));
    assert!(!xml.contains("w:date="));
}

#[test]
fn a_file_without_changes_is_written_as_ever() {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("字"));
    let bytes = kernova_docx::export(&builder.build()).unwrap();
    let xml = part(&bytes, "word/document.xml").unwrap();
    assert!(!xml.contains("w16du") && !xml.contains("w:ins"));
    let settings = part(&bytes, "word/settings.xml").unwrap();
    assert!(!settings.contains("trackRevisions"));
}

#[test]
fn changes_to_what_a_comment_says_are_made() {
    let z = by("张三");
    let rel = r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/>"#;
    let body = format!(
        r#"<w:p><w:commentRangeStart w:id="0"/>{}<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r></w:p>"#,
        run("字")
    );
    let docx = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: rel,
        core: None,
    };
    let comments = format!(
        r#"<w:comments xmlns:w="{}"><w:comment {}><w:p>{}<w:del {z}>{}</w:del><w:ins {z}>{}</w:ins></w:p></w:comment></w:comments>"#,
        common::W,
        z.replace("w:id=\"7\"", "w:id=\"0\""),
        run("意见"),
        gone("旧"),
        run("新"),
    );
    let bytes = with_parts(&docx.build(), &[("word/comments.xml", comments.as_bytes())]);
    let imported = kernova_docx::import(&bytes).unwrap();
    let doc = imported.document;
    let thread = doc.comment_threads().remove(0);
    let blocks = doc.story(thread.id).unwrap();
    let said: Vec<String> = (blocks.iter())
        .filter_map(|block| Some(block.as_paragraph()?.text()))
        .collect();
    assert_eq!(said, ["意见新"]);
    assert!(!doc.has_tracked_changes());
}

fn stamp(who: usize) -> Stamp {
    let authors = ["张三", "李四", "AI 助手"];
    let at = [
        "2026-12-01T09:30:00+08:00",
        "2026-12-01T10:00:00+08:00",
        "2026-12-02T08:15:00",
    ];
    Stamp::new(authors[who % 3], at[who % 3].parse().unwrap())
}

/// Numbers that are the same each time.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

#[test]
fn whatever_was_tracked_comes_back_from_a_file() {
    'seeds: for seed in 0..60 {
        let mut numbers = Numbers(seed);
        let mut builder = Document::builder();
        for line in 0..4 {
            builder.push(Paragraph::with_text(format!("第{line}段有一些文字")));
        }
        let mut doc = builder.build();
        for _ in 0..12 {
            let blocks: Vec<(BlockId, String)> =
                doc.paragraphs().map(|(id, p)| (id, p.text())).collect();
            let mut place = || {
                let (id, text) = &blocks[numbers.below(blocks.len())];
                let mut offsets: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
                offsets.push(text.len());
                Position::new(*id, offsets[numbers.below(offsets.len())])
            };
            let (a, b) = (place(), place());
            let who = stamp(numbers.below(3));
            let kind = numbers.below(6);
            let result = doc.edit_tracked(Origin::User, who, |tx| match kind {
                0 => tx.insert_text(a, "加的").map(drop),
                1 | 2 => tx.delete(Range::new(a, b)).map(drop),
                3 => tx.split_block(a).map(drop),
                4 => tx.format_text(Range::new(a, b), |props: &mut RunProps| {
                    props.bold = Some(props.bold != Some(true));
                }),
                _ => tx.update_paragraph(a.block, |paragraph| {
                    paragraph.props.alignment = Some(Alignment::Center);
                    paragraph.style = StyleId::heading(1);
                }),
            });
            result.unwrap();
        }
        // Text one put in, another formatted and the first formatted back:
        // nothing is changed, and the file does not say so.
        for (_, paragraph) in doc.paragraphs() {
            let mut runs = paragraph.runs.iter().map(|run| &run.props);
            if runs.any(|props| {
                props
                    .formatted()
                    .is_some_and(|was| was.props == props.formatting())
            }) {
                continue 'seeds;
            }
        }
        let again = read(&kernova_docx::export(&doc).unwrap());
        let all = |doc: &Document| -> Vec<Paragraph> {
            doc.paragraphs().map(|(_, p)| p.clone()).collect()
        };
        assert_eq!(all(&again), all(&doc), "seed {seed}");
        for view in [View::Final, View::Original] {
            assert_eq!(
                all(&again.shown(view)),
                all(&doc.shown(view)),
                "seed {seed}"
            );
        }
    }
}
