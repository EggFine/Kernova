//! Tracked changes, reviewed as a person reviews them.

use super::super::Workspace;
use super::super::ribbon::tests::{open, press, settle};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, MouseButton, Pixels, TestAppContext,
    VisualTestContext, Window, point, px,
};
use kernova_document::{
    BlockId, Comment, Document, Moment, Origin, Paragraph, Position, Range, Stamp, StyleId,
    TableDef, TrackedKind,
};
use kernova_editor::layout::Markup;
use kernova_editor::{Editor, TableCommand};
use std::time::Duration;

/// Wide enough for the notes beside a page, and not.
const WIDE: f32 = 1300.;
const NARROW: f32 = 960.;

fn editor(workspace: &Entity<Workspace>, cx: &impl AppContext) -> Entity<Editor> {
    cx.read_entity(workspace, |workspace, _| workspace.editor.clone())
}

fn read<R>(workspace: &Entity<Workspace>, cx: &TestAppContext, f: impl FnOnce(&Editor) -> R) -> R {
    let editor = editor(workspace, cx);
    cx.read(|cx| f(editor.read(cx)))
}

fn text(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<String> {
    read(workspace, cx, |editor| {
        let paragraphs = editor.document().paragraphs();
        paragraphs.map(|(_, paragraph)| paragraph.text()).collect()
    })
}

fn kinds(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<TrackedKind> {
    read(workspace, cx, |editor| {
        editor
            .tracked_changes()
            .iter()
            .map(|change| change.kind)
            .collect()
    })
}

fn by(name: &str) -> Stamp {
    let at: Moment = "2026-12-01T09:30:00+08:00".parse().unwrap();
    Stamp::new(name, at)
}

fn part(block: BlockId, from: usize, to: usize) -> Range {
    Range::new(Position::new(block, from), Position::new(block, to))
}

/// 甲 put 新 in the first line, 乙 took 旧 out of the second, and 甲 made the
/// third bold.
fn changed() -> Document {
    let mut builder = Document::builder();
    for line in ["第一行", "旧的第二行", "第三行", "第四行"] {
        builder.push(Paragraph::with_text(line));
    }
    let mut doc = builder.build();
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    let mut edit = |who: &str, f: &dyn Fn(&mut kernova_document::Tx<'_>)| {
        doc.edit_by(Origin::User, by(who), |tx| {
            f(tx);
            Ok(())
        })
        .unwrap();
    };
    edit("甲", &|tx| {
        tx.insert_text(Position::new(blocks[0], 0), "新").unwrap();
    });
    edit("乙", &|tx| {
        tx.delete(part(blocks[1], 0, 3)).unwrap();
    });
    edit("甲", &|tx| {
        tx.format_text(part(blocks[2], 0, 9), |props| props.bold = Some(true))
            .unwrap();
    });
    doc
}

async fn show(
    doc: Document,
    width: f32,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, workspace) = open(width, cx).await;
    editor(&workspace, cx).update(cx, |editor, cx| editor.set_document(doc, cx));
    act(window, cx, |window, cx| {
        window.click("ribbon-tab-review", cx)
    });
    (window, workspace)
}

fn act(window: AnyWindowHandle, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App)) {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .expect("window is open");
    settle(window, cx);
}

fn click(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    act(window, cx, |window, cx| window.click(id, cx));
}

fn bounds(id: &str, window: AnyWindowHandle, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
    let id = id.to_owned();
    cx.update_window(window, |_, window, _| {
        window.try_find(id).map(|found| found.bounds())
    })
    .expect("window is open")
}

/// Rests the pointer in the middle of a change for a while.
fn rest_on(
    change: usize,
    for_ms: u64,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let place = read(workspace, cx, |editor| {
        let change = &editor.tracked_changes()[change];
        editor.place_of_change(change, point(px(0.), px(0.)))
    });
    move_to(place.expect("it shows").center(), for_ms, window, cx);
}

fn move_to(
    at: gpui_kit::Point<Pixels>,
    for_ms: u64,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) {
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_mouse_move(at, None, Default::default());
    cx.executor().advance_clock(Duration::from_millis(for_ms));
    settle(window, cx);
}

#[gpui_kit::test]
async fn typing_with_tracking_on_is_signed_with_the_persons_name(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    act(window, cx, |window, cx| window.input("原文", cx));
    assert!(bounds("tracking-status", window, cx).is_none());
    press(window, "ctrl-shift-e", cx);
    assert!(read(&workspace, cx, Editor::tracks_changes));
    assert!(bounds("tracking-status", window, cx).is_some());
    act(window, cx, |window, cx| window.input("新字", cx));
    let me = cx.update(|cx| crate::author::me(cx));
    read(&workspace, cx, |editor| {
        let changes = editor.tracked_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].by.author, me);
        assert!(changes[0].by.at.is_some());
    });
    click("tracking-status", window, cx);
    assert!(!read(&workspace, cx, Editor::tracks_changes));
}

#[gpui_kit::test]
async fn the_ribbon_goes_through_the_changes_and_accepts_and_rejects(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    let selected = |cx: &TestAppContext| {
        read(&workspace, cx, |editor| {
            let (range, changes) = (editor.selection().range(), editor.tracked_changes());
            changes.iter().position(|change| change.range == range)
        })
    };
    click("next-change", window, cx);
    assert_eq!(selected(cx), Some(0));
    assert!(
        bounds("change-card", window, cx).is_some(),
        "its card is open"
    );
    click("accept", window, cx);
    assert_eq!(
        kinds(&workspace, cx),
        [TrackedKind::Deleted, TrackedKind::Formatted]
    );
    assert_eq!(selected(cx), Some(0), "on to the next");
    click("reject", window, cx);
    assert_eq!(kinds(&workspace, cx), [TrackedKind::Formatted]);
    assert_eq!(
        text(&workspace, cx),
        ["新第一行", "旧的第二行", "第三行", "第四行"]
    );
    click("accept", window, cx);
    assert!(kinds(&workspace, cx).is_empty());
    assert!(bounds("change-card", window, cx).is_none());
    // Each is a step to undo.
    press(window, "ctrl-z", cx);
    assert_eq!(kinds(&workspace, cx), [TrackedKind::Formatted]);
    press(window, "ctrl-z", cx);
    assert_eq!(
        kinds(&workspace, cx),
        [TrackedKind::Deleted, TrackedKind::Formatted]
    );
}

#[gpui_kit::test]
async fn going_to_a_change_shows_it_in_whichever_view(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    for markup in [Markup::Simple, Markup::None, Markup::Original] {
        act(window, cx, |window, cx| {
            workspace.update(cx, |this, cx| this.set_markup(markup, window, cx))
        });
        click("previous-change", window, cx);
        assert_eq!(read(&workspace, cx, Editor::markup), Markup::All);
        assert!(bounds("change-card", window, cx).is_some());
    }
}

#[gpui_kit::test]
async fn a_card_opens_where_the_pointer_rests_and_can_be_reached(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), NARROW, cx).await;
    rest_on(1, 200, &workspace, window, cx);
    assert!(bounds("change-card", window, cx).is_none(), "not at once");
    move_to(point(px(300.), px(700.)), 1000, window, cx);
    assert!(bounds("change-card", window, cx).is_none(), "it went by");
    rest_on(1, 400, &workspace, window, cx);
    let card = bounds("change-card", window, cx).expect("it opens");
    // Off the text and onto the card in time.
    move_to(card.center(), 1000, window, cx);
    assert!(bounds("change-card", window, cx).is_some());
    move_to(point(px(300.), px(700.)), 1000, window, cx);
    assert!(bounds("change-card", window, cx).is_none(), "it closes");
    rest_on(1, 400, &workspace, window, cx);
    click("reject-change", window, cx);
    assert_eq!(
        kinds(&workspace, cx),
        [TrackedKind::Inserted, TrackedKind::Formatted]
    );
    assert!(bounds("change-card", window, cx).is_none());
}

#[gpui_kit::test]
async fn typing_and_going_elsewhere_close_the_card(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    click("next-change", window, cx);
    assert!(bounds("change-card", window, cx).is_some());
    press(window, "down", cx);
    assert!(bounds("change-card", window, cx).is_none());
    rest_on(0, 400, &workspace, window, cx);
    assert!(bounds("change-card", window, cx).is_some());
    act(window, cx, |window, cx| window.input("字", cx));
    assert!(bounds("change-card", window, cx).is_none());
}

/// The name of the note about the only formatted text.
fn note(workspace: &Entity<Workspace>, cx: &TestAppContext) -> String {
    read(workspace, cx, |editor| {
        let changes = editor.tracked_changes();
        let is_formatted = |kind| kind == TrackedKind::Formatted;
        let change = changes.iter().find(|change| is_formatted(change.kind));
        let start = change.unwrap().range.start;
        format!("note-{}-{}-Formatted", start.block, start.offset)
    })
}

#[gpui_kit::test]
async fn what_was_formatted_is_noted_beside_the_page(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    let id = note(&workspace, cx);
    let place = |cx: &TestAppContext| {
        read(&workspace, cx, |editor| {
            let changes = editor.tracked_changes();
            let change = changes.last().unwrap();
            editor
                .place_of_change(change, point(px(0.), px(0.)))
                .unwrap()
        })
    };
    let noted = bounds(&id, window, cx).expect("a note shows");
    let on = place(cx);
    assert!(
        (noted.center().y - on.center().y).abs() < px(3.),
        "by its line"
    );
    assert!(noted.left() > on.right());
    let clicked = id.clone();
    act(window, cx, move |window, cx| window.click(clicked, cx));
    assert!(bounds("change-card", window, cx).is_some());
    // Only while all the markup shows, and it is not turned off.
    act(window, cx, |window, cx| {
        workspace.update(cx, |this, cx| this.set_markup(Markup::Simple, window, cx))
    });
    assert!(bounds(&id, window, cx).is_none());
    act(window, cx, |window, cx| {
        workspace.update(cx, |this, cx| {
            this.set_markup(Markup::All, window, cx);
            this.editor
                .update(cx, |editor, cx| editor.show_formatting_changes(false, cx));
        })
    });
    assert!(bounds(&id, window, cx).is_none());
}

#[gpui_kit::test]
async fn a_note_makes_way_for_a_comment(cx: &mut TestAppContext) {
    let mut doc = changed();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    let said = Paragraph::with_text("意见").with_style(StyleId::COMMENT_TEXT);
    let (_, transaction) = doc
        .edit(Origin::User, |tx| {
            tx.add_comment(part(blocks[2], 0, 9), Comment::new(by("乙")), vec![said])
        })
        .unwrap();
    assert!(!transaction.is_empty());
    let (window, workspace) = show(doc, WIDE, cx).await;
    let thread = read(&workspace, cx, |editor| editor.comment_threads()[0].id);
    let card = bounds(&format!("comment-{thread}"), window, cx).expect("the card shows");
    let id = note(&workspace, cx);
    let noted = bounds(&id, window, cx).expect("the note shows");
    assert!(noted.top() >= card.bottom() || noted.bottom() <= card.top());
}

#[gpui_kit::test]
async fn nothing_is_typed_in_the_text_as_it_was(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    act(window, cx, |window, cx| {
        workspace.update(cx, |this, cx| this.set_markup(Markup::Original, window, cx))
    });
    let before = text(&workspace, cx);
    act(window, cx, |window, cx| window.input("字", cx));
    assert_eq!(text(&workspace, cx), before);
    act(window, cx, |window, cx| {
        assert_eq!(window.notifications(cx).len(), 1, "it is said why");
    });
}

#[gpui_kit::test]
async fn all_are_accepted_or_rejected_at_once(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    act(window, cx, |window, cx| {
        workspace.update(cx, |this, cx| this.resolve_all_and_stop(false, window, cx))
    });
    assert!(kinds(&workspace, cx).is_empty());
    assert!(!read(&workspace, cx, Editor::tracks_changes));
    assert_eq!(
        text(&workspace, cx),
        ["第一行", "旧的第二行", "第三行", "第四行"]
    );
}

#[gpui_kit::test]
async fn the_menu_of_a_change_accepts_it_and_no_card_opens_under_it(cx: &mut TestAppContext) {
    let (window, workspace) = show(changed(), WIDE, cx).await;
    let place = read(&workspace, cx, |editor| {
        let change = &editor.tracked_changes()[1];
        editor.place_of_change(change, point(px(0.), px(0.)))
    });
    let at = place.expect("it shows").center();
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_mouse_down(at, MouseButton::Right, Default::default());
    visual.simulate_mouse_up(at, MouseButton::Right, Default::default());
    settle(window, cx);
    move_to(at, 1000, window, cx);
    assert!(bounds("change-card", window, cx).is_none());
    press(window, "up", cx);
    press(window, "up", cx);
    press(window, "enter", cx);
    assert_eq!(
        text(&workspace, cx),
        ["新第一行", "的第二行", "第三行", "第四行"]
    );
}

/// 甲 moved the first line behind the second, and 乙 took the first row out
/// of a table after them and put one in at its end.
fn moved_and_rows() -> Document {
    let mut builder = Document::builder();
    for line in ["第一行", "第二行", "第三行"] {
        builder.push(Paragraph::with_text(line));
    }
    let mut doc = builder.build();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    let mut table = None;
    doc.edit(Origin::User, |tx| {
        tx.insert_table(Position::new(blocks[2], 9), TableDef::new(3, 2, 300.))?;
        table = tx.doc().tables().keys().next().copied();
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    let table = table.unwrap();
    doc.edit_by(Origin::User, by("甲"), |tx| {
        tx.move_blocks(blocks[0], blocks[0], Some(blocks[1]))
    })
    .unwrap();
    doc.edit_by(Origin::User, by("乙"), |tx| {
        let first = tx.doc().table(table).unwrap().rows[0].id;
        tx.remove_rows(table, &[first])?;
        tx.insert_rows(table, 3, 1).map(drop)
    })
    .unwrap();
    doc
}

#[gpui_kit::test]
async fn a_card_leads_from_one_end_of_a_move_to_the_other(cx: &mut TestAppContext) {
    let (window, workspace) = show(moved_and_rows(), WIDE, cx).await;
    let told = |cx: &TestAppContext| {
        read(&workspace, cx, |editor| {
            let change = editor.change_here().unwrap();
            super::describe(editor.document(), &change)
        })
    };
    click("next-change", window, cx);
    assert_eq!(told(cx), "已移动“第一行”，原来在这里");
    click("go-to-other-end", window, cx);
    assert_eq!(told(cx), "已移动“第一行”到这里");
    assert!(bounds("change-card", window, cx).is_some());
    click("go-to-other-end", window, cx);
    assert_eq!(told(cx), "已移动“第一行”，原来在这里");
    // Accepting one end is accepting both.
    click("accept-change", window, cx);
    assert_eq!(text(&workspace, cx)[..3], ["第二行", "第一行", "第三行"]);
    let left = kinds(&workspace, cx);
    assert_eq!(left, [TrackedKind::Deleted, TrackedKind::Inserted]);
}

#[gpui_kit::test]
async fn rows_have_cards_though_they_have_no_text(cx: &mut TestAppContext) {
    let (window, workspace) = show(moved_and_rows(), WIDE, cx).await;
    let told = read(&workspace, cx, |editor| {
        let changes = editor.tracked_changes();
        let told = changes[2..].iter();
        let told = told.map(|change| super::describe(editor.document(), change));
        told.collect::<Vec<_>>()
    });
    assert_eq!(told, ["删除了表格的 1 行", "插入了表格的 1 行"]);
    // Anywhere in the row.
    let first = read(&workspace, cx, |editor| {
        let change = &editor.tracked_changes()[2];
        editor.place_of_change(change, point(px(0.), px(0.)))
    });
    let at = first.expect("it shows");
    move_to(point(at.left() + px(60.), at.center().y), 400, window, cx);
    assert!(bounds("change-card", window, cx).is_some());
    click("reject-change", window, cx);
    assert_eq!(kinds(&workspace, cx).len(), 3);
    let rows = read(&workspace, cx, |editor| {
        let doc = editor.document();
        let table = doc.tables().values().next().unwrap();
        let rows = table.rows.iter();
        rows.map(|row| (row.inserted().is_some(), row.deleted().is_some()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        rows,
        [
            (false, false),
            (false, false),
            (false, false),
            (true, false)
        ]
    );
}

#[gpui_kit::test]
async fn a_step_that_is_no_tracked_change_is_said_for_a_while(cx: &mut TestAppContext) {
    let (window, workspace) = show(moved_and_rows(), WIDE, cx).await;
    press(window, "ctrl-end", cx);
    press(window, "up", cx);
    let command = |command: TableCommand, cx: &mut TestAppContext| {
        act(window, cx, |window, cx| {
            editor(&workspace, cx)
                .update(cx, |editor, cx| editor.table_command(command, window, cx))
        })
    };
    command(TableCommand::InsertRowBelow, cx);
    assert_eq!(kinds(&workspace, cx).len(), 5, "the cursor is in the table");
    assert!(bounds("untracked-status", window, cx).is_none());
    command(TableCommand::InsertColumnRight, cx);
    assert!(bounds("untracked-status", window, cx).is_some());
    cx.executor().advance_clock(Duration::from_secs(7));
    settle(window, cx);
    assert!(bounds("untracked-status", window, cx).is_none());
    // While changes are not tracked there is nothing to say.
    press(window, "ctrl-shift-e", cx);
    command(TableCommand::ToggleBorders, cx);
    assert!(bounds("untracked-status", window, cx).is_none());
}
