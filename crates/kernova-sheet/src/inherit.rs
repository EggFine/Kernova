//! The number format a cell takes when a formula is typed into it, as Excel
//! gives it one: `=TODAY()` shows a date, and the sum of a column of amounts
//! an amount.
//!
//! Excel says nowhere how it does this. Where it is known to show what
//! nobody can read, such as the number of days since 1900 for `=EDATE(A1,1)`
//! or for a date that VLOOKUP finds, this shows the date.

use crate::cell::{CellRange, CellRef};
use crate::format::{DateKind, TEXT, date_kind, is_general, is_percent};
use crate::formula::{Area, BinaryOp, Expr, Reference};
use crate::input::{Input, parse_input};
use crate::sheet::{Sheet, SheetId};
use crate::workbook::Workbook;
use std::borrow::Cow;

const DATE: &str = "yyyy/m/d";
const MOMENT: &str = "yyyy/m/d h:mm";
const TIME: &str = "h:mm AM/PM";
const MONEY: &str = "\"¥\"#,##0.00;[Red]\"¥\"\\-#,##0.00";
const RATE: &str = "0%";

/// How many cells of a range are looked at for one with a format: the first
/// may be a heading.
const LOOKED_AT: usize = 16;

/// What a number format shows, as far as another number would show wrong in
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Number,
    Percent,
    Date,
    Time,
    Text,
}

impl Kind {
    pub(crate) fn of(code: &str) -> Kind {
        match date_kind(code) {
            Some(DateKind::Date) => Kind::Date,
            Some(DateKind::Time) => Kind::Time,
            None if is_percent(code) => Kind::Percent,
            None if code == TEXT => Kind::Text,
            None => Kind::Number,
        }
    }
}

/// The format of a part of a formula, or none if it is of the usual one.
type Code<'a> = Option<Cow<'a, str>>;

fn of(code: &'static str) -> Code<'static> {
    Some(Cow::Borrowed(code))
}

/// The format of what an operator makes of two values.
fn joined<'a>(op: BinaryOp, a: Code<'a>, b: Code<'a>) -> Code<'a> {
    let kind = |code: &Code<'_>| code.as_deref().map(Kind::of);
    let (first, second) = (kind(&a), kind(&b));
    match (op, first, second) {
        // Days between two dates, and a day some days after another.
        (BinaryOp::Add | BinaryOp::Sub, Some(Kind::Date), Some(Kind::Date)) => None,
        (BinaryOp::Add | BinaryOp::Sub, Some(Kind::Date), _) => a,
        (BinaryOp::Add, _, Some(Kind::Date)) => b,
        (BinaryOp::Sub, _, Some(Kind::Date)) => None,
        (BinaryOp::Add | BinaryOp::Sub, ..) => a.or(b),
        // Hours at so much an hour are neither a time nor a date.
        (_, Some(Kind::Date | Kind::Time), _) | (_, _, Some(Kind::Date | Kind::Time)) => None,
        // A part of an amount is an amount, and so is a price with its tax.
        (BinaryOp::Mul, Some(Kind::Percent), Some(Kind::Percent)) => a,
        (BinaryOp::Mul, ..) => [a, b]
            .into_iter()
            .flatten()
            .find(|code| Kind::of(code) != Kind::Percent),
        // An amount shared out is one, and one amount in another is not.
        (BinaryOp::Div, _, None) => a,
        (BinaryOp::Div, Some(Kind::Number), Some(Kind::Percent)) => a,
        _ => None,
    }
}

impl Workbook {
    /// The number format that a cell of the usual one takes when `formula`
    /// is typed into it, if it takes one.
    pub(crate) fn format_for(&self, sheet: SheetId, formula: &Expr) -> Option<String> {
        let sheet = self.sheet(sheet)?;
        self.code_of(sheet, formula).map(Cow::into_owned)
    }

    /// The format of the first cell of some that has one.
    fn code_in<'a>(&'a self, sheet: &'a Sheet, range: CellRange) -> Code<'a> {
        let mut cells = sheet.cells_in(range).take(LOOKED_AT);
        cells.find_map(|(_, cell)| {
            let code = self.style(cell.style).number_format.as_deref()?;
            (!is_general(code) && code != TEXT).then_some(Cow::Borrowed(code))
        })
    }

    fn cells_of<'a>(
        &'a self,
        sheet: &'a Sheet,
        reference: &Reference,
    ) -> Option<(&'a Sheet, CellRange)> {
        let on = match &reference.sheet {
            Some(name) => self.sheet_by_name(name)?,
            None => sheet,
        };
        let (top, left, bottom, right) = reference.area.bounds();
        let range = CellRange::new(CellRef::new(top, left), CellRef::new(bottom, right));
        Some((on, range))
    }

    /// The format in one column of a table, counted from 1.
    fn code_of_column<'a>(
        &'a self,
        sheet: &'a Sheet,
        table: &Expr,
        col: Option<&Expr>,
    ) -> Code<'a> {
        let Expr::Ref(reference) = table else {
            return None;
        };
        let (on, range) = self.cells_of(sheet, reference)?;
        let col = match col {
            Some(Expr::Number(n)) if *n >= 1.0 => *n as u32,
            // Any of one column is of that one.
            _ if range.cols() == 1 => 1,
            _ => return None,
        };
        let col = range.start.col.checked_add(col - 1)?;
        (col <= range.end.col).then_some(())?;
        let column = CellRange::new(
            CellRef::new(range.start.row, col),
            CellRef::new(range.end.row, col),
        );
        self.code_in(on, column)
    }

    fn code_of<'a>(&'a self, sheet: &'a Sheet, formula: &Expr) -> Code<'a> {
        let code_of = |formula: &Expr| self.code_of(sheet, formula);
        match formula {
            Expr::Ref(reference) => {
                let (on, range) = self.cells_of(sheet, reference)?;
                self.code_in(on, range)
            }
            Expr::Paren(inner) | Expr::Unary(_, inner) | Expr::Spilled(inner) => code_of(inner),
            Expr::Percent(inner) => match &**inner {
                Expr::Number(n) => match parse_input(&format!("{n}%")) {
                    Input::Formatted(_, code) => of(code),
                    _ => None,
                },
                _ => None,
            },
            Expr::Chain(first, rest) => rest.iter().fold(code_of(first), |so_far, (op, next)| {
                joined(*op, so_far, code_of(next))
            }),
            Expr::Call(name, args) => self.code_of_call(sheet, name, args),
            _ => None,
        }
    }

    fn code_of_call<'a>(&'a self, sheet: &'a Sheet, name: &str, args: &[Expr]) -> Code<'a> {
        // The first there is of the arguments from one on, or of every other.
        let any = |from: usize, step: usize| {
            let mut args = args.iter().skip(from).step_by(step);
            args.find_map(|arg| self.code_of(sheet, arg))
        };
        let nth = |index: usize| args.get(index).and_then(|arg| self.code_of(sheet, arg));
        match name {
            "DATE" | "DATEVALUE" | "EDATE" | "EOMONTH" | "TODAY" | "WORKDAY" | "WORKDAY.INTL" => {
                of(DATE)
            }
            "NOW" => of(MOMENT),
            "TIME" | "TIMEVALUE" => of(TIME),
            "DB" | "DDB" | "FV" | "IPMT" | "NPV" | "PMT" | "PPMT" | "PV" | "SLN" | "SYD"
            | "VDB" => of(MONEY),
            "IRR" | "MIRR" | "RATE" => of(RATE),
            "AVERAGE" | "AVERAGEA" | "MAX" | "MAXA" | "MEDIAN" | "MIN" | "MINA" | "MODE"
            | "MODE.SNGL" | "SUM" | "IFERROR" | "IFNA" => any(0, 1),
            "ABS" | "AVERAGEIFS" | "CEILING" | "CEILING.MATH" | "CEILING.PRECISE" | "FLOOR"
            | "FLOOR.MATH" | "FLOOR.PRECISE" | "GEOMEAN" | "INT" | "ISO.CEILING" | "LARGE"
            | "MAXIFS" | "MINIFS" | "MROUND" | "PERCENTILE" | "PERCENTILE.EXC"
            | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.EXC" | "QUARTILE.INC" | "ROUND"
            | "ROUNDDOWN" | "ROUNDUP" | "SMALL" | "SUMIFS" | "TRIMMEAN" | "TRUNC" => nth(0),
            "AVERAGEIF" | "SUMIF" => match args.len() {
                3.. => nth(2),
                _ => nth(0),
            },
            // Of these, only some count and the others add up.
            "SUBTOTAL" => match args.first() {
                Some(Expr::Number(n)) if matches!(*n as u32 % 100, 1 | 4 | 5 | 9) => nth(1),
                _ => None,
            },
            "AGGREGATE" => match args.first() {
                Some(Expr::Number(n)) if matches!(*n as u32, 1 | 4 | 5 | 9 | 12..=19) => nth(2),
                _ => None,
            },
            "PRODUCT" | "SUMPRODUCT" => {
                let codes = args.iter().map(|arg| self.code_of(sheet, arg));
                codes.reduce(|a, b| joined(BinaryOp::Mul, a, b)).flatten()
            }
            "IFS" => any(1, 2),
            "CHOOSE" | "IF" => any(1, 1),
            "SWITCH" => any(2, 2),
            "INDEX" => match args {
                [table, row] => self
                    .code_of_column(sheet, table, None)
                    .or_else(|| self.code_of_place(sheet, table, row)),
                [table, _, col, ..] => self.code_of_column(sheet, table, Some(col)),
                _ => None,
            },
            "VLOOKUP" => self.code_of_column(sheet, args.get(1)?, Some(args.get(2)?)),
            "XLOOKUP" => self.code_of_column(sheet, args.get(2)?, None),
            "LOOKUP" => self.code_of_column(sheet, args.last()?, None),
            _ => None,
        }
    }

    /// The format in one place of a row, counted from 1.
    fn code_of_place<'a>(&'a self, sheet: &'a Sheet, row: &Expr, place: &Expr) -> Code<'a> {
        let Expr::Ref(reference) = row else {
            return None;
        };
        let one_row = matches!(reference.area, Area::Range(a, b) if a.row == b.row);
        one_row
            .then(|| self.code_of_column(sheet, row, Some(place)))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn at(text: &str) -> CellRef {
        text.parse().unwrap()
    }

    #[test]
    fn formulas_show_what_they_are_made_of() {
        let mut book = Workbook::new();
        let sheet = book.active();
        let rows = [
            ["日期", "单价", "数量", "税率", "时间", "号码", "说明"],
            ["2026/3/1", "¥12.50", "4", "13%", "8:30", "001", "2.5"],
            ["2026/4/1", "¥30.00", "6", "9%", "9:15", "002", "7"],
        ];
        book.edit(Origin::User, |tx| {
            tx.update_style(sheet, "F2:F3".parse().unwrap(), |style| {
                style.number_format = Some("@".into())
            })?;
            for (row, cells) in rows.iter().enumerate() {
                for (col, text) in cells.iter().enumerate() {
                    tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
                }
            }
            Ok(())
        })
        .unwrap();
        let of =
            |book: &Workbook, cell: &str| book.cell_style(sheet, at(cell)).number_format.clone();
        let (money, percent) = (of(&book, "B2"), of(&book, "D2"));
        let (date, time) = (of(&book, "A2"), of(&book, "E2"));
        assert_eq!(
            (date.as_deref(), percent.as_deref()),
            (Some("yyyy/m/d"), Some("0%"))
        );
        let mut wrong = Vec::new();
        for (formula, wanted) in [
            ("=TODAY()", &date),
            ("=A2+30", &date),
            ("=30+A2", &date),
            ("=A3-A2", &None),
            ("=A2-A3+A2", &date),
            ("=EDATE(A2,1)", &date),
            ("=MAX(A:A)", &date),
            ("=COUNT(A:A)", &None),
            ("=YEAR(A2)", &None),
            ("=IF(C2>5,A2,\"\")", &date),
            ("=VLOOKUP(4,A2:C3,1)", &date),
            ("=INDEX(A1:D3,2,2)", &money),
            ("=INDEX(A2:D2,4)", &percent),
            ("=XLOOKUP(4,C2:C3,B2:B3)", &money),
            ("=B2", &money),
            ("=-B2", &money),
            ("=B2*C2", &money),
            ("=C2*B2", &money),
            ("=B2*D2", &money),
            ("=D2*B2", &money),
            ("=B2*(1+D2)", &money),
            ("=C2*D2", &None),
            ("=1+D2", &percent),
            ("=1-D2", &percent),
            ("=B2/C2", &money),
            ("=B2/B3", &None),
            ("=SUM(B2:B3)", &money),
            ("=SUM(B:B)/COUNT(B:B)", &money),
            ("=SUMPRODUCT(C2:C3,B2:B3)", &money),
            ("=SUMIF(C2:C3,\">4\",B2:B3)", &money),
            ("=SUBTOTAL(9,B2:B3)", &money),
            ("=SUBTOTAL(3,B2:B3)", &None),
            ("=E3-E2", &time),
            ("=E2*24", &None),
            ("=F2", &None),
            ("=G2+C2", &None),
            ("=B2>10", &None),
            ("=B2&\"\"", &None),
            ("=Sheet1!B2", &money),
        ] {
            book.edit(Origin::User, |tx| {
                tx.set_style(sheet, CellRange::cell(at("J9")), CellStyle::default())?;
                tx.set_input(sheet, at("J9"), formula)
            })
            .unwrap();
            let got = of(&book, "J9");
            if got != *wanted {
                wrong.push(format!("{formula}: {got:?}, not {wanted:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn functions_bring_formats_of_their_own() {
        let mut book = Workbook::new();
        let sheet = book.active();
        for (formula, shown) in [
            ("=DATE(2026,12,23)", "2026/12/23"),
            ("=DATE(2026,12,23)+TIME(13,5,0)", "2026/12/23"),
            ("=TIME(13,5,0)", "1:05 PM"),
            ("=PMT(5%/12,360,-1000000)", "¥5,368.22"),
            ("=RATE(12,-100,1000)", "3%"),
            ("=12.5%", "12.50%"),
            ("=5%", "5%"),
            ("=1/4", "0.25"),
        ] {
            book.edit(Origin::User, |tx| {
                tx.set_style(sheet, CellRange::cell(at("A1")), CellStyle::default())?;
                tx.set_input(sheet, at("A1"), formula)
            })
            .unwrap();
            assert_eq!(book.display(sheet, at("A1")), shown, "{formula}");
        }
        // One of its own stays.
        book.edit(Origin::User, |tx| {
            tx.update_style(sheet, "B1".parse().unwrap(), |style| {
                style.number_format = Some("0.0".into())
            })?;
            tx.set_input(sheet, at("B1"), "=TODAY()")
        })
        .unwrap();
        let kept = book.cell_style(sheet, at("B1")).number_format.clone();
        assert_eq!(kept.as_deref(), Some("0.0"));
    }
}
