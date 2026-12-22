//! Charts: the cells they are drawn from, and the values they keep of
//! them.

use super::follow::Follow;
use kernova_ooxml::tree::Elem;
use kernova_sheet::{CellRange, CellRef, SheetId, Value, Workbook};

const REFERENCE: &[&str] = &[
    "c:f",
    "c:numCache",
    "c:strCache",
    "c:multiLvlStrCache",
    "c:extLst",
];

/// The most values one series is worth keeping.
const MAX_POINTS: u64 = 100_000;

/// Brings a chart part up to date. `own` is the sheet the chart is on.
pub(super) fn follow_chart(root: &mut Elem, follow: &Follow<'_>, own: SheetId) {
    root.walk_mut(&mut |elem| match elem.name() {
        "c:numRef" | "c:strRef" | "c:multiLvlStrRef" => series(elem, follow, own),
        // The charts that came with Excel 2016.
        "cx:strDim" | "cx:numDim" => dimension(elem, follow, own),
        "cx:txData" | "cx:tx" => {
            if let Some(source) = elem.child_mut("cx:f") {
                let text = source.text();
                source.set_text(&follow.formula(&text, own));
            }
        }
        _ => {}
    });
}

/// Values as a chart keeps them: the cells it draws, in order.
type Points = Vec<(Value, String, String)>;

/// The cells of a reference that are not hidden, or `None` if there are
/// too many. A block of cells gives its rows (or columns, if it is wider
/// than tall) as levels.
fn levels(book: &Workbook, ranges: &[(SheetId, CellRange)], several: bool) -> Option<Vec<Points>> {
    let total: u64 = ranges.iter().map(|(_, range)| range.len()).sum();
    if total > MAX_POINTS {
        return None;
    }
    let mut levels: Vec<Points> = Vec::new();
    for (id, range) in ranges {
        let Some(sheet) = book.sheet(*id) else {
            continue;
        };
        let shown = |at: CellRef| {
            sheet.row_height(at.row) > 0.0
                && sheet.props().columns.get(&at.col).copied() != Some(0.0)
        };
        let point = |at: CellRef| {
            let code = book.cell_style(*id, at).format_code().to_owned();
            (book.value(*id, at), book.display(*id, at), code)
        };
        if !several {
            if levels.is_empty() {
                levels.push(Vec::new());
            }
            levels[0].extend(range.iter().filter(|at| shown(*at)).map(point));
            continue;
        }
        let tall = range.rows() >= range.cols();
        let across = if tall { range.cols() } else { range.rows() };
        let along = if tall { range.rows() } else { range.cols() };
        for level in 0..across {
            let points = (0..along)
                .map(|i| {
                    let (row, col) = if tall { (i, level) } else { (level, i) };
                    CellRef::new(range.start.row + row, range.start.col + col)
                })
                .filter(|at| shown(*at))
                .map(point)
                .collect();
            levels.push(points);
        }
    }
    Some(levels)
}

/// The cells a formula of the source names, there and now, with its text.
struct Source {
    text: String,
    was: Option<Vec<Points>>,
    now: Option<Vec<Points>>,
}

fn source(text: &str, follow: &Follow<'_>, own: SheetId, several: bool) -> Source {
    let before = follow.read(text);
    let after = follow.template(text, own);
    let base = &follow.base.workbook;
    // The source's sheets have other ids than the workbook's.
    let was = before.is_plain().then(|| {
        let ranges: Vec<(SheetId, CellRange)> = before
            .ranges(own)
            .into_iter()
            .filter_map(|(id, range)| {
                let index = follow.ids().iter().position(|known| *known == id)?;
                Some((base.sheets()[index].id(), range))
            })
            .collect();
        levels(base, &ranges, several)
    });
    let now = after
        .is_plain()
        .then(|| levels(follow.now, &after.ranges(own), several));
    Source {
        text: follow.write(&after),
        was: was.flatten(),
        now: now.flatten(),
    }
}

fn number_of(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(crate::export::number(*n)),
        Value::Bool(b) => Some(if *b { "1" } else { "0" }.to_owned()),
        Value::Error(error) => Some(crate::export::error_text(*error).to_owned()),
        Value::Text(_) | Value::Empty => None,
    }
}

fn series(elem: &mut Elem, follow: &Follow<'_>, own: SheetId) {
    let several = elem.is("c:multiLvlStrRef");
    let Some(formula) = elem.child("c:f").map(Elem::text) else {
        return;
    };
    let source = source(&formula, follow, own, several);
    if source.text != formula
        && let Some(f) = elem.child_mut("c:f")
    {
        f.set_text(&source.text);
    }
    // The values the file has are Excel's own; they are only written again
    // when what they were made from has changed.
    if source.was == source.now {
        return;
    }
    let Some(now) = source.now else {
        return;
    };
    let scope = elem.scope().clone();
    let pt = |index: usize, value: String, format: Option<&str>| {
        let mut pt = Elem::new(&scope, "c:pt").with("idx", index.to_string());
        if let Some(format) = format {
            pt.set_attr("formatCode", format);
        }
        let mut v = Elem::new(&scope, "c:v");
        v.set_text(&value);
        pt.holding(v)
    };
    let count = |n: usize| Elem::new(&scope, "c:ptCount").with("val", n.to_string());
    let empty = Vec::new();
    let first = now.first().unwrap_or(&empty);
    let cache = match elem.name() {
        "c:numRef" => {
            let mut cache = Elem::new(&scope, "c:numCache");
            let general = elem
                .at(&["c:numCache", "c:formatCode"])
                .map(Elem::text)
                .or_else(|| first.first().map(|(_, _, code)| code.clone()))
                .unwrap_or_else(|| "General".into());
            let mut code = Elem::new(&scope, "c:formatCode");
            code.set_text(&general);
            cache.push(code);
            cache.push(count(first.len()));
            for (index, (value, _, format)) in first.iter().enumerate() {
                if let Some(value) = number_of(value) {
                    let own = (*format != general).then_some(format.as_str());
                    cache.push(pt(index, value, own));
                }
            }
            cache
        }
        "c:strRef" => {
            let mut cache = Elem::new(&scope, "c:strCache").holding(count(first.len()));
            for (index, (value, shown, _)) in first.iter().enumerate() {
                if *value != Value::Empty {
                    cache.push(pt(index, shown.clone(), None));
                }
            }
            cache
        }
        _ => {
            let longest = now.iter().map(Vec::len).max().unwrap_or(0);
            let mut cache = Elem::new(&scope, "c:multiLvlStrCache").holding(count(longest));
            // The one nearest the axis, which is the last, comes first.
            for level in now.iter().rev() {
                let mut lvl = Elem::new(&scope, "c:lvl");
                for (index, (value, shown, _)) in level.iter().enumerate() {
                    if *value != Value::Empty {
                        lvl.push(pt(index, shown.clone(), None));
                    }
                }
                cache.push(lvl);
            }
            cache
        }
    };
    elem.put(cache, REFERENCE);
}

fn dimension(elem: &mut Elem, follow: &Follow<'_>, own: SheetId) {
    let Some(formula) = elem.child("cx:f").map(Elem::text) else {
        return;
    };
    let numbers = elem.is("cx:numDim");
    let source = source(&formula, follow, own, !numbers);
    if source.text != formula
        && let Some(f) = elem.child_mut("cx:f")
    {
        f.set_text(&source.text);
    }
    if source.was == source.now {
        return;
    }
    let Some(now) = source.now else {
        return;
    };
    if elem.child("cx:lvl").is_none() {
        return;
    }
    let scope = elem.scope().clone();
    let format = elem
        .child("cx:lvl")
        .and_then(|lvl| lvl.attr("formatCode"))
        .map(str::to_owned);
    elem.remove("cx:lvl");
    for level in now.iter().rev() {
        let mut lvl = Elem::new(&scope, "cx:lvl").with("ptCount", level.len().to_string());
        if numbers {
            lvl.set_attr("formatCode", format.as_deref().unwrap_or("General"));
        }
        for (index, (value, shown, _)) in level.iter().enumerate() {
            let text = if numbers {
                number_of(value)
            } else {
                (*value != Value::Empty).then(|| shown.clone())
            };
            if let Some(text) = text {
                let mut pt = Elem::new(&scope, "cx:pt").with("idx", index.to_string());
                pt.set_text(&text);
                lvl.push(pt);
            }
        }
        elem.push(lvl);
    }
}
