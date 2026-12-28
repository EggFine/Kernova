//! Aggregate in the workbook instead of sending every row to the model.
use super::*;
use kernova_chart::ChartKind;
use kernova_sheet::{Anchor, Corner, Object, ObjectKind, column_name};

pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "analyze_range",
        title: "Analyze a range",
        description: "Calculate per-column numeric summaries from the current values. Returns counts of numbers, blanks and errors, sum, mean, minimum, maximum and sample standard deviation. Non-numeric cells are excluded from numeric calculations. Set header when the first row holds labels.",
        properties: || json!({"range":range_input("Data to summarize, up to 256 columns."),"sheet":sheet_input(),"header":{"type":"boolean"}}),
        required: &["range", "header"],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(analyze),
    },
    Tool {
        name: "create_chart",
        title: "Insert a linked chart",
        description: "Create an editable chart from an existing rectangular range, with series linked to the cells. Specify the top-left anchor in the same sheet in an unused area. Prefer a line for trends, a column or bar for comparisons, and a pie only for one nonnegative series.",
        properties: || json!({"range":range_input("Data including labels, e.g. A1:C13."),"sheet":sheet_input(),"anchor":{"type":"string","description":"One empty cell such as E2."},"kind":{"type":"string","enum":["column","bar","line","pie","area"]}}),
        required: &["range", "kind", "anchor"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(chart),
    },
];
#[derive(Clone, Copy, Default)]
struct Stats {
    used: u64,
    n: u64,
    errors: u64,
    sum: f64,
    mean: f64,
    m2: f64,
    lo: f64,
    hi: f64,
}
impl Stats {
    fn push(&mut self, v: &CellValue) {
        if v.is_empty() {
            return;
        }
        self.used += 1;
        self.errors += u64::from(matches!(v, CellValue::Error(_)));
        if let CellValue::Number(x) = *v {
            self.n += 1;
            self.sum += x;
            let d = x - self.mean;
            self.mean += d / self.n as f64;
            self.m2 += d * (x - self.mean);
            self.lo = if self.n == 1 { x } else { self.lo.min(x) };
            self.hi = if self.n == 1 { x } else { self.hi.max(x) };
        }
    }
}
fn analyze(args: &Args, open: &OpenWorkbook) -> Result<Value, ToolError> {
    let (s, area) = range_of(args, open, "sheet", "range")?;
    let header = args
        .bool("header")?
        .ok_or_else(|| ToolError::new("Specify whether the first row contains labels."))?;
    if area.cols() > 256 || area.rows() <= u32::from(header) {
        return Err(ToolError::new("Select data rows and at most 256 columns."));
    }
    let mut data = area;
    data.start.row += u32::from(header);
    let mut cols = vec![Stats::default(); data.cols() as usize];
    for (at, v) in open.content.filled_in(s.id(), data) {
        cols[(at.col - data.start.col) as usize].push(&v);
    }
    let report=cols.into_iter().enumerate().map(|(i,c)|{
        let col=data.start.col+i as u32;
        let label=header.then(||short(&open.content.display(s.id(),CellRef::new(area.start.row,col))));
        let present=|x:f64|(c.n!=0&&x.is_finite()).then_some(x);
        let deviation=(c.n>1).then(||(c.m2/(c.n-1) as f64).sqrt());
        json!({"column":column_name(col),"label":label,"numbers":c.n,"errors":c.errors,"blank":u64::from(data.rows())-c.used,"sum":present(c.sum),"mean":present(c.mean),"min":present(c.lo),"max":present(c.hi),"sample_stddev":deviation})
    }).collect::<Vec<_>>();
    Ok(json!({"sheet":s.name(),"range":area.to_string(),"columns":report}))
}
fn chart(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (s, area) = range_of(args, open, "sheet", "range")?;
    let area = workable(open.content, s, area)?;
    let id = s.id();
    let anchor = args
        .required_str("anchor")?
        .parse::<CellRef>()
        .map_err(|_| ToolError::new("Specify one anchor cell."))?;
    if !anchor.is_valid()
        || area.contains(anchor)
        || shows(open.content, s, anchor)
        || covered_by(s, anchor).is_some()
    {
        return Err(ToolError::new(
            "Choose an empty cell outside the data for anchor.",
        ));
    }
    let kind = args.required_str("kind")?;
    let draw = match kind {
        "line" => ChartKind::LineMarkers,
        "column" => ChartKind::ColumnClustered,
        "bar" => ChartKind::BarClustered,
        "pie" => ChartKind::Pie,
        "area" => ChartKind::Area,
        _ => return Err(ToolError::new("Unknown chart kind.")),
    };
    let chart=open.content.chart_range(id,area,draw).and_then(|data|open.content.new_chart(&data,draw,9.)).ok_or_else(||ToolError::new("The selected cells cannot form that chart. Read the data and choose a smaller range with numeric values."))?;
    let bound = Anchor::Cell {
        from: Corner {
            cell: anchor,
            ..Default::default()
        },
        width: 5_080_000,
        height: 3_048_000,
    };
    let top_left = s.frame_of(&bound);
    let end = Corner {
        cell: CellRef::new(MAX_ROWS - 1, MAX_COLS - 1),
        ..Default::default()
    };
    let (right, bottom) = s.place_of(&end);
    if top_left.x + top_left.width > right || top_left.y + top_left.height > bottom {
        return Err(ToolError::new(
            "The chart would extend past the edge of the sheet.",
        ));
    }
    let object = Object::new("", bound, ObjectKind::Chart(Box::new(chart)));
    plan(
        open,
        move |tx| tx.add_object(id, object.clone()).map(|_| ()),
        |_| json!({"sheet":s.name(),"range":area.to_string(),"kind":kind,"anchor":anchor.to_string()}),
    )
}
