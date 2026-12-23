//! The workbook part and the document's properties.

use super::follow::Follow;
use super::sheet::follow_extension_formulas;
use crate::export::{absolute_range, calculation};
use kernova_ooxml::tree::Elem;
use kernova_sheet::formula::parse;
use kernova_sheet::{Calculation, CellRange, CellRef, Metadata, SheetId};
use std::collections::{BTreeSet, HashMap};

const WORKBOOK: &[&str] = &[
    "x:fileVersion",
    "x:fileSharing",
    "x:workbookPr",
    "x:workbookProtection",
    "x:bookViews",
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

/// A sheet that is new in the workbook, and its relationship.
pub(super) struct NewSheet {
    pub id: SheetId,
    pub rel: String,
}

/// Where the sheets are in the workbook's list now.
pub(super) struct Places {
    /// Of each sheet of the source, by its place there.
    pub tabs: Vec<Option<usize>>,
    /// Of each sheet Kernova shows.
    pub sheets: HashMap<SheetId, usize>,
}

/// The numbers that the sheets have in the file for good, wherever they are
/// in its list. New sheets get the next ones.
pub(super) fn numbers(list: &Elem, follow: &Follow<'_>, new: &[NewSheet]) -> HashMap<SheetId, u32> {
    let entries: Vec<Option<u32>> = list
        .children_named("x:sheet")
        .map(|entry| entry.attr("sheetId")?.parse().ok())
        .collect();
    let mut next = entries.iter().flatten().max().copied().unwrap_or(0);
    let mut numbers: HashMap<SheetId, u32> = follow
        .base
        .sheets
        .iter()
        .zip(follow.ids())
        .filter_map(|(sheet, id)| Some((*id, entries.get(sheet.tab).copied().flatten()?)))
        .collect();
    for sheet in follow.now.sheets() {
        if new.iter().any(|new| new.id == sheet.id()) {
            next = next.saturating_add(1);
            numbers.insert(sheet.id(), next);
        }
    }
    numbers
}

/// Brings the list of sheets up to date. `drop` picks the sheets Kernova
/// does not show that are to go.
pub(super) fn update_sheets(
    root: &mut Elem,
    follow: &Follow<'_>,
    new: &[NewSheet],
    drop: &dyn Fn(&Elem) -> bool,
) -> Places {
    let list = root.child_or_insert("x:sheets", WORKBOOK);
    let scope = list.scope().clone();
    let before: Vec<Elem> = list.children_named("x:sheet").cloned().collect();
    let numbers = numbers(list, follow, new);
    // The sheets Kernova shows, by their place in the source.
    let known: Vec<(usize, SheetId)> = follow
        .base
        .sheets
        .iter()
        .zip(follow.ids())
        .map(|(sheet, id)| (sheet.tab, *id))
        .collect();
    // Each entry now, with its place in the source.
    let mut after: Vec<(Option<usize>, Option<SheetId>, Elem)> = Vec::new();
    for sheet in follow.now.sheets() {
        let tab = known
            .iter()
            .find(|(_, id)| *id == sheet.id())
            .map(|(tab, _)| *tab);
        let (mut entry, was_hidden) = match tab {
            Some(tab) => (
                before[tab].clone(),
                follow
                    .base_sheet(sheet.id())
                    .is_some_and(|base| base.hidden()),
            ),
            None => {
                let Some(new) = new.iter().find(|new| new.id == sheet.id()) else {
                    continue;
                };
                let entry = Elem::new(&scope, "x:sheet")
                    .with("name", sheet.name())
                    .with("sheetId", numbers[&sheet.id()].to_string())
                    .with("r:id", &*new.rel);
                (entry, false)
            }
        };
        // A name the file has in a way Kernova had to mend stays.
        let kept = follow
            .base_sheet(sheet.id())
            .is_some_and(|base| base.name() == sheet.name());
        if !kept {
            entry.set_attr("name", sheet.name());
        }
        if sheet.hidden() != was_hidden {
            entry.put_attr("state", sheet.hidden().then_some("hidden"));
        }
        after.push((tab, Some(sheet.id()), entry));
    }
    // The others, chart sheets for one, stay behind the sheet they were
    // behind.
    for (tab, entry) in before.iter().enumerate() {
        if known.iter().any(|(place, _)| *place == tab) || drop(entry) {
            continue;
        }
        let place = (0..tab)
            .rev()
            .find_map(|ahead| after.iter().position(|(from, _, _)| *from == Some(ahead)))
            .map_or(0, |place| place + 1);
        after.insert(place, (Some(tab), None, entry.clone()));
    }
    let places = Places {
        tabs: (0..before.len())
            .map(|tab| after.iter().position(|(from, _, _)| *from == Some(tab)))
            .collect(),
        sheets: after
            .iter()
            .enumerate()
            .filter_map(|(place, (_, id, _))| Some(((*id)?, place)))
            .collect(),
    };
    let unchanged = after.len() == before.len()
        && after
            .iter()
            .enumerate()
            .all(|(place, (from, _, _))| *from == Some(place));
    if unchanged {
        let mut after = after.into_iter();
        for entry in list.elements_mut().filter(|e| e.is("x:sheet")) {
            *entry = after.next().expect("as many as before").2;
        }
    } else {
        list.items_mut().clear();
        for (_, _, entry) in after {
            list.push(entry);
        }
    }
    places
}

/// Which sheet the workbook opens at.
pub(super) fn update_views(root: &mut Elem, follow: &Follow<'_>, places: &Places) {
    let base = &follow.base.workbook;
    let was = base
        .sheet_index(base.active())
        .and_then(|index| follow.ids().get(index).copied());
    let changed = was != Some(follow.now.active());
    let moved = places
        .tabs
        .iter()
        .enumerate()
        .any(|(from, to)| *to != Some(from));
    if !changed && !moved {
        return;
    }
    let active = places
        .sheets
        .get(&follow.now.active())
        .copied()
        .unwrap_or(0);
    let scope = root.scope().clone();
    let views = root.child_or_insert("x:bookViews", WORKBOOK);
    if views.elements().next().is_none() {
        views.push(Elem::new(&scope, "x:workbookView"));
    }
    for (window, view) in views.elements_mut().enumerate() {
        let place = |name: &str| {
            let was = view.attr(name)?.parse::<usize>().ok()?;
            places.tabs.get(was).copied().flatten()
        };
        let first = place("firstSheet").unwrap_or(0);
        let shown = if window == 0 && changed {
            active
        } else {
            place("activeTab").unwrap_or(active)
        };
        if view.attr("firstSheet").is_some() {
            view.set_attr("firstSheet", first.min(shown).to_string());
        }
        if shown != 0 || view.attr("activeTab").is_some() {
            view.set_attr("activeTab", shown.to_string());
        }
    }
}

/// Whether a formula of the file is what the workbook holds as `text`.
fn same(file: &str, text: &str) -> bool {
    file == text || parse(file).is_ok_and(|expr| expr.to_text() == text)
}

/// The names the workbook defines, and those Excel keeps for print areas,
/// titles and filters.
pub(super) fn update_names(
    root: &mut Elem,
    follow: &Follow<'_>,
    places: &Places,
    dropped: &dyn Fn(&Elem) -> bool,
) {
    let scope = root.scope().clone();
    let base = &follow.base.workbook;
    let on = |value: Option<&str>| matches!(value, Some("1" | "true"));
    let main = follow.ids().first().copied().unwrap_or(follow.now.active());
    // The sheet at a place of the source's list, if Kernova shows it.
    let sheet_at = |tab: usize| {
        let index = follow.base.sheets.iter().position(|s| s.tab == tab)?;
        follow.ids().get(index).copied()
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut areas: BTreeSet<SheetId> = BTreeSet::new();
    let mut filters: BTreeSet<SheetId> = BTreeSet::new();
    let mut after: Vec<Elem> = Vec::new();
    let before: Vec<Elem> = root
        .child("x:definedNames")
        .map(|list| list.elements().cloned().collect())
        .unwrap_or_default();
    for mut defined in before.iter().cloned() {
        let name = defined.attr("name").unwrap_or_default().to_owned();
        if dropped(&defined) {
            seen.insert(name.to_uppercase());
            continue;
        }
        let text = defined.text();
        let tab = defined
            .attr("localSheetId")
            .and_then(|tab| tab.parse::<usize>().ok());
        let mut own = main;
        if let Some(tab) = tab {
            let Some(place) = places.tabs.get(tab).copied().flatten() else {
                continue;
            };
            defined.set_attr("localSheetId", place.to_string());
            if let Some(id) = sheet_at(tab) {
                own = id;
            }
        }
        let followed = follow.formula(&text, own);
        let sheet = tab
            .and_then(sheet_at)
            .and_then(|id| Some((id, follow.base_sheet(id)?, follow.now.sheet(id)?)));
        match (name.as_str(), sheet) {
            ("_xlnm.Print_Area", Some((id, was, now))) => {
                let first = followed
                    .split(',')
                    .next()
                    .and_then(|area| area.rsplit_once('!').map(|(_, area)| area.to_owned()))
                    .and_then(|area| area.parse::<CellRange>().ok());
                let (was, now_area) = (was.props().page.print_area, now.props().page.print_area);
                areas.insert(id);
                match now_area {
                    None if was.is_some() => continue,
                    Some(area) if first != Some(area) && was != Some(area) => {
                        defined.set_text(&absolute_range(now.name(), area));
                    }
                    _ => defined.set_text(&followed),
                }
            }
            ("_xlnm._FilterDatabase", Some((id, was, now))) => {
                filters.insert(id);
                match (&was.props().filter, &now.props().filter) {
                    (Some(_), None) => continue,
                    (_, Some(filter)) => {
                        let range = absolute_range(now.name(), filter.range);
                        if !same_place(&followed, &range) {
                            defined.set_text(&range);
                        } else {
                            defined.set_text(&followed);
                        }
                    }
                    _ => defined.set_text(&followed),
                }
            }
            _ => {
                let mine = tab.is_none()
                    && !name.starts_with("_xlnm.")
                    && !on(defined.attr("hidden"))
                    && base.defined_name(&name).is_some();
                if mine {
                    let Some(now) = follow.now.defined_name(&name) else {
                        continue;
                    };
                    seen.insert(name.to_uppercase());
                    if now.name != name {
                        defined.set_attr("name", &*now.name);
                    }
                    let unchanged = base
                        .defined_name(&name)
                        .is_some_and(|was| was.refers_to == now.refers_to)
                        && !follow.moves_formulas();
                    if !unchanged && !same(&followed, &now.refers_to) {
                        defined.set_text(&file_text(&now.refers_to));
                    } else {
                        defined.set_text(&followed);
                    }
                } else {
                    defined.set_text(&followed);
                }
            }
        }
        after.push(defined);
    }
    for defined in follow.now.names() {
        if seen.insert(defined.name.to_uppercase()) {
            let mut elem = Elem::new(&scope, "x:definedName").with("name", &*defined.name);
            elem.set_text(&file_text(&defined.refers_to));
            after.push(elem);
        }
    }
    for sheet in follow.now.sheets() {
        let Some(place) = places.sheets.get(&sheet.id()) else {
            continue;
        };
        let mut add = |name: &str, range: CellRange, hidden: bool| {
            let mut elem = Elem::new(&scope, "x:definedName")
                .with("name", name)
                .with("localSheetId", place.to_string());
            if hidden {
                elem.set_attr("hidden", "1");
            }
            elem.set_text(&absolute_range(sheet.name(), range));
            after.push(elem);
        };
        if let Some(filter) = &sheet.props().filter
            && !filters.contains(&sheet.id())
        {
            add("_xlnm._FilterDatabase", filter.range, true);
        }
        if let Some(area) = sheet.props().page.print_area
            && !areas.contains(&sheet.id())
        {
            add("_xlnm.Print_Area", area, false);
        }
    }
    let unchanged = after.len() == before.len()
        && after
            .iter()
            .zip(&before)
            .all(|(a, b)| a.to_xml() == b.to_xml());
    if unchanged {
        return;
    }
    if after.is_empty() {
        root.remove("x:definedNames");
        return;
    }
    let list = root.child_or_insert("x:definedNames", WORKBOOK);
    list.items_mut().clear();
    for elem in after {
        list.push(elem);
    }
}

fn file_text(text: &str) -> String {
    parse(text).map_or_else(|_| text.to_owned(), |expr| expr.to_file_text())
}

/// Whether two references to a range on one sheet are of the same cells.
fn same_place(a: &str, b: &str) -> bool {
    let range = |text: &str| {
        let (_, range) = text.rsplit_once('!')?;
        range
            .parse::<CellRange>()
            .ok()
            .or_else(|| range.parse::<CellRef>().ok().map(CellRange::cell))
    };
    a == b || (range(a).is_some() && range(a) == range(b))
}

/// Says how the workbook is calculated, where that is changed. If any
/// values are, Excel is to calculate everything again when it opens the
/// file, unless by hand: what Kernova cannot calculate still shows its old
/// value.
pub(super) fn update_calculation(
    root: &mut Elem,
    was: Calculation,
    now: Calculation,
    values_changed: bool,
) {
    if was.from_1904 != now.from_1904 {
        let properties = root.child_or_insert("x:workbookPr", WORKBOOK);
        properties.put_attr("date1904", now.from_1904.then_some("1"));
    }
    let changes = calculation(&was).into_iter().zip(calculation(&now));
    let changes = changes.filter(|((name, was), (_, now))| {
        // Only what is another now, for the file may say more of it than
        // Kernova knows: `calcMode="autoNoTable"`.
        was != now || (*name == "fullCalcOnLoad" && now.is_some() && values_changed)
    });
    let changes: Vec<_> = changes.map(|(_, change)| change).collect();
    if changes.iter().all(|(_, value)| value.is_none()) && root.child("x:calcPr").is_none() {
        return;
    }
    if !changes.is_empty() {
        let calc = root.child_or_insert("x:calcPr", WORKBOOK);
        for (name, value) in changes {
            calc.put_attr(name, value.as_deref());
        }
    }
}

/// Follows what extensions of the workbook part say about cells.
pub(super) fn update_extensions(root: &mut Elem, follow: &Follow<'_>) {
    let own = follow.ids().first().copied().unwrap_or(follow.now.active());
    if follow.moves_formulas()
        && let Some(extensions) = root.child_mut("x:extLst")
    {
        follow_extension_formulas(extensions, follow, own);
    }
}

/// The document's properties that were changed.
pub(super) fn changed_properties<'n>(
    was: &Metadata,
    now: &'n Metadata,
) -> Vec<(&'static str, Option<&'n str>)> {
    [
        ("dc:title", &was.title, &now.title),
        ("dc:creator", &was.author, &now.author),
        ("dc:subject", &was.subject, &now.subject),
        ("cp:keywords", &was.keywords, &now.keywords),
        ("dc:description", &was.description, &now.description),
    ]
    .into_iter()
    .filter(|(_, was, now)| was != now)
    .map(|(name, _, now)| (name, now.as_deref()))
    .collect()
}

/// The list of sheets that Windows shows in a file's properties. Where it
/// lists anything else besides, it is left out: it is only a hint.
pub(super) fn update_titles(root: &mut Elem, follow: &Follow<'_>) {
    let names = |sheets: &[kernova_sheet::Sheet]| -> Vec<String> {
        sheets.iter().map(|sheet| sheet.name().to_owned()).collect()
    };
    let was = names(follow.base.workbook.sheets());
    let now = names(follow.now.sheets());
    if was == now {
        return;
    }
    let titles: Vec<String> = root
        .at(&["ap:TitlesOfParts", "vt:vector"])
        .map(|list| list.elements().map(Elem::text).collect())
        .unwrap_or_default();
    let pairs = root
        .at(&["ap:HeadingPairs", "vt:vector"])
        .map_or(0, |list| list.elements().count());
    let count = root
        .at_mut(&["ap:HeadingPairs", "vt:vector"])
        .and_then(|list| list.elements_mut().nth(1)?.child_mut("vt:i4"));
    match count {
        Some(count) if titles == was && pairs == 2 => {
            count.set_text(&now.len().to_string());
            let list = root
                .at_mut(&["ap:TitlesOfParts", "vt:vector"])
                .expect("it was read");
            let scope = list.scope().clone();
            list.items_mut().clear();
            for name in &now {
                let mut title = Elem::new(&scope, "vt:lpstr");
                title.set_text(name);
                list.push(title);
            }
            list.set_attr("size", now.len().to_string());
        }
        _ => {
            root.remove("ap:HeadingPairs");
            root.remove("ap:TitlesOfParts");
        }
    }
}
