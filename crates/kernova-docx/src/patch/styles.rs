//! `styles.xml`: styles that changed, came or went.

use super::Patch;
use super::props::{WORD, made, order_in};
use crate::DocxError;
use crate::export::comments::reference_style;
use crate::export::{styles_part, write_style};
use crate::vocab::{REL_STYLES, unsaid_listing};
use kernova_document::{Document, StoryId, Style, StyleId, StyleListing};
use kernova_ooxml::tree::{Elem, Scope, Tree};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

const CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";

/// What a style says of when Word lists it.
const LISTING: [&str; 4] = [
    "w:uiPriority",
    "w:semiHidden",
    "w:unhideWhenUsed",
    "w:qFormat",
];

impl Patch<'_, '_> {
    pub(super) fn styles(&mut self) -> Result<bool, DocxError> {
        let was = &self.base.read.document;
        let now = self.now;
        let is_known = |style: &Style| self.ids.styles.contains_key(&style.id);
        // Text can be in a style that the file names and does not have. That
        // is left as it is until there is more of it.
        let old_uses = uses(was);
        let mut wanted: HashSet<StyleId> = (uses(now).into_iter())
            .filter(|(id, count)| {
                self.ids.styles.contains_key(id) || old_uses.get(id).is_none_or(|old| old < count)
            })
            .map(|(id, _)| id)
            .collect();
        let is_changed = |style: &&Style| was.styles().get(&style.id) != Some(style);
        wanted.extend(
            now.styles()
                .iter()
                .filter(is_changed)
                .map(|style| style.id.clone()),
        );
        // The marks of comments have a style that text has not.
        let has_comments = !now.comment_threads().is_empty();
        let reference = reference_style();
        let is_new = |id: StoryId| {
            let mut texts = self.base.texts.iter();
            !texts.any(|text| text.is_comment && text.story == Some(id))
        };
        let has_new_comments =
            (now.comment_threads().iter()).any(|thread| thread.comments().any(is_new));
        let needs_reference = has_new_comments && !self.ids.styles.contains_key(&reference.id);
        // Those that others go on from have to be there as well.
        let mut open: Vec<StyleId> = wanted.iter().cloned().collect();
        while let Some(style) = open.pop().and_then(|id| now.styles().get(&id)) {
            for id in style.based_on.iter().chain(&style.next) {
                if wanted.insert(id.clone()) {
                    open.push(id.clone());
                }
            }
        }
        // The document has more styles to choose from than the file; one
        // that nothing uses need not be in it.
        let mut changed: Vec<&Style> = (now.styles().iter())
            .filter(|style| wanted.contains(&style.id))
            .filter(|style| !is_known(style) || is_changed(style))
            .filter(|style| style.id != StyleId::NORMAL || is_changed(style))
            .collect();
        if needs_reference && !changed.iter().any(|style| style.id == reference.id) {
            changed.push(now.styles().get(&reference.id).unwrap_or(&reference));
        }
        // A document that made the marks need not have their style itself.
        let is_for_marks = |style: &Style| has_comments && style.name == reference.name;
        let gone: Vec<&Style> = (was.styles().iter())
            .filter(|style| is_known(style) && !now.styles().contains(&style.id))
            .filter(|style| !is_for_marks(style))
            .collect();
        if changed.is_empty() && gone.is_empty() {
            return Ok(false);
        }
        let main = self.base.read.main.clone();
        let editor = &mut self.shared.editor;
        let known = (editor.related(&main, "/styles")?).filter(|part| editor.has_part(part));
        let tree = match &known {
            Some(part) => editor.tree(part, &[]).ok().flatten(),
            None => None,
        };
        let Some((part, mut tree)) = known.clone().zip(tree) else {
            // There is nothing to go by: they are written as for a new file.
            let markup = styles_part(now, has_comments);
            let bytes = self.apart_from_dangling(now, markup).into_bytes();
            match known {
                Some(part) => self.shared.editor.put(&part, bytes)?,
                None => {
                    let part = self
                        .shared
                        .editor
                        .add("word/styles.xml", CONTENT_TYPE, bytes)?;
                    let kind = self.shared.kind(REL_STYLES);
                    self.shared.editor.relate(&main, &kind, &part, false)?;
                }
            }
            return Ok(true);
        };

        let root = &mut tree.root;
        // A file that lists no style as a quick one says nothing of what
        // to list. It does as soon as one is, and then has to of them all.
        let lists = root
            .children_named("w:style")
            .filter(|style| !matches!(style.attr("w:type"), Some("table" | "numbering")))
            .any(|style| style.child("w:qFormat").is_some());
        // One that is hidden until it is used is no other for being used.
        let is_unusual = |style: &Style| {
            let seen = |listing: StyleListing| StyleListing {
                hidden: listing.hidden || listing.until_used,
                ..listing
            };
            seen(style.listing()) != seen(unsaid_listing(style))
        };
        let is_to_list = lists || now.styles().iter().any(is_unusual);
        if is_to_list && !lists {
            changed = (now.styles().iter())
                .filter(|style| is_known(style) || changed.contains(style))
                .collect();
        }
        let listed = |elem: Elem, is_listed: bool| {
            let mut elem = elem;
            if !is_listed {
                elem.items_mut().retain(|item| {
                    !item
                        .as_elem()
                        .is_some_and(|elem| LISTING.contains(&elem.name()))
                });
            }
            elem
        };
        let gone: HashSet<String> = gone.iter().map(|style| self.ids.style(&style.id)).collect();
        root.items_mut().retain(|item| {
            let style = item.as_elem().filter(|elem| elem.is("w:style"));
            !style
                .and_then(|style| style.attr("w:styleId"))
                .is_some_and(|id| gone.contains(id))
        });
        // New ones first get their ids: others may name them.
        let mut taken: HashSet<String> = (root.children_named("w:style"))
            .filter_map(|style| style.attr("w:styleId").map(str::to_owned))
            .collect();
        if changed
            .iter()
            .any(|style| !self.ids.styles.contains_key(&style.id))
        {
            taken.extend(self.dangling());
        }
        for style in &changed {
            if !self.ids.styles.contains_key(&style.id) {
                let id = free_id(&taken, style.id.as_str());
                taken.insert(id.clone());
                Rc::make_mut(&mut self.ids)
                    .styles
                    .insert(style.id.clone(), id);
            }
        }
        let scope = root.scope().clone();
        for style in changed {
            let id = self.ids.style(&style.id);
            let own = root
                .elements_mut()
                .find(|elem| elem.is("w:style") && elem.attr("w:styleId") == Some(&id));
            match (own, was.styles().get(&style.id)) {
                (Some(own), Some(old)) => {
                    let old = self.style(&scope, was, old, &mut HashSet::new());
                    let new = self.style(&scope, now, style, &mut HashSet::new());
                    let (old, new) = (listed(old, lists), listed(new, is_to_list));
                    if is_to_list && !lists {
                        // What it said counted for nothing.
                        *own = listed(own.clone(), false);
                    }
                    WORD.merge(own, &old, &new, order_in("w:style"));
                }
                _ => {
                    let mut names = names_in(root);
                    let new = self.style(&scope, now, style, &mut names);
                    root.push(listed(new, is_to_list));
                }
            }
        }
        self.shared.editor.put_tree(&part, &tree)?;
        Ok(true)
    }

    /// The styles that text of the file names and the file does not have:
    /// that text is not to be in a new one.
    fn dangling(&self) -> HashSet<String> {
        let known: HashSet<&String> = self.base.read.styles.values().collect();
        let was = self.base.read.document.styles();
        let mut found = HashSet::new();
        for text in &self.base.texts {
            text.root.walk(&mut |elem| {
                if matches!(elem.name(), "w:pStyle" | "w:rStyle" | "w:tblStyle")
                    && let Some(id) = elem.attr("w:val").map(str::trim)
                    && !known.contains(&id.to_owned())
                    && !was.contains(&StyleId::new(id))
                {
                    found.insert(id.to_owned());
                }
            });
        }
        found
    }

    /// The styles of a file that had none, under other ids than text of the
    /// file names in vain.
    fn apart_from_dangling(&mut self, now: &Document, markup: String) -> String {
        let mut taken = self.dangling();
        if !now
            .styles()
            .iter()
            .any(|style| taken.contains(style.id.as_str()))
        {
            return markup;
        }
        let Ok(mut tree) = Tree::parse(markup.as_bytes(), &[]) else {
            return markup;
        };
        let mut ids: HashMap<String, String> = HashMap::new();
        for style in now.styles().iter() {
            let id = free_id(&taken, style.id.as_str());
            taken.insert(id.clone());
            ids.insert(style.id.as_str().to_owned(), id.clone());
            Rc::make_mut(&mut self.ids)
                .styles
                .insert(style.id.clone(), id);
        }
        tree.root.walk_mut(&mut |elem| {
            let name = match elem.name() {
                "w:style" => "w:styleId",
                "w:basedOn" | "w:next" | "w:link" => "w:val",
                _ => return,
            };
            if let Some(id) = elem.attr(name).and_then(|id| ids.get(id)) {
                elem.set_attr(name, id.clone());
            }
        });
        tree.write()
    }

    /// A style as Kernova writes it, with the names the file has for it and
    /// those it refers to.
    fn style(
        &self,
        scope: &Arc<Scope>,
        doc: &Document,
        style: &Style,
        names: &mut HashSet<String>,
    ) -> Elem {
        let ids: HashMap<&str, String> = (doc.styles().iter())
            .map(|style| (style.id.as_str(), self.ids.style(&style.id)))
            .collect();
        let mut style = style.clone();
        if style.id == StyleId::NORMAL {
            // Word has it on unless the file says otherwise.
            style.paragraph.widow_control.get_or_insert(false);
        }
        let style = &style;
        let mut elem = made(scope, "w:style", |w| write_style(w, doc, style, names));
        elem.set_attr("w:styleId", self.ids.style(&style.id));
        for child in elem.elements_mut() {
            if child.is("w:basedOn") || child.is("w:next") {
                let id = child.attr("w:val").and_then(|id| ids.get(id)).cloned();
                if let Some(id) = id {
                    child.set_attr("w:val", id);
                }
            }
        }
        elem
    }
}

/// The id for a style that would have `own`, where some are taken.
fn free_id(taken: &HashSet<String>, own: &str) -> String {
    let ids = std::iter::once(own.to_owned()).chain((1..).map(|n| format!("{own}{n}")));
    ids.into_iter()
        .find(|id| !taken.contains(id))
        .unwrap_or_default()
}

/// How often each style is used in the document's text.
fn uses(doc: &Document) -> HashMap<StyleId, usize> {
    let mut uses: HashMap<StyleId, usize> = HashMap::new();
    let mut note = |id: &StyleId| match uses.get_mut(id) {
        Some(count) => *count += 1,
        None => drop(uses.insert(id.clone(), 1)),
    };
    for (_, paragraph) in doc.all_paragraphs() {
        note(&paragraph.style);
        if let Some(was) = paragraph.formatted() {
            note(&was.format.style);
        }
        for props in paragraph.runs.iter().map(|run| &run.props) {
            let was = props.formatted().and_then(|was| was.props.style.as_ref());
            props.style.iter().chain(was).for_each(&mut note);
        }
    }
    uses
}

/// The names that the file's styles have, in lower case.
fn names_in(root: &Elem) -> HashSet<String> {
    let styles = root.children_named("w:style");
    let names = styles.filter_map(|style| style.child("w:name")?.attr("w:val"));
    names.map(str::to_lowercase).collect()
}
