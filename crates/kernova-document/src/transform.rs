//! Changes made at the same time, one after the other.
//!
//! Two edits of the same document that did not know of each other each say
//! what to do to the document as it was. To make both, the second must be
//! told in terms of the document the first left: [`meet`] works out both
//! ways at once. Whichever goes first, both lead to the same document,
//! which is what lets people who edit together, each seeing their own
//! changes at once, end up with the same thing.
//!
//! Undoing a change that is not the last one is the same question: its
//! inverse and what was changed after it both start from the document right
//! after it.
//!
//! Where the two touch the same thing:
//!
//! - text one deletes and the other types into: the typed text stays, unless
//!   its whole paragraph is removed, which removes it too;
//! - both put text or blocks at one place: [`Priority::left`] goes first;
//! - both set the same thing: [`Priority::wins`] stays;
//! - one joins two paragraphs and the other puts something between them: the
//!   paragraphs stay apart;
//! - one removes a style, list or picture the other uses: it stays;
//! - one removes a story and the other puts something in it: that goes too.
//!
//! Tables may be left with holes, as where a new row meets a new column:
//! [`Document::settle`](crate::Document::settle) fills them.

use crate::attributes::{
    Attribute, Change, ParagraphAttribute, RunAttribute, StyleAttribute, make,
};
use crate::diff::{push_stretch, trimmed_format};
use crate::join::are_apart;
use crate::step::{Lines, Part, Setting, Step, Stretch, runs_len};
use crate::transaction::map_range;
use crate::{Block, BlockId, LineId, Paragraph, Position, Run, Style, StyleId, Transaction};

/// One of two edits that meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// What decides where two edits want the same thing.
///
/// People who edit together must all decide alike, whichever change reaches
/// them first, such as by whose session has the lower number.
#[derive(Clone, Copy, Debug)]
pub struct Priority {
    /// Whose text or blocks go first when both put some at one place.
    pub left: Side,
    /// Whose value stays when both set the same thing.
    pub wins: Side,
}

impl Side {
    fn other(self) -> Side {
        match self {
            Side::A => Side::B,
            Side::B => Side::A,
        }
    }
}

impl Priority {
    fn swapped(self) -> Priority {
        Priority {
            left: self.left.other(),
            wins: self.wins.other(),
        }
    }
}

/// Two edits that met: each as it is after the other.
#[derive(Clone, Debug, Default)]
pub(crate) struct Met {
    pub a: Vec<Step>,
    pub b: Vec<Step>,
    /// Something one of them did does not hold after the other: text or
    /// blocks it put in went with what they were in, or a change was
    /// dropped to keep what the other did.
    pub lost: bool,
}

impl Met {
    /// Both as they were, or changed only in place.
    fn both(a: impl Into<Vec<Step>>, b: impl Into<Vec<Step>>) -> Met {
        Met {
            a: a.into(),
            b: b.into(),
            lost: false,
        }
    }

    fn losing(mut self) -> Met {
        self.lost = true;
        self
    }

    fn swapped(self) -> Met {
        Met {
            a: self.b,
            b: self.a,
            lost: self.lost,
        }
    }
}

impl Transaction {
    /// This transaction and another, both made to the same document without
    /// knowing of each other, each as it is after the other. Applying either
    /// one and then what this gives for the other leads to the same document,
    /// once it is [settled](crate::Document::settle).
    pub fn meet(&self, other: &Transaction, priority: Priority) -> (Transaction, Transaction) {
        let met = meet(&self.steps, &other.steps, priority);
        let a = self.after(met.a, &other.steps, &met.b);
        let b = other.after(met.b, &self.steps, &a.steps);
        (a, b)
    }

    /// Turns this transaction, which was not applied, into the one that does
    /// the same after `next`. Gives `false` if what `next` typed or added
    /// would be lost with it.
    pub(crate) fn carry(&mut self, next: &Transaction) -> bool {
        let apart = |step: &Step| next.steps.iter().all(|other| are_apart(step, other));
        if self.steps.iter().all(apart) {
            return true;
        }
        let priority = Priority {
            left: Side::A,
            wins: Side::B,
        };
        let met = meet(&self.steps, &next.steps, priority);
        *self = self.after(met.a, &next.steps, &met.b);
        !met.lost
    }

    /// This transaction with the steps it has after another. The selections
    /// follow what the other does before it and after it.
    fn after(&self, steps: Vec<Step>, before: &[Step], after: &[Step]) -> Transaction {
        Transaction {
            origin: self.origin,
            steps,
            selection_before: self.selection_before.map(|range| map_range(range, before)),
            selection_after: self.selection_after.map(|range| map_range(range, after)),
        }
    }
}

/// Works out two edits that both start from the same document, each as it is
/// after the other.
pub(crate) fn meet(a: &[Step], b: &[Step], priority: Priority) -> Met {
    if a.is_empty() || b.is_empty() {
        return Met::both(a, b);
    }
    if let ([a], [b]) = (a, b) {
        return meet_steps(a, b, priority);
    }
    let mut met = Met::both([], b);
    for step in a {
        // This step past all of `b`, which it leaves as the next one of `a`
        // meets it.
        let mut step = vec![step.clone()];
        let mut others = Vec::with_capacity(met.b.len());
        for other in met.b {
            if step.iter().all(|step| are_apart(step, &other)) {
                others.push(other);
                continue;
            }
            let near = meet(&step, std::slice::from_ref(&other), priority);
            step = near.a;
            others.extend(near.b);
            met.lost |= near.lost;
        }
        met.a.extend(step);
        met.b = others;
    }
    met
}

#[cfg(test)]
mod tests;

/// The one of two that meet that does not hold is dropped, and what the
/// other does is done after undoing it. Always right, and always loses
/// something, so only for what cannot be kept both.
fn drop_loser(a: &Step, b: &Step, loser: Side) -> Met {
    match loser {
        Side::A => Met::both([], [a.inverted(), b.clone()]).losing(),
        Side::B => Met::both([b.inverted(), a.clone()], []).losing(),
    }
}

/// The order [`meet_steps`] takes kinds of steps in, so that each pair is
/// written out once.
fn rank(step: &Step) -> u8 {
    match step {
        Step::InsertText { .. } => 0,
        Step::DeleteText { .. } => 1,
        Step::FormatText { .. } => 2,
        Step::Set(_) => 3,
        Step::Split { .. } => 4,
        Step::Join { .. } => 5,
        Step::InsertBlocks { .. } => 6,
        Step::DeleteBlocks { .. } => 7,
        Step::MoveBlocks { .. } => 8,
        Step::Add(_) => 9,
        Step::InsertLines { .. } => 10,
        Step::DeleteLines { .. } => 11,
        Step::Remove(_) => 12,
    }
}

fn meet_steps(a: &Step, b: &Step, priority: Priority) -> Met {
    if rank(a) > rank(b) {
        return meet_steps(b, a, priority.swapped()).swapped();
    }
    let as_they_were = || Met::both([a.clone()], [b.clone()]);
    match (a, b) {
        // Text and text.
        (
            Step::InsertText { at, runs },
            Step::InsertText {
                at: other,
                runs: others,
            },
        ) if at.block == other.block => {
            let a_first =
                at.offset < other.offset || at.offset == other.offset && priority.left == Side::A;
            match a_first {
                true => Met::both([a.clone()], [moved(b, runs_len(runs) as isize)]),
                false => Met::both([moved(a, runs_len(others) as isize)], [b.clone()]),
            }
        }
        (
            Step::InsertText { at, runs },
            Step::DeleteText {
                at: start,
                runs: gone,
            },
        ) if at.block == start.block => {
            let (len, gone_len) = (runs_len(runs), runs_len(gone));
            if at.offset <= start.offset {
                Met::both([a.clone()], [moved(b, len as isize)])
            } else if at.offset >= start.offset + gone_len {
                Met::both([moved(a, -(gone_len as isize))], [b.clone()])
            } else {
                // What is put in stays, between the parts that go.
                let (before, after) = cut_runs(gone, at.offset - start.offset);
                let step = |at: Position, runs: Vec<Run>| Step::DeleteText { at, runs };
                Met::both(
                    [Step::InsertText {
                        at: *start,
                        runs: runs.clone(),
                    }],
                    [
                        step(*start, before),
                        step(Position::new(start.block, start.offset + len), after),
                    ],
                )
            }
        }
        (
            Step::InsertText { at, runs },
            Step::FormatText {
                at: start,
                stretches,
            },
        ) if at.block == start.block => {
            let len = runs_len(runs);
            if at.offset <= start.offset {
                return Met::both([a.clone()], [moved(b, len as isize)]);
            }
            let mut around = Vec::new();
            let mut reached = start.offset;
            for stretch in stretches {
                let end = reached + stretch.len;
                let cut = at.offset.clamp(reached, end);
                let part = |len: usize| Stretch {
                    len,
                    changes: stretch.changes.clone(),
                };
                push_stretch(&mut around, part(cut - reached));
                if (reached..end).contains(&at.offset) {
                    // What is put in keeps the formatting it came with.
                    push_stretch(&mut around, unchanged(len));
                }
                push_stretch(&mut around, part(end - cut));
                reached = end;
            }
            let format = trimmed_format(*start, around);
            Met::both([a.clone()], Vec::from_iter(format))
        }
        (
            Step::DeleteText { at, runs },
            Step::DeleteText {
                at: other,
                runs: others,
            },
        ) if at.block == other.block => {
            let a_range = at.offset..at.offset + runs_len(runs);
            let b_range = other.offset..other.offset + runs_len(others);
            Met::both(
                Vec::from_iter(delete_after(at, runs, &a_range, &b_range)),
                Vec::from_iter(delete_after(other, others, &b_range, &a_range)),
            )
        }
        (
            Step::DeleteText { at, runs },
            Step::FormatText {
                at: start,
                stretches,
            },
        ) if at.block == start.block => {
            let gone = at.offset..at.offset + runs_len(runs);
            // The text goes as it is formatted now; only the rest is still
            // to be formatted.
            let mut deleted = Paragraph::new();
            deleted.append(runs.iter().cloned());
            let mut left = Vec::new();
            let mut reached = start.offset;
            for stretch in stretches {
                let end = reached + stretch.len;
                let from = gone.start.clamp(reached, end);
                let to = gone.end.clamp(reached, end);
                if from < to {
                    deleted.format_pieces(from - gone.start..to - gone.start, |props| {
                        for change in &stretch.changes {
                            make(change, props);
                        }
                    });
                }
                let kept = Stretch {
                    len: stretch.len - (to - from),
                    changes: stretch.changes.clone(),
                };
                push_stretch(&mut left, kept);
                reached = end;
            }
            deleted.normalize();
            let at_left = Position::new(start.block, offset_after(start.offset, &gone));
            Met::both(
                [Step::DeleteText {
                    at: *at,
                    runs: deleted.runs,
                }],
                Vec::from_iter(trimmed_format(at_left, left)),
            )
        }
        (
            Step::FormatText { at, stretches },
            Step::FormatText {
                at: other,
                stretches: others,
            },
        ) if at.block == other.block => {
            let a_wins = priority.wins == Side::A;
            Met::both(
                Vec::from_iter(format_after(*at, stretches, *other, others, a_wins)),
                Vec::from_iter(format_after(*other, others, *at, stretches, !a_wins)),
            )
        }

        // Text and where paragraphs begin and end.
        (
            Step::InsertText { at, .. } | Step::DeleteText { at, .. } | Step::FormatText { at, .. },
            Step::Split { at: cut, tail, .. },
        ) if at.block == cut.block => {
            let len = text_len(a);
            let (start, end) = (at.offset, at.offset + covered_len(a));
            // What is put in right where the paragraph is cut stays before
            // the cut, but nothing stays before a cut at the start.
            let is_before = end < cut.offset || end == cut.offset && cut.offset > 0;
            if is_before {
                Met::both([a.clone()], [moved(b, len)])
            } else if start >= cut.offset {
                let to = Position::new(*tail, start - cut.offset);
                Met::both([placed(a, to)], [b.clone()])
            } else {
                let (before, after) = cut_text_step(a, cut.offset - start);
                let after = placed(&after, Position::new(*tail, 0));
                let back = match a {
                    Step::DeleteText { .. } => start as isize - cut.offset as isize,
                    _ => 0,
                };
                Met::both([before, after], [moved(b, back)])
            }
        }
        (
            Step::InsertText { at, .. } | Step::DeleteText { at, .. } | Step::FormatText { at, .. },
            Step::Join { at: end, tail, .. },
        ) if at.block == end.block || at.block == *tail => {
            if at.block == *tail {
                let to = Position::new(end.block, end.offset + at.offset);
                Met::both([placed(a, to)], [b.clone()])
            } else {
                Met::both([a.clone()], [moved(b, text_len(a))])
            }
        }

        // Anything about a paragraph that is removed goes with it.
        (
            Step::InsertText { at, .. } | Step::DeleteText { at, .. } | Step::FormatText { at, .. },
            Step::DeleteBlocks { after, blocks },
        ) if holds(blocks, at.block) => {
            let met = Met::both(
                [],
                [Step::DeleteBlocks {
                    after: *after,
                    blocks: amended(blocks, a),
                }],
            );
            match a {
                Step::InsertText { .. } => met.losing(),
                _ => met,
            }
        }
        (Step::Set(Setting::Paragraph(id, _)), Step::DeleteBlocks { after, blocks })
            if holds(blocks, *id) =>
        {
            Met::both(
                [],
                [Step::DeleteBlocks {
                    after: *after,
                    blocks: amended(blocks, a),
                }],
            )
        }

        // Settings.
        (Step::Set(one), Step::Set(other)) => match one.after(other, priority.wins == Side::A) {
            None => as_they_were(),
            Some(first) => {
                let second = other.after(one, priority.wins == Side::B).flatten();
                Met::both(
                    Vec::from_iter(first.map(Step::Set)),
                    Vec::from_iter(second.map(Step::Set)),
                )
            }
        },
        // A section ends with the second half.
        (Step::Set(Setting::Paragraph(id, change)), Step::Split { at, tail, format })
            if *id == at.block
                && matches!(change.new, ParagraphAttribute::Section(_))
                && change.old.of(format) == change.old =>
        {
            let mut format = format.clone();
            change.new.put(&mut format);
            let split = Step::Split {
                at: *at,
                tail: *tail,
                format,
            };
            let taken = Step::Set(Setting::Paragraph(*id, change.clone().inverted()));
            Met::both(
                [Step::Set(Setting::Paragraph(*tail, change.clone()))],
                [taken, split],
            )
        }
        (Step::Set(Setting::Paragraph(id, change)), Step::Split { at, tail, format })
            if *id == at.block =>
        {
            // Both halves are the paragraph that was set, unless the second
            // was to differ, as body text after a heading does.
            let goes_along = change.old.of(format) == change.old && change.new.is_shared();
            if !goes_along {
                return as_they_were();
            }
            let mut format = format.clone();
            change.new.put(&mut format);
            Met::both(
                [
                    a.clone(),
                    Step::Set(Setting::Paragraph(*tail, change.clone())),
                ],
                [Step::Split {
                    at: *at,
                    tail: *tail,
                    format,
                }],
            )
        }
        (Step::Set(Setting::Paragraph(id, change)), Step::Join { at, tail, format })
            if id == tail =>
        {
            let mut format = format.clone();
            change.new.put(&mut format);
            Met::both(
                [],
                [Step::Join {
                    at: *at,
                    tail: *tail,
                    format,
                }],
            )
        }

        // Where paragraphs begin and end.
        (
            Step::Split { at, .. },
            Step::Split {
                at: other,
                tail: other_tail,
                ..
            },
        ) if at.block == other.block => {
            let a_first =
                at.offset < other.offset || at.offset == other.offset && priority.left == Side::A;
            match a_first {
                true => {
                    let Step::Split { tail, .. } = a else {
                        unreachable!("matched above")
                    };
                    let to = Position::new(*tail, other.offset - at.offset);
                    Met::both([a.clone()], [placed(b, to)])
                }
                false => {
                    let to = Position::new(*other_tail, at.offset - other.offset);
                    Met::both([placed(a, to)], [b.clone()])
                }
            }
        }
        (
            Step::Split { at, tail, .. },
            Step::Join {
                at: end,
                tail: joined,
                ..
            },
        ) => {
            if at.block == end.block {
                let to = Position::new(*tail, end.offset - at.offset);
                Met::both([a.clone()], [placed(b, to)])
            } else if at.block == *joined {
                let to = Position::new(end.block, end.offset + at.offset);
                Met::both([placed(a, to)], [b.clone()])
            } else {
                as_they_were()
            }
        }
        (
            Step::Split { at, tail, format },
            Step::InsertBlocks { .. } | Step::DeleteBlocks { .. } | Step::MoveBlocks { .. },
        ) => {
            // The second half stands right after the first, wherever that is.
            let follow = |after: Option<BlockId>| match after == Some(at.block) {
                true => Some(*tail),
                false => after,
            };
            match b {
                Step::DeleteBlocks { after, blocks } if holds(blocks, at.block) => {
                    let blocks = blocks.iter().flat_map(|block| {
                        match block.as_paragraph().filter(|_| block.id == at.block) {
                            None => vec![block.clone()],
                            Some(paragraph) => {
                                let mut head = paragraph.clone();
                                let runs = head.split_off(at.offset);
                                let second = Paragraph {
                                    runs,
                                    ..(**format).clone()
                                };
                                vec![block_of(block.id, head), block_of(*tail, second)]
                            }
                        }
                    });
                    Met::both(
                        [],
                        [Step::DeleteBlocks {
                            after: *after,
                            blocks: blocks.collect(),
                        }],
                    )
                }
                Step::DeleteBlocks { after, blocks } => Met::both(
                    [a.clone()],
                    [Step::DeleteBlocks {
                        after: follow(*after),
                        blocks: blocks.clone(),
                    }],
                ),
                Step::InsertBlocks { after, blocks } => Met::both(
                    [a.clone()],
                    [Step::InsertBlocks {
                        after: follow(*after),
                        blocks: blocks.clone(),
                    }],
                ),
                Step::MoveBlocks { blocks, from, to } => {
                    let moved = blocks.iter().flat_map(|id| match *id == at.block {
                        true => vec![*id, *tail],
                        false => vec![*id],
                    });
                    Met::both(
                        [a.clone()],
                        [Step::MoveBlocks {
                            blocks: moved.collect(),
                            from: follow(*from),
                            to: follow(*to),
                        }],
                    )
                }
                _ => as_they_were(),
            }
        }
        (
            Step::Join { at, tail, .. },
            Step::Join {
                at: other,
                tail: other_tail,
                ..
            },
        ) => {
            if tail == other_tail {
                Met::both([], [])
            } else if *tail == other.block {
                let to = Position::new(at.block, at.offset + other.offset);
                Met::both([a.clone()], [placed(b, to)])
            } else if *other_tail == at.block {
                let to = Position::new(other.block, other.offset + at.offset);
                Met::both([placed(a, to)], [b.clone()])
            } else {
                as_they_were()
            }
        }
        (Step::Join { at, tail, .. }, Step::InsertBlocks { after, blocks }) => {
            if *after == Some(at.block) {
                drop_loser(a, b, Side::A)
            } else {
                Met::both(
                    [a.clone()],
                    [Step::InsertBlocks {
                        after: joined(*after, at, tail),
                        blocks: blocks.clone(),
                    }],
                )
            }
        }
        (Step::Join { at, tail, format }, Step::DeleteBlocks { after, blocks }) => {
            join_meets_delete(a, (at, *tail, format), *after, blocks)
        }
        (Step::Join { at, tail, .. }, Step::MoveBlocks { blocks, from, to }) => {
            let (first, last) = (blocks.first(), blocks.last());
            let parts_them = *to == Some(at.block)
                || *from == Some(at.block) && first == Some(tail)
                || last == Some(&at.block);
            if parts_them {
                return drop_loser(a, b, Side::A);
            }
            let moved = blocks.iter().copied().filter(|id| id != tail);
            Met::both(
                [a.clone()],
                [Step::MoveBlocks {
                    blocks: moved.collect(),
                    from: joined(*from, at, tail),
                    to: joined(*to, at, tail),
                }],
            )
        }

        // Whole blocks.
        (
            Step::InsertBlocks { after, blocks },
            Step::DeleteBlocks {
                after: start,
                blocks: gone,
            },
        ) if goes_with_story(*after, blocks, gone) => {
            let at = gone.iter().position(|block| Some(block.id) == *after);
            let mut gone = gone.clone();
            let at = at.map_or(0, |index| index + 1);
            gone.splice(at..at, blocks.iter().cloned());
            let (after, blocks) = (*start, gone);
            Met::both([], [Step::DeleteBlocks { after, blocks }]).losing()
        }
        (Step::InsertBlocks { .. }, Step::InsertBlocks { .. })
        | (Step::InsertBlocks { .. }, Step::DeleteBlocks { .. })
        | (Step::DeleteBlocks { .. }, Step::DeleteBlocks { .. }) => {
            match (Placed::of_blocks(a), Placed::of_blocks(b)) {
                (Some(one), Some(other)) => {
                    let (a_inserts, b_inserts) = (
                        matches!(a, Step::InsertBlocks { .. }),
                        matches!(b, Step::InsertBlocks { .. }),
                    );
                    // A story starts after what is put at the end of the one
                    // before it.
                    let starts_story = |placed: &Placed<Block>| {
                        placed.items.first().is_some_and(Block::is_boundary)
                    };
                    let left = match (starts_story(&one), starts_story(&other)) {
                        (true, false) => Side::B,
                        (false, true) => Side::A,
                        _ => priority.left,
                    };
                    let (first, second) = meet_placed((a_inserts, &one), (b_inserts, &other), left);
                    let step = |inserts: bool| {
                        move |Placed { after, items }: Placed<Block>| match inserts {
                            true => Step::InsertBlocks {
                                after,
                                blocks: items,
                            },
                            false => Step::DeleteBlocks {
                                after,
                                blocks: items,
                            },
                        }
                    };
                    Met::both(
                        Vec::from_iter(first.into_iter().map(step(a_inserts))),
                        Vec::from_iter(second.into_iter().map(step(b_inserts))),
                    )
                }
                _ => as_they_were(),
            }
        }
        (
            Step::InsertBlocks { after, blocks },
            Step::MoveBlocks {
                blocks: moved,
                from,
                to,
            },
        ) => {
            let last = blocks.last().map(|block| block.id);
            if let Some(index) = moved.iter().position(|id| Some(*id) == *after) {
                // Put in after a block that moves, they go along.
                let mut all = moved.clone();
                let ids = blocks.iter().map(|block| block.id);
                all.splice(index + 1..index + 1, ids);
                Met::both(
                    [a.clone()],
                    [Step::MoveBlocks {
                        blocks: all,
                        from: *from,
                        to: *to,
                    }],
                )
            } else if after == to {
                // What moves there stands first.
                Met::both(
                    [Step::InsertBlocks {
                        after: moved.last().copied(),
                        blocks: blocks.clone(),
                    }],
                    [b.clone()],
                )
            } else if after == from {
                Met::both(
                    [a.clone()],
                    [Step::MoveBlocks {
                        blocks: moved.clone(),
                        from: last,
                        to: *to,
                    }],
                )
            } else {
                as_they_were()
            }
        }
        (
            Step::DeleteBlocks { after, blocks },
            Step::MoveBlocks {
                blocks: moved,
                from,
                to,
            },
        ) => delete_meets_move(*after, blocks, moved, *from, *to),
        (
            Step::MoveBlocks { blocks, from, to },
            Step::MoveBlocks {
                blocks: others,
                from: other_from,
                to: other_to,
            },
        ) => {
            if a == b {
                return Met::both([], []);
            }
            let near = |blocks: &[BlockId], from: Option<BlockId>, to: Option<BlockId>| {
                let mut near: Vec<Option<BlockId>> = blocks.iter().copied().map(Some).collect();
                near.extend([from, to]);
                near
            };
            let other = near(others, *other_from, *other_to);
            let touch = near(blocks, *from, *to).iter().any(|id| other.contains(id));
            match touch {
                true => drop_loser(a, b, priority.wins.other()),
                false => as_they_were(),
            }
        }

        // Parts, and rows and columns.
        (Step::Add(one), Step::Add(other)) if one.is_same_part(other) => {
            // Two styles of one name become one. Other parts have ids that
            // no two people give out.
            let (Part::Style(one), Part::Style(other)) = (&**one, &**other) else {
                return Met::both([], []);
            };
            let changes = |from: &Style, to: &Style| {
                let changes = StyleAttribute::changes(from, to).into_iter();
                let step = |change| Step::Set(Setting::Style(to.id.clone(), Box::new(change)));
                changes.map(step).collect::<Vec<Step>>()
            };
            match priority.wins {
                Side::A => Met::both(changes(other, one), []),
                Side::B => Met::both([], changes(one, other)),
            }
        }
        (Step::Remove(one), Step::Remove(other)) if one.is_same_part(other) => Met::both([], []),
        (_, Step::Remove(part)) => remove_meets(a, b, part),
        (
            Step::Set(setting),
            Step::DeleteLines {
                table,
                after,
                lines,
            },
        ) if setting.table() == Some(*table) => {
            let ids = lines.ids();
            let is_row = matches!(lines, Lines::Rows(_));
            let gone = |(row, column): (LineId, LineId)| match is_row {
                true => ids.contains(&row),
                false => ids.contains(&column),
            };
            match setting {
                Setting::Row(_, id, change) if is_row && ids.contains(id) => {
                    let mut lines = lines.clone();
                    if let Lines::Rows(rows) = &mut lines {
                        for row in rows.iter_mut().filter(|row| row.id == *id) {
                            change.new.put(row);
                        }
                    }
                    let (table, after) = (*table, *after);
                    Met::both(
                        [],
                        [Step::DeleteLines {
                            table,
                            after,
                            lines,
                        }],
                    )
                }
                Setting::Column(_, id, change) if !is_row && ids.contains(id) => {
                    let mut lines = lines.clone();
                    if let Lines::Columns(columns) = &mut lines {
                        for column in columns.iter_mut().filter(|column| column.id == *id) {
                            change.new.put(column);
                        }
                    }
                    let (table, after) = (*table, *after);
                    Met::both(
                        [],
                        [Step::DeleteLines {
                            table,
                            after,
                            lines,
                        }],
                    )
                }
                // A cell cannot be merged from or to a row that goes: it is
                // no longer merged at all.
                Setting::Merge(id, cell, change) if gone(*cell) || change.new.is_some_and(gone) => {
                    let split = |reach: Option<(LineId, LineId)>| {
                        let change = reach.map(|reach| Change::new(Some(reach), None));
                        change.map(|change| Step::Set(Setting::Merge(*id, *cell, change)))
                    };
                    let mut steps = Vec::from_iter(split(change.new));
                    steps.push(b.clone());
                    Met::both(Vec::from_iter(split(change.old)), steps).losing()
                }
                _ => as_they_were(),
            }
        }
        (
            Step::InsertLines {
                table,
                after,
                lines,
            }
            | Step::DeleteLines {
                table,
                after,
                lines,
            },
            Step::InsertLines {
                table: other_table,
                after: other_after,
                lines: others,
            }
            | Step::DeleteLines {
                table: other_table,
                after: other_after,
                lines: others,
            },
        ) if table == other_table => {
            let (a_inserts, b_inserts) = (
                matches!(a, Step::InsertLines { .. }),
                matches!(b, Step::InsertLines { .. }),
            );
            let step = |inserts: bool, after: Option<LineId>, lines: Lines| match inserts {
                true => Step::InsertLines {
                    table: *table,
                    after,
                    lines,
                },
                false => Step::DeleteLines {
                    table: *table,
                    after,
                    lines,
                },
            };
            macro_rules! meet_lines {
                ($kind:path, $lines:expr, $others:expr) => {{
                    let one = Placed::new(*after, $lines);
                    let other = Placed::new(*other_after, $others);
                    let (first, second) =
                        meet_placed((a_inserts, &one), (b_inserts, &other), priority.left);
                    let first = first.into_iter();
                    let second = second.into_iter();
                    Met::both(
                        Vec::from_iter(
                            first.map(|run| step(a_inserts, run.after, $kind(run.items))),
                        ),
                        Vec::from_iter(
                            second.map(|run| step(b_inserts, run.after, $kind(run.items))),
                        ),
                    )
                }};
            }
            match (lines, others) {
                (Lines::Rows(lines), Lines::Rows(others)) => {
                    meet_lines!(Lines::Rows, lines, others)
                }
                (Lines::Columns(lines), Lines::Columns(others)) => {
                    meet_lines!(Lines::Columns, lines, others)
                }
                _ => as_they_were(),
            }
        }
        _ => as_they_were(),
    }
}

// ----- Text ----------------------------------------------------------------

/// How much longer a step makes its paragraph, in bytes.
fn text_len(step: &Step) -> isize {
    match step {
        Step::InsertText { runs, .. } => runs_len(runs) as isize,
        Step::DeleteText { runs, .. } => -(runs_len(runs) as isize),
        _ => 0,
    }
}

/// The length of the text a step deletes or formats.
fn covered_len(step: &Step) -> usize {
    match step {
        Step::DeleteText { runs, .. } => runs_len(runs),
        Step::FormatText { stretches, .. } => stretches.iter().map(|stretch| stretch.len).sum(),
        _ => 0,
    }
}

/// A step about a place in text, at another place.
fn placed(step: &Step, to: Position) -> Step {
    let mut step = step.clone();
    if let Step::InsertText { at, .. }
    | Step::DeleteText { at, .. }
    | Step::FormatText { at, .. }
    | Step::Split { at, .. }
    | Step::Join { at, .. } = &mut step
    {
        *at = to;
    }
    step
}

/// A step about a place in text, some bytes further on in its paragraph.
fn moved(step: &Step, by: isize) -> Step {
    match step {
        Step::InsertText { at, .. }
        | Step::DeleteText { at, .. }
        | Step::FormatText { at, .. }
        | Step::Split { at, .. }
        | Step::Join { at, .. } => {
            let offset = at.offset.saturating_add_signed(by);
            placed(step, Position::new(at.block, offset))
        }
        _ => step.clone(),
    }
}

/// Runs of text cut in two at an offset.
fn cut_runs(runs: &[Run], offset: usize) -> (Vec<Run>, Vec<Run>) {
    let mut paragraph = Paragraph {
        runs: runs.to_vec(),
        ..Paragraph::new()
    };
    let after = paragraph.split_off(offset);
    (paragraph.runs, after)
}

/// A step that deletes or formats text, cut in two at an offset into that
/// text. Both parts are at the place of the first.
fn cut_text_step(step: &Step, offset: usize) -> (Step, Step) {
    match step {
        Step::DeleteText { at, runs } => {
            let (before, after) = cut_runs(runs, offset);
            let part = |runs: Vec<Run>| Step::DeleteText { at: *at, runs };
            (part(before), part(after))
        }
        Step::FormatText { at, stretches } => {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            let mut reached = 0;
            for stretch in stretches {
                let first = offset.saturating_sub(reached).min(stretch.len);
                let part = |len: usize| Stretch {
                    len,
                    changes: stretch.changes.clone(),
                };
                push_stretch(&mut before, part(first));
                push_stretch(&mut after, part(stretch.len - first));
                reached += stretch.len;
            }
            let part = |stretches: Vec<Stretch>| Step::FormatText { at: *at, stretches };
            (part(before), part(after))
        }
        _ => (step.clone(), step.clone()),
    }
}

/// Text that no setting changes for.
fn unchanged(len: usize) -> Stretch {
    Stretch {
        len,
        changes: Vec::new(),
    }
}

/// Where an offset is once a range of the text is gone.
fn offset_after(offset: usize, gone: &std::ops::Range<usize>) -> usize {
    offset - (offset.min(gone.end) - offset.min(gone.start))
}

/// What is left to delete of `range` once `gone` is deleted.
fn delete_after(
    at: &Position,
    runs: &[Run],
    range: &std::ops::Range<usize>,
    gone: &std::ops::Range<usize>,
) -> Option<Step> {
    let from = gone.start.clamp(range.start, range.end) - range.start;
    let to = gone.end.clamp(range.start, range.end) - range.start;
    let mut left = Paragraph {
        runs: runs.to_vec(),
        ..Paragraph::new()
    };
    left.delete(from..to.max(from));
    (!left.is_empty()).then(|| Step::DeleteText {
        at: Position::new(at.block, offset_after(range.start, gone)),
        runs: left.runs,
    })
}

/// A formatting step after another of the same paragraph. Where both change
/// a setting, the one that wins changes it from what the other made it, and
/// the other no longer does.
fn format_after(
    at: Position,
    stretches: &[Stretch],
    other_at: Position,
    others: &[Stretch],
    wins: bool,
) -> Option<Step> {
    let mut after = Vec::new();
    let mut start = at.offset;
    for stretch in stretches {
        let end = start + stretch.len;
        let mut reached = start;
        let mut other_start = other_at.offset;
        for other in others {
            let other_end = other_start + other.len;
            let from = other_start.clamp(reached, end);
            let to = other_end.clamp(reached, end);
            let before = Stretch {
                len: from - reached,
                changes: stretch.changes.clone(),
            };
            push_stretch(&mut after, before);
            let changes = stretch.changes.iter().filter_map(|change| {
                let same = |other: &&Change<RunAttribute>| other.new.is_same_setting(&change.new);
                match other.changes.iter().find(same) {
                    None => Some(change.clone()),
                    Some(other) => change_after(change, other, wins),
                }
            });
            let shared = Stretch {
                len: to - from,
                changes: changes.collect(),
            };
            push_stretch(&mut after, shared);
            reached = to;
            other_start = other_end;
        }
        let rest = Stretch {
            len: end - reached,
            changes: stretch.changes.clone(),
        };
        push_stretch(&mut after, rest);
        start = end;
    }
    trimmed_format(at, after)
}

/// A change of a setting after another change of it, or `None` if there is
/// nothing left to change.
fn change_after<A: Clone + PartialEq>(
    change: &Change<A>,
    other: &Change<A>,
    wins: bool,
) -> Option<Change<A>> {
    (wins && change.new != other.new).then(|| Change::new(other.new.clone(), change.new.clone()))
}

// ----- Settings and parts --------------------------------------------------

impl ParagraphAttribute {
    /// Whether both halves of a paragraph that is split have it.
    fn is_shared(&self) -> bool {
        use crate::ParagraphPropsAttribute::PageBreakBefore;
        !matches!(
            self,
            ParagraphAttribute::Props(PageBreakBefore(_)) | ParagraphAttribute::Section(_)
        )
    }
}

impl Setting {
    /// The setting after another was set: `None` if that is another setting,
    /// so this one is as it was, and `Some(None)` if there is nothing left to
    /// set.
    fn after(&self, other: &Setting, wins: bool) -> Option<Option<Setting>> {
        macro_rules! same {
            ($change:ident, $other:ident, $make:expr) => {
                $other
                    .new
                    .is_same_setting(&$change.new)
                    .then(|| change_after($change, $other, wins).map($make))
            };
        }
        match (self, other) {
            (Setting::Paragraph(id, one), Setting::Paragraph(other, two)) if id == other => {
                same!(one, two, |change| Setting::Paragraph(*id, change))
            }
            (Setting::Section(id, one), Setting::Section(other, two)) if id == other => {
                same!(one, two, |change| Setting::Section(*id, change))
            }
            (Setting::Comment(id, one), Setting::Comment(other, two)) if id == other => {
                same!(one, two, |change| Setting::Comment(*id, change))
            }
            (Setting::Theme(one), Setting::Theme(two)) => {
                same!(one, two, |change| Setting::Theme(Box::new(change)))
            }
            (Setting::Document(one), Setting::Document(two)) => {
                same!(one, two, Setting::Document)
            }
            (Setting::Meta(one), Setting::Meta(two)) => same!(one, two, Setting::Meta),
            (Setting::Style(id, one), Setting::Style(other, two)) if id == other => {
                same!(one, two, |change| Setting::Style(
                    id.clone(),
                    Box::new(change)
                ))
            }
            (Setting::List(id, one), Setting::List(other, two)) if id == other => {
                same!(one, two, |change| Setting::List(*id, change))
            }
            (Setting::Table(id, one), Setting::Table(other, two)) if id == other => {
                same!(one, two, |change| Setting::Table(*id, change))
            }
            (Setting::Row(id, row, one), Setting::Row(other, other_row, two))
                if (id, row) == (other, other_row) =>
            {
                same!(one, two, |change| Setting::Row(*id, *row, change))
            }
            (Setting::Column(id, column, one), Setting::Column(other, other_column, two))
                if (id, column) == (other, other_column) =>
            {
                same!(one, two, |change| Setting::Column(*id, *column, change))
            }
            (Setting::Merge(id, cell, one), Setting::Merge(other, other_cell, two))
                if (id, cell) == (other, other_cell) =>
            {
                let change = change_after(one, two, wins);
                Some(change.map(|change| Setting::Merge(*id, *cell, change)))
            }
            _ => None,
        }
    }
}

impl Part {
    fn is_same_part(&self, other: &Part) -> bool {
        match (self, other) {
            (Part::Style(one), Part::Style(other)) => one.id == other.id,
            (Part::List(one, _), Part::List(other, _)) => one == other,
            (Part::Image(one, _), Part::Image(other, _)) => one == other,
            (Part::Table(one, _), Part::Table(other, _)) => one == other,
            (Part::Section(one, _), Part::Section(other, _)) => one == other,
            (Part::Comment(one, _), Part::Comment(other, _)) => one == other,
            _ => false,
        }
    }

    fn is_style(&self, id: &StyleId) -> bool {
        matches!(self, Part::Style(style) if style.id == *id)
    }

    /// Whether text names it.
    fn is_in_runs(&self, runs: &[Run]) -> bool {
        runs.iter().any(|run| match self {
            Part::Image(id, _) => run.props.image.is_some_and(|image| image.image == *id),
            _ => run.props.style.as_ref().is_some_and(|id| self.is_style(id)),
        })
    }

    fn is_in_paragraph(&self, paragraph: &Paragraph) -> bool {
        self.is_style(&paragraph.style)
            || matches!(self, Part::List(id, _) if paragraph.list.is_some_and(|l| l.list == *id))
            || matches!(self, Part::Section(id, _) if paragraph.section == Some(*id))
            || self.is_in_runs(&paragraph.runs)
    }

    fn is_in_run_attribute(&self, attribute: &RunAttribute) -> bool {
        match (attribute, self) {
            (RunAttribute::Style(Some(id)), _) => self.is_style(id),
            (RunAttribute::Image(Some(image)), Part::Image(id, _)) => image.image == *id,
            _ => false,
        }
    }

    /// Whether a step leaves something that names it, or would when undone.
    fn is_named_by(&self, step: &Step) -> bool {
        match step {
            Step::InsertText { runs, .. } | Step::DeleteText { runs, .. } => self.is_in_runs(runs),
            Step::FormatText { stretches, .. } => stretches
                .iter()
                .flat_map(|stretch| &stretch.changes)
                .any(|change| self.is_in_run_attribute(&change.new)),
            Step::Split { format, .. } | Step::Join { format, .. } => self.is_in_paragraph(format),
            Step::InsertBlocks { blocks, .. } | Step::DeleteBlocks { blocks, .. } => blocks
                .iter()
                .filter_map(Block::as_paragraph)
                .any(|paragraph| self.is_in_paragraph(paragraph)),
            Step::Set(Setting::Paragraph(_, change)) => match (&change.new, self) {
                (ParagraphAttribute::Style(id), _) => self.is_style(id),
                (ParagraphAttribute::List(Some(list)), Part::List(id, _)) => list.list == *id,
                (ParagraphAttribute::Section(Some(one)), Part::Section(other, _)) => one == other,
                _ => false,
            },
            Step::Set(Setting::Style(id, change)) if !self.is_style(id) => match &change.new {
                StyleAttribute::BasedOn(Some(id)) | StyleAttribute::Next(Some(id)) => {
                    self.is_style(id)
                }
                StyleAttribute::Run(attribute) => self.is_in_run_attribute(attribute),
                _ => false,
            },
            Step::Add(part) => match &**part {
                Part::Style(style) => {
                    let named = [&style.based_on, &style.next, &style.run.style];
                    named.into_iter().flatten().any(|id| self.is_style(id))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Makes a step's change to it, if it is one of it.
    fn amend(&mut self, step: &Step) -> bool {
        match (self, step) {
            (Part::Style(style), Step::Set(Setting::Style(id, change))) if style.id == *id => {
                make(change, style)
            }
            (Part::List(id, list), Step::Set(Setting::List(other, change))) if id == other => {
                make(change, list)
            }
            (Part::Section(id, section), Step::Set(Setting::Section(other, change)))
                if id == other =>
            {
                make(change, section)
            }
            (Part::Comment(id, comment), Step::Set(Setting::Comment(other, change)))
                if id == other =>
            {
                make(change, comment)
            }
            (Part::Table(id, table), Step::Set(setting)) if setting.table() == Some(*id) => {
                table.apply_setting(setting)
            }
            (
                Part::Table(id, table),
                Step::InsertLines {
                    table: other,
                    after,
                    lines,
                },
            ) if id == other => table.insert_lines(*after, lines).is_ok(),
            (
                Part::Table(id, table),
                Step::DeleteLines {
                    table: other,
                    after,
                    lines,
                },
            ) if id == other => table.delete_lines(*after, lines).is_ok(),
            _ => false,
        }
    }
}

/// A step that meets one that removes a part.
fn remove_meets(a: &Step, b: &Step, part: &Part) -> Met {
    if part.is_named_by(a) {
        return drop_loser(a, b, Side::B);
    }
    let mut part = part.clone();
    match part.amend(a) {
        true => Met::both([], [Step::Remove(Box::new(part))]),
        false => Met::both([a.clone()], [b.clone()]),
    }
}

// ----- Blocks and lines ----------------------------------------------------

fn block_of(id: BlockId, paragraph: Paragraph) -> Block {
    Block {
        id,
        content: crate::BlockContent::Paragraph(paragraph),
    }
}

pub(crate) fn holds(blocks: &[Block], id: BlockId) -> bool {
    blocks.iter().any(|block| block.id == id)
}

/// Whether blocks put in after another are in a story that goes: then they
/// go with it. Blocks that start a story themselves stay.
fn goes_with_story(after: Option<BlockId>, blocks: &[Block], gone: &[Block]) -> bool {
    let place = gone.iter().position(|block| Some(block.id) == after);
    let starts_story = blocks.first().is_some_and(Block::is_boundary);
    place.is_some_and(|place| gone[..=place].iter().any(Block::is_boundary)) && !starts_story
}

/// The block `after` once `tail` is joined to the one before it.
fn joined(after: Option<BlockId>, at: &Position, tail: &BlockId) -> Option<BlockId> {
    match after == Some(*tail) {
        true => Some(at.block),
        false => after,
    }
}

/// Blocks with a step's change made to the one it is about.
fn amended(blocks: &[Block], step: &Step) -> Vec<Block> {
    let mut blocks = blocks.to_vec();
    let id = match step {
        Step::InsertText { at, .. } | Step::DeleteText { at, .. } | Step::FormatText { at, .. } => {
            at.block
        }
        Step::Set(Setting::Paragraph(id, _)) => *id,
        _ => return blocks,
    };
    let block = blocks.iter_mut().find(|block| block.id == id);
    if let Some(paragraph) = block.and_then(Block::as_paragraph_mut) {
        match step {
            Step::InsertText { at, runs } => {
                paragraph.insert_runs(at.offset, runs.iter().cloned());
            }
            Step::DeleteText { at, runs } => {
                paragraph.delete(at.offset..at.offset + runs_len(runs));
            }
            Step::FormatText { at, stretches } => {
                // It fits: the step was made to this very paragraph.
                let _ = paragraph.change_format(at.offset, stretches);
            }
            Step::Set(Setting::Paragraph(_, change)) => change.new.put(paragraph),
            _ => {}
        }
    }
    blocks
}

/// Two paragraphs being joined meets blocks being deleted. `a` is the step
/// that joins them.
fn join_meets_delete(
    a: &Step,
    (at, tail, format): (&Position, BlockId, &Paragraph),
    after: Option<BlockId>,
    blocks: &[Block],
) -> Met {
    let delete = |after: Option<BlockId>, blocks: Vec<Block>| Step::DeleteBlocks { after, blocks };
    let head_at = blocks.iter().position(|block| block.id == at.block);
    let tail_at = blocks.iter().position(|block| block.id == tail);
    match (head_at, tail_at) {
        (None, None) => Met::both(
            [a.clone()],
            [delete(joined(after, at, &tail), blocks.to_vec())],
        ),
        // Both go, joined.
        (Some(head), Some(tail)) => {
            let mut blocks = blocks.to_vec();
            let second = blocks.remove(tail);
            if let (Some(first), Some(second)) =
                (blocks[head].as_paragraph_mut(), second.as_paragraph())
            {
                first.append(second.runs.iter().cloned());
            }
            Met::both([], [delete(after, blocks)])
        }
        // The second goes: its text, now in the first, does.
        (None, Some(tail)) => {
            let runs = blocks[tail].as_paragraph().map(|p| p.runs.clone());
            let runs = runs.unwrap_or_default();
            let mut rest = blocks.to_vec();
            rest.remove(tail);
            let mut steps = Vec::new();
            if !runs.is_empty() {
                steps.push(Step::DeleteText { at: *at, runs });
            }
            if !rest.is_empty() {
                steps.push(delete(Some(at.block), rest));
            }
            Met::both([], steps)
        }
        // The first goes, and the second, whose text is in it, stays.
        (Some(_), None) => Met::both(
            [],
            [
                Step::Split {
                    at: *at,
                    tail,
                    format: Box::new(format.clone()),
                },
                delete(after, blocks.to_vec()),
            ],
        ),
    }
}

/// Blocks being deleted meets blocks being moved, some of which may be the
/// same.
fn delete_meets_move(
    after: Option<BlockId>,
    blocks: &[Block],
    moved: &[BlockId],
    from: Option<BlockId>,
    to: Option<BlockId>,
) -> Met {
    let is_gone = |id: Option<BlockId>| id.is_some_and(|id| holds(blocks, id));
    let stays = |id: &BlockId| !holds(blocks, *id);

    // The move, once the blocks are gone.
    let still: Vec<BlockId> = moved.iter().copied().filter(stays).collect();
    let new_from = if is_gone(from) { after } else { from };
    let new_to = if is_gone(to) { after } else { to };
    let goes_nowhere =
        still.is_empty() || new_to == new_from || new_to.is_some_and(|to| still.contains(&to));
    let movement = (!goes_nowhere).then_some(Step::MoveBlocks {
        blocks: still,
        from: new_from,
        to: new_to,
    });

    // The blocks to delete, once the others are moved: those that moved
    // stand together at the new place, and the rest where they stood, except
    // that what moved may now stand among them.
    let (gone_moved, rest): (Vec<Block>, Vec<Block>) = blocks
        .iter()
        .cloned()
        .partition(|block| moved.contains(&block.id));
    let last_left = moved.iter().rev().find(|id| stays(id)).copied();
    // The block before the first deleted one that did not move.
    let before_rest = match after {
        Some(id) if moved.contains(&id) => from,
        _ => after,
    };
    let before_rest = match before_rest == to && !is_gone(to) {
        true => last_left.or(to),
        false => before_rest,
    };
    let split = rest
        .iter()
        .position(|block| Some(block.id) == to)
        .map_or(rest.len(), |index| index + 1);
    let (first, second) = rest.split_at(split);

    let mut steps = Vec::new();
    let mut delete = |after: Option<BlockId>, blocks: &[Block]| {
        if !blocks.is_empty() {
            steps.push(Step::DeleteBlocks {
                after,
                blocks: blocks.to_vec(),
            });
        }
    };
    if let Some(first) = gone_moved.first() {
        let index = moved.iter().position(|id| *id == first.id).unwrap_or(0);
        let before = index.checked_sub(1).map(|index| moved[index]);
        delete(before.or(to), &gone_moved);
    }
    delete(last_left.or(to), second);
    delete(before_rest, first);
    Met::both(steps, Vec::from_iter(movement))
}

/// Something in a row of others that is named by an id.
trait Item: Clone {
    type Id: Copy + PartialEq;
    fn id(&self) -> Self::Id;
}

impl Item for Block {
    type Id = BlockId;
    fn id(&self) -> BlockId {
        self.id
    }
}

impl Item for crate::TableRow {
    type Id = LineId;
    fn id(&self) -> LineId {
        self.id
    }
}

impl Item for crate::TableColumn {
    type Id = LineId;
    fn id(&self) -> LineId {
        self.id
    }
}

/// Items that stand together, put in or taken out after another.
#[derive(Clone)]
struct Placed<T: Item> {
    after: Option<T::Id>,
    items: Vec<T>,
}

impl<T: Item> Placed<T> {
    fn new(after: Option<T::Id>, items: &[T]) -> Self {
        Placed {
            after,
            items: items.to_vec(),
        }
    }

    fn position(&self, id: Option<T::Id>) -> Option<usize> {
        self.items.iter().position(|item| Some(item.id()) == id)
    }

    fn last(&self) -> Option<T::Id> {
        self.items.last().map(Item::id)
    }
}

impl Placed<Block> {
    fn of_blocks(step: &Step) -> Option<Self> {
        match step {
            Step::InsertBlocks { after, blocks } | Step::DeleteBlocks { after, blocks } => {
                Some(Placed::new(*after, blocks))
            }
            _ => None,
        }
    }
}

/// Two steps that each put items in or take some out, as they are after each
/// other. `(true, …)` is one that puts them in.
fn meet_placed<T: Item>(
    (a_inserts, a): (bool, &Placed<T>),
    (b_inserts, b): (bool, &Placed<T>),
    left: Side,
) -> (Vec<Placed<T>>, Vec<Placed<T>>) {
    match (a_inserts, b_inserts) {
        (true, true) => {
            if a.after != b.after {
                return (vec![a.clone()], vec![b.clone()]);
            }
            let after = |first: &Placed<T>, second: &Placed<T>| Placed {
                after: first.last(),
                items: second.items.clone(),
            };
            match left {
                Side::A => (vec![a.clone()], vec![after(a, b)]),
                Side::B => (vec![after(b, a)], vec![b.clone()]),
            }
        }
        (true, false) => {
            let Some(index) = b.position(a.after) else {
                // Not among those that go, but maybe right before them.
                let after = if a.after == b.after {
                    a.last()
                } else {
                    b.after
                };
                let rest = Placed {
                    after,
                    items: b.items.clone(),
                };
                return (vec![a.clone()], vec![rest]);
            };
            let inserted = Placed {
                after: b.after,
                items: a.items.clone(),
            };
            let (first, second) = b.items.split_at(index + 1);
            let mut parts = vec![Placed {
                after: b.after,
                items: first.to_vec(),
            }];
            if !second.is_empty() {
                parts.push(Placed {
                    after: a.last(),
                    items: second.to_vec(),
                });
            }
            (vec![inserted], parts)
        }
        (false, true) => {
            let (b, a) = meet_placed((true, b), (false, a), Side::A);
            (a, b)
        }
        (false, false) => {
            let left_of = |one: &Placed<T>, other: &Placed<T>| {
                let items: Vec<T> = one
                    .items
                    .iter()
                    .filter(|item| other.position(Some(item.id())).is_none())
                    .cloned()
                    .collect();
                let after = match other.position(one.after) {
                    Some(_) => other.after,
                    None => one.after,
                };
                Vec::from_iter((!items.is_empty()).then_some(Placed { after, items }))
            };
            (left_of(a, b), left_of(b, a))
        }
    }
}
