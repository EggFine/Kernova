//! What becomes of an edit when others come before it: people who change a
//! presentation at the same time, and an earlier change taken back under
//! later ones.

use kernova_history::{Priority, Side as Whose};
use kernova_slides::*;
use std::mem::size_of_val;

fn edit<T>(
    pres: &mut Presentation,
    f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
) -> (T, Transaction) {
    pres.edit(Origin::User, f).unwrap()
}

/// A slide with a box, which says `text`, and a picture in front of it.
fn start(text: &str) -> (Presentation, SlideId, ShapeId) {
    let mut pres = Presentation::new();
    let ((slide, shape), _) = edit(&mut pres, |tx| {
        let slide = tx.add_slide(0, Layout::Blank)?;
        let shape = tx.add_geometry(slide, "rect", Frame::new(0, 0, 100, 100))?;
        tx.set_text(shape, text)?;
        tx.add_text_box(slide, Frame::new(10, 10, 50, 50), "前面")?;
        Ok((slide, shape))
    });
    (pres, slide, shape)
}

/// Two people edit the same presentation at once; what both see in the end.
fn together(
    start: &Presentation,
    a: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    b: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
) -> Presentation {
    let (mut one, mut two) = (start.clone(), start.clone());
    let ((), a) = edit(&mut one, a);
    let ((), b) = edit(&mut two, b);
    let priority = Priority {
        left: Whose::A,
        wins: Whose::A,
    };
    let (a, b) = a.meet(&b, priority);
    one.apply(&b).unwrap();
    two.apply(&a).unwrap();
    assert!(one == two);
    one
}

fn geometry(pres: &Presentation, shape: ShapeId) -> &Geometry {
    match &pres.shape(shape).unwrap().kind {
        ShapeKind::Geometry(geometry) => geometry,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_keeps_what_they_did_to_one_shape() {
    let (pres, _, shape) = start("公司年报");
    let red = Color::rgb(255, 0, 0);
    let after = together(
        &pres,
        |tx| {
            tx.set_fill(shape, red)?;
            tx.set_text(shape, "公司的年报")
        },
        |tx| {
            tx.update_shape(shape, |shape| {
                shape.frame.width = 300;
                shape.frame.rotation = 30.0;
            })?;
            tx.set_outline(shape, None)?;
            tx.format_text(shape, |format| format.bold = Some(true))
        },
    );
    let own = after.shape(shape).unwrap();
    assert_eq!((own.frame.width, own.frame.rotation), (300, 30.0));
    let geometry = geometry(&after, shape);
    assert_eq!(
        (geometry.fill.color(), &geometry.outline),
        (Some(red), &None)
    );
    assert_eq!(geometry.text.plain_text(), "公司的年报");
    let bold: Vec<_> = geometry.text.runs().map(|run| run.format.bold).collect();
    assert_eq!(bold, [Some(true), None, Some(true)]);
}

#[test]
fn slides_and_shapes_all_find_their_place() {
    let (mut pres, slide, shape) = start("");
    let (more, _) = edit(&mut pres, |tx| {
        let more: Result<Vec<_>, _> = (1..4).map(|at| tx.add_slide(at, Layout::Blank)).collect();
        more
    });
    // One moves the last slide to the front, the other takes the second out
    // and sends the shape behind... in front of the other one.
    let after = together(
        &pres,
        |tx| {
            tx.move_slide(more[2], 0)?;
            tx.set_fill(shape, Color::BLACK)
        },
        |tx| {
            tx.delete_slide(more[0])?;
            tx.reorder_shape(shape, ZOrder::Front)
        },
    );
    let order: Vec<_> = after.slides().iter().map(|slide| slide.id).collect();
    assert_eq!(order, [more[2], slide, more[1]]);
    let shapes = &after.slide(slide).unwrap().shapes;
    assert_eq!(shapes.last().map(|shape| shape.id), Some(shape));
    assert_eq!(geometry(&after, shape).fill.color(), Some(Color::BLACK));
}

#[test]
fn cells_of_one_table_are_their_own() {
    let (mut pres, slide, _) = start("");
    let (table, _) = edit(&mut pres, |tx| {
        tx.add_table(slide, 3, 3, Frame::new(0, 0, 900, 900))
    });
    let after = together(
        &pres,
        |tx| {
            tx.set_cell_text(table, 0, 0, "一")?;
            tx.update_cell(table, 1, 1, |cell| {
                (cell.row_span, cell.column_span) = (2, 2)
            })
        },
        |tx| {
            tx.set_cell_text(table, 2, 0, "二")?;
            tx.update_cell(table, 0, 0, |cell| cell.fill = Some(Color::WHITE.into()))?;
            // Overlaps with the cells merged on the other side.
            tx.update_cell(table, 2, 1, |cell| cell.column_span = 2)
        },
    );
    let ShapeKind::Table(table) = &after.shape(table).unwrap().kind else {
        panic!("a table")
    };
    assert_eq!(table.rows[0].cells[0].text.plain_text(), "一");
    assert_eq!(table.rows[2].cells[0].text.plain_text(), "二");
    assert!(table.rows[0].cells[0].fill.is_some());
    assert_eq!(table.rows[1].cells[1].row_span, 2);
    assert_eq!(table.rows[2].cells[1].column_span, 1);
}

#[test]
fn taking_back_a_request_leaves_what_was_done_since() {
    let (mut pres, slide, shape) = start("第一季度");
    let before = pres.clone();
    let mut history = History::default();
    let request = RequestId::new();
    let (added, made) = edit(&mut pres, |tx| {
        tx.set_text(shape, "第一季度增长了两成")?;
        tx.set_fill(shape, Color::BLACK)?;
        tx.add_slide(1, Layout::Blank)
    });
    history.record_for(request, made);
    let ((), later) = edit(&mut pres, |tx| {
        tx.set_text(shape, "2026 年第一季度增长了两成")?;
        tx.set_name(shape, "标题")?;
        tx.set_notes(slide, "讲慢一点")
    });
    history.record(later);
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.take_back(request, &mut pres).unwrap().unwrap();
    let geometry = geometry(&pres, shape);
    assert_eq!(geometry.text.plain_text(), "2026 年第一季度");
    assert_ne!(geometry.fill.color(), Some(Color::BLACK));
    assert_eq!(pres.shape(shape).unwrap().name, "标题");
    assert_eq!(pres.slide(slide).unwrap().notes, "讲慢一点");
    assert!(pres.slide(added).is_none());
    while history.undo(&mut pres).unwrap().is_some() {}
    assert!(pres == before);

    // Once someone has worked on what it made, it stays.
    let request = RequestId::new();
    let (added, made) = edit(&mut pres, |tx| tx.add_slide(1, Layout::Title));
    history.record_for(request, made);
    let ((), later) = edit(&mut pres, |tx| tx.set_notes(added, "我写的"));
    history.record(later);
    assert_eq!(history.request_state(request), RequestState::Covered);
}

#[test]
fn small_changes_are_small_records() {
    let long = "很长的一段文字。".repeat(500);
    let (mut pres, _, shape) = start(&long);
    // Typed letters are one change of the letters alone.
    let mut history = History::default();
    let mut text = long.clone();
    for letter in ["a", "b", "c"] {
        text.push_str(letter);
        let ((), typed) = edit(&mut pres, |tx| tx.set_text(shape, &text));
        history.record_merged(typed);
    }
    let undone = history.undo(&mut pres).unwrap().unwrap();
    let [Step::Text { delta, .. }] = undone.steps.as_slice() else {
        panic!("{:?}", undone.steps);
    };
    let [TextOp::Keep(kept), TextOp::Delete(letters)] = delta.ops() else {
        panic!("{delta:?}");
    };
    assert_eq!(*kept, long.len());
    assert_eq!(letters, &[Piece::Run(TextRun::new("abc"))]);
    // A drag is one change of where the shape is, and nothing if it comes
    // back.
    for x in [10, 20, 30] {
        let ((), dragged) = edit(&mut pres, |tx| {
            tx.set_frame(shape, Frame::new(x, 0, 100, 100))
        });
        history.record_merged(dragged);
    }
    let undone = history.undo(&mut pres).unwrap().unwrap();
    let [Step::SetShape { change, .. }] = undone.steps.as_slice() else {
        panic!("{:?}", undone.steps);
    };
    assert_eq!(
        change.old,
        ShapeAttribute::Frame(FrameAttribute::Position(30, 0))
    );
    assert!(size_of_val(&undone.steps[0]) + size_of_val(&**change) < 1024);
}

#[test]
fn two_dress_one_picture() {
    let mut pres = Presentation::new();
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x03\0\0\0\x02\x08\x06\0\0\0";
    let (id, _) = edit(&mut pres, |tx| {
        let slide = tx.add_slide(0, Layout::Blank)?;
        tx.insert_picture(slide, png.to_vec(), None)
    });
    let line = Outline::new(Color::BLACK, 38_100);
    let brighter = |by: f32| {
        move |tx: &mut Tx<'_>| tx.update_picture(id, |picture| picture.look.colors.brightness = by)
    };
    let look = |pres: &Presentation| match &pres.shape(id).unwrap().kind {
        ShapeKind::Picture(picture) => picture.look.clone(),
        other => panic!("{other:?}"),
    };
    let after = together(
        &pres,
        |tx| {
            brighter(0.2)(tx)?;
            tx.set_outline(id, Some(line.clone()))
        },
        |tx| {
            tx.update_picture(id, |picture| {
                picture.look.colors.contrast = 0.4;
                picture.crop.left = 0.1;
            })
        },
    );
    let own = look(&after);
    assert_eq!((own.colors.brightness, own.colors.contrast), (0.2, 0.4));
    assert_eq!(own.outline, Some(line.clone()));

    // One is taken back under the other.
    let ((), first) = edit(&mut pres, brighter(0.2));
    edit(&mut pres, |tx| tx.set_outline(id, Some(line.clone())));
    pres.apply(&first.inverted()).unwrap();
    let own = look(&pres);
    assert_eq!((own.colors.brightness, own.outline), (0.0, Some(line)));
}
