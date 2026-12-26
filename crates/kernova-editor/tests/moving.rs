//! Moving paragraphs with the keyboard, and selected text with the mouse.

use gpui_kit::{
    Entity, EntityInputHandler as _, Focusable, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, VisualTestContext, point, px,
};
use kernova_document::{
    Document, Moment, Origin, Paragraph, Position, Stamp, TableDef, TrackedKind,
};
use kernova_editor::{Editor, Selection};
use std::cmp::Ordering;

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
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    let at = Moment::new(1_800_000_000, 480);
    editor.update(cx, |editor, _| {
        editor.set_writer(move |_| Stamp::new("甲", at));
    });
    cx.run_until_parked();
    (editor, cx)
}

fn track(editor: &Entity<Editor>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.track_changes(true, window, cx));
    });
    cx.run_until_parked();
}

/// The text of the paragraphs, `-` before those that were taken out and `+`
/// before those that were put in, and `[` and `]` around what is selected.
fn shown(editor: &Entity<Editor>, cx: &VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| {
        let doc = editor.document();
        let Selection { anchor, head, .. } = editor.selection();
        let (start, end) = match doc.compare(anchor, head) {
            Some(Ordering::Greater) => (head, anchor),
            _ => (anchor, head),
        };
        let paragraphs = doc.paragraphs().map(|(id, paragraph)| {
            let mut text = paragraph.text();
            if end.block == id {
                text.insert(end.offset, ']');
            }
            if start.block == id {
                text.insert(start.offset, '[');
            }
            let is_out = |run: &kernova_document::Run| run.props.deleted().is_some();
            let is_in = |run: &kernova_document::Run| run.props.inserted().is_some();
            let sign = match (
                paragraph.runs.iter().any(is_out),
                paragraph.runs.iter().any(is_in),
            ) {
                (true, _) => "-",
                (false, true) => "+",
                _ => "",
            };
            format!("{sign}{text}")
        });
        paragraphs.collect::<Vec<_>>().join(" ")
    })
}

/// Selects from one place to another, each a block and an offset there, as
/// the arrow keys do.
fn select(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    from: (usize, usize),
    to: (usize, usize),
) {
    let steps = |(block, offset): (usize, usize)| {
        editor.read_with(cx, |editor, _| {
            let paragraphs = editor.document().paragraphs();
            let texts: Vec<String> = paragraphs.map(|(_, p)| p.text()).collect();
            let before = texts[..block].iter().map(|text| text.chars().count() + 1);
            before.sum::<usize>() + texts[block][..offset].chars().count()
        })
    };
    let (start, end) = (steps(from), steps(to));
    let keys = [
        vec!["ctrl-home"],
        vec!["right"; start],
        vec!["shift-right"; end - start],
    ];
    cx.simulate_keystrokes(&keys.concat().join(" "));
}

/// Where a character of the text is in the window: its left edge, half way
/// down. The selection goes elsewhere for that.
fn place(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    block: usize,
    offset: usize,
) -> Point<Pixels> {
    select(editor, cx, (block, offset), (block, offset));
    let bounds = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let at = editor.selected_text_range(false, window, cx).unwrap().range;
            editor.bounds_for_range(at, Default::default(), window, cx)
        })
    });
    let bounds = bounds.unwrap();
    point(bounds.left(), bounds.center().y)
}

/// Drags what is selected from one place to another: a block and an offset.
fn drag_selected(
    editor: &Entity<Editor>,
    cx: &mut VisualTestContext,
    selected: [(usize, usize); 2],
    to: (usize, usize),
    with: Modifiers,
) {
    let (first, offset) = selected[0];
    let from = place(editor, cx, first, offset) + point(px(4.), px(0.));
    let to = place(editor, cx, to.0, to.1);
    select(editor, cx, selected[0], selected[1]);
    drag(cx, from, to, with);
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, with: Modifiers) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let half = point((from.x + to.x) / 2., (from.y + to.y) / 2.);
    for at in [half, to] {
        cx.simulate_mouse_move(at, Some(MouseButton::Left), with);
    }
    cx.simulate_mouse_up(to, MouseButton::Left, with);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn picture_drag_uses_zoom_and_grab_point_and_commits_only_at_drop(cx: &mut TestAppContext) {
    use kernova_document::{ImageData, InlineImage, PictureWrap};
    let mut doc = Document::new();
    let at = doc.start();
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
    doc.edit(Origin::User, |tx| {
        let data = ImageData::from_bytes(kernova_document::base64::decode(png).unwrap()).unwrap();
        let image = tx.add_image(data)?;
        let after = tx.insert_image(
            at,
            InlineImage {
                image,
                width: 90.,
                height: 60.,
                placement: None,
            },
        )?;
        tx.insert_text(after, "正文随图片位置重新排列。")
    })
    .unwrap();
    let (editor, cx) = open_document(cx, doc);
    editor.update(cx, |editor, cx| editor.set_zoom(0.75, cx));
    cx.run_until_parked();
    // At 75%, one screen pixel is one typographic point.
    let from = place(&editor, cx, 0, 0) + point(px(18.), px(3.));
    let to = from + point(px(130.), px(36.));
    let pos = |cx: &VisualTestContext| editor.read_with(cx, |e, _| e.picture_position().unwrap());
    let current =
        |cx: &VisualTestContext| editor.read_with(cx, |e, _| e.selected_picture().unwrap());
    let count = |cx: &VisualTestContext| {
        editor.read_with(cx, |e, _| {
            e.document()
                .paragraphs()
                .map(|(_, p)| p.images().count())
                .sum::<usize>()
        })
    };
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    let initial = pos(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), none);
    assert!(current(cx).placement.is_none());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    assert_eq!(pos(cx), initial);
    drag(cx, from, to, none);
    let after = pos(cx);
    assert!((after.0 - initial.0 - 130.).abs() < 0.01 && (after.1 - initial.1 - 36.).abs() < 0.01);
    assert_eq!(current(cx).placement.unwrap().wrap, PictureWrap::Square);
    let copies = cx.update(|_, cx| Modifiers::secondary_key(cx));
    drag(cx, to, to + point(px(36.), px(94.)), copies);
    assert_eq!(count(cx), 2);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(count(cx), 1);
    assert_eq!(pos(cx), after);
    cx.simulate_keystrokes("ctrl-z");
    assert!(current(cx).placement.is_none());
    assert_eq!(pos(cx), initial);

    // A drag landing three screen pixels from the left text margin
    // snaps back to the margin. Alt keeps the exact pointer coordinate.
    let near = from + point(px(3.), px(84.));
    drag(cx, from, near, none);
    assert!((pos(cx).0 - initial.0).abs() < 0.01);
    cx.simulate_keystrokes("ctrl-z");
    drag(cx, from, near, Modifiers { alt: true, ..none });
    assert!((pos(cx).0 - initial.0 - 3.).abs() < 0.01);
}

#[gpui_kit::test]
fn picture_layer_commands_keep_the_anchor_and_are_atomic(cx: &mut TestAppContext) {
    use kernova_document::{IMAGE_CHAR, ImageData, InlineImage, PicturePlacement, PictureWrap};
    use kernova_editor::PictureOrder;
    let mut doc = Document::new();
    let mut at = doc.start();
    let bytes = kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
    doc.edit(Origin::User, |tx| {
        let image = tx.add_image(ImageData::from_bytes(bytes).unwrap())?;
        for _ in 0..3 {
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width: 120.,
                    height: 90.,
                    placement: Some(PicturePlacement::on_page(75., 110., PictureWrap::Front)),
                },
            )?;
        }
        Ok(())
    })
    .unwrap();
    let (editor, cx) = open_document(cx, doc);
    select(&editor, cx, (0, 0), (0, IMAGE_CHAR.len_utf8()));
    let stack = |cx: &VisualTestContext| {
        editor.read_with(cx, |e, _| {
            let mut layers = e
                .document()
                .paragraphs()
                .next()
                .unwrap()
                .1
                .images()
                .map(|(at, p)| (p.placement.unwrap().layer, at / IMAGE_CHAR.len_utf8()))
                .collect::<Vec<_>>();
            layers.sort();
            layers.into_iter().map(|(_, at)| at).collect::<Vec<_>>()
        })
    };
    for (order, expected) in [
        (PictureOrder::Forward, [1, 0, 2]),
        (PictureOrder::Front, [1, 2, 0]),
        (PictureOrder::Backward, [1, 0, 2]),
        (PictureOrder::Back, [0, 1, 2]),
    ] {
        cx.update(|w, cx| editor.update(cx, |e, cx| e.reorder_picture(order, w, cx)));
        cx.run_until_parked();
        assert_eq!(stack(cx), expected);
        assert_eq!(editor.read_with(cx, |e, _| e.selection().anchor.offset), 0);
    }
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(stack(cx), [1, 0, 2]);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(stack(cx), [0, 1, 2]);
}

#[gpui_kit::test]
fn paragraphs_move_past_their_neighbours(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一", "二", "三", "四"]);
    select(&editor, cx, (1, 3), (1, 3));
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(shown(&editor, cx), "一 三 二[] 四");
    cx.simulate_keystrokes("alt-shift-down alt-shift-down");
    assert_eq!(shown(&editor, cx), "一 三 四 二[]");
    cx.simulate_keystrokes("alt-shift-up alt-shift-up alt-shift-up alt-shift-up");
    assert_eq!(shown(&editor, cx), "二[] 一 三 四");
    // Those that are selected go together, and one only up to its start
    // does not.
    select(&editor, cx, (0, 0), (2, 0));
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(shown(&editor, cx), "三 [二 一 ]四");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(shown(&editor, cx), "[二 一 ]三 四");
}

#[gpui_kit::test]
fn a_moved_paragraph_is_marked_as_moved_while_changes_are_tracked(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一一", "二", "三", "四"]);
    track(&editor, cx);
    select(&editor, cx, (0, 3), (0, 3));
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(shown(&editor, cx), "-一一 二 +一[]一 三 四");
    let moved = [TrackedKind::MovedAway, TrackedKind::MovedHere];
    assert_eq!(kinds(&editor, cx), moved);
    // The same one goes on from there, and it is still one move.
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(shown(&editor, cx), "-一一 二 三 +一[]一 四");
    cx.simulate_keystrokes("alt-shift-up alt-shift-up");
    assert_eq!(shown(&editor, cx), "+一[]一 -一一 二 三 四");
    assert_eq!(kinds(&editor, cx).len(), 2);
    let ends = editor.read_with(cx, |editor, _| {
        let changes = editor.tracked_changes();
        (editor.other_end(&changes[0]), changes[1].clone())
    });
    assert_eq!(ends.0, Some(ends.1));
}

#[gpui_kit::test]
fn a_paragraph_goes_past_a_table_whole_and_in_a_cell_stays_there(cx: &mut TestAppContext) {
    let mut builder = Document::builder();
    for text in ["一", "二", "三"] {
        builder.push(Paragraph::with_text(text));
    }
    let mut doc = builder.build();
    let first = doc.blocks()[0].id;
    doc.edit(Origin::User, |tx| {
        tx.insert_table(Position::new(first, 3), TableDef::new(2, 1, 200.))?;
        let cells: Vec<_> = tx.doc().blocks()[1..3]
            .iter()
            .map(|block| block.id)
            .collect();
        tx.insert_text(Position::new(cells[0], 0), "甲")?;
        let second = tx.split_block(Position::new(cells[0], 3))?;
        tx.insert_text(second, "乙")?;
        tx.insert_text(Position::new(cells[1], 0), "丙")
    })
    .unwrap();
    let (editor, cx) = open_document(cx, doc);
    assert_eq!(shown(&editor, cx), "[]一 甲 乙 丙 二 三");
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(shown(&editor, cx), "甲 乙 丙 []一 二 三");
    cx.simulate_keystrokes("alt-shift-up");
    assert_eq!(shown(&editor, cx), "[]一 甲 乙 丙 二 三");
    select(&editor, cx, (2, 0), (2, 0));
    cx.simulate_keystrokes("alt-shift-up");
    assert_eq!(shown(&editor, cx), "一 []乙 甲 丙 二 三");
    cx.simulate_keystrokes("alt-shift-up");
    assert_eq!(shown(&editor, cx), "一 []乙 甲 丙 二 三");
    cx.simulate_keystrokes("alt-shift-down alt-shift-down");
    assert_eq!(shown(&editor, cx), "一 甲 []乙 丙 二 三");
}

#[gpui_kit::test]
fn selected_text_goes_where_it_is_dragged(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三四五六", "七八九"]);
    let none = Modifiers::default();
    // On in the same paragraph, back, and into another.
    drag_selected(&editor, cx, [(0, 3), (0, 6)], (0, 12), none);
    assert_eq!(shown(&editor, cx), "一三四[二]五六 七八九");
    drag_selected(&editor, cx, [(0, 9), (0, 12)], (0, 0), none);
    assert_eq!(shown(&editor, cx), "[二]一三四五六 七八九");
    drag_selected(&editor, cx, [(0, 0), (0, 3)], (1, 3), none);
    assert_eq!(shown(&editor, cx), "一三四五六 七[二]八九");
    // One step takes it back.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(shown(&editor, cx), "[二]一三四五六 七八九");
    // With Ctrl it is a copy.
    let copies = cx.update(|_, cx| Modifiers::secondary_key(cx));
    drag_selected(&editor, cx, [(0, 0), (0, 3)], (1, 3), copies);
    assert_eq!(shown(&editor, cx), "二一三四五六 七[二]八九");
    // Over the end of a paragraph, which goes along.
    drag_selected(&editor, cx, [(0, 15), (1, 3)], (0, 3), none);
    assert_eq!(shown(&editor, cx), "二[六 七]一三四五二八九");
}

#[gpui_kit::test]
fn a_click_on_selected_text_puts_the_cursor_there(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三四五六"]);
    let (at, to) = (place(&editor, cx, 0, 9), place(&editor, cx, 0, 18));
    select(&editor, cx, (0, 3), (0, 15));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "一[二三四五]六");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "一二三[]四五六");
    // Escape leaves what is being dragged where it is.
    select(&editor, cx, (0, 3), (0, 15));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "一[二三四五]六");
}

fn kinds(editor: &Entity<Editor>, cx: &VisualTestContext) -> Vec<TrackedKind> {
    editor.read_with(cx, |editor, _| {
        let changes = editor.tracked_changes();
        changes.iter().map(|change| change.kind).collect()
    })
}

#[gpui_kit::test]
fn whole_paragraphs_are_dragged_as_paragraphs(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一", "二", "三", "四"]);
    let (none, first_two) = (Modifiers::default(), [(0, 0), (2, 0)]);
    drag_selected(&editor, cx, first_two, (3, 0), none);
    assert_eq!(shown(&editor, cx), "三 [一 二 ]四");
    cx.simulate_keystrokes("ctrl-z");
    // As they are after a triple click, without the end of the last.
    drag_selected(&editor, cx, [(1, 0), (1, 3)], (0, 0), none);
    assert_eq!(shown(&editor, cx), "[二] 一 三 四");
    cx.simulate_keystrokes("ctrl-z");
    let copies = cx.update(|_, cx| Modifiers::secondary_key(cx));
    drag_selected(&editor, cx, first_two, (3, 3), copies);
    assert_eq!(shown(&editor, cx), "一 二 三 四 [一 二]");
    cx.simulate_keystrokes("ctrl-z");
    // In the middle of a text they are text.
    let (from, to) = ([(0, 0), (1, 0)], (2, 0));
    drag_selected(&editor, cx, [(2, 0), (3, 0)], (0, 0), none);
    assert_eq!(shown(&editor, cx), "[三 ]一 二 四");
    cx.simulate_keystrokes("ctrl-z");
    track(&editor, cx);
    drag_selected(&editor, cx, from, to, none);
    assert_eq!(shown(&editor, cx), "-一 二 +[一 ]三 四");
    assert_eq!(
        kinds(&editor, cx),
        [TrackedKind::MovedAway, TrackedKind::MovedHere]
    );
}

#[gpui_kit::test]
fn a_whole_paragraph_dropped_in_a_text_leaves_no_empty_one(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二", "三", "四"]);
    drag_selected(&editor, cx, [(1, 0), (1, 3)], (0, 3), Modifiers::default());
    assert_eq!(shown(&editor, cx), "一[三]二 四");
    drag_selected(&editor, cx, [(1, 0), (1, 3)], (0, 6), Modifiers::default());
    assert_eq!(shown(&editor, cx), "一三[四]二 ");
}

#[gpui_kit::test]
fn text_dragged_while_changes_are_tracked_stays_marked(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &["一二三四五六"]);
    track(&editor, cx);
    drag_selected(&editor, cx, [(0, 3), (0, 6)], (0, 12), Modifiers::default());
    let runs = editor.read_with(cx, |editor, _| {
        let paragraph = editor.document().paragraphs().next().unwrap().1;
        let runs = paragraph.runs.iter().map(|run| run.text.clone());
        runs.collect::<Vec<_>>()
    });
    assert_eq!(runs, ["一", "二", "三四", "二", "五六"]);
    assert_eq!(
        kinds(&editor, cx),
        [TrackedKind::Deleted, TrackedKind::Inserted]
    );
}
