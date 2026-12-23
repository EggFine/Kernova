//! What charts show of the cells they are drawn from.
//!
//! A chart of the model says where its data is and not what it is: the
//! cells know that. [`Workbook::chart`] reads them, for whoever draws the
//! chart or writes it to a file.

use crate::format::date_kind;
use crate::formula::Template;
use crate::object::{Object, ObjectId, ObjectKind};
use crate::{CellError, CellRange, CellRef, SheetId, Value, Workbook, same_sheet_name};
use kernova_chart::model::{Categories, Name, Numbers, Sourced};
use kernova_chart::{Chart, ChartKind, Family, Table};
use kernova_shapes::Geometry;
use kernova_shapes::text::TextBody;
use std::borrow::Cow;

/// The most cells one part of a chart reads, for a formula that names
/// whole columns by mistake.
const MAX_POINTS: u64 = 1_048_576;

/// What one cell gives a chart.
#[derive(Clone, Debug, Default)]
struct Point {
    value: Value,
    shown: String,
    /// Its number format; empty for a value no cell has.
    format: String,
}

/// The cells of a source, a list of blocks one after the other, each by
/// rows.
struct Read {
    blocks: Vec<Vec<Vec<Point>>>,
}

impl Read {
    /// The points in order, each block by rows.
    fn points(self) -> Vec<Point> {
        self.blocks.into_iter().flatten().flatten().collect()
    }

    /// The points of each level of names: a block taller than wide has them
    /// in columns, the one nearest the data last.
    fn levels(self) -> Vec<Vec<Point>> {
        let mut levels: Vec<Vec<Point>> = Vec::new();
        for block in self.blocks {
            let (rows, cols) = (block.len(), block.first().map_or(0, Vec::len));
            let lines: Vec<Vec<Point>> = if rows >= cols {
                let mut lines = vec![Vec::with_capacity(rows); cols];
                for row in block {
                    for (line, point) in lines.iter_mut().zip(row) {
                        line.push(point);
                    }
                }
                lines
            } else {
                block
            };
            for (at, line) in lines.into_iter().rev().enumerate() {
                match levels.get_mut(at) {
                    Some(level) => level.extend(line),
                    None => levels.push(line),
                }
            }
        }
        levels
    }
}

impl Workbook {
    /// A chart as whoever draws it needs it; `None` if the object is no
    /// chart.
    pub fn chart(&self, id: ObjectId) -> Option<Chart> {
        let (sheet, object) = self.object(id)?;
        let mut chart = object.chart()?.clone();
        self.dress_chart(&mut chart, sheet.id);
        Some(chart)
    }

    /// Gives a chart what its cells hold now, and the theme's fonts where it
    /// follows them. What comes from another workbook is as the file has it.
    pub fn dress_chart(&self, chart: &mut Chart, on: SheetId) {
        self.fill_chart(chart, on);
        // Text may name one of the theme's fonts.
        let fonts = &self.theme().fonts;
        chart.each_text(&mut |text| {
            for font in [&mut text.family, &mut text.east_asian]
                .into_iter()
                .flatten()
            {
                *font = fonts.resolve(font).to_owned();
            }
        });
    }

    /// Reads what a chart shows from the cells its formulas name, those
    /// that name no sheet being of the sheet `on`, and the day its dates
    /// count from.
    pub fn fill_chart(&self, chart: &mut Chart, on: SheetId) {
        chart.date1904 = self.calculation().from_1904;
        let hidden = chart.hidden_cells;
        chart.each_source(&mut |sourced| {
            if let Some(read) = self.read(sourced.formula(), on, hidden) {
                fill(sourced, read);
            }
        });
    }

    /// A shape with the text it shows: its own, or a cell's written as its
    /// own is; `None` if the object is no shape.
    pub fn shape_shown(&self, id: ObjectId) -> Option<Cow<'_, Geometry>> {
        let own = &self.object(id)?.1.shape()?.geometry;
        let Some(said) = self.text_from(id) else {
            return Some(Cow::Borrowed(own));
        };
        let like = own.text.paragraphs.first().cloned().unwrap_or_default();
        let format = like.runs.first().map(|run| run.format.clone());
        let mut shown = own.clone();
        shown.text.paragraphs = TextBody::from_text(&said).paragraphs;
        for paragraph in &mut shown.text.paragraphs {
            let runs = std::mem::replace(paragraph, like.clone()).runs;
            paragraph.runs = runs;
            for run in &mut paragraph.runs {
                run.format = format.clone().unwrap_or_default();
            }
        }
        Some(Cow::Owned(shown))
    }

    /// The text a shape shows that comes from a cell.
    pub fn text_from(&self, id: ObjectId) -> Option<String> {
        let (sheet, object) = self.object(id)?;
        let shape = object.shape().filter(|s| !s.text_from.is_empty())?;
        let points = self.read(&shape.text_from, sheet.id, true)?.points();
        Some(points.into_iter().next().unwrap_or_default().shown)
    }

    /// What a source gives, or `None` if it is not of this workbook.
    /// Hidden rows and columns are left out unless `hidden`.
    fn read(&self, formula: &str, on: SheetId, hidden: bool) -> Option<Read> {
        let _dates = self.dates();
        let sheet = |name: &str| {
            let mut sheets = self.sheets.iter();
            Some(sheets.find(|s| same_sheet_name(s.name(), name))?.id)
        };
        let template = Template::read(formula, sheet);
        if !template.is_plain() {
            if formula.contains("#REF!") {
                return Some(Read { blocks: Vec::new() });
            }
            // A name, or something that works a range out.
            let rows = self.evaluate(on, CellRef::new(0, 0), formula)?;
            let point = |value: Value| Point {
                shown: crate::format::format_value(&value, "General"),
                value,
                format: String::new(),
            };
            let rows = rows.into_iter();
            let block = rows.map(|row| row.into_iter().map(point).collect());
            return Some(Read {
                blocks: vec![block.collect()],
            });
        }
        let ranges = template.ranges(on);
        let mut blocks = Vec::new();
        for (id, range) in ranges {
            let sheet = self.sheet(id)?;
            let range = self.used_part(id, range);
            if range.len() > MAX_POINTS {
                return None;
            }
            let rows = range.start.row..=range.end.row;
            let cols = range.start.col..=range.end.col;
            let rows = rows.filter(|row| hidden || sheet.row_height(*row) > 0.0);
            let cols: Vec<u32> = cols
                .filter(|col| hidden || sheet.column_width(*col) > 0.0)
                .collect();
            let point = |at: CellRef| {
                let value = self.value(id, at);
                let Some(cell) = sheet.cell(at) else {
                    return Point {
                        shown: crate::format::format_value(&value, "General"),
                        value,
                        format: String::new(),
                    };
                };
                let format = self.style(cell.style).format_code();
                Point {
                    shown: crate::format::format_value(&value, format),
                    value,
                    format: format.to_owned(),
                }
            };
            let row = |row| {
                cols.iter()
                    .map(|col| point(CellRef::new(row, *col)))
                    .collect()
            };
            blocks.push(rows.map(row).collect());
        }
        Some(Read { blocks })
    }

    /// A range that takes whole rows or columns, cut to the part with
    /// cells in it.
    fn used_part(&self, sheet: SheetId, range: CellRange) -> CellRange {
        if range.len() <= MAX_POINTS / 16 {
            return range;
        }
        let Some(used) = self.used_range(sheet) else {
            return CellRange::cell(range.start);
        };
        let end = CellRef::new(
            range.end.row.min(used.end.row).max(range.start.row),
            range.end.col.min(used.end.col).max(range.start.col),
        );
        CellRange::new(range.start, end)
    }

    /// Empties what an object of the sheet `on` keeps of cells that the
    /// workbook has itself.
    pub(crate) fn forget_shown(&self, object: &mut Object, on: SheetId) {
        if let ObjectKind::Chart(chart) = &mut object.kind {
            chart.each_source(&mut |mut sourced| {
                if self.read(sourced.formula(), on, true).is_some() {
                    sourced.clear();
                }
            });
        }
    }
}

fn number(point: &Point) -> Option<f64> {
    match &point.value {
        Value::Empty | Value::Error(CellError::Na) => None,
        Value::Number(number) => Some(*number),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        // As Excel draws words and other errors among numbers.
        Value::Text(_) | Value::Error(_) => Some(0.0),
    }
}

/// The number format of the first number, as Excel takes it for all of them;
/// empty for one without.
fn format_of(points: &[Point]) -> String {
    let is_number = |point: &&Point| matches!(point.value, Value::Number(_));
    let first = points.iter().find(is_number);
    first
        .map(|point| point.format.clone())
        .filter(|format| format != "General")
        .unwrap_or_default()
}

fn fill(sourced: Sourced<'_>, read: Read) {
    let text = |point: Point| (point.value != Value::Empty).then_some(point.shown);
    match sourced {
        Sourced::Name(name) => {
            let words: Vec<String> = read.points().into_iter().filter_map(text).collect();
            name.text = words.join(" ");
        }
        Sourced::Words { text: said, .. } => {
            let words: Vec<String> = read.points().into_iter().filter_map(text).collect();
            *said = words.join(" ");
        }
        Sourced::Labels(labels) => {
            labels.from_cells = read.points().into_iter().map(text).collect();
        }
        Sourced::Numbers(numbers) => {
            let points = read.points();
            numbers.format = format_of(&points);
            numbers.values = points.iter().map(number).collect();
        }
        Sourced::Categories(categories) => {
            let source = match categories {
                Categories::Names { source, .. } => std::mem::take(source),
                Categories::Numbers(numbers) => std::mem::take(&mut numbers.source),
            };
            let mut levels = read.levels();
            let is_number = |point: &Point| matches!(point.value, Value::Number(_) | Value::Empty);
            let numbers = levels.len() == 1
                && levels[0].iter().all(is_number)
                && levels[0].iter().any(|point| point.value != Value::Empty);
            *categories = if numbers {
                let points = levels.remove(0);
                Categories::Numbers(Numbers {
                    source,
                    format: format_of(&points),
                    values: points.iter().map(number).collect(),
                })
            } else {
                let level = |points: Vec<Point>| points.into_iter().map(text).collect();
                Categories::Names {
                    source,
                    levels: levels.into_iter().map(level).collect(),
                }
            };
        }
    }
}

// ----- charts of new data ----------------------------------------------------

/// Whether the rows or the columns of a table are a chart's series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeriesIn {
    Rows,
    Columns,
}

/// How a table of cells is drawn: what is a name in it, and what is a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartRange {
    pub sheet: SheetId,
    pub range: CellRange,
    pub series_in: SeriesIn,
    /// How many rows at the top hold names rather than values.
    pub top: u32,
    /// How many columns at the left do.
    pub left: u32,
}

/// Whether the numbers of a chart's categories are its first series rather
/// than names for the others.
fn by_numbers(kind: ChartKind) -> bool {
    kind.family() == Family::Scatter
}

impl Workbook {
    /// How Excel takes a table for a chart of `kind`: whatever has words or
    /// dates at its top and left names the rest, and the longer side is the
    /// category axis. `None` for a range without a number in it.
    pub fn chart_range(
        &self,
        sheet: SheetId,
        range: CellRange,
        kind: ChartKind,
    ) -> Option<ChartRange> {
        let on = self.sheet(sheet)?;
        let used = self.used_range(sheet)?;
        let range = CellRange::new(
            range.start,
            CellRef::new(
                range.end.row.min(used.end.row),
                range.end.col.min(used.end.col),
            ),
        );
        if range.start.row > used.end.row || range.start.col > used.end.col {
            return None;
        }
        let value = |row: u32, col: u32| {
            let at = CellRef::new(range.start.row + row, range.start.col + col);
            let format = on
                .cell(at)
                .map_or("", |cell| self.style(cell.style).format_code());
            (self.value(sheet, at), format)
        };
        let (rows, cols) = (range.rows(), range.cols());
        let blank_corner = value(0, 0).0 == Value::Empty;
        // What stands in a line of names: words, nothing, and dates; and any
        // number, where the corner between two such lines is left empty.
        let names = |any: bool, cells: &mut dyn Iterator<Item = (u32, u32)>| {
            let mut some = false;
            for (row, col) in cells {
                let (value, format) = value(row, col);
                match value {
                    Value::Empty => {}
                    Value::Text(_) => some = true,
                    Value::Number(_) if any || date_kind(format).is_some() => some = true,
                    _ => return false,
                }
            }
            some
        };
        // Years and running numbers beside other columns name their rows,
        // though Excel draws them as one more series.
        let counts = |col: u32| {
            let numbers = (1..rows).map(|row| match value(row, col).0 {
                Value::Number(number) => Some(number),
                _ => None,
            });
            let numbers: Option<Vec<f64>> = numbers.collect();
            numbers.is_some_and(|all| {
                all.len() > 1 && all.windows(2).all(|two| two[1] - two[0] == 1.0)
            })
        };
        let mut top = 0;
        while top + 1 < rows {
            let mut line = (u32::from(cols > 1)..cols).map(|col| (top, col));
            if !names(blank_corner && top == 0, &mut line) {
                break;
            }
            top += 1;
        }
        let mut left = 0;
        while left + 1 < cols {
            let mut line = (top..rows).map(|row| (row, left));
            if !names(blank_corner && left == 0, &mut line) {
                break;
            }
            left += 1;
        }
        if left == 0 && top == 1 && cols > 1 && !by_numbers(kind) && counts(0) {
            left = 1;
        }
        let numbers = (top..rows)
            .any(|row| (left..cols).any(|col| matches!(value(row, col).0, Value::Number(_))));
        if !numbers {
            return None;
        }
        let one_series = matches!(kind.family(), Family::Histogram) && left == 0;
        // Whether every line of values, along the rows or down the columns,
        // is all in percent or not at all. The first lines say enough.
        const LOOKED: u32 = 60;
        let alike = |lines: std::ops::Range<u32>, along: std::ops::Range<u32>, down: bool| {
            let (lines, along) = (
                lines.start..lines.end.min(lines.start + LOOKED),
                along.start..along.end.min(along.start + LOOKED),
            );
            lines.into_iter().all(|line| {
                let mut shares = along.clone().filter_map(|at| {
                    let (row, col) = if down { (at, line) } else { (line, at) };
                    let (value, format) = value(row, col);
                    matches!(value, Value::Number(_)).then(|| format.contains('%'))
                });
                let first = shares.next();
                shares.all(|share| Some(share) == first)
            })
        };
        // Days follow each other along the category axis, however few.
        let days = |cells: &mut dyn Iterator<Item = (u32, u32)>| {
            let mut some = false;
            let all = cells.take(LOOKED as usize).all(|(row, col)| {
                let (value, format) = value(row, col);
                some = true;
                matches!(value, Value::Number(_)) && date_kind(format).is_some()
            });
            some && all
        };
        let days_down = left > 0 && days(&mut (top..rows).map(|row| (row, left - 1)));
        let days_along = top > 0 && days(&mut (left..cols).map(|col| (top - 1, col)));
        let by_columns = alike(left..cols, top..rows, true);
        let by_rows = alike(top..rows, left..cols, false);
        let series_in = if one_series {
            SeriesIn::Columns
        } else if by_columns != by_rows {
            // Amounts and percentages in one series would say nothing. Excel
            // goes by the shape of the table alone.
            match by_columns {
                true => SeriesIn::Columns,
                false => SeriesIn::Rows,
            }
        } else if days_down != days_along {
            match days_down {
                true => SeriesIn::Columns,
                false => SeriesIn::Rows,
            }
        } else if rows - top >= cols - left {
            SeriesIn::Columns
        } else {
            SeriesIn::Rows
        };
        Some(ChartRange {
            sheet,
            range,
            series_in,
            top,
            left,
        })
    }

    /// A new chart of a table of cells, its text of `size` points.
    pub fn new_chart(&self, of: &ChartRange, kind: ChartKind, size: f32) -> Option<Chart> {
        let name = self.sheet(of.sheet)?.name();
        let written = |rows: (u32, u32), cols: (u32, u32)| {
            let start = CellRef::new(of.range.start.row + rows.0, of.range.start.col + cols.0);
            let end = CellRef::new(of.range.start.row + rows.1, of.range.start.col + cols.1);
            crate::formula::fixed(name, CellRange::new(start, end))
        };
        let (rows, cols) = (of.range.rows(), of.range.cols());
        // Along the series, and across them: where the values start and end,
        // and how many lines of names there are.
        let (along, across, names, heads) = match of.series_in {
            SeriesIn::Columns => ((of.top, rows - 1), (of.left, cols - 1), of.left, of.top),
            SeriesIn::Rows => ((of.left, cols - 1), (of.top, rows - 1), of.top, of.left),
        };
        let turned = |along: (u32, u32), across: (u32, u32)| match of.series_in {
            SeriesIn::Columns => written(along, across),
            SeriesIn::Rows => written(across, along),
        };
        let mut first = across.0;
        let mut categories = Categories::default();
        if names > 0 {
            categories = Categories::Names {
                source: turned(along, (0, names - 1)),
                levels: Vec::new(),
            };
        } else if by_numbers(kind) && across.1 > first {
            categories = Categories::Numbers(Numbers {
                source: turned(along, (first, first)),
                ..Numbers::default()
            });
            first += 1;
        }
        let series = (first..=across.1).map(|line| {
            let source = match heads {
                0 => String::new(),
                _ => turned((0, heads - 1), (line, line)),
            };
            let values = Numbers {
                source: turned(along, (line, line)),
                ..Numbers::default()
            };
            (
                Name {
                    source,
                    text: String::new(),
                },
                values,
            )
        });
        let table = Table {
            categories,
            series: series.collect(),
        };
        let mut chart = Chart::new(kind, &table, size);
        if kind == ChartKind::Waterfall {
            // Which of its columns stand on their own the values say.
            self.fill_chart(&mut chart, of.sheet);
            chart = Chart::new(kind, &chart.table(), size);
        }
        let several = chart.series().count() > 1;
        let by_category = matches!(
            kind.family(),
            Family::Pie | Family::Treemap | Family::Sunburst | Family::Waterfall | Family::Surface
        );
        if !several && !by_category {
            // The title says what a legend of one would.
            chart.legend = None;
        }
        Some(chart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, Corner, EditError, Origin, Tx};

    /// A workbook whose first sheet, `销售 表`, holds the lines of `text`,
    /// their cells separated by spaces and `.` an empty one.
    fn book(text: &str) -> (Workbook, CellRange) {
        let mut book = Workbook::new();
        let sheet = book.active();
        let mut end = CellRef::new(0, 0);
        book.edit(Origin::User, |tx| {
            tx.rename_sheet(sheet, "销售 表")?;
            for (row, line) in (0..).zip(text.lines()) {
                for (col, cell) in (0..).zip(line.split(' ')) {
                    let at = CellRef::new(row, col);
                    end = CellRef::new(row, end.col.max(col));
                    if cell != "." {
                        tx.set_input(sheet, at, cell)?;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
        (book, CellRange::new(CellRef::new(0, 0), end))
    }

    /// The sources a new chart has: of the categories, and of each series
    /// its name and values.
    fn sources(text: &str, kind: ChartKind) -> Vec<String> {
        let (book, range) = book(text);
        let of = book.chart_range(book.active(), range, kind).unwrap();
        let mut chart = book.new_chart(&of, kind, 9.0).unwrap();
        let mut all: Vec<String> = Vec::new();
        chart.each_source(&mut |sourced| {
            let cells = sourced.formula().replace("'销售 表'!", "").replace('$', "");
            if !matches!(sourced, Sourced::Categories(_)) || !all.contains(&cells) {
                all.push(cells);
            }
        });
        all
    }

    #[test]
    fn tables_become_charts_as_in_excel() {
        let column = ChartKind::ColumnClustered;
        // Words at the top and left.
        assert_eq!(
            sources("月份 茶 米\n一月 1 2\n二月 3 4\n三月 5 6", column),
            ["B1", "A2:A4", "B2:B4", "C1", "C2:C4"]
        );
        // Wider than tall: the rows are the series.
        assert_eq!(
            sources(". 一月 二月 三月\n茶 1 2 3\n米 4 5 6", column),
            ["A2", "B1:D1", "B2:D2", "A3", "B3:D3"]
        );
        // Years over an empty corner are names, and so are years that count
        // on; other numbers are values.
        assert_eq!(
            sources(". 2025\n茶 1\n米 2", column),
            ["B1", "A2:A3", "B2:B3"]
        );
        assert_eq!(
            sources("年份 茶\n2024 1\n2025 2\n2026 3", column),
            ["B1", "A2:A4", "B2:B4"]
        );
        assert_eq!(sources("5 1\n7 2\n6 9", column), ["A1:A3", "B1:B3"]);
        // Two columns of words are two levels of names.
        assert_eq!(
            sources("区 店 额\n东 甲 1\n. 乙 2\n西 丙 3", ChartKind::Treemap),
            ["C1", "A2:B4", "C2:C4"]
        );
        // The first numbers of a scatter chart are its x values.
        assert_eq!(
            sources("长 宽 重\n1 2 3\n4 5 6\n7 8 9", ChartKind::Scatter),
            ["B1", "A2:A4", "B2:B4", "C1", "C2:C4"]
        );
        let (book, range) = book("只有 字\n没有 数");
        assert_eq!(book.chart_range(book.active(), range, column), None);
    }

    #[test]
    fn charts_show_what_their_cells_hold_and_follow_them() {
        let (mut book, range) = book("月份 茶 米\n2026/1/1 1 .\n2026/2/1 字 4\n2026/3/1 5 6");
        let sheet = book.active();
        let kind = ChartKind::LineMarkers;
        let of = book.chart_range(sheet, range, kind).unwrap();
        let chart = book.new_chart(&of, kind, 9.0).unwrap();
        let corner = |cell: &str| Corner {
            cell: cell.parse().unwrap(),
            ..Corner::default()
        };
        let anchor = Anchor::Cells {
            from: corner("E2"),
            to: corner("J12"),
        };
        let edit = |book: &mut Workbook, f: &dyn Fn(&mut Tx<'_>) -> Result<(), EditError>| {
            book.edit(Origin::User, f).unwrap().1
        };
        let object = Object::new("", anchor, ObjectKind::Chart(Box::new(chart)));
        let mut id = ObjectId(0);
        book.edit(Origin::User, |tx| {
            id = tx.add_object(sheet, object)?;
            Ok(())
        })
        .unwrap();
        let shown = |book: &Workbook| {
            let chart = book.chart(id).unwrap();
            let series = &chart.groups[0].series;
            let Categories::Numbers(dates) = &series[0].categories else {
                panic!("dates are numbers");
            };
            assert_eq!(dates.format, "yyyy/m/d");
            let values: Vec<_> = series.iter().map(|s| s.values.values.clone()).collect();
            (series[0].name.text.clone(), values)
        };
        let (one, four, five, six) = (Some(1.0), Some(4.0), Some(5.0), Some(6.0));
        let zero = Some(0.0);
        assert_eq!(
            shown(&book),
            (
                "茶".into(),
                vec![vec![one, zero, five], vec![None, four, six]]
            )
        );
        // A hidden row is left out, and comes back when the chart asks for
        // it.
        let hide = edit(&mut book, &|tx| tx.set_row_height(sheet, 1, Some(0.0)));
        assert_eq!(shown(&book).1, [vec![zero, five], vec![four, six]]);
        edit(&mut book, &|tx| {
            tx.update_object(id, |object| {
                if let ObjectKind::Chart(chart) = &mut object.kind {
                    chart.hidden_cells = true;
                }
                Ok(())
            })
        });
        assert_eq!(shown(&book).1[0], [one, zero, five]);
        assert!(!hide.is_empty());
        // Text that follows the theme is in its fonts.
        edit(&mut book, &|tx| {
            tx.update_object(id, |object| {
                if let ObjectKind::Chart(chart) = &mut object.kind {
                    chart.text.family = Some("+mj-lt".into());
                }
                Ok(())
            })
        });
        let family = book.chart(id).unwrap().text.family;
        assert_eq!(family.as_ref(), Some(&book.theme().fonts.heading.latin));
        // Rows put in, columns cut away and a new name for the sheet.
        edit(&mut book, &|tx| {
            tx.insert_rows(sheet, 2, 1)?;
            tx.set_input(sheet, "B3".parse().unwrap(), "9")?;
            tx.rename_sheet(sheet, "数据")?;
            let other = tx.add_sheet(Some("别处"), None)?;
            let cut = "C1:C5".parse().unwrap();
            tx.move_range(sheet, cut, other, CellRef::new(0, 0))
        });
        let (name, values) = shown(&book);
        assert_eq!(name, "茶");
        assert_eq!(
            values,
            [
                vec![one, Some(9.0), zero, five],
                vec![None, None, four, six]
            ]
        );
        let object = book.object(id).unwrap().1.clone();
        assert_eq!(object.anchor.cell(), Some("E2".parse().unwrap()));
        let mut all = Vec::new();
        object
            .chart()
            .unwrap()
            .clone()
            .each_source(&mut |sourced| all.push(sourced.formula().to_owned()));
        assert!(all.contains(&"别处!$A$2:$A$5".to_owned()), "{all:?}");
        // With its sheet gone the second series has nothing to show.
        let other = book.sheet_by_name("别处").unwrap().id();
        let gone = edit(&mut book, &|tx| tx.delete_sheet(other));
        assert_eq!(shown(&book).1[1], []);
        book.apply(&gone.inverted()).unwrap();
        assert_eq!(shown(&book).1[1], [None, None, four, six]);
    }
}
