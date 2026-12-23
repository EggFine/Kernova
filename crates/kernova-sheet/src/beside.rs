//! The look new cells take from the table they are added to, as Excel's
//! 扩展数据区域格式及公式 gives it to a row typed under a list: a column of
//! totals gets the heading's fill and the numbers' format without anybody
//! asking for them.

use crate::cell::{CellContent, CellRef, MAX_COLS, Value};
use crate::formula::{Area, offset_text, parse};
use crate::inherit::Kind;
use crate::input::Input;
use crate::sheet::{Sheet, SheetId, same_sheet_name};
use crate::style::{BorderLine, Borders, CellStyle};
use crate::workbook::Workbook;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// How many cells of the table next to a new one are looked at, and how many
/// of them have to agree, as in Excel.
const LOOKED_AT: usize = 5;
const AGREEING: usize = 3;

/// The side of new cells the table is on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Above,
    Left,
}

impl Side {
    fn next(self, at: CellRef) -> Option<CellRef> {
        match self {
            Side::Above => at.offset(-1, 0),
            Side::Left => at.offset(0, -1),
        }
    }
}

/// The cells of a table in line with a new one, nearest first.
struct Line<'a> {
    side: Side,
    nearest: CellRef,
    looks: Vec<&'a CellStyle>,
    typed: bool,
}

impl Line<'_> {
    /// What the cells agree on of their look, for a cell `away` from the
    /// nearest of them. A heading or a total alone settles nothing.
    fn settled<T: PartialEq>(&self, away: usize, of: impl Fn(&CellStyle) -> T) -> Option<T> {
        let looks: Vec<T> = self.looks.iter().map(|look| of(look)).collect();
        let nearest = looks.first()?;
        // Rows in stripes go on in stripes.
        if self.side == Side::Above
            && looks.len() > AGREEING
            && looks[0] != looks[1]
            && (2..looks.len()).all(|i| looks[i] == looks[i - 2])
        {
            return looks.into_iter().nth(away % 2);
        }
        let same = looks.iter().filter(|look| *look == nearest).count();
        let enough = match self.side {
            Side::Above => same >= AGREEING,
            // A table may have no more than two or three columns, and holds
            // other things in others.
            Side::Left => same >= AGREEING || !self.typed && looks.get(1) == Some(nearest),
        };
        looks.into_iter().next().filter(|_| enough)
    }

    fn look(&self, away: usize) -> CellStyle {
        let border = |side: fn(&Borders) -> Option<BorderLine>| {
            self.settled(away, |look| side(&look.borders)).flatten()
        };
        let set = |of: fn(&CellStyle) -> bool| self.settled(away, of).unwrap_or_default();
        CellStyle {
            number_format: self
                .settled(away, |look| look.number_format.clone())
                .flatten(),
            font: self.settled(away, |look| look.font.clone()).flatten(),
            font_size: self.settled(away, |look| look.font_size).flatten(),
            bold: set(|look| look.bold),
            italic: set(|look| look.italic),
            underline: set(|look| look.underline),
            strike: set(|look| look.strike),
            color: self.settled(away, |look| look.color).flatten(),
            fill: self.settled(away, |look| look.fill).flatten(),
            h_align: self.settled(away, |look| look.h_align).unwrap_or_default(),
            v_align: self.settled(away, |look| look.v_align).unwrap_or_default(),
            wrap: set(|look| look.wrap),
            borders: Borders {
                left: border(|borders| borders.left),
                right: border(|borders| borders.right),
                top: border(|borders| borders.top),
                bottom: border(|borders| borders.bottom),
            },
            file_format: self.settled(away, |look| look.file_format).flatten(),
        }
    }
}

/// The line of the table each new cell is in, and how far the cell is from
/// it: the same as for the new cell before it.
type Lines<'a> = HashMap<CellRef, Option<(Rc<Line<'a>>, usize)>>;

impl Workbook {
    /// The looks that `cells`, about to be filled together, take from the
    /// table they are right under or right of, for those that are empty and
    /// have no look of their own. A look goes on when three of the last five
    /// cells have it, as in Excel; going right, when the last two have it
    /// too, and a heading's always.
    ///
    /// A number format goes along only if it can show what the cell will
    /// hold: a number of days beside two dates is not a date.
    pub fn looks_beside(
        &self,
        sheet: SheetId,
        cells: impl IntoIterator<Item = (CellRef, Input)>,
    ) -> Vec<(CellRef, CellStyle)> {
        self.looks(sheet, cells, false)
    }

    /// [`looks_beside`](Workbook::looks_beside) for cells somebody types
    /// into, one after another: as Excel has it and no more, for whoever
    /// types sees each cell change under their hands.
    pub fn looks_typed(
        &self,
        sheet: SheetId,
        cells: impl IntoIterator<Item = (CellRef, Input)>,
    ) -> Vec<(CellRef, CellStyle)> {
        self.looks(sheet, cells, true)
    }

    fn looks(
        &self,
        sheet: SheetId,
        cells: impl IntoIterator<Item = (CellRef, Input)>,
        typed: bool,
    ) -> Vec<(CellRef, CellStyle)> {
        let Some(on) = self.sheet(sheet) else {
            return Vec::new();
        };
        let new: BTreeMap<CellRef, Input> = cells
            .into_iter()
            .filter(|(at, input)| {
                *input != Input::Value(Value::Empty) && self.look_in(on, *at).is_none()
            })
            .collect();
        let (mut above, mut left) = (Lines::new(), Lines::new());
        let mut looks = Vec::new();
        for (at, input) in &new {
            let mut in_line = |side: Side| {
                let lines = match side {
                    Side::Above => &mut above,
                    Side::Left => &mut left,
                };
                let line = side.next(*at).and_then(|next| match lines.get(&next) {
                    Some(line) => line.clone().map(|(line, away)| (line, away + 1)),
                    None => Some((Rc::new(self.line(on, side, next, typed)?), 1)),
                });
                lines.insert(*at, line.clone());
                line
            };
            let lines = [in_line(Side::Above), in_line(Side::Left)];
            let look = lines.into_iter().flatten().find_map(|(line, away)| {
                let mut look = match !typed && self.is_heading(on, &line) {
                    true => line.looks[0].clone(),
                    false => line.look(away),
                };
                look.number_format = self.number_format(on, line.side, look.number_format, input);
                let own = match input {
                    Input::Formatted(_, code) => CellStyle::default().with_format(code),
                    _ => CellStyle::default(),
                };
                (!look.looks_like(&own)).then_some(look)
            });
            looks.extend(look.map(|look| (*at, look)));
        }
        looks
    }

    /// How a cell looks if it is of a table: if it holds something or has a
    /// look of its own.
    fn look_in(&self, sheet: &Sheet, at: CellRef) -> Option<&CellStyle> {
        let cell = sheet.cell(at)?;
        let look = self.style(cell.style);
        let holds = cell.content != CellContent::Value(Value::Empty);
        (holds || !look.looks_like(&CellStyle::default())).then_some(look)
    }

    /// The formulas that the other columns of a table go on with once a row
    /// under it is typed, as Excel's 扩展数据区域格式及公式 has it: with `C2`
    /// to `C4` holding `=A2*B2` and so on, `C5` gets `=A5*B5` as soon as both
    /// A5 and B5 hold something. `typed` are the cells just filled, which
    /// were empty.
    pub fn formulas_beside(&self, sheet: SheetId, typed: &[CellRef]) -> Vec<(CellRef, String)> {
        let Some(on) = self.sheet(sheet) else {
            return Vec::new();
        };
        let holds = |at: CellRef| {
            on.cell(at)
                .is_some_and(|cell| cell.content != CellContent::Value(Value::Empty))
        };
        let mut rows: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for at in typed.iter().filter(|at| at.row > 0 && holds(**at)) {
            rows.entry(at.row).or_default().insert(at.col);
        }
        let mut found = Vec::new();
        for (row, mut new) in rows {
            // The columns of the table, by its last row.
            let in_table = |col: &u32| holds(CellRef::new(row - 1, *col));
            let mut cols = BTreeSet::new();
            for col in new.iter().filter(|col| in_table(col)) {
                if !cols.contains(col) {
                    cols.extend((0..=*col).rev().take_while(in_table));
                    cols.extend((*col..MAX_COLS).take_while(in_table));
                }
            }
            let mut waiting: Vec<Waiting> = cols
                .into_iter()
                .map(|col| CellRef::new(row, col))
                .filter(|at| {
                    let filled = || self.array_at(sheet, *at).or(self.spill_at(sheet, *at));
                    !holds(*at) && filled().is_none()
                })
                .filter_map(|at| {
                    let formula = going_on(on, at)?;
                    let reads = read_in_row(on, row, &formula);
                    Some(Waiting { at, formula, reads })
                })
                .collect();
            // One may wait for another.
            loop {
                let is_there = |col: u32| {
                    new.contains(&col)
                        || holds(CellRef::new(row, col))
                        || !holds(CellRef::new(row - 1, col))
                };
                let ready = |waiting: &Waiting| {
                    let mut reads = waiting.reads.iter().cloned();
                    reads.clone().any(|cols| new.range(cols).next().is_some())
                        && reads.all(|mut cols| cols.all(is_there))
                };
                let Some(next) = waiting.iter().position(ready) else {
                    break;
                };
                let Waiting { at, formula, .. } = waiting.remove(next);
                new.insert(at.col);
                found.push((at, formula));
            }
        }
        found
    }

    fn line(&self, sheet: &Sheet, side: Side, nearest: CellRef, typed: bool) -> Option<Line<'_>> {
        let mut looks = Vec::new();
        let mut next = Some(nearest);
        while let Some(at) = next
            && looks.len() < LOOKED_AT
        {
            let merge = sheet.merge_at(at);
            // One cell over many is a title, not a row or a column more.
            if merge.is_some_and(|merge| match side {
                Side::Above => merge.rows() > 1,
                Side::Left => merge.cols() > 1,
            }) {
                break;
            }
            let Some(look) = self.look_in(sheet, merge.map_or(at, |merge| merge.start)) else {
                break;
            };
            looks.push(look);
            next = side.next(at);
        }
        (!looks.is_empty()).then_some(Line {
            side,
            nearest,
            looks,
            typed,
        })
    }

    /// Whether the nearest cell of a row is a column's heading: the first of
    /// its column, but for a title over all of them, and unlike what is
    /// under it.
    fn is_heading(&self, sheet: &Sheet, line: &Line<'_>) -> bool {
        let look = |rows: i64| {
            let at = line.nearest.offset(rows, 0)?;
            let title = sheet.merge_at(at).is_some_and(|merge| merge.cols() > 1);
            self.look_in(sheet, at).filter(|_| !title)
        };
        line.side == Side::Left
            && look(-1).is_none()
            && look(1).is_some_and(|under| !under.looks_like(line.looks[0]))
    }

    /// The number format a new cell has: the table's if it can show what
    /// goes into the cell, or the one that came with what was typed.
    fn number_format(
        &self,
        sheet: &Sheet,
        side: Side,
        table: Option<String>,
        input: &Input,
    ) -> Option<String> {
        let is_number = matches!(input, Input::Value(Value::Number(_)));
        let table = table.filter(|code| match (Kind::of(code), input) {
            (Kind::Number, _) => true,
            (Kind::Text, _) => matches!(input, Input::Value(Value::Text(_))),
            (Kind::Date, Input::Formula(formula)) => parse(formula)
                .ok()
                .and_then(|formula| self.format_for(sheet.id(), &formula))
                .is_some_and(|code| Kind::of(&code) == Kind::Date),
            // More of a column is more of the same; another column is not.
            _ => side == Side::Above || !is_number,
        });
        match (table, input) {
            (Some(table), Input::Formatted(_, own)) if Kind::of(&table) == Kind::of(own) => {
                Some(table)
            }
            (_, Input::Formatted(_, own)) => Some((*own).to_owned()),
            (table, _) => table,
        }
    }
}

/// A cell that a column's formula goes on in once all it reads of its own
/// row is there: from one column to another.
struct Waiting {
    at: CellRef,
    formula: String,
    reads: Vec<RangeInclusive<u32>>,
}

/// The formula that a column goes on with in the cell under it: the same in
/// three of its last five cells, the last one among them.
fn going_on(sheet: &Sheet, at: CellRef) -> Option<String> {
    let above = |rows: usize| -> Option<String> {
        let cell = sheet.cell(at.offset(-(rows as i64), 0)?)?;
        match &cell.content {
            CellContent::Formula {
                text, fills: None, ..
            } => Some(offset_text(text, rows as i64, 0)),
            _ => None,
        }
    };
    let last = above(1)?;
    let same = (2..=LOOKED_AT).filter(|rows| above(*rows).as_ref() == Some(&last));
    (same.count() + 1 >= AGREEING).then_some(last)
}

/// The columns a formula in a row reads of its own row.
fn read_in_row(sheet: &Sheet, row: u32, formula: &str) -> Vec<RangeInclusive<u32>> {
    let mut read = Vec::new();
    if let Ok(formula) = parse(formula) {
        formula.visit_refs(&mut |reference| {
            let here = match &reference.sheet {
                Some(name) => same_sheet_name(name, sheet.name()),
                None => true,
            };
            let is_cells = matches!(reference.area, Area::Cell(_) | Area::Range(..));
            let (top, left, bottom, right) = reference.area.bounds();
            if here && is_cells && (top, bottom) == (row, row) {
                read.push(left..=right);
            }
        });
    }
    read
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn at(text: &str) -> CellRef {
        text.parse().unwrap()
    }

    type Restyle = fn(&mut CellStyle);

    /// A workbook of what is typed from A1 on, with some ranges restyled.
    fn book(rows: &[&[&str]], looks: &[(&str, Restyle)]) -> (Workbook, SheetId) {
        let mut book = Workbook::new();
        let sheet = book.active();
        book.edit(Origin::User, |tx| {
            for (row, cells) in rows.iter().enumerate() {
                for (col, text) in cells.iter().enumerate() {
                    tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
                }
            }
            looks.iter().try_for_each(|(range, change)| {
                tx.update_style(sheet, range.parse().unwrap(), change)
            })
        })
        .unwrap();
        (book, sheet)
    }

    fn heading(style: &mut CellStyle) {
        style.bold = true;
        style.fill = Some(Color::BLACK);
        style.h_align = HAlign::Center;
    }

    fn thousands(style: &mut CellStyle) {
        style.number_format = Some("#,##0".into());
    }

    fn lines(style: &mut CellStyle) {
        style.borders = Borders::all_thin();
    }

    /// The look `cells` take when they are filled together.
    fn looks(book: &Workbook, sheet: SheetId, cells: &[(&str, &str)]) -> Vec<(String, CellStyle)> {
        let cells = cells
            .iter()
            .map(|(cell, text)| (at(cell), parse_input(text)));
        book.looks_beside(sheet, cells)
            .into_iter()
            .map(|(at, look)| (at.to_string(), look))
            .collect()
    }

    #[test]
    fn a_column_of_totals_looks_like_the_table() {
        let (made, sheet) = book(
            &[
                &["区域", "一月", "二月"],
                &["华东", "12800", "13950"],
                &["华南", "9400", "10120"],
            ],
            &[("A1:C1", heading), ("B2:C3", thousands)],
        );
        let got = looks(
            &made,
            sheet,
            &[
                ("D1", "合计"),
                ("D2", "=SUM(B2:C2)"),
                ("D3", "=SUM(B3:C3)"),
                ("E1", "备注"),
                ("E2", "涨了"),
            ],
        );
        let of = |cell: &str| made.cell_style(sheet, at(cell)).clone();
        let wanted = [
            ("D1".into(), of("C1")),
            ("E1".into(), of("C1")),
            ("D2".into(), of("C2")),
            ("E2".into(), of("C2")),
            ("D3".into(), of("C3")),
        ];
        assert_eq!(got, wanted);
        // Two columns that share nothing under their headings.
        let (made, sheet) = book(
            &[&["项目", "金额"], &["房租", "3000"]],
            &[("A1:B1", heading), ("B2", thousands)],
        );
        let got = looks(&made, sheet, &[("C1", "占比"), ("C2", "=B2/3000")]);
        assert_eq!(
            got,
            [("C1".into(), made.cell_style(sheet, at("B1")).clone())]
        );
    }

    #[test]
    fn rows_go_on_with_what_three_of_the_last_five_have() {
        let rows: &[&[&str]] = &[&["数量"], &["1"], &["2"], &["3"], &["4"]];
        // Neither the heading's look nor that of two rows.
        let (few, sheet) = book(&rows[..3], &[("A1", heading), ("A2:A3", thousands)]);
        assert_eq!(looks(&few, sheet, &[("A4", "5")]), []);
        let (more, sheet) = book(rows, &[("A1", heading), ("A2:A5", thousands)]);
        let got = looks(&more, sheet, &[("A6", "5"), ("A7", "6"), ("A9", "7")]);
        let wanted = more.cell_style(sheet, at("A5")).clone();
        assert_eq!(got, [("A6".into(), wanted.clone()), ("A7".into(), wanted)]);
        // A look of its own is kept, and so is what is there.
        let (own, sheet) = book(rows, &[("A2:A5", thousands), ("A6", heading)]);
        assert_eq!(looks(&own, sheet, &[("A6", "5"), ("A5", "9")]), []);
        // Lines around all of them go on, whatever else differs.
        let (lined, sheet) = book(&rows[..3], &[("A1", heading), ("A1:A3", lines)]);
        let mut wanted = CellStyle::default();
        lines(&mut wanted);
        assert_eq!(
            looks(&lined, sheet, &[("A4", "5")]),
            [("A4".into(), wanted)]
        );
    }

    #[test]
    fn striped_rows_go_on_striped() {
        let rows: &[&[&str]] = &[&["1"], &["2"], &["3"], &["4"], &["5"]];
        let (made, sheet) = book(rows, &[("A2", heading), ("A4", heading)]);
        let got = looks(&made, sheet, &[("A6", "6"), ("A7", "7"), ("A8", "8")]);
        let cells: Vec<&str> = got.iter().map(|(cell, _)| cell.as_str()).collect();
        assert_eq!(cells, ["A6", "A8"]);
    }

    #[test]
    fn a_number_format_goes_along_only_where_it_shows_what_is_there() {
        let (made, sheet) = book(
            &[
                &["开始", "结束", "甲", "乙"],
                &["2026-03-01", "2026-03-09", "10%", "20%"],
                &["2026-04-01", "2026-04-12", "15%", "25%"],
                &["2026-05-01", "2026-05-02", "35%", "45%"],
            ],
            &[],
        );
        let of = |cell: &str| made.cell_style(sheet, at(cell)).number_format.clone();
        let (date, percent) = (of("A2"), of("C2"));
        assert!(date.is_some() && percent.is_some());
        let format = |cell: &str, text: &str| {
            let look = looks(&made, sheet, &[(cell, text)]).pop();
            look.and_then(|(_, look)| look.number_format)
        };
        assert_eq!(format("A5", "2026-06-01"), None, "typed with it");
        assert_eq!(format("A5", "=A4+30"), date);
        assert_eq!(format("A5", "=MAX(A2:A4)"), date);
        assert_eq!(format("A5", "=B4-A4"), None);
        assert_eq!(format("A5", "=COUNTA(A2:A4)"), None);
        assert_eq!(format("E2", "=AVERAGE(C2:D2)"), percent);
        assert_eq!(format("E2", "12"), None);
        assert_eq!(format("C5", "0.4"), percent);
        assert_eq!(format("C5", "2026-06-01"), None, "a date is no percentage");
    }

    #[test]
    fn a_title_over_the_table_is_no_heading() {
        let (mut made, sheet) = book(
            &[&["一季度"], &["区域", "一月"], &["华东", "12800"]],
            &[("A1", heading), ("A2:B2", lines)],
        );
        made.edit(Origin::User, |tx| tx.merge(sheet, "A1:B1".parse().unwrap()))
            .unwrap();
        let got = looks(&made, sheet, &[("C1", "备注"), ("C2", "二月")]);
        assert_eq!(
            got,
            [("C2".into(), made.cell_style(sheet, at("B2")).clone())]
        );
        // A word with nothing under it heads no column.
        let (made, sheet) = book(&[&["日期"]], &[("A1", heading)]);
        assert_eq!(looks(&made, sheet, &[("B1", "今天")]), []);
    }

    #[test]
    fn who_types_gets_what_excel_gives_and_no_more() {
        let (made, sheet) = book(
            &[
                &["区域", "一月", "二月", "三月"],
                &["华东", "12800", "13950", "14100"],
                &["华南", "9400", "10120", "9900"],
            ],
            &[
                ("A1:D1", heading),
                ("B2:C2", thousands),
                ("B3:D3", thousands),
            ],
        );
        let typed = |cell: &str, text: &str| {
            made.looks_typed(sheet, [(at(cell), parse_input(text))])
                .pop()
                .map(|(_, look)| look)
        };
        let of = |cell: &str| Some(made.cell_style(sheet, at(cell)).clone());
        assert_eq!(typed("E1", "合计"), of("D1"));
        assert_eq!(typed("E3", "5"), of("D3"));
        assert_eq!(typed("E2", "5"), None, "the last has another");
        let (two, sheet) = book(&[&["项目", "金额"]], &[("A1:B1", heading)]);
        let look = two.looks_typed(sheet, [(at("C1"), parse_input("占比"))]);
        assert_eq!(look, [], "of two");
    }

    #[test]
    fn formulas_go_on_once_what_they_read_is_there() {
        let rows: Vec<Vec<String>> = std::iter::once(
            ["品名", "数量", "单价", "金额", "含税", "累计", "备注"].map(str::to_owned),
        )
        .chain((2..=4).map(|row| {
            [
                format!("货 {row}"),
                format!("{row}"),
                "12".into(),
                format!("=B{row}*C{row}"),
                format!("=D{row}*1.13"),
                format!("=N(F{})+E{row}", row - 1),
                "=TODAY()".into(),
            ]
        }))
        .map(Vec::from)
        .collect();
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|row| row.iter().map(String::as_str).collect())
            .collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        let (mut made, sheet) = book(&rows, &[]);
        let type_in = |book: &mut Workbook, cell: &str, text: &str| -> Vec<String> {
            book.edit(Origin::User, |tx| tx.set_input(sheet, at(cell), text))
                .unwrap();
            book.formulas_beside(sheet, &[at(cell)])
                .into_iter()
                .map(|(at, formula)| format!("{at}={formula}"))
                .collect()
        };
        let none: [&str; 0] = [];
        assert_eq!(type_in(&mut made, "A5", "货 5"), none);
        assert_eq!(type_in(&mut made, "B5", "5"), none, "no price yet");
        assert_eq!(
            type_in(&mut made, "C5", "12"),
            ["D5=B5*C5", "E5=D5*1.13", "F5=N(F4)+E5"]
        );
        // One of its own is left, and what waits for it goes on.
        assert_eq!(
            type_in(&mut made, "D5", "100"),
            ["E5=D5*1.13", "F5=N(F4)+E5"]
        );
        // Away from the table nothing does.
        assert_eq!(type_in(&mut made, "C7", "12"), none);

        // Two of them are too few, and so are three that are not alike.
        let (mut few, sheet_of_few) = book(&rows[..3], &[]);
        assert_eq!(sheet_of_few, sheet);
        few.edit(Origin::User, |tx| tx.set_input(sheet, at("B4"), "4"))
            .unwrap();
        assert_eq!(type_in(&mut few, "C4", "12"), none);
        made.edit(Origin::User, |tx| {
            tx.set_input(sheet, at("D5"), "=B5*C5+0")?;
            tx.set_input(sheet, at("B6"), "6")
        })
        .unwrap();
        assert!(!type_in(&mut made, "C6", "12").contains(&"D6=B6*C6+0".to_owned()));
    }
}
