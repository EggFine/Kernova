//! What becomes of changes to charts and shapes when others come before
//! them: each setting is changed by itself.

use kernova_chart::ChartKind;
use kernova_chart::model::{Look, Series, Title};
use kernova_shapes::text::TextBody;
use kernova_sheet::*;

fn at(cell: &str) -> Corner {
    Corner {
        cell: cell.parse().unwrap(),
        ..Corner::default()
    }
}

fn over(from: &str, to: &str) -> Anchor {
    Anchor::Cells {
        from: at(from),
        to: at(to),
    }
}

fn edit(book: &mut Workbook, f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>) -> Transaction {
    book.edit(Origin::User, f).unwrap().1
}

/// Sales of two things in A1:C4, and a chart of them over E2:K14.
fn with_chart() -> (Workbook, ObjectId) {
    let mut book = Workbook::new();
    let sheet = book.active();
    edit(&mut book, |tx| {
        for (row, line) in ["季度,手机,平板", "一,1,2", "二,3,4", "三,5,6"]
            .iter()
            .enumerate()
        {
            for (col, text) in line.split(',').enumerate() {
                tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
            }
        }
        Ok(())
    });
    let kind = ChartKind::ColumnClustered;
    let of = book
        .chart_range(sheet, "A1:C4".parse().unwrap(), kind)
        .unwrap();
    let chart = book.new_chart(&of, kind, 9.0).unwrap();
    let object = Object::new("", over("E2", "K14"), ObjectKind::Chart(Box::new(chart)));
    let (id, _) = book
        .edit(Origin::User, |tx| tx.add_object(sheet, object))
        .unwrap();
    (book, id)
}

fn with_shape(text: &str) -> (Workbook, ObjectId) {
    let mut book = Workbook::new();
    let sheet = book.active();
    let mut shape = SheetShape::default();
    shape.geometry.text = TextBody::from_text(text);
    let object = Object::new("", over("B2", "D6"), ObjectKind::Shape(Box::new(shape)));
    let (id, _) = book
        .edit(Origin::User, |tx| tx.add_object(sheet, object))
        .unwrap();
    (book, id)
}

fn set_chart(tx: &mut Tx<'_>, id: ObjectId, f: impl FnOnce(&mut Chart)) -> Result<(), EditError> {
    tx.update_object(id, |object| {
        if let ObjectKind::Chart(chart) = &mut object.kind {
            f(chart);
        }
        Ok(())
    })
}

fn set_shape(
    tx: &mut Tx<'_>,
    id: ObjectId,
    f: impl FnOnce(&mut SheetShape),
) -> Result<(), EditError> {
    tx.update_object(id, |object| {
        if let ObjectKind::Shape(shape) = &mut object.kind {
            f(shape);
        }
        Ok(())
    })
}

fn chart(book: &Workbook, id: ObjectId) -> &Chart {
    book.object(id).unwrap().1.chart().unwrap()
}

/// Two people edit the same workbook at once; what both see in the end.
fn together(
    start: &Workbook,
    a: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    b: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
) -> Workbook {
    let (mut one, mut two) = (start.clone(), start.clone());
    let a = edit(&mut one, a);
    let b = edit(&mut two, b);
    let priority = Priority {
        left: Side::A,
        wins: Side::A,
    };
    let (a, b) = a.meet(&b, priority);
    one.apply(&b).unwrap();
    two.apply(&a).unwrap();
    assert!(one == two);
    one
}

const RED: Color = Color::rgb(200, 0, 0);

#[test]
fn two_dress_one_chart() {
    let (start, id) = with_chart();
    let both = together(
        &start,
        |tx| {
            set_chart(tx, id, |chart| {
                chart.title = Some(Title::typed("上半年"));
                chart.groups[0].series[0].look = Look::filled(RED);
            })
        },
        |tx| {
            tx.update_object(id, |object| {
                object.anchor = over("E20", "K32");
                Ok(())
            })?;
            set_chart(tx, id, |chart| {
                chart.legend = None;
                chart.groups[0].series[0].values.source = "Sheet1!$B$2:$B$3".into();
                chart.groups[0].series[1].look = Look::filled(RED);
            })
        },
    );
    let one = chart(&both, id);
    assert_eq!(one.title, Some(Title::typed("上半年")));
    assert_eq!(one.legend, None);
    let series = &one.groups[0].series;
    assert!(series.iter().all(|series| series.look == Look::filled(RED)));
    assert_eq!(series[0].values.source, "Sheet1!$B$2:$B$3");
    assert_eq!(both.object(id).unwrap().1.anchor, over("E20", "K32"));
}

#[test]
fn a_series_put_in_and_one_taken_out() {
    let (start, id) = with_chart();
    let both = together(
        &start,
        |tx| {
            set_chart(tx, id, |chart| {
                chart.groups[0].series.push(Series {
                    id: 9,
                    name: "电脑".into(),
                    ..Series::default()
                });
            })
        },
        |tx| {
            set_chart(tx, id, |chart| {
                chart.groups[0].series.remove(0);
            })
        },
    );
    let ids: Vec<u32> = chart(&both, id).series().map(|(_, one)| one.id).collect();
    assert_eq!(ids, [1, 9]);
}

#[test]
fn letters_typed_into_one_shape_all_stay() {
    let (start, id) = with_shape("今年销售");
    let type_at = |tx: &mut Tx<'_>, at: usize, letters: &str| {
        set_shape(tx, id, |shape| {
            let mut text = shape.geometry.text.paragraphs[0].text();
            text.insert_str(at, letters);
            shape.geometry.text = TextBody::from_text(&text);
        })
    };
    let end = "今年销售".len();
    let both = together(
        &start,
        |tx| type_at(tx, 0, "到"),
        |tx| {
            type_at(tx, end, "额")?;
            set_shape(tx, id, |shape| shape.geometry.fill = RED.into())
        },
    );
    let shape = both.object(id).unwrap().1.shape().unwrap();
    assert_eq!(shape.geometry.text.paragraphs[0].text(), "到今年销售额");
    assert_eq!(shape.geometry.fill, RED.into());
}

#[test]
fn an_object_put_on_rows_that_go_stays_next_to_them() {
    let (start, id) = with_chart();
    let sheet = start.active();
    let both = together(
        &start,
        |tx| {
            tx.update_object(id, |object| {
                object.anchor = over("E21", "K24");
                Ok(())
            })
        },
        |tx| tx.delete_rows(sheet, 19, 10),
    );
    assert_eq!(both.object(id).unwrap().1.anchor, over("E20", "K23"));
}

/// An assistant dresses a chart, the user goes on with it, and then takes
/// back what the assistant did, and nothing else.
#[test]
fn what_an_assistant_did_to_a_chart_is_taken_back_alone() {
    let (mut book, id) = with_chart();
    let was = chart(&book, id).clone();
    let mut history = History::default();
    let request = RequestId::new();
    let made = edit(&mut book, |tx| {
        set_chart(tx, id, |chart| {
            chart.title = Some(Title::typed("AI 起的标题"));
            chart.groups[0].series.remove(1);
            chart.groups[0].series[0].look = Look::filled(RED);
        })
    });
    history.record_for(request, made);
    let made = edit(&mut book, |tx| {
        set_chart(tx, id, |chart| {
            chart.legend = None;
            chart.groups[0].series[0].name = "手机（万台）".into();
        })
    });
    history.record(made);
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.take_back(request, &mut book).unwrap();
    let mut wanted = was;
    wanted.legend = None;
    wanted.groups[0].series[0].name = "手机（万台）".into();
    assert_eq!(chart(&book, id), &wanted);
}

#[test]
fn what_the_user_did_since_stays() {
    let (mut book, id) = with_chart();
    let was = chart(&book, id).clone();
    let mut history = History::default();
    let titles = RequestId::new();
    let series = RequestId::new();
    let made = edit(&mut book, |tx| {
        set_chart(tx, id, |chart| {
            chart.title = Some(Title::typed("AI 起的标题"))
        })
    });
    history.record_for(titles, made);
    let made = edit(&mut book, |tx| {
        set_chart(tx, id, |chart| {
            chart.groups[0].series.push(Series {
                id: 9,
                ..Series::default()
            });
        })
    });
    history.record_for(series, made);
    let made = edit(&mut book, |tx| {
        set_chart(tx, id, |chart| {
            chart.title = Some(Title::typed("我的标题"));
            chart.groups[0].series[2].look = Look::filled(RED);
        })
    });
    history.record(made);
    // The words written since are not the assistant's any more; how it had
    // them written goes back.
    history.take_back(titles, &mut book).unwrap();
    let title = chart(&book, id).title.clone().unwrap();
    assert_eq!(title.words, Title::typed("我的标题").words);
    assert_eq!(title.text, was.title.unwrap().text);
    // The series is, but the user has given it a colour.
    assert_eq!(history.request_state(series), RequestState::Covered);
}

#[test]
fn a_chart_does_not_become_a_shape() {
    let (mut book, id) = with_chart();
    let before = book.clone();
    let made = book.edit(Origin::User, |tx| {
        tx.update_object(id, |object| {
            object.kind = ObjectKind::Shape(Box::default());
            Ok(())
        })
    });
    assert!(matches!(made, Err(EditError::Invalid(_))));
    assert!(book == before);
}
