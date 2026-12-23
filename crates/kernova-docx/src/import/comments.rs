//! Reading comments: what they say, who wrote them, and what they are on.

use super::Warning;
use super::body::{BodyReader, parse_placed};
use super::trace::place;
use crate::package::Relationships;
use crate::xml::Element;
use kernova_document::{Comment, CommentMarks, Moment, Paragraph, Stamp, StoryId};
use std::collections::{HashMap, HashSet};

// How the types of the relationships to the parts end.
const COMMENTS: &str = "/comments";
const EXTENDED: &str = "/commentsExtended";
const IDS: &str = "/commentsIds";
const EXTENSIBLE: &str = "/commentsExtensible";

/// The comments of a document while its body is read.
#[derive(Default)]
pub(super) struct Comments {
    /// Those that start threads, by the id the body names them by. It names
    /// replies too, on the text of the comment they reply to.
    ids: HashMap<String, StoryId>,
    /// The ids of those with a range that begins and then ends.
    ranges: HashSet<String>,
    /// The ones on the text being read.
    open: CommentMarks,
    /// The ones that are on some text.
    shown: HashSet<StoryId>,
    /// Where the body first names one: the paragraph, and the offset in it.
    places: HashMap<StoryId, (usize, usize)>,
}

impl Comments {
    /// The comments on text that comes now.
    pub fn on_text(&mut self) -> CommentMarks {
        if !self.open.is_empty() {
            self.shown.extend(self.open.iter());
        }
        self.open.clone()
    }

    /// Puts the comments that are on no text on the character they are at.
    pub fn place_the_rest(self, paragraphs: &mut [Paragraph]) {
        let Some(last) = paragraphs.len().checked_sub(1) else {
            return;
        };
        for (id, (paragraph, offset)) in self.places {
            if !self.shown.contains(&id) {
                let paragraph = &mut paragraphs[paragraph.min(last)];
                paragraph.comment_at(offset.min(paragraph.len()), id);
            }
        }
    }
}

/// What the parts beside the one with the comments say of them.
#[derive(Default)]
struct Threads {
    /// The paragraph of the comment that one replies to, by its own.
    parents: HashMap<String, String>,
    done: HashSet<String>,
    /// When it was written in universal time.
    written: HashMap<String, Moment>,
}

/// The id Word gives a paragraph, the last of which names a comment.
fn paragraph_id(paragraph: &Element) -> Option<String> {
    Some(paragraph.attr("w14:paraId")?.trim().to_uppercase())
}

/// The ids of the paragraphs in an element, in order.
fn paragraph_ids(element: &Element, ids: &mut Vec<String>) {
    for child in element.elements() {
        if child.is("w:p") {
            ids.extend(paragraph_id(child));
        }
        paragraph_ids(child, ids);
    }
}

/// The time in universal time that newer versions of Word add to
/// `w:date`, which is what the clock on the wall showed.
pub(super) const UNIVERSAL_DATE: &str = "w16du:dateUtc";

/// Who wrote something and when, as comments and revisions say it.
pub(super) fn stamp(element: &Element) -> Stamp {
    let author = element.attr("w:author").unwrap_or_default().trim();
    // The `Z` Word ends the time with is wrong.
    let clock = (element.attr("w:date")).and_then(|date| {
        date.trim()
            .trim_end_matches(['Z', 'z'])
            .parse::<Moment>()
            .ok()
    });
    let universal = element
        .attr(UNIVERSAL_DATE)
        .and_then(|date| date.parse().ok());
    Stamp {
        author: author.into(),
        at: clock.map(|clock| match universal {
            Some(universal) => clock.with_universal(universal),
            None => clock,
        }),
    }
}

/// Notes the ids of the ranges in an element that begin and then end.
fn find_ranges(element: &Element, begun: &mut HashSet<String>, whole: &mut HashSet<String>) {
    for child in element.elements() {
        let id = || child.attr("w:id").unwrap_or_default().trim().to_owned();
        match child.name.as_str() {
            "w:commentRangeStart" => drop(begun.insert(id())),
            "w:commentRangeEnd" => {
                let id = id();
                if begun.contains(&id) {
                    whole.insert(id);
                }
            }
            _ => find_ranges(child, begun, whole),
        }
    }
}

/// Whether an element marks where a comment is.
pub(super) fn is_comment_mark(element: &Element) -> bool {
    matches!(
        element.name.as_str(),
        "w:commentRangeStart" | "w:commentRangeEnd" | "w:commentReference"
    )
}

impl BodyReader<'_, '_> {
    /// Reads the comments on a body, before the body itself.
    pub(super) fn comments(&mut self, body: &Element) -> Comments {
        let mut comments = Comments::default();
        let part = self.rels.part_of_type(COMMENTS);
        let Some(part) = part.map(str::to_owned) else {
            return comments;
        };
        let read = match self.pictures.package.read(&part) {
            Ok(Some(bytes)) => parse_placed(&bytes, self.trace.is_some()),
            Ok(None) => return comments,
            Err(_) => None,
        };
        let Some((root, tree)) = read.filter(|(root, _)| root.is("w:comments")) else {
            self.warnings.add(Warning::UnreadableComments);
            return comments;
        };
        let threads = self.threads();
        let rels = self.pictures.package.relationships(&part);
        let rels = rels.unwrap_or_default();

        let mut by_paragraph: HashMap<String, StoryId> = HashMap::new();
        // Replies may stand before what they reply to.
        let mut waiting: Vec<(&Element, String)> = Vec::new();
        let mut elements: Vec<(&Element, Option<StoryId>)> = Vec::new();
        for element in root.elements().filter(|element| element.is("w:comment")) {
            let mut ids = Vec::new();
            paragraph_ids(element, &mut ids);
            match ids.iter().find_map(|id| threads.parents.get(id)) {
                Some(parent) => waiting.push((element, parent.clone())),
                None => elements.push((element, None)),
            }
        }
        while !elements.is_empty() || !waiting.is_empty() {
            // One that replies to nothing there is starts a thread.
            if elements.is_empty() {
                elements.push((waiting.remove(0).0, None));
            }
            for (element, reply_to) in std::mem::take(&mut elements) {
                if let Some((trace, tree)) = self.trace.as_mut().zip(tree.as_ref()) {
                    trace.begin(&part, tree.clone(), place(element));
                }
                let id = self.comment(element, reply_to, &threads, &rels);
                if let Some(trace) = &mut self.trace {
                    trace.end();
                }
                let first = reply_to.unwrap_or(id);
                let mut ids = Vec::new();
                paragraph_ids(element, &mut ids);
                by_paragraph.extend(ids.into_iter().map(|paragraph| (paragraph, first)));
                if let Some(name) = element.attr("w:id").filter(|_| reply_to.is_none()) {
                    comments.ids.insert(name.trim().to_owned(), id);
                }
            }
            waiting.retain(|(element, parent)| match by_paragraph.get(parent) {
                Some(parent) => {
                    elements.push((element, Some(*parent)));
                    false
                }
                None => true,
            });
        }
        if !comments.ids.is_empty() {
            find_ranges(body, &mut HashSet::new(), &mut comments.ranges);
        }
        comments
    }

    /// Reads one comment and adds it to the document.
    fn comment(
        &mut self,
        element: &Element,
        reply_to: Option<StoryId>,
        threads: &Threads,
        rels: &Relationships,
    ) -> StoryId {
        self.tracks = false;
        let paragraphs = self.beside_the_body(rels.clone(), element);
        self.tracks = true;
        let mut ids = Vec::new();
        paragraph_ids(element, &mut ids);
        let mut by = stamp(element);
        if let Some(clock) = by.at
            && let Some(universal) = ids.iter().find_map(|id| threads.written.get(id))
        {
            by.at = Some(clock.with_universal(*universal));
        }
        let initials = element.attr("w:initials").map(str::trim);
        let comment = Comment {
            initials: match initials.filter(|initials| !initials.is_empty()) {
                Some(initials) => initials.to_owned(),
                None => by.author.initials(),
            },
            by,
            done: reply_to.is_none() && ids.iter().any(|id| threads.done.contains(id)),
            reply_to,
        };
        self.builder.add_comment(comment, paragraphs)
    }

    /// Reads which comments reply to which, which are dealt with, and when
    /// they were written in universal time. Any of it may be missing.
    fn threads(&mut self) -> Threads {
        let mut threads = Threads::default();
        let mut read = |kind: &str| {
            let part = self.rels.part_of_type(kind)?;
            self.pictures.package.read_xml(part).ok().flatten()
        };
        let is_on = |value: &str| matches!(value.trim(), "1" | "true" | "on");
        let id = |element: &Element, name: &str| {
            Some(element.attr(name)?.trim().to_uppercase()).filter(|id| !id.is_empty())
        };
        for element in read(EXTENDED).iter().flat_map(Element::elements) {
            let Some(paragraph) = id(element, "w15:paraId") else {
                continue;
            };
            if let Some(parent) = id(element, "w15:paraIdParent") {
                threads.parents.insert(paragraph.clone(), parent);
            }
            if element.attr("w15:done").is_some_and(is_on) {
                threads.done.insert(paragraph);
            }
        }
        let mut durable: HashMap<String, String> = HashMap::new();
        for element in read(IDS).iter().flat_map(Element::elements) {
            if let Some(paragraph) = id(element, "w16cid:paraId")
                && let Some(durable_id) = id(element, "w16cid:durableId")
            {
                durable.insert(durable_id, paragraph);
            }
        }
        for element in read(EXTENSIBLE).iter().flat_map(Element::elements) {
            let paragraph = id(element, "w16cex:durableId").and_then(|id| durable.get(&id));
            let written = element
                .attr("w16cex:dateUtc")
                .and_then(|date| date.parse().ok());
            if let Some((paragraph, written)) = paragraph.zip(written) {
                threads.written.insert(paragraph.clone(), written);
            }
        }
        threads
    }

    /// Takes in a mark of where a comment is, at an offset in the paragraph
    /// being read or, between paragraphs, at the start of the next.
    pub(super) fn comment_mark(&mut self, mark: &Element, offset: usize) {
        // Only the body is commented on.
        if self.is_beside_the_body {
            return;
        }
        let paragraph = self.builder.paragraphs.len();
        let comments = &mut self.comments;
        let name = mark.attr("w:id").unwrap_or_default().trim();
        let Some(&id) = comments.ids.get(name) else {
            return;
        };
        if mark.is("w:commentRangeEnd") {
            comments.open.remove(id);
            return;
        }
        comments.places.entry(id).or_insert((paragraph, offset));
        if mark.is("w:commentRangeStart") && comments.ranges.contains(name) {
            comments.open.insert(id);
        }
    }

    /// Takes in the marks of comments in an element that is left out.
    pub(super) fn comment_marks_in(&mut self, element: &Element, offset: usize) {
        if self.comments.ids.is_empty() {
            return;
        }
        for child in element.elements() {
            match is_comment_mark(child) {
                true => self.comment_mark(child, offset),
                false => self.comment_marks_in(child, offset),
            }
        }
    }
}
