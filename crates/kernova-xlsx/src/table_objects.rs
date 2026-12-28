//! Keep existing table parts (styles, filters, calculated columns) in the
//! package editor. Only add missing definitions for newly created tables.
use crate::{
    XlsxError,
    vocab::{MAIN_NS, REL_NS},
};
use kernova_ooxml::{
    edit::Editor,
    tree::Elem,
    xml::{Element, Writer},
};
use kernova_sheet::{Workbook, structured::Table};
use std::collections::{BTreeMap, HashSet};

pub(super) fn parse(xml: &Element) -> Option<Table> {
    if xml.attr("headerRowCount") == Some("0") {
        return None;
    }
    let t = Table {
        name: xml.attr("displayName").or_else(|| xml.attr("name"))?.into(),
        range: xml.attr("ref")?.parse().ok()?,
        columns: xml
            .child("x:tableColumns")?
            .children_named("x:tableColumn")
            .map(|c| Some(c.attr("name")?.to_string()))
            .collect::<Option<_>>()?,
        totals: xml.attr("totalsRowCount") == Some("1"),
    };
    t.valid().then_some(t)
}
fn definition(table: &Table, id: u32) -> String {
    let mut w = Writer::new();
    let area = table.range.to_string();
    let count = table.columns.len().to_string();
    w.open(
        "table",
        &[
            ("xmlns", MAIN_NS),
            ("id", &id.to_string()),
            ("name", &table.name),
            ("displayName", &table.name),
            ("ref", &area),
            ("totalsRowCount", if table.totals { "1" } else { "0" }),
            ("totalsRowShown", if table.totals { "1" } else { "0" }),
        ],
    );
    if !table.totals {
        w.empty("autoFilter", &[("ref", &area)]);
    }
    w.open("tableColumns", &[("count", &count)]);
    for (i, col) in table.columns.iter().enumerate() {
        w.empty(
            "tableColumn",
            &[("id", &(i + 1).to_string()), ("name", col)],
        );
    }
    w.close("tableColumns");
    w.empty(
        "tableStyleInfo",
        &[("name", "TableStyleMedium2"), ("showRowStripes", "1")],
    );
    w.close("table");
    w.finish()
}
pub(crate) fn write(editor: &mut Editor, book: &Workbook, main: &str) -> Result<(), XlsxError> {
    if book.sheets().iter().all(|s| s.props().tables.is_empty()) {
        return Ok(());
    }
    let Some(tree) = editor.tree(main, &[])? else {
        return Ok(());
    };
    if tree.root.scope().strict() {
        return Ok(());
    }
    let relationships = editor.relationships(main)?;
    let mut names = HashSet::new();
    let mut used = HashSet::new();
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
                for r in editor
                    .relationships(&rel.target)?
                    .iter()
                    .filter(|r| !r.external && r.kind.ends_with("/table"))
                {
                    if let Some(t) = editor.read_xml(&r.target)? {
                        if let Some(id) = t.attr("id").and_then(|s| s.parse::<u32>().ok()) {
                            used.insert(id);
                        }
                        if let Some(name) = t.attr("displayName").or_else(|| t.attr("name")) {
                            names.insert(name.to_lowercase());
                        }
                    }
                }
            }
        }
    }
    let mut next = 1;
    for sheet in book.sheets() {
        let Some(part) = paths.get(sheet.name()) else {
            continue;
        };
        let mut links = vec![];
        for t in &sheet.props().tables {
            if !t.valid() || !names.insert(t.name.to_lowercase()) {
                continue;
            }
            while !used.insert(next) {
                next += 1;
            }
            let path = editor.add(
                &format!("xl/tables/table{next}.xml"),
                "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
                definition(t, next).into_bytes(),
            )?;
            links.push(editor.relate(part, &format!("{REL_NS}/table"), &path, false)?);
        }
        if !links.is_empty()
            && let Some(mut ws) = editor.tree(part, &["x:sheetData"])?
        {
            let list = ws.root.child_or_insert(
                "x:tableParts",
                &[
                    "x:legacyDrawingHF",
                    "x:picture",
                    "x:oleObjects",
                    "x:controls",
                    "x:webPublishItems",
                    "x:tableParts",
                    "x:extLst",
                ],
            );
            for id in links {
                list.push(Elem::new(list.scope(), "x:tablePart").with("r:id", id));
            }
            let n = list.children_named("x:tablePart").count();
            list.set_attr("count", n.to_string());
            editor.put_tree(part, &ws)?;
        }
    }
    Ok(())
}
