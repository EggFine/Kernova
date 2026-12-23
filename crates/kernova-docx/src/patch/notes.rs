//! What marks in the text refer to by a number: footnotes and endnotes. One
//! goes with its last mark.

use super::Patch;
use crate::DocxError;
use kernova_ooxml::tree::Elem;
use std::collections::{BTreeSet, HashSet};

/// What a part refers to.
#[derive(Clone, Debug, Default)]
pub(super) struct Refs {
    /// Relationships by their ids.
    pub rels: HashSet<String>,
    /// The marks of notes, with the number of each.
    pub marks: HashSet<(String, String)>,
}

/// The marks, and what they lead to.
const MARKS: [(&str, &str, &str); 2] = [
    ("w:footnoteReference", "/footnotes", "w:footnote"),
    ("w:endnoteReference", "/endnotes", "w:endnote"),
];

impl Refs {
    pub fn of(root: &Elem) -> Refs {
        let mut refs = Refs::default();
        root.walk(&mut |elem| {
            for (name, value) in elem.attrs() {
                if name.starts_with("r:") || name == "o:relid" {
                    refs.rels.insert(value.to_owned());
                }
            }
            if MARKS.iter().any(|(mark, _, _)| elem.is(mark))
                && let Some(id) = elem.attr("w:id")
            {
                refs.marks
                    .insert((elem.name().to_owned(), id.trim().to_owned()));
            }
        });
        refs
    }

    pub fn extend(&mut self, other: Refs) {
        self.rels.extend(other.rels);
        self.marks.extend(other.marks);
    }
}

impl Patch<'_, '_> {
    /// Takes the relationships off a part that nothing in it names any more.
    pub(super) fn drop_unnamed(
        &mut self,
        part: &str,
        was: &Refs,
        now: &Refs,
    ) -> Result<(), DocxError> {
        let gone: HashSet<&String> = was.rels.difference(&now.rels).collect();
        if !gone.is_empty() {
            self.shared
                .editor
                .unrelate(part, |rel| gone.contains(&rel.id))?;
        }
        Ok(())
    }

    /// Copies the notes that are in the text once more, and takes out those
    /// that nothing marks any more.
    pub(super) fn notes(&mut self) -> Result<(), DocxError> {
        let gone: BTreeSet<(String, String)> =
            (self.refs.0.marks.difference(&self.refs.1.marks).cloned()).collect();
        let main = self.base.read.main.clone();
        for (mark, suffix, name) in MARKS {
            let of_mark = gone.iter().filter(|(own, _)| own == mark);
            let ids: HashSet<&String> = of_mark.map(|(_, id)| id).collect();
            let copies: Vec<(String, String)> = (self.shared.notes.iter())
                .filter(|(own, _, _)| own == mark)
                .map(|(_, id, copy)| (id.to_string(), copy.to_string()))
                .collect();
            if ids.is_empty() && copies.is_empty() {
                continue;
            }
            let Some(part) = self.shared.editor.related(&main, suffix)? else {
                continue;
            };
            let Some(mut tree) = self.shared.editor.tree(&part, &[])? else {
                continue;
            };
            let was = Refs::of(&tree.root);
            for (id, copy) in copies {
                let is_own = |note: &&Elem| note.attr("w:id").map(str::trim) == Some(&id);
                let own = tree.root.children_named(name).find(is_own);
                let Some(mut note) = own.cloned() else {
                    continue;
                };
                note.set_attr("w:id", copy);
                let mut next = || {
                    self.shared.last_drawing += 1;
                    self.shared.last_drawing
                };
                super::objects::renumber(&mut note, &mut next);
                tree.root.push(note);
            }
            let is_gone = |note: &Elem| {
                note.attr("w:id")
                    .is_some_and(|id| ids.contains(&id.trim().to_owned()))
            };
            tree.root.items_mut().retain(|item| {
                let note = item.as_elem().filter(|elem| elem.is(name));
                !note.is_some_and(is_gone)
            });
            let now = Refs::of(&tree.root);
            self.shared.editor.put_tree(&part, &tree)?;
            self.drop_unnamed(&part, &was, &now)?;
        }
        // Headers and footers that no section shows any more.
        let named = &self.refs.1.rels;
        let is_text = |kind: &str| kind.ends_with("/header") || kind.ends_with("/footer");
        let was = &self.refs.0.rels;
        self.shared.editor.unrelate(&main, |rel| {
            is_text(&rel.kind) && !named.contains(&rel.id) && was.contains(&rel.id)
        })?;
        Ok(())
    }
}
