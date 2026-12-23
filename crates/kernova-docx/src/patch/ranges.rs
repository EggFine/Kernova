//! The marks in the body that say what the comments are on.
//!
//! As long as a comment is on the same text its marks stay where they are,
//! like anything else between the letters. One that is on other text now, or
//! is new, gets new marks around that. The old ones are taken out of the
//! finished part, wherever they are.

use super::props::{FileIds, made};
use super::weave::At;
use crate::export::comments::write_reference;
use crate::vocab::COMMENT_REFERENCE;
use kernova_document::{Paragraph, StoryId};
use kernova_ooxml::tree::{Edit, Elem, Scope};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A comment with its replies, as the file has it and as it is now.
#[derive(Clone, Debug, Default)]
pub(super) struct Thread {
    /// The numbers its comments had in the file, the first one first.
    pub was: Vec<String>,
    /// Those they are to have.
    pub now: Vec<String>,
}

/// The marks that go into a text and those that go out of it.
#[derive(Default)]
pub(super) struct NewMarks {
    /// What goes before a letter, and what goes after one.
    pub before: HashMap<At, Vec<Elem>>,
    pub after: HashMap<At, Vec<Elem>>,
    /// The numbers of the comments whose other marks go.
    pub gone: HashSet<String>,
}

/// The first and the last letter that each comment is on. The end of a
/// paragraph stands for one without text.
pub(super) fn on<'p>(
    paragraphs: impl Iterator<Item = (usize, &'p Paragraph)>,
) -> HashMap<StoryId, (At, At)> {
    let mut found: HashMap<StoryId, (At, At)> = HashMap::new();
    let mut note = |id: StoryId, first: At, last: At| {
        found.entry(id).or_insert((first, last)).1 = last;
    };
    for (place, paragraph) in paragraphs {
        if !paragraph.has_comments() {
            continue;
        }
        let mut letter = 0;
        for run in &paragraph.runs {
            let count = run.text.chars().count();
            if count > 0 {
                for id in run.props.comments.iter() {
                    note(id, (place, letter), (place, letter + count - 1));
                }
            }
            letter += count;
        }
        // One on the paragraph is on all of the text that this has got since.
        for id in paragraph.comments.iter() {
            note(id, (place, 0), (place, letter.saturating_sub(1)));
        }
    }
    found
}

/// Tells a mark that was just made from those that were there.
const NEW: &str = "new";

impl NewMarks {
    /// Marks the letters from the first to the last for comments.
    pub fn add(
        &mut self,
        scope: &Arc<Scope>,
        ids: &[String],
        (first, last): (At, At),
        styles: &FileIds,
    ) {
        let range =
            |name: &str, id: &String| Elem::new(scope, name).with("w:id", id).with(NEW, "1");
        let starts = ids.iter().map(|id| range("w:commentRangeStart", id));
        self.before.entry(first).or_default().extend(starts);
        let after = self.after.entry(last).or_default();
        for id in ids {
            after.push(range("w:commentRangeEnd", id));
            let mut run = made(scope, "w:r", |w| {
                write_reference(w, "w:commentReference", &[("w:id", id)])
            });
            if let Some(style) = run
                .child_mut("w:rPr")
                .and_then(|props| props.child_mut("w:rStyle"))
            {
                style.set_attr("w:val", styles.style(&COMMENT_REFERENCE));
            }
            if let Some(mark) = run.child_mut("w:commentReference") {
                mark.set_attr(NEW, "1");
            }
            after.push(run);
        }
    }
}

/// Takes the marks of some comments out of a part, but for new ones.
pub(super) fn clean(root: &mut Elem, gone: &HashSet<String>) {
    let is_old = |elem: &Elem| {
        elem.attr(NEW).is_none() && elem.attr("w:id").is_some_and(|id| gone.contains(id.trim()))
    };
    root.edit(&mut |elem| {
        let is_gone = match elem.name() {
            "w:commentRangeStart" | "w:commentRangeEnd" => is_old(elem),
            // A run that held nothing but the mark goes with it.
            "w:r" => {
                let mut inside = elem.elements().filter(|elem| !elem.is("w:rPr")).peekable();
                inside.peek().is_some()
                    && inside.all(|elem| elem.is("w:commentReference") && is_old(elem))
            }
            "w:commentReference" => is_old(elem),
            _ => false,
        };
        if is_gone {
            return Edit::Drop;
        }
        if elem.attr(NEW).is_none() {
            return Edit::Keep;
        }
        let mut elem = elem.clone();
        elem.remove_attr(NEW);
        Edit::Change(elem)
    });
}
