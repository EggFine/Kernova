//! Finds the steps between two versions of a paragraph, for edits that give
//! the whole paragraph anew, as an AI rewriting it does. What stayed the
//! same is left alone, so that a cursor in it, a comment on it or someone
//! else's change to it stays where it is.

use crate::attributes::{ParagraphAttribute, RunAttribute};
use crate::step::{Setting, Step, Stretch};
use crate::{BlockId, Paragraph, Position, Run};
use kernova_history::{Attribute, text_changes};

/// The steps that turn the paragraph `id` from `old` into `new`, both with
/// their runs normalized.
pub(crate) fn paragraph_steps(id: BlockId, old: &Paragraph, new: &Paragraph) -> Vec<Step> {
    let mut steps: Vec<Step> = ParagraphAttribute::changes(old, new)
        .into_iter()
        .map(|change| Step::Set(Setting::Paragraph(id, change)))
        .collect();
    let mut current = old.clone();
    for (removed, added) in text_changes(&old.text(), &new.text()).into_iter() {
        // Everything before has its new text already.
        let at = Position::new(id, added.start);
        if !removed.is_empty() {
            let runs = old.slice(removed.clone());
            current.delete(at.offset..at.offset + removed.len());
            steps.push(Step::DeleteText { at, runs });
        }
        if !added.is_empty() {
            let runs = new.slice(added);
            current.insert_runs(at.offset, runs.iter().cloned());
            steps.push(Step::InsertText { at, runs });
        }
    }
    let formatted = format_step(Position::new(id, 0), &current.runs, &new.runs);
    steps.extend(formatted);
    steps
}

/// The step that gives the text of `old`, which starts at `at`, the
/// formatting of `new`, the same text; `None` if it has it.
pub(crate) fn format_step(at: Position, old: &[Run], new: &[Run]) -> Option<Step> {
    let mut stretches = Vec::new();
    let (mut old, mut new) = (old.iter(), new.iter());
    let (mut a, mut b) = (old.next(), new.next());
    // How much of the current runs is done.
    let (mut a_done, mut b_done) = (0, 0);
    while let (Some(from), Some(to)) = (a, b) {
        let len = (from.text.len() - a_done).min(to.text.len() - b_done);
        if len > 0 {
            push_stretch(
                &mut stretches,
                Stretch {
                    len,
                    changes: RunAttribute::changes(&from.props, &to.props),
                },
            );
        }
        (a_done, b_done) = (a_done + len, b_done + len);
        if a_done == from.text.len() {
            (a, a_done) = (old.next(), 0);
        }
        if b_done == to.text.len() {
            (b, b_done) = (new.next(), 0);
        }
    }
    trimmed_format(at, stretches)
}

/// Adds a stretch, making the last one longer if both change the same.
pub(crate) fn push_stretch(stretches: &mut Vec<Stretch>, stretch: Stretch) {
    if stretch.len == 0 {
        return;
    }
    match stretches.last_mut() {
        Some(last) if last.changes == stretch.changes => last.len += stretch.len,
        _ => stretches.push(stretch),
    }
}

/// A formatting step without the stretches at its ends that change nothing,
/// or `None` if none is left.
pub(crate) fn trimmed_format(at: Position, mut stretches: Vec<Stretch>) -> Option<Step> {
    while stretches.last().is_some_and(|last| last.changes.is_empty()) {
        stretches.pop();
    }
    let first = stretches.iter().position(|s| !s.changes.is_empty())?;
    let skipped: usize = stretches.drain(..first).map(|stretch| stretch.len).sum();
    Some(Step::FormatText {
        at: Position::new(at.block, at.offset + skipped),
        stretches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;
    use crate::{RunProps, StyleId};

    #[test]
    fn the_steps_lead_from_any_paragraph_to_any_other() {
        let mut rng = Rng::new(3);
        let id = BlockId(1);
        for _ in 0..3000 {
            let mut random = || {
                let mut paragraph = Paragraph::new();
                for _ in 0..rng.below(6) {
                    let text = ["ab ", "cd", "你好", "，", "e", " ", "好"][rng.below(7)];
                    let props = RunProps {
                        bold: [None, Some(true)][rng.below(2)],
                        font_size: [None, Some(12.0), Some(9.0)][rng.below(3)],
                        ..RunProps::default()
                    };
                    paragraph.push(Run::styled(text, props));
                }
                if rng.chance(30) {
                    paragraph.style = StyleId::QUOTE;
                    paragraph.props.indent_left = Some(12.0);
                }
                paragraph
            };
            let (old, new) = (random(), random());
            let steps = paragraph_steps(id, &old, &new);
            assert_eq!(steps.is_empty(), old == new);
            let mut builder = crate::Document::builder();
            builder.push(old.clone());
            let mut doc = builder.build();
            for step in &steps {
                doc.apply_step(step).unwrap();
            }
            assert_eq!(doc.paragraph(id), Some(&new), "{old:?}");
            for step in steps.iter().rev() {
                doc.apply_step(&step.inverted()).unwrap();
            }
            assert_eq!(doc.paragraph(id), Some(&old), "{new:?}");
        }
    }
}
