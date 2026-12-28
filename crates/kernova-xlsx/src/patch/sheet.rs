//! What a worksheet part holds besides its cells: what Kernova knows is
//! brought up to date, and what it does not follows its cells.

use super::follow::Follow;
use crate::export::{auto_filter, number};
use kernova_ooxml::tree::{Elem, Text};
use kernova_sheet::formula::Template;
use kernova_sheet::{
    AutoFilter, CellContent, CellRange, CellRef, Change, MAX_COLS, PageScale, Placed, Sheet,
    SheetId, SheetProps, Value,
};
use std::collections::{BTreeMap, BTreeSet};

/// The order of what a worksheet holds.
pub(crate) const WORKSHEET: &[&str] = &[
    "x:sheetPr",
    "x:dimension",
    "x:sheetViews",
    "x:sheetFormatPr",
    "x:cols",
    "x:sheetData",
    "x:sheetCalcPr",
    "x:sheetProtection",
    "x:protectedRanges",
    "x:scenarios",
    "x:autoFilter",
    "x:sortState",
    "x:dataConsolidate",
    "x:customSheetViews",
    "x:mergeCells",
    "x:phoneticPr",
    "x:conditionalFormatting",
    "x:dataValidations",
    "x:hyperlinks",
    "x:printOptions",
    "x:pageMargins",
    "x:pageSetup",
    "x:headerFooter",
    "x:rowBreaks",
    "x:colBreaks",
    "x:customProperties",
    "x:cellWatches",
    "x:ignoredErrors",
    "x:smartTags",
    "x:drawing",
    "x:drawingHF",
    "x:legacyDrawing",
    "x:legacyDrawingHF",
    "x:picture",
    "x:oleObjects",
    "x:controls",
    "x:webPublishItems",
    "x:tableParts",
    "x:extLst",
];
const SHEET_PR: &[&str] = &["x:tabColor", "x:outlinePr", "x:pageSetUpPr"];
const VIEW: &[&str] = &["x:pane", "x:selection", "x:pivotSelection", "x:extLst"];

/// The extensions of a worksheet that hold things about cells: what is in
/// them, and the name of the extension.
const EXTENSIONS: &[(&str, &str)] = &[
    (
        "x14:conditionalFormattings",
        "{78C0D931-6437-407d-A8EE-F0AAD7539E65}",
    ),
    (
        "x14:dataValidations",
        "{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}",
    ),
    (
        "x14:sparklineGroups",
        "{05C60535-1F16-4fd2-B690-BB6D0B8B1A52}",
    ),
];

/// A range as a file writes it: whole columns by their first and last
/// cell, unlike in a formula.
pub(super) fn a1(range: CellRange) -> String {
    if range.start == range.end {
        range.start.to_string()
    } else {
        format!("{}:{}", range.start, range.end)
    }
}

/// The ranges of a list such as `A1:B2 D4`.
pub(super) fn ranges(text: &str) -> Vec<CellRange> {
    text.split_whitespace()
        .filter_map(|range| range.parse().ok())
        .collect()
}

fn list(ranges: &[CellRange]) -> String {
    ranges
        .iter()
        .map(|range| a1(*range))
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true"))
}

/// Things on cells that a cut took to another sheet.
#[derive(Default)]
pub(super) struct Arrived {
    /// Elements of the worksheet part, with what they go in.
    pub elems: Vec<(&'static str, Elem)>,
    /// Links to outside, with their address.
    pub links: Vec<(Elem, Option<(String, String)>)>,
}

/// Brings what Kernova knows of a sheet up to date.
pub(super) fn update_props(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    base: &SheetProps,
    now: &SheetProps,
    has_theme: bool,
) {
    let scope = root.scope().clone();
    if base.tab_color != now.tab_color {
        let pr = root.child_or_insert("x:sheetPr", WORKSHEET);
        match now.tab_color {
            Some(color) => pr.put(
                super::styles::colored(&scope, "x:tabColor", color, has_theme),
                SHEET_PR,
            ),
            None => pr.remove("x:tabColor"),
        }
    }
    update_view(root, base, now);
    if base.merges.iter().collect::<BTreeSet<_>>() != now.merges.iter().collect::<BTreeSet<_>>() {
        root.remove("x:mergeCells");
        if !now.merges.is_empty() {
            let mut merges =
                Elem::new(&scope, "x:mergeCells").with("count", now.merges.len().to_string());
            for merge in &now.merges {
                merges.push(Elem::new(&scope, "x:mergeCell").with("ref", a1(*merge)));
            }
            root.insert_ordered(merges, WORKSHEET);
        }
    }
    if base.filter != now.filter || follow.touches(id) {
        update_filter(root, follow, id, base.filter.as_ref(), now.filter.as_ref());
    }
    update_page(root, base, now);
}

fn update_view(root: &mut Elem, base: &SheetProps, now: &SheetProps) {
    let same = base.gridlines_hidden == now.gridlines_hidden
        && base.headings_hidden == now.headings_hidden
        && base.zoom == now.zoom
        && base.frozen == now.frozen;
    if same {
        return;
    }
    let view = view(root);
    if base.gridlines_hidden != now.gridlines_hidden {
        view.put_attr("showGridLines", now.gridlines_hidden.then_some("0"));
    }
    if base.headings_hidden != now.headings_hidden {
        view.put_attr("showRowColHeaders", now.headings_hidden.then_some("0"));
    }
    if base.zoom != now.zoom {
        let zoom = now.zoom.map(|zoom| zoom.to_string());
        view.put_attr("zoomScale", zoom.as_deref());
        // The zoom of the normal view on its own, which Excel goes back to
        // from the others.
        let other = view.attr("view").is_some_and(|view| view != "normal");
        if !other {
            view.put_attr("zoomScaleNormal", zoom.as_deref());
        }
    }
    if base.frozen != now.frozen {
        view.remove("x:pane");
        // The selection of a pane that is not there any more.
        let mut kept = false;
        view.items_mut().retain_mut(|item| {
            let Some(selection) = item.as_elem_mut().filter(|e| e.is("x:selection")) else {
                return true;
            };
            if kept {
                return false;
            }
            kept = true;
            selection.remove_attr("pane");
            true
        });
        if let Some(at) = now.frozen {
            let pane = match (at.row > 0, at.col > 0) {
                (true, true) => "bottomRight",
                (true, false) => "bottomLeft",
                _ => "topRight",
            };
            let mut elem = Elem::new(view.scope(), "x:pane");
            if at.col > 0 {
                elem.set_attr("xSplit", at.col.to_string());
            }
            if at.row > 0 {
                elem.set_attr("ySplit", at.row.to_string());
            }
            elem.set_attr("topLeftCell", at.to_string());
            elem.set_attr("activePane", pane);
            elem.set_attr("state", "frozen");
            view.insert_ordered(elem, VIEW);
            view.child_or_insert("x:selection", VIEW)
                .set_attr("pane", pane);
        }
    }
}

/// The first view of the sheet, made if there is none.
pub(super) fn view(root: &mut Elem) -> &mut Elem {
    let scope = root.scope().clone();
    let views = root.child_or_insert("x:sheetViews", WORKSHEET);
    if views.child("x:sheetView").is_none() {
        views.push(Elem::new(&scope, "x:sheetView").with("workbookViewId", "0"));
    }
    views.child_mut("x:sheetView").expect("just made")
}

fn update_page(root: &mut Elem, base: &SheetProps, now: &SheetProps) {
    let (old, new) = (&base.page, &now.page);
    if old.gridlines != new.gridlines {
        let options = root.child_or_insert("x:printOptions", WORKSHEET);
        options.put_attr("gridLines", new.gridlines.then_some("1"));
        if options.attrs().next().is_none() {
            root.remove("x:printOptions");
        }
    }
    if (old.landscape, old.paper, old.scale) == (new.landscape, new.paper, new.scale) {
        return;
    }
    let fit = matches!(new.scale, PageScale::FitTo { .. });
    if fit != matches!(old.scale, PageScale::FitTo { .. }) {
        let pr = root.child_or_insert("x:sheetPr", WORKSHEET);
        let setup = pr.child_or_insert("x:pageSetUpPr", SHEET_PR);
        setup.put_attr("fitToPage", fit.then_some("1"));
        if setup.attrs().next().is_none() {
            pr.remove("x:pageSetUpPr");
        }
    }
    let setup = root.child_or_insert("x:pageSetup", WORKSHEET);
    if old.landscape != new.landscape {
        let name = if new.landscape {
            "landscape"
        } else {
            "portrait"
        };
        setup.set_attr("orientation", name);
    }
    if old.paper != new.paper {
        setup.set_attr("paperSize", new.paper.xlsx_code().to_string());
        // Paper of a size of its own.
        setup.remove_attr("paperHeight");
        setup.remove_attr("paperWidth");
    }
    if (old.landscape, old.paper) != (new.landscape, new.paper) {
        // The settings kept for a printer say the paper once more.
        setup.remove_attr("r:id");
    }
    if old.scale != new.scale {
        match new.scale {
            PageScale::Percent(percent) => {
                setup.set_attr("scale", percent.to_string());
                setup.remove_attr("fitToWidth");
                setup.remove_attr("fitToHeight");
            }
            PageScale::FitTo { wide, tall } => {
                setup.remove_attr("scale");
                setup.set_attr("fitToWidth", wide.to_string());
                setup.set_attr("fitToHeight", tall.to_string());
            }
        }
    }
}

fn update_filter(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    base: Option<&AutoFilter>,
    now: Option<&AutoFilter>,
) {
    let scope = root.scope().clone();
    let is_hiding = |filter: Option<&AutoFilter>| filter.is_some_and(|f| !f.hidden.is_empty());
    if is_hiding(base) != is_hiding(now) {
        let hiding = is_hiding(now);
        if hiding || root.child("x:sheetPr").is_some() {
            root.child_or_insert("x:sheetPr", WORKSHEET)
                .put_attr("filterMode", hiding.then_some("1"));
        }
    }
    let Some(now) = now else {
        if base.is_some() {
            root.remove("x:autoFilter");
        }
        return;
    };
    let new = auto_filter(&scope, now);
    let Some(old) = base.filter(|_| root.child("x:autoFilter").is_some()) else {
        root.put(new, WORKSHEET);
        return;
    };
    let elem = root.child_mut("x:autoFilter").expect("it is there");
    elem.set_attr("ref", format!("{}:{}", now.range.start, now.range.end));
    let mut columns: BTreeMap<u32, Elem> = BTreeMap::new();
    for column in elem.children_named("x:filterColumn") {
        let Some(offset) = column.attr("colId").and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        let was = old.range.start.col + offset;
        let Some(col) = follow.line(id, false, was) else {
            continue;
        };
        if col < now.range.start.col || col > now.range.end.col {
            continue;
        }
        let offset = col - now.range.start.col;
        // A condition Kernova does not know, such as one by colour, stays
        // until another takes its place.
        if old.columns.get(&was) == now.columns.get(&col) {
            let mut column = column.clone();
            column.set_attr("colId", offset.to_string());
            columns.insert(offset, column);
        }
    }
    for column in new.children_named("x:filterColumn") {
        let Some(offset) = column.attr("colId").and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        columns.entry(offset).or_insert_with(|| column.clone());
    }
    let before: Vec<Elem> = elem.children_named("x:filterColumn").cloned().collect();
    let same = before.len() == columns.len()
        && before
            .iter()
            .zip(columns.values())
            .all(|(a, b)| a.to_xml() == b.to_xml());
    if !same {
        elem.remove("x:filterColumn");
        for (index, column) in columns.into_values().enumerate() {
            elem.items_mut().insert(index, column.into());
        }
    }
}

/// The columns' widths, formats and outline: they go with the columns.
/// Gives the format of each run of columns that has one.
pub(super) fn update_columns(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    base: &SheetProps,
    now: &SheetProps,
) -> Vec<(u32, u32, u32)> {
    let shifted = follow
        .trail()
        .iter()
        .any(|change| matches!(change, Change::Shift { sheet, rows: false, .. } if *sheet == id));
    if shifted || base.columns != now.columns {
        rebuild_columns(root, follow, id, base, now);
    }
    let Some(cols) = root.child("x:cols") else {
        return Vec::new();
    };
    cols.children_named("x:col")
        .filter_map(|col| {
            let number = |name: &str| col.attr(name)?.parse::<u32>().ok();
            let (min, max, style) = (number("min")?, number("max")?, number("style")?);
            (min > 0 && style > 0).then_some((min - 1, max - 1, style))
        })
        .collect()
}

fn rebuild_columns(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    base: &SheetProps,
    now: &SheetProps,
) {
    type Attrs = Vec<(String, String)>;
    let scope = root.scope().clone();
    let mut kinds: Vec<Attrs> = vec![Vec::new()];
    let mut before = vec![0usize; MAX_COLS as usize];
    if let Some(cols) = root.child("x:cols") {
        for col in cols.children_named("x:col") {
            let number = |name: &str| col.attr(name).and_then(|v| v.parse::<u32>().ok());
            let Some(min) = number("min").filter(|min| *min > 0) else {
                continue;
            };
            let max = number("max").unwrap_or(min).min(MAX_COLS);
            kinds.push(
                col.attrs()
                    .filter(|(name, _)| !matches!(*name, "min" | "max"))
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .collect(),
            );
            for place in min..=max {
                before[place as usize - 1] = kinds.len() - 1;
            }
        }
    }
    let mut after: Vec<(Attrs, Option<f64>)> = vec![(Vec::new(), None); MAX_COLS as usize];
    for (col, kind) in before.iter().enumerate() {
        let width = base.columns.get(&(col as u32)).copied();
        if (*kind != 0 || width.is_some())
            && let Some(place) = follow.line(id, false, col as u32)
        {
            after[place as usize] = (kinds[*kind].clone(), width);
        }
    }
    let mut runs: Vec<(u32, u32, Attrs)> = Vec::new();
    for (col, (mut attrs, was)) in after.into_iter().enumerate() {
        let col = col as u32;
        let width = now.columns.get(&col).copied();
        if width != was {
            let mut set = |name: &str, value: Option<String>| {
                attrs.retain(|(known, _)| known != name);
                if let Some(value) = value {
                    attrs.push((name.to_owned(), value));
                }
            };
            match width {
                None => {
                    for name in ["width", "customWidth", "hidden", "bestFit"] {
                        set(name, None);
                    }
                }
                Some(0.0) => {
                    // The width it comes back with stays.
                    if was.is_none() {
                        set("width", Some("0".into()));
                    }
                    set("customWidth", Some("1".into()));
                    set("hidden", Some("1".into()));
                }
                Some(width) => {
                    set("width", Some(number(width)));
                    set("customWidth", Some("1".into()));
                    set("hidden", None);
                    set("bestFit", None);
                }
            }
        }
        if attrs.is_empty() {
            continue;
        }
        match runs.last_mut() {
            Some((_, last, known)) if *last + 1 == col && *known == attrs => *last = col,
            _ => runs.push((col, col, attrs)),
        }
    }
    root.remove("x:cols");
    if runs.is_empty() {
        return;
    }
    let mut cols = Elem::new(&scope, "x:cols");
    for (min, max, attrs) in runs {
        let mut col = Elem::new(&scope, "x:col")
            .with("min", (min + 1).to_string())
            .with("max", (max + 1).to_string());
        for (name, value) in attrs {
            col.set_attr(&name, value);
        }
        cols.push(col);
    }
    root.insert_ordered(cols, WORKSHEET);
}

/// Calls `f` with each formula of a conditional format, a validation or
/// the like, to change.
fn formulas(elem: &mut Elem, f: &mut dyn FnMut(String) -> String) {
    match elem.name() {
        "x:formula" | "x:formula1" | "x:formula2" | "xm:f" => {
            let text = elem.text();
            let new = f(text.clone());
            if new != text {
                elem.set_text(&new);
            }
            return;
        }
        "x:cfvo" => {
            if let Some(value) = elem.attr("val").map(str::to_owned) {
                let new = f(value.clone());
                if new != value {
                    elem.set_attr("val", new);
                }
            }
        }
        _ => {}
    }
    for child in elem.elements_mut() {
        formulas(child, f);
    }
}

/// The cells an element is on: its `sqref`, or `xm:sqref` in extensions.
fn cells_of(elem: &Elem) -> Vec<CellRange> {
    match elem.attr("sqref") {
        Some(text) => ranges(text),
        None => elem
            .child("xm:sqref")
            .map(|elem| ranges(&elem.text()))
            .unwrap_or_default(),
    }
}

fn set_cells(elem: &mut Elem, cells: &[CellRange]) {
    let text = list(cells);
    if elem.attr("sqref").is_some() {
        elem.set_attr("sqref", text);
    } else if let Some(sqref) = elem.child_mut("xm:sqref") {
        sqref.items_mut().clear();
        sqref.push(Text::new(text));
    }
}

/// An element set on cells, where it is now: for each sheet it is on, what
/// to write there. Itself, untouched, if nothing moved.
fn follow_cells(elem: &Elem, follow: &Follow<'_>, id: SheetId) -> Vec<(SheetId, Elem)> {
    let was = cells_of(elem);
    if was.is_empty() {
        return vec![(id, elem.clone())];
    }
    let mut texts: Vec<Template> = Vec::new();
    formulas(&mut elem.clone(), &mut |text| {
        texts.push(follow.read(&text));
        text
    });
    let places = follow.placed(Placed {
        sheet: id,
        ranges: was.clone(),
        formulas: texts,
    });
    // Parts of it with the same formulas on one sheet are one.
    let mut merged: Vec<(SheetId, Vec<CellRange>, Vec<String>)> = Vec::new();
    for placed in places {
        let texts: Vec<String> = placed
            .formulas
            .iter()
            .map(|formula| follow.write(formula))
            .collect();
        match merged
            .iter_mut()
            .find(|(sheet, _, known)| *sheet == placed.sheet && *known == texts)
        {
            Some((_, cells, _)) => cells.extend(placed.ranges),
            None => merged.push((placed.sheet, placed.ranges, texts)),
        }
    }
    merged
        .into_iter()
        .map(|(sheet, cells, texts)| {
            let mut elem = elem.clone();
            if cells != was {
                set_cells(&mut elem, &cells);
            }
            let mut texts = texts.into_iter();
            formulas(&mut elem, &mut |text| texts.next().unwrap_or(text));
            (sheet, elem)
        })
        .collect()
}

/// Follows every child of `list` that is on cells. Those that went to
/// other sheets are given to `arrived`.
fn follow_list(
    list: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    name: &str,
    leave: &mut dyn FnMut(SheetId, Elem),
) {
    let items = std::mem::take(list.items_mut());
    for item in items {
        match item.as_elem() {
            Some(elem) if elem.is(name) => {
                for (sheet, elem) in follow_cells(elem, follow, id) {
                    if sheet == id {
                        list.push(elem);
                    } else {
                        leave(sheet, elem);
                    }
                }
            }
            _ => list.items_mut().push(item),
        }
    }
}

/// Puts everything of a worksheet that is about cells where those cells
/// are now. What a cut took to other sheets goes to `arrived`.
pub(super) fn follow_all(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    arrived: &mut BTreeMap<SheetId, Arrived>,
) {
    let ignorable = root.ignorable();
    let to = |arrived: &mut BTreeMap<SheetId, Arrived>, sheet, list: &'static str, elem: Elem| {
        let elem = elem.without(&ignorable);
        arrived.entry(sheet).or_default().elems.push((list, elem));
    };
    follow_list(
        root,
        follow,
        id,
        "x:conditionalFormatting",
        &mut |sheet, elem| {
            to(arrived, sheet, "", elem);
        },
    );
    if let Some(list) = root.child_mut("x:dataValidations") {
        follow_list(list, follow, id, "x:dataValidation", &mut |sheet, elem| {
            to(arrived, sheet, "x:dataValidations", elem);
        });
        recount(root, "x:dataValidations");
    }
    for (list, item) in [
        ("x:protectedRanges", "x:protectedRange"),
        ("x:ignoredErrors", "x:ignoredError"),
    ] {
        if let Some(elem) = root.child_mut(list) {
            follow_list(elem, follow, id, item, &mut |_, _| {});
            if elem.elements().next().is_none() {
                root.remove(list);
            }
        }
    }
    if let Some(extensions) = root.child_mut("x:extLst") {
        for extension in extensions.elements_mut() {
            follow_extension(extension, follow, id, &mut |sheet, list, elem| {
                to(arrived, sheet, list, elem);
            });
        }
        extensions.items_mut().retain(|item| {
            !item.as_elem().is_some_and(|extension| {
                extension.elements().any(|list| {
                    EXTENSIONS.iter().any(|(name, _)| list.is(name))
                        && list.elements().next().is_none()
                })
            })
        });
        if extensions.elements().next().is_none() {
            root.remove("x:extLst");
        }
    }
    breaks(root, follow, id, true);
    breaks(root, follow, id, false);
    if let Some(watches) = root.child_mut("x:cellWatches") {
        watches.items_mut().retain_mut(|item| {
            let Some(watch) = item.as_elem_mut() else {
                return true;
            };
            place_cell(watch, "r", follow, id)
        });
        if watches.elements().next().is_none() {
            root.remove("x:cellWatches");
        }
    }
    if let Some(scenarios) = root.child_mut("x:scenarios") {
        for scenario in scenarios.elements_mut() {
            scenario
                .items_mut()
                .retain_mut(|item| match item.as_elem_mut() {
                    Some(cell) if cell.is("x:inputCells") => place_cell(cell, "r", follow, id),
                    _ => true,
                });
        }
    }
    for path in [&["x:sortState"][..], &["x:autoFilter", "x:sortState"][..]] {
        if let Some(sort) = root.at_mut(path)
            && !follow_sort(sort, follow, id)
        {
            let (last, parents) = path.split_last().expect("not empty");
            if let Some(parent) = root.at_mut(parents) {
                parent.remove(last);
            }
        }
    }
    if let Some(consolidate) = root.at_mut(&["x:dataConsolidate", "x:dataRefs"]) {
        for source in consolidate.elements_mut() {
            follow_named_range(source, follow, id);
        }
    }
    if let Some(items) = root.child_mut("x:webPublishItems") {
        for item in items.elements_mut() {
            if let Some(range) = item.attr("sourceRef").and_then(|r| r.parse().ok())
                && let Some((sheet, range)) = follow.range(id, range)
                && sheet == id
            {
                item.set_attr("sourceRef", a1(range));
            }
        }
    }
}

fn recount(root: &mut Elem, list: &str) {
    let Some(elem) = root.child_mut(list) else {
        return;
    };
    let count = elem.elements().count();
    if count == 0 {
        root.remove(list);
    } else if elem.attr("count").is_some() {
        elem.set_attr("count", count.to_string());
    }
}

/// Moves the cell an element names; whether there still is one.
fn place_cell(elem: &mut Elem, name: &str, follow: &Follow<'_>, id: SheetId) -> bool {
    let Some(at) = elem.attr(name).and_then(|at| at.parse::<CellRef>().ok()) else {
        return true;
    };
    match follow.cell(id, at) {
        Some((sheet, at)) if sheet == id => {
            elem.set_attr(name, at.to_string());
            true
        }
        _ => false,
    }
}

/// Follows how a range was last sorted; whether it is still there.
pub(super) fn follow_sort(sort: &mut Elem, follow: &Follow<'_>, id: SheetId) -> bool {
    let place = |elem: &mut Elem| -> bool {
        let Some(range) = elem.attr("ref").and_then(|r| r.parse().ok()) else {
            return true;
        };
        match follow.range(id, range) {
            Some((sheet, now)) if sheet == id => {
                if now != range {
                    elem.set_attr("ref", a1(now));
                }
                true
            }
            _ => false,
        }
    };
    if !place(sort) {
        return false;
    }
    sort.items_mut()
        .retain_mut(|item| item.as_elem_mut().is_none_or(place));
    sort.elements().next().is_some()
}

/// Follows an element that names a range with `ref` and its sheet with
/// `sheet`, the source of a pivot table being one.
pub(super) fn follow_named_range(elem: &mut Elem, follow: &Follow<'_>, own: SheetId) -> bool {
    // Another workbook's.
    if elem.attr("r:id").is_some() {
        return true;
    }
    let name = elem.attr("sheet").map(str::to_owned);
    let sheet = match &name {
        Some(name) => {
            let base = follow.base.workbook.sheet_by_name(name).map(Sheet::id);
            let index = base.and_then(|id| follow.base.workbook.sheet_index(id));
            match index.and_then(|index| follow.ids().get(index)) {
                Some(id) => *id,
                None => return true,
            }
        }
        None => own,
    };
    let Some(range) = elem.attr("ref").and_then(|r| r.parse::<CellRange>().ok()) else {
        // The whole of something with a name.
        if let (Some(_), Some(now)) = (&name, follow.now.sheet(sheet)) {
            elem.set_attr("sheet", now.name());
        }
        return true;
    };
    let Some((sheet, now)) = follow.range(sheet, range) else {
        return false;
    };
    if now != range {
        elem.set_attr("ref", a1(now));
    }
    if name.is_some() || sheet != own {
        let name = follow.now.sheet(sheet).expect("just found").name();
        elem.set_attr("sheet", name);
    }
    true
}

fn follow_extension(
    extension: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    leave: &mut dyn FnMut(SheetId, &'static str, Elem),
) {
    for list in extension.elements_mut() {
        match list.name() {
            "x14:conditionalFormattings" => follow_list(
                list,
                follow,
                id,
                "x14:conditionalFormatting",
                &mut |sheet, elem| leave(sheet, "x14:conditionalFormattings", elem),
            ),
            "x14:dataValidations" => {
                follow_list(
                    list,
                    follow,
                    id,
                    "x14:dataValidation",
                    &mut |sheet, elem| leave(sheet, "x14:dataValidations", elem),
                );
                if list.attr("count").is_some() {
                    list.set_attr("count", list.elements().count().to_string());
                }
            }
            "x14:sparklineGroups" => {
                for group in list.elements_mut() {
                    follow_sparklines(group, follow, id, &mut |sheet, group| {
                        leave(sheet, "x14:sparklineGroups", group)
                    });
                }
                list.items_mut().retain(|item| {
                    !item.as_elem().is_some_and(|group| {
                        group
                            .child("x14:sparklines")
                            .is_some_and(|lines| lines.elements().next().is_none())
                    })
                });
            }
            _ => {}
        }
    }
}

/// The little charts in cells: each is in one cell and drawn from others.
fn follow_sparklines(
    group: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    leave: &mut dyn FnMut(SheetId, Elem),
) {
    // The dates along the bottom of all of them.
    if let Some(dates) = group.child_mut("xm:f") {
        let text = dates.text();
        dates.set_text(&follow.formula(&text, id));
    }
    let Some(lines) = group.child_mut("x14:sparklines") else {
        return;
    };
    let mut gone: Vec<(SheetId, Elem)> = Vec::new();
    lines.items_mut().retain_mut(|item| {
        let Some(line) = item.as_elem_mut() else {
            return true;
        };
        if let Some(source) = line.child_mut("xm:f") {
            let text = source.text();
            source.set_text(&follow.formula(&text, id));
        }
        let Some(at) = line
            .child("xm:sqref")
            .and_then(|at| at.text().trim().parse::<CellRef>().ok())
        else {
            return true;
        };
        let Some((sheet, now)) = follow.cell(id, at) else {
            return false;
        };
        if now != at
            && let Some(place) = line.child_mut("xm:sqref")
        {
            place.set_text(&now.to_string());
        }
        if sheet != id {
            gone.push((sheet, line.clone()));
        }
        sheet == id
    });
    for (sheet, line) in gone {
        let mut group = group.clone();
        if let Some(lines) = group.child_mut("x14:sparklines") {
            lines.items_mut().clear();
            lines.push(line);
        }
        leave(sheet, group);
    }
}

/// Page breaks, which come before a row or a column.
fn breaks(root: &mut Elem, follow: &Follow<'_>, id: SheetId, rows: bool) {
    let name = if rows { "x:rowBreaks" } else { "x:colBreaks" };
    let Some(list) = root.child_mut(name) else {
        return;
    };
    let mut seen = BTreeSet::new();
    let before = list.elements().count();
    list.items_mut().retain_mut(|item| {
        let Some(elem) = item.as_elem_mut() else {
            return true;
        };
        let Some(index) = elem.attr("id").and_then(|id| id.parse::<u32>().ok()) else {
            return true;
        };
        let now = follow.trail().iter().fold(index, |index, change| {
            match change {
                Change::Shift {
                    sheet,
                    rows: across,
                    at,
                    count,
                } if *sheet == id && *across == rows => {
                    if index < *at {
                        index
                    } else if *count > 0 {
                        index.saturating_add(*count as u32)
                    } else {
                        // One among the rows taken out is where they were.
                        index.saturating_sub((-*count) as u32).max(*at)
                    }
                }
                _ => index,
            }
        });
        if now != index {
            elem.set_attr("id", now.to_string());
        }
        now > 0 && seen.insert(now)
    });
    let count = list.elements().count();
    if count == 0 {
        root.remove(name);
    } else if count != before {
        let manual = list
            .elements()
            .filter(|elem| is_on(elem.attr("man")))
            .count();
        list.set_attr("count", count.to_string());
        list.set_attr("manualBreakCount", manual.to_string());
    }
}

/// Puts the links where their cells are. A link goes with the text it was
/// on: a cell that was emptied has none. `address` gives where a link of
/// the source goes, by its relationship.
pub(super) fn follow_links(
    root: &mut Elem,
    follow: &Follow<'_>,
    id: SheetId,
    address: &dyn Fn(&str) -> Option<(String, String)>,
    arrived: &mut BTreeMap<SheetId, Arrived>,
) {
    let ignorable = root.ignorable();
    let Some(links) = root.child_mut("x:hyperlinks") else {
        return;
    };
    let base = follow.base_sheet(id);
    let is_empty = |sheet: Option<&Sheet>, at: CellRef| {
        sheet
            .and_then(|sheet| sheet.cell(at))
            .is_none_or(|cell| cell.content == CellContent::Value(Value::Empty))
    };
    links.items_mut().retain_mut(|item| {
        let Some(link) = item.as_elem_mut() else {
            return true;
        };
        let Some(range) = link.attr("ref").and_then(|r| r.parse::<CellRange>().ok()) else {
            return true;
        };
        let place = if range.len() == 1 {
            follow
                .cell(id, range.start)
                .map(|(sheet, at)| (sheet, CellRange::cell(at)))
        } else {
            follow.range(id, range)
        };
        let Some((sheet, now)) = place else {
            return false;
        };
        if !is_empty(base, range.start) && is_empty(follow.now.sheet(sheet), now.start) {
            return false;
        }
        if now != range {
            link.set_attr("ref", a1(now));
        }
        if let Some(location) = link.attr("location").map(str::to_owned) {
            let new = follow.formula(&location, id);
            // A place that is gone: the link stays as it was, and Excel
            // says so when it is followed.
            if new != location && !new.contains("#REF!") {
                link.set_attr("location", new);
            }
        }
        if sheet != id {
            let address = link.attr("r:id").and_then(address);
            arrived
                .entry(sheet)
                .or_default()
                .links
                .push((link.without(&ignorable), address));
        }
        sheet == id
    });
    if links.elements().next().is_none() {
        root.remove("x:hyperlinks");
    }
}

/// Puts what a cut brought from another sheet into this one.
pub(super) fn arrive(root: &mut Elem, elems: Vec<(&'static str, Elem)>) {
    let mut priority = 0u32;
    root.walk(&mut |elem| {
        if matches!(elem.name(), "x:cfRule" | "x14:cfRule")
            && let Some(own) = elem.attr("priority").and_then(|p| p.parse::<u32>().ok())
        {
            priority = priority.max(own);
        }
    });
    for (list, mut elem) in elems {
        elem.walk_mut(&mut |rule| {
            if matches!(rule.name(), "x:cfRule" | "x14:cfRule") && rule.attr("priority").is_some() {
                priority += 1;
                rule.set_attr("priority", priority.to_string());
            }
        });
        if list.is_empty() {
            let elem = elem.portable(root.scope());
            root.insert_ordered(elem, WORKSHEET);
        } else if let Some((_, uri)) = EXTENSIONS.iter().find(|(name, _)| *name == list) {
            let scope = root.scope().clone();
            let extensions = root.child_or_insert("x:extLst", WORKSHEET);
            if !extensions.elements().any(|ext| ext.child(list).is_some()) {
                let extension = Elem::new(&scope, "x:ext").with("uri", *uri);
                let list = Elem::new(extension.scope(), list);
                extensions.push(extension.holding(list));
            }
            let target = extensions
                .elements_mut()
                .find_map(|ext| ext.child_mut(list))
                .expect("just made");
            let elem = elem.portable(target.scope());
            target.push(elem);
            if target.attr("count").is_some() {
                target.set_attr("count", target.elements().count().to_string());
            }
        } else {
            let target = root.child_or_insert(list, WORKSHEET);
            let elem = elem.portable(target.scope());
            target.push(elem);
            target.set_attr("count", target.elements().count().to_string());
        }
    }
}

/// Every formula of a part that is about the workbook as a whole and not
/// about one sheet: `xm:f` anywhere in it.
pub(super) fn follow_extension_formulas(elem: &mut Elem, follow: &Follow<'_>, own: SheetId) {
    elem.walk_mut(&mut |elem| {
        if elem.is("xm:f") {
            let text = elem.text();
            elem.set_text(&follow.formula(&text, own));
        }
    });
}

pub(super) fn highlights(
    root: &mut Elem,
    base: &SheetProps,
    now: &SheetProps,
    styles: &mut super::styles::Styles<'_>,
) {
    let scope = root.scope().clone();
    // Retain unsupported Excel rules (custom thresholds and formulas)
    // even if their target range overlaps one of our numeric rules.
    for cf in root
        .elements_mut()
        .filter(|e| e.is("x:conditionalFormatting"))
    {
        let Some(range) = cf.attr("sqref").and_then(|s| s.parse::<CellRange>().ok()) else {
            continue;
        };
        cf.items_mut().retain(|item| {
            if let Some(rule) = item.as_elem().filter(|i| i.is("x:cfRule"))
                && let Some(visual) = crate::visuals::read(&rule.to_xml())
            {
                return !base
                    .visuals
                    .iter()
                    .any(|v| v.range == range && v.visual == visual);
            }
            let Some(rule) = item
                .as_elem()
                .filter(|r| r.is("x:cfRule") && r.attr("type") == Some("cellIs"))
            else {
                return true;
            };
            let number = rule
                .child("x:formula")
                .and_then(|f| f.text().trim().parse::<f64>().ok());
            !base.highlights.iter().any(|h| {
                h.range == range
                    && Some(h.threshold) == number
                    && Some(h.comparison.operator()) == rule.attr("operator")
            })
        });
    }
    root.items_mut().retain(|i| {
        i.as_elem()
            .is_none_or(|e| !e.is("x:conditionalFormatting") || e.child("x:cfRule").is_some())
    });
    let priority = root
        .children_named("x:conditionalFormatting")
        .flat_map(|e| e.children_named("x:cfRule"))
        .filter_map(|e| e.attr("priority")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    for (i, h) in now.highlights.iter().enumerate() {
        let id = styles.highlight(h.rgb);
        let mut formula = Elem::new(&scope, "x:formula");
        formula.set_text(&h.threshold.to_string());
        let rule = Elem::new(&scope, "x:cfRule")
            .with("type", "cellIs")
            .with("operator", h.comparison.operator())
            .with("dxfId", id.to_string())
            .with("priority", (u64::from(priority) + i as u64 + 1).to_string())
            .holding(formula);
        root.insert_ordered(
            Elem::new(&scope, "x:conditionalFormatting")
                .with("sqref", a1(h.range))
                .holding(rule),
            WORKSHEET,
        );
    }
    for (i, v) in now.visuals.iter().enumerate() {
        let mut xml = kernova_ooxml::xml::Writer::fragment();
        crate::visuals::write(
            &mut xml,
            v.visual,
            u64::from(priority) + (now.highlights.len() + i + 1) as u64,
        );
        let mut cf = Elem::new(&scope, "x:conditionalFormatting").with("sqref", a1(v.range));
        cf.items_mut()
            .extend(kernova_ooxml::tree::fragment(&xml.finish(), "x", &scope));
        root.insert_ordered(cf, WORKSHEET);
    }
}
