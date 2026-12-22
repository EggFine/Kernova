//! Every formula of `tests/excel-answers/`, checked against its answer; see
//! the notes there for how they are written.

use kernova_sheet::formula::{Expr, fix_clock, parse};
use kernova_sheet::{CellRange, CellRef, Origin, SheetId, Value, Workbook};
use std::path::{Path, PathBuf};

/// 2026-12-22 15:30:00, for NOW and TODAY.
const NOW: f64 = 46378.0 + 15.5 / 24.0;

struct Case {
    place: String,
    /// Not known for sure: a wrong answer is only counted.
    open: bool,
    cells: Vec<(String, String)>,
    formula: String,
    answer: String,
    source: String,
}

fn cases() -> Vec<Case> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/excel-answers");
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "tsv"))
        .collect();
    files.sort();
    let mut cases = Vec::new();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let place = format!("{name}:{}", i + 1);
            let (open, line) = match line.strip_prefix('?') {
                Some(rest) => (true, rest.trim_start()),
                None => (false, line),
            };
            let parts: Vec<&str> = line.split('\t').collect();
            assert_eq!(parts.len(), 4, "{place}: four columns are needed: {line}");
            let cells = parts[0]
                .split(" | ")
                .filter(|cell| !matches!(cell.trim(), "" | "-"))
                .map(|cell| {
                    // `A1:5`, or `A1:B2:{…}` for a block.
                    let at = match cell.find(":{") {
                        Some(at)
                            if cell[..at].contains(':')
                                || cell[at..].contains(',')
                                || cell[at..].contains(';') =>
                        {
                            at
                        }
                        _ => cell.find(':').unwrap_or_else(|| panic!("{place}: {cell}")),
                    };
                    (cell[..at].trim().to_owned(), cell[at + 1..].to_owned())
                })
                .collect();
            cases.push(Case {
                place,
                open,
                cells,
                formula: parts[1].trim().to_owned(),
                answer: parts[2].trim().to_owned(),
                source: parts[3].trim().to_owned(),
            });
        }
    }
    cases
}

fn workbook(case: &Case) -> (Workbook, SheetId) {
    let mut workbook = Workbook::new();
    let sheet = workbook.sheets()[0].id();
    workbook
        .edit(Origin::User, |tx| {
            for (at, input) in &case.cells {
                if input.starts_with('{') {
                    let range: CellRange = at.parse().unwrap();
                    let Ok(Expr::Array(rows)) = parse(input) else {
                        panic!("{}: {input}", case.place);
                    };
                    for (r, row) in rows.into_iter().enumerate() {
                        for (c, value) in row.into_iter().enumerate() {
                            let at = CellRef::new(
                                range.start.row + r as u32,
                                range.start.col + c as u32,
                            );
                            tx.set_value(sheet, at, value)?;
                        }
                    }
                } else {
                    let at: CellRef = at.parse().unwrap();
                    tx.set_input(sheet, at, input)?;
                }
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{}: {error}", case.place));
    (workbook, sheet)
}

fn answer(case: &Case) -> Vec<Vec<Value>> {
    let (workbook, sheet) = workbook(case);
    let at = "Z100".parse().unwrap();
    workbook
        .evaluate(sheet, at, &case.formula)
        .unwrap_or_else(|| vec![vec![Value::Text("（不能计算）".into())]])
}

/// Whether a number is the answer, to 12 digits or to those the answer has
/// after `~`.
fn close(given: f64, answer: &str) -> bool {
    let (about, text) = match answer.strip_prefix('~') {
        Some(rest) => (true, rest),
        None => (false, answer),
    };
    let Ok(wanted) = text.parse::<f64>() else {
        return false;
    };
    let allowed = if about {
        let mantissa = text.split(['e', 'E']).next().unwrap_or(text);
        let exponent: i32 = text
            .split_once(['e', 'E'])
            .map_or(0, |(_, e)| e.parse().unwrap());
        let places = mantissa.split_once('.').map_or(0, |(_, d)| d.len()) as i32;
        0.51 * 10f64.powi(exponent - places)
    } else if wanted == 0.0 {
        1e-13
    } else {
        wanted.abs() * 5e-13
    };
    (given - wanted).abs() <= allowed
}

fn matches(value: &Value, answer: &str) -> bool {
    match value {
        Value::Number(n) => close(*n, answer),
        Value::Text(text) => {
            answer.len() >= 2
                && answer.starts_with('"')
                && answer.ends_with('"')
                && answer[1..answer.len() - 1].replace("\"\"", "\"") == *text
        }
        other => other.display() == answer,
    }
}

/// The parts of `{1,2;3,4}` as they are written.
fn grid(answer: &str) -> Vec<Vec<String>> {
    let Some(inner) = answer.strip_prefix('{').and_then(|a| a.strip_suffix('}')) else {
        return vec![vec![answer.to_owned()]];
    };
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    for c in inner.chars() {
        match c {
            ',' if !quoted => rows.last_mut().unwrap().push(String::new()),
            ';' if !quoted => rows.push(vec![String::new()]),
            c => {
                quoted ^= c == '"';
                rows.last_mut().unwrap().last_mut().unwrap().push(c);
            }
        }
    }
    rows
}

fn right(case: &Case) -> Result<(), String> {
    let given = answer(case);
    let wanted = grid(&case.answer);
    let same = given.len() == wanted.len()
        && given.iter().zip(&wanted).all(|(given, wanted)| {
            given.len() == wanted.len()
                && given
                    .iter()
                    .zip(wanted)
                    .all(|(value, answer)| matches(value, answer.trim()))
        });
    if same { Ok(()) } else { Err(show(&given)) }
}

fn show(values: &[Vec<Value>]) -> String {
    let one = |value: &Value| match value {
        Value::Number(n) => format!("{n}"),
        Value::Text(text) => format!("\"{}\"", text.replace('"', "\"\"")),
        other => other.display(),
    };
    if let [row] = values
        && let [value] = &row[..]
    {
        return one(value);
    }
    let rows: Vec<String> = values
        .iter()
        .map(|row| row.iter().map(one).collect::<Vec<_>>().join(","))
        .collect();
    format!("{{{}}}", rows.join(";"))
}

#[test]
fn formulas_give_excels_answers() {
    fix_clock(Some(NOW));
    let cases = cases();
    let mut wrong = Vec::new();
    let mut open = 0;
    for case in &cases {
        if let Err(given) = right(case) {
            if case.open {
                open += 1;
                continue;
            }
            wrong.push(format!(
                "{}: ={}\n    gives  {given}\n    should {} ({})",
                case.place, case.formula, case.answer, case.source
            ));
        }
    }
    println!(
        "{} formulas, {open} of the open ones answered otherwise",
        cases.len()
    );
    assert!(
        wrong.is_empty(),
        "{} of {} are wrong:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

/// Writes every case with Kernova's answer as JSON lines to the path in
/// `KERNOVA_ANSWERS`, for the scripts in `tools/excel-answers`.
#[test]
#[ignore = "writes a file for tools/excel-answers"]
fn write_cases() {
    fix_clock(Some(NOW));
    let path = std::env::var("KERNOVA_ANSWERS").expect("KERNOVA_ANSWERS names the file to write");
    let file_text = |formula: &str| {
        parse(formula).map_or_else(|_| formula.to_owned(), |expr| expr.to_file_text())
    };
    let lines: Vec<String> = cases()
        .iter()
        .map(|case| {
            let cells: Vec<serde_json::Value> = case
                .cells
                .iter()
                .map(|(at, input)| {
                    let input = match input.strip_prefix('=') {
                        Some(formula) => format!("={}", file_text(formula)),
                        None => input.clone(),
                    };
                    serde_json::json!([at, input])
                })
                .collect();
            serde_json::json!({
                "place": case.place,
                "open": case.open,
                "cells": cells,
                "formula": case.formula,
                "file_formula": file_text(&case.formula),
                "answer": case.answer,
                "source": case.source,
                "kernova": show(&answer(case)),
            })
            .to_string()
        })
        .collect();
    std::fs::write(path, lines.join("\n")).unwrap();
}
