//! What becomes of two changes made to a presentation at the same time.
//!
//! Where the two touch the same thing:
//!
//! - of one setting, the one of [`Priority::wins`] stays; where a shape is,
//!   how big it is, its fill, its line and its effects are settings of their
//!   own;
//! - what is changed on a slide or a shape that is taken out goes with it;
//! - letters typed into one text both stay, see [`crate::TextDelta`];
//! - slides and shapes that both put in at one place, or move, all find
//!   theirs, see [`merged_order`];
//! - a shape that becomes something else, such as a picture, does so
//!   whatever is done to what it was;
//! - rows and columns that both put in a table are both there; what is
//!   changed in one that is taken out goes with it, and cells are not merged
//!   into one that does;
//! - of two merged cells that overlap, those of [`Priority::wins`] stay;
//! - a comment put on a shape that is taken off stays where that was;
//! - a picture's data stays while something shows it.

use crate::attribute::ShapeAttribute;
use crate::lines::{Place, lines_meet, part_meets_line, text_meets_line};
use crate::step::{Known, Listed, Step, TextPlace, push_joined};
use crate::{CommentChange, CommentPlace, Shape, ShapeId, ShapeKind, SlideId, Transaction};
use kernova_history::{
    Attribute, Change, Clash, Meets, Met, Priority, Side, meet_or_drop, merged_order,
};
use kernova_shapes::{TextDelta, meet_texts};

impl Transaction {
    /// This transaction and another, both made to the same presentation
    /// without knowing of each other, each as it is after the other.
    /// Applying either one and then what this gives for the other leads to
    /// the same presentation.
    pub fn meet(&self, other: &Transaction, priority: Priority) -> (Transaction, Transaction) {
        let (a, b) = meet_or_drop(&self.steps, &other.steps, priority);
        let with = |one: &Transaction, steps| Transaction {
            origin: one.origin,
            steps,
        };
        (with(self, a), with(other, b))
    }
}

type Result = std::result::Result<Met<Step>, Clash>;

/// The first is part of what the second takes away or puts something else in
/// the place of.
pub(crate) fn gone_with(second: Step) -> Met<Step> {
    Met {
        a: Vec::new(),
        b: vec![second],
        lost: (true, false),
    }
}

/// Of two that cannot both hold, one is taken back for the other.
fn instead(a: &Step, b: &Step, wins: Side) -> Met<Step> {
    let after = |gone: &Step, made: &Step| vec![gone.inverted(), made.clone()];
    match wins {
        Side::A => Met {
            a: after(b, a),
            b: Vec::new(),
            lost: (false, true),
        },
        Side::B => Met {
            a: Vec::new(),
            b: after(a, b),
            lost: (true, false),
        },
    }
}

impl Meets for Step {
    fn rank(&self) -> u8 {
        match self {
            Step::Text { .. } => 0,
            Step::SetShape { .. } => 1,
            Step::SetSlide { .. } => 2,
            Step::Line { .. } => 3,
            Step::Comment { .. } => 4,
            Step::Shapes { .. } => 5,
            Step::Slides(_) => 6,
            Step::SetSlideSize(_) => 7,
            Step::SetMeta(_) => 8,
            Step::SetTheme(_) => 9,
            Step::SetImage { .. } => 10,
        }
    }

    fn inverted(&self) -> Step {
        Step::inverted(self)
    }

    fn push(steps: &mut Vec<Step>, step: Step) {
        push_joined(steps, step);
    }

    fn meet(&self, other: &Step, priority: Priority) -> Result {
        let both = || Ok(Met::both(self.clone(), other.clone()));
        match (self, other) {
            (
                Step::Text {
                    slide,
                    place,
                    delta,
                },
                Step::Text {
                    slide: other_slide,
                    place: other_place,
                    delta: other_delta,
                },
            ) if (slide, place) == (other_slide, other_place) => {
                let met = meet_texts(delta, other_delta, priority);
                let step = |delta: TextDelta| {
                    let step = (!delta.is_empty()).then_some(Step::Text {
                        slide: *slide,
                        place: *place,
                        delta,
                    });
                    step.into_iter().collect()
                };
                Ok(Met {
                    a: step(met.a),
                    b: step(met.b),
                    lost: met.lost,
                })
            }
            (
                Step::Text { place, delta, .. },
                Step::SetShape {
                    slide,
                    shape,
                    change,
                },
            ) => match (place, &change.old) {
                (TextPlace::Shape(own) | TextPlace::Cell(own, ..), ShapeAttribute::Kind(old))
                    if own == shape =>
                {
                    let mut was = of_kind(old);
                    if !was.make_text(*place, delta) {
                        return Err(Clash::Loses(Side::A));
                    }
                    Ok(gone_with(Step::SetShape {
                        slide: *slide,
                        shape: *shape,
                        change: kind_from(was, change),
                    }))
                }
                _ => both(),
            },
            (
                Step::SetShape {
                    slide,
                    shape,
                    change: one,
                },
                Step::SetShape {
                    shape: other_shape,
                    change: two,
                    ..
                },
            ) if shape == other_shape => {
                let set = |change: Box<Change<ShapeAttribute>>| Step::SetShape {
                    slide: *slide,
                    shape: *shape,
                    change,
                };
                shape_meets(self, other, (one, two), set, priority)
            }
            (
                Step::Text {
                    place: TextPlace::Cell(own, row, column),
                    delta,
                    ..
                },
                Step::Line {
                    slide,
                    shape,
                    change,
                },
            ) if own == shape => {
                let place = Place {
                    slide: *slide,
                    shape: *shape,
                };
                text_meets_line(place, (*row, *column), delta, change)
            }
            (
                Step::SetShape {
                    shape: own,
                    change: part,
                    ..
                },
                Step::Line {
                    slide,
                    shape,
                    change: line,
                },
            ) if own == shape => {
                let place = Place {
                    slide: *slide,
                    shape: *shape,
                };
                let ShapeAttribute::Kind(old) = &part.old else {
                    return part_meets_line(place, part, line);
                };
                let mut was = of_kind(old);
                if !was.make_line(line) {
                    return Err(Clash::Loses(Side::B));
                }
                Ok(Met {
                    a: vec![place.set(*kind_from(was, part))],
                    b: Vec::new(),
                    lost: (false, true),
                })
            }
            (
                Step::Line {
                    slide,
                    shape,
                    change: one,
                },
                Step::Line {
                    shape: other_shape,
                    change: two,
                    ..
                },
            ) if shape == other_shape => {
                let place = Place {
                    slide: *slide,
                    shape: *shape,
                };
                lines_meet(place, one, two, priority)
            }
            (
                Step::SetSlide { slide, change: one },
                Step::SetSlide {
                    slide: other_slide,
                    change: two,
                },
            ) if slide == other_slide => Ok(settings_meet(self, one, two, priority, |change| {
                Step::SetSlide {
                    slide: *slide,
                    change,
                }
            })),
            (
                Step::Comment { slide, change: one },
                Step::Comment {
                    slide: other_slide,
                    change: two,
                },
            ) if slide == other_slide => {
                let met = one.meet(two, priority);
                let steps = |changes: Vec<CommentChange<CommentPlace>>| {
                    let changes = changes.into_iter();
                    let steps = changes.map(|change| Step::Comment {
                        slide: *slide,
                        change,
                    });
                    steps.collect()
                };
                Ok(Met {
                    a: steps(met.a),
                    b: steps(met.b),
                    lost: met.lost,
                })
            }
            (Step::Comment { slide, change }, Step::Shapes { slide: on, list }) if slide == on => {
                Ok(comment_meets_shapes(*slide, change, list))
            }
            (Step::SetMeta(one), Step::SetMeta(two)) => {
                Ok(settings_meet(self, one, two, priority, Step::SetMeta))
            }
            (Step::SetTheme(one), Step::SetTheme(two)) => {
                Ok(settings_meet(self, one, two, priority, Step::SetTheme))
            }
            (Step::SetSlideSize(one), Step::SetSlideSize(two)) => Ok(Met::one_of(
                Step::SetSlideSize(Change::new(two.new, one.new)),
                Step::SetSlideSize(Change::new(one.new, two.new)),
                one.new == two.new,
                priority,
            )),
            (
                Step::SetShape { shape, .. } | Step::Line { shape, .. },
                Step::Shapes { slide, list },
            ) => shape_changed_in(self, *shape, *slide, list),
            (
                Step::Text {
                    place: TextPlace::Shape(shape) | TextPlace::Cell(shape, ..),
                    ..
                },
                Step::Shapes { slide, list },
            ) => shape_changed_in(self, *shape, *slide, list),
            (
                Step::Shapes { slide, list: one },
                Step::Shapes {
                    slide: other_slide,
                    list: two,
                },
            ) if slide == other_slide => lists_meet(one, two, priority, |list| Step::Shapes {
                slide: *slide,
                list,
            }),
            (
                Step::Text { slide, .. }
                | Step::SetShape { slide, .. }
                | Step::Line { slide, .. }
                | Step::SetSlide { slide, .. }
                | Step::Comment { slide, .. }
                | Step::Shapes { slide, .. },
                Step::Slides(list),
            ) => {
                let mut list = list.clone();
                let gone = list.removed.iter_mut().find(|one| one.id == *slide);
                match gone.map(|gone| gone.make(self)) {
                    None => both(),
                    Some(true) => Ok(gone_with(Step::Slides(list))),
                    Some(false) => Err(Clash::Loses(Side::A)),
                }
            }
            (Step::Slides(one), Step::Slides(two)) => lists_meet(one, two, priority, Step::Slides),
            (
                Step::SetImage { id, new: one, .. },
                Step::SetImage {
                    id: same, new: two, ..
                },
            ) if id == same => match one == two {
                true => Ok(Met::default()),
                false => Err(Clash::Loser),
            },
            (_, Step::SetImage { id, new: None, .. }) if self.images().contains(id) => Ok(Met {
                a: vec![other.inverted(), self.clone()],
                b: Vec::new(),
                lost: (false, false),
            }),
            _ => both(),
        }
    }
}

/// Two changes of one thing's settings.
fn settings_meet<A: Attribute>(
    first: &Step,
    a: &Change<A>,
    b: &Change<A>,
    priority: Priority,
    step: impl Fn(Box<Change<A>>) -> Step,
) -> Met<Step> {
    if !a.new.is_same_setting(&b.new) {
        return Met::both(first.clone(), step(Box::new(b.clone())));
    }
    let after = |own: &Change<A>, other: &Change<A>| {
        step(Box::new(Change::new(other.new.clone(), own.new.clone())))
    };
    Met::one_of(after(a, b), after(b, a), a.new == b.new, priority)
}

/// A shape that is nothing but its kind, for changing that.
fn of_kind(kind: &ShapeKind) -> Shape {
    Shape::new(ShapeId(0), "", crate::Frame::default(), kind.clone())
}

/// The change that makes a shape something else, when it was `was`.
fn kind_from(was: Shape, change: &Change<ShapeAttribute>) -> Box<Change<ShapeAttribute>> {
    let old = ShapeAttribute::Kind(Box::new(was.kind));
    Box::new(Change::new(old, change.new.clone()))
}

fn shape_meets(
    a: &Step,
    b: &Step,
    (one, two): (&Change<ShapeAttribute>, &Change<ShapeAttribute>),
    set: impl Fn(Box<Change<ShapeAttribute>>) -> Step,
    priority: Priority,
) -> Result {
    use ShapeAttribute as A;
    let becomes_table = |change: &Change<A>| matches!(&change.new, A::Kind(kind) if matches!(**kind, ShapeKind::Table(_)));
    let turns = |change: &Change<A>| matches!(&change.new, A::Frame(frame) if frame.turns());
    // A table cannot be turned.
    if becomes_table(one) && turns(two) {
        return Ok(instead(a, b, Side::A));
    }
    if becomes_table(two) && turns(one) {
        return Ok(instead(a, b, Side::B));
    }
    let is_kind = |change: &Change<A>| matches!(change.new, A::Kind(_));
    let swallows = |kind: &Change<A>, part: &Change<A>| {
        let A::Kind(old) = &kind.old else { return None };
        let mut was = of_kind(old);
        was.make(part).then(|| set(kind_from(was, kind)))
    };
    match (is_kind(one), is_kind(two)) {
        (false, true) if one.new.is_of_kind() => {
            let second = swallows(two, one).ok_or(Clash::Loses(Side::A))?;
            return Ok(gone_with(second));
        }
        (true, false) if two.new.is_of_kind() => {
            let first = swallows(one, two).ok_or(Clash::Loses(Side::B))?;
            return Ok(Met {
                a: vec![first],
                b: Vec::new(),
                lost: (false, true),
            });
        }
        _ => {}
    }
    if let (A::CellSpan(r1, c1, x), A::CellSpan(r2, c2, y)) = (&one.new, &two.new)
        && (r1, c1) != (r2, c2)
    {
        let overlap = |at: usize, len: u32, other: usize, other_len: u32| {
            at < other + other_len as usize && other < at + len as usize
        };
        let merges = |span: &(u32, u32)| *span != (1, 1);
        if merges(x) && merges(y) && overlap(*r1, x.0, *r2, y.0) && overlap(*c1, x.1, *c2, y.1) {
            return Ok(instead(a, b, priority.wins));
        }
    }
    Ok(settings_meet(a, one, two, priority, set))
}

/// A change of a comment, and one to which shapes there are. The comment
/// stays where the shape was that it is put on.
fn comment_meets_shapes(
    slide: SlideId,
    change: &CommentChange<CommentPlace>,
    list: &Listed<ShapeId, Shape>,
) -> Met<Step> {
    let shapes = || Step::Shapes {
        slide,
        list: Box::new(list.clone()),
    };
    let step = |change: CommentChange<CommentPlace>| Step::Comment { slide, change };
    let left = change.new.as_ref().and_then(|new| {
        let mut gone = list.removed.iter();
        let gone = gone.find(|shape| new.on == CommentPlace::Shape(shape.id))?;
        let mut new = new.clone();
        new.on = CommentPlace::left_by(gone);
        Some(new)
    });
    let Some(left) = left else {
        return Met::both(step(change.clone()), shapes());
    };
    let to_there = CommentChange {
        id: change.id,
        old: change.new.clone(),
        new: Some(left.clone()),
    };
    let there = CommentChange {
        new: Some(left),
        ..change.clone()
    };
    Met::new([step(there)], [step(to_there), shapes()])
}

/// A change to a shape, and one to which shapes there are.
fn shape_changed_in(
    step: &Step,
    shape: ShapeId,
    slide: SlideId,
    list: &Listed<ShapeId, Shape>,
) -> Result {
    let mut list = list.clone();
    let gone = list.removed.iter_mut().find(|one| one.id == shape);
    let made = gone.map(|gone| match step {
        Step::SetShape { change, .. } => gone.make(change),
        Step::Line { change, .. } => gone.make_line(change),
        Step::Text { place, delta, .. } => gone.make_text(*place, delta),
        _ => false,
    });
    let second = Step::Shapes {
        slide,
        list: Box::new(list),
    };
    match made {
        None => Ok(Met::both(step.clone(), second)),
        Some(true) => Ok(gone_with(second)),
        Some(false) => Err(Clash::Loses(Side::A)),
    }
}

/// Two changes to what there is in one list.
fn lists_meet<T: Known + Clone + PartialEq>(
    a: &Listed<T::Id, T>,
    b: &Listed<T::Id, T>,
    priority: Priority,
    step: impl Fn(Box<Listed<T::Id, T>>) -> Step,
) -> Result {
    let adds = |list: &Listed<T::Id, T>, id| list.added.iter().any(|one| one.id() == id);
    if a.added.iter().any(|one| adds(b, one.id())) {
        return Err(Clash::Loser);
    }
    let second_wins = |second: Side| priority.wins == second;
    let new = match priority.left {
        Side::A => merged_order(&a.old, &a.new, &b.new, second_wins(Side::B)),
        Side::B => merged_order(&a.old, &b.new, &a.new, second_wins(Side::A)),
    };
    let after = |own: &Listed<T::Id, T>, other: &Listed<T::Id, T>| {
        let there = own.removed.iter();
        let there = there.filter(|one| other.new.contains(&one.id()));
        let list = Listed {
            old: other.new.clone(),
            new: new.clone(),
            removed: there.cloned().collect(),
            added: own.added.clone(),
        };
        let changes = list.old != list.new;
        changes.then(|| step(Box::new(list))).into_iter().collect()
    };
    Ok(Met {
        a: after(a, b),
        b: after(b, a),
        lost: (false, false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        Rng, random_comment_edit, random_edit, random_presentation, random_table_edit, seeds,
    };
    use crate::{History, Presentation, RequestId, RequestState};

    fn json(pres: &Presentation) -> String {
        serde_json::to_string_pretty(pres).unwrap()
    }

    type Edit = fn(&mut Presentation, &mut Rng, u64) -> Transaction;

    /// The presentation is as it should be: replies are on slides with what
    /// they are to, and no comment is on a shape that is not there.
    fn check(pres: &Presentation, seed: u64) {
        let checked = pres.check();
        checked.unwrap_or_else(|error| panic!("seed {seed}: {error:?}"));
        for slide in pres.slides() {
            let mut replies = slide.comments.values().filter_map(|one| one.reply_to);
            let first = |id| slide.comments.get(&id);
            assert!(
                replies.all(|to| first(to).is_some_and(|one| one.reply_to.is_none())),
                "seed {seed}"
            );
        }
    }

    /// Two edits made to the same presentation lead to the same one
    /// whichever is made first.
    #[test]
    fn two_edits_meet_in_either_order() {
        edits_meet(random_edit, 0);
    }

    #[test]
    fn two_who_comment_meet_in_either_order() {
        edits_meet(random_comment_edit, 4);
    }

    #[test]
    fn two_who_edit_a_table_meet_in_either_order() {
        edits_meet(random_table_edit, 4);
    }

    /// So do two edits after a random presentation and `first` more of them.
    fn edits_meet(edit: Edit, first: u32) {
        let (mut met, mut empty) = ([0u32; 2], 0);
        for seed in seeds(1_500) {
            let mut rng = Rng::new(seed);
            let mut start = random_presentation(&mut rng);
            // Now and then one of them takes back what was done before.
            (0..first).for_each(|_| drop(edit(&mut start, &mut rng, 0)));
            let earlier = edit(&mut start, &mut rng, 0);
            let (mut one, mut two) = (start.clone(), start.clone());
            let a = if rng.below(3) == 0 {
                one.apply(&earlier.inverted()).unwrap();
                earlier.inverted()
            } else {
                edit(&mut one, &mut rng, 0)
            };
            // Ids given on one side are not given on the other.
            let b = edit(&mut two, &mut rng, 1_000);
            empty += u32::from(a.is_empty() || b.is_empty());
            let side = |first| if first { Side::A } else { Side::B };
            let priority = Priority {
                left: side(rng.below(2) == 0),
                wins: side(rng.below(2) == 0),
            };
            let clash = kernova_history::meet(&a.steps, &b.steps, priority).is_err();
            met[usize::from(clash)] += 1;
            let (a_after, b_after) = a.meet(&b, priority);
            let made = |pres: &mut Presentation, steps: &Transaction, what: &str| {
                if let Err(error) = pres.apply(steps) {
                    panic!(
                        "seed {seed}: {what}: {error:?}\na {:#?}\nb {:#?}\n{what} {steps:#?}",
                        a.steps, b.steps
                    );
                }
            };
            made(&mut one, &b_after, "b after a");
            made(&mut two, &a_after, "a after b");
            if one != two {
                let (x, y) = (json(&one), json(&two));
                let differs = x.lines().zip(y.lines()).filter(|(x, y)| x != y);
                let differs: Vec<_> = differs.take(8).collect();
                panic!(
                    "seed {seed}: {priority:?} {differs:#?}\na: {:#?}\nb: {:#?}\nb after a: {:#?}\na after b: {:#?}",
                    a.steps, b.steps, b_after.steps, a_after.steps
                );
            }
            check(&one, seed);
        }
        assert!(
            met[0] > met[1] * 20 && met[0] > empty * 5,
            "{met:?} {empty}"
        );
    }

    /// Undo and redo lead through the same states, to the letter, and so
    /// they do once a request was taken back under later edits.
    #[test]
    fn every_edit_is_taken_back_exactly() {
        edits_are_taken_back(random_edit);
    }

    #[test]
    fn every_comment_is_taken_back_exactly() {
        edits_are_taken_back(random_comment_edit);
    }

    #[test]
    fn every_table_edit_is_taken_back_exactly() {
        edits_are_taken_back(random_table_edit);
    }

    fn edits_are_taken_back(edit: Edit) {
        let mut taken = 0;
        for seed in seeds(1_000) {
            let mut rng = Rng::new(seed);
            let mut pres = random_presentation(&mut rng);
            let start = pres.clone();
            let mut history = History::default();
            let request = RequestId::new();
            for turn in 0..=2 + rng.below(3) {
                let edit = edit(&mut pres, &mut rng, 0);
                match turn {
                    1 => history.record_for(request, edit),
                    2 => history.record_merged(edit),
                    _ => history.record(edit),
                };
                check(&pres, seed);
            }
            if history.request_state(request) == RequestState::Ready {
                let made = history.take_back(request, &mut pres);
                let made = made.unwrap_or_else(|error| panic!("seed {seed}: {error:?}"));
                taken += u32::from(made.is_some());
                check(&pres, seed);
            }
            let last = pres.clone();
            let mut states = vec![pres.clone()];
            while history.undo(&mut pres).unwrap().is_some() {
                states.push(pres.clone());
            }
            assert!(pres == start, "seed {seed}");
            while let Some(state) = states.pop() {
                assert!(pres == state, "seed {seed}");
                history.redo(&mut pres).unwrap();
            }
            assert!(pres == last, "seed {seed}");
        }
        assert!(taken > 50, "{taken}");
    }
}
