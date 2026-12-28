//! Word's formatting commands, through their keys: superscript and
//! subscript, clearing formatting, font size steps, change of case, the
//! format painter, pasting text only and formatting marks.

use gpui_kit::{
    Entity, Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
};
use kernova_document::{
    Alignment, Color, Document, ListDef, ListRef, Paragraph, ParagraphProps, Run, RunProps,
    StyleId, VerticalAlign,
};
use kernova_editor::Editor;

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
    builder.add_list(ListDef::bullet());
    for paragraph in paragraphs {
        builder.push(paragraph);
    }
    builder.build()
}

fn runs(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> Vec<Run> {
    editor.read_with(cx, |editor, _| {
        editor.document().blocks()[block]
            .as_paragraph()
            .map(|paragraph| paragraph.runs.clone())
            .unwrap_or_default()
    })
}

fn paragraph(editor: &Entity<Editor>, cx: &mut VisualTestContext, block: usize) -> Paragraph {
    editor.read_with(cx, |editor, _| {
        editor.document().blocks()[block]
            .as_paragraph()
            .cloned()
            .unwrap_or_default()
    })
}

fn text(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.document().plain_text())
}

fn run(text: &str, props: RunProps) -> Run {
    Run {
        text: text.into(),
        props,
    }
}

#[gpui_kit::test]
fn superscript_and_subscript_take_each_others_place(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("x2")]));
    cx.simulate_keystrokes("end shift-left");
    // Ctrl+Shift+=, which Windows reports as Ctrl++.
    cx.simulate_keystrokes("ctrl-+");
    // The "2" is the paragraph's last character.
    let align = |cx: &mut VisualTestContext| {
        runs(&editor, cx, 0)
            .last()
            .and_then(|run| run.props.vertical_align)
    };
    assert_eq!(align(cx), Some(VerticalAlign::Superscript));
    assert!(editor.read_with(cx, |editor, _| editor.formatting().superscript));
    // Ctrl+Shift+-: subscript, in superscript's place.
    cx.simulate_keystrokes("ctrl-_");
    assert_eq!(align(cx), Some(VerticalAlign::Subscript));
    let formatting = editor.read_with(cx, |editor, _| editor.formatting());
    assert!(formatting.subscript && !formatting.superscript);
    // Again: back on the baseline.
    cx.simulate_keystrokes("ctrl-_");
    assert_eq!(align(cx), None);
    // At a cursor it applies to what is typed next.
    cx.simulate_keystrokes("end ctrl-+");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert("3", window, cx)));
    let last = runs(&editor, cx, 0).last().cloned().expect("a run");
    assert_eq!(last.text, "3");
    assert_eq!(last.props.vertical_align, Some(VerticalAlign::Superscript));
}

fn formatted() -> Document {
    let runs = vec![
        run(
            "标题",
            RunProps {
                bold: Some(true),
                color: Some(Color::rgb(0xFF, 0, 0)),
                font_size: Some(20.0),
                highlight: Some(Color::rgb(0xFF, 0xFF, 0)),
                ..RunProps::default()
            },
        ),
        run(
            "链接",
            RunProps {
                italic: Some(true),
                link: Some("https://example.com".into()),
                style: Some(StyleId::HYPERLINK),
                ..RunProps::default()
            },
        ),
    ];
    let heading = Paragraph {
        style: StyleId::new("Heading1"),
        props: ParagraphProps {
            alignment: Some(Alignment::Center),
            indent_left: Some(36.0),
            ..ParagraphProps::default()
        },
        list: Some(ListRef {
            list: kernova_document::ListId(1),
            level: 0,
        }),
        runs,
        ..Paragraph::default()
    };
    doc_of(vec![heading])
}

#[gpui_kit::test]
fn clear_all_formatting_keeps_the_highlight_and_links(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, formatted());
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.clear_all_formatting(window, cx)));
    let cleared = paragraph(&editor, cx, 0);
    assert_eq!(cleared.style, StyleId::NORMAL);
    assert!(cleared.props.is_empty());
    assert_eq!(cleared.list, None);
    assert_eq!(
        cleared.runs[0].props,
        RunProps {
            highlight: Some(Color::rgb(0xFF, 0xFF, 0)),
            ..RunProps::default()
        }
    );
    assert_eq!(
        cleared.runs[1].props.link.as_deref(),
        Some("https://example.com")
    );
    assert_eq!(cleared.runs[1].props.italic, None);
    // One step to undo.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(paragraph(&editor, cx, 0).style, StyleId::new("Heading1"));
}

#[gpui_kit::test]
fn ctrl_space_clears_the_characters_and_ctrl_q_the_paragraph(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, formatted());
    cx.simulate_keystrokes("ctrl-a ctrl-space");
    let reset = paragraph(&editor, cx, 0);
    // The paragraph is as it was; the text keeps only its highlight.
    assert_eq!(reset.style, StyleId::new("Heading1"));
    assert_eq!(reset.props.alignment, Some(Alignment::Center));
    assert_eq!(reset.runs[0].props.bold, None);
    assert_eq!(
        reset.runs[0].props.highlight,
        Some(Color::rgb(0xFF, 0xFF, 0))
    );
    cx.simulate_keystrokes("ctrl-z");
    // Ctrl+Shift+Z does the same on Windows, as in Word.
    if !cfg!(target_os = "macos") {
        cx.simulate_keystrokes("ctrl-a ctrl-shift-z");
        assert_eq!(paragraph(&editor, cx, 0).runs[0].props.bold, None);
        cx.simulate_keystrokes("ctrl-z");
    }
    cx.simulate_keystrokes("ctrl-a ctrl-q");
    let reset = paragraph(&editor, cx, 0);
    assert_eq!(reset.style, StyleId::new("Heading1"));
    assert!(reset.props.is_empty());
    assert_eq!(reset.list, None);
    assert_eq!(
        reset.runs[0].props.bold,
        Some(true),
        "the characters keep theirs"
    );
}

#[gpui_kit::test]
fn font_size_grows_and_shrinks_by_words_steps(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("文字")]));
    let size = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.formatting().font_size)
    };
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(size(cx), 10.5);
    // Ctrl+Shift+> and Ctrl+Shift+<.
    cx.simulate_keystrokes("ctrl->");
    assert_eq!(size(cx), 11.0);
    cx.simulate_keystrokes("ctrl-> ctrl->");
    assert_eq!(size(cx), 14.0);
    cx.simulate_keystrokes("ctrl-<");
    assert_eq!(size(cx), 12.0);
    // A point at a time.
    cx.simulate_keystrokes("ctrl-]");
    assert_eq!(size(cx), 13.0);
    cx.simulate_keystrokes("ctrl-[ ctrl-[");
    assert_eq!(size(cx), 11.0);
}

#[gpui_kit::test]
fn shift_f3_cycles_the_case_of_the_selection_or_the_word(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("hello world")]));
    cx.simulate_keystrokes("ctrl-a shift-f3");
    assert_eq!(text(&editor, cx), "Hello World");
    cx.simulate_keystrokes("shift-f3");
    assert_eq!(text(&editor, cx), "HELLO WORLD");
    cx.simulate_keystrokes("shift-f3");
    assert_eq!(text(&editor, cx), "hello world");
    // At a cursor, the word it is in.
    cx.simulate_keystrokes("end left left shift-f3");
    assert_eq!(text(&editor, cx), "hello World");
    // The menu's choices, such as 全角.
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.change_case(kernova_editor::CaseChange::FullWidth, window, cx)
        })
    });
    assert_eq!(text(&editor, cx), "ｈｅｌｌｏ　Ｗｏｒｌｄ");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "hello World");
}

fn two_paragraphs() -> Document {
    let runs = vec![
        run(
            "Source",
            RunProps {
                bold: Some(true),
                color: Some(Color::rgb(0xFF, 0, 0)),
                ..RunProps::default()
            },
        ),
        run(" words", RunProps::default()),
    ];
    let source = Paragraph {
        props: ParagraphProps {
            alignment: Some(Alignment::Center),
            ..ParagraphProps::default()
        },
        runs,
        ..Paragraph::default()
    };
    doc_of(vec![source, Paragraph::with_text("Target words")])
}

#[gpui_kit::test]
fn copy_and_paste_format_follow_words_rules(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, two_paragraphs());
    // Ctrl+Alt+C from a word, Ctrl+Alt+V onto a word: the characters only.
    cx.simulate_keystrokes("ctrl-home shift-ctrl-right ctrl-alt-c");
    cx.simulate_keystrokes("down home shift-ctrl-right ctrl-alt-v");
    let target = paragraph(&editor, cx, 1);
    assert_eq!(target.runs[0].props.bold, Some(true));
    assert_eq!(target.runs[0].props.color, Some(Color::rgb(0xFF, 0, 0)));
    assert_eq!(
        target.props.alignment, None,
        "the paragraph's stays its own"
    );
    cx.simulate_keystrokes("ctrl-z");

    // From the whole paragraph, at a cursor: the word there, and the
    // paragraph's formatting too.
    cx.simulate_keystrokes("ctrl-home shift-down ctrl-alt-c");
    cx.simulate_keystrokes("ctrl-end left ctrl-alt-v");
    let target = paragraph(&editor, cx, 1);
    assert_eq!(target.props.alignment, Some(Alignment::Center));
    let words: Vec<(String, Option<bool>)> = target
        .runs
        .iter()
        .map(|run| (run.text.clone(), run.props.bold))
        .collect();
    assert_eq!(
        words,
        [
            ("Target ".to_owned(), None),
            ("words".to_owned(), Some(true))
        ]
    );
}

#[gpui_kit::test]
fn the_format_painter_paints_the_next_selection_once_or_until_escape(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, two_paragraphs());
    cx.simulate_keystrokes("ctrl-home shift-ctrl-right");
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.start_format_painter(false, cx)));
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.format_painter()),
        Some(false)
    );

    // A double-click on the second paragraph's first word, where the pages
    // lay it out: below the first line, at the left margin.
    let target = cx.update(|window, _| {
        let width = window.viewport_size().width;
        let page = px(210.0 * 96.0 / 25.4);
        let left = ((width - page) / 2.).max(px(24.)) + px(90.0 * 96.0 / 72.0);
        point(left + px(12.), px(24.) + px(96.) + px(30.))
    });
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: target,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: MouseButton::Left,
        position: target,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    cx.run_until_parked();
    let painted = paragraph(&editor, cx, 1);
    assert_eq!(painted.runs[0].text, "Target");
    assert_eq!(painted.runs[0].props.bold, Some(true));
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.format_painter()),
        None,
        "used once"
    );

    // Kept on with a double-click on the painter, until Escape.
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.start_format_painter(true, cx)));
    cx.simulate_keystrokes("escape");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.format_painter()),
        None
    );
}

#[gpui_kit::test]
fn ctrl_shift_v_pastes_the_text_alone(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, two_paragraphs());
    cx.simulate_keystrokes("ctrl-home shift-ctrl-right ctrl-c");
    cx.simulate_keystrokes("ctrl-end ctrl-shift-v");
    let target = paragraph(&editor, cx, 1);
    // Ctrl+Shift+Right takes in the space after the word, as in Word.
    assert_eq!(target.text(), "Target wordsSource ");
    assert!(target.runs.iter().all(|run| run.props.bold.is_none()));
}

#[gpui_kit::test]
fn formatting_marks_are_a_view_setting(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, two_paragraphs());
    assert!(!editor.read_with(cx, |editor, _| editor.shows_formatting_marks()));
    // Ctrl+*, which is Ctrl+Shift+8.
    cx.simulate_keystrokes("ctrl-*");
    assert!(editor.read_with(cx, |editor, _| editor.shows_formatting_marks()));
    cx.run_until_parked();
    assert!(
        !editor.read_with(cx, |editor, _| editor.is_modified()),
        "the document is unchanged"
    );
    cx.simulate_keystrokes("ctrl-*");
    assert!(!editor.read_with(cx, |editor, _| editor.shows_formatting_marks()));
}

#[gpui_kit::test]
fn horizontally_scaled_text_keeps_its_content_when_selected(cx: &mut TestAppContext) {
    let mut p = Paragraph::new();
    for width in [50, 200, 100] {
        let mut props = RunProps {
            underline: Some(true),
            strikethrough: Some(true),
            ..RunProps::default()
        };
        props.typography_mut().width = Some(width);
        p = p.with_run(Run::styled("文Aa", props));
    }
    let (editor, cx) = open(cx, doc_of(vec![p]));
    cx.simulate_keystrokes("home shift-right shift-right shift-right");
    cx.simulate_keystrokes("backspace");
    assert_eq!(text(&editor, cx), "文Aa文Aa");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "文Aa文Aa文Aa");
    let restored = runs(&editor, cx, 0);
    assert_eq!(
        restored[0].props.typography.as_ref().unwrap().width,
        Some(50)
    );
}

#[gpui_kit::test]
fn adjacent_equations_can_be_edited_independently_and_undone(cx: &mut TestAppContext) {
    use kernova_document::scholar::Equation;
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::new()]));
    let original = Equation::parse(r"\sum_{i=1}^{n}{x_i}").unwrap();
    let edited = Equation::parse(r"\int_0^1{\sqrt{x^2+1}}").unwrap();
    cx.update(|w, cx| {
        editor.update(cx, |e, cx| {
            for _ in 0..2 {
                e.insert_scholar(original.clone().content(), w, cx);
            }
            let (range, tex) = e.selected_equation().unwrap();
            assert_eq!(tex, original.tex());
            assert_eq!(range.start.offset, original.tex().len());
            assert!(e.revise_equation(range, edited.clone(), w, cx));
            assert_eq!(e.selected_equation().unwrap().1, edited.tex());
            assert!(!e.revise_equation(range, original.clone(), w, cx));
        })
    });
    let check = |cx: &mut VisualTestContext, second: &Equation| {
        let runs = runs(&editor, cx, 0);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].props.content(), Some(&original.clone().content()));
        assert_eq!(runs[1].props.content(), Some(&second.clone().content()));
    };
    check(cx, &edited);
    cx.simulate_keystrokes("ctrl-z");
    check(cx, &original);
    cx.simulate_keystrokes("ctrl-y");
    check(cx, &edited);
}
