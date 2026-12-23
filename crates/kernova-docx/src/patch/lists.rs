//! `numbering.xml`: lists that are new, or count otherwise than they did.

use super::props::made;
use super::{Patch, names};
use crate::DocxError;
use crate::export::write_list;
use crate::vocab::REL_NUMBERING;
use kernova_document::{ListDef, ListId, StoryId};
use kernova_ooxml::tree::{Elem, Scope, Tree};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

const CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";

impl Patch<'_, '_> {
    /// Gives every list of the document a number in the file.
    pub(super) fn lists(&mut self) -> Result<bool, DocxError> {
        let was: HashMap<ListId, &ListDef> = (self.base.read.document.lists().iter())
            .map(|(id, def)| (self.base.names.list(*id), def))
            .collect();
        let mut used = BTreeSet::new();
        for (_, paragraph) in self.now.all_paragraphs() {
            let was = paragraph.formatted().and_then(|was| was.format.list);
            used.extend(paragraph.list.into_iter().chain(was).map(|list| list.list));
        }
        let anew: Vec<(ListId, &ListDef)> = (used.into_iter())
            .filter_map(|id| Some((id, self.now.list(id)?)))
            .filter(|(id, def)| was.get(id) != Some(def) || !self.base.lists.contains_key(id))
            .collect();
        if anew.is_empty() {
            return Ok(false);
        }
        let main = self.base.read.main.clone();
        let editor = &mut self.shared.editor;
        let known = (editor.related(&main, "/numbering")?).filter(|part| editor.has_part(part));
        let part = match known {
            Some(part) => part,
            None => {
                let part = editor.add("word/numbering.xml", CONTENT_TYPE, Vec::new())?;
                let kind = self.shared.kind(REL_NUMBERING);
                self.shared.editor.relate(&main, &kind, &part, false)?;
                part
            }
        };
        // One that cannot be read was not used for anything.
        let mut tree = match self.shared.editor.tree(&part, &[]) {
            Ok(Some(tree)) if tree.root.is("w:numbering") => tree,
            _ => Tree::new(Elem::new(&Scope::of(&["w"]), "w:numbering")),
        };
        let mut numbering = Numbering {
            root: &mut tree.root,
        };
        let likes = self.likes(&was, &anew);
        for ((id, def), like) in anew.into_iter().zip(likes) {
            let like = like.and_then(|like| Some((was.get(&like)?, *self.base.lists.get(&like)?)));
            let number = match like {
                Some((old, number)) if old.kind == def.kind => numbering.restart(number, def.start),
                _ => None,
            };
            let number = number.unwrap_or_else(|| numbering.add(def));
            Rc::make_mut(&mut self.ids).lists.insert(id, number);
            if was.contains_key(&id) {
                Rc::make_mut(&mut self.ids).changed_lists.insert(id);
            }
        }
        self.shared.editor.put_tree(&part, &tree)?;
        Ok(true)
    }

    /// The lists of the file that new ones count like: the ones that their
    /// paragraphs were in, or that paragraphs with the same text are in.
    fn likes(
        &self,
        was: &HashMap<ListId, &ListDef>,
        anew: &[(ListId, &ListDef)],
    ) -> Vec<Option<ListId>> {
        let mut by_block = HashMap::new();
        let mut by_text = HashMap::new();
        for text in &self.base.texts {
            for paragraph in &text.paragraphs {
                let Some(list) = paragraph.paragraph.list.map(|list| list.list) else {
                    continue;
                };
                by_block.insert(paragraph.id, list);
                by_text.entry(paragraph.paragraph.text()).or_insert(list);
            }
        }
        let mut found: HashMap<ListId, ListId> = HashMap::new();
        let stories = self.now.stories().map(|(id, _)| id);
        for story in std::iter::once(StoryId::BODY).chain(stories) {
            for (id, paragraph) in names::paragraphs(self.now.story(story).unwrap_or_default()) {
                let Some(list) = paragraph.list.map(|list| list.list) else {
                    continue;
                };
                if found.contains_key(&list) {
                    continue;
                }
                let like = (by_block.get(&id)).or_else(|| by_text.get(&paragraph.text()));
                if let Some(like) = like.copied() {
                    found.insert(list, like);
                }
            }
        }
        let own = |id: &ListId| was.contains_key(id).then_some(*id);
        (anew.iter())
            .map(|(id, _)| own(id).or_else(|| found.get(id).copied()))
            .collect()
    }
}

struct Numbering<'t> {
    root: &'t mut Elem,
}

impl Numbering<'_> {
    fn next(&self, name: &str, attr: &str) -> i64 {
        let ids = self.root.children_named(name);
        let ids = ids.filter_map(|elem| elem.attr(attr)?.trim().parse::<i64>().ok());
        ids.max().unwrap_or(0).max(0).saturating_add(1)
    }

    /// Puts in an element after the last of its name.
    fn insert(&mut self, elem: Elem) {
        const ORDER: [&str; 4] = [
            "w:numPicBullet",
            "w:abstractNum",
            "w:num",
            "w:numIdMacAtCleanup",
        ];
        self.root.insert_ordered(elem, &ORDER);
    }

    /// A new list as Kernova writes it.
    fn add(&mut self, def: &ListDef) -> i64 {
        let id = self.next("w:abstractNum", "w:abstractNumId");
        let scope = self.root.scope().clone();
        let index = usize::try_from(id).unwrap_or(0);
        let elem = made(&scope, "w:abstractNum", |w| {
            write_list(w, def, index, 0x4B4E_0000 + (index & 0xFFFF))
        });
        self.insert(elem);
        self.number(id)
    }

    /// The same list as one there is, counted anew from `start`.
    fn restart(&mut self, number: i64, start: u32) -> Option<i64> {
        let is_own =
            |num: &&Elem| num.attr("w:numId").and_then(|id| id.trim().parse().ok()) == Some(number);
        let mut copy = self.root.children_named("w:num").find(is_own)?.clone();
        let id = self.next("w:num", "w:numId");
        copy.set_attr("w:numId", id.to_string());
        copy.remove_attr("w16cid:durableId");
        let scope = copy.scope().clone();
        let start = Elem::new(&scope, "w:startOverride").with("w:val", start.to_string());
        let is_first = |elem: &&mut Elem| {
            elem.is("w:lvlOverride") && elem.attr("w:ilvl").map(str::trim) == Some("0")
        };
        let own = copy.elements_mut().find(is_first);
        match own {
            Some(own) => own.put(start, &["w:startOverride", "w:lvl"]),
            None => {
                let first = Elem::new(&scope, "w:lvlOverride").with("w:ilvl", "0");
                let place = copy
                    .items()
                    .iter()
                    .position(|item| item.is("w:lvlOverride"));
                let place = place.unwrap_or(copy.items().len());
                copy.items_mut().insert(place, first.holding(start).into());
            }
        }
        self.insert(copy);
        Some(id)
    }

    /// A `w:num` of its own for a definition.
    fn number(&mut self, list: i64) -> i64 {
        let id = self.next("w:num", "w:numId");
        let scope = self.root.scope().clone();
        let list = Elem::new(&scope, "w:abstractNumId").with("w:val", list.to_string());
        let num = Elem::new(&scope, "w:num").with("w:numId", id.to_string());
        self.insert(num.holding(list));
        id
    }
}
