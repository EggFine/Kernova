//! Putting pieces of a part, such as its paragraphs, the rows of a table or
//! the cells of a row, in the order they have now, inside the elements that
//! the file has around them.

use super::atoms::is_head;
use kernova_ooxml::tree::{Elem, Item};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A piece as it goes into the file.
pub(super) struct Node {
    /// Where the piece that it was starts in the part.
    pub was: Option<usize>,
    pub elem: Elem,
    /// Whether it is just as it was.
    pub is_same: bool,
}

struct Atom<'t> {
    item: &'t Item,
    chain: Vec<usize>,
    /// Where it starts, if it is one of the pieces.
    piece: Option<usize>,
}

struct Leaf {
    chain: Vec<usize>,
    item: Item,
    /// The atom it is, if it is just as it was.
    atom: Option<usize>,
}

/// The pieces of an element and all else in it.
struct Taken<'t> {
    atoms: Vec<Atom<'t>>,
    around: HashMap<usize, (&'t Elem, Range<usize>)>,
}

/// What `holder` holds now, besides what says how it is itself. `pieces`
/// tells whether a piece starts at a place; what is in one is not looked at.
pub(super) fn arrange(
    holder: &Elem,
    pieces: &dyn Fn(usize) -> bool,
    nodes: Vec<Node>,
) -> Vec<Item> {
    let mut taken = Taken {
        atoms: Vec::new(),
        around: HashMap::new(),
    };
    taken.take(holder, pieces, &mut Vec::new());
    let atoms = &taken.atoms;
    let place: HashMap<usize, usize> = (atoms.iter().enumerate())
        .filter_map(|(index, atom)| Some((atom.piece?, index)))
        .collect();
    let found: Vec<(usize, usize)> = (nodes.iter().enumerate())
        .filter_map(|(n, node)| Some((n, *place.get(&node.was?)?)))
        .collect();
    let in_order = super::weave::rising(&found);
    let stays: HashSet<usize> = in_order.iter().map(|(_, atom)| *atom).collect();
    let home: HashMap<usize, usize> = in_order.iter().copied().collect();

    // Elements that had pieces and have none now go.
    let mut had: HashSet<usize> = HashSet::new();
    let mut has: HashSet<usize> = HashSet::new();
    for (index, atom) in atoms
        .iter()
        .enumerate()
        .filter(|(_, atom)| atom.piece.is_some())
    {
        had.extend(&atom.chain);
        if stays.contains(&index) {
            has.extend(&atom.chain);
        }
    }
    // A cell of a table within a cell stays, empty, as long as its row does.
    let mut emptied: HashSet<usize> = HashSet::new();
    for (index, atom) in atoms
        .iter()
        .enumerate()
        .filter(|(_, atom)| atom.piece.is_some())
    {
        let cells = atom.chain.windows(2).filter(|pair| {
            let is = |place: &usize, name: &str| taken.around[place].0.is(name);
            is(&pair[0], "w:tr") && is(&pair[1], "w:tc")
        });
        for pair in cells {
            if has.contains(&pair[0]) && !has.contains(&pair[1]) {
                emptied.insert(index);
                has.extend(&atom.chain);
            }
        }
    }

    let mut leaves: Vec<Leaf> = Vec::new();
    let mut next = 0;
    let first_home = in_order.first().map(|(_, atom)| *atom);
    let pass = |leaves: &mut Vec<Leaf>, range: Range<usize>| {
        for index in range {
            let atom = &atoms[index];
            if atom.piece.is_some() {
                if emptied.contains(&index)
                    && let Item::Elem(elem) = atom.item
                {
                    let mut empty = elem.clone();
                    empty.items_mut().retain(|item| item.is("w:pPr"));
                    super::weave::forget_changes(&mut empty);
                    leaves.push(Leaf {
                        chain: atom.chain.clone(),
                        item: empty.into(),
                        atom: None,
                    });
                }
                continue;
            }
            let is_space = matches!(atom.item, Item::Text(_));
            let before = index.checked_sub(1);
            let follows_gone = before
                .is_some_and(|before| atoms[before].piece.is_some() && !stays.contains(&before));
            if is_space && follows_gone {
                continue;
            }
            let gone = |place: &usize| had.contains(place) && !has.contains(place);
            let mut chain = atom.chain.clone();
            if let Some(depth) = chain.iter().position(gone) {
                let is_mark = atom.item.as_elem().is_some_and(|elem| {
                    elem.name().ends_with("Start") || elem.name().ends_with("End")
                });
                if !is_mark {
                    continue;
                }
                chain.truncate(depth);
            }
            let is_whole = chain.len() == atom.chain.len();
            leaves.push(Leaf {
                chain,
                item: atom.item.clone(),
                atom: is_whole.then_some(index),
            });
        }
    };
    for (n, node) in nodes.into_iter().enumerate() {
        if let Some(&index) = home.get(&n) {
            pass(&mut leaves, next..index);
            next = index + 1;
            leaves.push(Leaf {
                chain: atoms[index].chain.clone(),
                item: node.elem.into(),
                atom: node.is_same.then_some(index),
            });
            continue;
        }
        // A new one goes where the one before it is, or else the one after.
        let near = in_order.iter().rev().find(|(before, _)| *before < n);
        let near = near.map(|(_, atom)| *atom).or(first_home);
        let chain = near.map(|near| {
            let around = atoms[near].chain.iter().copied();
            let is_tracked = |place: &usize| {
                let name = taken.around[place].0.name();
                matches!(name, "w:ins" | "w:moveTo" | "w:del" | "w:moveFrom")
            };
            around.filter(|place| !is_tracked(place)).collect()
        });
        leaves.push(Leaf {
            chain: chain.unwrap_or_default(),
            item: node.elem.into(),
            atom: None,
        });
    }
    pass(&mut leaves, next..atoms.len());
    taken.assemble(&leaves, 0)
}

impl<'t> Taken<'t> {
    fn take(&mut self, holder: &'t Elem, pieces: &dyn Fn(usize) -> bool, chain: &mut Vec<usize>) {
        for item in holder.items() {
            let elem = item.as_elem();
            if elem.is_some_and(|elem| is_head(elem.name())) {
                continue;
            }
            let start = elem.map(super::weave::start);
            let piece = start.filter(|start| pieces(*start));
            if let (Some(elem), Some(start), None) = (elem, start, piece)
                && holds(elem, pieces)
            {
                let first = self.atoms.len();
                chain.push(start);
                self.take(elem, pieces, chain);
                chain.pop();
                self.around.insert(start, (elem, first..self.atoms.len()));
                continue;
            }
            self.atoms.push(Atom {
                item,
                chain: chain.clone(),
                piece,
            });
        }
    }

    fn assemble(&self, leaves: &[Leaf], depth: usize) -> Vec<Item> {
        let mut items = Vec::new();
        let mut rest = leaves;
        while let Some(first) = rest.first() {
            let Some(place) = first.chain.get(depth) else {
                items.push(first.item.clone());
                rest = &rest[1..];
                continue;
            };
            let count = (rest.iter())
                .take_while(|leaf| leaf.chain.get(depth) == Some(place))
                .count();
            let (inside, after) = rest.split_at(count);
            rest = after;
            let (elem, atoms) = &self.around[place];
            let is_whole = inside.len() == atoms.len()
                && (inside.iter().zip(atoms.clone())).all(|(leaf, atom)| leaf.atom == Some(atom));
            if is_whole {
                items.push((*elem).clone().into());
                continue;
            }
            if elem.is("mc:AlternateContent") {
                // The other alternatives no longer say the same.
                let read: Vec<Leaf> = (inside.iter())
                    .filter(|leaf| leaf.chain.len() > depth + 1)
                    .map(|leaf| Leaf {
                        chain: leaf.chain.clone(),
                        item: leaf.item.clone(),
                        atom: leaf.atom,
                    })
                    .collect();
                items.extend(self.assemble(&read, depth + 2));
                continue;
            }
            let mut shell = (*elem).clone();
            let end = shell.is("w:tc").then(|| last_paragraph(&shell)).flatten();
            shell
                .items_mut()
                .retain(|item| item.as_elem().is_some_and(|elem| is_head(elem.name())));
            shell.items_mut().extend(self.assemble(inside, depth + 1));
            if shell.is("w:tc") {
                end_with_paragraph(&mut shell, end);
            }
            items.push(shell.into());
        }
        items
    }
}

/// Whether an element holds a piece, at any depth.
fn holds(elem: &Elem, pieces: &dyn Fn(usize) -> bool) -> bool {
    elem.elements()
        .any(|child| pieces(super::weave::start(child)) || holds(child, pieces))
}

/// The paragraph that a cell ends with, without its text.
pub(super) fn last_paragraph(cell: &Elem) -> Option<Elem> {
    let last = cell.elements().next_back();
    let mut empty = last.filter(|last| last.is("w:p"))?.clone();
    empty.items_mut().retain(|item| item.is("w:pPr"));
    super::weave::forget_changes(&mut empty);
    Some(empty)
}

/// Gives a cell the paragraph that it has to end with, which is like the one
/// it ended with.
pub(super) fn end_with_paragraph(cell: &mut Elem, like: Option<Elem>) {
    let last = cell.elements().next_back();
    if !last.is_some_and(|last| last.is("w:p")) {
        let paragraph = like.unwrap_or_else(|| Elem::new(cell.scope(), "w:p"));
        cell.push(paragraph);
    }
}
