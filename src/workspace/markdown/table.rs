//! Local GFM table edits. Scan escaped delimiters and matching backtick
//! runs before deciding which pipes separate cells.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Next,
    Previous,
    Row,
    DropRow,
    Column,
    DropColumn,
    Left,
    Center,
    Right,
}

pub(super) const COMMANDS: &[(Op, &str)] = &[
    (Op::Row, "下方插入行"),
    (Op::DropRow, "删除当前行"),
    (Op::Column, "右侧插入列"),
    (Op::DropColumn, "删除当前列"),
    (Op::Left, "列左对齐"),
    (Op::Center, "列居中"),
    (Op::Right, "列右对齐"),
];

fn cells(line: &str) -> Option<Vec<Range<usize>>> {
    let mut pipes = vec![];
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 2;
                continue;
            }
            b'`' => {
                let ticks = |i: usize| bytes[i..].iter().take_while(|&&c| c == b'`').count();
                let n = ticks(i);
                i += n;
                let mut j = i;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let count = ticks(j);
                        j += count;
                        if n == count {
                            i = j;
                            break;
                        }
                    } else {
                        j += 1;
                    }
                }
                continue;
            }
            b'|' => pipes.push(i),
            _ => (),
        }
        i += 1;
    }
    let first = *pipes.first()?;
    let mut start = 0;
    let mut result = Vec::new();
    for i in pipes {
        if i != first || !line[..i].trim().is_empty() {
            result.push(start..i);
        }
        start = i + 1;
    }
    if !line[start..].trim().is_empty() {
        result.push(start..line.len());
    }
    (!result.is_empty()).then_some(result)
}

fn alignment(line: &str, cols: &[Range<usize>]) -> bool {
    cols.iter().all(|r| {
        let s = line[r.clone()].trim();
        let s = s.strip_prefix(':').unwrap_or(s);
        let s = s.strip_suffix(':').unwrap_or(s);
        !s.is_empty() && s.bytes().all(|b| b == b'-')
    })
}

#[derive(Debug)]
struct Row {
    start: usize,
    line: String,
    cols: Vec<Range<usize>>,
}

impl Row {
    fn read(text: &input::Rope, row: usize) -> Option<Self> {
        if row >= text.lines_len() {
            return None;
        }
        let line = text.slice_line(row).to_string();
        let cols = cells(&line)?;
        Some(Self {
            start: text.line_start_offset(row),
            line,
            cols,
        })
    }
    fn cell(&self, col: usize) -> Range<usize> {
        let r = self.cols[col].clone();
        let raw = &self.line[r.clone()];
        let start = self.start + r.start + raw.len() - raw.trim_start().len();
        start..start + raw.trim().len()
    }
    fn end(&self) -> usize {
        self.start + self.line.len()
    }
}

struct Table {
    rows: Vec<Row>,
    row: usize,
    col: usize,
}

impl Table {
    fn read(text: &input::Rope, cursor: usize) -> Option<Self> {
        let row = text.offset_to_point(cursor).row;
        let current = Row::read(text, row)?;
        let col = current
            .cols
            .iter()
            .position(|r| cursor <= current.start + r.end)
            .unwrap_or(current.cols.len() - 1);
        let n = current.cols.len();
        let mut sep = row + 1;
        while sep > 0 {
            if let Some(r) = Row::read(text, sep)
                && alignment(&r.line, &r.cols)
            {
                break;
            }
            if sep <= row && Row::read(text, sep).is_none() {
                return None;
            }
            sep -= 1;
        }
        let header = sep.checked_sub(1)?;
        let mut rows = Vec::new();
        while let Some(r) = Row::read(text, header + rows.len()) {
            if r.cols.len() != n {
                break;
            }
            rows.push(r);
        }
        (rows.len() >= 2 && header + rows.len() > row).then(|| Self {
            rows,
            row: row - header,
            col,
        })
    }

    fn apply(&self, op: Op) -> Option<Change> {
        let current = &self.rows[self.row];
        let n = current.cols.len();
        let col = self.col;
        let blank = || format!("|{}", "   |".repeat(n));
        let add_row = |i: usize, col: usize| {
            let at = self.rows[i.max(1)].end();
            let caret = at + 1 + col * 4 + 4;
            Change {
                at: at..at,
                value: format!("\n{}", blank()),
                select: caret..caret,
            }
        };
        match op {
            Op::Next | Op::Previous => None,
            Op::Row => Some(add_row(self.row, col)),
            Op::DropRow if self.row >= 2 => {
                let start = current.start - 1;
                let target = if self.row == 2 { 0 } else { self.row - 1 };
                Some(Change {
                    at: start..current.end(),
                    value: String::new(),
                    select: self.rows[target].cell(col),
                })
            }
            Op::DropRow => None,
            Op::Left | Op::Center | Op::Right => {
                let at = self.rows[1].cell(col);
                let code = match op {
                    Op::Left => ":---",
                    Op::Right => "---:",
                    _ => ":---:",
                };
                let delta = code.len() as isize - at.len() as isize;
                let mut selected = current.cell(col);
                if self.row > 1 {
                    selected = selected.start.saturating_add_signed(delta)
                        ..selected.end.saturating_add_signed(delta);
                } else if self.row == 1 {
                    selected = at.start..at.start + code.len();
                }
                Some(Change {
                    at,
                    value: code.into(),
                    select: selected,
                })
            }
            Op::DropColumn if n == 1 => None,
            Op::Column | Op::DropColumn => {
                let start = self.rows[0].start;
                let end = self.rows.last()?.end();
                let mut value = String::new();
                let mut select = start..start;
                for (i, r) in self.rows.iter().enumerate() {
                    if i > 0 {
                        value.push('\n');
                    }
                    let mut line = r.line.clone();
                    let range = r.cols[col].clone();
                    let next = if op == Op::Column {
                        line.insert_str(range.end, if i == 1 { "| --- " } else { "|   " });
                        col + 1
                    } else {
                        let cut = if col + 1 < n {
                            range.start..range.end + 1
                        } else {
                            range.start - 1..range.end
                        };
                        line.replace_range(cut, "");
                        col.min(n - 2)
                    };
                    if i == self.row {
                        let row = Row {
                            start: start + value.len(),
                            cols: cells(&line)?,
                            line: line.clone(),
                        };
                        select = row.cell(next);
                    }
                    value.push_str(&line);
                }
                Some(Change {
                    at: start..end,
                    value,
                    select,
                })
            }
        }
    }

    fn travel(&self, back: bool) -> Option<Range<usize>> {
        let n = self.rows[0].cols.len();
        let index = self.row.saturating_sub(1) * n + self.col;
        let new = if back {
            index.saturating_sub(1)
        } else {
            index + 1
        };
        let row = if new < n { 0 } else { new / n + 1 };
        Some(self.rows.get(row)?.cell(new % n))
    }
}

impl Markdown {
    pub(super) fn table_op(&self, op: Op, w: &mut Window, cx: &mut App) -> bool {
        let e = self.input.read(cx);
        if e.is_composing() || self.writer.composing.is_some() || self.mode(w) == Mode::Preview {
            return false;
        }
        let Some(table) = Table::read(e.text(), e.cursor()) else {
            return false;
        };
        if self.literal(table.rows[0].start, cx) {
            return false;
        }
        if matches!(op, Op::Previous | Op::Next) {
            if let Some(at) = table.travel(op == Op::Previous) {
                self.select(at.start, at.end, cx);
            } else if let Some(mut edit) = table.apply(Op::Row) {
                let start = edit.at.start + 5;
                edit.select = start..start;
                self.replace(edit, w, cx);
            }
        } else if let Some(edit) = table.apply(op) {
            self.replace(edit, w, cx);
        }
        self.focus(w, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Op, Table, input};
    use gpui_kit::component::input::RopeExt as _;
    const EXAMPLE: &str =
        "| 名称 | 表达式 | 结果 |\n| :--- | --- | ---: |\n| a\\|b | ``x|y`` | 42 |";
    #[test]
    fn table_cursor_and_structural_edits_keep_escaped_cells() {
        let mut text = input::Rope::from(EXAMPLE);
        let table = Table::read(&text, EXAMPLE.find("x|y").unwrap()).unwrap();
        assert_eq!((table.row, table.col), (2, 1));
        assert_eq!(text.slice(table.travel(false).unwrap()).to_string(), "42");
        let edit = table.apply(Op::Center).unwrap();
        text.replace(edit.at, &edit.value);
        assert!(text.to_string().contains("| :---: |"));
        let table = Table::read(&text, edit.select.start).unwrap();
        let add = table.apply(Op::Column).unwrap();
        text.replace(add.at, &add.value);
        let drop = Table::read(&text, add.select.start)
            .unwrap()
            .apply(Op::DropColumn)
            .unwrap();
        text.replace(drop.at, &drop.value);
        assert_eq!(text.to_string(), EXAMPLE.replace("| --- |", "| :---: |"));
        let add = table.apply(Op::Row).unwrap();
        text.replace(add.at, &add.value);
        let remove = Table::read(&text, add.select.start)
            .unwrap()
            .apply(Op::DropRow)
            .unwrap();
        text.replace(remove.at, &remove.value);
        assert!(text.to_string().ends_with("a\\|b | ``x|y`` | 42 |"));
    }
    #[test]
    fn no_outer_pipes_and_no_table_in_prose() {
        let text = input::Rope::from("A | B\n--- | ---\n1 | 2");
        let table = Table::read(&text, 0).unwrap();
        assert_eq!(text.slice(table.travel(false).unwrap()).to_string(), "B");
        assert!(Table::read(&input::Rope::from("or | pipe\nplain"), 0).is_none());
    }
}
