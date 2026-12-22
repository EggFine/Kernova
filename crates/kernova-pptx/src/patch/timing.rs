//! The timeline of a slide (`p:timing`) after its shapes changed.
//!
//! Animations name their shape by its number, and a paragraph in it by its
//! place. What animates something that is gone goes, up to the click it
//! was for; a new paragraph among some that come in one by one comes in as
//! the one before it does.

use kernova_ooxml::tree::{Elem, Item};
use std::collections::{HashMap, HashSet};

/// What do something to a shape.
const EFFECTS: &[&str] = &[
    "p:set",
    "p:anim",
    "p:animClr",
    "p:animEffect",
    "p:animMotion",
    "p:animRot",
    "p:animScale",
    "p:cmd",
    "p:audio",
    "p:video",
];
const NODES: &[&str] = &["p:par", "p:seq", "p:excl"];

/// The paragraphs of a shape whose text changed: the new place of each one
/// it had, and the level of each it has now.
pub(super) struct Moved {
    pub places: Vec<Option<usize>>,
    pub levels: Vec<u8>,
}

/// Lets the timeline of the slide `root` follow its shapes: `alive` are
/// their numbers, and `moved` the paragraphs of those whose text changed.
pub(super) fn follow(root: &mut Elem, alive: &HashSet<u32>, moved: &HashMap<u32, Moved>) {
    // A newer program's timeline can be in alternatives.
    for elem in root.elements_mut() {
        if elem.is("mc:AlternateContent") {
            for branch in elem.elements_mut() {
                in_place(branch, alive, moved);
            }
        }
    }
    in_place(root, alive, moved);
}

fn in_place(holder: &mut Elem, alive: &HashSet<u32>, moved: &HashMap<u32, Moved>) {
    let Some(timing) = holder.child_mut("p:timing") else {
        return;
    };
    let touches = timing.any(&|elem| {
        spid(elem).is_some_and(|id| !alive.contains(&id) || moved.contains_key(&id))
    });
    if !touches {
        return;
    }
    let by_paragraph: HashSet<u32> = timing
        .child("p:bldLst")
        .into_iter()
        .flat_map(|list| list.children_named("p:bldP"))
        .filter(|build| build.attr("build") == Some("p"))
        .filter_map(spid)
        .collect();

    if let Some(list) = timing.child_mut("p:tnLst") {
        renumber_paragraphs(list, moved);
        add_paragraphs(list, moved, &by_paragraph);
        prune(list, alive);
    }
    if let Some(list) = timing.child_mut("p:bldLst") {
        list.items_mut().retain(|item| {
            item.as_elem()
                .and_then(spid)
                .is_none_or(|id| alive.contains(&id))
        });
        if list.elements().next().is_none() {
            timing.remove("p:bldLst");
        }
    }
    let is_empty = |elem: Option<&Elem>| elem.is_none_or(|elem| elem.elements().next().is_none());
    if is_empty(timing.child("p:tnLst")) {
        timing.remove("p:tnLst");
    }
    if is_empty(Some(timing)) {
        holder.remove("p:timing");
    }
}

fn spid(elem: &Elem) -> Option<u32> {
    elem.attr("spid")?.trim().parse().ok()
}

/// The shape an effect is for, and the paragraphs in it.
fn target(effect: &Elem) -> Option<&Elem> {
    let mut target = None;
    for child in effect.elements() {
        let found = match child.name() {
            "p:cBhvr" | "p:cMediaNode" => child.at(&["p:tgtEl", "p:spTgt"]),
            _ => None,
        };
        target = target.or(found);
    }
    target
}

fn range(target: &Elem) -> Option<(usize, usize)> {
    let range = target.at(&["p:txEl", "p:pRg"])?;
    let place = |name: &str| range.attr(name)?.trim().parse::<usize>().ok();
    Some((place("st")?, place("end")?))
}

/// Takes out what is for nothing any more.
fn prune(list: &mut Elem, alive: &HashSet<u32>) {
    let is_dead = |target: &Elem| spid(target).is_some_and(|id| !alive.contains(&id));
    // A click on something that is not there starts nothing.
    list.prune(&mut |elem| {
        elem.is("p:seq")
            && elem.child("p:cTn").is_some_and(|node| {
                node.attr("nodeType") == Some("interactiveSeq")
                    && node.child("p:stCondLst").is_some_and(|conditions| {
                        conditions.any(&|inner| inner.is("p:spTgt") && is_dead(inner))
                    })
            })
    });
    list.prune(&mut |elem| {
        (EFFECTS.contains(&elem.name()) && target(elem).is_some_and(is_dead))
            || (elem.is("p:cond")
                && elem
                    .at(&["p:tgtEl", "p:spTgt"])
                    .is_some_and(is_dead))
    });
    tidy(list);
}

/// Takes out nodes that hold nothing, from the inside.
fn tidy(elem: &mut Elem) {
    for child in elem.elements_mut() {
        tidy(child);
    }
    elem.items_mut().retain(|item| {
        let Some(elem) = item.as_elem() else {
            return true;
        };
        let is_empty = elem.elements().next().is_none();
        match elem.name() {
            "p:childTnLst" | "p:subTnLst" | "p:stCondLst" | "p:endCondLst" | "p:prevCondLst"
            | "p:nextCondLst" => !is_empty,
            name if NODES.contains(&name) => elem
                .child("p:cTn")
                .is_some_and(|node| node.child("p:childTnLst").is_some()),
            _ => true,
        }
    });
}

/// Lets effects on paragraphs follow them; one whose paragraphs are gone is
/// for a shape that is not there.
fn renumber_paragraphs(list: &mut Elem, moved: &HashMap<u32, Moved>) {
    list.walk_mut(&mut |elem| {
        if !elem.is("p:spTgt") {
            return;
        }
        let Some(moved) = spid(elem).and_then(|id| moved.get(&id)) else {
            return;
        };
        if let Some((start, end)) = range(elem) {
            let places: Vec<usize> = (start..=end.min(moved.places.len()))
                .filter_map(|place| moved.places.get(place).copied().flatten())
                .collect();
            let new = places.iter().min().zip(places.iter().max());
            match (new, elem.at_mut(&["p:txEl", "p:pRg"])) {
                (Some((start, end)), Some(range)) => {
                    range.set_attr("st", start.to_string());
                    range.set_attr("end", end.to_string());
                }
                // The end of the text.
                _ if start >= moved.places.len() => {}
                // No shape has this number.
                _ => elem.set_attr("spid", u32::MAX.to_string()),
            }
        }
    });
}

/// Whether an effect somewhere in `node` is for a paragraph of a shape.
fn is_for(node: &Elem, shape: u32, place: usize) -> bool {
    node.any(&|elem| {
        elem.is("p:spTgt") && spid(elem) == Some(shape) && range(elem) == Some((place, place))
    })
}

/// Gives new paragraphs the effects of the ones before them, where a
/// shape's paragraphs come in one by one.
fn add_paragraphs(
    list: &mut Elem,
    moved: &HashMap<u32, Moved>,
    by_paragraph: &HashSet<u32>,
) {
    let mut next = 1;
    list.walk(&mut |elem| {
        if elem.is("p:cTn")
            && let Some(id) = elem.attr("id").and_then(|id| id.trim().parse::<u32>().ok())
        {
            next = next.max(id.saturating_add(1));
        }
    });
    for (shape, moved) in moved {
        if !by_paragraph.contains(shape) {
            continue;
        }
        let mut last = None;
        for place in 0..moved.levels.len() {
            if moved.places.contains(&Some(place)) {
                if list.any(&|node| is_for(node, *shape, place)) {
                    last = Some(place);
                }
            } else if let Some(like) = last {
                let own_click = moved.levels[place] == 0;
                add_like(list, *shape, like, place, own_click, &mut next);
                last = Some(place);
            }
        }
    }
}

/// Adds effects for a new paragraph `place` like those for the paragraph
/// `like`, after them: on a click of their own, or for a paragraph under
/// another one, with it.
fn add_like(
    list: &mut Elem,
    shape: u32,
    like: usize,
    place: usize,
    own_click: bool,
    next: &mut u32,
) {
    // The nodes from the timeline down to the effect: the click, what
    // comes at one time, and the effect itself.
    let Some(sequence) = main_sequence(list) else {
        return;
    };
    let Some(click) = sequence
        .elements()
        .position(|node| NODES.contains(&node.name()) && is_for(node, shape, like))
    else {
        return;
    };
    let Some(mut copy) = sequence.elements().nth(click).cloned() else {
        return;
    };
    keep_only(&mut copy, shape, like);
    copy.walk_mut(&mut |elem| {
        if elem.is("p:cTn") {
            elem.set_attr("id", next.to_string());
            *next += 1;
        } else if elem.is("p:spTgt")
            && spid(elem) == Some(shape)
            && let Some(range) = elem.at_mut(&["p:txEl", "p:pRg"])
        {
            range.set_attr("st", place.to_string());
            range.set_attr("end", place.to_string());
        }
    });
    let has_click = copy.any(&|elem| elem.attr("nodeType") == Some("clickEffect"));
    if own_click && has_click {
        let items = sequence.items_mut();
        let at = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.as_elem().is_some())
            .nth(click)
            .map_or(items.len(), |(at, _)| at + 1);
        items.insert(at, copy.into());
        return;
    }
    // Its effects go beside the ones they are like.
    let mut effects = Vec::new();
    collect_effects(&copy, &mut effects);
    for effect in &mut effects {
        if let Some(node) = effect.child_mut("p:cTn")
            && node.attr("nodeType") == Some("clickEffect")
        {
            node.set_attr("nodeType", "withEffect");
        }
    }
    let click = sequence.elements_mut().nth(click);
    if let Some(click) = click {
        beside(click, shape, like, &mut effects);
    }
}

/// The children of the main sequence of clicks.
fn main_sequence(elem: &mut Elem) -> Option<&mut Elem> {
    if elem.is("p:cTn") && elem.attr("nodeType") == Some("mainSeq") {
        return elem.child_mut("p:childTnLst");
    }
    elem.elements_mut().find_map(main_sequence)
}

/// Whether a node is an effect as somebody chose it.
fn is_effect(elem: &Elem) -> bool {
    elem.is("p:par")
        && elem
            .child("p:cTn")
            .is_some_and(|node| node.attr("presetClass").is_some())
}

/// Leaves out of a click what is not for one paragraph.
fn keep_only(click: &mut Elem, shape: u32, place: usize) {
    click.prune(&mut |elem| is_effect(elem) && !is_for(elem, shape, place));
    tidy(click);
}

fn collect_effects(elem: &Elem, found: &mut Vec<Elem>) {
    for child in elem.elements() {
        if is_effect(child) {
            found.push(child.clone());
        } else {
            collect_effects(child, found);
        }
    }
}

/// Puts effects after the last one for a paragraph.
fn beside(elem: &mut Elem, shape: u32, place: usize, effects: &mut Vec<Elem>) {
    let last = elem.items().iter().rposition(|item| {
        item.as_elem()
            .is_some_and(|elem| is_effect(elem) && is_for(elem, shape, place))
    });
    if let Some(last) = last {
        let new: Vec<Item> = effects.drain(..).map(Item::from).collect();
        elem.items_mut().splice(last + 1..last + 1, new);
        return;
    }
    for child in elem.elements_mut() {
        if !effects.is_empty() {
            beside(child, shape, place, effects);
        }
    }
}
