//! The parts that hold the comments: what they say, and what is said of
//! them in the parts beside.

use super::arrange::{Node, arrange};
use super::base::BaseText;
use super::notes::Refs;
use super::props::made;
use super::ranges::Thread;
use super::{Patch, weave};
use crate::DocxError;
use crate::export::comments::{dates, write_reference};
use crate::vocab::{COMMENT_REFERENCE, REL_COMMENTS, REL_COMMENTS_EXTENDED};
use kernova_document::{Comment, StoryId};
use kernova_ooxml::tree::{Elem, Scope, Tree};
use std::collections::{HashMap, HashSet};

const CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
const CONTENT_TYPE_EXTENDED: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml";

/// A comment that is in the file or is to be.
struct Entry {
    story: StoryId,
    /// Its `w:id`.
    id: String,
    /// The first comment of its thread, if it is a reply.
    reply_to: Option<StoryId>,
    done: bool,
    /// The names of the paragraphs it had.
    old_paragraphs: Vec<String>,
    is_new: bool,
}

/// The names of the paragraphs in an element.
fn names_in(elem: &Elem) -> Vec<String> {
    let mut names = Vec::new();
    elem.walk(&mut |elem| {
        if elem.is("w:p") {
            names.extend(
                elem.attr("w14:paraId")
                    .map(|name| name.trim().to_uppercase()),
            );
        }
    });
    names
}

/// The last paragraph of a comment, by whose name the other parts know it.
fn last_paragraph(comment: &mut Elem) -> Option<&mut Elem> {
    comment.elements_mut().rev().find(|elem| elem.is("w:p"))
}

/// Gives out names of eight hexadecimal digits that nothing has yet.
struct FreeNames {
    taken: HashSet<String>,
    last: u32,
}

impl FreeNames {
    fn next(&mut self) -> String {
        loop {
            // Those from 80000000 on mean something else to Word. The steps
            // go through all others before one comes again.
            self.last = self.last.wrapping_add(0x1E35_A7BD) & 0x7FFF_FFFF;
            let name = format!("{:08X}", self.last);
            if self.last != 0 && self.last != 0x7FFF_FFFF && self.taken.insert(name.clone()) {
                return name;
            }
        }
    }
}

impl Patch<'_, '_> {
    /// Writes the comments of the document, and finds which marks each
    /// thread has and is to have in the body.
    pub(super) fn comments(&mut self) -> Result<bool, DocxError> {
        let base = self.base;
        let was = &base.read.document;
        let own: Vec<&BaseText<'_>> = base.texts.iter().filter(|text| text.is_comment).collect();
        let threads = self.now.comment_threads();
        if own.is_empty() && threads.is_empty() {
            return Ok(false);
        }
        let id_of =
            |text: &BaseText<'_>| text.root.attr("w:id").unwrap_or_default().trim().to_owned();
        let known: HashMap<StoryId, &BaseText<'_>> = own
            .iter()
            .filter_map(|text| Some((text.story?, *text)))
            .collect();
        let mut last = own
            .iter()
            .filter_map(|text| id_of(text).parse::<i64>().ok())
            .max();
        let mut entries: Vec<Entry> = Vec::new();
        for thread in &threads {
            let done = self.now.comment(thread.id).is_some_and(|first| first.done);
            for story in thread.comments() {
                let text = known.get(&story);
                entries.push(Entry {
                    story,
                    id: text.map_or_else(
                        || {
                            let next = last.map_or(0, |last| last.max(-1) + 1);
                            last = Some(next);
                            next.to_string()
                        },
                        |text| id_of(text),
                    ),
                    reply_to: (story != thread.id).then_some(thread.id),
                    done: done && story == thread.id,
                    old_paragraphs: text.map(|text| names_in(text.root)).unwrap_or_default(),
                    is_new: text.is_none(),
                });
            }
        }
        self.threads = threads_of(self, &own, &entries);

        // What is said of each comment, but for its text.
        let is_same = |entry: &Entry| {
            let text = known.get(&entry.story)?;
            let old = base.stories_of(text).and_then(|old| was.comment(old))?;
            let new = self.now.comment(entry.story)?;
            let reply_to = old.reply_to.and_then(|id| base.names.story(id));
            Some(old.done == new.done && reply_to == new.reply_to)
        };
        let mut is_changed = own.len() != entries.len();
        let mut is_told_otherwise = is_changed;
        for entry in &entries {
            is_told_otherwise |= is_same(entry) != Some(true);
        }

        // What is new is written with the prefixes that the part has.
        let scope = match own.first() {
            Some(text) => {
                let mut root = base.read.trace.texts[text.index].tree.root.clone();
                root.let_ignore("w14");
                root.let_ignore("w16du");
                root.scope().clone()
            }
            None => Scope::of(&["w", "r", "wp", "a", "pic", "mc", "w14", "w16du"]),
        };
        let mut elems: Vec<(Option<usize>, Elem, bool)> = Vec::new();
        let part = match own.first() {
            Some(text) => text.part.to_owned(),
            None => {
                let editor = &mut self.shared.editor;
                match editor.related(&base.read.main, "/comments")? {
                    Some(part) if editor.has_part(&part) => part,
                    _ => editor.add("word/comments.xml", CONTENT_TYPE, Vec::new())?,
                }
            }
        };
        let mut free = self.free_names();
        for entry in &entries {
            let Some(comment) = self.now.comment(entry.story) else {
                continue;
            };
            let place = known.get(&entry.story).map(|text| weave::start(text.root));
            let (elem, is_same) = match known.get(&entry.story) {
                Some(text) => {
                    let old = base.stories_of(text).and_then(|old| was.comment(old));
                    self.known_comment(text, entry.story, old, comment)?
                }
                None => {
                    let elem = Elem::new(&scope, "w:comment").with("w:id", &entry.id);
                    (self.new_comment(&part, elem, entry.story, comment)?, false)
                }
            };
            is_changed |= !is_same;
            elems.push((place, elem, is_same));
        }
        if !is_changed && !is_told_otherwise {
            return Ok(false);
        }

        // The parts beside know a comment by the name of its last paragraph.
        let mut names: Vec<String> = Vec::new();
        for (_, elem, is_same) in &mut elems {
            let name = last_paragraph(elem).and_then(|last| {
                if last.attr("w14:paraId").is_none() {
                    last.set_attr("w14:paraId", free.next());
                    *is_same = false;
                }
                Some(last.attr("w14:paraId")?.trim().to_uppercase())
            });
            names.push(name.unwrap_or_default());
        }

        let mut tree = match own.first() {
            Some(text) => (*base.read.trace.texts[text.index].tree).clone(),
            None => Tree::new(Elem::new(&scope, "w:comments")),
        };
        let was_refs = Refs::of(&tree.root);
        tree.root.let_ignore("w14");
        if elems
            .iter()
            .any(|(_, elem, _)| elem.attr("w16du:dateUtc").is_some())
        {
            tree.root.let_ignore("w16du");
        }
        let places: HashSet<usize> = own.iter().map(|text| weave::start(text.root)).collect();
        // Those of the file stay in their order, and new ones follow the
        // thread they are in.
        let nodes: Vec<Node> = in_file_order(elems)
            .into_iter()
            .map(|(was, elem, is_same)| Node { was, elem, is_same })
            .collect();
        *tree.root.items_mut() = arrange(&tree.root, &|place| places.contains(&place), nodes);
        let was = own
            .first()
            .map(|text| &base.read.trace.texts[text.index].tree.root);
        let nothing = Elem::new(&scope, "w:comments");
        super::changes::finish_changes(&mut tree.root, was.unwrap_or(&nothing), &mut self.moves);
        let now_refs = Refs::of(&tree.root);
        self.shared.editor.put_tree(&part, &tree)?;
        self.drop_unnamed(&part, &was_refs, &now_refs)?;
        let kind = self.shared.kind(REL_COMMENTS);
        self.shared
            .editor
            .relate(&base.read.main, &kind, &part, false)?;

        self.told_beside(&entries, &names, &mut free)?;
        Ok(true)
    }

    /// The names of paragraphs that can still be given.
    fn free_names(&self) -> FreeNames {
        let mut taken = HashSet::new();
        for text in &self.base.texts {
            taken.extend(names_in(text.root));
        }
        FreeNames {
            taken,
            last: 0x4B4E_0000,
        }
    }

    /// A comment that the file has, as it is now, and whether that is as it
    /// was.
    fn known_comment(
        &mut self,
        text: &BaseText<'_>,
        story: StoryId,
        old: Option<&Comment>,
        now: &Comment,
    ) -> Result<(Elem, bool), DocxError> {
        let mut elem = text.root.clone();
        let mut is_same = true;
        if let Some(mut new) = self.woven(text, story, false)? {
            is_same = false;
            let blocks = new.blocks();
            *elem.items_mut() = self.holder(text, text.root, blocks, &mut new)?;
        }
        if old.is_none_or(|old| old.by != now.by || old.initials != now.initials) {
            is_same = false;
            sign(&mut elem, now);
        }
        Ok((elem, is_same))
    }

    /// Writes a comment that the file does not have.
    fn new_comment(
        &mut self,
        part: &str,
        mut elem: Elem,
        story: StoryId,
        comment: &Comment,
    ) -> Result<Elem, DocxError> {
        sign(&mut elem, comment);
        let holder = elem.clone();
        let text = BaseText::empty(part, &holder);
        if let Some(mut new) = self.woven(&text, story, true)? {
            let blocks = new.blocks();
            let items = self.holder(&text, &holder, blocks, &mut new)?;
            elem.items_mut().extend(items);
        }
        if !elem.elements().any(|elem| elem.is("w:p")) {
            let paragraph = Elem::new(elem.scope(), "w:p");
            elem.push(paragraph);
        }
        // Its text starts with a mark of its own.
        let mut mark = made(elem.scope(), "w:r", |w| {
            write_reference(w, "w:annotationRef", &[])
        });
        if let Some(style) = mark
            .child_mut("w:rPr")
            .and_then(|props| props.child_mut("w:rStyle"))
        {
            style.set_attr("w:val", self.ids.style(&COMMENT_REFERENCE));
        }
        if let Some(first) = elem.child_mut("w:p") {
            let place = usize::from(first.items().first().is_some_and(|item| item.is("w:pPr")));
            first.items_mut().insert(place, mark.into());
        }
        Ok(elem)
    }

    /// Says in the parts beside which comments reply to which, which are
    /// dealt with, and who wrote them.
    fn told_beside(
        &mut self,
        entries: &[Entry],
        names: &[String],
        free: &mut FreeNames,
    ) -> Result<(), DocxError> {
        let main = self.base.read.main.clone();
        let by_story: HashMap<StoryId, &String> =
            entries.iter().map(|entry| entry.story).zip(names).collect();
        let matters = entries
            .iter()
            .any(|entry| entry.reply_to.is_some() || entry.done);
        let extended = self.beside(&main, "/commentsExtended")?;
        if extended.is_some() || matters {
            let (part, mut tree) = match extended {
                Some(known) => known,
                None => {
                    let editor = &mut self.shared.editor;
                    let part = editor.add(
                        "word/commentsExtended.xml",
                        CONTENT_TYPE_EXTENDED,
                        Vec::new(),
                    )?;
                    editor.relate(&main, REL_COMMENTS_EXTENDED, &part, false)?;
                    let root = Elem::new(&Scope::of(&["w15"]), "w15:commentsEx");
                    (part, Tree::new(root))
                }
            };
            let told = told(
                &mut tree.root,
                "w15:commentEx",
                "w15:paraId",
                entries,
                names,
            );
            for (elem, entry) in told.into_iter().zip(entries) {
                let parent = entry.reply_to.and_then(|id| by_story.get(&id));
                let old = elem
                    .attr("w15:paraIdParent")
                    .map(|name| name.trim().to_uppercase());
                if old.as_ref() != parent.copied() {
                    elem.put_attr("w15:paraIdParent", parent.map(|name| name.as_str()));
                }
                let is_done = |value: &str| matches!(value.trim(), "1" | "true" | "on");
                if elem.attr("w15:done").is_some_and(is_done) != entry.done
                    && (entry.reply_to.is_none() || entry.is_new)
                    || elem.attr("w15:done").is_none()
                {
                    elem.set_attr("w15:done", if entry.done { "1" } else { "0" });
                }
            }
            self.shared.editor.put_tree(&part, &tree)?;
        }

        let mut durable: Vec<Option<String>> = vec![None; entries.len()];
        let mut had: HashSet<String> = HashSet::new();
        if let Some((part, mut tree)) = self.beside(&main, "/commentsIds")? {
            let of = |elem: &Elem| Some(elem.attr("w16cid:durableId")?.trim().to_uppercase());
            had.extend(tree.root.elements().filter_map(of));
            let told = told(
                &mut tree.root,
                "w16cid:commentId",
                "w16cid:paraId",
                entries,
                names,
            );
            for (elem, durable) in told.into_iter().zip(&mut durable) {
                if elem.attr("w16cid:durableId").is_none() {
                    elem.set_attr("w16cid:durableId", free.next());
                }
                *durable = of(elem);
            }
            self.shared.editor.put_tree(&part, &tree)?;
        }
        if let Some((part, mut tree)) = self.beside(&main, "/commentsExtensible")? {
            const NAME: &str = "w16cex:commentExtensible";
            const BY: &str = "w16cex:durableId";
            let known: HashSet<&String> = durable.iter().flatten().collect();
            let name = |elem: &Elem| Some(elem.attr(BY)?.trim().to_uppercase());
            tree.root.items_mut().retain(|item| {
                let name = item.as_elem().filter(|elem| elem.is(NAME)).and_then(name);
                name.is_none_or(|name| !had.contains(&name) || known.contains(&name))
            });
            let scope = tree.root.scope().clone();
            for (entry, durable) in entries.iter().zip(&durable) {
                let Some(durable) = durable.as_ref().filter(|_| entry.is_new) else {
                    continue;
                };
                let by = self.now.comment(entry.story).map(|comment| &comment.by);
                let mut elem = Elem::new(&scope, NAME).with(BY, durable);
                if let (_, Some(date)) = dates(by.and_then(|by| by.at)) {
                    elem.set_attr("w16cex:dateUtc", date);
                }
                tree.root.push(elem);
            }
            self.shared.editor.put_tree(&part, &tree)?;
        }
        if let Some((part, mut tree)) = self.beside(&main, "/people")? {
            for entry in entries.iter().filter(|entry| entry.is_new) {
                let Some(comment) = self.now.comment(entry.story) else {
                    continue;
                };
                let name = comment.by.author.name();
                let is_known = (tree.root.children_named("w15:person"))
                    .any(|person| person.attr("w15:author") == Some(name));
                if !is_known && !name.is_empty() {
                    let scope = tree.root.scope().clone();
                    let presence = Elem::new(&scope, "w15:presenceInfo")
                        .with("w15:providerId", "None")
                        .with("w15:userId", name);
                    let person = Elem::new(&scope, "w15:person").with("w15:author", name);
                    tree.root.push(person.holding(presence));
                }
            }
            self.shared.editor.put_tree(&part, &tree)?;
        }
        Ok(())
    }

    /// A part beside the comments, if there is one that can be read.
    fn beside(&mut self, main: &str, suffix: &str) -> Result<Option<(String, Tree)>, DocxError> {
        let Some(part) = self.shared.editor.related(main, suffix)? else {
            return Ok(None);
        };
        let tree = self.shared.editor.tree(&part, &[]).ok().flatten();
        Ok(tree.map(|tree| (part, tree)))
    }
}

/// Puts what is new behind what it follows, and the rest in the order the
/// file has it.
fn in_file_order(elems: Vec<(Option<usize>, Elem, bool)>) -> Vec<(Option<usize>, Elem, bool)> {
    let mut groups: Vec<Vec<(Option<usize>, Elem, bool)>> = Vec::new();
    for elem in elems {
        match groups.last_mut() {
            Some(group) if elem.0.is_none() => group.push(elem),
            _ => groups.push(vec![elem]),
        }
    }
    groups.sort_by_key(|group| group[0].0);
    groups.into_iter().flatten().collect()
}

/// Which marks each thread has, and which it is to have.
fn threads_of(
    patch: &Patch<'_, '_>,
    own: &[&BaseText<'_>],
    entries: &[Entry],
) -> HashMap<StoryId, Thread> {
    let base = patch.base;
    let was = &base.read.document;
    let mut threads: HashMap<StoryId, Thread> = HashMap::new();
    for text in own {
        let Some(old) = base.stories_of(text) else {
            continue;
        };
        let first = was.comment(old).and_then(|comment| comment.reply_to);
        let id = text.root.attr("w:id").unwrap_or_default().trim().to_owned();
        let first = base.names.story_id(first.unwrap_or(old));
        threads.entry(first).or_default().was.push(id);
    }
    for entry in entries {
        let first = entry.reply_to.unwrap_or(entry.story);
        threads.entry(first).or_default().now.push(entry.id.clone());
    }
    threads
}

/// Says who wrote a comment and when.
fn sign(elem: &mut Elem, comment: &Comment) {
    let (date, universal) = dates(comment.by.at);
    let initials = Some(comment.initials.as_str()).filter(|initials| !initials.is_empty());
    elem.set_attr("w:author", comment.by.author.name());
    elem.put_attr("w:date", date.as_deref());
    elem.put_attr("w:initials", initials);
    elem.put_attr("w16du:dateUtc", universal.as_deref());
}

/// The elements in a part beside that are about each comment, by the name of
/// a paragraph of it, new ones for those that had none. The others go if
/// they were about a comment.
fn told<'t>(
    root: &'t mut Elem,
    name: &str,
    by: &str,
    entries: &[Entry],
    names: &[String],
) -> Vec<&'t mut Elem> {
    let key = |elem: &Elem| Some(elem.attr(by)?.trim().to_uppercase());
    let mut places: HashMap<String, usize> = HashMap::new();
    for (place, item) in root.items().iter().enumerate() {
        if let Some(own) = item.as_elem().filter(|elem| elem.is(name)).and_then(key) {
            places.entry(own).or_insert(place);
        }
    }
    let scope = root.scope().clone();
    let mut kept: HashMap<usize, usize> = HashMap::new();
    let mut new: Vec<(usize, Elem)> = Vec::new();
    for (index, (entry, paragraph)) in entries.iter().zip(names).enumerate() {
        let mut old = entry.old_paragraphs.iter().rev();
        match old.find_map(|name| places.get(name)) {
            Some(place) => drop(kept.insert(*place, index)),
            None => new.push((index, Elem::new(&scope, name).with(by, paragraph))),
        }
    }
    let mut order: Vec<usize> = Vec::new();
    let mut place = 0;
    root.items_mut().retain_mut(|item| {
        let here = place;
        place += 1;
        let Some(elem) = item.as_elem_mut().filter(|elem| elem.is(name)) else {
            return true;
        };
        let Some(index) = kept.get(&here) else {
            return false;
        };
        if key(elem).as_ref() != Some(&names[*index]) {
            elem.set_attr(by, &names[*index]);
        }
        order.push(*index);
        true
    });
    for (index, elem) in new {
        order.push(index);
        root.push(elem);
    }
    let mut found: Vec<(usize, &mut Elem)> = order
        .into_iter()
        .zip(root.elements_mut().filter(|elem| elem.is(name)))
        .collect();
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, elem)| elem).collect()
}
