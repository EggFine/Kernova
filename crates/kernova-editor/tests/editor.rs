//! Editing through the keyboard, the input method and the clipboard, in a
//! test window.

use gpui_kit::{Entity, EntityInputHandler, Focusable, TestAppContext, VisualTestContext};
use kernova_document::{
    Alignment, Document, FieldKind, IMAGE_CHAR, ListDef, ListRef, Moment, NumberFormat, Origin,
    PageEdge, PageKind, PageText, Paragraph, Position, Range, SectionStart, Stamp, StyleId, View,
};
use kernova_editor::{EditBy, Editor, PageScope};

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

/// The assistant's edits, tracked only if the document says so.
fn by_ai() -> EditBy {
    EditBy {
        stamp: Stamp::new("AI 助手", Moment::new(0, 0)),
        always: false,
    }
}

fn text(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.document().plain_text())
}

fn type_text(editor: &Entity<Editor>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert(text, window, cx)));
}

fn compose(editor: &Entity<Editor>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, text, None, window, cx)
        })
    });
}

fn commit(editor: &Entity<Editor>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, text, window, cx)
        })
    });
}

fn marked(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Option<std::ops::Range<usize>> {
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.marked_text_range(window, cx)))
}

fn doc_of(paragraphs: Vec<Paragraph>, lists: &[ListDef]) -> Document {
    let mut builder = Document::builder();
    for list in lists {
        builder.add_list(list.clone());
    }
    for paragraph in paragraphs {
        builder.push(paragraph);
    }
    builder.build()
}

#[gpui_kit::test]
fn a_burst_of_typing_is_undone_at_once(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "你好");
    type_text(&editor, cx, "世界");
    assert_eq!(text(&editor, cx), "你好世界");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text(&editor, cx), "你好世界");
}

#[gpui_kit::test]
fn pinyin_composition_stays_out_of_the_history(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "前");
    for pinyin in ["n", "ni", "ni h", "ni hao"] {
        compose(&editor, cx, pinyin);
        assert_eq!(text(&editor, cx), format!("前{pinyin}"));
    }
    assert_eq!(marked(&editor, cx), Some(1..7));
    commit(&editor, cx, "你好");
    assert_eq!(text(&editor, cx), "前你好");
    assert_eq!(marked(&editor, cx), None);

    // The committed text joins the typing before it; no pinyin is left
    // behind in the history.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text(&editor, cx), "前你好");
}

#[gpui_kit::test]
fn unmarking_keeps_the_composed_text(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    compose(&editor, cx, "abc");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.unmark_text(window, cx)));
    assert_eq!(text(&editor, cx), "abc");
    assert_eq!(marked(&editor, cx), None);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "");
}

#[gpui_kit::test]
fn composing_over_a_selection_replaces_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("旧文字")], &[]));
    cx.simulate_keystrokes("ctrl-a");
    compose(&editor, cx, "x");
    assert_eq!(text(&editor, cx), "x");
    commit(&editor, cx, "新");
    assert_eq!(text(&editor, cx), "新");
    cx.simulate_keystrokes("ctrl-z");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "旧文字");
}

#[gpui_kit::test]
fn enter_splits_and_ends_lists(cx: &mut TestAppContext) {
    let list = ListRef {
        list: kernova_document::ListId(1),
        level: 0,
    };
    let doc = doc_of(
        vec![Paragraph::with_text("第一项").with_list(list)],
        &[ListDef::bullet()],
    );
    let (editor, cx) = open(cx, doc);
    cx.simulate_keystrokes("ctrl-end enter");
    type_text(&editor, cx, "第二项");
    cx.simulate_keystrokes("enter enter");
    let lists: Vec<bool> = editor.read_with(cx, |editor, _| {
        editor
            .document()
            .paragraphs()
            .map(|(_, p)| p.list.is_some())
            .collect()
    });
    // The second Enter, in an empty item, ends the list.
    assert_eq!(lists, [true, true, false]);
    assert_eq!(text(&editor, cx), "第一项\n第二项\n");
}

#[gpui_kit::test]
fn backspace_and_tab_in_list_items(cx: &mut TestAppContext) {
    let list = ListRef {
        list: kernova_document::ListId(1),
        level: 0,
    };
    let doc = doc_of(
        vec![
            Paragraph::with_text("一").with_list(list),
            Paragraph::with_text("二").with_list(list),
        ],
        &[ListDef::ordered(1)],
    );
    let (editor, cx) = open(cx, doc);
    // To the start of the second item.
    cx.simulate_keystrokes("right right");
    cx.simulate_keystrokes("tab");
    let level = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            editor
                .document()
                .paragraphs()
                .map(|(_, p)| p.list.map(|l| l.level))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(level(&editor, cx), [Some(0), Some(1)]);
    cx.simulate_keystrokes("shift-tab backspace");
    assert_eq!(level(&editor, cx), [Some(0), None]);
    cx.simulate_keystrokes("backspace");
    assert_eq!(text(&editor, cx), "一二");
}

#[gpui_kit::test]
fn bold_applies_to_the_selection_and_to_what_is_typed_next(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "ab");
    cx.simulate_keystrokes("ctrl-a ctrl-b");
    let bold_runs = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let (_, p) = editor.document().paragraphs().next().unwrap();
            p.runs
                .iter()
                .map(|run| (run.text.clone(), run.props.bold == Some(true)))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(bold_runs(&editor, cx), [("ab".to_owned(), true)]);
    // Turn bold off at the end and keep typing.
    cx.simulate_keystrokes("ctrl-end ctrl-b");
    assert!(!editor.read_with(cx, |editor, _| editor.formatting().bold));
    type_text(&editor, cx, "c");
    assert_eq!(
        bold_runs(&editor, cx),
        [("ab".to_owned(), true), ("c".to_owned(), false)]
    );
}

#[gpui_kit::test]
fn copy_and_paste_keep_paragraph_styles(cx: &mut TestAppContext) {
    let doc = doc_of(
        vec![
            Paragraph::with_text("标题").with_style(StyleId::heading(1)),
            Paragraph::with_text("正文"),
        ],
        &[],
    );
    let (editor, cx) = open(cx, doc);
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-end enter ctrl-v");
    let styles: Vec<(String, String)> = editor.read_with(cx, |editor, _| {
        editor
            .document()
            .paragraphs()
            .map(|(_, p)| (p.style.as_str().to_owned(), p.text()))
            .collect()
    });
    assert_eq!(
        styles,
        [
            ("Heading1".to_owned(), "标题".to_owned()),
            ("Normal".to_owned(), "正文".to_owned()),
            ("Normal".to_owned(), "标题".to_owned()),
            ("Normal".to_owned(), "正文".to_owned()),
        ]
    );
}

#[gpui_kit::test]
fn deleting_across_paragraphs_joins_them(cx: &mut TestAppContext) {
    let doc = doc_of(
        vec![
            Paragraph::with_text("甲"),
            Paragraph::with_text("乙"),
            Paragraph::with_text("丙"),
        ],
        &[],
    );
    let (editor, cx) = open(cx, doc);
    cx.simulate_keystrokes("right shift-right shift-right shift-right backspace");
    assert_eq!(text(&editor, cx), "甲丙");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "甲\n乙\n丙");
    assert!(editor.read_with(cx, |editor, _| !editor.is_modified()));
}

#[gpui_kit::test]
fn plain_text_with_line_breaks_becomes_paragraphs(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "一\r\n二\n三");
    let count = editor.read_with(cx, |editor, _| editor.document().blocks().len());
    assert_eq!(count, 3);
    assert_eq!(text(&editor, cx), "一\n二\n三");
}

#[gpui_kit::test]
fn an_mcp_edit_keeps_the_cursor_on_its_text_and_undoes_first(cx: &mut TestAppContext) {
    use kernova_document::Origin;

    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "正文");
    let first = editor.read_with(cx, |editor, _| editor.document().blocks()[0].id);

    // An MCP client adds a heading above and text before the cursor.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor
                .edit_document(Origin::Mcp, window, cx, |tx| {
                    tx.insert_paragraphs(
                        None,
                        vec![Paragraph::with_text("标题").with_style(StyleId::heading(1))],
                    )?;
                    tx.insert_text(kernova_document::Position::new(first, 0), "新")
                })
                .unwrap();
        })
    });
    assert_eq!(text(&editor, cx), "标题\n新正文");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.selection().head.block, first);
        assert_eq!(editor.selection().head.offset, "新正文".len());
        assert_eq!(editor.undo_origin(), Some(Origin::Mcp));
        assert!(editor.is_modified());
    });

    // Typing goes where the cursor was, then Ctrl+Z undoes the typing, the
    // MCP edit and the earlier typing, in that order.
    type_text(&editor, cx, "。");
    assert_eq!(text(&editor, cx), "标题\n新正文。");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "标题\n新正文");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "正文");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "");
}

#[gpui_kit::test]
fn what_the_assistant_edits_for_a_request_is_one_step(cx: &mut TestAppContext) {
    use kernova_document::{Origin, RequestId, RequestState};

    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "正文");
    let request = RequestId::new();
    let edit = |cx: &mut VisualTestContext, new: &str| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor
                    .edit_document_for(request, by_ai(), window, cx, |tx| {
                        let start = tx.doc().start();
                        tx.insert_text(start, new)
                    })
                    .unwrap();
            })
        })
    };
    let state = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.request_state(request))
    };
    let take_back = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.take_back(request, window, cx))
        })
    };
    assert_eq!(state(cx), RequestState::Absent);
    assert!(!take_back(cx));
    edit(cx, "二");
    edit(cx, "一");
    assert_eq!(text(&editor, cx), "一二正文");
    assert_eq!(state(cx), RequestState::Ready);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.undo_origin(), Some(Origin::Ai))
    });

    // Taken back at once, with the cursor still after the text typed. That is
    // a step itself: Ctrl+Z brings it all back, and once more undoes it.
    assert!(take_back(cx));
    assert_eq!(text(&editor, cx), "正文");
    assert_eq!(state(cx), RequestState::Undone);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.selection().head.offset, "正文".len())
    });
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "一二正文");
    assert_eq!(state(cx), RequestState::Ready);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "正文");
    assert_eq!(state(cx), RequestState::Undone);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(state(cx), RequestState::Ready);

    // What is typed since stays, and the cursor with it.
    cx.simulate_keystrokes("ctrl-end");
    type_text(&editor, cx, "。");
    assert_eq!(text(&editor, cx), "一二正文。");
    assert_eq!(state(cx), RequestState::Ready);
    assert!(take_back(cx));
    assert_eq!(text(&editor, cx), "正文。");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.selection().head.offset, "正文。".len())
    });
    type_text(&editor, cx, "新");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "正文。");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "一二正文。");
}

#[gpui_kit::test]
fn undone_to_what_is_in_the_file_nothing_is_left_to_save(cx: &mut TestAppContext) {
    use kernova_document::RequestId;

    let (editor, cx) = open(cx, Document::new());
    let modified =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.is_modified());
    let save = |cx: &mut VisualTestContext| {
        editor.update(cx, |editor, cx| editor.mark_saved(editor.revision(), cx))
    };
    type_text(&editor, cx, "一");
    assert!(modified(cx));
    cx.simulate_keystrokes("ctrl-z");
    assert!(!modified(cx));
    cx.simulate_keystrokes("ctrl-y");
    save(cx);
    assert!(!modified(cx));
    cx.simulate_keystrokes("ctrl-z");
    assert!(modified(cx), "the file has the letter");
    cx.simulate_keystrokes("ctrl-y");
    assert!(!modified(cx));

    // Nor is there after a change of the assistant's is taken back.
    let request = RequestId::new();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let start = editor.document().start();
            let edit = editor.edit_document_for(request, by_ai(), window, cx, |tx| {
                tx.insert_text(start, "二")
            });
            edit.unwrap();
            assert!(editor.is_modified());
            assert!(editor.take_back(request, window, cx));
            assert!(!editor.is_modified());
        })
    });
    // What was recovered after a crash is in no file.
    editor.update(cx, |editor, cx| editor.mark_modified(cx));
    type_text(&editor, cx, "三");
    cx.simulate_keystrokes("ctrl-z");
    assert!(modified(cx));
}

#[gpui_kit::test]
fn what_the_assistant_wrote_and_was_typed_into_stays(cx: &mut TestAppContext) {
    use kernova_document::{Paragraph, RequestId, RequestState};

    let (editor, cx) = open(cx, Document::new());
    let request = RequestId::new();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let written = editor.edit_document_for(request, by_ai(), window, cx, |tx| {
                let first = tx.doc().start().block;
                tx.insert_paragraphs(Some(first), vec![Paragraph::with_text("写好的")])
            });
            written.unwrap();
        })
    });
    cx.simulate_keystrokes("ctrl-end");
    type_text(&editor, cx, "我加的");
    assert_eq!(text(&editor, cx), "\n写好的我加的");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.request_state(request), RequestState::Covered);
            assert!(!editor.take_back(request, window, cx));
        })
    });
    assert_eq!(text(&editor, cx), "\n写好的我加的");
}

#[gpui_kit::test]
fn a_failed_mcp_edit_changes_nothing(cx: &mut TestAppContext) {
    use kernova_document::{EditError, Origin};

    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "keep");
    let result = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.edit_document(Origin::Mcp, window, cx, |tx| {
                let start = tx.doc().start();
                tx.insert_text(start, "lost ")?;
                Err::<(), _>(EditError::Mismatch)
            })
        })
    });
    assert_eq!(result, Err(EditError::Mismatch));
    assert_eq!(text(&editor, cx), "keep");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.undo_origin(), Some(kernova_document::Origin::User))
    });
}

#[gpui_kit::test]
fn format_selection_sets_fonts_colors_and_sizes(cx: &mut TestAppContext) {
    use kernova_document::Color;

    let (editor, cx) = open(cx, Document::new());
    // At a cursor, the formatting applies to what is typed next.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.format_selection(window, cx, |props| props.font_size = Some(16.0))
        })
    });
    type_text(&editor, cx, "大字");
    editor.read_with(cx, |editor, _| {
        let formatting = editor.formatting();
        assert_eq!(formatting.font_size, 16.0);
        assert!(formatting.east_asian);
        let paragraph = &editor.document().blocks()[0];
        let run = &paragraph.as_paragraph().unwrap().runs[0];
        assert_eq!(run.props.font_size, Some(16.0));
    });

    // On a selection, quick successive changes, as while dragging a color
    // slider, are one undo step.
    cx.simulate_keystrokes("ctrl-a");
    for shade in [0x40, 0x80, 0xC0] {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.format_selection(window, cx, |props| {
                    props.color = Some(Color::rgb(shade, 0, 0));
                    props.font_family_east_asia = Some("SimHei".into());
                })
            })
        });
    }
    editor.read_with(cx, |editor, _| {
        let formatting = editor.formatting();
        assert_eq!(formatting.color, Some(Color::rgb(0xC0, 0, 0)));
        assert_eq!(formatting.font_family_east_asia.as_deref(), Some("SimHei"));
    });
    cx.simulate_keystrokes("ctrl-z");
    editor.read_with(cx, |editor, _| {
        let formatting = editor.formatting();
        assert_eq!(formatting.color, None);
        assert_eq!(formatting.font_family_east_asia, None);
        assert_eq!(editor.document().plain_text(), "大字");
    });
}

#[gpui_kit::test]
fn search_steps_through_matches_and_replaces_them(cx: &mut TestAppContext) {
    let doc = doc_of(
        vec![
            Paragraph::with_text("苹果和香蕉"),
            Paragraph::with_text("Apple 苹果 apple"),
        ],
        &[],
    );
    let (editor, cx) = open(cx, doc);
    let status = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            editor
                .search_status()
                .map(|status| (status.current, status.count))
        })
    };
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("苹果", false, cx)));
    assert_eq!(status(&editor, cx), Some((None, 2)));

    let next = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.select_next_match(window, cx)))
    };
    let previous = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.select_previous_match(window, cx))
        })
    };
    assert!(next(&editor, cx));
    assert_eq!(status(&editor, cx), Some((Some(0), 2)));
    assert!(next(&editor, cx));
    assert_eq!(status(&editor, cx), Some((Some(1), 2)));
    // Past the last match, the search goes round to the first.
    assert!(next(&editor, cx));
    assert_eq!(status(&editor, cx), Some((Some(0), 2)));
    assert!(previous(&editor, cx));
    assert_eq!(status(&editor, cx), Some((Some(1), 2)));

    // Matches follow edits; typing a new match adds one.
    cx.simulate_keystrokes("ctrl-end");
    type_text(&editor, cx, "苹果");
    assert_eq!(status(&editor, cx), Some((None, 3)));

    // A paragraph broken inside a match loses it until that is undone.
    cx.simulate_keystrokes("left enter");
    assert_eq!(status(&editor, cx), Some((None, 2)));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(status(&editor, cx), Some((None, 3)));

    // Replacing the selected match moves on to the next one.
    assert!(next(&editor, cx));
    let replaced = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.replace_match("梨", window, cx))
    });
    assert!(replaced);
    assert_eq!(text(&editor, cx), "梨和香蕉\nApple 苹果 apple苹果");
    assert_eq!(status(&editor, cx), Some((Some(0), 2)));

    // Replacing all is one step to undo; case is ignored unless asked.
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("APPLE", false, cx)));
    let count = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_all_matches("桃", window, cx)
        })
    });
    assert_eq!(count, 2);
    assert_eq!(text(&editor, cx), "梨和香蕉\n桃 苹果 桃苹果");
    assert_eq!(status(&editor, cx), Some((None, 0)));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "梨和香蕉\nApple 苹果 apple苹果");

    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("", false, cx)));
    assert_eq!(status(&editor, cx), None);
}

/// Each paragraph's text with its cell as (row, column) indices, if any.
fn cells(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
) -> Vec<(String, Option<(usize, usize)>)> {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        doc.paragraphs()
            .map(|(_, p)| {
                let cell = p
                    .cell
                    .and_then(|cell| doc.table(cell.table)?.cell_index(cell));
                (p.text(), cell)
            })
            .collect()
    })
}

#[gpui_kit::test]
fn tab_moves_through_a_table_and_adds_a_row_at_its_end(cx: &mut TestAppContext) {
    use kernova_editor::TableCommand;
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "前");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert_table(1, 2, window, cx)));
    type_text(&editor, cx, "甲");
    cx.simulate_keystrokes("tab");
    type_text(&editor, cx, "乙");
    // Tab in the last cell adds a row.
    cx.simulate_keystrokes("tab");
    type_text(&editor, cx, "丙");
    assert_eq!(
        cells(&editor, cx),
        [
            ("前".into(), None),
            ("甲".into(), Some((0, 0))),
            ("乙".into(), Some((0, 1))),
            ("丙".into(), Some((1, 0))),
            (String::new(), Some((1, 1))),
            (String::new(), None),
        ]
    );
    // Backspace at the start of a cell joins nothing; Enter stays in it.
    cx.simulate_keystrokes("home backspace");
    assert_eq!(cells(&editor, cx)[3], ("丙".into(), Some((1, 0))));
    cx.simulate_keystrokes("end enter");
    type_text(&editor, cx, "丁");
    assert_eq!(cells(&editor, cx)[4], ("丁".into(), Some((1, 0))));
    // Shift+Tab selects the cell before, so typing replaces its text.
    cx.simulate_keystrokes("up shift-tab");
    type_text(&editor, cx, "乙二");
    assert_eq!(cells(&editor, cx)[2], ("乙二".into(), Some((0, 1))));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.table_command(TableCommand::InsertColumnRight, window, cx)
        })
    });
    let grid: Vec<Option<(usize, usize)>> = cells(&editor, cx).into_iter().map(|c| c.1).collect();
    assert_eq!(
        grid,
        [
            None,
            Some((0, 0)),
            Some((0, 1)),
            Some((0, 2)),
            Some((1, 0)),
            Some((1, 0)),
            Some((1, 1)),
            Some((1, 2)),
            None
        ]
    );
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.table_command(TableCommand::DeleteTable, window, cx)
        })
    });
    assert_eq!(text(&editor, cx), "前\n");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(cells(&editor, cx).len(), 9);
}

#[gpui_kit::test]
fn cells_selected_together_are_merged_and_split(cx: &mut TestAppContext) {
    use kernova_editor::TableCommand;
    let (editor, cx) = open(cx, Document::new());
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert_table(2, 2, window, cx)));
    type_text(&editor, cx, "甲");
    cx.simulate_keystrokes("tab");
    type_text(&editor, cx, "乙");
    // From the end of the first cell into the second.
    cx.simulate_keystrokes("shift-tab end shift-right shift-right");
    assert!(editor.read_with(cx, |editor, _| {
        editor.formatting().table.unwrap().spans_cells
    }));
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.table_command(TableCommand::MergeCells, window, cx)
        })
    });
    assert_eq!(
        cells(&editor, cx)[..3],
        [
            ("甲".into(), Some((0, 0))),
            ("乙".into(), Some((0, 0))),
            (String::new(), Some((1, 0))),
        ]
    );
    assert!(editor.read_with(cx, |editor, _| editor.formatting().table.unwrap().merged));
    // Tab skips the covered cell.
    cx.simulate_keystrokes("tab");
    type_text(&editor, cx, "丙");
    assert_eq!(cells(&editor, cx)[2], ("丙".into(), Some((1, 0))));
    cx.simulate_keystrokes("up");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.table_command(TableCommand::SplitCell, window, cx)
        })
    });
    assert_eq!(cells(&editor, cx)[2], (String::new(), Some((0, 1))));
}

/// The text of a document's headers and footers, a line for each paragraph,
/// with `#` for a field.
fn page_texts(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Vec<String> {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let texts = doc.stories().map(|(story, _)| {
            let paragraphs = doc.story(story).unwrap().iter();
            let texts = paragraphs.map(|block| block.as_paragraph().unwrap().text());
            texts.collect::<Vec<_>>().join("|")
        });
        texts.map(|text| text.replace(IMAGE_CHAR, "#")).collect()
    })
}

fn edit_header(editor: &Entity<Editor>, page: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.edit_page_text(PageEdge::Header, page, window, cx)
        })
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn headers_are_edited_on_the_page_like_the_text(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, Document::new());
    type_text(&editor, cx, "正文");
    edit_header(&editor, 0, cx);
    assert!(editor.read_with(cx, |editor, _| editor.is_editing_page_text()));
    // Typing goes to the header, not to the body, and so does all else that
    // the body takes.
    cx.simulate_input("报告");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.insert_field(FieldKind::PageNumber.into(), window, cx)
        })
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("第二行");
    cx.simulate_keystrokes("shift-home ctrl-b");
    assert_eq!(page_texts(&editor, cx), ["报告#|第二行"]);
    assert_eq!(text(&editor, cx), "正文");
    let bold = editor.read_with(cx, |editor, _| editor.formatting().bold);
    assert!(bold);
    // The cursor stays in it.
    cx.simulate_keystrokes("ctrl-end right down ctrl-a");
    let selected = editor.read_with(cx, |editor, _| editor.selection().range());
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        assert_eq!(
            doc.story_of(selected.start.block),
            doc.story_of(selected.end.block)
        );
        assert_ne!(selected.start.block, doc.start().block);
        assert_eq!(selected.end.offset, "第二行".len());
    });
    // Escape goes back to where the cursor was in the body.
    cx.simulate_keystrokes("escape");
    assert!(!editor.read_with(cx, |editor, _| editor.is_editing_page_text()));
    type_text(&editor, cx, "完");
    assert_eq!(text(&editor, cx), "正文完");
    // Undo goes to the header it changes, and out of it again.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert!(editor.read_with(cx, |editor, _| editor.is_editing_page_text()));
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(page_texts(&editor, cx), [""; 0]);
    assert_eq!(text(&editor, cx), "正文");
    cx.run_until_parked();
    assert!(!editor.read_with(cx, |editor, _| editor.is_editing_page_text()));
}

#[gpui_kit::test]
fn a_header_only_looked_at_leaves_no_trace(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("正文")], &[]));
    let before = editor.read_with(cx, |editor, _| editor.document().clone());
    edit_header(&editor, 0, cx);
    assert_eq!(page_texts(&editor, cx), [""]);
    cx.simulate_keystrokes("right escape");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.document(), &before);
        assert!(!editor.is_modified() && !editor.can_undo());
    });
    // An edit by another counts as one after the empty header, which then
    // stays, and each is undone by itself.
    edit_header(&editor, 0, cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let start = editor.document().start();
            let edit =
                editor.edit_document(Origin::Ai, window, cx, |tx| tx.insert_text(start, "AI "));
            edit.unwrap();
        })
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(text(&editor, cx), "AI 正文");
    assert_eq!(page_texts(&editor, cx), [""]);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    editor.read_with(cx, |editor, _| assert_eq!(editor.document(), &before));
}

#[gpui_kit::test]
fn each_section_can_have_headers_of_its_own(cx: &mut TestAppContext) {
    let paragraphs = ["封面", "第一章", "第二章"].map(Paragraph::with_text);
    let mut doc = doc_of(paragraphs.into(), &[]);
    let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
    doc.edit(Origin::User, |tx| {
        tx.insert_section_break(Position::new(ids[1], 0), SectionStart::NextPage)?;
        tx.insert_section_break(Position::new(ids[2], 0), SectionStart::NextPage)
    })
    .unwrap();
    let (editor, cx) = open(cx, doc);
    let place = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.page_text_place().unwrap())
    };
    // The header of a page in the last section is that of all of them.
    edit_header(&editor, 2, cx);
    cx.simulate_input("书名");
    let at = place(cx);
    assert_eq!((at.section, at.sections, at.linked), (2, 3, Some(true)));
    // Its own starts with the same text and changes by itself.
    let link = |linked: bool, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_page_text_linked(linked, window, cx)
            })
        });
    };
    link(false, cx);
    assert_eq!(place(cx).linked, Some(false));
    cx.simulate_keystrokes("end");
    cx.simulate_input("二");
    let mut texts = page_texts(&editor, cx);
    texts.sort();
    assert_eq!(texts, ["书名", "书名二"]);

    let go = |forward: bool, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.go_to_section_page_text(forward, window, cx)
            })
        });
    };
    go(false, cx);
    assert_eq!((place(cx).section, place(cx).linked), (1, Some(true)));
    go(false, cx);
    assert_eq!((place(cx).section, place(cx).linked), (0, None));
    // The first page of the first section gets an empty one of its own.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_different_first_page(true, window, cx)
        })
    });
    assert_eq!(place(cx).kind, PageKind::First);
    cx.simulate_input("封");
    let mut texts = page_texts(&editor, cx);
    texts.sort();
    assert_eq!(texts, ["书名", "书名二", "封"]);
    go(true, cx);
    go(true, cx);
    link(true, cx);
    assert_eq!((place(cx).section, place(cx).linked), (2, Some(true)));
    cx.simulate_keystrokes("end");
    cx.simulate_input("！");
    assert!(page_texts(&editor, cx).contains(&"书名！".to_owned()));
}

/// Whether the pages of each section are turned.
fn turned(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Vec<bool> {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let sections = doc.section_spans().into_iter();
        let turned = sections.map(|span| doc.section(span.id).unwrap().page.is_landscape());
        turned.collect()
    })
}

#[gpui_kit::test]
fn the_paper_turns_for_the_part_asked_for(cx: &mut TestAppContext) {
    let paragraphs = ["一", "二", "三", "四"].map(Paragraph::with_text);
    let (editor, cx) = open(cx, doc_of(paragraphs.into(), &[]));
    let turn = |scope: PageScope, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                let mut settings = editor.page_settings();
                settings.page = settings.page.with_landscape(true);
                editor.set_page_settings(scope, settings, window, cx)
            })
        });
        cx.run_until_parked();
    };
    let scopes = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.page_scopes());
    assert_eq!(
        scopes(cx),
        (
            vec![PageScope::FromCursor, PageScope::Document],
            PageScope::Document
        )
    );
    // The paragraphs selected, whole, get pages of their own in one step.
    cx.simulate_keystrokes("down shift-down shift-right");
    turn(PageScope::Selection, cx);
    assert_eq!(turned(&editor, cx), [false, true, false]);
    let text = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.document().plain_text())
    };
    assert_eq!(text(cx), "一\n二\n三\n四");
    assert_eq!(editor.read_with(cx, |editor, _| editor.page_count()), 3);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(turned(&editor, cx), [false]);

    // From within a paragraph on, its rest goes along.
    cx.simulate_keystrokes("ctrl-home end");
    cx.simulate_input("二分");
    cx.simulate_keystrokes("left");
    turn(PageScope::FromCursor, cx);
    assert_eq!(text(cx), "一二\n分\n二\n三\n四");
    assert_eq!(turned(&editor, cx), [false, true]);
    // The cursor went along, so this is about the second section.
    let back = |page: kernova_document::PageSetup| page.with_landscape(false);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.change_page(back, window, cx));
    });
    assert_eq!(turned(&editor, cx), [false, false]);
    turn(PageScope::Section, cx);
    assert_eq!(turned(&editor, cx), [false, true]);
    turn(PageScope::Document, cx);
    assert_eq!(turned(&editor, cx), [true, true]);
    let (_, usual) = scopes(cx);
    assert_eq!(usual, PageScope::Section);
}

#[gpui_kit::test]
fn page_numbers_go_in_and_come_out_again(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("正文")], &[]));
    let number = |edge: PageEdge, template: &str, cx: &mut VisualTestContext| {
        let text = PageText::from_template(template, Alignment::Center);
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.insert_page_number(edge, &text, window, cx)
            })
        });
        cx.run_until_parked();
    };
    let numbered = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.has_page_numbers());
    assert!(!numbered(cx));
    number(PageEdge::Footer, "第 {page} 页，共 {pages} 页", cx);
    assert_eq!(page_texts(&editor, cx), ["第 # 页，共 # 页"]);
    // The cursor is after it.
    cx.simulate_input("。");
    assert_eq!(page_texts(&editor, cx), ["第 # 页，共 # 页。"]);
    // Another takes its place.
    number(PageEdge::Footer, "{page}", cx);
    assert_eq!(page_texts(&editor, cx), ["#"]);
    edit_header(&editor, 0, cx);
    cx.simulate_input("报告");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.insert_field(FieldKind::PageNumber.into(), window, cx);
            editor.set_page_numbering(Some(3), NumberFormat::LowerRoman, window, cx);
        })
    });
    assert_eq!(page_texts(&editor, cx), ["报告#", "#"]);
    assert!(numbered(cx));

    // The number goes from the header; the footer had no more than that.
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.remove_page_numbers(window, cx)));
    assert!(!numbered(cx));
    let shown = editor.read_with(cx, |editor, _| {
        let section = editor.section();
        (section.headers.usual.is_some(), section.footers.usual)
    });
    assert_eq!(shown, (true, None));
    assert!(page_texts(&editor, cx).contains(&"报告".to_owned()));
    cx.simulate_keystrokes("ctrl-z");
    assert!(numbered(cx));
}

#[gpui_kit::test]
fn picture_edits_change_one_occurrence_and_undo_its_resource(cx: &mut TestAppContext) {
    use kernova_document::{ImageData, ImageFormat, InlineImage, Run, RunProps};
    let image = || {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(80, 40)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        ImageData::new(ImageFormat::Png, png.into_inner())
    };
    let mut builder = Document::builder();
    let id = builder.add_image(image());
    let picture = InlineImage {
        placement: None,
        image: id,
        width: 60.,
        height: 30.,
    };
    let props = RunProps {
        image: Some(Box::new(picture)),
        ..RunProps::default()
    };
    builder.push(Paragraph::new().with_run(Run::styled(IMAGE_CHAR.to_string().repeat(2), props)));
    let (editor, cx) = open(cx, builder.build());
    cx.simulate_keystrokes("ctrl-end shift-left");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.selected_picture(), Some(picture));
            editor.resize_picture(120., 60., window, cx);
            editor.replace_picture(image(), window, cx);
            let new = editor.selected_picture().unwrap();
            assert_eq!((new.width, new.height), (120., 60.));
            assert_ne!(new.image, id);
            assert_eq!(editor.document().images().len(), 2);
            let paragraph = editor
                .document()
                .paragraph(editor.selection().head.block)
                .unwrap();
            assert_eq!(paragraph.images().next(), Some((0, picture)));
        })
    });
    cx.simulate_keystrokes("ctrl-z");
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.document().images().len(), 1);
        let shown = editor.selected_picture().unwrap();
        assert_eq!((shown.image, shown.width, shown.height), (id, 120., 60.));
    });
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        editor.read_with(cx, |e, _| e.selected_picture()),
        Some(picture)
    );
    cx.simulate_keystrokes("ctrl-y ctrl-y ctrl-a");
    assert!(editor.read_with(cx, |e, _| e.selected_picture()).is_none());
}

#[gpui_kit::test]
fn a_header_picture_can_be_positioned_on_the_second_sheet_and_undone(cx: &mut TestAppContext) {
    use kernova_document::{ImageData, PictureWrap, WrapSide};
    let (editor, cx) = open(
        cx,
        doc_of(vec![Paragraph::with_text("第一页\u{c}第二页")], &[]),
    );
    edit_header(&editor, 1, cx);
    let bytes = kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.insert_picture(ImageData::from_bytes(bytes).unwrap(), window, cx);
            editor.select_previous_picture(window, cx);
            editor.resize_picture(60., 30., window, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            assert!(editor.can_float_picture());
            editor.set_picture_wrap(Some(PictureWrap::Square), window, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_picture_wrap_side(WrapSide::Right, window, cx);
            editor.position_picture(92., 130., window, cx);
        })
    });
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        let (x, y) = editor.picture_position().unwrap();
        assert!(
            (x - 92.).abs() < 0.01 && (y - 130.).abs() < 0.01,
            "{x}, {y}"
        );
        assert_eq!(
            editor.selected_picture().unwrap().placement.unwrap().side,
            WrapSide::Right
        );
        assert!(editor.is_editing_page_text());
        assert_eq!(editor.document().plain_text(), "第一页\u{c}第二页");
    });
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    assert!(editor.read_with(cx, |e, _| e.selected_picture().unwrap().placement.is_none()));
}

#[gpui_kit::test]
fn headers_hold_tables_and_pictures(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("正文")], &[]));
    edit_header(&editor, 0, cx);
    let png = {
        // One black pixel.
        let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
        kernova_document::base64::decode(data).unwrap()
    };
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let picture = kernova_document::ImageData::from_bytes(png).unwrap();
            editor.insert_picture(picture, window, cx);
            editor.insert_table(1, 2, window, cx);
        })
    });
    cx.run_until_parked();
    cx.simulate_input("左");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("右");
    let texts = page_texts(&editor, cx);
    assert_eq!(texts.len(), 1);
    assert!(
        texts[0].contains("#") && texts[0].contains("左|右"),
        "{texts:?}"
    );
    // The body has none of it.
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.document().plain_text(), "正文");
        assert!(editor.is_editing_page_text());
    });
    cx.simulate_keystrokes("escape ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(page_texts(&editor, cx), Vec::<String>::new());
}

#[gpui_kit::test]
fn section_breaks_go_in_the_text_only(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("前后")], &[]));
    let cut = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.insert_section_break(SectionStart::OddPage, window, cx)
            })
        });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("right");
    cut(cx);
    assert_eq!(turned(&editor, cx).len(), 2);
    // The second section starts on the third page; the page between is
    // blank.
    cx.simulate_input("新");
    let state = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            (editor.document().plain_text(), editor.current_page())
        })
    };
    assert_eq!(state(cx).0, "前\n新后");
    edit_header(&editor, 0, cx);
    cut(cx);
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(turned(&editor, cx).len(), 2);
    assert_eq!(state(cx).0, "前\n新后");
    cx.simulate_keystrokes("escape");
    // Backspace at its start takes the break away again.
    cx.simulate_keystrokes("left backspace");
    assert_eq!(state(cx).0, "前新后");
    assert_eq!(turned(&editor, cx).len(), 1);
}

/// The left indents of the document's paragraphs, in points.
fn left_indents(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Vec<Option<f32>> {
    editor.read_with(cx, |editor, _| {
        editor
            .document()
            .paragraphs()
            .map(|(_, p)| p.props.indent_left)
            .collect()
    })
}

#[gpui_kit::test]
fn ctrl_m_indents_by_two_characters_and_back(cx: &mut TestAppContext) {
    let doc = doc_of(
        vec![
            Paragraph::with_text("第一段"),
            Paragraph::with_text("第二段"),
        ],
        &[],
    );
    let (editor, cx) = open(cx, doc);
    let step = 2.0 * editor.read_with(cx, |editor, _| editor.character_width());
    assert!(step > 0.0);
    // Both paragraphs, selected together, move as one step to undo.
    cx.simulate_keystrokes("ctrl-a ctrl-m ctrl-m");
    assert_eq!(
        left_indents(&editor, cx),
        [Some(2.0 * step), Some(2.0 * step)]
    );
    cx.simulate_keystrokes("ctrl-shift-m");
    assert_eq!(left_indents(&editor, cx), [Some(step), Some(step)]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(
        left_indents(&editor, cx),
        [Some(2.0 * step), Some(2.0 * step)]
    );
    // It stops at the margin.
    cx.simulate_keystrokes("ctrl-shift-m ctrl-shift-m ctrl-shift-m");
    assert_eq!(left_indents(&editor, cx), [Some(0.0), Some(0.0)]);
}

#[gpui_kit::test]
fn ctrl_m_moves_list_items_a_level_deeper(cx: &mut TestAppContext) {
    let list = ListRef {
        list: kernova_document::ListId(1),
        level: 0,
    };
    let doc = doc_of(
        vec![Paragraph::with_text("第一项").with_list(list)],
        &[ListDef::bullet()],
    );
    let (editor, cx) = open(cx, doc);
    cx.simulate_keystrokes("ctrl-m");
    let level = |editor: &Entity<Editor>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            editor
                .document()
                .paragraphs()
                .map(|(_, p)| p.list.map(|list| list.level))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(level(&editor, cx), [Some(1)]);
    assert_eq!(left_indents(&editor, cx), [None]);
    cx.simulate_keystrokes("ctrl-shift-m");
    assert_eq!(level(&editor, cx), [Some(0)]);
}

#[gpui_kit::test]
fn line_spacing_applies_to_the_selected_paragraphs(cx: &mut TestAppContext) {
    use kernova_document::LineSpacing;
    let doc = doc_of(
        vec![Paragraph::with_text("一"), Paragraph::with_text("二")],
        &[],
    );
    let (editor, cx) = open(cx, doc);
    // The style's spacing, until the paragraphs have their own.
    assert_ne!(
        editor.read_with(cx, |editor, _| editor.formatting().line_spacing),
        LineSpacing::Multiple(1.5)
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_line_spacing(LineSpacing::Multiple(1.5), window, cx)
        })
    });
    let spacings: Vec<_> = editor.read_with(cx, |editor, _| {
        editor
            .document()
            .paragraphs()
            .map(|(_, p)| p.props.line_spacing)
            .collect()
    });
    assert_eq!(spacings, [Some(LineSpacing::Multiple(1.5)); 2]);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.formatting().line_spacing),
        LineSpacing::Multiple(1.5)
    );
}

/// Each run of the first paragraph: its text and its link.
fn links_of(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Vec<(String, Option<String>)> {
    editor.read_with(cx, |editor, _| {
        let (_, paragraph) = editor.document().paragraphs().next().expect("a paragraph");
        paragraph
            .runs
            .iter()
            .map(|run| (run.text.clone(), run.props.link.clone()))
            .collect()
    })
}

fn set_link(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    text: Option<&str>,
    address: Option<&str>,
) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_link(
                text.map(str::to_owned),
                address.map(str::to_owned),
                window,
                cx,
            )
        })
    });
}

#[gpui_kit::test]
fn a_selection_becomes_a_link_and_typing_after_it_does_not(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("访问官网")], &[]));
    // Select 官网.
    cx.simulate_keystrokes("ctrl-end shift-left shift-left");
    set_link(&editor, cx, None, Some("https://a.example"));
    let link = Some("https://a.example".to_owned());
    assert_eq!(
        links_of(&editor, cx),
        [("访问".into(), None), ("官网".into(), link.clone())]
    );
    // Typed right after the link, the text stays out of it.
    cx.simulate_keystrokes("ctrl-end");
    type_text(&editor, cx, "。");
    assert_eq!(
        links_of(&editor, cx),
        [
            ("访问".into(), None),
            ("官网".into(), link),
            ("。".into(), None)
        ]
    );
}

#[gpui_kit::test]
fn the_link_at_the_cursor_is_edited_whole(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("访问官网")], &[]));
    cx.simulate_keystrokes("ctrl-end shift-left shift-left");
    set_link(&editor, cx, None, Some("https://a.example"));
    // A cursor inside the link: the draft is the whole link.
    cx.simulate_keystrokes("ctrl-end left");
    let draft =
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.link_draft(window, cx)));
    assert_eq!(draft.text.as_deref(), Some("官网"));
    assert_eq!(draft.address.as_deref(), Some("https://a.example"));
    // New text and address replace it.
    set_link(&editor, cx, Some("主页"), Some("https://b.example"));
    assert_eq!(
        links_of(&editor, cx),
        [
            ("访问".into(), None),
            ("主页".into(), Some("https://b.example".to_owned()))
        ]
    );
    assert_eq!(text(&editor, cx), "访问主页");
    // Taking the link away leaves the text.
    cx.simulate_keystrokes("ctrl-end left");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.link_draft(window, cx)));
    set_link(&editor, cx, None, None);
    assert_eq!(links_of(&editor, cx), [("访问主页".into(), None)]);
    // And all of it is undone a step at a time.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&editor, cx), "访问主页");
    assert_eq!(
        links_of(&editor, cx)[1].1.as_deref(),
        Some("https://b.example")
    );
}

#[gpui_kit::test]
fn a_link_put_in_at_the_cursor_shows_its_address(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(vec![Paragraph::with_text("见 ")], &[]));
    cx.simulate_keystrokes("ctrl-end");
    set_link(&editor, cx, None, Some("https://a.example"));
    assert_eq!(text(&editor, cx), "见 https://a.example");
    // The cursor is after the link, out of it.
    type_text(&editor, cx, "。");
    assert_eq!(links_of(&editor, cx).last(), Some(&("。".into(), None)));
}

#[gpui_kit::test]
fn edits_of_an_ai_are_tracked_where_that_is_wanted(cx: &mut TestAppContext) {
    for (says_so, always) in [(false, false), (true, false), (false, true)] {
        let mut doc = Document::new();
        doc.edit(Origin::User, |tx| {
            tx.update_settings(|settings| settings.track_changes = says_so)?;
            tx.insert_text(tx.doc().start(), "一二三")
        })
        .unwrap();
        let (editor, cx) = open(cx, doc);
        let request = kernova_document::RequestId::new();
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                let start = editor.document().start();
                let first = Range::new(start, Position::new(start.block, 3));
                let by = EditBy { always, ..by_ai() };
                editor
                    .edit_document_for(request, by, window, cx, |tx| tx.delete(first))
                    .unwrap();
            });
        });
        editor.update(cx, |editor, _| {
            let tracked = editor.document().tracked_changes();
            let by: Vec<_> = tracked.iter().map(|it| it.by.author.name()).collect();
            let wanted: &[&str] = if says_so || always {
                &["AI 助手"]
            } else {
                &[]
            };
            assert_eq!(by, wanted);
            let seen = editor.document().shown(View::Final);
            assert_eq!(seen.plain_text(), "二三");
        });
    }
}
