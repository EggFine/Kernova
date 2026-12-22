//! Making one step of steps that follow each other.
//!
//! A burst of typing is one thing to undo, and recording each letter as a
//! step of its own would cost many times what was typed. What is undone
//! within a burst, such as a letter typed and deleted again, leaves nothing.

use crate::attributes::{Attribute, Change};
use crate::diff::{push_stretch, trimmed_format};
use crate::step::{Setting, Step, Stretch, runs_len};
use crate::{BlockId, Paragraph, Run};

/// How far back a step looks for one to join, past steps about other things.
/// Dragging a slider changes each selected paragraph again and again.
const REACH: usize = 64;

/// Adds the step made after `steps` to them, as part of an earlier one if it
/// carries that on.
pub(crate) fn push_joined(steps: &mut Vec<Step>, next: Step) {
    for index in (steps.len().saturating_sub(REACH)..steps.len()).rev() {
        match joined(&steps[index], &next) {
            Some(Some(both)) => {
                steps[index] = both;
                return;
            }
            Some(None) => {
                steps.remove(index);
                return;
            }
            None if are_apart(&steps[index], &next) => {}
            None => break,
        }
    }
    steps.push(next);
}

/// Whether two steps are about different paragraphs, and about nothing
/// else, so that neither says anything different after the other.
pub(crate) fn are_apart(a: &Step, b: &Step) -> bool {
    let within = |step: &Step| -> Option<BlockId> {
        match step {
            Step::InsertText { at, .. }
            | Step::DeleteText { at, .. }
            | Step::FormatText { at, .. } => Some(at.block),
            Step::Set(Setting::Paragraph(id, _)) => Some(*id),
            _ => None,
        }
    };
    let is_of = |step: &Step, id: BlockId| match step {
        Step::Split { at, tail, .. } | Step::Join { at, tail, .. } => at.block == id || *tail == id,
        Step::InsertBlocks { blocks, .. } | Step::DeleteBlocks { blocks, .. } => {
            blocks.iter().any(|block| block.id == id)
        }
        Step::MoveBlocks { .. } => false,
        // What a paragraph names, or its place in a table.
        _ => true,
    };
    match (within(a), within(b)) {
        (Some(a), Some(b)) => a != b,
        (Some(id), None) => !is_of(b, id),
        (None, Some(id)) => !is_of(a, id),
        (None, None) => false,
    }
}

/// Two steps, the second made right after the first, as one: `Some(None)` if
/// they come to nothing, `None` if they are not one.
fn joined(first: &Step, second: &Step) -> Option<Option<Step>> {
    match (first, second) {
        (
            Step::InsertText { at, runs },
            Step::InsertText {
                at: other,
                runs: more,
            },
        ) => {
            let into = other.offset.checked_sub(at.offset)?;
            if at.block != other.block || into > runs_len(runs) {
                return None;
            }
            let mut text = text_of(runs);
            text.insert_runs(into, more.iter().cloned());
            Some(Some(Step::InsertText {
                at: *at,
                runs: text.runs,
            }))
        }
        (
            Step::InsertText { at, runs },
            Step::DeleteText {
                at: other,
                runs: gone,
            },
        ) => {
            let start = other.offset.checked_sub(at.offset)?;
            let end = start + runs_len(gone);
            if at.block != other.block || end > runs_len(runs) {
                return None;
            }
            let mut text = text_of(runs);
            text.delete(start..end);
            Some((!text.is_empty()).then_some(Step::InsertText {
                at: *at,
                runs: text.runs,
            }))
        }
        (
            Step::DeleteText { at, runs },
            Step::DeleteText {
                at: other,
                runs: more,
            },
        ) => {
            let into = at.offset.checked_sub(other.offset)?;
            if at.block != other.block || into > runs_len(more) {
                return None;
            }
            let mut text = text_of(more);
            text.insert_runs(into, runs.iter().cloned());
            Some(Some(Step::DeleteText {
                at: *other,
                runs: text.runs,
            }))
        }
        (
            Step::DeleteText { at, runs },
            Step::InsertText {
                at: other,
                runs: back,
            },
        ) => (at == other && runs == back).then_some(None),
        (
            Step::FormatText { at, stretches },
            Step::FormatText {
                at: other,
                stretches: more,
            },
        ) => {
            let lens = |stretches: &[Stretch]| -> Vec<usize> {
                stretches.iter().map(|stretch| stretch.len).collect()
            };
            if at != other || lens(stretches) != lens(more) {
                return None;
            }
            let mut both = Vec::new();
            for (stretch, more) in stretches.iter().zip(more) {
                let mut changes = stretch.changes.clone();
                for change in &more.changes {
                    push_change(&mut changes, change);
                }
                let len = stretch.len;
                push_stretch(&mut both, Stretch { len, changes });
            }
            Some(trimmed_format(*at, both))
        }
        (Step::Set(first), Step::Set(second)) => {
            first.joined(second).map(|setting| setting.map(Step::Set))
        }
        (
            Step::MoveBlocks { blocks, from, .. },
            Step::MoveBlocks {
                blocks: others, to, ..
            },
        ) if blocks == others => Some((from != to).then(|| Step::MoveBlocks {
            blocks: blocks.clone(),
            from: *from,
            to: *to,
        })),
        (
            Step::Split { at, tail, format },
            Step::Join {
                at: other,
                tail: joined,
                format: old,
            },
        )
        | (
            Step::Join { at, tail, format },
            Step::Split {
                at: other,
                tail: joined,
                format: old,
            },
        ) => ((at, tail, format) == (other, joined, old)).then_some(None),
        (
            Step::InsertBlocks { after, blocks },
            Step::DeleteBlocks {
                after: other,
                blocks: gone,
            },
        )
        | (
            Step::DeleteBlocks { after, blocks },
            Step::InsertBlocks {
                after: other,
                blocks: gone,
            },
        ) => (after == other && blocks == gone).then_some(None),
        (Step::Add(part), Step::Remove(gone)) | (Step::Remove(part), Step::Add(gone)) => {
            (part == gone).then_some(None)
        }
        (
            Step::InsertLines {
                table,
                after,
                lines,
            },
            Step::DeleteLines {
                table: other,
                after: other_after,
                lines: gone,
            },
        )
        | (
            Step::DeleteLines {
                table,
                after,
                lines,
            },
            Step::InsertLines {
                table: other,
                after: other_after,
                lines: gone,
            },
        ) => ((table, after, lines) == (other, other_after, gone)).then_some(None),
        _ => None,
    }
}

/// Runs of text as a paragraph, to change them.
fn text_of(runs: &[Run]) -> Paragraph {
    Paragraph {
        runs: runs.to_vec(),
        ..Paragraph::new()
    }
}

/// Adds a change to changes of settings of the same thing made before it.
fn push_change<A: Attribute>(changes: &mut Vec<Change<A>>, next: &Change<A>) {
    let same = |change: &Change<A>| change.new.is_same_setting(&next.new);
    match changes.iter().position(same) {
        None => changes.push(next.clone()),
        Some(index) => {
            changes[index].new = next.new.clone();
            if changes[index].old == changes[index].new {
                changes.remove(index);
            }
        }
    }
}

impl Setting {
    /// A setting changed twice, as one change: `Some(None)` if it is as it
    /// was at first, `None` if the two are different settings.
    fn joined(&self, next: &Setting) -> Option<Option<Setting>> {
        macro_rules! same {
            ($change:ident, $next:ident, $make:expr) => {
                $change.new.is_same_setting(&$next.new).then(|| {
                    let changes = $change.old != $next.new;
                    changes.then(|| $make(Change::new($change.old.clone(), $next.new.clone())))
                })
            };
        }
        match (self, next) {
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
                let both = Change::new(one.old, two.new);
                Some((one.old != two.new).then_some(Setting::Merge(*id, *cell, both)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, random_document, random_edit};
    use crate::{Document, Origin, Position, Transaction};
    use kernova_history::Undoable;

    #[test]
    fn joined_edits_do_what_each_did() {
        let mut fewer = 0;
        for seed in 0..3000 {
            let mut rng = Rng::new(seed);
            let doc = random_document(&mut rng);
            let mut edited = doc.clone();
            let (mut all, mut count) = (Transaction::default(), 0);
            for _ in 0..rng.below(12) {
                // Now and then an edit is undone within the burst.
                let edit = random_edit(&mut edited, &mut rng);
                count += edit.steps.len();
                all.absorb(edit.clone());
                if rng.below(4) == 0 {
                    edited.apply(&edit.inverted()).unwrap();
                    count += edit.steps.len();
                    all.absorb(edit.inverted());
                }
            }
            fewer += count - all.steps.len();
            let mut copy = doc.clone();
            copy.apply(&all)
                .unwrap_or_else(|error| panic!("seed {seed}: {error} {all:?}"));
            assert_eq!(copy, edited, "seed {seed}");
            copy.apply(&all.inverted())
                .unwrap_or_else(|error| panic!("seed {seed}, back: {error} {all:?}"));
            assert_eq!(copy, doc, "seed {seed}, back");
        }
        assert!(fewer > 5000, "{fewer}");
    }

    /// Types letters one by one at the end of the first paragraph, or
    /// deletes the last one for each `<`.
    fn type_burst(doc: &mut Document, keys: &str) -> Transaction {
        let mut all = Transaction::default();
        for key in keys.chars() {
            let (block, paragraph) = doc.paragraphs().next().unwrap();
            let end = Position::new(block, paragraph.len());
            let edit = doc.edit(Origin::User, |tx| match key {
                '<' => {
                    let start = Position::new(block, end.offset - 1);
                    tx.delete(crate::Range::new(start, end)).map(|_| ())
                }
                _ => tx.insert_text(end, &key.to_string()).map(|_| ()),
            });
            all.absorb(edit.unwrap().1);
        }
        all
    }

    #[test]
    fn a_burst_of_typing_is_one_step() {
        let mut doc = Document::new();
        let all = type_burst(&mut doc, "helol<<lo");
        assert_eq!(doc.plain_text(), "hello");
        let [Step::InsertText { runs, .. }] = &all.steps[..] else {
            panic!("{all:?}")
        };
        assert_eq!(*runs, [Run::new("hello")]);
        assert!(type_burst(&mut doc, "ab<<").steps.is_empty());

        let erased = type_burst(&mut doc, "<<<");
        let [Step::DeleteText { runs, .. }] = &erased.steps[..] else {
            panic!("{erased:?}")
        };
        assert_eq!(*runs, [Run::new("llo")]);
    }

    #[test]
    fn a_letter_costs_the_same_however_long_the_document() {
        let costs = [1, 100_000].map(|len| {
            let mut builder = Document::builder();
            for _ in 0..len / 1000 + 1 {
                builder.push(Paragraph::with_text("字".repeat(len.min(1000))));
            }
            let mut doc = builder.build();
            let typed = type_burst(&mut doc, "a");
            let [Step::InsertText { runs, .. }] = &typed.steps[..] else {
                panic!("{typed:?}")
            };
            let text: usize = runs.iter().map(|run| run.text.len()).sum();
            size_of::<Step>() + size_of_val(&runs[..]) + text
        });
        assert_eq!(costs[0], costs[1]);
        // Most of it is room for the letter's formatting.
        assert!(costs[0] <= 320, "{costs:?}");
    }
}
