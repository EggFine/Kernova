//! Slicers and timelines: the boxes with buttons that filter a table or a
//! pivot table. Each belongs to a cache in the workbook that says what it
//! filters. When all of that is gone the box goes as well, as in Excel, and
//! so does a cache without a box.

use super::{Patch, Work};
use crate::XlsxError;
use kernova_ooxml::tree::Elem;
use std::collections::{BTreeMap, BTreeSet};

/// What became of the pivot tables: by the number of the sheet they were
/// on and their name, the number of the sheet they are on, if on any.
pub(super) type Pivots = BTreeMap<(String, String), Option<String>>;

/// What a cache filters, and what is left of it.
#[derive(PartialEq)]
enum Left {
    AsItWas,
    Changed,
    Nothing,
}

/// The tables there are: by their number, the name of each column by the
/// column's number.
type Tables = BTreeMap<String, BTreeMap<String, String>>;

fn follow_cache(root: &mut Elem, pivots: &Pivots, tables: &Tables) -> Left {
    let mut changed = false;
    let (mut had, mut has) = (false, false);
    root.prune(&mut |elem| {
        let local = elem.name().rsplit([':', '}']).next().unwrap_or_default();
        let gone = match local {
            "pivotTable" => {
                let key = (
                    elem.attr("tabId").unwrap_or_default().to_owned(),
                    elem.attr("name").unwrap_or_default().to_owned(),
                );
                pivots.get(&key) == Some(&None)
            }
            "tableSlicerCache" => {
                let column = elem
                    .attr("tableId")
                    .and_then(|id| tables.get(id))
                    .and_then(|columns| columns.get(elem.attr("column")?));
                column.is_none()
            }
            _ => return false,
        };
        had = true;
        has |= !gone;
        changed |= gone;
        gone
    });
    if had && !has {
        return Left::Nothing;
    }
    let mut source = None;
    root.walk_mut(&mut |elem| {
        let local = elem.name().rsplit([':', '}']).next().unwrap_or_default();
        match local {
            "pivotTable" => {
                let key = (
                    elem.attr("tabId").unwrap_or_default().to_owned(),
                    elem.attr("name").unwrap_or_default().to_owned(),
                );
                if let Some(Some(tab)) = pivots.get(&key)
                    && *tab != key.0
                {
                    elem.set_attr("tabId", &**tab);
                    changed = true;
                }
            }
            "tableSlicerCache" => {
                source = elem
                    .attr("tableId")
                    .and_then(|id| tables.get(id)?.get(elem.attr("column")?))
                    .cloned();
            }
            _ => {}
        }
    });
    if let Some(source) = source
        && root.attr("sourceName").is_some_and(|name| name != source)
    {
        root.set_attr("sourceName", source);
        changed = true;
    }
    if changed {
        Left::Changed
    } else {
        Left::AsItWas
    }
}

/// Takes out of the extensions of a sheet or the workbook what links to
/// parts that are gone.
pub(super) fn prune_links(root: &mut Elem, gone: &dyn Fn(&str) -> bool) {
    let Some(extensions) = root.child_mut("x:extLst") else {
        return;
    };
    extensions.items_mut().retain_mut(|item| {
        let Some(extension) = item.as_elem_mut() else {
            return true;
        };
        let mut emptied = false;
        for list in extension.elements_mut() {
            let before = list.elements().count();
            list.items_mut().retain(|item| {
                !item
                    .as_elem()
                    .and_then(|elem| elem.attr("r:id"))
                    .is_some_and(gone)
            });
            emptied |= before > 0 && list.elements().next().is_none();
        }
        !emptied
    });
    if extensions.elements().next().is_none() {
        root.remove("x:extLst");
    }
}

/// Whether a drawing's element is the box of a slicer or timeline that is
/// gone.
fn is_box_of(elem: &Elem, names: &BTreeSet<String>) -> bool {
    elem.any(&|elem| {
        matches!(elem.name(), "sle:slicer" | "tsle:timeslicer")
            && elem.attr("name").is_some_and(|name| names.contains(name))
    })
}

impl Patch<'_, '_> {
    /// Follows the slicers and timelines, once the tables and the pivot
    /// tables are where they belong. Gives the names, in capitals, that the
    /// workbook kept for caches that are gone.
    pub(super) fn slicers(
        &mut self,
        works: &mut [Work],
        pivots: &Pivots,
    ) -> Result<BTreeSet<String>, XlsxError> {
        let mut names = BTreeSet::new();
        let main = self.main().to_owned();
        let caches: Vec<_> = self
            .editor
            .relationships(&main)?
            .into_iter()
            .filter(|rel| {
                rel.kind.ends_with("/slicerCache") || rel.kind.ends_with("/timelineCache")
            })
            .collect();
        if caches.is_empty() {
            return Ok(names);
        }
        let mut tables = Tables::new();
        for work in works.iter().filter(|work| work.alive) {
            for rel in self.editor.relationships(&work.part)? {
                if !rel.kind.ends_with("/table") {
                    continue;
                }
                let Some(tree) = self.tree(&rel.target, &[])? else {
                    continue;
                };
                let columns = tree
                    .root
                    .child("x:tableColumns")
                    .into_iter()
                    .flat_map(|list| list.children_named("x:tableColumn"))
                    .filter_map(|column| {
                        Some((
                            column.attr("id")?.to_owned(),
                            column.attr("name")?.to_owned(),
                        ))
                    })
                    .collect();
                if let Some(id) = tree.root.attr("id") {
                    tables.insert(id.to_owned(), columns);
                }
            }
        }

        // The caches: name, and the relationship that makes it one.
        let mut gone: BTreeMap<String, String> = BTreeMap::new();
        let mut known: BTreeMap<String, String> = BTreeMap::new();
        for rel in &caches {
            let Some(mut tree) = self.tree(&rel.target, &[])? else {
                continue;
            };
            let name = tree.root.attr("name").unwrap_or_default().to_owned();
            known.insert(name.clone(), rel.id.clone());
            match follow_cache(&mut tree.root, pivots, &tables) {
                Left::AsItWas => {}
                Left::Changed => self.editor.put_tree(&rel.target, &tree)?,
                Left::Nothing => {
                    gone.insert(name, rel.id.clone());
                }
            }
        }

        // The boxes, by the cache they are for.
        let (mut before, mut after) = (BTreeSet::new(), BTreeSet::new());
        for work in works.iter_mut() {
            let mut removed = BTreeSet::new();
            let mut unlinked = BTreeSet::new();
            for rel in self.editor.relationships(&work.part)? {
                if !(rel.kind.ends_with("/slicer") || rel.kind.ends_with("/timeline")) {
                    continue;
                }
                let Some(mut tree) = self.tree(&rel.target, &[])? else {
                    continue;
                };
                let count = tree.root.elements().count();
                let alive = work.alive;
                tree.root.items_mut().retain(|item| {
                    let Some(elem) = item.as_elem() else {
                        return true;
                    };
                    let Some(cache) = elem.attr("cache") else {
                        return true;
                    };
                    before.insert(cache.to_owned());
                    if gone.contains_key(cache) {
                        removed.extend(elem.attr("name").map(str::to_owned));
                        return false;
                    }
                    if alive {
                        after.insert(cache.to_owned());
                    }
                    true
                });
                let left = tree.root.elements().count();
                if left == 0 && count > 0 {
                    self.editor.unrelate(&work.part, |r| r.id == rel.id)?;
                    unlinked.insert(rel.id);
                } else if left != count {
                    self.editor.put_tree(&rel.target, &tree)?;
                }
            }
            if !unlinked.is_empty() {
                prune_links(&mut work.tree.root, &|id| unlinked.contains(id));
            }
            if removed.is_empty() || !work.alive {
                continue;
            }
            for rel in self.editor.relationships(&work.part)? {
                if !rel.kind.ends_with("/drawing") || rel.external {
                    continue;
                }
                let Some(mut tree) = self.tree(&rel.target, &[])? else {
                    continue;
                };
                tree.root.items_mut().retain_mut(|item| {
                    let Some(anchor) = item.as_elem_mut().filter(|e| is_box_of(e, &removed)) else {
                        return true;
                    };
                    let group = |elem: &Elem| elem.is("xdr:grpSp");
                    if !anchor.any(&group) {
                        return false;
                    }
                    // Grouped with other shapes, which stay.
                    anchor.prune(&mut |elem| {
                        matches!(elem.name(), "xdr:graphicFrame" | "mc:AlternateContent")
                            && !elem.any(&group)
                            && is_box_of(elem, &removed)
                    });
                    true
                });
                self.editor.put_tree(&rel.target, &tree)?;
            }
        }
        // Those whose boxes went with their sheets.
        for name in before.difference(&after) {
            if let Some(id) = known.get(name) {
                gone.insert(name.clone(), id.clone());
            }
        }
        if !gone.is_empty() {
            self.editor
                .unrelate(&main, |rel| gone.values().any(|id| *id == rel.id))?;
            names.extend(gone.keys().map(|name| name.to_uppercase()));
        }
        Ok(names)
    }
}
