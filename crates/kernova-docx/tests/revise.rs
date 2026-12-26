//! Tracked changes in the file a document came from: what is accepted,
//! rejected or changed is all that is written anew.

mod common;

use common::{Docx, part};
use kernova_document::{
    Comment, Document, Origin, PageEdge, PageKind, Paragraph, Position, Range, Stamp, StyleId,
    TrackedKind,
};
use kernova_docx::{export, import};

fn docx(body: &str, styles: Option<&str>) -> Vec<u8> {
    let docx = Docx {
        body,
        styles,
        numbering: None,
        extra_rels: "",
        core: None,
    };
    docx.build()
}

fn stamp() -> Stamp {
    Stamp::new("李四", "2026-12-01T10:00:00+08:00".parse().unwrap())
}

fn body(doc: &Document) -> String {
    part(&export(doc).unwrap(), "word/document.xml").unwrap()
}

/// Each change as its kind, who made it and what it is on.
fn changes(doc: &Document) -> Vec<(TrackedKind, String, String)> {
    let all = doc.tracked_changes().into_iter();
    all.map(|change| {
        let (start, end) = (change.range.start, change.range.end);
        let text = doc.paragraph(start.block).unwrap().text();
        let text = match start.block == end.block {
            true => text[start.offset..end.offset].to_owned(),
            false => text[start.offset..].to_owned(),
        };
        (change.kind, change.by.author.to_string(), text)
    })
    .collect()
}

const FIRST: &str = r#"<w:p><w:r><w:t>一</w:t></w:r><w:ins w:id="4" w:author="张三" w:date="2024-01-01T00:00:00Z"><w:r><w:t>加</w:t></w:r></w:ins><w:r><w:t>二</w:t></w:r><w:del w:id="5" w:author="张三" w:date="2024-01-01T00:00:00Z"><w:r><w:delText>删</w:delText></w:r></w:del></w:p>"#;
const SECOND: &str = r#"<w:p><w:ins w:id="6" w:author="王五" w:date="2024-01-02T00:00:00Z"><w:r><w:t>留</w:t></w:r></w:ins><w:r><w:t>三</w:t></w:r><w:del w:id="7" w:author="王五" w:date="2024-01-02T00:00:00Z"><w:r><w:delText>去</w:delText></w:r></w:del></w:p>"#;

#[test]
fn accepting_and_rejecting_change_only_those() {
    let bytes = docx(&format!("{FIRST}{SECOND}"), None);
    let mut doc = import(&bytes).unwrap().document;
    assert!(export(&doc).unwrap() == bytes);
    let before = changes(&doc);
    assert_eq!(before.len(), 4);
    let all = doc.tracked_changes();
    let of = |kind| all.iter().find(|change| change.kind == kind).unwrap();
    let (added, taken) = (of(TrackedKind::Inserted), of(TrackedKind::Deleted));
    // The later one first, so that the place of the other holds.
    doc.edit(Origin::User, |tx| {
        tx.reject(taken)?;
        tx.accept(added)
    })
    .unwrap();
    let xml = body(&doc);
    assert!(!xml.contains("张三"), "{xml}");
    // The paragraph that nothing was done to is as it was, to the letter.
    assert!(xml.contains(SECOND), "{xml}");
    let back = import(&export(&doc).unwrap()).unwrap().document;
    assert_eq!(changes(&back), before[2..]);
    assert_eq!(back.paragraphs().next().unwrap().1.text(), "一加二删");
}

#[test]
fn new_changes_stand_beside_those_of_the_file() {
    let mut doc = import(&docx(&format!("{FIRST}{SECOND}"), None))
        .unwrap()
        .document;
    let at = doc.start();
    doc.edit_tracked(Origin::User, stamp(), |tx| tx.insert_text(at, "新"))
        .unwrap();
    let xml = body(&doc);
    assert!(xml.contains(SECOND) && xml.contains(&FIRST[5..]), "{xml}");
    let back = import(&export(&doc).unwrap()).unwrap().document;
    assert_eq!(changes(&back), changes(&doc));
    assert_eq!(changes(&back).len(), 5);
    // Every change has a number of its own.
    let mut ids: Vec<&str> = xml.split("w:id=\"").skip(1).collect();
    ids.iter_mut()
        .for_each(|id| *id = id.split('"').next().unwrap());
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all);
}

/// The marks of a comment on a field stand around all of the field.
#[test]
fn a_comment_goes_around_a_whole_field() {
    let field = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let text = format!("<w:p>{field}<w:r><w:t>后</w:t></w:r></w:p>");
    let mut doc = import(&docx(&text, None)).unwrap().document;
    let (at, len) = {
        let (block, paragraph) = doc.paragraphs().next().unwrap();
        (Position::new(block, 0), paragraph.len() - "后".len())
    };
    let on = Range::new(at, Position::new(at.block, len));
    let said = vec![Paragraph::with_text("批注")];
    doc.edit(Origin::User, |tx| {
        tx.add_comment(on, Comment::new(stamp()), said)
    })
    .unwrap();
    let xml = body(&doc);
    let around = format!(r#"<w:commentRangeStart w:id="0"/>{field}<w:commentRangeEnd w:id="0"/>"#);
    assert!(xml.contains(&around), "{xml}");
}

/// A style keeps the settings that Kernova does not know when it gets its
/// first one that it does.
#[test]
fn a_changed_style_keeps_its_other_settings() {
    let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="A"><w:name w:val="A"/><w:basedOn w:val="Normal"/><w:pPr><w:contextualSpacing/></w:pPr></w:style>"#;
    let text = r#"<w:p><w:pPr><w:pStyle w:val="A"/></w:pPr><w:r><w:t>字</w:t></w:r></w:p>"#;
    let mut doc = import(&docx(text, Some(styles))).unwrap().document;
    let mut style = doc.styles().get(&StyleId::new("A")).unwrap().clone();
    style.paragraph.space_after = Some(6.0);
    doc.edit(Origin::User, |tx| tx.set_style(style)).unwrap();
    let xml = part(&export(&doc).unwrap(), "word/styles.xml").unwrap();
    assert!(xml.contains("<w:contextualSpacing/>"), "{xml}");
}

/// A picture of a header is put in a text whose part does not declare what
/// pictures are written with.
#[test]
fn a_picture_goes_from_a_header_to_the_text() {
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x62, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let mut doc = import(&docx("<w:p><w:r><w:t>正文</w:t></w:r></w:p>", None))
        .unwrap()
        .document;
    let first = doc.section_spans()[0].id;
    doc.edit(Origin::User, |tx| {
        let story = tx.add_page_story(
            first,
            PageEdge::Header,
            PageKind::Usual,
            vec![Paragraph::with_text("")],
        )?;
        let image = tx.add_image(kernova_document::ImageData::from_bytes(PNG.to_vec()).unwrap())?;
        let at = Position::new(tx.doc().story(story).unwrap()[0].id, 0);
        let (width, height) = (10.0, 5.0);
        tx.insert_image(
            at,
            kernova_document::InlineImage {
                placement: None,
                image,
                width,
                height,
            },
        )
    })
    .unwrap();
    let mut doc = import(&export(&doc).unwrap()).unwrap().document;
    let picture = doc
        .all_paragraphs()
        .flat_map(|(_, paragraph)| &paragraph.runs)
        .find_map(|run| run.props.picture())
        .unwrap();
    let at = doc.start();
    doc.edit(Origin::User, |tx| tx.insert_image(at, picture))
        .unwrap();
    let back = import(&export(&doc).unwrap()).unwrap().document;
    let (_, paragraph) = back.paragraphs().next().unwrap();
    assert!(paragraph.runs.iter().any(|run| run.props.image.is_some()));
}

/// Who a file is not to say worked on it is taken out when that is set.
#[test]
fn names_are_taken_out_of_a_file_that_is_to_have_none() {
    let mut doc = import(&docx(&format!("{FIRST}{SECOND}"), None))
        .unwrap()
        .document;
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.remove_personal_information = true)
    })
    .unwrap();
    let bytes = export(&doc).unwrap();
    let xml = part(&bytes, "word/document.xml").unwrap();
    assert!(!xml.contains("张三") && !xml.contains("王五"), "{xml}");
    let settings = part(&bytes, "word/settings.xml").unwrap();
    assert!(settings.contains("<w:removePersonalInformation/>"));
    let back = import(&bytes).unwrap().document;
    assert_eq!(back.tracked_changes().len(), 4);
}
