//! Writes a workbook with charts, shapes and a picture over its cells, as
//! .kns, to look at in Kernova.
//!
//! cargo run -p kernova-format --example chart_book FILE.kns

use kernova_chart::ChartKind;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::style::{Effects, Fill, Gradient, Outline, Shadow};
use kernova_drawing::{Affine, Canvas, Paint, Path, Rect, Rgba};
use kernova_format::workbook::save_copy;
use kernova_sheet::{
    Anchor, CellRange, Color, Corner, Crop, EMU_PER_PIXEL, Geometry, ImageData, Object, ObjectKind,
    Origin, PageScale, PageSetup, Picture, SheetId, SheetShape, ThemeSlot, Workbook,
};

fn over(from: &str, to: &str) -> Anchor {
    let corner = |cell: &str| Corner {
        cell: cell.parse().unwrap(),
        x: 0,
        y: 0,
    };
    Anchor::Cells {
        from: corner(from),
        to: corner(to),
    }
}

fn chart(book: &mut Workbook, sheet: SheetId, data: &str, kind: ChartKind, at: (&str, &str)) {
    let range: CellRange = data.parse().unwrap();
    let of = book.chart_range(sheet, range, kind).unwrap();
    let chart = book.new_chart(&of, kind, 9.0).unwrap();
    let object = Object::new("", over(at.0, at.1), ObjectKind::Chart(Box::new(chart)));
    book.edit(Origin::User, |tx| tx.add_object(sheet, object))
        .unwrap();
}

fn accent(slot: usize) -> Color {
    Color::theme(ThemeSlot::ACCENTS[slot])
}

fn shape(preset: &str, says: &str, fill: impl Into<Fill>) -> SheetShape {
    let mut geometry = Geometry {
        preset: preset.into(),
        fill: fill.into(),
        ..Geometry::default()
    };
    geometry.text = kernova_shapes::text::TextBody::from_text(says);
    SheetShape {
        geometry,
        ..SheetShape::default()
    }
}

/// A picture with something at each of its corners.
fn picture() -> Vec<u8> {
    let mut canvas = RasterCanvas::new(240, 160, Affine::scale(1.0, 1.0)).unwrap();
    let mut fill = |rect: Rect, color: Rgba| canvas.fill(&Path::rect(rect), &Paint::Solid(color));
    fill(
        Rect::new(0.0, 0.0, 240.0, 160.0),
        Rgba::rgb(0xCF, 0xE8, 0xF6),
    );
    fill(
        Rect::new(0.0, 110.0, 240.0, 50.0),
        Rgba::rgb(0x7F, 0xB0, 0x69),
    );
    fill(
        Rect::new(170.0, 20.0, 40.0, 40.0),
        Rgba::rgb(0xF6, 0xC3, 0x44),
    );
    fill(
        Rect::new(40.0, 60.0, 60.0, 60.0),
        Rgba::rgb(0xB8, 0x5C, 0x4A),
    );
    png(&canvas.finish().unwrap()).unwrap()
}

fn main() {
    let file = std::env::args().nth(1).expect("where to write");
    let mut book = Workbook::new();
    let sheet = book.active();
    let rows = [
        ["季度", "手机", "平板", "电脑", "毛利率"],
        ["一季度", "1280", "640", "910", "0.31"],
        ["二季度", "1460", "720", "880", "0.33"],
        ["三季度", "1390", "810", "1020", "0.36"],
        ["四季度", "1880", "960", "1240", "0.38"],
    ];
    book.edit(Origin::User, |tx| {
        tx.rename_sheet(sheet, "销售")?;
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                let at = kernova_sheet::CellRef::new(r as u32, c as u32);
                tx.set_input(sheet, at, text)?;
            }
        }
        tx.freeze(sheet, Some("B2".parse().unwrap()))?;
        tx.set_page_setup(
            sheet,
            PageSetup {
                landscape: true,
                scale: PageScale::FitTo { wide: 1, tall: 0 },
                ..PageSetup::default()
            },
        )
    })
    .unwrap();
    let charts = [
        ("A1:D5", ChartKind::ColumnClustered, ("G2", "N16")),
        ("A1:D5", ChartKind::LineMarkers, ("G17", "N31")),
        ("A1:B5", ChartKind::Doughnut, ("O2", "U16")),
        ("A1:E5", ChartKind::ColumnLineSecondary, ("O17", "V31")),
        ("A1:D5", ChartKind::Column3dStacked, ("A34", "G50")),
        ("A1:D5", ChartKind::AreaStacked, ("H34", "O50")),
    ];
    for (data, kind, at) in charts {
        chart(&mut book, sheet, data, kind, at);
    }
    let image = ImageData::from_bytes(picture()).unwrap();
    book.edit(Origin::User, |tx| {
        let gradient = Gradient::linear(accent(0), accent(4), 0.0);
        let mut card = shape("roundRect", "全年增长 24%\n主要来自手机", gradient);
        card.geometry.effects = Effects {
            shadow: Some(Shadow::default()),
            ..Effects::default()
        };
        let mut linked = shape("ellipse", "", accent(5));
        linked.text_from = "销售!$B$5".into();
        let mut note = shape("rect", "文本框里的字照 Excel 从左上角写起。", Color::WHITE);
        note.geometry.outline = Some(Outline::new(Color::rgb(0x7F, 0x7F, 0x7F), 9_525));
        let mut arrow = Object::new(
            "",
            over("E8", "F12"),
            ObjectKind::Shape(Box::new(shape("rightArrow", "", accent(1)))),
        );
        arrow.rotation = 30.0;
        for (at, shape) in [
            (("A8", "C12"), card),
            (("E13", "G17"), linked),
            (("A21", "D25"), note),
        ] {
            let kind = ObjectKind::Shape(Box::new(shape));
            tx.add_object(sheet, Object::new("", over(at.0, at.1), kind))?;
        }
        tx.add_object(sheet, arrow)?;
        let picture = Picture {
            image: tx.add_image(image)?,
            crop: Crop::default(),
        };
        let kind = ObjectKind::Picture(Box::new(picture));
        let from = Corner {
            cell: "A13".parse().unwrap(),
            ..Corner::default()
        };
        let own = Anchor::Cell {
            from,
            width: 192 * EMU_PER_PIXEL,
            height: 128 * EMU_PER_PIXEL,
        };
        tx.add_object(sheet, Object::new("", own, kind))
    })
    .unwrap();
    save_copy(std::path::Path::new(&file), &book).unwrap();
}
