//! Printing the charts, shapes and pictures over a sheet's cells. These use
//! the platform's real text system.

use gpui_kit::{TextSystem, WindowTextSystem};
use kernova_chart::ChartKind;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::style::{Outline, PictureColors, Recolor};
use kernova_drawing::{Affine, Canvas, Paint, Path, Rect, Rgba};
use kernova_editor::fonts::FontBook;
use kernova_editor::pdf::PdfFile;
use kernova_editor::sheet_pdf::export_workbook_pdf;
use kernova_sheet::{
    Anchor, CellRef, CellStyle, Color, Corner, Geometry, ImageData, Object, ObjectKind, Origin,
    Picture, PictureLook, SheetId, SheetShape, Workbook,
};
use std::sync::Arc;

fn print(workbook: &Workbook) -> Option<PdfFile> {
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
        gpui_kit::platform::current_text_system(),
    )));
    let fonts = FontBook::new(text_system.all_font_names());
    export_workbook_pdf(workbook, &fonts, &text_system).ok()
}

/// How many times a text is written on the pages, spaces aside.
fn written(pdf: &PdfFile, text: &str) -> usize {
    let imported = kernova_pdf::import(&pdf.bytes).expect("the PDF reads back");
    let all: String = imported
        .document
        .plain_text()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    all.matches(text).count()
}

fn at(cell: &str) -> CellRef {
    cell.parse().unwrap()
}

fn over(from: &str, to: &str) -> Anchor {
    let corner = |cell| Corner {
        cell: at(cell),
        ..Corner::default()
    };
    Anchor::Cells {
        from: corner(from),
        to: corner(to),
    }
}

fn shape(says: &str) -> ObjectKind {
    ObjectKind::Shape(Box::new(SheetShape {
        geometry: Geometry {
            preset: "rect".into(),
            text: kernova_shapes::text::TextBody::from_text(says),
            ..Geometry::default()
        },
        ..SheetShape::default()
    }))
}

fn add(workbook: &mut Workbook, sheet: SheetId, anchor: Anchor, kind: ObjectKind) {
    let object = Object::new("", anchor, kind);
    workbook
        .edit(Origin::User, |tx| tx.add_object(sheet, object))
        .unwrap();
}

/// A workbook with sales by quarter in A1:B5.
fn sales() -> (Workbook, SheetId) {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    workbook
        .edit(Origin::User, |tx| {
            for (row, line) in [
                ["季度", "手机"],
                ["一季度", "1280"],
                ["二季度", "1460"],
                ["三季度", "1390"],
                ["四季度", "1880"],
            ]
            .iter()
            .enumerate()
            {
                for (col, text) in line.iter().enumerate() {
                    tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
                }
            }
            Ok(())
        })
        .unwrap();
    (workbook, sheet)
}

#[test]
fn a_chart_prints_over_the_cells_with_the_values_they_hold() {
    let (mut workbook, sheet) = sales();
    let of = workbook
        .chart_range(sheet, "A1:B5".parse().unwrap(), ChartKind::ColumnClustered)
        .unwrap();
    let chart = workbook
        .new_chart(&of, ChartKind::ColumnClustered, 9.0)
        .unwrap();
    let kind = ObjectKind::Chart(Box::new(chart));
    add(&mut workbook, sheet, over("A7", "H22"), kind);
    let pdf = print(&workbook).unwrap();
    // The cells end at B5; the page goes on to the chart's end.
    assert_eq!(pdf.pages, 1);
    // Once in its cell and once along the chart's axis.
    assert_eq!(written(&pdf, "三季度"), 2);
    // The axis of values, which no cell has.
    assert_eq!(written(&pdf, "2000"), 1);
}

#[test]
fn an_object_across_the_edge_of_a_page_prints_on_both() {
    let (mut workbook, sheet) = sales();
    // An A4 page takes nine columns of 48 points.
    add(&mut workbook, sheet, over("H3", "L9"), shape("横跨两页"));
    // One that ends just where the second page starts is on the first only.
    add(&mut workbook, sheet, over("F12", "J16"), shape("只在前页"));
    let pdf = print(&workbook).unwrap();
    assert_eq!(pdf.pages, 2);
    assert_eq!(written(&pdf, "横跨两页"), 2);
    assert_eq!(written(&pdf, "只在前页"), 1);
}

#[test]
fn a_sheet_with_nothing_but_objects_prints_them_unless_told_not_to() {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    assert!(print(&workbook).is_none());
    add(&mut workbook, sheet, over("B2", "E6"), shape("只有我"));
    let pdf = print(&workbook).unwrap();
    assert_eq!((pdf.pages, written(&pdf, "只有我")), (1, 1));
    // 打印对象 off, or hidden: it takes no page.
    let id = workbook.sheet(sheet).unwrap().objects()[0].id;
    for (hidden, unprinted) in [(false, true), (true, false)] {
        workbook
            .edit(Origin::User, |tx| {
                tx.update_object(id, |object| {
                    (object.hidden, object.unprinted) = (hidden, unprinted);
                    Ok(())
                })
            })
            .unwrap();
        assert!(print(&workbook).is_none());
    }
}

#[test]
fn a_picture_is_in_the_file_once_however_often_it_prints() {
    let mut canvas = RasterCanvas::new(240, 240, Affine::scale(1.0, 1.0)).unwrap();
    // Noise, which no compression makes small.
    let mut seed = 7u32;
    for y in 0..60 {
        for x in 0..60 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [r, g, b, _] = seed.to_be_bytes();
            let dot = Rect::new(x as f32 * 4.0, y as f32 * 4.0, 4.0, 4.0);
            canvas.fill(&Path::rect(dot), &Paint::Solid(Rgba::rgb(r, g, b)));
        }
    }
    let image = ImageData::from_bytes(png(&canvas.finish().unwrap()).unwrap()).unwrap();
    let size_with = |copies: u32, look: &PictureLook| {
        let mut workbook = Workbook::new();
        let sheet = workbook.active();
        workbook
            .edit(Origin::User, |tx| {
                let image = tx.add_image(image.clone())?;
                for copy in 0..copies {
                    let row = copy * 6 + 1;
                    let anchor = over(&format!("A{row}"), &format!("C{}", row + 5));
                    let mut picture = Picture::from(image);
                    picture.look = look.clone();
                    tx.add_object(
                        sheet,
                        Object::new("", anchor, ObjectKind::Picture(Box::new(picture))),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        print(&workbook).unwrap().bytes.len()
    };
    let grey = PictureLook {
        colors: PictureColors {
            recolor: Some(Recolor::Grayscale),
            ..PictureColors::default()
        },
        outline: Some(Outline::new(Color::BLACK, 12_700)),
        ..PictureLook::default()
    };
    for look in [PictureLook::default(), grey] {
        let (one, eight) = (size_with(1, &look), size_with(8, &look));
        assert!(one > 5_000, "{one}");
        assert!(eight < one * 2, "{eight} beside {one}");
    }
}

#[test]
fn objects_go_down_with_a_row_that_grows_to_fit_its_text() {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    let long = "一行写不下的字要换到下一行去".repeat(80);
    workbook
        .edit(Origin::User, |tx| {
            tx.set_input(sheet, at("A1"), &long)?;
            let wrap = CellStyle {
                wrap: true,
                ..CellStyle::default()
            };
            tx.set_style(sheet, "A1:A1".parse().unwrap(), wrap)
        })
        .unwrap();
    add(&mut workbook, sheet, over("A2", "D6"), shape("跟着往下"));
    let pdf = print(&workbook).unwrap();
    // The row alone is higher than a page: what is under it is on the next.
    assert_eq!((pdf.pages, written(&pdf, "跟着往下")), (2, 1));
}
