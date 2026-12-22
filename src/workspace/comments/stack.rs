//! Where the cards go, so that each is by its text and none covers another.

use std::ops::Range;

/// The space between two cards.
pub(super) const GAP: f32 = 8.;

/// The tops of cards whose heights are `heights` and which each want to be
/// at `wanted`, in order from the top.
///
/// The one at `pinned` is where it wants to be, and the others make way for
/// it. All keep within `room`; if they are too many for that they reach past
/// its end, never past its start.
pub(super) fn stack(
    wanted: &[f32],
    heights: &[f32],
    pinned: Option<usize>,
    room: Range<f32>,
) -> Vec<f32> {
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
