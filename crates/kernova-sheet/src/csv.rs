//! CSV: reading a file into a one-sheet workbook, and writing a sheet's
//! shown values.
//!
//! Files are read as UTF-8, with or without a byte order mark; other
//! encodings, such as GBK, are not detected and must be converted first.

use crate::input::{Input, parse_input};
use crate::{
    Cell, CellContent, CellRef, CellStyle, MAX_COLS, MAX_ROWS, SheetId, SheetProps, Workbook,
};
use std::collections::BTreeMap;

/// The most cells a CSV file may fill.
pub const MAX_CSV_CELLS: usize = 10_000_000;

/// Why a CSV file could not be read.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum CsvError {
    #[error(
        "这个 CSV 文件不是 UTF-8 编码的文本，Kernova 暂时只能读取 UTF-8 的 CSV。请先用其他软件把它另存为 UTF-8。"
    )]
    NotUtf8,
    #[error("这个 CSV 文件太大，超出了工作表的行数或列数。")]
    TooLarge,
}

/// The field separator: a comma, unless the first line has more
/// semicolons or tabs outside quotes.
fn detect_separator(text: &str) -> char {
    let mut counts = [0usize; 3];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            ',' if !quoted => counts[0] += 1,
            ';' if !quoted => counts[1] += 1,
            '\t' if !quoted => counts[2] += 1,
            _ => {}
        }
    }
    if counts[2] > counts[0] && counts[2] >= counts[1] {
        '\t'
    } else if counts[1] > counts[0] {
        ';'
    } else {
        ','
    }
}

/// Splits CSV text into records of fields, by RFC 4180: fields in double
/// quotes may hold separators, line breaks and doubled quotes.
pub fn parse_records(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut field_started = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() && !field_started => {
                quoted = true;
                field_started = true;
            }
            c if c == separator => {
                record.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
                field_started = false;
            }
            _ => {
                field.push(c);
                field_started = true;
            }
        }
    }
    if field_started || !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

/// Reads a CSV file into a workbook with one sheet named `name`, each
/// field read as if typed into its cell (numbers, dates, percentages,
/// logical values; formulas stay text).
pub fn import_csv(bytes: &[u8], name: &str) -> Result<Workbook, CsvError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| CsvError::NotUtf8)?;
    let separator = detect_separator(text);
    let records = parse_records(text, separator);
    if records.len() > MAX_ROWS as usize
        || records.iter().any(|r| r.len() > MAX_COLS as usize)
        || records.iter().map(Vec::len).sum::<usize>() > MAX_CSV_CELLS
    {
        return Err(CsvError::TooLarge);
    }
    let mut builder = Workbook::builder();
    let mut cells = BTreeMap::new();
    for (row, record) in records.iter().enumerate() {
        for (col, field) in record.iter().enumerate() {
            let at = CellRef::new(row as u32, col as u32);
            let cell = match parse_input(field) {
                // Text such as `=1+1` in a CSV file is data, not a formula.
                Input::Formula(_) => Cell::value(crate::Value::Text(field.clone())),
                Input::Value(value) => Cell::value(value),
                Input::Formatted(value, code) => Cell {
                    content: CellContent::Value(value),
                    style: builder.style(CellStyle::default().with_format(code)),
                },
            };
            if !cell.is_blank() {
                cells.insert(at, cell);
            }
        }
    }
    let name = if name.is_empty() { "Sheet1" } else { name };
    builder.sheet(
        SheetProps {
            name: name.to_owned(),
            ..SheetProps::default()
        },
        cells,
    );
    Ok(builder.build())
}

/// Writes a sheet's shown values as CSV, comma separated with CRLF line
/// ends, from A1 to the last used cell. `None` if there is no such sheet.
pub fn export_csv(workbook: &Workbook, sheet: SheetId) -> Option<String> {
    let data = workbook.sheet(sheet)?;
    let mut out = String::new();
    let Some(used) = data.used_range() else {
        return Some(out);
    };
    for row in 0..=used.end.row {
        let mut fields = Vec::new();
        for col in 0..=used.end.col {
            fields.push(quote(&workbook.display(sheet, CellRef::new(row, col))));
        }
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    Some(out)
}

fn quote(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) || field.starts_with(' ') || field.ends_with(' ') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}
