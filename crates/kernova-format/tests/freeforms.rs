//! Shapes drawn freely, on a slide and over a sheet's cells, saved and
//! opened again.

use kernova_drawing::custom::{
    CustomGeometry, CustomHandle, CustomPath, Freeform, Guide, Step, Travel, Value,
};
use kernova_drawing::geometry::Shade;
use kernova_drawing::style::Outline;
use kernova_format::native::{
    export_presentation, export_workbook, import_presentation, import_workbook,
};
use kernova_shapes::{Frame, Geometry};
use kernova_sheet::{Anchor, Color, Corner, Object, ObjectKind, Origin, SheetShape, Workbook};
use kernova_slides::{Layout, Presentation, Shape, ShapeId, ShapeKind};

/// Writes the file where `KERNOVA_SHAPES_OUT` points, for a look at it.
fn keep(name: &str, bytes: &[u8]) {
    if let Ok(dir) = std::env::var("KERNOVA_SHAPES_OUT") {
        std::fs::write(format!("{dir}/{name}"), bytes).unwrap();
    }
}

fn at<const N: usize>(values: [&str; N]) -> [Value; N] {
    values.map(Value::parse)
}

/// A tab with round upper corners, and a wave across it in its own
/// coordinates.
fn tab() -> Geometry {
    let guide = |name: &str, formula: &str| Guide {
        name: name.into(),
        formula: formula.into(),
    };
    let [x, y] = at(["c", "t"]);
    let custom = CustomGeometry {
        adjustments: vec![guide("adj", "val 30000")],
        guides: vec![
            guide("c", "*/ ss adj 100000"),
            guide("x2", "+- r 0 c"),
            guide("low", "*/ h 3 4"),
        ],
        handles: vec![CustomHandle {
            polar: false,
            first: Some(Travel {
                adjustment: "adj".into(),
                low: Value::Number(0),
                high: Value::Number(50_000),
            }),
            second: None,
            x,
            y,
        }],
        text: Some(at(["c", "t", "x2", "low"])),
        paths: vec![
            CustomPath {
                steps: vec![
                    Step::MoveTo(at(["l", "c"])),
                    Step::ArcTo(at(["c", "c", "cd2", "cd4"])),
                    Step::LineTo(at(["x2", "t"])),
                    Step::ArcTo(at(["c", "c", "3cd4", "cd4"])),
                    Step::LineTo(at(["r", "b"])),
                    Step::LineTo(at(["l", "b"])),
                    Step::Close,
                ],
                ..CustomPath::default()
            },
            CustomPath {
                width: 100,
                height: 100,
                fill: Shade::None,
                steps: vec![
                    Step::MoveTo(at(["0", "75"])),
                    Step::CubicTo(at(["33", "50", "66", "100", "100", "75"])),
                ],
                ..CustomPath::default()
            },
        ],
        ..CustomGeometry::default()
    };
    let mut geometry = Geometry {
        fill: Color::rgb(0x44, 0x72, 0xC4).into(),
        outline: Some(Outline::new(Color::rgb(0x1F, 0x38, 0x64), 25_400)),
        ..Geometry::default()
    };
    geometry.set_custom(Freeform::new(custom).unwrap());
    geometry
}

#[test]
fn a_freeform_stays_on_its_slide() {
    let mut presentation = Presentation::new();
    let shape = presentation
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            let frame = Frame::new(1_270_000, 1_270_000, 5_080_000, 2_540_000);
            let kind = ShapeKind::Geometry(tab());
            tx.add_shape(slide, Shape::new(ShapeId(0), "自由形状", frame, kind))
        })
        .unwrap()
        .0;
    assert_eq!(presentation.format_version(), 2);
    let bytes = export_presentation(&presentation).unwrap();
    keep("freeform.knp", &bytes);
    let (mut again, warnings) = import_presentation(&bytes).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(again, presentation);

    // Its handle dragged is one step, and taken back.
    let (_, step) = again
        .edit(Origin::User, |tx| {
            tx.update_shape(shape, |shape| {
                if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                    let custom = geometry.custom.as_mut().unwrap();
                    *custom = custom.adjusted("adj", 10_000).unwrap();
                }
            })
        })
        .unwrap();
    assert_ne!(again, presentation);
    again.apply(&step.inverted()).unwrap();
    assert_eq!(again, presentation);
}

#[test]
fn a_freeform_stays_over_its_cells() {
    let corner = |cell: &str| Corner {
        cell: cell.parse().unwrap(),
        x: 0,
        y: 0,
    };
    let anchor = Anchor::Cells {
        from: corner("B2"),
        to: corner("H12"),
    };
    let mut book = Workbook::new();
    let sheet = book.active();
    let shape = SheetShape {
        geometry: tab(),
        ..SheetShape::default()
    };
    book.edit(Origin::User, |tx| {
        let shape = ObjectKind::Shape(Box::new(shape));
        tx.add_object(sheet, Object::new("", anchor, shape))
    })
    .unwrap();
    let bytes = export_workbook(&book).unwrap();
    keep("freeform.kns", &bytes);
    let (again, warnings) = import_workbook(&bytes).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(again, book);
}
