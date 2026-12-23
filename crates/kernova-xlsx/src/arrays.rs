//! Formulas that work with arrays. A file writes the values of one over the
//! cells it fills, `t="array"` and the range with the formula. That is all
//! there is to one entered with Ctrl+Shift+Enter; the cell of one that
//! spills points to a mark in the workbook's metadata part besides.

use kernova_ooxml::tree::{Elem, Tree};
use kernova_ooxml::xml::Element;
use kernova_sheet::formula::{Names, from_file, parse};
use kernova_sheet::{CellRange, CellRef, Value};
use std::collections::BTreeSet;

pub(crate) const METADATA_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml";
/// The mark a file gets that has none yet.
pub(crate) const METADATA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1" cellMeta="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#;

/// The kind of metadata that says a formula may spill.
const DYNAMIC: &str = "XLDAPR";

/// The order of what a metadata part holds.
const PARTS: &[&str] = &[
    "x:metadataTypes",
    "x:metadataStrings",
    "x:mdxMetadata",
    "x:futureMetadata",
    "x:cellMetadata",
    "x:valueMetadata",
    "x:extLst",
];

/// Which cells of a file have formulas that spill.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marks {
    /// The numbers their `cm` may have. A file that forgot to say what the
    /// numbers mean cannot mean anything else by them.
    known: Option<BTreeSet<u32>>,
}

impl Marks {
    pub fn read(metadata: Option<&Element>) -> Marks {
        Marks {
            known: metadata.map(dynamic_marks),
        }
    }

    pub fn is_dynamic(&self, mark: Option<&str>) -> bool {
        let Some(mark) = mark.and_then(|mark| mark.trim().parse::<u32>().ok()) else {
            return false;
        };
        match &self.known {
            Some(known) => known.contains(&mark),
            None => mark > 0,
        }
    }
}

fn is_on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true"))
}

fn number(value: Option<&str>) -> Option<u32> {
    value?.trim().parse().ok()
}

fn dynamic_marks(metadata: &Element) -> BTreeSet<u32> {
    let kinds = metadata.child("x:metadataTypes");
    let kinds = kinds
        .into_iter()
        .flat_map(|kinds| kinds.children_named("x:metadataType"));
    let named = kinds
        .zip(1u32..)
        .filter(|(kind, _)| kind.attr("name") == Some(DYNAMIC));
    let kinds: BTreeSet<u32> = named.map(|(_, number)| number).collect();
    let blocks = metadata
        .children_named("x:futureMetadata")
        .filter(|list| list.attr("name") == Some(DYNAMIC))
        .flat_map(|list| list.children_named("x:bk"));
    let spilling = blocks.zip(0u32..).filter(|(block, _)| {
        let mut found = block
            .children_named("x:extLst")
            .flat_map(|list| list.children_named("x:ext"))
            .flat_map(|ext| ext.children_named("xda:dynamicArrayProperties"));
        found.any(|properties| is_on(properties.attr("fDynamic")))
    });
    let spilling: BTreeSet<u32> = spilling.map(|(_, number)| number).collect();
    let cells = metadata
        .children_named("x:cellMetadata")
        .flat_map(|list| list.children_named("x:bk"));
    let marked = cells.zip(1u32..).filter(|(block, _)| {
        let mut records = block.children_named("x:rc");
        records.any(|record| {
            number(record.attr("t")).is_some_and(|kind| kinds.contains(&kind))
                && number(record.attr("v")).is_some_and(|which| spilling.contains(&which))
        })
    });
    marked.map(|(_, number)| number).collect()
}

/// The number of the mark that says a formula spills, which the part gets
/// if it has none.
pub(crate) fn mark(tree: &mut Tree) -> u32 {
    if let Some(first) = dynamic_marks(&tree.root.to_xml()).first() {
        return *first;
    }
    let new = Tree::parse(METADATA.as_bytes(), &[]).expect("Kernova's own part is well formed");
    let taken = |list: &str| -> Vec<Elem> {
        let list = new.root.child(list).expect("it is in there");
        list.elements().cloned().collect()
    };
    let root = &mut tree.root;
    let kinds = append(root, "x:metadataTypes", taken("x:metadataTypes"));
    let blocks = taken("x:futureMetadata");
    let list = root
        .elements_mut()
        .find(|list| list.is("x:futureMetadata") && list.attr("name") == Some(DYNAMIC));
    let which = match list {
        Some(list) => extend(list, blocks) - 1,
        None => {
            let list = new.root.child("x:futureMetadata").expect("it is in there");
            let list = list.portable(root.scope());
            root.insert_ordered(list, PARTS);
            0
        }
    };
    let mut cells = taken("x:cellMetadata");
    for record in cells.iter_mut().flat_map(Elem::elements_mut) {
        record.set_attr("t", kinds.to_string());
        record.set_attr("v", which.to_string());
    }
    append(root, "x:cellMetadata", cells)
}

/// Adds to one of the part's lists, and gives how many it has then.
fn append(root: &mut Elem, list: &str, new: Vec<Elem>) -> u32 {
    extend(root.child_or_insert(list, PARTS), new)
}

fn extend(list: &mut Elem, new: Vec<Elem>) -> u32 {
    for elem in new {
        let elem = elem.portable(list.scope());
        list.push(elem);
    }
    let count = list.elements().count() as u32;
    list.set_attr("count", count.to_string());
    count
}

/// What a formula of a file is in Kernova: for one that is not marked as
/// working with arrays, `@` is where Excel takes one value of several.
pub(crate) fn meant(text: &str, array: bool, names: &Names) -> String {
    let text = text.strip_prefix('=').unwrap_or(text);
    if !array {
        return from_file(text, names);
    }
    parse(text).map_or_else(|_| text.to_owned(), |expr| expr.to_text())
}

/// More values than this are not kept for the formulas of a sheet, which
/// are calculated to show them.
const MOST_RESULTS: u64 = 5_000_000;

/// The ranges of a sheet that array formulas fill, as its cells are read
/// from the top.
#[derive(Default)]
pub(crate) struct Filled {
    /// The ranges, and where in `results` their values are.
    ranges: Vec<(CellRange, Option<usize>)>,
    /// What the file shows in them, row by row, if that is to be kept.
    results: Option<Vec<(CellRange, Vec<Value>)>>,
    count: u64,
}

impl Filled {
    /// Whether to keep what the file shows.
    pub fn new(keep: bool) -> Self {
        Filled {
            results: keep.then(Vec::new),
            ..Filled::default()
        }
    }

    /// Adds the range a formula fills, of which the first cell shows
    /// `value`.
    pub fn add(&mut self, range: CellRange, value: &Value) {
        if range.len() < 2 {
            return;
        }
        self.ranges
            .retain(|(known, _)| known.end.row >= range.start.row);
        let mut kept = None;
        if let Some(results) = &mut self.results
            && self.count.saturating_add(range.len()) <= MOST_RESULTS
        {
            self.count += range.len();
            let mut values = vec![Value::Empty; range.len() as usize];
            values[0] = value.clone();
            kept = Some(results.len());
            results.push((range, values));
        }
        self.ranges.push((range, kept));
    }

    /// Takes the value of a cell without a formula of its own if it is one
    /// of a formula in another, and tells whether it is.
    pub fn take(&mut self, at: CellRef, value: &Value) -> bool {
        let mut ranges = self.ranges.iter();
        let Some((range, kept)) = ranges.find(|(range, _)| range.contains(at) && range.start != at)
        else {
            return false;
        };
        if let (Some(results), Some(kept)) = (&mut self.results, kept) {
            let row = u64::from(at.row - range.start.row);
            let col = u64::from(at.col - range.start.col);
            let place = row * u64::from(range.cols()) + col;
            results[*kept].1[place as usize] = value.clone();
        }
        true
    }

    /// What the file shows of formulas that fill several cells.
    pub fn results(self) -> Vec<(CellRange, Vec<Value>)> {
        self.results.unwrap_or_default()
    }
}
