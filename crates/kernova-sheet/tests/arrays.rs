//! Array formulas entered with Ctrl+Shift+Enter, beside those that spill.

use kernova_sheet::{
    Calculation, CellRange, CellRef, EditError, Origin, PasteOptions, PasteWhat, SheetId, Tx,
    Workbook,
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
        // Merged with others they are not its own either.
        book.edit(|tx, sheet| tx.merge(sheet, over("D3:E3")))
            .unwrap();
        assert_eq!((arrays(&book).len(), book.0.broken_arrays()), (0, 1));
    }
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
