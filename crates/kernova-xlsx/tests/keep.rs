//! Saving into the file a workbook came from: what Kernova does not show
//! stays, follows the cells it is about, and goes when they go.
//!
//! `fixtures/rich.txt` is a workbook written by hand that has a bit of
//! everything. Each test changes it in one way and looks at the parts.

use kernova_ooxml::xml::{Element, parse};
use kernova_sheet::{
    BorderKind, BorderLine, Calculation, CellRange, CellRef, CellStyle, Color, History, Origin,
    SheetId, SortKey, SortOptions, ThemeColor, ThemeSlot, Tx, Workbook,
};
use kernova_xlsx::{Exported, FileKind, XlsxError, export, export_as, import};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

type Parts = BTreeMap<String, Vec<u8>>;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn area(text: &str) -> CellRange {
    text.parse().unwrap()
}

/// The parts of the fixture, in its order.
fn sections() -> Vec<(String, Vec<u8>)> {
    let text = include_str!("fixtures/rich.txt").replace("\r\n", "\n");
    format!("\n{text}")
        .split("\n### ")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('\n').unwrap();
            let body = body.trim_end_matches('\n');
            let bytes = if name.ends_with(".png") || name.ends_with(".bin") {
                (0..body.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap())
                    .collect()
            } else {
                body.as_bytes().to_vec()
            };
            (name.to_owned(), bytes)
        })
        .collect()
}

fn pack(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn rich() -> Vec<u8> {
    pack(&sections())
}

/// The fixture with some text of a part replaced.
fn rich_with(changes: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut parts = sections();
    for (part, from, to) in changes {
        let (_, bytes) = parts.iter_mut().find(|(name, _)| name == part).unwrap();
        let text = String::from_utf8(std::mem::take(bytes)).unwrap();
        assert!(text.contains(from), "{part} has no {from}");
        *bytes = text.replace(from, to).into_bytes();
    }
    pack(&parts)
}

fn unpack(bytes: &[u8]) -> Parts {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut file = zip.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (file.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn text(parts: &Parts, part: &str) -> String {
    String::from_utf8(
        parts
            .get(part)
            .unwrap_or_else(|| panic!("no {part}"))
            .clone(),
    )
    .unwrap()
}

fn xml(parts: &Parts, part: &str) -> Element {
    parse(&parts[part]).unwrap()
}

/// Every element named `name`, at any depth.
fn all<'a>(root: &'a Element, name: &str) -> Vec<&'a Element> {
    let mut found = Vec::new();
    if root.is(name) {
        found.push(root);
    }
    for child in root.elements() {
        found.extend(all(child, name));
    }
    found
}

fn attrs(root: &Element, name: &str, attribute: &str) -> Vec<String> {
    all(root, name)
        .into_iter()
        .filter_map(|elem| elem.attr(attribute).map(str::to_owned))
        .collect()
}

fn texts(root: &Element, name: &str) -> Vec<String> {
    all(root, name).into_iter().map(Element::text).collect()
}

/// Markup with a line for each tag, for a difference one can read.
fn lines(markup: &str) -> Vec<&str> {
    markup.split_inclusive('>').collect()
}

struct Book {
    source: Vec<u8>,
    wb: Workbook,
    history: History,
}

impl Book {
    fn open(source: Vec<u8>) -> Self {
        let wb = import(&source).unwrap().workbook;
        Book {
            source,
            wb,
            history: History::default(),
        }
    }

    fn rich() -> Self {
        Self::open(rich())
    }

    fn sheet(&self, name: &str) -> SheetId {
        self.wb
            .sheets()
            .iter()
            .find(|sheet| sheet.name() == name)
            .unwrap_or_else(|| panic!("no sheet {name}"))
            .id()
    }

    fn edit(&mut self, f: impl FnOnce(&mut Tx) -> Result<(), kernova_sheet::EditError>) {
        let ((), transaction) = self.wb.edit(Origin::User, f).unwrap();
        self.history.record(transaction);
    }

    fn undo_all(&mut self) {
        while self.history.undo(&mut self.wb).unwrap().is_some() {}
    }

    /// Saves, and looks whether the file is a sound one that says what the
    /// workbook says.
    fn save(&self) -> Parts {
        let bytes = export(&self.wb).unwrap();
        let parts = unpack(&bytes);
        assert_sound(&parts);
        parts
    }
}

/// Everything in the package that names something else names something that
/// is there.
fn assert_sound(parts: &Parts) {
    let types = xml(parts, "[Content_Types].xml");
    let overrides: BTreeSet<String> = attrs(&types, "ct:Override", "PartName")
        .into_iter()
        .map(|name| name.trim_start_matches('/').to_owned())
        .collect();
    for part in &overrides {
        assert!(parts.contains_key(part), "a type for {part}, not there");
    }
    let mut reached = BTreeSet::from(["[Content_Types].xml".to_owned()]);
    for part in parts.keys().filter(|part| part.ends_with(".rels")) {
        let source = part.replacen("_rels/", "", 1);
        let source = source.trim_end_matches(".rels");
        assert!(
            source.is_empty() || parts.contains_key(source),
            "relationships of {source}, not there"
        );
        reached.insert(part.clone());
        let mut ids = BTreeSet::new();
        for rel in all(&xml(parts, part), "rel:Relationship") {
            let id = rel.attr("Id").unwrap().to_owned();
            assert!(ids.insert(id.clone()), "{part}: {id} twice");
            if rel.attr("TargetMode") == Some("External") {
                continue;
            }
            let target = rel.attr("Target").unwrap();
            let mut path: Vec<&str> = match target.strip_prefix('/') {
                Some(_) => Vec::new(),
                None => source.split('/').collect(),
            };
            path.pop();
            for step in target.split('/').filter(|step| !step.is_empty()) {
                if step == ".." {
                    path.pop();
                } else {
                    path.push(step);
                }
            }
            let path = path.join("/");
            assert!(parts.contains_key(&path), "{part}: {path} is not there");
            reached.insert(path);
        }
        if !source.is_empty() && !source.ends_with(".vml") {
            let used: BTreeSet<String> = {
                let mut used = BTreeSet::new();
                fn walk(elem: &Element, used: &mut BTreeSet<String>) {
                    for (name, value) in &elem.attrs {
                        if name.starts_with("r:") {
                            used.insert(value.clone());
                        }
                    }
                    elem.elements().for_each(|child| walk(child, used));
                }
                walk(&xml(parts, source), &mut used);
                used
            };
            for id in used {
                assert!(ids.contains(&id), "{source} uses {id}, which is not there");
            }
        }
    }
    for part in parts.keys() {
        assert!(reached.contains(part), "nothing leads to {part}");
    }

    let book = xml(parts, "xl/workbook.xml");
    let sheets = all(&book, "x:sheet").len();
    for place in attrs(&book, "x:definedName", "localSheetId") {
        assert!(place.parse::<usize>().unwrap() < sheets, "a name's sheet");
    }
    let names = attrs(&book, "x:definedName", "name");
    let numbers: BTreeSet<String> = attrs(&book, "x:sheet", "sheetId").into_iter().collect();
    assert_eq!(numbers.len(), sheets, "the numbers of the sheets");

    let strings = all(&xml(parts, "xl/sharedStrings.xml"), "x:si").len();
    let styles = xml(parts, "xl/styles.xml");
    let count = |list: &str| styles.child(list).map_or(0, |list| list.elements().count());
    let formats = count("x:cellXfs");
    for xf in styles.child("x:cellXfs").unwrap().elements() {
        for (name, list) in [
            ("fontId", "x:fonts"),
            ("fillId", "x:fills"),
            ("borderId", "x:borders"),
        ] {
            assert!(xf.attr(name).unwrap().parse::<usize>().unwrap() < count(list));
        }
    }
    for list in ["x:fonts", "x:fills", "x:borders", "x:cellXfs", "x:dxfs"] {
        let said = styles.child(list).unwrap().attr("count").unwrap();
        assert_eq!(said, count(list).to_string(), "{list}");
    }

    let mut caches = BTreeSet::new();
    let mut slicers = BTreeSet::new();
    let mut tables = BTreeMap::new();
    let mut pivots = BTreeSet::new();
    for (part, _) in parts.iter().filter(|(part, _)| part.ends_with(".xml")) {
        let root = xml(parts, part);
        if part.starts_with("xl/worksheets/") {
            let mut last = CellRef::new(0, 0);
            for (index, cell) in all(&root, "x:c").into_iter().enumerate() {
                let place: CellRef = cell.attr("r").unwrap().parse().unwrap();
                assert!(index == 0 || place > last, "{part}: {place} after {last}");
                last = place;
                if cell.attr("t") == Some("s") {
                    let index = cell.child("x:v").unwrap().text();
                    assert!(index.parse::<usize>().unwrap() < strings, "{part}!{place}");
                }
                if let Some(format) = cell.attr("s") {
                    assert!(format.parse::<usize>().unwrap() < formats, "{part}!{place}");
                }
            }
            for list in ["x:mergeCells", "x:dataValidations", "x:tableParts"] {
                if let Some(list) = root.child(list) {
                    assert!(list.elements().next().is_some(), "{part}: an empty list");
                    let count = list.elements().count().to_string();
                    assert_eq!(list.attr("count"), Some(&*count), "{part}: {}", list.name);
                }
            }
            if part.contains("sheet1.xml") || part.contains("comments") {
                assert_eq!(
                    parts.contains_key("xl/comments1.xml"),
                    root.child("x:legacyDrawing").is_some(),
                    "the boxes of notes"
                );
            }
        } else if part.starts_with("xl/slicerCaches/") || part.starts_with("xl/timelineCaches/") {
            caches.insert(root.attr("name").unwrap().to_owned());
        } else if part.starts_with("xl/slicers/") || part.starts_with("xl/timelines/") {
            for elem in root.elements() {
                slicers.insert((
                    elem.attr("name").unwrap().to_owned(),
                    elem.attr("cache").unwrap().to_owned(),
                ));
            }
        } else if part.starts_with("xl/tables/") {
            let columns = attrs(&root, "x:tableColumn", "name");
            let range: CellRange = root.attr("ref").unwrap().parse().unwrap();
            assert_eq!(columns.len(), range.cols() as usize, "{part}");
            tables.insert(root.attr("id").unwrap().to_owned(), columns);
        } else if part.starts_with("xl/pivotTables/") {
            pivots.insert(root.attr("name").unwrap().to_owned());
        }
    }
    for (_, cache) in &slicers {
        assert!(caches.contains(cache), "no cache {cache}");
        assert!(names.contains(cache), "no name {cache}");
    }
    for cache in &caches {
        assert!(
            slicers.iter().any(|(_, known)| known == cache),
            "a cache {cache} without a box"
        );
    }
    for (part, _) in parts.iter().filter(|(part, _)| part.starts_with("xl/")) {
        if part.contains("Caches/") {
            let root = xml(parts, part);
            for table in attrs(&root, "x15:tableSlicerCache", "tableId") {
                assert!(tables.contains_key(&table), "{part}: no table {table}");
            }
            for kind in ["x14:pivotTable", "x15:pivotTable"] {
                for pivot in all(&root, kind) {
                    assert!(pivots.contains(pivot.attr("name").unwrap()), "{part}");
                    assert!(numbers.contains(pivot.attr("tabId").unwrap()), "{part}");
                }
            }
        } else if part.starts_with("xl/drawings/") && part.ends_with(".xml") {
            let root = xml(parts, part);
            for kind in ["sle:slicer", "tsle:timeslicer"] {
                for name in attrs(&root, kind, "name") {
                    assert!(
                        slicers.iter().any(|(known, _)| *known == name),
                        "{part}: no slicer {name}"
                    );
                }
            }
        }
    }
}

/// The parts that differ from the source, those gone and new ones included.
fn changed(book: &Book, parts: &Parts) -> Vec<String> {
    let source = unpack(&book.source);
    source
        .keys()
        .chain(parts.keys())
        .filter(|part| source.get(*part) != parts.get(*part))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// ----- What nobody touched ---------------------------------------------------

#[test]
fn a_file_nobody_changed_is_saved_as_it_was() {
    let book = Book::rich();
    assert_eq!(export(&book.wb).unwrap(), book.source);
    let sample = include_bytes!("fixtures/libreoffice-sample.xlsx");
    let wb = import(sample).unwrap().workbook;
    assert_eq!(export(&wb).unwrap(), sample);
}

#[test]
fn what_does_not_show_is_counted() {
    let read = import(&rich()).unwrap();
    assert_eq!(
        read.kept,
        [
            "图表 1 个",
            "图表工作表 1 张",
            "数据透视表 1 个",
            "切片器和日程表 3 个",
            "图片 1 张",
            "形状和文本框 1 个",
            "批注 2 条",
            "条件格式 4 条",
            "数据验证 3 条",
            "迷你图 4 个",
            "超链接 2 个",
            "工作表保护 1 处",
            "套用了表格格式的区域 1 个",
        ]
    );
    let warnings = read.warnings.join("\n");
    for shown_otherwise in ["渐变填充", "转了方向", "一部分文字", "模拟运算表"] {
        assert!(warnings.contains(shown_otherwise), "{shown_otherwise}");
    }
    let read = import(&with_macros()).unwrap();
    assert_eq!(read.kept[0], "宏（不会运行）");
}

#[test]
fn one_cell_changes_only_what_is_about_it() {
    let mut book = Book::rich();
    let sheet = book.sheet("参数");
    book.edit(|tx| tx.set_input(sheet, at("B2"), "8"));
    let parts = book.save();
    // The workbook says that everything is to be calculated again, and the
    // picture of how the file looked goes.
    assert_eq!(
        changed(&book, &parts),
        [
            "_rels/.rels",
            "docProps/thumbnail.png",
            "xl/workbook.xml",
            "xl/worksheets/sheet4.xml"
        ]
    );
    let source = text(&unpack(&book.source), "xl/worksheets/sheet4.xml");
    assert_eq!(
        text(&parts, "xl/worksheets/sheet4.xml"),
        source.replace(
            r#"<v>24</v></c></row>"#,
            r#"<v>24</v></c><c r="B2"><v>8</v></c></row>"#
        )
    );
}

#[test]
fn a_changed_cell_leaves_the_rest_of_its_sheet_as_written() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.set_input(sheet, at("B2"), "11"));
    let parts = book.save();
    let source = text(&unpack(&book.source), "xl/worksheets/sheet1.xml");
    let expected = source
        .replace(
            r#"<c r="B2" s="2"><v>10</v></c>"#,
            r#"<c r="B2" s="2"><v>11</v></c>"#,
        )
        // What the cells that count with it come to.
        .replace(
            r#"<f t="shared" ref="D2:D5" si="0">B2+C2</f><v>30</v>"#,
            r#"<f t="shared" ref="D2:D5" si="0">B2+C2</f><v>31</v>"#,
        )
        .replace(
            r#"SUM(B2:B5*C2:C5)</f><v>339</v>"#,
            r#"SUM(B2:B5*C2:C5)</f><v>359</v>"#,
        )
        .replace(
            r#"<row r="2" spans="1:10" x14ac:dyDescent="0.2">"#,
            r#"<row r="2" x14ac:dyDescent="0.2">"#,
        )
        .replace(
            r#"<row r="6" spans="1:10" x14ac:dyDescent="0.2">"#,
            r#"<row r="6" x14ac:dyDescent="0.2">"#,
        )
        // Line ends between rows mean nothing.
        .replace("</row>\n<row", "</row><row");
    assert_eq!(
        lines(&text(&parts, "xl/worksheets/sheet1.xml")),
        lines(&expected)
    );
    // The chart shows the new number before anything is calculated again.
    let chart = xml(&parts, "xl/charts/chart1.xml");
    let values = all(&chart, "c:val")[0];
    assert_eq!(texts(values, "c:v"), ["11", "5", "7", "12"]);
}

#[test]
fn undoing_everything_gives_the_file_back() {
    let mut book = Book::rich();
    let (first, second) = (book.sheet("销售"), book.sheet("参数"));
    book.edit(|tx| tx.insert_rows(first, 1, 2));
    book.edit(|tx| tx.move_range(first, area("B4:D6"), second, at("C5")));
    book.edit(|tx| tx.delete_columns(first, 0, 1));
    book.edit(|tx| tx.delete_sheet(second));
    book.save();
    book.undo_all();
    assert_eq!(export(&book.wb).unwrap(), book.source);
}

/// The source stays what it was, however often the file is saved.
#[test]
fn saving_again_and_again_adds_nothing() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.insert_rows(sheet, 1, 1));
    let once = export(&book.wb).unwrap();
    assert_eq!(export(&book.wb).unwrap(), once);
    // Opened anew, it is a file like any other.
    let mut again = Book::open(once.clone());
    assert_eq!(export(&again.wb).unwrap(), once);
    let sheet = again.sheet("销售");
    again.edit(|tx| tx.delete_rows(sheet, 1, 1));
    let parts = again.save();
    let source = unpack(&book.source);
    for part in [
        "xl/charts/chart1.xml",
        "xl/comments1.xml",
        "xl/drawings/vmlDrawing1.vml",
        "xl/tables/table1.xml",
        "xl/styles.xml",
        "xl/sharedStrings.xml",
    ] {
        assert_eq!(text(&parts, part), text(&source, part), "{part}");
    }
}

// ----- Rows and columns --------------------------------------------------------

#[test]
fn everything_follows_when_rows_are_put_in() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.insert_rows(sheet, 2, 3));
    let parts = book.save();
    let root = xml(&parts, "xl/worksheets/sheet1.xml");

    // Conditional formats, those of the extension as well.
    assert_eq!(
        attrs(&root, "x:conditionalFormatting", "sqref"),
        ["B2:C8", "D2:D8", "A2:A8"]
    );
    assert_eq!(texts(&root, "x:formula"), ["$F$23", "$D2>$F$23"]);
    assert_eq!(texts(&root, "xm:sqref")[..3], ["D2:D8", "A2:A8", "A2:A8"]);
    // Data validation.
    assert_eq!(attrs(&root, "x:dataValidation", "sqref"), ["B2:C8", "F1"]);
    assert_eq!(texts(&root, "x:formula2"), ["$F$23*10"]);
    // Sparklines: each with its own row.
    let lines = all(&root, "x14:sparkline");
    let lines: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                texts(line, "xm:f")[0].clone(),
                texts(line, "xm:sqref")[0].clone(),
            )
        })
        .collect();
    assert_eq!(lines[0], ("销售!B2:C2".into(), "E2".into()));
    assert_eq!(lines[1], ("销售!B6:C6".into(), "E6".into()));
    // Links, breaks, ignored errors, protected ranges and the filter.
    assert_eq!(attrs(&root, "x:hyperlink", "ref"), ["A13", "A14"]);
    assert_eq!(attrs(&root, "x:brk", "id"), ["13"]);
    assert_eq!(attrs(&root, "x:ignoredError", "sqref"), ["B9"]);
    assert_eq!(attrs(&root, "x:protectedRange", "sqref"), ["B2:C8"]);
    assert_eq!(attrs(&root, "x:autoFilter", "ref"), ["A1:D8"]);
    // The array formula and the what-if table.
    let cells = text(&parts, "xl/worksheets/sheet1.xml");
    assert!(cells.contains(r#"<c r="D9" cm="1"><f t="array" ref="D9">SUM(B2:B8*C2:C8)</f>"#));
    assert!(cells.contains(r#"t="dataTable""#) && cells.contains(r#"r1="F23" r2="F24""#));
    // Rows keep what Kernova does not show of them.
    assert!(cells.contains(r#"<row r="6" outlineLevel="1" x14ac:dyDescent="0.2">"#));

    // Comments, their threads and boxes.
    let notes = xml(&parts, "xl/comments1.xml");
    assert_eq!(attrs(&notes, "x:comment", "ref"), ["B2", "C7"]);
    let threads = text(&parts, "xl/threadedComments/threadedComment1.xml");
    assert_eq!(threads.matches(r#"ref="C7""#).count(), 2);
    let boxes = text(&parts, "xl/drawings/vmlDrawing1.vml");
    assert!(boxes.contains("<x:Row>6</x:Row>"));
    assert!(boxes.contains("3, 15, 5, 10, 5, 15, 9, 4"));

    // Charts on both sheets, their data and their place.
    let chart = xml(&parts, "xl/charts/chart1.xml");
    assert_eq!(
        texts(&chart, "c:f"),
        [
            "销售!$B$1",
            "销售!$A$2:$A$8",
            "销售!$B$2:$B$8",
            "销售!$C$1",
            "销售!$A$2:$A$8",
            "销售!$C$2:$C$8"
        ]
    );
    let pie = xml(&parts, "xl/charts/chart2.xml");
    assert_eq!(texts(&pie, "c:f")[2], "销售!$D$2:$D$8");
    let drawing = xml(&parts, "xl/drawings/drawing1.xml");
    assert_eq!(
        texts(&drawing, "xdr:row"),
        ["7", "19", "20", "12", "15", "1", "10"]
    );
    assert_eq!(attrs(&drawing, "xdr:sp", "textlink"), ["$D$9", ""]);

    // The workbook's names, and what the pivot table is made from.
    let names: BTreeMap<String, String> = all(&xml(&parts, "xl/workbook.xml"), "x:definedName")
        .into_iter()
        .map(|name| (name.attr("name").unwrap().to_owned(), name.text()))
        .collect();
    assert_eq!(names["_xlnm._FilterDatabase"], "销售!$A$1:$D$8");
    assert_eq!(names["_xlnm.Print_Titles"], "销售!$A:$A,销售!$1:$1");
    assert_eq!(names["内部"], "销售!$F$23");
    assert_eq!(names["总表"], "OFFSET(销售!$A$1,0,0,5,4)");
    let cache = xml(&parts, "xl/pivotCache/pivotCacheDefinition1.xml");
    assert_eq!(attrs(&cache, "x:worksheetSource", "ref"), ["A1:D8"]);
}

#[test]
fn what_is_on_deleted_rows_goes() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    // The rows of both comments, the links, and the array formula.
    book.edit(|tx| tx.delete_rows(sheet, 1, 10));
    let parts = book.save();
    for part in [
        "xl/comments1.xml",
        "xl/drawings/vmlDrawing1.vml",
        "xl/threadedComments/threadedComment1.xml",
    ] {
        assert!(!parts.contains_key(part), "{part}");
    }
    let root = xml(&parts, "xl/worksheets/sheet1.xml");
    for gone in [
        "x:conditionalFormatting",
        "x14:conditionalFormatting",
        "x14:sparklineGroup",
        "x:hyperlinks",
        "x:legacyDrawing",
        "x:protectedRanges",
        "x:ignoredErrors",
    ] {
        assert!(all(&root, gone).is_empty(), "{gone}");
    }
    assert_eq!(attrs(&root, "x:dataValidation", "sqref"), ["F1"]);
    // A chart whose cells are gone says so, as in Excel, and keeps what it
    // looks like.
    let chart = xml(&parts, "xl/charts/chart1.xml");
    assert_eq!(texts(&chart, "c:f")[2], "#REF!");
    assert!(chart.child("c:chart").unwrap().child("c:title").is_some());
    // Nobody may find the text of a deleted cell in the file.
    let strings = text(&parts, "xl/sharedStrings.xml");
    assert!(!strings.contains("加粗变红") && !strings.contains("官网"));
    assert!(strings.contains("内部资料"));
}

#[test]
fn columns_take_their_width_format_and_filter_along() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.insert_columns(sheet, 1, 1));
    let parts = book.save();
    let root = xml(&parts, "xl/worksheets/sheet1.xml");
    let columns: Vec<_> = all(&root, "x:col")
        .into_iter()
        .map(|col| {
            let get = |name: &str| col.attr(name).unwrap_or("-").to_owned();
            [get("min"), get("max"), get("style"), get("outlineLevel")].join(" ")
        })
        .collect();
    assert_eq!(columns, ["1 1 - -", "3 4 2 1", "7 7 - -"]);
    assert_eq!(attrs(&root, "x:filterColumn", "colId"), ["2"]);
    assert_eq!(attrs(&root, "x:top10", "val"), ["10"]);
}

// ----- Tables ----------------------------------------------------------------------

#[test]
fn a_tables_columns_follow_with_the_formulas_that_name_them() {
    let mut book = Book::rich();
    let sheet = book.sheet("明细");
    book.edit(|tx| tx.insert_columns(sheet, 2, 1));
    book.edit(|tx| tx.set_input(sheet, at("B1"), "进价"));
    let parts = book.save();
    let table = xml(&parts, "xl/tables/table1.xml");
    assert_eq!(table.attr("ref"), Some("A1:E4"));
    assert_eq!(
        attrs(&table, "x:tableColumn", "name"),
        ["名称", "进价", "列3", "数量", "金额"]
    );
    assert_eq!(
        attrs(&table, "x:tableColumn", "id"),
        ["1", "2", "5", "3", "4"]
    );
    // The new column's heading is text in its cell as well.
    let cells = text(&parts, "xl/worksheets/sheet2.xml");
    assert!(cells.contains(r#"<c r="C1" t="s">"#));
    let formula = "明细表[[#This Row],[进价]]*明细表[[#This Row],[数量]]";
    assert_eq!(cells.matches(formula).count(), 3);
    assert!(cells.contains("SUM(明细表[[进价]:[数量]])"));
    assert_eq!(texts(&table, "x:calculatedColumnFormula"), [formula]);
}

#[test]
fn an_array_formula_in_a_tables_heading_is_text_in_the_file() {
    let mut book = Book::rich();
    let sheet = book.sheet("明细");
    book.edit(|tx| tx.set_array_formula(sheet, area("A1"), "\"品\"&\"名\""));
    let parts = book.save();
    let table = xml(&parts, "xl/tables/table1.xml");
    assert_eq!(attrs(&table, "x:tableColumn", "name")[0], "品名");
}

#[test]
fn a_slicer_goes_with_the_column_it_filters() {
    let mut book = Book::rich();
    let sheet = book.sheet("明细");
    book.edit(|tx| tx.set_input(sheet, at("A1"), "品名"));
    let parts = book.save();
    let cache = xml(&parts, "xl/slicerCaches/slicerCache2.xml");
    assert_eq!(cache.attr("sourceName"), Some("品名"));

    book.edit(|tx| tx.delete_columns(sheet, 0, 1));
    let parts = book.save();
    assert!(!parts.contains_key("xl/slicers/slicer2.xml"));
    assert!(!parts.contains_key("xl/slicerCaches/slicerCache2.xml"));
    // The other slicer, for the pivot table, stays.
    assert!(parts.contains_key("xl/slicers/slicer1.xml"));
    let workbook = text(&parts, "xl/workbook.xml");
    assert!(!workbook.contains("Slicer_名称") && workbook.contains("Slicer_产品"));
    let drawing = xml(&parts, "xl/drawings/drawing2.xml");
    assert!(all(&drawing, "sle:slicer").is_empty());
}

// ----- Moving and sorting -------------------------------------------------------------

#[test]
fn a_cut_takes_along_what_is_on_the_cells() {
    let mut book = Book::rich();
    let (from, to) = (book.sheet("销售"), book.sheet("参数"));
    book.edit(|tx| tx.move_range(from, area("B2:D4"), to, at("C5")));
    let parts = book.save();
    let there = xml(&parts, "xl/worksheets/sheet4.xml");
    assert_eq!(
        attrs(&there, "x:conditionalFormatting", "sqref"),
        ["C5:D7", "E5:E7"]
    );
    assert_eq!(texts(&there, "x:formula"), ["销售!$F$20"]);
    assert_eq!(attrs(&there, "x:dataValidation", "sqref"), ["C5:D7"]);
    let priorities = attrs(&there, "x:cfRule", "priority");
    assert_eq!(BTreeSet::from_iter(&priorities).len(), 2, "{priorities:?}");
    // The data bar's second half, in the extension.
    assert_eq!(texts(&there, "xm:sqref"), ["E5:E7"]);

    let rels = xml(&parts, "xl/worksheets/_rels/sheet4.xml.rels");
    let target = |kind: &str| {
        let rel = all(&rels, "rel:Relationship")
            .into_iter()
            .find(|rel| rel.attr("Type").unwrap().ends_with(kind))
            .unwrap_or_else(|| panic!("no {kind}"));
        rel.attr("Target").unwrap().replace("../", "xl/")
    };
    let notes = xml(&parts, &target("/comments"));
    assert_eq!(attrs(&notes, "x:comment", "ref"), ["C5", "D7"]);
    assert_eq!(texts(&notes, "x:author")[0], "小王");
    // Nothing that only the part it came from allows.
    assert!(!text(&parts, &target("/comments")).contains("xr:"));
    let threads = xml(&parts, &target("/threadedComment"));
    assert_eq!(
        attrs(&threads, "x18tc:threadedComment", "ref"),
        ["D7", "D7"]
    );
    let boxes = text(&parts, &target("/vmlDrawing"));
    assert_eq!(boxes.matches("<v:shape ").count(), 2);
    assert!(boxes.contains("<x:Row>6</x:Row>") && boxes.contains("<x:Column>3</x:Column>"));
    // Nothing of them stays behind.
    assert!(!parts.contains_key("xl/comments1.xml"));
    let here = xml(&parts, "xl/worksheets/sheet1.xml");
    assert!(here.child("x:legacyDrawing").is_none());
    assert_eq!(
        attrs(&here, "x:conditionalFormatting", "sqref"),
        ["B5:C5", "D5", "A2:A5"]
    );
}

#[test]
fn a_cut_link_keeps_its_address() {
    let mut book = Book::rich();
    let (from, to) = (book.sheet("销售"), book.sheet("参数"));
    book.edit(|tx| tx.move_range(from, area("A10:A11"), to, at("B5")));
    let parts = book.save();
    let there = xml(&parts, "xl/worksheets/sheet4.xml");
    assert_eq!(attrs(&there, "x:hyperlink", "ref"), ["B5", "B6"]);
    assert_eq!(attrs(&there, "x:hyperlink", "location"), ["明细!A1"]);
    let rels = xml(&parts, "xl/worksheets/_rels/sheet4.xml.rels");
    assert_eq!(
        attrs(&rels, "rel:Relationship", "Target"),
        ["https://example.com/a?b=1&c=2"]
    );
    let old = text(&parts, "xl/worksheets/_rels/sheet1.xml.rels");
    assert!(!old.contains("example.com"));
}

#[test]
fn comments_and_links_go_with_sorted_rows() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| {
        tx.sort(
            sheet,
            area("A2:C5"),
            &SortOptions {
                keys: vec![SortKey {
                    line: 1,
                    descending: false,
                }],
                ..SortOptions::default()
            },
        )
    });
    // 5, 7, 10, 12: the first row is the third now, and the third the second.
    let parts = book.save();
    let notes = xml(&parts, "xl/comments1.xml");
    assert_eq!(attrs(&notes, "x:comment", "ref"), ["B4", "C3"]);
    let threads = xml(&parts, "xl/threadedComments/threadedComment1.xml");
    assert_eq!(
        attrs(&threads, "x18tc:threadedComment", "ref"),
        ["C3", "C3"]
    );
}

// ----- Sheets --------------------------------------------------------------------------

#[test]
fn a_new_name_reaches_everything_that_uses_it() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.rename_sheet(sheet, "2026 销售"));
    let parts = book.save();
    for (part, bytes) in &parts {
        if part.ends_with(".xml") && part != "docProps/core.xml" {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains("销售!"), "{part}");
            assert!(!text.contains(r#"sheet="销售""#), "{part}");
        }
    }
    let chart = xml(&parts, "xl/charts/chart2.xml");
    assert_eq!(texts(&chart, "c:f")[0], "'2026 销售'!$D$1");
    let root = xml(&parts, "xl/worksheets/sheet1.xml");
    assert!(texts(&root, "xm:f").contains(&"'2026 销售'!B2:C2".to_owned()));
}

#[test]
fn a_deleted_sheet_takes_its_parts_along() {
    let mut book = Book::rich();
    let sheet = book.sheet("透 视");
    book.edit(|tx| tx.delete_sheet(sheet));
    let parts = book.save();
    for part in parts.keys() {
        for gone in [
            "pivot",
            "timeline",
            "drawing4",
            "sheet3",
            "slicer1",
            "slicerCache1",
        ] {
            assert!(!part.contains(gone), "{part}");
        }
    }
    let workbook = text(&parts, "xl/workbook.xml");
    assert!(!workbook.contains("pivotCaches") && !workbook.contains("Timeline"));
    assert!(!workbook.contains("Slicer_产品") && workbook.contains("Slicer_名称"));
    // The slicer on another sheet was only for its pivot table.
    let drawing = xml(&parts, "xl/drawings/drawing1.xml");
    assert_eq!(all(&drawing, "xdr:graphicFrame").len(), 1);
    // The chart sheet stays where it was, and names count anew.
    assert_eq!(
        attrs(&xml(&parts, "xl/workbook.xml"), "x:sheet", "name"),
        ["销售", "明细", "图表页", "参数"]
    );
}

#[test]
fn names_keep_to_their_sheet_when_sheets_change_places() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.move_sheet(sheet, 3));
    book.edit(|tx| tx.add_sheet(Some("封面"), Some(0)).map(|_| ()));
    let parts = book.save();
    let workbook = xml(&parts, "xl/workbook.xml");
    let sheets = attrs(&workbook, "x:sheet", "name");
    assert_eq!(sheets, ["封面", "明细", "图表页", "透 视", "参数", "销售"]);
    assert_eq!(
        attrs(&workbook, "x:definedName", "localSheetId"),
        ["5", "5", "5"]
    );
    // Still very hidden, which Kernova shows as hidden.
    let hidden = all(&workbook, "x:sheet")[4];
    assert_eq!(hidden.attr("state"), Some("veryHidden"));
}

// ----- Formats ---------------------------------------------------------------------------

#[test]
fn a_changed_format_keeps_what_kernova_does_not_show() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.update_style(sheet, area("F1:F5"), |style| style.bold = true));
    let parts = book.save();
    let styles = xml(&parts, "xl/styles.xml");
    let formats: Vec<_> = styles.child("x:cellXfs").unwrap().elements().collect();
    let fonts: Vec<_> = styles.child("x:fonts").unwrap().elements().collect();
    let cells = xml(&parts, "xl/worksheets/sheet1.xml");
    let format = |place: &str| {
        let cell = all(&cells, "x:c")
            .into_iter()
            .find(|cell| cell.attr("r") == Some(place))
            .unwrap();
        formats[cell.attr("s").unwrap().parse::<usize>().unwrap()]
    };
    let font = |place: &str| {
        fonts[format(place)
            .attr("fontId")
            .unwrap()
            .parse::<usize>()
            .unwrap()]
    };
    // Turned text, a colour of the theme, an unlocked cell, a gradient.
    let turned = format("F1").child("x:alignment").unwrap();
    assert_eq!(turned.attr("textRotation"), Some("45"));
    let color = font("F2").child("x:color").unwrap();
    assert_eq!(color.attr("theme"), Some("4"));
    assert!(color.attr("tint").is_some());
    for cell in ["F3", "F4"] {
        let protection = format(cell).child("x:protection").unwrap();
        assert_eq!(protection.attr("locked"), Some("0"), "{cell}");
    }
    assert_eq!(format("F5").attr("fillId"), Some("3"));
    for cell in ["F1", "F2", "F3", "F4", "F5"] {
        assert!(font(cell).child("x:b").is_some(), "{cell}");
        assert!(font(cell).child("x:scheme").is_some(), "{cell}");
    }
    // The formats there were are where they were.
    let before = xml(&unpack(&book.source), "xl/styles.xml");
    let before: Vec<_> = before
        .child("x:cellXfs")
        .unwrap()
        .elements()
        .cloned()
        .collect();
    assert!(before.iter().zip(&formats).all(|(old, new)| old == *new));
}

/// Formats in a choice between ways to write them, as Hancom writes them,
/// count like the others.
#[test]
fn formats_in_a_choice_have_their_place() {
    const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let font = r#"<font><sz val="12"/><color theme="4" tint="0.39997558519241921"/><name val="等线"/><family val="2"/><scheme val="minor"/></font>"#;
    let choice = format!(
        r#"<mc:AlternateContent xmlns:mc="{MC}"><mc:Choice Requires="hs" xmlns:hs="urn:hs">{}</mc:Choice><mc:Fallback>{font}</mc:Fallback></mc:AlternateContent>"#,
        font.replace("<font>", r#"<font hs:extension="1">"#)
    );
    let mut book = Book::open(rich_with(&[("xl/styles.xml", font, &choice)]));
    let sheet = book.sheet("销售");
    let id = book.wb.sheets()[0].id();
    assert_eq!(book.wb.cell_style(id, at("F2")).font_size, Some(12.0));
    book.edit(|tx| tx.update_style(sheet, area("F2"), |style| style.italic = true));
    let again = import(&export(&book.wb).unwrap()).unwrap().workbook;
    let style = again.cell_style(id, at("F2"));
    assert!(style.italic && style.font_size == Some(12.0), "{style:?}");
}

/// The theme's colours stay the theme's: on the way in, in what is made of
/// them here, and on the way out.
#[test]
fn colours_go_on_following_the_theme() {
    let accent = |slot: ThemeSlot| Some(Color::theme(slot));
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    let looks = |book: &Book| book.wb.cell_style(sheet, at("A1")).clone();
    // As the file's own theme has it, not Office's.
    assert_eq!(looks(&book).fill, accent(ThemeSlot::Accent1));
    assert_eq!(looks(&book).fill.unwrap().to_hex(), "156082");
    assert_eq!(looks(&book).color, accent(ThemeSlot::Background1));
    let tab = book.wb.sheet(sheet).unwrap().props().tab_color;
    assert_eq!(tab, accent(ThemeSlot::Accent1));

    let lighter = Color::theme(ThemeColor::lighter(ThemeSlot::Accent6, 0.4));
    book.edit(|tx| {
        tx.set_tab_color(sheet, Some(lighter))?;
        tx.update_style(sheet, area("H9"), |style| {
            style.fill = Some(lighter);
            style.color = accent(ThemeSlot::Text2);
            style.borders.top = Some(BorderLine {
                kind: BorderKind::Thin,
                color: Some(Color::theme(ThemeColor::darker(ThemeSlot::Accent2, 0.25))),
            });
        })
    });
    let parts = book.save();
    let styles = text(&parts, "xl/styles.xml");
    for written in [
        r#"<fgColor theme="9" tint="0.3999755851924192"/>"#,
        r#"<color theme="3"/>"#,
        r#"<color theme="5" tint="-0.249977111117893"/>"#,
    ] {
        assert!(styles.contains(written), "{written}: {styles}");
    }
    let sheet1 = text(&parts, "xl/worksheets/sheet1.xml");
    let tab = r#"<tabColor theme="9" tint="0.3999755851924192"/>"#;
    assert!(sheet1.contains(tab), "{sheet1}");
    let again = import(&export(&book.wb).unwrap()).unwrap().workbook;
    let first = again.sheets()[0].id();
    let looks_of = |style: &CellStyle| (style.fill, style.color, style.borders);
    assert_eq!(
        looks_of(again.cell_style(first, at("H9"))),
        looks_of(book.wb.cell_style(sheet, at("H9")))
    );

    // Another theme changes them all.
    let mut theme = book.wb.theme().clone();
    theme.colors.accents[0] = Color::rgb(1, 2, 3);
    book.edit(|tx| tx.set_theme(theme));
    assert_eq!(looks(&book).fill.unwrap(), Color::theme(ThemeSlot::Accent1));
    assert_eq!(looks(&book).fill.unwrap().to_hex(), "010203");
}

/// A file with no theme has its colours written as they look, and one with
/// its own list of old colours has those.
#[test]
fn colours_without_a_theme() {
    let mut book = Book::open(rich_with(&[
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#,
            "",
        ),
        (
            "xl/styles.xml",
            r#"<fgColor theme="4"/>"#,
            r#"<fgColor indexed="9"/>"#,
        ),
        (
            "xl/styles.xml",
            "<mruColors>",
            r#"<indexedColors><rgbColor rgb="00000000"/><rgbColor rgb="00FFFFFF"/><rgbColor rgb="00FF0000"/><rgbColor rgb="0000FF00"/><rgbColor rgb="000000FF"/><rgbColor rgb="00FFFF00"/><rgbColor rgb="00FF00FF"/><rgbColor rgb="0000FFFF"/><rgbColor rgb="00000000"/><rgbColor rgb="00123456"/></indexedColors><mruColors>"#,
        ),
    ]));
    let sheet = book.sheet("销售");
    let fill = book.wb.cell_style(sheet, at("A1")).fill;
    assert_eq!(fill, Color::from_hex("123456"));
    book.edit(|tx| {
        tx.update_style(sheet, area("H9"), |style| {
            style.fill = Some(Color::theme(ThemeSlot::Accent2));
        })
    });
    let styles = text(&unpack(&export(&book.wb).unwrap()), "xl/styles.xml").to_owned();
    assert!(styles.contains(r#"<fgColor rgb="FFED7D31"/>"#), "{styles}");
}

/// Rows and cells may leave out where they are.
#[test]
fn cells_without_places_get_them_when_one_goes() {
    let source = rich_with(&[(
        "xl/worksheets/sheet4.xml",
        r#"<row r="1"><c r="A1" t="s"><v>23</v></c><c r="B1"><v>0.13</v></c></row><row r="2"><c r="A2" t="s"><v>24</v></c></row>"#,
        r#"<row><c><v>1</v></c><c><v>2</v></c><c><v>3</v></c></row><row><c/><c><v>5</v></c></row><row><c><v>6</v></c></row>"#,
    )]);
    let mut book = Book::open(source);
    let sheet = book.sheet("参数");
    book.edit(|tx| tx.move_range(sheet, area("A1"), sheet, at("E2")));
    let parts = unpack(&export(&book.wb).unwrap());
    let cells = text(&parts, "xl/worksheets/sheet4.xml");
    assert!(cells.contains(
        r#"<row r="1"><c r="B1"><v>2</v></c><c r="C1"><v>3</v></c></row><row r="2"><c r="A2"/><c r="B2"><v>5</v></c><c r="E2"><v>1</v></c></row><row><c><v>6</v></c></row>"#
    ), "{cells}");
}

// ----- Texts ----------------------------------------------------------------------------------

#[test]
fn rich_text_stays_until_the_cell_is_typed_over() {
    let mut book = Book::rich();
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.update_style(sheet, area("A8:A9"), |s| s.fill = Some(Color::rgb(1, 2, 3))));
    let parts = book.save();
    let strings = text(&parts, "xl/sharedStrings.xml");
    assert_eq!(strings, text(&unpack(&book.source), "xl/sharedStrings.xml"));
    book.edit(|tx| tx.set_input(sheet, at("A8"), "普通文字"));
    let strings = text(&book.save(), "xl/sharedStrings.xml");
    assert!(!strings.contains("加粗变红") && strings.contains("普通文字"));
    assert!(strings.contains("トウキョウ"));
}

#[test]
fn any_text_comes_back_as_it_was_typed() {
    let mut book = Book::rich();
    let sheet = book.sheet("参数");
    let texts = [
        " 前后有空格 ",
        "两\n行",
        "<b>&amp;\"'",
        "_x0041_",
        "tab\there",
        "😀 e\u{301}",
        "\u{1}\u{b}",
        "'=1+1",
    ];
    book.edit(|tx| {
        for (row, text) in texts.iter().enumerate() {
            let value = kernova_sheet::Value::Text((*text).to_owned());
            tx.set_value(sheet, CellRef::new(row as u32 + 4, 0), value)?;
        }
        Ok(())
    });
    let again = import(&export(&book.wb).unwrap()).unwrap().workbook;
    for (row, _) in texts.iter().enumerate() {
        let at = CellRef::new(row as u32 + 4, 0);
        assert_eq!(again.value(sheet, at), book.wb.value(sheet, at), "{at}");
    }
}

// ----- Kinds of file, macros and signatures --------------------------------------------------------

/// The fixture as a file with macros.
fn with_macros() -> Vec<u8> {
    let mut parts = sections();
    let mut edit = |part: &str, from: &str, to: &str| {
        let (_, bytes) = parts.iter_mut().find(|(name, _)| name == part).unwrap();
        *bytes = String::from_utf8(std::mem::take(bytes))
            .unwrap()
            .replace(from, to)
            .into_bytes();
    };
    edit(
        "[Content_Types].xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
    );
    edit(
        "[Content_Types].xml",
        "</Types>",
        r#"<Override PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>"#,
    );
    edit(
        "xl/_rels/workbook.xml.rels",
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#,
    );
    parts.push(("xl/vbaProject.bin".into(), b"macros".to_vec()));
    pack(&parts)
}

#[test]
fn macros_stay_in_a_file_that_may_hold_them_and_only_there() {
    let source = with_macros();
    let mut book = Book::open(source.clone());
    let save = |book: &Book, kind| -> Exported { export_as(&book.wb, kind).unwrap() };
    assert_eq!(save(&book, FileKind::MacroWorkbook).bytes, source);
    let sheet = book.sheet("参数");
    book.edit(|tx| tx.set_input(sheet, at("B2"), "8"));

    let parts = unpack(&save(&book, FileKind::MacroWorkbook).bytes);
    assert_eq!(parts["xl/vbaProject.bin"], b"macros");
    assert!(text(&parts, "[Content_Types].xml").contains("macroEnabled"));

    let parts = unpack(&save(&book, FileKind::Workbook).bytes);
    assert_sound(&parts);
    assert!(!parts.contains_key("xl/vbaProject.bin"));
    assert!(!text(&parts, "[Content_Types].xml").contains("macroEnabled"));
    assert!(!text(&parts, "[Content_Types].xml").contains("vbaProject"));
    // The rest of what Kernova does not show stays all the same.
    assert!(parts.contains_key("xl/charts/chart1.xml"));
}

#[test]
fn a_signature_stays_only_on_what_was_signed() {
    let mut parts = sections();
    for (name, bytes) in &mut parts {
        let (from, to) = match name.as_str() {
            "[Content_Types].xml" => (
                "</Types>",
                r#"<Default Extension="sigs" ContentType="application/vnd.openxmlformats-package.digital-signature-origin"/><Override PartName="/_xmlsignatures/sig1.xml" ContentType="application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml"/></Types>"#,
            ),
            "_rels/.rels" => (
                "</Relationships>",
                r#"<Relationship Id="rId50" Type="http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin" Target="_xmlsignatures/origin.sigs"/></Relationships>"#,
            ),
            _ => continue,
        };
        *bytes = String::from_utf8(std::mem::take(bytes))
            .unwrap()
            .replace(from, to)
            .into_bytes();
    }
    parts.push(("_xmlsignatures/origin.sigs".into(), Vec::new()));
    parts.push((
        "_xmlsignatures/_rels/origin.sigs.rels".into(),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature" Target="sig1.xml"/></Relationships>"#.to_vec(),
    ));
    parts.push((
        "_xmlsignatures/sig1.xml".into(),
        b"<Signature xmlns=\"http://www.w3.org/2000/09/xmldsig#\"/>".to_vec(),
    ));
    let source = pack(&parts);
    let mut book = Book::open(source.clone());
    let saved = export_as(&book.wb, FileKind::Workbook).unwrap();
    assert!(saved.bytes == source && !saved.signature_removed);
    let sheet = book.sheet("参数");
    book.edit(|tx| tx.set_input(sheet, at("B2"), "8"));
    let saved = export_as(&book.wb, FileKind::Workbook).unwrap();
    assert!(saved.signature_removed);
    let parts = unpack(&saved.bytes);
    assert_sound(&parts);
    assert!(parts.keys().all(|part| !part.contains("signature")));
}

#[test]
fn a_file_that_counts_from_1904_stays_one() {
    let source = rich_with(&[(
        "xl/workbook.xml",
        r#"<workbookPr codeName"#,
        r#"<workbookPr date1904="1" codeName"#,
    )]);
    let mut book = Book::open(source);
    let sheet = book.sheet("销售");
    book.edit(|tx| tx.set_input(sheet, at("B9"), "2026-12-22"));
    let parts = book.save();
    let cells = text(&parts, "xl/worksheets/sheet1.xml");
    // As old as the date in B8, which is written as it was.
    assert!(cells.contains(r#"<c r="B8" s="8"><v>46378</v></c>"#));
    assert!(cells.contains("<v>44916</v>"), "{cells}");
    let workbook = text(&parts, "xl/workbook.xml");
    assert!(workbook.contains(r#"date1904="1""#), "{workbook}");
    // A number is the same day whatever it looks like, and days before the
    // first have a minus.
    book.edit(|tx| {
        tx.set_input(
            sheet,
            at("B10"),
            "=TEXT(B9*1,\"yyyy-mm-dd\")&TEXT(-0.5,\"h:mm\")",
        )
    });
    assert_eq!(book.wb.display(sheet, at("B10")), "2026-12-22-12:00");
    // As a new file, and with the days counted from 1900.
    let options = book.wb.calculation();
    let mut new = book.wb.clone();
    new.set_source(None);
    let read = import(&export(&new).unwrap()).unwrap().workbook;
    assert_eq!(read.calculation(), options);
    let first = read.sheets()[0].id();
    assert_eq!(
        read.display(first, at("B9")),
        book.wb.display(sheet, at("B9"))
    );
    book.wb.set_calculation(Calculation {
        from_1904: false,
        ..options
    });
    assert_eq!(book.wb.display(sheet, at("B10")), "#VALUE!");
    assert!(book.wb.display(sheet, at("B9")).contains("2022"));
    let workbook = text(&book.save(), "xl/workbook.xml").to_owned();
    assert!(!workbook.contains("date1904"), "{workbook}");
}

// ----- Files that are not what they should be ---------------------------------------------------------

/// A small file must not ask for all the memory there is.
#[test]
fn a_text_that_every_cell_shows_does_not_fill_the_memory() {
    let long = "很长".repeat(200_000);
    let cells: String = (1..=600)
        .map(|row| format!(r#"<row r="{row}"><c r="A{row}" t="s"><v>23</v></c></row>"#))
        .collect();
    let source = rich_with(&[
        ("xl/sharedStrings.xml", "税率", &long),
        (
            "xl/worksheets/sheet4.xml",
            r#"<row r="1"><c r="A1" t="s"><v>23</v></c><c r="B1"><v>0.13</v></c></row><row r="2"><c r="A2" t="s"><v>24</v></c></row>"#,
            &cells,
        ),
    ]);
    assert!(source.len() < 100_000);
    assert!(matches!(import(&source), Err(XlsxError::TooLarge(_))));
}

// ----- Anything, in any order ---------------------------------------------------------------------------

/// A row of numbers that looks random and is the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(sides.max(1))) as u32
    }
}

fn random_edit(book: &mut Book, dice: &mut Dice) -> String {
    let sheets: Vec<SheetId> = book.wb.sheets().iter().map(|sheet| sheet.id()).collect();
    let count = sheets.len();
    let sheet = sheets[dice.roll(count as u32) as usize];
    let other = sheets[dice.roll(count as u32) as usize];
    let at = CellRef::new(dice.roll(14), dice.roll(9));
    let end = CellRef::new(at.row + dice.roll(5), at.col + dice.roll(4));
    let range = CellRange::new(at, end);
    let to = CellRef::new(dice.roll(20), dice.roll(12));
    let n = 1 + dice.roll(3);
    let kind = dice.roll(17);
    let result = book.wb.edit(Origin::User, |tx| match kind {
        0 | 1 => tx.insert_rows(sheet, at.row, n),
        2 => tx.delete_rows(sheet, at.row, n),
        3 => tx.insert_columns(sheet, at.col, n),
        4 => tx.delete_columns(sheet, at.col, n),
        5 => tx.set_input(sheet, at, "12.5"),
        6 => tx.set_input(sheet, at, "新的 文字"),
        7 => tx.set_input(sheet, at, "=SUM(A1:B3)*2"),
        8 => tx.clear_contents(sheet, range),
        9 => tx.move_range(sheet, range, sheet, to),
        10 | 11 => tx.move_range(sheet, range, other, to),
        12 => tx.update_style(sheet, range, |style| {
            *style = CellStyle {
                bold: !style.bold,
                fill: Some(Color::rgb(1, 2, 200)),
                ..style.clone()
            }
        }),
        13 => tx.sort(
            sheet,
            range,
            &SortOptions {
                keys: vec![SortKey {
                    line: at.col,
                    descending: true,
                }],
                ..SortOptions::default()
            },
        ),
        14 => tx.rename_sheet(sheet, &format!("改名 {n}{}", at.row)),
        15 if count > 1 => tx.delete_sheet(sheet),
        15 => Ok(()),
        _ => tx.add_sheet(None, Some(0)).map(|_| ()),
    });
    if let Ok((_, transaction)) = result {
        book.history.record(transaction);
    }
    format!("{kind} {sheet:?} {range} {other:?} {to} {n}")
}

/// Saving reads the file back and compares it, and `save` looks at how the
/// parts hang together.
#[test]
fn any_edits_leave_a_sound_file_and_can_be_undone() {
    let start = Book::rich();
    for seed in 1..=60u64 {
        let mut dice = Dice(seed * 7919);
        let mut book = Book {
            source: start.source.clone(),
            wb: start.wb.clone(),
            history: History::default(),
        };
        let steps: Vec<String> = (0..1 + dice.roll(8))
            .map(|_| random_edit(&mut book, &mut dice))
            .collect();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            book.save();
            book.undo_all();
            assert!(export(&book.wb).unwrap() == book.source, "not undone");
        }));
        assert!(result.is_ok(), "seed {seed} after {steps:#?}");
    }
}

fn insert_chart(
    tx: &mut Tx,
    sheet: SheetId,
    kind: kernova_chart::ChartKind,
) -> Result<(), kernova_sheet::EditError> {
    use kernova_sheet::{Anchor, Corner, Object, ObjectKind};
    for (address, text) in [
        ("S1", "项目"),
        ("T1", "金额"),
        ("S2", "10"),
        ("T2", "180"),
        ("S3", "20"),
        ("T3", "150"),
        ("S4", "30"),
        ("T4", "90"),
    ] {
        tx.set_input(sheet, at(address), text)?;
    }
    let source = tx
        .workbook()
        .chart_range(sheet, area("S1:T4"), kind)
        .unwrap();
    let chart = tx.workbook().new_chart(&source, kind, 10.).unwrap();
    let corner = |address: &str| Corner {
        cell: at(address),
        ..Default::default()
    };
    let anchor = Anchor::Cells {
        from: corner("V1"),
        to: corner("AC20"),
    };
    tx.add_object(
        sheet,
        Object::new("实验 & 预算", anchor, ObjectKind::Chart(Box::new(chart))),
    )?;
    Ok(())
}

#[test]
fn a_new_workbook_has_editable_excel_series_and_live_caches() {
    use kernova_chart::ChartKind::*;
    for (kind, name) in [
        (ColumnClustered, "c:barChart"),
        (BarClustered, "c:barChart"),
        (LineMarkers, "c:lineChart"),
        (Scatter, "c:scatterChart"),
    ] {
        let mut wb = Workbook::new();
        let sheet = wb.active();
        wb.edit(Origin::User, |tx| insert_chart(tx, sheet, kind))
            .unwrap();
        let bytes = export(&wb).unwrap();
        let parts = unpack(&bytes);
        assert_sound(&parts);
        let chart = xml(&parts, "xl/charts/chart1.xml");
        assert_eq!(all(&chart, name).len(), 1);
        let colors = attrs(&chart, "a:srgbClr", "val");
        assert!(
            !colors.is_empty(),
            "A reader without a theme needs the series colour"
        );
        assert!(colors.iter().all(|v| v.len() == 6 && v != "FFFFFF"));
        assert!(texts(&chart, "c:f").iter().any(|s| s.contains("$T$2:$T$4")));
        let mut doc = Book::open(bytes);
        let id = doc.wb.active();
        let objects = doc.wb.sheet(id).unwrap().objects();
        assert_eq!(objects.len(), 1);
        let chart = objects[0].id;
        assert_eq!(objects[0].name, "实验 & 预算");
        assert_eq!(export(&doc.wb).unwrap(), doc.source);
        doc.edit(|tx| tx.set_input(id, at("T3"), "389"));
        let saved = doc.save();
        assert!(
            texts(&xml(&saved, "xl/charts/chart1.xml"), "c:v")
                .iter()
                .any(|v| v == "389")
        );
        let read = import(&export(&doc.wb).unwrap()).unwrap().workbook;
        assert_eq!(
            read.chart(chart).unwrap().groups[0]
                .series
                .last()
                .unwrap()
                .values
                .get(1),
            Some(389.)
        );
        doc.edit(|tx| tx.remove_object(chart));
        let without = doc.save();
        assert!(!without.keys().any(|p| p.starts_with("xl/charts/")));
    }
}
#[test]
fn a_chart_added_to_an_existing_drawing_leaves_foreign_charts_alone() {
    let mut book = Book::rich();
    let id = book.sheet("销售");
    let first = unpack(&book.source);
    book.edit(|tx| insert_chart(tx, id, kernova_chart::ChartKind::ColumnClustered));
    let after = book.save();
    assert_eq!(after["xl/charts/chart1.xml"], first["xl/charts/chart1.xml"]);
    assert_eq!(after["xl/charts/chart2.xml"], first["xl/charts/chart2.xml"]);
    let mut again = Book::open(export(&book.wb).unwrap());
    let id = again.sheet("销售");
    let obj = again.wb.sheet(id).unwrap().objects()[0].id;
    again.edit(|tx| tx.remove_object(obj));
    let saved = again.save();
    assert_eq!(saved["xl/charts/chart1.xml"], first["xl/charts/chart1.xml"]);
    assert_eq!(saved["xl/charts/chart2.xml"], first["xl/charts/chart2.xml"]);
}
