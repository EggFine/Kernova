//! Array formulas entered with Ctrl+Shift+Enter, beside those that spill.

use kernova_sheet::{
    Calculation, Cell, CellContent, CellRange, CellRef, EditError, Origin, PasteOptions, PasteWhat,
    SheetId, SheetProps, Tx, Value, Workbook,
};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn over(text: &str) -> CellRange {
    text.parse().unwrap()
}

struct Book(Workbook, SheetId);

impl Book {
    fn new(cells: &[(&str, &str)]) -> Self {
        let wb = Workbook::new();
        let sheet = wb.active();
        let mut book = Book(wb, sheet);
        for (place, text) in cells {
            book.edit(|tx, sheet| tx.set_input(sheet, at(place), text))
                .unwrap();
        }
        book
    }

    fn edit(
        &mut self,
        f: impl FnOnce(&mut Tx<'_>, SheetId) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let sheet = self.1;
        self.0.edit(Origin::User, |tx| f(tx, sheet)).map(|_| ())
    }

    fn enter(&mut self, range: &str, text: &str) -> Result<(), EditError> {
        self.edit(|tx, sheet| tx.set_array_formula(sheet, over(range), text))
    }

    /// What a range shows, row by row.
    fn shown(&self, range: &str) -> String {
        let range = over(range);
        let row = |row| {
            let cols = range.start.col..=range.end.col;
            let texts = cols.map(|col| self.0.display(self.1, CellRef::new(row, col)));
            texts.collect::<Vec<_>>().join(",")
        };
        let rows: Vec<String> = (range.start.row..=range.end.row).map(row).collect();
        rows.join(";")
    }
}

#[test]
fn an_array_formula_fills_the_cells_it_was_entered_in() {
    let numbers = [("A1", "1"), ("A2", "2"), ("A3", "3")];
    for (range, text, shown) in [
        ("C1:C3", "A1:A3*2", "2;4;6"),
        // Fewer cells than values, and more.
        ("C1:C2", "A1:A3*2", "2;4"),
        ("C1:C4", "A1:A3*2", "2;4;6;#N/A"),
        ("C1", "A1:A3*2", "2"),
        // One value goes everywhere, a row or a column over and over.
        ("C1:D2", "SUM(A1:A3)", "6,6;6,6"),
        ("C1:D3", "A1:A3", "1,1;2,2;3,3"),
        ("C1:E2", "TRANSPOSE(A1:A3)", "1,2,3;1,2,3"),
        ("C1:C2", "A9", "0;0"),
        ("C1:C2", "1/0", "#DIV/0!;#DIV/0!"),
    ] {
        let mut book = Book::new(&numbers);
        book.enter(range, text).unwrap();
        assert_eq!(book.shown(range), shown, "{{={text}}} in {range}");
        let all = over(range);
        let filled = book.0.array_at(book.1, all.end);
        assert_eq!(filled, Some(all), "{{={text}}} in {range}");
    }
}

#[test]
fn it_is_changed_as_a_whole() {
    let mut book = Book::new(&[("A1", "1"), ("A2", "2"), ("D2", "x")]);
    book.enter("C1:D2", "A1:A2").unwrap();
    assert_eq!(book.shown("C1:D2"), "1,1;2,2");
    let refused = book.enter("C2:C3", "A1");
    assert!(matches!(refused, Err(EditError::Invalid(_))), "{refused:?}");
    // Entered again over all of it, and typed over as any formula.
    book.enter("C1:D3", "A1:A2+1").unwrap();
    assert_eq!(book.shown("C1:D3"), "2,2;3,3;#N/A,#N/A");
    book.edit(|tx, sheet| tx.set_input(sheet, at("C1"), "=A1:A2"))
        .unwrap();
    assert_eq!(book.shown("C1:D3"), "1,;2,;,");
    assert_eq!(book.0.array_at(book.1, at("C2")), None);
}

#[test]
fn it_goes_before_what_spills() {
    let mut book = Book::new(&[("A1", "=SEQUENCE(3,3)")]);
    book.enter("B2:B3", "7").unwrap();
    assert_eq!(book.shown("A1:C3"), "#SPILL!,,;,7,;,7,");
    book.edit(|tx, sheet| tx.clear_contents(sheet, over("B2")))
        .unwrap();
    assert_eq!(book.shown("A1:C3"), "1,2,3;4,5,6;7,8,9");
}

#[test]
fn without_its_cells_it_spills_as_any_other() {
    let mut book = Book::new(&[("A1", "1"), ("A2", "2"), ("B9", "=SEQUENCE(2)")]);
    book.enter("C1:D3", "A1:A2").unwrap();
    book.edit(|tx, sheet| tx.set_input(sheet, at("D2"), "x"))
        .unwrap();
    assert_eq!(book.shown("C1:D3"), "1,;2,x;,");
    assert_eq!(book.0.array_at(book.1, at("C1")), None);
    book.edit(|tx, sheet| tx.set_input(sheet, at("C2"), "y"))
        .unwrap();
    assert_eq!(book.shown("C1:D3"), "#SPILL!,;y,x;,");
    book.edit(|tx, sheet| tx.clear_contents(sheet, over("C2:D2")))
        .unwrap();
    assert_eq!(book.shown("C1:D3"), "1,1;2,2;#N/A,#N/A");
    assert_eq!(book.0.array_at(book.1, at("D3")), Some(over("C1:D3")));
}

#[test]
fn it_is_known_when_one_loses_a_cell() {
    for manual in [false, true] {
        let mut book = Book::new(&[("A1", "1"), ("A2", "2")]);
        book.0.set_calculation(Calculation {
            manual,
            ..Calculation::default()
        });
        book.enter("C1:D3", "A1:A2").unwrap();
        book.enter("F1", "SUM(A1:A2*2)").unwrap();
        let arrays = |book: &Book| book.0.arrays(book.1).collect::<Vec<_>>();
        assert_eq!(arrays(&book), [over("C1:D3")]);
        assert_eq!(book.0.broken_arrays(), 0);
        book.edit(|tx, sheet| tx.set_input(sheet, at("D2"), "x"))
            .unwrap();
        assert_eq!((arrays(&book).len(), book.0.broken_arrays()), (0, 1));
        book.edit(|tx, sheet| tx.clear_contents(sheet, over("D2")))
            .unwrap();
        assert_eq!((arrays(&book).len(), book.0.broken_arrays()), (1, 0));
    }
}

#[test]
fn it_goes_into_no_merged_cells() {
    let mut book = Book::new(&[("A1", "1"), ("A2", "2")]);
    book.edit(|tx, sheet| tx.merge(sheet, over("D3:E3")))
        .unwrap();
    for range in ["C1:D3", "D3:E3", "E3"] {
        let refused = book.enter(range, "A1:A2").unwrap_err();
        assert_eq!(refused.to_string(), "数组公式对合并单元格无效。");
    }
    // And its cells are not merged with others.
    book.enter("C1:D2", "A1:A2").unwrap();
    for range in ["C1:D2", "D2:E2"] {
        let refused = book.edit(|tx, sheet| tx.merge(sheet, over(range)));
        assert_eq!(
            refused.unwrap_err().to_string(),
            "数组公式对合并单元格无效。"
        );
    }
    // One in a cell of its own can be the first of some that are.
    book.enter("G1", "SUM(A1:A2*2)").unwrap();
    book.edit(|tx, sheet| tx.merge(sheet, over("G1:H1")))
        .unwrap();
    assert_eq!(book.shown("G1"), "6");
}

#[test]
fn what_gives_one_value_in_a_file_takes_one() {
    // Those that no rule knows to give several show it when calculated.
    let build = |manual: bool| {
        let mut builder = Workbook::builder();
        builder.calculation(Calculation {
            manual,
            ..Calculation::default()
        });
        let formula = |text: &str| Cell {
            content: CellContent::Formula {
                text: text.into(),
                cached: Value::Number(7.0),
                fills: None,
            },
            ..Cell::default()
        };
        let cells = [
            ("A1", formula("CELL(\"width\",A9)")),
            ("A2", formula("D1*2")),
            ("A3", formula("N(OFFSET(D1,{0,1},0))")),
            ("D1", Cell::value(Value::Number(5.0))),
            ("D2", Cell::value(Value::Number(6.0))),
            ("F1", formula("SEQUENCE(2)")),
        ];
        let sheet = builder.sheet(
            SheetProps::default(),
            cells.map(|(place, cell)| (at(place), cell)),
        );
        builder.several(sheet, [at("F1")]);
        let there = vec![Value::Number(7.0), Value::Number(9.0)];
        builder.results(sheet, [(over("F1:F2"), there)]);
        let book = builder.build();
        let sheet = book.active();
        Book(book, sheet)
    };
    for manual in [false, true] {
        let mut book = build(manual);
        let text = |book: &Book, place: &str| {
            let cell = book.0.sheet(book.1).unwrap().cell(at(place)).unwrap();
            cell.formula_text().unwrap().to_owned()
        };
        assert_eq!(text(&book, "A1"), "@CELL(\"width\",A9)");
        assert_eq!(text(&book, "A3"), "@N(OFFSET(D1,{0,1},0))");
        assert_eq!(text(&book, "F1"), "SEQUENCE(2)");
        assert_eq!(book.0.is_stale(), manual);
        if manual {
            // It shows what the file has until it is calculated.
            assert_eq!(book.shown("A1:A3"), "7;7;7");
            assert_eq!(book.shown("F1:F2"), "7;9");
            // So does Kernova's own file.
            let json = serde_json::to_string(&book.0).unwrap();
            let back: Workbook = serde_json::from_str(&json).unwrap();
            assert!(back.is_stale());
            assert_eq!(book.shown("F1:F2"), Book(back, book.1).shown("F1:F2"));
            // An edit calculates what it puts in and leaves the rest.
            book.edit(|tx, sheet| tx.set_input(sheet, at("H1"), "=SUM(F1#)"))
                .unwrap();
            assert_eq!(book.shown("H1"), "16");
            assert_eq!(book.shown("F1:F2"), "7;9");
            book.0.calculate();
            assert!(!book.0.is_stale());
            assert_eq!(book.shown("H1"), "3");
        }
        assert_eq!(book.shown("A3"), "5");
        assert_eq!(book.shown("F1:F2"), "1;2");
        assert_eq!(book.shown("B1"), "");
        // A file holds them as it did.
        let file = |place: &str| book.0.file_formula(book.1, at(place)).unwrap();
        assert_eq!(file("A1").text, "CELL(\"width\",A9)");
        assert_eq!(file("A1").array, None);
        assert_eq!(file("A3").array, None);
        assert!(file("F1").array.is_some_and(|array| array.dynamic));
    }
    // Entered here it gives both values, and a file has to say so.
    let mut book = Book::new(&[("A1", "=CELL(\"width\",A9)")]);
    let file = book.0.file_formula(book.1, at("A1")).unwrap();
    let marked = file.array.unwrap();
    assert_eq!((marked.range, marked.dynamic), (over("A1:B1"), true));
    // Also when it has no room for them.
    book.edit(|tx, sheet| tx.set_input(sheet, at("B1"), "x"))
        .unwrap();
    let file = book.0.file_formula(book.1, at("A1")).unwrap();
    assert!(file.array.is_some_and(|array| array.dynamic));
}

#[test]
fn what_is_spilled_is_pasted_as_values() {
    let mut book = Book::new(&[("A1", "=SEQUENCE(3)*2"), ("C9", "x")]);
    let mut paste = |from: &str, to: &str, what| {
        let options = PasteOptions {
            what,
            ..PasteOptions::default()
        };
        book.edit(|tx, sheet| {
            tx.paste(sheet, over(from), sheet, over(to), options)
                .map(|_| ())
        })
        .unwrap();
        let start = over(to).start;
        let end = start.offset(2, 0).unwrap();
        let shown = book.shown(&CellRange::new(start, end).to_string());
        let cell = book.0.sheet(book.1).unwrap().cell(start);
        let formula = cell.and_then(|cell| cell.formula_text());
        (shown, formula.map(str::to_owned))
    };
    assert_eq!(
        paste("A1:A3", "C1", PasteWhat::Values),
        ("2;4;6".into(), None)
    );
    let formula = Some("SEQUENCE(3)*2".to_owned());
    assert_eq!(
        paste("A1:A3", "D1", PasteWhat::All),
        ("2;4;6".into(), formula)
    );
    // Some of the cells, without the formula.
    assert_eq!(paste("A2:A3", "E1", PasteWhat::All), ("4;6;".into(), None));
    assert_eq!(paste("A2", "F1", PasteWhat::Formulas), ("4;;".into(), None));
}

#[test]
fn it_goes_along_and_is_saved() {
    let mut book = Book::new(&[("A1", "1"), ("A2", "2")]);
    book.enter("C1:C3", "A1:A2*10").unwrap();
    book.edit(|tx, sheet| tx.insert_rows(sheet, 0, 1)).unwrap();
    book.edit(|tx, sheet| tx.move_range(sheet, over("C2:C4"), sheet, at("E5")))
        .unwrap();
    assert_eq!(book.shown("E5:E7"), "10;20;#N/A");
    let json = serde_json::to_string(&book.0).unwrap();
    let back: Workbook = serde_json::from_str(&json).unwrap();
    assert_eq!(back, book.0);
    let back = Book(back, book.1);
    assert_eq!(back.shown("E5:E7"), "10;20;#N/A");
    assert_eq!(back.0.array_at(back.1, at("E6")), Some(over("E5:E7")));
}
