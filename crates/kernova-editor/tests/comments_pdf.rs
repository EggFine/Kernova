//! Comments in a document's PDF. These use the platform's real text system.

mod common;

use common::text_system;
use kernova_document::{Comment, Document, Moment, Paragraph, Stamp};
use kernova_editor::pdf::{PdfFile, PdfOptions, PrintedComments, export_pdf};

fn say_when(at: Moment) -> String {
    let (year, month, day) = at.date();
    format!("{year}年{month}月{day}日")
}

/// A document of `count` paragraphs, each with a comment that says `says`
/// of its number.
fn commented(count: usize, says: impl Fn(usize) -> Vec<Paragraph>) -> Document {
    let mut builder = Document::builder();
    for index in 0..count {
        let at = Moment::from_clock((2026, 12, 22), (18, 30, 0)).unwrap();
        let author = ["张三", "李四"][index % 2];
        let id = builder.add_comment(Comment::new(Stamp::new(author, at)), says(index));
        let mut paragraph = Paragraph::with_text(format!("正文第{index}段。"));
        paragraph.runs[0].props.comments.insert(id);
        builder.push(paragraph);
    }
    builder.build()
}

fn pdf(doc: &Document, comments: bool) -> (PdfFile, String) {
    let (text_system, fonts) = text_system();
    let comments = comments.then_some(PrintedComments { say_when });
    let pdf = export_pdf(
        doc,
        PdfOptions {
            comments,
            ..PdfOptions::default()
        },
        &fonts,
        &text_system,
    )
    .unwrap();
    let read = kernova_pdf::import(&pdf.bytes).expect("the PDF reads back");
    let text = read.document.plain_text();
    let text = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    (pdf, text)
}

#[test]
fn comments_are_in_the_pdf_only_when_asked_for() {
    let doc = commented(2, |index| {
        vec![Paragraph::with_text(format!("意见{index}"))]
    });
    let (without, text) = pdf(&doc, false);
    assert_eq!(without.pages, 1);
    assert!(
        text.contains("正文第1段") && !text.contains("意见"),
        "{text}"
    );
    let (with, text) = pdf(&doc, true);
    assert_eq!(with.pages, 1);
    for said in ["正文第0段", "正文第1段", "张三", "李四", "意见0", "意见1"] {
        assert!(text.contains(said), "{said} in {text}");
    }
    assert!(text.contains("2026年12月22日"), "{text}");
}

#[test]
fn a_document_without_comments_keeps_its_pages_as_they_are() {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("没有批注。"));
    let doc = builder.build();
    assert_eq!(pdf(&doc, true).0.bytes, pdf(&doc, false).0.bytes);
}

#[test]
fn replies_and_what_is_resolved_are_said() {
    let mut doc = commented(1, |_| vec![Paragraph::with_text("第一条")]);
    let id = *doc.comments().keys().next().unwrap();
    doc.edit(kernova_document::Origin::User, |tx| {
        tx.reply_to_comment(
            id,
            Comment::new(Stamp {
                author: "".into(),
                at: None,
            }),
            vec![Paragraph::with_text("答一句")],
        )?;
        tx.update_comment(id, |comment| comment.done = true)
    })
    .unwrap();
    let (_, text) = pdf(&doc, true);
    for said in ["第一条", "答一句", "未署名", "已解决"] {
        assert!(text.contains(said), "{said} in {text}");
    }
}

#[test]
fn comments_too_many_for_the_room_beside_a_page_follow_after_it() {
    use kernova_document::{LineSpacing, Origin};

    let mut doc = commented(30, |index| {
        let lines = (0..4).map(|line| Paragraph::with_text(format!("意见{index}之{line}。")));
        lines.collect()
    });
    // Only the comments should spill. With font-dependent line heights,
    // the last paragraph can start a new page and have room beside it.
    let body: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    doc.edit(Origin::User, |tx| {
        for id in body {
            tx.update_paragraph(id, |paragraph| {
                paragraph.props.line_spacing = Some(LineSpacing::Exact(18.0));
                paragraph.props.space_after = Some(0.0);
            })?;
        }
        Ok(())
    })
    .unwrap();
    let (plain, _) = pdf(&doc, false);
    let (with, text) = pdf(&doc, true);
    assert_eq!(plain.pages, 1);
    assert!(with.pages > plain.pages);
    for index in 0..30 {
        for line in 0..4 {
            let said = format!("意见{index}之{line}。");
            assert_eq!(text.matches(&said).count(), 1, "{said} in {text}");
        }
    }
    assert!(text.contains("其余批注在下一页") && text.contains("第1页的批注"));
    assert!(text.contains("“正文第29段。”"), "{text}");
}

#[test]
fn a_comment_longer_than_a_page_is_cut_and_goes_on() {
    let doc = commented(1, |_| {
        let lines = (0..400).map(|line| Paragraph::with_text(format!("[{line}]")));
        lines.collect()
    });
    let (with, text) = pdf(&doc, true);
    assert!(with.pages > 1);
    for line in 0..400 {
        let said = format!("[{line}]");
        assert_eq!(text.matches(&said).count(), 1, "{said}");
    }
}

#[test]
fn cards_far_from_their_text_have_its_number() {
    // Two short comments stay level with their text: nothing to number.
    let digits = |doc: &Document| {
        let (_, text) = pdf(doc, true);
        let said = text.replace("2026年12月22日", "");
        said.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    let near = commented(2, |_| vec![Paragraph::with_text("近")]);
    let far = commented(9, |_| {
        vec![
            Paragraph::with_text("远"),
            Paragraph::with_text("离正文越来越远"),
        ]
    });
    // The paragraphs say their own number, from 0 on, once each.
    assert_eq!(digits(&near).len(), 2);
    let found = digits(&far);
    // Most are far, so all have a number: at the text and on the card.
    assert_eq!(found.len(), 9 + 9 * 2, "{found}");
    for number in 1..=9 {
        let digit = char::from_digit(number, 10).unwrap();
        let own = if number < 9 { 1 } else { 0 };
        assert_eq!(found.matches(digit).count(), own + 2, "{digit} in {found}");
    }
}

#[test]
fn what_was_formatted_is_noted_beside_the_comments() {
    use kernova_document::{Origin, Position, Range, TrackedChange, TrackedKind};
    use kernova_editor::layout::{Look, Markup};
    let mut doc = commented(2, |index| {
        vec![Paragraph::with_text(format!("意见{index}"))]
    });
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    let id = doc.blocks()[1].id;
    let at: Moment = "2026-12-01T09:30:00+08:00".parse().unwrap();
    doc.edit_by(Origin::User, Stamp::new("王五", at), |tx| {
        let word = Range::new(Position::new(id, 0), Position::new(id, 6));
        tx.format_text(word, |props| props.bold = Some(true))
    })
    .unwrap();
    let said: fn(&Document, &TrackedChange) -> String = |_, change| {
        assert_eq!(change.kind, TrackedKind::Formatted);
        "改成加粗".to_owned()
    };
    let (text_system, fonts) = text_system();
    let write = |markup: Markup, comments: bool| {
        let options = PdfOptions {
            comments: comments.then_some(PrintedComments { say_when }),
            look: Some(Look::of(&doc, markup)),
            say_change: Some(said),
        };
        let pdf = export_pdf(&doc, options, &fonts, &text_system).unwrap();
        let read = kernova_pdf::import(&pdf.bytes).expect("the PDF reads back");
        let text = read.document.plain_text();
        let text: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
        (text.contains("改成加粗"), text.contains("意见1"))
    };
    assert_eq!(write(Markup::All, true), (true, true));
    assert_eq!(write(Markup::All, false), (true, false));
    assert_eq!(write(Markup::Simple, true), (false, true));
    assert_eq!(write(Markup::None, false), (false, false));
}
