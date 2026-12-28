//! A dedicated pivot output sheet has a formula at A1 inside Kernova and a
//! PivotTable, its cached results and typed cache records in Excel. Unknown
//! pivot tables, references, slicers and cache types stay in the source.
use crate::{
    XlsxError,
    vocab::{MAIN_NS, REL_NS},
};
use kernova_ooxml::{
    edit::Editor,
    tree::Elem,
    xml::{Element, Writer},
};
use kernova_sheet::{
    CellRange, CellRef, SheetId, Value, Workbook,
    analysis::{Aggregate, Pivot},
};
use std::collections::{BTreeMap, HashMap};

const TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const CACHE: &str = "pivotCacheDefinition";
const RECORDS: &str = "pivotCacheRecords";
const TABLE: &str = "pivotTable";
const MARK: &str = "KernovaPivot_";
const ORIGIN: CellRef = CellRef::new(0, 0);
const ORDER: &[&str] = &[
    "x:sheets",
    "x:functionGroups",
    "x:externalReferences",
    "x:definedNames",
    "x:calcPr",
    "x:oleSize",
    "x:customWorkbookViews",
    "x:pivotCaches",
    "x:smartTagPr",
    "x:smartTagTypes",
    "x:webPublishing",
    "x:fileRecoveryPr",
    "x:webPublishObjects",
    "x:extLst",
];
fn subtotal(a: Aggregate) -> &'static str {
    match a {
        Aggregate::Sum => "sum",
        Aggregate::Count => "count",
        Aggregate::Average => "average",
        Aggregate::Min => "min",
        Aggregate::Max => "max",
    }
}

#[derive(Default)]
struct Field {
    name: String,
    indices: HashMap<(&'static str, String), usize>,
    data: Vec<(&'static str, String)>,
}
impl Field {
    fn key(v: Value) -> (&'static str, String) {
        let kind = match v {
            Value::Bool(b) => return ("b", u8::from(b).to_string()),
            Value::Empty => "m",
            Value::Number(n) => return ("n", n.to_string()),
            Value::Text(_) => "s",
            Value::Error(_) => "e",
        };
        (kind, v.display())
    }
    fn index(&mut self, v: Value) -> usize {
        let key = Self::key(v);
        *self.indices.entry(key.clone()).or_insert_with(|| {
            self.data.push(key);
            self.data.len() - 1
        })
    }
    fn write(&self, w: &mut Writer) {
        w.open("cacheField", &[("name", &self.name), ("numFmtId", "0")]);
        let has = |tag: &str| self.data.iter().any(|(t, _)| *t == tag);
        let flag = |b| if b { "1" } else { "0" };
        let numbers = has("n");
        let strings = has("s") || has("b") || has("e");
        w.open(
            "sharedItems",
            &[
                ("count", &self.data.len().to_string()),
                ("containsString", flag(strings)),
                ("containsBlank", flag(has("m"))),
                ("containsNumber", flag(numbers)),
                ("containsMixedTypes", flag(strings && numbers)),
                ("containsSemiMixedTypes", flag(strings || has("m"))),
            ],
        );
        for (kind, text) in &self.data {
            if *kind == "m" {
                w.empty("m", &[])
            } else {
                w.empty(kind, &[("v", text)])
            }
        }
        w.close("sharedItems");
        w.close("cacheField");
    }
}
fn bounded(area: CellRange) -> bool {
    area.start.row < area.end.row
        && area.start.col <= area.end.col
        && area.end.row < 1048576
        && area.end.col < 16384
        && area.cols() <= 512
        && u64::from(area.rows()) * u64::from(area.cols()) <= 2_000_000
}
fn records(book: &Workbook, p: Pivot) -> Option<(Vec<Field>, String)> {
    let area = p.area;
    if !bounded(area) {
        return None;
    }
    let mut titles = std::collections::HashSet::new();
    let mut fields = vec![];
    for col in area.start.col..=area.end.col {
        let name = book.display(p.source, CellRef::new(area.start.row, col));
        if name.trim().is_empty()
            || name.chars().count() > 255
            || !titles.insert(name.to_lowercase())
        {
            return None;
        }
        fields.push(Field {
            name,
            ..Default::default()
        });
    }
    let mut left = 32usize * 1024 * 1024;
    let mut w = Writer::new();
    w.open(
        RECORDS,
        &[
            ("xmlns", MAIN_NS),
            ("count", &(area.rows() - 1).to_string()),
        ],
    );
    for row in area.start.row + 1..=area.end.row {
        w.open("r", &[]);
        for (i, field) in fields.iter_mut().enumerate() {
            let val = book.value(p.source, CellRef::new(row, area.start.col + i as u32));
            if let Value::Text(s) = &val {
                left = left.checked_sub(s.len())?;
            }
            let idx = field.index(val);
            w.empty("x", &[("v", &idx.to_string())]);
        }
        w.close("r");
    }
    w.close(RECORDS);
    Some((fields, w.finish()))
}
fn cache(name: &str, area: CellRange, fields: &[Field], id: &str) -> String {
    let mut w = Writer::new();
    w.open(
        CACHE,
        &[
            ("xmlns", MAIN_NS),
            ("xmlns:r", REL_NS),
            ("r:id", id),
            ("createdVersion", "6"),
            ("refreshedVersion", "6"),
            ("minRefreshableVersion", "3"),
            ("refreshOnLoad", "1"),
            ("recordCount", &(area.rows() - 1).to_string()),
        ],
    );
    w.open("cacheSource", &[("type", "worksheet")]);
    w.empty(
        "worksheetSource",
        &[("ref", &area.to_string()), ("sheet", name)],
    );
    w.close("cacheSource");
    w.open("cacheFields", &[("count", &fields.len().to_string())]);
    for field in fields {
        field.write(&mut w);
    }
    w.close("cacheFields");
    w.close(CACHE);
    w.finish()
}
fn table(p: Pivot, fields: &[Field], output: CellRange, id: u32) -> String {
    let mut w = Writer::new();
    let relative = |col: u32| (col - p.area.start.col).to_string();
    w.open(
        "pivotTableDefinition",
        &[
            ("xmlns", MAIN_NS),
            ("name", &format!("{MARK}{id}")),
            ("cacheId", &id.to_string()),
            ("dataCaption", "值"),
            ("createdVersion", "6"),
            ("updatedVersion", "6"),
            ("minRefreshableVersion", "3"),
            ("useAutoFormatting", "1"),
            ("compact", "0"),
            ("compactData", "0"),
            ("gridDropZones", "0"),
        ],
    );
    w.empty(
        "location",
        &[
            ("ref", &output.to_string()),
            ("firstHeaderRow", "1"),
            ("firstDataRow", "1"),
            ("firstDataCol", "1"),
        ],
    );
    w.open("pivotFields", &[("count", &fields.len().to_string())]);
    for (i, f) in fields.iter().enumerate() {
        let col = p.area.start.col + i as u32;
        let mut attrs = vec![("showAll", "0")];
        if p.value == col {
            attrs.push(("dataField", "1"));
        }
        if col == p.row || Some(col) == p.column {
            attrs.push(("axis", if col == p.row { "axisRow" } else { "axisCol" }));
            w.open("pivotField", &attrs);
            w.open("items", &[("count", &(f.data.len() + 1).to_string())]);
            for n in 0..f.data.len() {
                w.empty("item", &[("x", &n.to_string())]);
            }
            w.empty("item", &[("t", "default")]);
            w.close("items");
            w.close("pivotField");
        } else {
            w.empty("pivotField", &attrs);
        }
    }
    w.close("pivotFields");
    for (group, index) in [("rowFields", Some(p.row)), ("colFields", p.column)] {
        if let Some(index) = index {
            w.open(group, &[("count", "1")]);
            w.empty("field", &[("x", &relative(index))]);
            w.close(group);
        }
    }
    w.open("dataFields", &[("count", "1")]);
    let label = &fields[(p.value - p.area.start.col) as usize].name;
    w.empty(
        "dataField",
        &[
            ("name", &format!("{} · {label}", p.aggregate.name())),
            ("fld", &relative(p.value)),
            ("subtotal", subtotal(p.aggregate)),
        ],
    );
    w.close("dataFields");
    w.empty(
        "pivotTableStyleInfo",
        &[
            ("name", "PivotStyleLight16"),
            ("showRowHeaders", "1"),
            ("showColHeaders", "1"),
            ("showRowStripes", "0"),
            ("showColStripes", "0"),
            ("showLastColumn", "0"),
        ],
    );
    w.close("pivotTableDefinition");
    w.finish()
}

fn owned(table: &Element) -> bool {
    table.attr("name").is_some_and(|n| {
        n.strip_prefix(MARK)
            .and_then(|s| s.parse::<u32>().ok())
            .is_some()
    })
}

pub(crate) fn parse(
    t: &Element,
    source: &Element,
    sheets: &[String],
) -> Option<(Pivot, CellRange, String)> {
    if !owned(t) || t.child("x:pageFields").is_some() || t.child("x:filters").is_some() {
        return None;
    }
    let location = t
        .child("x:location")?
        .attr("ref")?
        .parse::<CellRange>()
        .ok()?;
    if location.start != ORIGIN || !bounded(location) {
        return None;
    }
    let src = source.child("x:cacheSource")?.child("x:worksheetSource")?;
    let area = src.attr("ref")?.parse::<CellRange>().ok()?;
    if !bounded(area) {
        return None;
    }
    let name = src.attr("sheet")?;
    let source = SheetId(sheets.iter().position(|n| n == name)? as u64 + 1);
    let col = |v: &str| {
        area.start
            .col
            .checked_add(v.parse::<u32>().ok()?)
            .filter(|n| *n <= area.end.col)
    };
    let axis = |group: &str| {
        let node = t.child(group)?;
        if node.elements().count() != 1 {
            return None;
        }
        col(node.child("x:field")?.attr("x")?)
    };
    let data = t.child("x:dataFields")?;
    if data.elements().count() != 1 {
        return None;
    }
    let f = data.child("x:dataField")?;
    let value = col(f.attr("fld")?)?;
    let aggregate = match f.attr("subtotal").unwrap_or("sum") {
        "sum" => Aggregate::Sum,
        "count" => Aggregate::Count,
        "average" => Aggregate::Average,
        "max" => Aggregate::Max,
        "min" => Aggregate::Min,
        _ => return None,
    };
    let p = Pivot {
        source,
        area,
        row: axis("x:rowFields")?,
        column: if t.child("x:colFields").is_some() {
            Some(axis("x:colFields")?)
        } else {
            None
        },
        value,
        aggregate,
    };
    Some((p, location, p.formula_for(name).ok()?))
}

fn add(editor: &mut Editor, like: &str, kind: &str, body: String) -> Result<String, XlsxError> {
    Ok(editor.add(like, &format!("{TYPE}.{kind}+xml"), body.into_bytes())?)
}

/// Replace only the cache and definition owned by this sheet. A foreign
/// cache may have other consumers (slicers, pivot charts or another PT).
pub(crate) fn write(editor: &mut Editor, book: &Workbook, main: &str) -> Result<(), XlsxError> {
    if !book.sheets().iter().any(|s| s.props().pivot.is_some()) {
        return Ok(());
    }
    let Some(mut tree) = editor.tree(main, &[])? else {
        return Ok(());
    };
    if tree.root.scope().strict() {
        return Ok(());
    }
    let relationships = editor.relationships(main)?;
    let mut paths = BTreeMap::new();
    if let Some(sheets) = tree.root.child("x:sheets") {
        for entry in sheets.children_named("x:sheet") {
            if let Some(rel) = relationships
                .iter()
                .find(|r| !r.external && Some(r.id.as_str()) == entry.attr("r:id"))
            {
                paths.insert(
                    entry.attr("name").unwrap_or("").to_owned(),
                    rel.target.clone(),
                );
            }
        }
    }
    let mut next = tree
        .root
        .child("x:pivotCaches")
        .into_iter()
        .flat_map(|c| c.elements())
        .filter_map(|e| e.attr("cacheId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let mut changed = false;
    for sheet in book.sheets() {
        let Some(p) = sheet.props().pivot else {
            continue;
        };
        let Some(part) = paths.get(sheet.name()) else {
            continue;
        };
        let mut old = None;
        let mut protected = false;
        for r in editor
            .relationships(part)?
            .into_iter()
            .filter(|r| r.kind.ends_with("/pivotTable") && !r.external)
        {
            if let Some(t) = editor.read_xml(&r.target)?
                && owned(&t)
                && let Some(id) = t.attr("cacheId").and_then(|v| v.parse::<u32>().ok())
            {
                old = Some((r.target, id));
            } else {
                protected = true;
            }
        }
        if protected {
            continue;
        }
        let Some(source) = book.sheet(p.source) else {
            continue;
        };
        let Some(output) = book.spill_at(sheet.id(), ORIGIN) else {
            continue;
        };
        if p.column == Some(p.row)
            || !bounded(output)
            || !bounded(p.area)
            || p.source == sheet.id()
            || !matches!(p.formula(book).ok().and_then(|text|kernova_sheet::normalize_formula(&text)),Some(expected) if sheet.cell(ORIGIN).and_then(|c|c.formula_text())==Some(expected.as_str()))
        {
            continue;
        }
        let Some((fields, rows)) = records(book, p) else {
            continue;
        };
        let (table_path, cache_path, records_path, id) = if let Some((table_path, id)) = old {
            let Some(cache_path) = editor.related(&table_path, "/pivotCacheDefinition")? else {
                continue;
            };
            let Some(records_path) = editor.related(&cache_path, "/pivotCacheRecords")? else {
                continue;
            };
            (table_path, cache_path, records_path, id)
        } else {
            let Some(id) = next.checked_add(1) else {
                continue;
            };
            next = id;
            let records_path = add(
                editor,
                "xl/pivotCache/pivotCacheRecords1.xml",
                RECORDS,
                String::new(),
            )?;
            let cache_path = add(
                editor,
                "xl/pivotCache/pivotCacheDefinition1.xml",
                CACHE,
                String::new(),
            )?;
            let table_path = add(
                editor,
                "xl/pivotTables/pivotTable1.xml",
                TABLE,
                String::new(),
            )?;
            let link = editor.relate(main, &format!("{REL_NS}/{CACHE}"), &cache_path, false)?;
            editor.relate(part, &format!("{REL_NS}/{TABLE}"), &table_path, false)?;
            editor.relate(
                &table_path,
                &format!("{REL_NS}/{CACHE}"),
                &cache_path,
                false,
            )?;
            let caches = tree.root.child_or_insert("x:pivotCaches", ORDER);
            caches.push(
                Elem::new(caches.scope(), "x:pivotCache")
                    .with("cacheId", id.to_string())
                    .with("r:id", link),
            );
            (table_path, cache_path, records_path, id)
        };
        let rel = editor.relate(
            &cache_path,
            &format!("{REL_NS}/{RECORDS}"),
            &records_path,
            false,
        )?;
        editor.put(&records_path, rows.into_bytes())?;
        editor.put(
            &cache_path,
            cache(source.name(), p.area, &fields, &rel).into_bytes(),
        )?;
        editor.put(&table_path, table(p, &fields, output, id).into_bytes())?;
        // Excel requires a PivotTable's displayed cells to contain values,
        // not a competing spill formula, even if the two agree today.
        if let Some(mut ws) = editor.tree(part, &[])?
            && let Some(c) = ws.root.at_mut(&["x:sheetData", "x:row", "x:c"])
            && c.attr("r") == Some("A1")
        {
            c.remove("x:f");
            c.remove_attr("cm");
            editor.put_tree(part, &ws)?;
        }
        changed = true;
    }
    if changed {
        editor.put_tree(main, &tree)?;
    }
    Ok(())
}

// A name prefix is not sufficient evidence of ownership. Keep the native
// table and its cells if today's result differs in any value or dimension.
pub(crate) fn restore(
    book: &mut Workbook,
    output: SheetId,
    p: Pivot,
    area: CellRange,
    formula: &str,
) -> Result<bool, XlsxError> {
    use kernova_sheet::Origin;
    if p.formula(book).ok().as_deref() != Some(formula)
        || book.spills(output).any(|r| r.intersects(&area))
    {
        return Ok(false);
    }
    let snapshot = |book: &Workbook| {
        book.filled_in(output, area)
            .filter(|(_, v)| !v.is_empty())
            .map(|(at, v)| (at, v.into_owned()))
            .collect::<BTreeMap<_, _>>()
    };
    let before = snapshot(book);
    if before.is_empty() {
        return Ok(false);
    }
    let Ok((_, edit)) = book.edit(Origin::User, |tx| {
        tx.clear_contents(output, area)?;
        tx.place_pivot(output, p)
    }) else {
        return Ok(false);
    };
    if book.spill_at(output, ORIGIN) == Some(area) && snapshot(book) == before {
        return Ok(true);
    }
    book.apply(&edit.inverted())
        .map_err(|e| XlsxError::Invalid(e.to_string()))?;
    Ok(false)
}
