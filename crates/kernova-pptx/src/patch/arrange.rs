//! Putting the elements of a slide's shapes into the order and the groups
//! they are in now.
//!
//! The model has a slide's shapes in one row, from the back to the front.
//! In the file they may be in groups, and between them is what the model
//! does not show. A group stays one as long as its shapes are next to each
//! other. A shape that moved away from its group leaves it.

use super::shape::id_of;
use crate::import::shapes::ShapeSource;
use kernova_ooxml::tree::{Elem, Item};
use std::collections::{HashMap, HashSet};

/// What a slide is to show at one place.
#[derive(Clone, Debug)]
pub(super) enum Wanted {
    /// Its own shape of this number, as it was read.
    Own(usize),
    /// Another one like its shape of this number: its element, made to be
    /// a second one.
    Copy(usize, Box<Elem>),
    /// A shape from elsewhere, or a new one.
    Other(Box<Elem>),
}

/// One place in the new order.
struct Entry {
    /// The groups it is in, by their numbers, outermost first.
    groups: Vec<usize>,
    /// Its elements.
    elem: Elem,
    /// The node it is, for one of the slide's own.
    node: Option<usize>,
}

/// The groups and other nodes, by number.
#[derive(Default)]
struct Plan {
    /// Each group's element without its shapes.
    shells: Vec<Elem>,
    /// For each group, and for the tree itself first, what it holds: nodes
    /// by number, and what the model does not show.
    held: Vec<Vec<Held>>,
    /// The group each node of the slide's own is in, with those around it.
    groups_of: Vec<Vec<usize>>,
    elems: Vec<Elem>,
    /// The node of each shape.
    node_of: HashMap<usize, usize>,
    /// How many shapes a node is.
    size_of: Vec<usize>,
}

enum Held {
    Node(usize),
    Group(usize),
    Unknown(Elem),
}

/// Whether the shapes `inside` are all wanted, one after another.
fn is_intact(inside: &[usize], wanted: &[Wanted]) -> bool {
    let Some(start) = wanted
        .iter()
        .position(|w| matches!(w, Wanted::Own(n) if *n == inside[0]))
    else {
        return false;
    };
    inside
        .iter()
        .enumerate()
        .all(|(k, shape)| matches!(wanted.get(start + k), Some(Wanted::Own(n)) if n == shape))
}

impl Plan {
    /// Takes the children of `elem`, whose path is `path`, into what group
    /// number `into` holds. `groups` are the groups around them.
    fn take(
        &mut self,
        elem: &Elem,
        path: &mut Vec<usize>,
        into: usize,
        groups: &[usize],
        sources: &[ShapeSource],
        wanted: &[Wanted],
    ) {
        for (place, child) in elem.elements().enumerate() {
            path.push(place);
            let inside: Vec<usize> = (0..sources.len())
                .filter(|shape| sources[*shape].path.starts_with(path))
                .collect();
            if inside.is_empty() {
                self.held[into].push(Held::Unknown(child.clone()));
            } else if child.is("p:grpSp") {
                let number = self.shells.len();
                let mut shell = child.clone();
                shell.items_mut().clear();
                self.shells.push(shell);
                self.held.push(Vec::new());
                self.held[into].push(Held::Group(number));
                let mut around = groups.to_vec();
                around.push(number);
                self.take(child, path, number, &around, sources, wanted);
            } else if child.is("mc:AlternateContent")
                && inside.len() > 1
                && !is_intact(&inside, wanted)
            {
                // Its shapes go their own ways: what the model read of it
                // is what is left.
                let branch = sources[inside[0]].path[path.len()];
                if let Some(chosen) = child.elements().nth(branch) {
                    path.push(branch);
                    self.take(chosen, path, into, groups, sources, wanted);
                    path.pop();
                }
            } else {
                let node = self.elems.len();
                self.elems.push(child.clone());
                self.groups_of.push(groups.to_vec());
                self.size_of.push(inside.len());
                self.held[into].push(Held::Node(node));
                for shape in inside {
                    self.node_of.insert(shape, node);
                }
            }
            path.pop();
        }
    }
}

/// Rebuilds the shape tree `tree`, whose shapes are where `sources` says,
/// to hold what is `wanted`. Gives the numbers of the groups that hold
/// something else than they did.
pub(super) fn arrange(
    tree: &mut Elem,
    sources: &[ShapeSource],
    mut wanted: Vec<Wanted>,
) -> HashSet<u32> {
    let mut plan = Plan::default();
    // Group number 0 is the tree.
    let mut shell = tree.clone();
    shell.items_mut().clear();
    plan.shells.push(shell);
    plan.held.push(Vec::new());
    plan.take(tree, &mut Vec::new(), 0, &[], sources, &wanted);

    let mut entries = Vec::new();
    let mut skip = 0;
    for want in wanted.drain(..) {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let of = |plan: &Plan, shape: usize| {
            let node = plan.node_of.get(&shape).copied()?;
            Some((node, plan.groups_of[node].clone()))
        };
        entries.push(match want {
            Wanted::Own(shape) => {
                let Some((node, groups)) = of(&plan, shape) else {
                    continue;
                };
                skip = plan.size_of[node] - 1;
                Entry {
                    groups,
                    elem: plan.elems[node].clone(),
                    node: Some(node),
                }
            }
            Wanted::Copy(shape, elem) => Entry {
                groups: of(&plan, shape).map_or_else(Vec::new, |(_, groups)| groups),
                elem: *elem,
                node: None,
            },
            Wanted::Other(elem) => Entry {
                groups: Vec::new(),
                elem: *elem,
                node: None,
            },
        });
    }

    let highest = entries.iter().map(|entry| highest_id(&entry.elem));
    let mut build = Build {
        plan: &plan,
        next: 1 + highest.max().unwrap_or(1).max(highest_id(tree)),
        done: vec![false; plan.shells.len()],
        changed: HashSet::new(),
    };
    build.settle_groups(&mut entries, 0);
    *tree = build.group(0, &entries, 0, true);
    build.changed
}

/// The highest number a shape has.
pub(super) fn highest_id(tree: &Elem) -> u32 {
    let mut highest = 1;
    tree.walk(&mut |elem| {
        if (elem.is("p:cNvPr") || elem.is("p14:cNvPr"))
            && let Some(id) = elem.attr("id").and_then(|id| id.trim().parse::<u32>().ok())
        {
            highest = highest.max(id);
        }
    });
    highest.min(u32::MAX / 2)
}

struct Build<'p> {
    plan: &'p Plan,
    next: u32,
    /// The groups that were written; a second time is a copy.
    done: Vec<bool>,
    changed: HashSet<u32>,
}

/// Stretches of entries that are in one group at `depth`, or in none.
fn runs(entries: &[Entry], depth: usize) -> Vec<(Option<usize>, std::ops::Range<usize>)> {
    let mut found: Vec<(Option<usize>, std::ops::Range<usize>)> = Vec::new();
    for (n, entry) in entries.iter().enumerate() {
        let group = entry.groups.get(depth).copied();
        match found.last_mut() {
            Some((last, range)) if group.is_some() && *last == group => range.end = n + 1,
            _ => found.push((group, n..n + 1)),
        }
    }
    found
}

impl Build<'_> {
    /// Takes single shapes that got away from their group out of it.
    fn settle_groups(&self, entries: &mut [Entry], depth: usize) {
        let found = runs(entries, depth);
        for (group, range) in found {
            let Some(group) = group else { continue };
            let largest = runs(entries, depth)
                .into_iter()
                .filter(|(other, _)| *other == Some(group))
                .map(|(_, range)| range)
                .max_by_key(|range| (range.len(), usize::MAX - range.start));
            if range.len() == 1 && largest.is_some_and(|largest| largest != range) {
                let entry = &mut entries[range.start];
                for group in entry.groups.split_off(depth).into_iter().rev() {
                    let props = self.plan.held[group].iter().find_map(|held| match held {
                        Held::Unknown(elem) if elem.is("p:grpSpPr") => Some(elem),
                        _ => None,
                    });
                    if let Some(props) = props {
                        own_fill(&mut entry.elem, props);
                    }
                }
                continue;
            }
            self.settle_groups(&mut entries[range], depth + 1);
        }
    }

    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    /// The element of a group with the entries that are in it.
    fn group(&mut self, number: usize, entries: &[Entry], depth: usize, first: bool) -> Elem {
        let mut elem = self.plan.shells[number].clone();
        let mut children: Vec<Item> = Vec::new();
        // Which of the group's own is where, for what comes after it.
        let mut place_of: HashMap<(bool, usize), usize> = HashMap::new();
        for (group, range) in runs(entries, depth) {
            match group {
                Some(group) => {
                    let first = !std::mem::replace(&mut self.done[group], true);
                    place_of.entry((true, group)).or_insert(children.len());
                    let inner = self.group(group, &entries[range], depth + 1, first);
                    children.push(inner.into());
                }
                None => {
                    let entry = &entries[range.start];
                    if let Some(node) = entry.node {
                        place_of.insert((false, node), children.len());
                    }
                    children.push(entry.elem.clone().into());
                }
            }
        }
        let mut unknown: Vec<(usize, Item)> = Vec::new();
        let mut after = 0;
        let mut last = Vec::new();
        for held in &self.plan.held[number] {
            match held {
                Held::Node(node) => {
                    after = place_of
                        .get(&(false, *node))
                        .map_or(after, |place| place + 1);
                }
                Held::Group(group) => {
                    after = place_of
                        .get(&(true, *group))
                        .map_or(after, |place| place + 1);
                }
                Held::Unknown(known) if known.is("p:extLst") => last.push(known.clone().into()),
                Held::Unknown(known) => {
                    let is_props = known.is("p:nvGrpSpPr") || known.is("p:grpSpPr");
                    if is_props || first {
                        unknown.push((if is_props { 0 } else { after }, known.clone().into()));
                    }
                }
            }
        }
        let mut items: Vec<Item> = Vec::new();
        // They are not in order of their places if shapes changed theirs.
        unknown.sort_by_key(|(place, _)| *place);
        let mut waiting = unknown.into_iter().peekable();
        for (n, child) in children.into_iter().enumerate() {
            while let Some((_, item)) = waiting.next_if(|(place, _)| *place <= n) {
                items.push(item);
            }
            items.push(child);
        }
        items.extend(waiting.map(|(_, item)| item));
        items.extend(last);
        *elem.items_mut() = items;
        if !first {
            let id = self.id();
            if let Some(props) = super::shape::non_visual(&mut elem) {
                props.set_attr("id", id.to_string());
                forget_creation(props);
            }
        }
        let held: Vec<(bool, usize)> = self.plan.held[number]
            .iter()
            .filter_map(|held| match held {
                Held::Node(node) => Some((false, *node)),
                Held::Group(group) => Some((true, *group)),
                Held::Unknown(_) => None,
            })
            .collect();
        let holds: Vec<Option<(bool, usize)>> = runs(entries, depth)
            .into_iter()
            .map(|(group, range)| match group {
                Some(group) => Some((true, group)),
                None => Some((false, entries[range.start].node?)),
            })
            .collect();
        let is_same =
            holds.len() == held.len() && held.iter().all(|one| holds.contains(&Some(*one)));
        if !is_same && let Some(id) = id_of(&elem) {
            self.changed.insert(id);
        }
        elem
    }
}

/// Gives a shape that is filled as its group is the fill itself: `props`
/// are the group's.
pub(super) fn own_fill(elem: &mut Elem, props: &Elem) {
    let fill = props
        .elements()
        .find(|fill| fill.name().starts_with("a:") && fill.name().ends_with("Fill"));
    let Some(fill) = fill else {
        return;
    };
    elem.walk_mut(&mut |inner| {
        if matches!(inner.name(), "p:spPr" | "a:ln" | "a:rPr") {
            for slot in inner.items_mut() {
                if slot.is("a:grpFill") {
                    *slot = fill.clone().into();
                }
            }
        }
    });
}

/// Takes off the id that says when a shape was made: a copy is another
/// one.
pub(super) fn forget_creation(props: &mut Elem) {
    if let Some(list) = props.child_mut("a:extLst") {
        list.items_mut().retain(|item| {
            !item
                .as_elem()
                .is_some_and(|ext| ext.child("a16:creationId").is_some())
        });
        if list.elements().next().is_none() {
            props.remove("a:extLst");
        }
    }
}

/// Makes a second shape of an element: new numbers from `next` on, and what
/// refers to them within it follows.
pub(super) fn renumber(elem: &mut Elem, next: &mut u32) {
    let mut numbers: HashMap<String, String> = HashMap::new();
    elem.walk_mut(&mut |inner| {
        if inner.is("p:cNvPr") || inner.is("p14:cNvPr") {
            let old = inner.attr("id").unwrap_or_default().to_owned();
            // The alternatives of one shape have one number.
            let new = numbers.entry(old).or_insert_with(|| {
                *next += 1;
                (*next - 1).to_string()
            });
            inner.set_attr("id", new.clone());
            forget_creation(inner);
        }
    });
    elem.walk_mut(&mut |inner| {
        if (inner.is("a:stCxn") || inner.is("a:endCxn"))
            && let Some(new) = inner.attr("id").and_then(|id| numbers.get(id)).cloned()
        {
            inner.set_attr("id", new);
        }
    });
}

/// Lets go of connections to shapes that are not on the slide any more.
pub(super) fn release_connectors(tree: &mut Elem) {
    let mut numbers = HashSet::new();
    tree.walk(&mut |elem| {
        if elem.is("p:cNvPr")
            && let Some(id) = elem.attr("id")
        {
            numbers.insert(id.to_owned());
        }
    });
    tree.prune(&mut |elem| {
        (elem.is("a:stCxn") || elem.is("a:endCxn"))
            && !elem.attr("id").is_some_and(|id| numbers.contains(id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_ooxml::tree::Tree;

    /// A tree of shapes written as letters, with groups in brackets and
    /// what the model does not show in capitals.
    fn tree(text: &str) -> (Elem, Vec<ShapeSource>) {
        let mut xml = String::from(
            "<p:spTree xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:nvGrpSpPr><p:cNvPr id=\"1\"/></p:nvGrpSpPr><p:grpSpPr/>",
        );
        let mut id = 1;
        for ch in text.chars() {
            id += 1;
            match ch {
                '[' => xml.push_str(&format!(
                    "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"g\"/></p:nvGrpSpPr><p:grpSpPr/>"
                )),
                ']' => xml.push_str("</p:grpSp>"),
                ch => xml.push_str(&format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{ch}\"/></p:nvSpPr></p:sp>"
                )),
            }
        }
        xml.push_str("</p:spTree>");
        let root = Tree::parse(xml.as_bytes(), &[]).unwrap().root;
        fn find(elem: &Elem, path: &mut Vec<usize>, found: &mut Vec<ShapeSource>) {
            for (n, child) in elem.elements().enumerate() {
                path.push(n);
                if child.is("p:grpSp") {
                    find(child, path, found);
                } else if name(child).is_some_and(|name| name.chars().all(char::is_lowercase)) {
                    found.push(ShapeSource {
                        path: path.clone(),
                        card: false,
                        levels: None,
                    });
                }
                path.pop();
            }
        }
        let mut found = Vec::new();
        find(&root, &mut Vec::new(), &mut found);
        (root, found)
    }

    fn name(elem: &Elem) -> Option<String> {
        let nv = elem.elements().next()?.child("p:cNvPr")?;
        nv.attr("name").map(str::to_owned)
    }

    fn show(elem: &Elem) -> String {
        elem.elements()
            .filter_map(|child| match child.name() {
                "p:grpSp" => Some(format!("[{}]", show(child))),
                "p:sp" => name(child),
                _ => None,
            })
            .collect()
    }

    /// Shapes by letter, `+` for a new one, and a digit for a copy of the
    /// letter after it.
    fn arranged(from: &str, to: &str) -> String {
        let (mut root, sources) = tree(from);
        let letters: Vec<char> = from.chars().filter(|c| c.is_lowercase()).collect();
        let place = |ch: char| letters.iter().position(|c| *c == ch).unwrap();
        let made = |name: &str| {
            let markup =
                format!("<p:sp><p:nvSpPr><p:cNvPr id=\"99\" name=\"{name}\"/></p:nvSpPr></p:sp>");
            let Some(Item::Elem(elem)) = root.fragment(&markup, "").into_iter().next() else {
                panic!()
            };
            Box::new(elem)
        };
        let mut wanted = Vec::new();
        let mut copy = false;
        for ch in to.chars() {
            match ch {
                '2' => copy = true,
                '+' => wanted.push(Wanted::Other(made("+"))),
                ch if std::mem::take(&mut copy) => {
                    wanted.push(Wanted::Copy(place(ch), made(&format!("{ch}'"))));
                }
                ch => wanted.push(Wanted::Own(place(ch))),
            }
        }
        arrange(&mut root, &sources, wanted);
        let mut ids = HashSet::new();
        root.walk(&mut |elem| {
            if elem.is("p:cNvPr") && elem.attr("id") != Some("99") {
                assert!(ids.insert(elem.attr("id").unwrap().to_owned()));
            }
        });
        assert_eq!(root.elements().next().unwrap().name(), "p:nvGrpSpPr");
        show(&root)
    }

    #[test]
    fn shapes_go_where_they_are_wanted() {
        assert_eq!(arranged("abc", "cab"), "cab");
        assert_eq!(arranged("abc", "a+b2bc"), "a+bb'c");
        assert_eq!(arranged("aXbYc", "ac"), "aXYc");
        assert_eq!(arranged("XabY", "ba"), "XbYa");
        assert_eq!(arranged("aXb", ""), "X");
    }

    #[test]
    fn groups_stay_while_their_shapes_are_together() {
        assert_eq!(arranged("a[bcd]e", "eabcd"), "ea[bcd]");
        assert_eq!(arranged("a[bcd]e", "abde"), "a[bd]e");
        assert_eq!(arranged("a[bcd]e", "ae"), "ae");
        assert_eq!(arranged("a[bcd]e", "abe"), "a[b]e");
        // A copy made in a group stays in it.
        assert_eq!(arranged("a[bcd]e", "ab2bcde"), "a[bb'cd]e");
        // One brought to the front leaves it.
        assert_eq!(arranged("a[bcd]e", "acdeb"), "a[cd]eb");
        // Halves that got apart are two groups.
        assert_eq!(arranged("a[bcdf]e", "abcedf"), "a[bc]e[df]");
        assert_eq!(arranged("[a[bXc]d]e", "acbde"), "[a[cbX]d]e");
        assert_eq!(arranged("[a[bc]d]e", "adebc"), "[ad]e[[bc]]");
        assert_eq!(arranged("[a[bc]d]e", "acdeb"), "[a[c]d]eb");
    }
}
