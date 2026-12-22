//! Tables (套用表格格式): their range follows their cells, and each of
//! their columns has the name its heading shows.

use super::follow::Follow;
use super::sheet::{a1, follow_sort};
use kernova_ooxml::tree::Elem;
use kernova_sheet::{CellContent, CellRange, CellRef, Change, SheetId, Value};
use std::collections::HashMap;

const TABLE: &[&str] = &[
    "x:autoFilter",
    "x:sortState",
    "x:tableColumns",
    "x:tableStyleInfo",
    "x:extLst",
];

/// A column whose name formulas may use: the table, its old name, and the
/// new one, or `None` for a column that is gone.
pub(super) struct Renamed {
    table: String,
    old: String,
    new: Option<String>,
}

/// What became of a table.
pub(super) enum Outcome {
    /// It is on this sheet.
    Stays(SheetId),
    /// Its cells are gone, or too few are left to be one.
    Gone,
}

/// Follows a table from sheet `id`. `headings` gets the text that a cell
/// has to hold for the table's sake where the cell holds something else.
pub(super) fn follow_table(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    headings: &mut HashMap<(SheetId, CellRef), String>,
    renamed: &mut Vec<Renamed>,
) -> Outcome {
    let Some(was) = root.attr("ref").and_then(|r| r.parse::<CellRange>().ok()) else {
        return Outcome::Stays(id);
    };
    let count = |elem: &Elem, name: &str, usual: u32| {
        elem.attr(name)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(usual)
    };
    let mut header = count(root, "headerRowCount", 1) > 0;
    let mut totals = count(root, "totalsRowCount", 0) > 0;
    // Each column's place in the source, or `None` for a new one.
    let mut columns: Vec<Option<usize>> = (0..was.cols() as usize).map(Some).collect();
    let (mut sheet, mut range) = (id, was);
    for change in follow.trail() {
        if let Change::Shift {
            sheet: own,
            rows,
            at,
            count,
        } = change
            && *own == sheet
        {
            let end = at.saturating_add(count.unsigned_abs() as u32);
            if *rows && *count < 0 {
                let within = |row: u32| (*at..end).contains(&row);
                header &= !within(range.start.row);
                totals &= !within(range.end.row);
            }
            if !*rows {
                let first = range.start.col;
                if *count > 0 && *at > first && *at <= range.end.col {
                    let place = (*at - first) as usize;
                    columns.splice(place..place, vec![None; *count as usize]);
                } else if *count < 0 {
                    let mut col = first;
                    columns.retain(|_| {
                        col += 1;
                        !(*at..end).contains(&(col - 1))
                    });
                }
            }
        }
        match change.range(sheet, range) {
            Some(next) => (sheet, range) = next,
            None => return Outcome::Gone,
        }
    }
    let Some(now) = follow.now.sheet(sheet) else {
        return Outcome::Gone;
    };
    // At least one row for data besides the headings and the totals.
    if range.rows() < 1 + u32::from(header) + u32::from(totals)
        || columns.len() != range.cols() as usize
    {
        return Outcome::Gone;
    }
    if range != was {
        root.set_attr("ref", a1(range));
    }
    if !header && count(root, "headerRowCount", 1) > 0 {
        root.set_attr("headerRowCount", "0");
        root.remove("x:autoFilter");
    }
    if !totals && count(root, "totalsRowCount", 0) > 0 {
        root.remove_attr("totalsRowCount");
        root.set_attr("totalsRowShown", "0");
    }
    let table = root
        .attr("displayName")
        .or(root.attr("name"))
        .unwrap_or_default()
        .to_owned();
    // Its own filter covers the headings and the data.
    if let Some(filter) = root.child_mut("x:autoFilter") {
        let mut covers = range;
        covers.end.row -= u32::from(totals);
        if a1(covers) != filter.attr("ref").unwrap_or_default() {
            filter.set_attr("ref", a1(covers));
        }
        filter.items_mut().retain_mut(|item| {
            let Some(column) = item.as_elem_mut().filter(|e| e.is("x:filterColumn")) else {
                return true;
            };
            let Some(old) = column.attr("colId").and_then(|v| v.parse::<usize>().ok()) else {
                return true;
            };
            match columns.iter().position(|from| *from == Some(old)) {
                Some(place) if place != old => {
                    column.set_attr("colId", place.to_string());
                    true
                }
                place => place.is_some(),
            }
        });
        if let Some(sort) = filter.child_mut("x:sortState")
            && !follow_sort(sort, follow, id)
        {
            filter.remove("x:sortState");
        }
    }
    if let Some(sort) = root.child_mut("x:sortState")
        && !follow_sort(sort, follow, id)
    {
        root.remove("x:sortState");
    }

    let scope = root.scope().clone();
    let list = root.child_or_insert("x:tableColumns", TABLE);
    let before: Vec<Elem> = list.children_named("x:tableColumn").cloned().collect();
    if before.len() != was.cols() as usize {
        // Not a table Excel would open; leave it as it is.
        return Outcome::Stays(sheet);
    }
    let base = follow.base_sheet(id);
    let mut next = before
        .iter()
        .filter_map(|column| column.attr("id")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let mut names: Vec<String> = Vec::new();
    let mut after = Vec::new();
    for (place, from) in columns.iter().enumerate() {
        let at = CellRef::new(range.start.row, range.start.col + place as u32);
        let content = now.cell(at).map(|cell| &cell.content);
        let mut column = match from {
            Some(index) => before[*index].clone(),
            None => {
                next += 1;
                Elem::new(&scope, "x:tableColumn")
                    .with("id", next.to_string())
                    .with("name", "")
            }
        };
        let old = unescape(column.attr("name").unwrap_or_default());
        let was_content = from.and_then(|index| {
            base?
                .cell(CellRef::new(was.start.row, was.start.col + index as u32))
                .map(|cell| &cell.content)
        });
        // A heading nobody touched keeps the name it has, whatever the
        // two say.
        let kept = from.is_some() && (!header || content == was_content);
        let text = follow.now.display(sheet, at);
        let mut name = if kept { old.clone() } else { text.clone() };
        if !kept {
            if name.trim().is_empty() {
                name = format!("列{}", place + 1);
            }
            let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
            let taken = |name: &str| {
                names.iter().any(|known| same(known, name))
                    || columns.iter().skip(place + 1).flatten().any(|index| {
                        same(
                            &unescape(before[*index].attr("name").unwrap_or_default()),
                            name,
                        )
                    })
            };
            if taken(&name) {
                let stem = name.clone();
                name = (2..)
                    .map(|n| format!("{stem}{n}"))
                    .find(|name| !taken(name))
                    .expect("some number is free");
            }
            let is_text = matches!(
                content,
                Some(CellContent::Value(Value::Text(text))) if *text == name
            );
            if header && !is_text {
                headings.insert((sheet, at), name.clone());
            }
            if name != old {
                column.set_attr("name", escape(&name));
                if from.is_some() {
                    renamed.push(Renamed {
                        table: table.clone(),
                        old,
                        new: Some(name.clone()),
                    });
                }
            }
        }
        for formula in ["x:calculatedColumnFormula", "x:totalsRowFormula"] {
            if let Some(formula) = column.child_mut(formula) {
                let text = formula.text();
                formula.set_text(&follow.formula(&text, id));
            }
        }
        names.push(name);
        after.push(column);
    }
    for (index, column) in before.iter().enumerate() {
        if !columns.contains(&Some(index)) {
            renamed.push(Renamed {
                table: table.clone(),
                old: unescape(column.attr("name").unwrap_or_default()),
                new: None,
            });
        }
    }
    let same = columns
        .iter()
        .enumerate()
        .all(|(place, from)| *from == Some(place))
        && columns.len() == before.len();
    if same {
        let mut after = after.into_iter();
        for column in list.elements_mut().filter(|e| e.is("x:tableColumn")) {
            *column = after.next().expect("as many as before");
        }
    } else {
        list.remove("x:tableColumn");
        list.set_attr("count", after.len().to_string());
        for (index, column) in after.into_iter().enumerate() {
            list.items_mut().insert(index, column.into());
        }
    }
    Outcome::Stays(sheet)
}

/// Column names write a line end and the like as `_x000a_`.
fn unescape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find("_x") {
        let code = rest.get(at + 2..at + 6);
        let ch = code
            .filter(|_| rest[at..].as_bytes().get(6) == Some(&b'_'))
            .and_then(|code| u32::from_str_radix(code, 16).ok())
            .and_then(char::from_u32);
        out.push_str(&rest[..at]);
        match ch {
            Some(ch) => {
                out.push(ch);
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_control() {
            out.push_str(&format!("_x{:04x}_", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Gives formulas the new names of the columns they use:
/// `表1[[#This Row],[单价]]`. `None` if the formula uses none of them.
pub(super) fn rename_columns(text: &str, renamed: &[Renamed]) -> Option<String> {
    if renamed.is_empty() || !text.contains('[') {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\');
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            // Text, or a sheet's name.
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += 1;
            }
            i = (i + 1).min(chars.len());
            out.extend(&chars[start..i]);
            continue;
        }
        if !is_word(c) {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        out.push_str(&word);
        if chars.get(i) != Some(&'[') {
            continue;
        }
        // The brackets after the table's name.
        let open = i;
        let mut depth = 0usize;
        while i < chars.len() {
            match chars[i] {
                '\'' => i += 1,
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            i += 1;
            if depth == 0 {
                break;
            }
        }
        let inside: String = chars[open..i.min(chars.len())].iter().collect();
        let mut names = renamed
            .iter()
            .filter(|column| column.table.to_lowercase() == word.to_lowercase())
            .peekable();
        if names.peek().is_none() {
            out.push_str(&inside);
            continue;
        }
        // All at once, since one column may take the name another had.
        let mut rest = inside.as_str();
        let mut now = String::new();
        'text: while !rest.is_empty() {
            for column in names.clone() {
                let old = format!("[{}]", quote(&column.old));
                if rest
                    .get(..old.len())
                    .is_some_and(|start| start.to_lowercase() == old.to_lowercase())
                {
                    match &column.new {
                        Some(new) => now.push_str(&format!("[{}]", quote(new))),
                        None => now.push_str("[#REF!]"),
                    }
                    rest = &rest[old.len()..];
                    changed = true;
                    continue 'text;
                }
            }
            let ch = rest.chars().next().expect("not empty");
            now.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
        if now.contains("[#REF!]") {
            now = "[#REF!]".into();
        }
        out.push_str(&now);
    }
    changed.then_some(out)
}

/// A column's name inside brackets, the characters that mean something
/// there marked.
fn quote(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if matches!(ch, '[' | ']' | '#' | '\'' | '@') {
            out.push('\'');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_columns_in_formulas() {
        let renamed = [
            Renamed {
                table: "表1".into(),
                old: "单价".into(),
                new: Some("价[元]".into()),
            },
            Renamed {
                table: "表1".into(),
                old: "数量".into(),
                new: None,
            },
        ];
        let rename = |text: &str| rename_columns(text, &renamed);
        assert_eq!(
            rename("SUM(表1[单价])*表1[[#This Row],[单价]]&\"表1[单价]\"").as_deref(),
            Some("SUM(表1[价'[元']])*表1[[#This Row],[价'[元']]]&\"表1[单价]\"")
        );
        assert_eq!(rename("表2[单价]+表1[总价]"), None);
        assert_eq!(rename("SUM(表1[数量])").as_deref(), Some("SUM(表1[#REF!])"));
    }

    #[test]
    fn reads_names_with_line_ends() {
        assert_eq!(unescape("a_x000a_b_x_c_xyz"), "a\nb_x_c_xyz");
        assert_eq!(escape("a\nb"), "a_x000a_b");
    }
}
