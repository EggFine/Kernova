//! XLSX import and export: round trips, files LibreOffice wrote, shared
//! formulas, and files that are broken or hostile.

use kernova_ooxml::PackageWriter;
use kernova_sheet::{
    Borders, CellError, CellRange, CellRef, CellStyle, Color, HAlign, Origin, ThemeColor,
    ThemeSlot, Value, Workbook,
};
use std::process::Command;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn sample() -> Workbook {
    let mut wb = Workbook::new();
    let first = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.rename_sheet(first, "数据")?;
        tx.set_input(first, at("A1"), "名称")?;
        tx.set_input(first, at("B1"), "数量")?;
        tx.set_input(first, at("A2"), "苹果")?;
        tx.set_input(first, at("B2"), "1,234.5")?;
        tx.set_input(first, at("A3"), "香蕉")?;
        tx.set_input(first, at("B3"), "50%")?;
        tx.set_input(first, at("B4"), "=SUM(B2:B3)")?;
        tx.set_input(first, at("C4"), "=CONCAT(A2,\"x\",B4)")?;
        tx.set_input(first, at("D4"), "=1/0")?;
        tx.set_input(first, at("E4"), "=E4")?;
        tx.set_input(first, at("F4"), "=B4>1")?;
        tx.set_input(first, at("G4"), "=MYSTERY(1)")?;
        tx.set_input(first, at("A5"), "2024-01-15")?;
        tx.set_input(first, at("B5"), "TRUE")?;
        tx.set_input(first, at("C5"), "#N/A")?;
        tx.set_style(
            first,
            "A1:B1".parse().unwrap(),
            CellStyle {
                bold: true,
                italic: true,
                font: Some("宋体".into()),
                font_size: Some(14.0),
                color: Some(Color::rgb(0xC0, 0, 0)),
                fill: Some(Color::rgb(0xFF, 0xFF, 0)),
                h_align: HAlign::Center,
                wrap: true,
                borders: Borders::all_thin(),
                ..CellStyle::default()
            },
        )?;
        tx.merge(first, "A7:C8".parse().unwrap())?;
        tx.set_input(first, at("A7"), "合并")?;
        tx.set_column_width(first, 0, Some(20.5))?;
        tx.set_row_height(first, 1, Some(30.0))?;
        tx.freeze(first, Some(at("B2")))?;
        tx.set_tab_color(first, Some(Color::rgb(0, 0x80, 0)))?;
        let second = tx.add_sheet(Some("Other Sheet"), None)?;
        tx.set_input(second, at("A1"), "=数据!B4*2")?;
        tx.set_input(second, at("A2"), "='Other Sheet'!A1+1")?;
        let hidden = tx.add_sheet(Some("隐藏"), None)?;
        tx.set_input(hidden, at("A1"), "secret")?;
        tx.set_sheet_hidden(hidden, true)?;
        tx.set_active(second)
    })
    .unwrap();
    wb
}

#[test]
fn shared_strings_keep_first_occurrence_order_across_sheets() {
    let mut workbook = Workbook::new();
    let first = workbook.active();
    workbook
        .edit(Origin::User, |tx| {
            tx.set_input(first, at("A1"), " 中文 ")?;
            tx.set_input(first, at("A2"), "_x0041_")?;
            let second = tx.add_sheet(Some("下一页"), None)?;
            tx.set_input(second, at("B1"), "_x0041_")?;
            tx.set_input(second, at("B2"), " 中文 ")?;
            tx.set_input(second, at("B3"), "末行")
        })
        .unwrap();
    let bytes = kernova_xlsx::export(&workbook).unwrap();
    let mut zip = kernova_ooxml::Package::open(&bytes).unwrap();
    let mut xml = |name| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    let strings = xml("xl/sharedStrings.xml");
    assert!(strings.contains("count=\"5\""));
    assert!(strings.contains("uniqueCount=\"3\""));
    assert!(strings.contains("xml:space=\"preserve\"> 中文 "));
    let second = xml("xl/worksheets/sheet2.xml");
    for (cell, index) in [("B1", 1), ("B2", 0), ("B3", 2)] {
        assert!(second.contains(&format!("r=\"{cell}\" t=\"s\"><v>{index}</v>")));
    }
    assert_eq!(kernova_xlsx::import(&bytes).unwrap().workbook, workbook);
}

#[test]
fn export_then_import_gives_the_workbook_back() {
    let wb = sample();
    let bytes = kernova_xlsx::export(&wb).unwrap();
    let imported = kernova_xlsx::import(&bytes).unwrap();
    assert_eq!(imported.workbook, wb);
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let first = imported.workbook.sheets()[0].id();
    assert_eq!(
        imported.workbook.value(first, at("B4")),
        Value::Number(1235.0)
    );
    // SUM and the formulas on the other sheet inherit B2's number format.
    let second = imported.workbook.sheets()[1].id();
    assert_eq!(imported.workbook.display(first, at("B4")), "1,235.00");
    assert_eq!(imported.workbook.display(second, at("A1")), "2,470.00");
    assert_eq!(imported.workbook.display(second, at("A2")), "2,471.00");
    assert_eq!(
        imported.workbook.value(first, at("G4")),
        Value::Error(CellError::Name)
    );
    assert_eq!(
        imported.workbook.value(first, at("E4")),
        Value::Error(CellError::Circular)
    );
}

#[test]
fn reads_what_libreoffice_wrote() {
    let bytes = include_bytes!("fixtures/libreoffice-sample.xlsx");
    let imported = kernova_xlsx::import(bytes).unwrap();
    let wb = &imported.workbook;
    assert_eq!(wb.sheets().len(), 2);
    assert_eq!(wb.sheets()[0].name(), "销售");
    assert_eq!(wb.sheets()[1].name(), "Second Sheet");
    let (s1, s2) = (wb.sheets()[0].id(), wb.sheets()[1].id());
    assert_eq!(wb.value(s1, at("A2")), Value::Text("苹果".into()));
    assert_eq!(wb.display(s1, at("C2")), "1,234.50");
    assert_eq!(wb.value(s1, at("D2")), Value::Number(3703.5));
    assert_eq!(wb.value(s1, at("D4")), Value::Number(3714.75));
    assert_eq!(wb.display(s1, at("A5")), "12.5%");
    assert_eq!(wb.display(s1, at("B5")), "2024-01-15");
    assert_eq!(wb.value(s1, at("C5")), Value::Bool(true));
    assert_eq!(wb.value(s1, at("D5")), Value::Text("多".into()));
    assert_eq!(wb.value(s1, at("C6")), Value::Number(11.25));
    assert_eq!(wb.value(s1, at("D6")), Value::Error(CellError::Div0));
    assert_eq!(wb.value(s2, at("A1")), Value::Number(7429.5));
    assert_eq!(wb.value(s2, at("B1")), Value::Text("苹果-17".into()));
    assert_eq!(wb.value(s2, at("B4")), Value::Number(4.0));
    let header = wb.cell_style(s1, at("A1"));
    // LibreOffice kept the header's colour, fill, alignment and borders
    // (it dropped the bold and the size it was given).
    assert_eq!(header.fill, Some(Color::rgb(0xFF, 0xFF, 0)));
    assert_eq!(header.color, Some(Color::rgb(0xC0, 0, 0)));
    assert_eq!(header.h_align, HAlign::Center);
    assert!(header.borders.left.is_some());
    assert!(wb.cell_style(s1, at("A6")).wrap);
    assert_eq!(
        wb.sheets()[0].props().merges,
        vec![CellRange::new(at("A6"), at("B6"))]
    );
    assert!(wb.sheets()[0].column_width(0) > 15.0);
    assert!(wb.sheets()[0].row_height(0) > 28.0);
    // Its formulas recalculate in Kernova.
    let mut wb = wb.clone();
    wb.edit(Origin::User, |tx| tx.set_input(s1, at("B2"), "10"))
        .unwrap();
    assert_eq!(wb.value(s1, at("D4")), Value::Number(12356.25));
    assert_eq!(wb.value(s2, at("A1")), Value::Number(24712.5));
    // And it survives Kernova's own round trip.
    let again = kernova_xlsx::import(&kernova_xlsx::export(&wb).unwrap()).unwrap();
    assert_eq!(again.workbook, wb);
}

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = PackageWriter::new();
    for (name, content) in parts {
        writer.add(name, content).unwrap();
    }
    writer.finish().unwrap()
}

const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const WB_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
const WB: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#;

fn one_sheet(sheet: &str) -> Vec<u8> {
    package(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        ),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", WB),
        ("xl/_rels/workbook.xml.rels", WB_RELS),
        ("xl/worksheets/sheet1.xml", sheet),
    ])
}

#[test]
fn shared_formulas_and_missing_addresses() {
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
      <row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2+$A$1</f><v>3</v></c></row>
      <row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>5</v></c></row>
      <row><c><v>3</v></c><c><f t="shared" si="0"/><v>7</v></c><c t="inlineStr"><is><t>inline</t></is></c></row>
      <row r="5"><c r="A5"><f>_xlfn.STOCKHISTORY(A1:A3)</f><v>1</v></c><c r="B5"><f>SUM(Table1[Qty])</f><v>9</v></c><c r="C5"><f t="array" ref="C5:C6">SUM(A1:A3*2)</f><v>12</v></c></row>
    </sheetData><conditionalFormatting sqref="A1"><cfRule type="expression" priority="1"><formula>1</formula></cfRule></conditionalFormatting><drawing r:id="rId1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/></worksheet>"#;
    let imported = kernova_xlsx::import(&one_sheet(sheet)).unwrap();
    let wb = &imported.workbook;
    let s = wb.sheets()[0].id();
    let formula = |place: &str| {
        wb.sheet(s)
            .unwrap()
            .cell(at(place))
            .and_then(|c| c.formula_text())
            .map(str::to_owned)
    };
    assert_eq!(formula("B2").as_deref(), Some("A2*2+$A$1"));
    assert_eq!(formula("B3").as_deref(), Some("A3*2+$A$1"));
    assert_eq!(wb.value(s, at("B3")), Value::Number(7.0));
    assert_eq!(wb.value(s, at("C3")), Value::Text("inline".into()));
    // Formulas Kernova cannot evaluate keep the file's values.
    // A function Kernova does not have keeps the prefix files give it, and
    // Excel takes one value of it where it is not marked as an array.
    assert_eq!(formula("A5").as_deref(), Some("@_xlfn.STOCKHISTORY(A1:A3)"));
    assert_eq!(wb.value(s, at("A5")), Value::Number(1.0));
    assert_eq!(formula("B5").as_deref(), Some("SUM(Table1[Qty])"));
    assert_eq!(wb.value(s, at("B5")), Value::Number(9.0));
    let text = imported.warnings.join("\n");
    // An array formula fills its cells, whatever else is in the file.
    assert_eq!(wb.array_at(s, at("C6")), Some("C5:C6".parse().unwrap()));
    assert_eq!(wb.value(s, at("C6")), Value::Number(12.0));
    assert!(!text.contains("数组公式"), "{text}");
    assert!(text.contains("还不支持"), "{text}");
    assert_eq!(imported.kept, ["条件格式 1 条"]);
    // Each kind is reported once.
    let unique: std::collections::HashSet<_> = imported.warnings.iter().collect();
    assert_eq!(unique.len(), imported.warnings.len());
    // A file Kernova writes keeps the formula it could not read.
    let again = kernova_xlsx::import(&kernova_xlsx::export(wb).unwrap()).unwrap();
    assert_eq!(again.workbook, *wb);
}

#[test]
fn refuses_what_is_not_an_xlsx_workbook() {
    let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0];
    let error = kernova_xlsx::import(&ole).unwrap_err().to_string();
    assert!(error.contains(".xls"), "{error}");
    assert!(
        kernova_xlsx::import(b"not a zip")
            .unwrap_err()
            .to_string()
            .contains(".xlsx")
    );
    let empty = package(&[("[Content_Types].xml", "<Types/>")]);
    assert!(kernova_xlsx::import(&empty).is_err());
    let broken = one_sheet("<worksheet><sheetData><row>");
    assert!(matches!(
        kernova_xlsx::import(&broken),
        Err(kernova_xlsx::XlsxError::Xml { .. })
    ));
    let pptx = package(&[
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", "<presentation/>"),
    ]);
    assert!(kernova_xlsx::import(&pptx).is_err());
}

#[test]
fn survives_hostile_values() {
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="16384" width="1e308"/><col min="0" max="0" width="3"/></cols><sheetData>
      <row r="0"><c r="ZZZZ99999999" s="99999"><v>1</v></c></row>
      <row r="99999999999"><c r="A1" t="s"><v>12345</v></c><c r="B1" t="e"><v>#BOGUS</v></c><c r="C1"><v>NaN</v></c><c r="D1" t="b"><v>yes</v></c></row>
      <row r="2" ht="-5" customHeight="1"><c r="XFD1048576"><v>inf</v></c></row>
    </sheetData><mergeCells><mergeCell ref="A1:B2"/><mergeCell ref="B2:C3"/><mergeCell ref="Q"/></mergeCells></worksheet>"#;
    let imported = kernova_xlsx::import(&one_sheet(sheet)).unwrap();
    let wb = &imported.workbook;
    let s = wb.sheets()[0].id();
    assert_eq!(wb.value(s, at("B1")), Value::Error(CellError::Value));
    assert_eq!(wb.sheets()[0].props().merges.len(), 1);
    assert!(wb.sheets()[0].column_width(0) <= 255.0);
    let bytes = kernova_xlsx::export(wb).unwrap();
    kernova_xlsx::import(&bytes).unwrap();
}

fn soffice() -> bool {
    Command::new("soffice")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// LibreOffice opens Kernova's file and shows the values Kernova
/// calculated, after recalculating them itself.
#[test]
fn libreoffice_opens_the_export() {
    if !soffice() {
        eprintln!("soffice is not installed; skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("kernova-xlsx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.xlsx");
    std::fs::write(&path, kernova_xlsx::export(&sample()).unwrap()).unwrap();
    let status = Command::new("soffice")
        .args([
            "--headless",
            "--convert-to",
            "csv:Text - txt - csv (StarCalc):44,34,76,1,,0,false,true,true,false,false,-1",
            "--outdir",
        ])
        .arg(&dir)
        .arg(&path)
        .env("HOME", &dir)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert!(status.status.success(), "{status:?}");
    let csv = std::fs::read_to_string(dir.join("out-数据.csv")).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "名称,数量,,,,,");
    assert_eq!(lines[1], "苹果,\"1,234.50\",,,,,");
    assert_eq!(lines[2], "香蕉,50%,,,,,");
    // LibreOffice shows a circular reference as Err:522.
    assert_eq!(
        lines[3],
        ",\"1,235.00\",苹果x1235,#DIV/0!,Err:522,TRUE,#NAME?"
    );
    assert_eq!(lines[4], "2024-01-15,TRUE,#N/A,,,,");
    assert_eq!(lines[6], "合并,,,,,,");
    let other = std::fs::read_to_string(dir.join("out-Other Sheet.csv")).unwrap();
    assert_eq!(
        other.lines().collect::<Vec<_>>(),
        ["\"2,470.00\"", "\"2,471.00\""]
    );
    // It prints too.
    let printed = Command::new("soffice")
        .args(["--headless", "--convert-to", "pdf", "--outdir"])
        .arg(&dir)
        .arg(&path)
        .env("HOME", &dir)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert!(printed.status.success(), "{printed:?}");
    let pdf = std::fs::read(dir.join("out.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    if std::env::var_os("KERNOVA_KEEP_OUTPUT").is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn dates_in_1904_and_theme_and_indexed_colours() {
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="16"/><color indexed="10"/><name val="宋体"/></font></fonts>
      <fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
        <fill><patternFill patternType="solid"><fgColor theme="4"/></patternFill></fill>
        <fill><patternFill patternType="solid"><fgColor theme="4" tint="0.5"/></patternFill></fill></fills>
      <borders count="2"><border/><border><left style="medium"><color rgb="FF00FF00"/></left><bottom style="dashed"/></border></borders>
      <cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
        <xf numFmtId="14" fontId="1" fillId="2" borderId="1" applyNumberFormat="1"/>
        <xf numFmtId="999" fontId="0" fillId="3" borderId="0"><alignment horizontal="right" vertical="top" wrapText="1"/></xf></cellXfs>
    </styleSheet>"#;
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
      <row r="1"><c r="A1" s="1"><v>0</v></c><c r="B1" s="2"><v>5</v></c></row></sheetData></worksheet>"#;
    let wb_xml = WB.replace("<sheets>", "<workbookPr date1904=\"1\"/><sheets>");
    let rels = WB_RELS.replace(
        "</Relationships>",
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
    );
    let bytes = package(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        ),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", &wb_xml),
        ("xl/_rels/workbook.xml.rels", &rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);
    let imported = kernova_xlsx::import(&bytes).unwrap();
    let wb = &imported.workbook;
    let s = wb.sheets()[0].id();
    assert!(wb.calculation().from_1904);
    assert_eq!(wb.value(s, at("A1")), Value::Number(0.0));
    assert_eq!(wb.display(s, at("A1")), "1904/1/1");
    let date = wb.cell_style(s, at("A1"));
    assert_eq!(date.fill, Some(Color::theme(ThemeSlot::Accent1)));
    assert_eq!(date.fill.unwrap().to_hex(), "4472C4");
    assert_eq!(date.color, Some(Color::rgb(0xFF, 0, 0)));
    assert!(date.bold);
    assert_eq!(date.font.as_deref(), Some("宋体"));
    assert_eq!(date.font_size, Some(16.0));
    assert_eq!(
        date.borders.left.map(|l| l.color),
        Some(Some(Color::rgb(0, 0xFF, 0)))
    );
    assert_eq!(
        date.borders.bottom.map(|l| l.kind),
        Some(kernova_sheet::BorderKind::Dashed)
    );
    let tinted = wb.cell_style(s, at("B1"));
    let half = ThemeColor::lighter(ThemeSlot::Accent1, 0.5);
    assert_eq!(tinted.fill, Some(Color::theme(half)));
    assert_eq!(tinted.h_align, HAlign::Right);
    assert!(tinted.wrap);
    assert_eq!(tinted.number_format, None);
    let text = imported.warnings.join("\n");
    assert!(text.contains("数字格式"), "{text}");
}

#[test]
fn page_setup_print_areas_and_sheet_views_go_both_ways() {
    use kernova_sheet::{PageScale, PageSetup, Paper};
    let mut wb = sample();
    let first = wb.sheets()[0].id();
    let (second, _) = wb
        .edit(Origin::User, |tx| {
            let second = tx.add_sheet(Some("销售 明细"), None)?;
            tx.set_input(second, at("A1"), "x")?;
            tx.set_page_setup(
                first,
                PageSetup {
                    landscape: true,
                    paper: Paper::A3,
                    scale: PageScale::FitTo { wide: 1, tall: 0 },
                    print_area: Some("A1:C5".parse().unwrap()),
                    gridlines: true,
                },
            )?;
            tx.set_page_setup(
                second,
                PageSetup {
                    scale: PageScale::Percent(75),
                    print_area: Some("B2".parse().unwrap()),
                    ..PageSetup::default()
                },
            )?;
            Ok(second)
        })
        .unwrap();
    wb.edit(Origin::User, |tx| {
        tx.set_sheet_view(second, false, false)?;
        tx.set_sheet_zoom(second, Some(326))
    })
    .unwrap();
    let bytes = kernova_xlsx::export(&wb).unwrap();
    let imported = kernova_xlsx::import(&bytes).unwrap().workbook;
    let page = |sheet| imported.sheet(sheet).unwrap().props().page.clone();
    let props = imported.sheet(second).unwrap().props();
    assert!(props.gridlines_hidden && props.headings_hidden);
    assert_eq!(props.zoom, Some(326));
    assert_eq!(imported.sheet(first).unwrap().props().zoom, None);
    assert!(!imported.sheet(first).unwrap().props().gridlines_hidden);
    assert_eq!(page(first), wb.sheet(first).unwrap().props().page);
    assert_eq!(page(second), wb.sheet(second).unwrap().props().page);
}

#[test]
fn filters_go_both_ways_with_the_rows_they_hide() {
    use kernova_sheet::{ColumnFilter, Condition, FilterOp};
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let rows = [
        ["产品", "一月"],
        ["苹果", "1200"],
        ["香蕉", "860"],
        ["橙子", "640"],
        ["葡萄", "1530"],
    ];
    wb.edit(Origin::User, |tx| {
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                tx.set_input(sheet, CellRef::new(r as u32, c as u32), text)?;
            }
        }
        tx.set_row_height(sheet, 2, Some(30.0))?;
        tx.set_auto_filter(sheet, Some("A1:B5".parse().unwrap()))?;
        tx.filter_column(
            sheet,
            0,
            Some(ColumnFilter::Values {
                texts: ["苹果", "香蕉", "葡萄"].map(str::to_owned).into(),
                blanks: true,
            }),
        )?;
        tx.filter_column(
            sheet,
            1,
            Some(ColumnFilter::Custom {
                first: Condition {
                    op: FilterOp::Less,
                    value: "900".into(),
                },
                second: Some(Condition {
                    op: FilterOp::Contains,
                    value: "5".into(),
                }),
                and: false,
            }),
        )
    })
    .unwrap();
    let filter = wb.sheets()[0].props().filter.clone().unwrap();
    assert_eq!(filter.hidden.iter().copied().collect::<Vec<_>>(), [1, 3]);
    let bytes = kernova_xlsx::export(&wb).unwrap();
    let imported = kernova_xlsx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let props = imported.workbook.sheets()[0].props().clone();
    assert_eq!(props.filter, Some(filter));
    // The rows the filter hid keep their height to come back with.
    assert_eq!(props.rows.get(&2), Some(&30.0));
    assert_eq!(props.rows.get(&1), None);
    // As Excel writes 包含 and 不等于, and a row it hid on its own.
    let sheet_xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
        <row r="1"><c r="A1" t="inlineStr"><is><t>水果</t></is></c></row>
        <row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>香蕉</t></is></c></row>
        <row r="3"><c r="A3" t="inlineStr"><is><t>苹果</t></is></c></row>
        <row r="9" hidden="1"/>
        </sheetData><autoFilter ref="A1:A3"><filterColumn colId="0"><customFilters and="1">
        <customFilter val="*果*"/><customFilter operator="notEqual" val="蕉"/></customFilters>
        </filterColumn></autoFilter></worksheet>"#;
    let read = kernova_xlsx::import(&one_sheet(sheet_xml)).unwrap();
    let props = read.workbook.sheets()[0].props().clone();
    let filter = props.filter.unwrap();
    assert_eq!(
        filter.columns.get(&0),
        Some(&ColumnFilter::Custom {
            first: Condition {
                op: FilterOp::Contains,
                value: "果".into(),
            },
            second: Some(Condition {
                op: FilterOp::NotEqual,
                value: "蕉".into(),
            }),
            and: true,
        })
    );
    assert_eq!(filter.hidden.iter().copied().collect::<Vec<_>>(), [1]);
    assert_eq!(props.rows.get(&8), Some(&0.0), "hidden outside the filter");
}

#[test]
fn defined_names_go_both_ways() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.rename_sheet(sheet, "销售")?;
        tx.set_input(sheet, at("B2"), "1200")?;
        tx.set_input(sheet, at("B3"), "860")?;
        tx.define_name("一月", Some("$B$2:$B$3"), sheet)?;
        tx.set_input(sheet, at("C1"), "=SUM(一月)")
    })
    .unwrap();
    let bytes = kernova_xlsx::export(&wb).unwrap();
    let imported = kernova_xlsx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let read = imported.workbook;
    assert_eq!(
        read.defined_name("一月").map(|d| d.refers_to.as_str()),
        Some("销售!$B$2:$B$3")
    );
    assert_eq!(
        read.value(read.sheets()[0].id(), at("C1")),
        Value::Number(2060.)
    );
    // As Excel writes them: one of the workbook, one of a sheet only.
    let wb_xml = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets><definedNames><definedName name="单价">S!$A$1</definedName><definedName name="本地" localSheetId="0">S!$A$2</definedName></definedNames></workbook>"#;
    let sheet_xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>5</v></c><c r="B1"><f>单价*2</f><v>10</v></c></row></sheetData></worksheet>"#;
    let file = package(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        ),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", wb_xml),
        ("xl/_rels/workbook.xml.rels", WB_RELS),
        ("xl/worksheets/sheet1.xml", sheet_xml),
    ]);
    let imported = kernova_xlsx::import(&file).unwrap();
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let read = imported.workbook;
    assert!(read.defined_name("本地").is_none());
    assert_eq!(
        read.value(read.sheets()[0].id(), at("B1")),
        Value::Number(10.)
    );
}
