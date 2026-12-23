//! Where the cards go, so that each is by its text and none covers another.

use std::ops::Range;

/// The space between two cards.
pub const GAP: f32 = 8.;

/// The tops of cards whose heights are `heights` and which each want to be
/// at `wanted`, in order from the top.
///
/// The one at `pinned` is where it wants to be, and the others make way for
/// it. All keep within `room`; if they are too many for that they reach past
/// its end, never past its start.
pub fn stack(wanted: &[f32], heights: &[f32], pinned: Option<usize>, room: Range<f32>) -> Vec<f32> {
    let mut tops = wanted.to_vec();
    push_down(&mut tops, heights, 0, room.start);
    if let Some(pinned) = pinned {
        tops[pinned] = wanted[pinned].max(room.start);
        push_up(&mut tops, heights, pinned);
        tops[pinned + 1..].copy_from_slice(&wanted[pinned + 1..]);
        push_down(&mut tops, heights, pinned + 1, room.start);
    }
    if let Some(last) = tops.len().checked_sub(1) {
        tops[last] = tops[last].min(room.end - heights[last]);
        push_up(&mut tops, heights, last);
    }
    push_down(&mut tops, heights, 0, room.start);
    tops
}

/// The furthest a note goes from where it wants to be.
const FAR: f32 = 90.;

/// The space between two notes.
const NOTE_GAP: f32 = 4.;

/// Where notes as high as `heights` go among cards that are at `cards` already,
/// each from its top to its bottom: as near as they can to where they want
/// to be, in order from the top. The cards stay where they are. A note that
/// finds no room near where it belongs is left out.
pub fn fit_between(
    wanted: &[f32],
    heights: &[f32],
    cards: &[Range<f32>],
    room: Range<f32>,
) -> Vec<Option<f32>> {
    let mut taken: Vec<_> = (cards.iter())
        .map(|card| card.start - NOTE_GAP..card.end + NOTE_GAP)
        .collect();
    let mut places = Vec::with_capacity(wanted.len());
    for (wanted, height) in wanted.iter().zip(heights) {
        let is_free = |top: f32| {
            let is_in = top >= room.start && top + height <= room.end;
            is_in && (taken.iter()).all(|other| top >= other.end || top + height <= other.start)
        };
        let beside = (taken.iter()).flat_map(|other| [other.end, other.start - height]);
        let nearest = std::iter::once(*wanted)
            .chain(beside)
            .filter(|top| (top - wanted).abs() <= FAR && is_free(*top))
            .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()));
        taken.extend(nearest.map(|top| top - NOTE_GAP..top + height + NOTE_GAP));
        places.push(nearest);
    }
    places
}

/// Moves the cards from `first` on down off the ones above them.
fn push_down(tops: &mut [f32], heights: &[f32], first: usize, start: f32) {
    for at in first..tops.len() {
        let least = match at.checked_sub(1) {
            Some(above) => tops[above] + heights[above] + GAP,
            None => start,
        };
        tops[at] = tops[at].max(least);
    }
}

/// Moves the cards above `last` up off the ones below them.
fn push_up(tops: &mut [f32], heights: &[f32], last: usize) {
    for at in (0..last).rev() {
        tops[at] = tops[at].min(tops[at + 1] - GAP - heights[at]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Range<f32> = 0.0..1000.;

    #[test]
    fn cards_with_room_are_by_their_text() {
        assert_eq!(stack(&[10., 200.], &[50., 50.], None, ROOM), [10., 200.]);
    }

    #[test]
    fn cards_in_each_others_way_move_down() {
        assert_eq!(
            stack(&[10., 20., 300.], &[50., 50., 50.], None, ROOM),
            [10., 68., 300.]
        );
    }

    #[test]
    fn the_one_at_work_in_keeps_its_place_and_the_others_make_way() {
        let tops = stack(&[100., 110., 120.], &[50., 50., 50.], Some(1), ROOM);
        assert_eq!(tops, [52., 110., 168.]);
        let tops = stack(&[100., 110., 120.], &[50., 50., 50.], Some(2), ROOM);
        assert_eq!(tops, [4., 62., 120.]);
    }

    #[test]
    fn none_is_where_it_cannot_be_scrolled_to() {
        let tops = stack(&[10., 10., 10.], &[50., 50., 50.], Some(2), ROOM);
        assert_eq!(tops, [0., 58., 116.], "not above the first page");
        let tops = stack(&[950., 960.], &[50., 50.], None, ROOM);
        assert_eq!(tops, [892., 950.], "nor below the last one");
        let tops = stack(&[0., 0., 0.], &[400., 400., 400.], None, ROOM);
        assert_eq!(tops, [0., 408., 816.], "unless there are too many");
    }

    #[test]
    fn notes_give_way_to_cards_and_keep_near_their_text() {
        let cards = [100.0..200., 240.0..300.];
        let fit = |wanted: &[f32]| fit_between(wanted, &[20.; 2], &cards, ROOM);
        let at = |tops: &[f32]| tops.iter().map(|top| Some(*top)).collect::<Vec<_>>();
        assert_eq!(fit(&[10., 40.]), at(&[10., 40.]), "nothing is in the way");
        assert_eq!(fit(&[110.]), at(&[76.]), "above a card, which is nearer");
        assert_eq!(fit(&[190.]), at(&[204.]), "or below it");
        assert_eq!(fit(&[0., 0.]), at(&[0., 24.]), "and not over each other");
        assert_eq!(fit(&[195., 196.]), [Some(204.), None], "none is far away");
        assert_eq!(fit_between(&[500.], &[20.], &[0.0..1000.], ROOM), [None]);
    }

    #[test]
    fn cards_never_cover_each_other() {
        // Every small arrangement of four cards.
        for places in 0..4_u32.pow(4) {
            let wanted: Vec<f32> = (0..4)
                .map(|at| (places / 4_u32.pow(at) % 4) as f32 * 30.)
                .scan(0., |top, step| {
                    *top += step;
                    Some(*top)
                })
                .collect();
            for pinned in [None, Some(0), Some(1), Some(2), Some(3)] {
                let heights = [40., 90., 20., 60.];
                let tops = stack(&wanted, &heights, pinned, 0.0..300.);
                assert!(tops[0] >= 0.);
                for at in 1..4 {
                    assert!(tops[at] >= tops[at - 1] + heights[at - 1] + GAP - 0.01);
                }
            }
        }
    }
}
