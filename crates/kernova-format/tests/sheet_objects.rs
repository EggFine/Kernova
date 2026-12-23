//! Charts, shapes and pictures over the cells, saved and opened again.

use kernova_chart::ChartKind;
use kernova_drawing::style::Outline;
use kernova_format::native::{export_workbook, import_workbook};
use kernova_sheet::{
    Anchor, Color, Corner, Form, Geometry, ImageData, Object, ObjectKind, Origin, Picture,
    PictureLook, SheetShape, ThemeSlot, Workbook,
};

fn png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 3, 8, 6, 0, 0, 0]);
    png
}

fn over(from: &str, to: &str) -> Anchor {
    let corner = |cell: &str| Corner {
        cell: cell.parse().unwrap(),
        x: 9_525,
        y: 0,
    };
    Anchor::Cells {
        from: corner(from),
        to: corner(to),
    }
}

fn book() -> Workbook {
    let mut book = Workbook::new();
    let sheet = book.active();
    book.edit(Origin::User, |tx| {
        let cells = [
            ("B1", "销量"),
            ("A2", "一月"),
            ("B2", "12"),
            ("A3", "二月"),
            ("B3", "30"),
        ];
        for (cell, text) in cells {
            tx.set_input(sheet, cell.parse().unwrap(), text)?;
        }
        Ok(())
    })
    .unwrap();
    let range = "A1:B3".parse().unwrap();
    let kind = ChartKind::ColumnClustered;
    let of = book.chart_range(sheet, range, kind).unwrap();
    let chart = book.new_chart(&of, kind, 9.0).unwrap();
    book.edit(Origin::User, |tx| {
        tx.add_object(
            sheet,
            Object::new("", over("D2", "J15"), ObjectKind::Chart(Box::new(chart))),
        )?;
        let shape = SheetShape {
            geometry: Geometry {
                preset: "star5".into(),
                fill: Color::theme(ThemeSlot::Accent2).into(),
                ..Geometry::default()
            },
            text_from: "Sheet1!$B$3".into(),
        };
        tx.add_object(
            sheet,
            Object::new("", over("A6", "C12"), ObjectKind::Shape(Box::new(shape))),
        )?;
        let image = tx.add_image(ImageData::from_bytes(png()).unwrap())?;
        // One that nothing shows is not worth saving.
        tx.add_image(ImageData::from_bytes([png(), vec![0]].concat()).unwrap())?;
        let mut picture = Picture::from(image);
        picture.look = PictureLook {
            form: Form::preset("ellipse"),
            outline: Some(Outline::new(Color::theme(ThemeSlot::Accent3), 38_100)),
            alpha: 0.5,
            ..PictureLook::default()
        };
        let kind = ObjectKind::Picture(Box::new(picture));
        tx.add_object(sheet, Object::new("", over("A20", "C30"), kind))
    })
    .unwrap();
    book
}

#[test]
fn objects_come_back_as_they_were() {
    let book = book();
    assert_eq!(book.format_version(), 2);
    let bytes = export_workbook(&book).unwrap();
    let (again, warnings) = import_workbook(&bytes).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(again, book.without_unused());
    assert_eq!(again.images().len(), 1);
    let sheet = &again.sheets()[0];
    let names: Vec<&str> = sheet.objects().iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["图表 1", "形状 1", "图片 1"]);

    // The file says where the chart's data is, and the cells what it is.
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("系列"));
    let chart = again.chart(sheet.objects()[0].id).unwrap();
    let series = &chart.groups[0].series[0];
    assert_eq!(series.name.text, "销量");
    assert_eq!(series.values.values, [Some(12.0), Some(30.0)]);
    assert_eq!(series.categories.len(), 2);
    assert_eq!(
        again.text_from(sheet.objects()[1].id).as_deref(),
        Some("30")
    );
}
