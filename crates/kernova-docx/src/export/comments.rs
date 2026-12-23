//! Writing comments: the parts that hold them, and the marks in the body
//! that say what they are on.

use super::{
    Context, Links, NAMESPACES, NumberingIds, Pictures, SidePart, Tracked, beside_the_body,
};
use crate::vocab::*;
use crate::xml::Writer;
use kernova_document::{
    Author, BlockId, Comment, Document, Moment, Paragraph, Position, StoryId, Style,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The comments of a document, and the parts of the package they take.
#[derive(Default)]
pub(super) struct Comments {
    pub parts: Vec<SidePart>,
    /// The `w:id` of the comments whose range starts at a place in the body,
    /// and of those whose range ends there.
    starts: HashMap<Position, Vec<usize>>,
    ends: HashMap<Position, Vec<usize>>,
}

/// One comment as the parts name it.
struct Named<'a> {
    comment: &'a Comment,
    /// The id of its last paragraph, which stands for it.
    paragraph: String,
    /// The id it keeps however it is changed.
    durable: String,
    /// The paragraph that stands for the comment it replies to.
    reply_to: Option<String>,
    done: bool,
}

/// Gives out the eight hexadecimal digits that Word names paragraphs and
/// comments by: the same ones for the same thing, and never one twice.
#[derive(Default)]
pub(super) struct Names {
    given: HashSet<u32>,
}

impl Names {
    fn name(&mut self, of: impl Hash) -> String {
        let mut hasher = DefaultHasher::new();
        of.hash(&mut hasher);
        // Zero and those from 80000000 on mean something else to Word.
        let mut name = (hasher.finish() as u32) & 0x7FFF_FFFF;
        while name == 0 || name == 0x7FFF_FFFF || !self.given.insert(name) {
            name = (name + 1) & 0x7FFF_FFFF;
        }
        format!("{name:08X}")
    }
}

/// The names of the paragraphs of the comment being written.
pub(super) struct ParagraphNames<'a> {
    names: &'a mut Names,
    comment: StoryId,
    given: Vec<String>,
}

impl ParagraphNames<'_> {
    pub fn next(&mut self) -> String {
        let name = self.names.name((self.comment, self.given.len()));
        self.given.push(name.clone());
        name
    }

    /// Whether none has been given yet.
    pub fn is_first(&self) -> bool {
        self.given.is_empty()
    }
}

/// `w:date`, which holds what the clock on the wall showed but is written
/// as if that were universal time, and what universal time really was.
pub(super) fn dates(at: Option<Moment>) -> (Option<String>, Option<String>) {
    let text = |moment: Moment| format!("{}Z", moment.clock_text());
    (at.map(text), at.and_then(|at| at.universal()).map(text))
}

impl Comments {
    pub fn new(
        doc: &Document,
        numbering: &NumberingIds,
        tracked: &Tracked,
        pictures: &mut Pictures,
    ) -> Self {
        let threads = doc.comment_threads();
        if threads.is_empty() {
            return Comments::default();
        }
        let mut comments = Comments::default();
        let mut names = Names::default();
        let mut named: Vec<Named> = Vec::new();
        let mut links = Links::default();
        let mut images = BTreeSet::new();
        let mut namespaces = NAMESPACES.to_vec();
        namespaces.extend([
            ("xmlns:mc", NS_MC),
            ("xmlns:w14", NS_W14),
            ("xmlns:w16du", NS_W16DU),
            ("mc:Ignorable", "w14 w16du"),
        ]);
        let mut w = Writer::new();
        w.open("w:comments", &namespaces);
        for thread in &threads {
            let first = named.len();
            for id in thread.comments() {
                let (Some(comment), Some(blocks)) = (doc.comment(id), doc.story(id)) else {
                    continue;
                };
                let number = named.len();
                comments
                    .starts
                    .entry(thread.on.start)
                    .or_default()
                    .push(number);
                comments.ends.entry(thread.on.end).or_default().push(number);
                let paragraphs: Vec<(BlockId, &Paragraph)> = blocks
                    .iter()
                    .filter_map(|block| Some((block.id, block.as_paragraph()?)))
                    .collect();
                images.extend(
                    paragraphs
                        .iter()
                        .flat_map(|(_, p)| p.images())
                        .map(|(_, i)| i.image),
                );

                let (written, universal) = dates(comment.by.at);
                let number = number.to_string();
                let mut attrs = vec![("w:id", number.as_str())];
                attrs.push(("w:author", comment.by.author.name()));
                attrs.extend(written.as_deref().map(|date| ("w:date", date)));
                if !comment.initials.is_empty() {
                    attrs.push(("w:initials", &comment.initials));
                }
                attrs.extend(universal.as_deref().map(|date| ("w16du:dateUtc", date)));
                w.open("w:comment", &attrs);
                let mut context = Context {
                    names: Some(ParagraphNames {
                        names: &mut names,
                        comment: id,
                        given: Vec::new(),
                    }),
                    ..beside_the_body(doc, numbering, tracked, &mut links, pictures)
                };
                super::write_paragraphs(&mut w, &paragraphs, &mut context);
                let last = context.names.and_then(|mut names| names.given.pop());
                w.close("w:comment");

                named.push(Named {
                    comment,
                    durable: names.name((id, &comment.by)),
                    paragraph: last.unwrap_or_default(),
                    reply_to: (named.get(first)).map(|first| first.paragraph.clone()),
                    done: doc.comment(thread.id).is_some_and(|first| first.done),
                });
            }
        }
        w.close("w:comments");

        let part = |name: &str, relation: &'static str, xml: String| SidePart {
            id: format!("rIdC{}{}", name[..1].to_uppercase(), &name[1..]),
            name: format!("{name}.xml"),
            content: match name {
                "comments" => "comments",
                "commentsExtended" => "commentsExtended",
                "commentsIds" => "commentsIds",
                "commentsExtensible" => "commentsExtensible",
                _ => "people",
            },
            relation,
            xml,
            rels: None,
        };
        comments.parts = vec![
            SidePart {
                rels: links.rels_with(images, pictures),
                ..part("comments", REL_COMMENTS, w.finish())
            },
            part(
                "commentsExtended",
                REL_COMMENTS_EXTENDED,
                extended_part(&named),
            ),
            part("commentsIds", REL_COMMENTS_IDS, ids_part(&named)),
            part(
                "commentsExtensible",
                REL_COMMENTS_EXTENSIBLE,
                extensible_part(&named),
            ),
            part("people", REL_PEOPLE, people_part(&named)),
        ];
        comments
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Marks where ranges start at a place in the body.
    pub fn write_starts(&self, w: &mut Writer, at: Position) {
        for id in self.starts.get(&at).into_iter().flatten() {
            w.empty("w:commentRangeStart", &[("w:id", &id.to_string())]);
        }
    }

    /// Marks where ranges end at a place in the body, and puts the comments
    /// there.
    pub fn write_ends(&self, w: &mut Writer, at: Position) {
        for id in self.ends.get(&at).into_iter().flatten() {
            let id = id.to_string();
            w.empty("w:commentRangeEnd", &[("w:id", &id)]);
            write_reference(w, "w:commentReference", &[("w:id", &id)]);
        }
    }
}

/// The mark of a comment: in the body, or at the start of its own text.
pub(super) fn write_reference(w: &mut Writer, mark: &str, attrs: &[(&str, &str)]) {
    w.open("w:r", &[]);
    w.open("w:rPr", &[]);
    w.empty("w:rStyle", &[("w:val", COMMENT_REFERENCE.as_str())]);
    w.close("w:rPr");
    w.empty(mark, attrs);
    w.close("w:r");
}

/// The style of those marks, as Word has it.
pub(super) fn reference_style() -> Style {
    let mut style = Style::character(COMMENT_REFERENCE, "annotation reference");
    style.run.font_size = Some(8.0);
    style
}

/// Which comments reply to which, and which are dealt with.
fn extended_part(comments: &[Named]) -> String {
    let mut w = Writer::new();
    w.open("w15:commentsEx", &[("xmlns:w15", NS_W15)]);
    for named in comments {
        let mut attrs = vec![("w15:paraId", named.paragraph.as_str())];
        if let Some(first) = &named.reply_to {
            attrs.push(("w15:paraIdParent", first));
        }
        attrs.push(("w15:done", if named.done { "1" } else { "0" }));
        w.empty("w15:commentEx", &attrs);
    }
    w.close("w15:commentsEx");
    w.finish()
}

fn ids_part(comments: &[Named]) -> String {
    let mut w = Writer::new();
    w.open("w16cid:commentsIds", &[("xmlns:w16cid", NS_W16CID)]);
    for named in comments {
        let attrs = [
            ("w16cid:paraId", named.paragraph.as_str()),
            ("w16cid:durableId", named.durable.as_str()),
        ];
        w.empty("w16cid:commentId", &attrs);
    }
    w.close("w16cid:commentsIds");
    w.finish()
}

/// When the comments were written, in universal time.
fn extensible_part(comments: &[Named]) -> String {
    let mut w = Writer::new();
    w.open("w16cex:commentsExtensible", &[("xmlns:w16cex", NS_W16CEX)]);
    for named in comments {
        let (_, universal) = dates(named.comment.by.at);
        let mut attrs = vec![("w16cex:durableId", named.durable.as_str())];
        attrs.extend(universal.as_deref().map(|date| ("w16cex:dateUtc", date)));
        w.empty("w16cex:commentExtensible", &attrs);
    }
    w.close("w16cex:commentsExtensible");
    w.finish()
}

fn people_part(comments: &[Named]) -> String {
    let mut w = Writer::new();
    w.open("w15:people", &[("xmlns:w15", NS_W15)]);
    let mut known: Vec<&Author> = Vec::new();
    for named in comments {
        let author = &named.comment.by.author;
        if author.name().is_empty() || known.contains(&author) {
            continue;
        }
        known.push(author);
        w.open("w15:person", &[("w15:author", author.name())]);
        let presence = [("w15:providerId", "None"), ("w15:userId", author.name())];
        w.empty("w15:presenceInfo", &presence);
        w.close("w15:person");
    }
    w.close("w15:people");
    w.finish()
}
