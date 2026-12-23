//! Making, changing and using styles.

use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};
use kernova_document::{
    Alignment, Color, Document, Paragraph, ParagraphProps, Run, RunProps, Style, StyleId, StyleKind,
};
use kernova_editor::{Editor, StyleLook, goes_round, new_style_id, style_to_look};

fn open(cx: &mut TestAppContext, doc: Document) -> (Entity<Editor>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        kernova_editor::init(cx);
    });
    let (editor, cx) = cx.add_window_view(|_, cx| Editor::new(doc, cx));
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.run_until_parked();
    (editor, cx)
}

fn doc_of(paragraphs: Vec<Paragraph>) -> Document {
    let mut builder = Document::builder();
    for paragraph in paragraphs {
        builder.push(paragraph);
    }
    builder.build()
}

fn in_style(text: &str, style: StyleId) -> Paragraph {
    Paragraph::with_text(text).with_style(style)
}

fn paragraph(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> Paragraph {
    let (_, paragraph) = editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let (id, paragraph) = doc.paragraphs().nth(block).unwrap();
        (id, paragraph.clone())
    });
    paragraph
}

/// How the first text of a paragraph looks, whatever says it.
fn look(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> StyleLook {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let (_, paragraph) = doc.paragraphs().nth(block).unwrap();
        StyleLook {
            paragraph: doc.effective_paragraph_props(paragraph),
            run: doc.effective_run_props(paragraph, &paragraph.runs[0].props),
        }
    })
}

/// A heading that was made red, larger and centred by hand.
fn by_hand() -> Paragraph {
    let mut paragraph = in_style("第一章", StyleId::heading(1));
    paragraph.props.alignment = Some(Alignment::Center);
    paragraph.runs[0].props = RunProps {
        color: Some(Color::rgb(0xC0, 0, 0)),
        font_size: Some(26.),
        ..RunProps::default()
    };
    paragraph
}

#[gpui_kit::test]
fn a_style_is_made_to_match_the_selection_everywhere(cx: &mut TestAppContext) {
    let mut other = in_style("第二章", StyleId::heading(1));
    other.runs[0].props.italic = Some(true);
    let (editor, cx) = open(cx, doc_of(vec![by_hand(), other]));
    let before = look(&editor, cx, 0);
    let id = StyleId::heading(1);
    editor.update_in(cx, |editor, window, cx| {
        editor.match_style_to_selection(&id, window, cx)
    });
    // It looks as before, and the style says it.
    assert_eq!(look(&editor, cx, 0), before);
    let first = paragraph(&editor, cx, 0);
    assert_eq!(first.props, ParagraphProps::default());
    assert_eq!(first.runs[0].props, RunProps::default());
    // The other chapter follows, but for what it says of its own.
    let second = look(&editor, cx, 1);
    assert_eq!(second.run.color, Some(Color::rgb(0xC0, 0, 0)));
    assert_eq!(second.run.font_size, Some(26.));
    assert_eq!(second.run.italic, Some(true));
    assert_eq!(second.paragraph.alignment, Some(Alignment::Center));
    // One step to undo.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(paragraph(&editor, cx, 0), by_hand());
    assert_eq!(look(&editor, cx, 1).run.font_size, Some(18.));
}

#[gpui_kit::test]
fn another_style_than_its_own_can_match_the_selection(cx: &mut TestAppContext) {
    let mut body = Paragraph::with_text("看起来像标题的正文");
    body.runs[0].props.font_size = Some(15.);
    let (editor, cx) = open(
        cx,
        doc_of(vec![body, in_style("标题", StyleId::heading(2))]),
    );
    let before = look(&editor, cx, 0);
    let id = StyleId::heading(2);
    editor.update_in(cx, |editor, window, cx| {
        editor.match_style_to_selection(&id, window, cx)
    });
    let first = paragraph(&editor, cx, 0);
    assert_eq!(first.style, id);
    assert_eq!(first.runs[0].props, RunProps::default());
    // It looks as it did, though it is a heading now: a heading's bold and
    // the space over it went.
    let now = look(&editor, cx, 0);
    assert_eq!(now.run.font_size, before.run.font_size);
    assert_eq!(
        now.run.bold.unwrap_or(false),
        before.run.bold.unwrap_or(false)
    );
    assert_eq!(
        now.paragraph.space_before.unwrap_or(0.),
        before.paragraph.space_before.unwrap_or(0.)
    );
    assert_eq!(look(&editor, cx, 1).run.bold, Some(false));
}

#[gpui_kit::test]
fn a_new_style_takes_over_the_formatting_it_is_made_from(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![by_hand(), Paragraph::with_text("正文")]));
    let before = look(&editor, cx, 0);
    let id = editor.update_in(cx, |editor, window, cx| {
        let style = editor.style_from_selection(StyleKind::Paragraph, "章名".into());
        assert_eq!(style.based_on, Some(StyleId::heading(1)));
        // Only what is not the heading's.
        assert_eq!(style.run.bold, None);
        assert_eq!(style.run.font_size, Some(26.));
        let id = style.id.clone();
        assert!(editor.put_style(style, true, window, cx));
        id
    });
    assert_eq!(look(&editor, cx, 0), before);
    let first = paragraph(&editor, cx, 0);
    assert_eq!(
        (first.style, first.props),
        (id.clone(), ParagraphProps::default())
    );
    let used = editor.read_with(cx, |editor, _| editor.styles_used());
    assert!(used.contains(&id) && used.contains(&StyleId::NORMAL));
    assert!(!used.contains(&StyleId::heading(1)));
    cx.simulate_keystrokes("ctrl-z");
    let used = editor.read_with(cx, |editor, _| {
        assert!(!editor.document().styles().contains(&id));
        editor.styles_used()
    });
    assert!(used.contains(&StyleId::heading(1)));
}

#[gpui_kit::test]
fn a_character_style_is_made_of_text_and_given_to_a_word(cx: &mut TestAppContext) {
    let mut paragraph_with = Paragraph::with_text("");
    paragraph_with.runs = vec![
        Run {
            text: "one ".into(),
            props: RunProps::default(),
        },
        Run {
            text: "two".into(),
            props: RunProps {
                bold: Some(true),
                color: Some(Color::rgb(0, 0, 0xC0)),
                ..RunProps::default()
            },
        },
        Run {
            text: " three".into(),
            props: RunProps::default(),
        },
    ];
    let (editor, cx) = open(cx, doc_of(vec![paragraph_with]));
    cx.simulate_keystrokes("home right right right right shift-right shift-right shift-right");
    let id = editor.update_in(cx, |editor, window, cx| {
        let style = editor.style_from_selection(StyleKind::Character, "Term".into());
        let id = style.id.clone();
        assert_eq!(id.as_str(), "Term");
        assert!(editor.put_style(style, true, window, cx));
        id
    });
    let runs = paragraph(&editor, cx, 0).runs;
    assert_eq!(runs[1].text, "two");
    let only_the_style = RunProps {
        style: Some(id.clone()),
        ..RunProps::default()
    };
    assert_eq!(runs[1].props, only_the_style);
    // At a cursor the word it is in gets it.
    cx.simulate_keystrokes("end left left");
    editor.update_in(cx, |editor, window, cx| {
        editor.use_style(id.clone(), window, cx)
    });
    let runs = paragraph(&editor, cx, 0).runs;
    let last = runs.last().unwrap();
    assert_eq!(
        (last.text.as_str(), &last.props),
        ("three", &only_the_style)
    );
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.character_style(), Some(id.clone()));
        assert_eq!(editor.count_uses(&id), 1);
    });
}

#[gpui_kit::test]
fn going_to_a_style_walks_through_where_it_is_used(cx: &mut TestAppContext) {
    let heading = || StyleId::heading(1);
    let doc = doc_of(vec![
        in_style("一", heading()),
        Paragraph::with_text("正文"),
        in_style("二", heading()),
        in_style("三", heading()),
    ]);
    let (editor, cx) = open(cx, doc);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let at = editor.update_in(cx, |editor, window, cx| {
            editor.go_to_style(&heading(), window, cx);
            let head = editor.selection().head;
            editor.document().index_of(head.block)
        });
        seen.push(at.unwrap());
    }
    assert_eq!(seen, [2, 3, 0, 2]);
}

#[test]
fn a_look_is_said_only_where_it_differs() {
    let doc = Document::new();
    let mut style = Style::paragraph(StyleId::new("x"), "x");
    style.based_on = Some(StyleId::heading(1));
    let look = StyleLook::of(&doc, &StyleId::heading(1));
    style_to_look(&doc, &mut style, &look);
    assert_eq!(style.run, RunProps::default());
    assert_eq!(style.paragraph, ParagraphProps::default());
    // Not bold has to be said over a bold base.
    let mut plain = look;
    plain.run.bold = None;
    style_to_look(&doc, &mut style, &plain);
    assert_eq!(style.run.bold, Some(false));
}

#[test]
fn new_styles_have_ids_of_their_own_and_none_goes_round() {
    let doc = Document::new();
    assert_eq!(new_style_id(&doc, "Term 1").as_str(), "Term1");
    assert_eq!(new_style_id(&doc, "Title").as_str(), "Title1");
    assert_eq!(new_style_id(&doc, "章名").as_str(), "Style1");
    assert_eq!(new_style_id(&doc, "样式 1").as_str(), "Style1");
    assert_eq!(new_style_id(&doc, "").as_str(), "Style1");
    let (normal, heading) = (StyleId::NORMAL, StyleId::heading(1));
    assert!(goes_round(&doc, &normal, &heading));
    assert!(!goes_round(&doc, &heading, &normal));
}
