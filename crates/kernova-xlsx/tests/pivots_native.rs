use kernova_sheet::{
    CellRef, Origin, Value, Workbook,
    analysis::{Aggregate, Pivot},
};
use kernova_xlsx::{export, import};
use std::io::Read;

fn part(bytes: &[u8], path: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut result = String::new();
    zip.by_name(path)
        .unwrap()
        .read_to_string(&mut result)
        .unwrap();
    result
}

#[test]
fn native_pivots_refresh_and_change_fields() {
    let mut b = Workbook::new();
    let source = b.active();
    let pivot = Pivot {
        source,
        area: "A1:C5".parse().unwrap(),
        row: 0,
        column: Some(1),
        value: 2,
        aggregate: Aggregate::Sum,
    };
    let (out, _) = b
        .edit(Origin::User, |tx| {
            for (r, row) in [
                ["区域", "季度", "数量"],
                ["东", "Q1", "12"],
                ["西", "Q2", "15"],
                ["东", "Q1", "24"],
                ["北", "Q2", "4"],
            ]
            .iter()
            .enumerate()
            {
                for (c, text) in row.iter().enumerate() {
                    tx.set_input(source, CellRef::new(r as u32, c as u32), text)?;
                }
            }
            tx.pivot(pivot)
        })
        .unwrap();
    let has = |b: &Workbook, n: f64| b.filled(out).any(|(_, v)| *v == Value::Number(n));
    assert!(has(&b, 36.));
    let bytes = export(&b).unwrap();
    if let Some(dir) = std::env::var_os("KERNOVA_TEST_PIVOTS") {
        use std::io::Write;
        std::fs::File::create_new(std::path::Path::new(&dir).join("pivot.xlsx"))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
    assert!(part(&bytes, "xl/pivotCache/pivotCacheRecords1.xml").contains("count=\"4\""));
    assert!(part(&bytes, "xl/pivotTables/pivotTable1.xml").contains("axisCol"));
    assert!(!part(&bytes, "xl/worksheets/sheet2.xml").contains("PIVOTBY"));
    let mut book = import(&bytes).unwrap().workbook;
    assert_eq!(book.sheet(out).unwrap().props().pivot, Some(pivot));
    assert!(has(&book, 36.), "{:?}", book.value(out, CellRef::new(0, 0)));
    book.edit(Origin::User, |tx| {
        tx.set_input(source, CellRef::new(1, 2), "20")
    })
    .unwrap();
    assert!(has(&book, 44.));
    let bytes = export(&book).unwrap();
    assert!(part(&bytes, "xl/pivotCache/pivotCacheDefinition1.xml").contains("v=\"20\""));
    let mut book = import(&bytes).unwrap().workbook;
    let modified = Pivot {
        column: None,
        aggregate: Aggregate::Average,
        ..pivot
    };
    let (_, edit) = book
        .edit(Origin::User, |tx| tx.update_pivot(out, modified))
        .unwrap();
    assert!(has(&book, 22.));
    let bytes = export(&book).unwrap();
    let table = part(&bytes, "xl/pivotTables/pivotTable1.xml");
    assert!(table.contains("subtotal=\"average\""));
    assert!(!table.contains("axisCol"));
    let back = import(&bytes).unwrap().workbook;
    assert_eq!(back.sheet(out).unwrap().props().pivot, Some(modified));
    assert!(has(&back, 22.));
    book.apply(&edit.inverted()).unwrap();
    assert_eq!(book.sheet(out).unwrap().props().pivot, Some(pivot));
    assert!(has(&book, 44.));
}

#[test]
fn combo_secondary_trendline_and_visual_rules_keep_excel_markup() {
    use kernova_chart::{
        ChartKind,
        model::{Trend, Trendline},
    };
    use kernova_sheet::{
        Anchor, Corner, Object, ObjectKind,
        analysis::{Visual, VisualRule},
    };
    let mut book = Workbook::new();
    let id = book.active();
    let area = "A1:C4".parse().unwrap();
    let rules = vec![
        VisualRule {
            range: "A2:A4".parse().unwrap(),
            visual: Visual::Arrows,
        },
        VisualRule {
            range: "B2:B4".parse().unwrap(),
            visual: Visual::Scale {
                low: 0xffffff,
                high: 0x729ecc,
            },
        },
        VisualRule {
            range: "C2:C4".parse().unwrap(),
            visual: Visual::Bar(0x087f87),
        },
    ];
    book.edit(Origin::User, |tx| {
        for (r, row) in [
            ["期", "数量", "比率"],
            ["1", "60", "0.2"],
            ["2", "79", "0.8"],
            ["3", "9", "-0.1"],
        ]
        .iter()
        .enumerate()
        {
            for (c, text) in row.iter().enumerate() {
                tx.set_input(id, CellRef::new(r as u32, c as u32), text)?;
            }
        }
        tx.visuals(id, rules.clone())?;
        let kind = ChartKind::ColumnLineSecondary;
        let source = tx.workbook().chart_range(id, area, kind).unwrap();
        let mut chart = tx.workbook().new_chart(&source, kind, 10.).unwrap();
        chart.groups.last_mut().unwrap().series[0]
            .trendlines
            .push(Trendline {
                trend: Trend::Polynomial(2),
                show_equation: true,
                show_r_squared: true,
                ..Default::default()
            });
        let corner = |a: &str| Corner {
            cell: a.parse().unwrap(),
            ..Default::default()
        };
        tx.add_object(
            id,
            Object::new(
                "趋势",
                Anchor::Cells {
                    from: corner("E1"),
                    to: corner("N16"),
                },
                ObjectKind::Chart(Box::new(chart)),
            ),
        )?;
        Ok(())
    })
    .unwrap();
    let bytes = export(&book).unwrap();
    if let Some(dir) = std::env::var_os("KERNOVA_TEST_PIVOTS") {
        use std::io::Write;
        std::fs::File::create_new(std::path::Path::new(&dir).join("combo.xlsx"))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
    assert_eq!(rules[1].limits(&book, id), Some((9., 79.)));
    let graph = part(&bytes, "xl/charts/chart1.xml");
    for s in [
        "c:barChart",
        "c:lineChart",
        "c:trendlineType",
        "c:dispRSqr",
        "c:axPos val=\"r\"",
    ] {
        assert!(graph.contains(s), "{s}");
    }
    let mut back = import(&bytes).unwrap().workbook;
    assert_eq!(back.sheet(id).unwrap().props().visuals, rules);
    assert_eq!(
        back.sheet(id).unwrap().objects()[0]
            .chart()
            .unwrap()
            .groups
            .len(),
        2
    );
    let mut changed = rules.clone();
    changed.remove(1);
    changed[1].visual = Visual::Bar(0x836101);
    back.edit(Origin::User, |tx| tx.visuals(id, changed.clone()))
        .unwrap();
    let bytes = export(&back).unwrap();
    let doc = import(&bytes).unwrap();
    assert_eq!(doc.workbook.sheet(id).unwrap().props().visuals, changed);
}

#[test]
fn table_formulas_recalculate_after_open_and_patch() {
    let mut b = Workbook::new();
    let id = b.active();
    let at = |s: &str| s.parse::<CellRef>().unwrap();
    b.edit(Origin::User, |tx| {
        for (addr, input) in [("A1", "数量"), ("B1", "小计"), ("A2", "3"), ("A3", "6")] {
            tx.set_input(id, at(addr), input)?;
        }
        tx.create_table(id, "A1:B3".parse().unwrap(), "订单")?;
        for a in ["B2", "B3"] {
            tx.set_input(id, at(a), "=订单[[#This Row],[数量]]*10")?;
        }
        tx.set_input(id, at("C1"), "=SUM(订单[小计])")
    })
    .unwrap();
    let bytes = export(&b).unwrap();
    if let Ok(dir) = std::env::var("KERNOVA_TEST_PIVOTS") {
        std::fs::write(format!("{dir}/table.xlsx"), &bytes).unwrap();
    }
    assert!(part(&bytes, "xl/tables/table1.xml").contains("订单"));
    let mut b = import(&bytes).unwrap().workbook;
    assert_eq!(b.sheet(id).unwrap().props().tables.len(), 1);
    assert_eq!(b.value(id, at("C1")), Value::Number(90.));
    b.edit(Origin::User, |tx| tx.set_input(id, at("A2"), "5"))
        .unwrap();
    assert_eq!(b.value(id, at("C1")), Value::Number(110.));
    let bytes = export(&b).unwrap();
    assert_eq!(
        part(&bytes, "xl/worksheets/sheet1.xml")
            .matches("<tablePart ")
            .count(),
        1
    );
    let back = import(&bytes).unwrap().workbook;
    assert_eq!(back.value(id, at("C1")), Value::Number(110.));
}
