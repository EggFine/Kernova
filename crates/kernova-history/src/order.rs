//! Lists that two edits change at once, such as the slides of a presentation
//! or the shapes on one.

/// The list `start` once each of two edits has made another of it. What
/// either took out is gone. What either put in or moved comes after what it
/// was put after; where that is one place for both, what `first` put there
/// comes first. Of an id that both moved, `second_wins` says whether it goes
/// where `second` put it.
///
/// With one of the two left as `start`, this is the other. Two who agree on
/// which edit is `first`, and on who wins, get the same list.
pub fn merged_order<I: Copy + Eq>(
    start: &[I],
    first: &[I],
    second: &[I],
    second_wins: bool,
) -> Vec<I> {
    let gone = |id: &I| start.contains(id) && !(first.contains(id) && second.contains(id));
    let moves = [moved(start, first), moved(start, second)];
    let still = |id: &&I| !gone(id) && !moves.iter().any(|moved| moved.contains(id));
    let mut order: Vec<I> = start.iter().filter(still).copied().collect();
    // Each goes right after what it comes after, and so before what was put
    // there already: the second edit's are put in first.
    for (list, own, others, wins) in [
        (second, &moves[1], &moves[0], second_wins),
        (first, &moves[0], &moves[1], !second_wins),
    ] {
        for (index, id) in list.iter().enumerate() {
            let is_moved = own.contains(id) && (wins || !others.contains(id));
            if gone(id) || start.contains(id) && !is_moved {
                continue;
            }
            let mut before = list[..index].iter().rev();
            let after = before.find_map(|id| order.iter().position(|there| there == id));
            order.insert(after.map_or(0, |at| at + 1), *id);
        }
    }
    order
}

/// As few ids as can be that, moved, turn the order of `old` into that of
/// `new`, of those both have.
fn moved<I: Copy + Eq>(old: &[I], new: &[I]) -> Vec<I> {
    // Where those that both have were, in the order they are in now.
    let was = |id: &I| old.iter().position(|other| other == id);
    let places: Vec<(I, usize)> = (new.iter())
        .filter_map(|id| Some((*id, was(id)?)))
        .collect();
    if places.is_sorted_by_key(|(_, place)| *place) {
        return Vec::new();
    }
    // The longest run of places that goes up stays; `best[i]` is the length
    // of the one that ends with `i`, and what comes before `i` in it.
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(places.len());
    for (i, (_, place)) in places.iter().enumerate() {
        let before = (0..i).filter(|j| places[*j].1 < *place);
        let longest = before.max_by_key(|j| (best[*j].0, usize::MAX - j));
        best.push((longest.map_or(1, |j| best[j].0 + 1), longest));
    }
    let mut stays = vec![false; places.len()];
    let mut at = (0..places.len()).max_by_key(|i| (best[*i].0, usize::MAX - i));
    while let Some(i) = at {
        stays[i] = true;
        at = best[i].1;
    }
    let moved = places.iter().zip(stays).filter(|(_, stays)| !stays);
    moved.map(|((id, _), _)| *id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(first: &str, second: &str) -> String {
        let chars = |text: &str| text.chars().collect::<Vec<_>>();
        let order = merged_order(&chars("abcdef"), &chars(first), &chars(second), false);
        order.into_iter().collect()
    }

    #[test]
    fn both_get_what_they_did() {
        assert_eq!(merged("abcdef", "abcdef"), "abcdef");
        // One of them alone.
        for list in ["", "fabcde", "xaybfecd", "fedcba", "bcz"] {
            assert_eq!(merged(list, "abcdef"), list);
            assert_eq!(merged("abcdef", list), list);
        }
        // Runs put in at one place stay together.
        assert_eq!(merged("abXYcdef", "abZWcdef"), "abXYZWcdef");
        // What something was put after has gone.
        assert_eq!(merged("abdef", "abcXdef"), "abXdef");
        // Two different ones are moved, and one that both move.
        assert_eq!(merged("bcadef", "abcfde"), "bcafde");
        assert_eq!(merged("bacdef", "bcdefa"), "bacdef");
        // One is moved and the other taken out.
        assert_eq!(merged("bcdefa", "bcdef"), "bcdef");
    }
}
