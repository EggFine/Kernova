//! Editing while changes are tracked, looking at a text with and without
//! them, and accepting and rejecting them, in a test window.

use gpui_kit::{Entity, EntityInputHandler as _, Focusable, TestAppContext, VisualTestContext};
use kernova_document::{
    Comment, Document, ListDef, ListRef, Moment, Origin, PageEdge, Paragraph, Position, Stamp,
    TrackedKind,
};
use kernova_editor::{EditBy, Editor, EditorEvent, Markup, Resolved};
use std::cell::RefCell;
use std::rc::Rc;

fn open<'a>(
    cx: &'a mut TestAppContext,
    texts: &[&str],
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    let mut builder = Document::builder();
    for text in texts {
        builder.push(Paragraph::with_text(*text));
    }
    open_document(cx, builder.build())
}

fn open_document(
    cx: &mut TestAppContext,
    doc: Document,
) -> (Entity<Editor>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        kernova_editor::init(cx);
    });
    let (editor, cx) = cx.add_window_view(|_, cx| Editor::new(doc, cx));
    cx.update(|window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        editor.update(cx, |editor, cx| editor.track_changes(true, window, cx));
    });
    writes(&editor, cx, "甲");
    cx.run_until_parked();
    (editor, cx)
}

/// Makes someone else write from now on.
fn writes(editor: &Entity<Editor>, cx: &mut VisualTestContext, who: &'static str) {
    let at = Moment::new(1_800_000_000, 480);
    editor.update(cx, |editor, _| {
        editor.set_writer(move |_| Stamp::new(who, at));
    });
}

fn with<R>(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Editor, &mut gpui_kit::Window, &mut gpui_kit::Context<Editor>) -> R,
) -> R {
    let result = cx.update(|window, cx| editor.update(cx, |editor, cx| f(editor, window, cx)));
    cx.run_until_parked();
    result
}

fn type_text(editor: &Entity<Editor>, cx: &mut VisualTestContext, text: &str) {
    with(editor, cx, |editor, window, cx| {
        editor.insert(text, window, cx)
    });
}

fn show(editor: &Entity<Editor>, cx: &mut VisualTestContext, markup: Markup) {
    with(editor, cx, |editor, window, cx| {
        editor.set_markup(markup, window, cx)
    });
}

/// The text with what was put in as `+…+` and what was taken out as `-…-`,
/// and the cursor as `|`. A mark that ends a paragraph is `¶`.
fn marked(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let head = editor.selection().head;
        let mut all = String::new();
        let wrap = |text: &str, inserted: bool, deleted: bool| {
            let sign = match (inserted, deleted) {
                (true, true) => "±",
                (true, false) => "+",
                (false, true) => "-",
                (false, false) => "",
            };
            format!("{sign}{text}{sign}")
        };
        let count = doc.blocks().len();
        for (index, (id, paragraph)) in doc.paragraphs().enumerate() {
            let mut start = 0;
            for run in &paragraph.runs {
                let end = start + run.text.len();
                let mut text = run.text.clone();
                if head.block == id && head.offset > start && head.offset <= end
                    || head == Position::new(id, 0) && start == 0
                {
                    text.insert(head.offset - start, '|');
                }
                let props = &run.props;
                all += &wrap(&text, props.inserted().is_some(), props.deleted().is_some());
                start = end;
            }
            if paragraph.is_empty() && head.block == id {
                all.push('|');
            }
            if index + 1 < count {
                let (inserted, deleted) = (paragraph.mark_inserted(), paragraph.mark_deleted());
                all += &wrap("¶", inserted.is_some(), deleted.is_some());
            }
        }
        all
    })
}

#[gpui_kit::test]
fn typing_and_deleting_are_marked(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三四"]);
    cx.simulate_keystrokes("right right");
    type_text(&editor, cx, "新");
    assert_eq!(marked(&editor, cx), "一二+新|+三四");
    // One's own that nobody accepted yet goes for good.
    cx.simulate_keystrokes("backspace");
    assert_eq!(marked(&editor, cx), "一二|三四");
    // What was there stays, and the cursor is before it.
    cx.simulate_keystrokes("backspace");
    assert_eq!(marked(&editor, cx), "一|-二-三四");
    // Delete goes on after what it took out.
    cx.simulate_keystrokes("delete");
    assert_eq!(marked(&editor, cx), "一-二|-三四");
    cx.simulate_keystrokes("delete");
    assert_eq!(marked(&editor, cx), "一-二三|-四");
    // Over what is taken out already, both only move the cursor.
    cx.simulate_keystrokes("backspace");
    assert_eq!(marked(&editor, cx), "一-二|三-四");
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(marked(&editor, cx), "一二|三四");
}

#[gpui_kit::test]
fn what_replaces_a_selection_comes_after_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["旧的说法不好", "下一段"]);
    cx.simulate_keystrokes("shift-right shift-right");
    type_text(&editor, cx, "新");
    type_text(&editor, cx, "的");
    assert_eq!(marked(&editor, cx), "-旧的-+新的|+说法不好¶下一段");
    // The same with an input method, whose text is in no other place while
    // it is being composed.
    cx.simulate_keystrokes("shift-right shift-right");
    with(&editor, cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "hua", None, window, cx);
    });
    assert_eq!(marked(&editor, cx), "-旧的-+新的+-说法-+hua|+不好¶下一段");
    with(&editor, cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "话", window, cx)
    });
    assert_eq!(marked(&editor, cx), "-旧的-+新的+-说法-+话|+不好¶下一段");
    // Over the end of a paragraph too.
    cx.simulate_keystrokes("shift-end shift-right shift-right");
    type_text(&editor, cx, "。");
    assert_eq!(
        marked(&editor, cx),
        "-旧的-+新的+-说法-+话+-不好--¶--下-+。|+一段"
    );
}

#[gpui_kit::test]
fn enter_and_joining_paragraphs_are_marked(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二", "三四"]);
    cx.simulate_keystrokes("right enter");
    assert_eq!(marked(&editor, cx), "一+¶+|二¶三四");
    cx.simulate_keystrokes("backspace");
    assert_eq!(marked(&editor, cx), "一|二¶三四");
    cx.simulate_keystrokes("end delete");
    assert_eq!(marked(&editor, cx), "一二-¶-|三四");
}

#[gpui_kit::test]
fn an_empty_item_ends_its_list_though_text_was_taken_out_of_it(cx: &mut TestAppContext) {
    let mut builder = Document::builder();
    let list = builder.add_list(ListDef::ordered(1));
    let list = ListRef { list, level: 0 };
    builder.push(Paragraph::with_text("项").with_list(list));
    let (editor, cx) = open_document(cx, builder.build());
    cx.simulate_keystrokes("delete enter");
    editor.read_with(cx, |editor, _| {
        let paragraph = editor.document().blocks()[0].as_paragraph().unwrap();
        assert!(paragraph.list.is_none() && editor.document().blocks().len() == 1);
    });
}

#[gpui_kit::test]
fn the_cursor_passes_over_what_a_view_leaves_out(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三四", "五六"]);
    cx.simulate_keystrokes("right shift-right shift-right delete");
    cx.simulate_keystrokes("end delete");
    assert_eq!(marked(&editor, cx), "一-二三-四-¶-|五六");
    show(&editor, cx, Markup::Simple);
    cx.simulate_keystrokes("home");
    assert_eq!(
        marked(&editor, cx),
        "|一-二三-四-¶-五六",
        "both are one line"
    );
    cx.simulate_keystrokes("right");
    assert_eq!(marked(&editor, cx), "一|-二三-四-¶-五六");
    cx.simulate_keystrokes("right");
    assert_eq!(marked(&editor, cx), "一-二三-四|-¶-五六");
    cx.simulate_keystrokes("right");
    assert_eq!(marked(&editor, cx), "一-二三-四-¶-五|六");
    cx.simulate_keystrokes("left left left");
    assert_eq!(marked(&editor, cx), "|一-二三-四-¶-五六");
    // What shows before the cursor is taken out, not what already was.
    cx.simulate_keystrokes("right right backspace");
    assert_eq!(marked(&editor, cx), "一|-二三四--¶-五六");
    cx.simulate_keystrokes("end");
    assert_eq!(marked(&editor, cx), "一-二三四--¶-五六|");
    // The whole text is counted without it.
    assert_eq!(editor.read_with(cx, |editor, _| editor.word_count()), 3);
}

#[gpui_kit::test]
fn nothing_can_be_typed_in_the_text_as_it_was(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二"]);
    type_text(&editor, cx, "新");
    let refused = Rc::new(RefCell::new(0));
    let count = refused.clone();
    cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
            *count.borrow_mut() += usize::from(*event == EditorEvent::EditRefused);
        })
        .detach();
    });
    show(&editor, cx, Markup::Original);
    cx.simulate_keystrokes("end");
    type_text(&editor, cx, "三");
    cx.simulate_keystrokes("backspace enter ctrl-b");
    with(&editor, cx, |editor, window, cx| {
        editor.replace_and_mark_text_in_range(None, "san", None, window, cx);
    });
    assert_eq!(marked(&editor, cx), "+新+一二|");
    assert!(*refused.borrow() >= 4, "{}", refused.borrow());
    // Comments are not the text.
    let by = Stamp::new("乙", Moment::new(0, 0));
    with(&editor, cx, |editor, window, cx| {
        editor.begin_comment(by.author.clone(), window, cx);
        editor.add_comment(
            Comment::new(by),
            vec![Paragraph::with_text("好")],
            window,
            cx,
        )
    })
    .unwrap();
    show(&editor, cx, Markup::All);
    type_text(&editor, cx, "三");
    assert_eq!(marked(&editor, cx), "+新+一二+三|+");
    let tracked = editor.read_with(cx, |editor, _| editor.tracked_changes().len());
    assert_eq!(tracked, 2, "what a comment says is no tracked change");
}

#[gpui_kit::test]
fn changes_are_gone_through_and_accepted_or_rejected(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三", "四五六"]);
    type_text(&editor, cx, "零");
    writes(&editor, cx, "乙");
    cx.simulate_keystrokes("end shift-left backspace ctrl-end");
    type_text(&editor, cx, "七");
    assert_eq!(marked(&editor, cx), "+零+一二-三-¶四五六+七|+");
    let selected = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let change = editor.change_here().unwrap();
            assert_eq!(change.range, editor.selection().range());
            (change.kind, change.by.author.name().to_owned())
        })
    };
    let step = |cx: &mut VisualTestContext, forward: bool| {
        assert!(with(&editor, cx, |editor, window, cx| editor
            .step_change(forward, window, cx)));
    };
    step(cx, true);
    assert_eq!(
        selected(cx),
        (TrackedKind::Inserted, "甲".into()),
        "round to the first"
    );
    step(cx, true);
    assert_eq!(selected(cx), (TrackedKind::Deleted, "乙".into()));
    step(cx, false);
    step(cx, false);
    assert_eq!(
        selected(cx),
        (TrackedKind::Inserted, "乙".into()),
        "round to the last"
    );

    let resolve = |cx: &mut VisualTestContext, which: Resolved, accept: bool| {
        with(&editor, cx, |editor, window, cx| {
            editor.resolve_changes(which, accept, window, cx)
        })
    };
    assert!(resolve(cx, Resolved::Selected, false));
    assert_eq!(marked(&editor, cx), "+零+一二-三-¶四五六|");
    // At the cursor, only the change that is there.
    assert!(!resolve(cx, Resolved::Selected, true));
    cx.simulate_keystrokes("ctrl-home");
    assert!(resolve(cx, Resolved::Selected, true));
    assert_eq!(marked(&editor, cx), "|零一二-三-¶四五六");
    // Of a selection, what is in it.
    cx.simulate_keystrokes("ctrl-end enter");
    cx.simulate_keystrokes("ctrl-home shift-end");
    assert!(resolve(cx, Resolved::Selected, true));
    assert_eq!(marked(&editor, cx), "零一二|¶四五六+¶+");
    assert!(resolve(cx, Resolved::All, false));
    assert_eq!(marked(&editor, cx), "零一二|¶四五六");
    assert!(!resolve(cx, Resolved::All, false), "there are none");
    assert!(!with(&editor, cx, |editor, window, cx| editor
        .step_change(true, window, cx)));
    // It is undone like any edit.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(marked(&editor, cx), "零一二-三|-¶四五六+¶+");
}

#[gpui_kit::test]
fn changes_in_a_header_are_gone_to_as_well(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三"]);
    type_text(&editor, cx, "正");
    with(&editor, cx, |editor, window, cx| {
        editor.edit_page_text(PageEdge::Header, 0, window, cx);
        editor.insert("眉", window, cx);
        editor.end_page_text_edit(window, cx);
    });
    let step = |cx: &mut VisualTestContext| {
        with(&editor, cx, |editor, window, cx| {
            assert!(editor.step_change(true, window, cx));
            editor.is_editing_page_text()
        })
    };
    assert!(step(cx), "the header comes after the body");
    assert!(!step(cx), "and then the first one again");
    assert_eq!(marked(&editor, cx), "+正|+一二三");
}

#[gpui_kit::test]
fn starting_to_track_is_nothing_to_undo(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一"]);
    with(&editor, cx, |editor, window, cx| {
        assert!(editor.is_modified() && !editor.can_undo());
        editor.mark_saved(editor.revision(), cx);
        editor.track_changes(false, window, cx);
        assert!(editor.is_modified() && !editor.can_undo());
    });
    type_text(&editor, cx, "二");
    assert_eq!(marked(&editor, cx), "二|一");
    cx.simulate_keystrokes("ctrl-z");
    assert!(editor.read_with(cx, |editor, _| editor.is_modified()
        && !editor.tracks_changes()));
}

#[gpui_kit::test]
fn an_assistants_changes_are_its_own(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二"]);
    let writes = |cx: &mut VisualTestContext, text: &str| {
        with(&editor, cx, |editor, window, cx| {
            let end = editor.document().end();
            let by = EditBy {
                stamp: Stamp::new("AI 助手", Moment::new(0, 0)),
                always: false,
            };
            let edited =
                editor.edit_document_by(Origin::Ai, by, window, cx, |tx| tx.insert_text(end, text));
            edited.unwrap();
        });
    };
    writes(cx, "三");
    let changes = editor.read_with(cx, |editor, _| editor.tracked_changes());
    assert_eq!(changes[0].by.author.name(), "AI 助手");
    with(&editor, cx, |editor, window, cx| {
        editor.track_changes(false, window, cx)
    });
    writes(cx, "四");
    assert_eq!(marked(&editor, cx), "|一二+三+四");
}

#[gpui_kit::test]
fn what_was_taken_out_is_not_copied(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三", "四五"]);
    cx.simulate_keystrokes("right shift-right delete end delete ctrl-a ctrl-c");
    assert_eq!(marked(&editor, cx), "一-二-三-¶-四五|");
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(copied(cx), "一三四五");
    // Unless it is all that is selected.
    cx.simulate_keystrokes("ctrl-home right shift-right ctrl-c");
    assert_eq!(copied(cx), "二");
    // Put in, it is new.
    cx.simulate_keystrokes("ctrl-end ctrl-v");
    assert_eq!(marked(&editor, cx), "一-二-三-¶-四五+二|+");
}

#[gpui_kit::test]
fn finding_goes_by_what_shows(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["天气很好", "天真气象"]);
    cx.simulate_keystrokes("down right shift-right delete");
    assert_eq!(marked(&editor, cx), "天气很好¶天-真|-气象");
    let count = |cx: &mut VisualTestContext, query: &str| {
        with(&editor, cx, |editor, _, cx| {
            editor.set_search(query, false, cx);
            editor.search_status().unwrap().count
        })
    };
    assert_eq!((count(cx, "天气"), count(cx, "真")), (1, 1));
    show(&editor, cx, Markup::None);
    assert_eq!((count(cx, "真"), count(cx, "天气")), (0, 2));
    let replaced = with(&editor, cx, |editor, window, cx| {
        editor.replace_all_matches("空气", window, cx)
    });
    assert_eq!(replaced, 1, "the other has text in it that was taken out");
    show(&editor, cx, Markup::All);
    assert_eq!(marked(&editor, cx), "-天气-+空气|+很好¶天-真-气象");
}
