//! Slides and shapes that are copies of what a file has: of this file, or
//! of another one they were copied from.
//!
//! What a shape needs beside its element comes along. Its chart, its
//! diagram, the workbook in it are its own, so a copy gets its own; a
//! picture or a film is shared.

use super::frames;
use super::{Patch, replace_ids};
use crate::PptxError;
use crate::import::cards::Card;
use crate::import::shapes::ShapeSource;
use crate::import::{Read, import};
use kernova_ooxml::edit::{Editor, key};
use kernova_ooxml::tree::{Elem, Item, Tree};
use kernova_slides::{FileOrigin, ImageData, ImageId, OtherEffect, Presentation, SourceFile};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A file something in the presentation was read from, as it was.
pub(super) struct Origin<'a> {
    source: SourceFile,
    pub read: Read,
    pub editor: Editor<'a>,
    /// The slides read so far, by part.
    trees: HashMap<String, Tree>,
    /// The parts of it that copies share, and what they are in the file
    /// being saved; empty for what copies go without.
    shared: BTreeMap<String, String>,
    /// How many shapes the slides before each have.
    before: Vec<u64>,
}

impl<'a> Origin<'a> {
    fn new(source: &'a SourceFile, read: Read, own: bool) -> Result<Self, PptxError> {
        let mut editor = Editor::open(source.bytes())?;
        let mut shared = BTreeMap::new();
        if own {
            for part in editor.parts() {
                if editor.content_type(&part).is_some_and(is_shared) {
                    shared.insert(key(&part), part);
                }
            }
        } else {
            // Where a link to another slide leads is not there.
            for part in editor.parts() {
                if editor.content_type(&part).is_some_and(is_of_the_deck) {
                    shared.insert(key(&part), String::new());
                }
            }
        }
        let mut before = Vec::new();
        let mut count = 0;
        for slide in &read.slides {
            before.push(count);
            count += slide.shapes.len() as u64;
        }
        // Read what it says of itself while nothing is missing yet.
        editor.relationships("")?;
        Ok(Origin {
            source: source.clone(),
            read,
            editor,
            trees: HashMap::new(),
            shared,
            before,
        })
    }

    pub fn source(&self) -> &SourceFile {
        &self.source
    }

    /// The slide and the place on it of the shape with a number.
    pub fn shape(&self, number: u64) -> Option<(usize, usize)> {
        let number = number.checked_sub(1)?;
        let slide = self.before.partition_point(|before| *before <= number);
        let slide = slide.checked_sub(1)?;
        // Slides without shapes begin where the next one does.
        let place = usize::try_from(number - self.before[slide]).ok()?;
        (place < self.read.slides[slide].shapes.len()).then_some((slide, place))
    }

    /// The slide with a number.
    pub fn slide(&self, number: u64) -> Option<usize> {
        let slide = usize::try_from(number.checked_sub(1)?).ok()?;
        (slide < self.read.slides.len()).then_some(slide)
    }

    fn tree(&mut self, part: &str) -> Result<Option<&Tree>, PptxError> {
        if !self.trees.contains_key(part)
            && let Some(tree) = self.editor.tree(part, &[])?
        {
            self.trees.insert(part.to_owned(), tree);
        }
        Ok(self.trees.get(part))
    }
}

/// Whether copies of what refers to a part of this type refer to the same
/// one.
fn is_shared(content_type: &str) -> bool {
    ["image/", "audio/", "video/"]
        .iter()
        .any(|start| content_type.starts_with(start))
        || is_of_the_deck(content_type)
}

fn is_of_the_deck(content_type: &str) -> bool {
    [
        "presentationml.slideLayout+xml",
        "presentationml.slideMaster+xml",
        "presentationml.notesMaster+xml",
        "presentationml.handoutMaster+xml",
        "presentationml.slide+xml",
        "presentationml.commentAuthors+xml",
        "powerpoint.authors+xml",
        "officedocument.theme+xml",
        ".main+xml",
    ]
    .iter()
    .any(|end| content_type.ends_with(end))
}

pub(super) struct Origins<'a>(Vec<Origin<'a>>);

/// The file being saved, among the origins.
pub(super) const OWN: usize = 0;

impl<'a> Origins<'a> {
    pub fn new(source: &'a SourceFile, read: Read) -> Result<Self, PptxError> {
        Ok(Origins(vec![Origin::new(source, read, true)?]))
    }

    pub fn main(&self) -> &str {
        &self.own().read.main
    }

    pub fn own(&self) -> &Origin<'a> {
        &self.0[OWN]
    }

    pub fn get(&self, origin: usize) -> &Origin<'a> {
        &self.0[origin]
    }

    /// A slide whose transition has this effect: its file and its part.
    pub fn with_transition(&self, other: OtherEffect) -> Option<(usize, &str)> {
        self.0.iter().enumerate().find_map(|(at, origin)| {
            let slide = origin
                .read
                .slides
                .iter()
                .find(|read| read.transition == Some(other))?;
            Some((at, slide.part.as_str()))
        })
    }

    /// A file as it was, to read from.
    pub fn editor(&mut self, origin: usize) -> &mut Editor<'a> {
        &mut self.0[origin].editor
    }

    /// The number of a file, which is read the first time. `None` for one
    /// that cannot be: then what came from it is written as new.
    pub fn find(&mut self, source: &'a SourceFile) -> Result<Option<usize>, PptxError> {
        if let Some(known) = self.0.iter().position(|known| known.source.is(source)) {
            return Ok(Some(known));
        }
        let Ok(read) = import(source) else {
            return Ok(None);
        };
        self.0.push(Origin::new(source, read, false)?);
        Ok(Some(self.0.len() - 1))
    }

    /// Whether the picture a shape from a file shows is the one it was read
    /// with, for something Kernova has no shape for.
    pub fn shows_card(&self, origin: &FileOrigin, image: ImageId, now: &Presentation) -> bool {
        let was = origin.source().and_then(|source| {
            let file = self.0.iter().find(|known| known.source.is(source))?;
            let (slide, place) = file.shape(origin.id()?)?;
            let was = &file.read.presentation;
            was.image(was.slides()[slide].shapes[place].image()?)
        });
        let now = now.image(image);
        was.is_some_and(|was| now.is_some_and(|now| shows_same(was, now)))
    }

    /// The part of the file being saved that has this picture.
    pub fn picture(&self, image: &ImageData) -> Option<&str> {
        let read = &self.own().read;
        let same = |known: &&ImageData| known.bytes == image.bytes;
        let id = read
            .presentation
            .images()
            .iter()
            .find(|(id, known)| read.image_parts.contains_key(id) && same(known))?
            .0;
        read.image_parts.get(id).map(String::as_str)
    }
}

/// Whether two pictures are the same, or cards for the same kind of thing.
pub(super) fn shows_same(was: &ImageData, now: &ImageData) -> bool {
    was.bytes == now.bytes
        || Card::of(&was.bytes).is_some_and(|card| Card::of(&now.bytes) == Some(card))
}

/// The place of the element that is a shape: the one the model read, or
/// the alternatives it is one of.
fn unit<'s>(tree: &Elem, sources: &'s [ShapeSource], shape: usize) -> &'s [usize] {
    let path = &sources[shape].path;
    for end in 1..path.len() {
        let start = &path[..end];
        if frames::at(tree, start).is_some_and(|elem| elem.is("mc:AlternateContent"))
            && sources.iter().filter(|s| s.path.starts_with(start)).count() == 1
        {
            return start;
        }
    }
    path
}

/// The elements that lead somewhere on a click.
pub(super) fn is_link(name: &str) -> bool {
    matches!(
        name,
        "a:hlinkClick" | "a:hlinkHover" | "a:hlinkMouseOver" | "p:hlinkClick" | "p:hlinkHover"
    )
}

/// Leaves only what programs without its newer half show of the
/// alternatives `f` picks.
pub(super) fn fall_back(elem: &mut Elem, f: &dyn Fn(&Elem) -> bool) {
    for item in std::mem::take(elem.items_mut()) {
        match item {
            Item::Elem(inner) if inner.is("mc:AlternateContent") && f(&inner) => {
                let fallback = inner
                    .child("mc:Fallback")
                    .map(|fallback| fallback.items().to_vec());
                elem.items_mut().extend(fallback.unwrap_or_default());
            }
            item => elem.items_mut().push(item),
        }
    }
    for inner in elem.elements_mut() {
        fall_back(inner, f);
    }
}

/// Whether the alternatives show an embedded object by a drawing in another
/// part of the slide, and also with a picture of its own.
fn has_old_object(elem: &Elem) -> bool {
    elem.children_named("mc:Choice")
        .any(|choice| choice.attr("Requires") == Some("v"))
        && elem.at(&["mc:Fallback", "p:oleObj", "p:pic"]).is_some()
}

/// Whether they show other slides of the deck.
pub(super) fn is_zoom(elem: &Elem) -> bool {
    elem.is("mc:AlternateContent")
        && elem.child("mc:Choice").is_some_and(|choice| {
            choice.any(&|inner| {
                matches!(
                    inner.name(),
                    "pslz:sldZm" | "psez:sectionZm" | "psuz:summaryZm"
                )
            })
        })
}

/// The ids of the relationships an element refers to.
pub(super) fn ids(elem: &Elem) -> Vec<String> {
    let mut found = Vec::new();
    elem.walk(&mut |inner| {
        for (name, value) in inner.attrs() {
            if name.starts_with("r:") && !value.is_empty() && !found.iter().any(|id| id == value) {
                found.push(value.to_owned());
            }
        }
    });
    found
}

/// Takes the ids off that say when a slide was made.
fn forget_creation(root: &mut Elem) {
    let is_id = |elem: &Elem| elem.is("p:ext") && elem.child("p14:creationId").is_some();
    root.prune(&mut |elem| is_id(elem));
    root.prune(&mut |elem| elem.is("p:extLst") && elem.elements().next().is_none());
}

impl Patch<'_, '_> {
    /// A copy of a shape for the slide `to`, whose tree is `there`, still
    /// with the numbers it has. `out_of_groups` if it does not stay in the
    /// group it is in.
    pub(super) fn copy_shape(
        &mut self,
        origin: usize,
        (slide, shape): (usize, usize),
        to: &str,
        there: &Elem,
        out_of_groups: bool,
    ) -> Result<Option<Elem>, PptxError> {
        let from = &mut self.origins.0[origin];
        let source = from.read.slides[slide].clone();
        let part = source.part;
        let Some(root) = from.tree(&part)?.map(|tree| &tree.root) else {
            return Ok(None);
        };
        let Some(tree) = root.at(&["p:cSld", "p:spTree"]) else {
            return Ok(None);
        };
        let path = unit(tree, &source.shapes, shape);
        let Some(elem) = frames::at(tree, path) else {
            return Ok(None);
        };
        let mut elem = elem.clone();
        if out_of_groups {
            for end in (1..path.len()).rev() {
                let group = frames::at(tree, &path[..end]).filter(|elem| elem.is("p:grpSp"));
                if let Some(props) = group.and_then(|group| group.child("p:grpSpPr")) {
                    super::arrange::own_fill(&mut elem, props);
                }
            }
        }
        elem = elem.without(&root.ignorable());
        // The drawing an old program shows an object with stays behind.
        fall_back(&mut elem, &has_old_object);
        if origin != OWN {
            fall_back(&mut elem, &is_zoom);
            elem.prune(&mut |inner| {
                is_link(inner.name())
                    && inner.attr("action").is_some_and(|action| {
                        action.starts_with("ppaction://macro")
                            || action.starts_with("ppaction://customshow")
                    })
            });
        }

        let rels = from.editor.relationships(&part)?;
        let mut shared = from.shared.clone();
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut lost: HashSet<String> = HashSet::new();
        for id in ids(&elem) {
            let Some(rel) = rels.iter().find(|rel| rel.id == id) else {
                continue;
            };
            let target = if rel.external {
                Some(rel.target.clone())
            } else {
                self.editor
                    .transplant(&mut from.editor, &rel.target, &mut shared)?
            };
            let kind = super::rel_kind(&rel.kind, self.strict);
            match target {
                Some(target) => {
                    let new = self.editor.relate(to, &kind, &target, rel.external)?;
                    renamed.insert(id, new);
                }
                None => {
                    lost.insert(id);
                }
            }
        }
        elem.prune(&mut |inner| {
            is_link(inner.name()) && inner.attr("r:id").is_some_and(|id| lost.contains(id))
        });
        // The data of a diagram says which drawing shows it.
        let mut data = Vec::new();
        elem.walk(&mut |inner| {
            if inner.is("dgm:relIds")
                && let Some(id) = inner.attr("r:dm")
            {
                data.push(id.to_owned());
            }
        });
        for id in data {
            let drawing = match rels.iter().find(|rel| rel.id == id) {
                Some(rel) => from
                    .editor
                    .tree(&rel.target, &[])?
                    .and_then(|tree| drawing_of(&tree.root)),
                None => None,
            };
            let drawing = drawing.and_then(|id| rels.iter().find(|rel| rel.id == id));
            let copy = renamed.get(&id).cloned();
            let known = self.editor.relationships(to)?;
            let data = copy.and_then(|id| known.into_iter().find(|rel| rel.id == id));
            if let (Some(drawing), Some(data)) = (drawing, data)
                && let Some(target) =
                    self.editor
                        .transplant(&mut from.editor, &drawing.target, &mut shared)?
            {
                let new = self.editor.relate(to, &drawing.kind, &target, false)?;
                if let Some(mut tree) = self.editor.tree(&data.target, &[])? {
                    tree.root.walk_mut(&mut |inner| {
                        if inner.is("dsp:dataModelExt") {
                            inner.set_attr("relId", &new);
                        }
                    });
                    self.editor.put_tree(&data.target, &tree)?;
                }
            }
        }
        elem.walk_mut(&mut |inner| replace_ids(inner, &renamed));
        // What an old drawing shows comes along with a number of its own.
        let mut numbers = HashMap::new();
        for spid in super::vml::drawings_in(&elem) {
            if let Some(new) = self.copy_drawing(origin, &part, &spid, to, &mut shared)? {
                numbers.insert(spid, new);
            }
        }
        if numbers.is_empty() && super::vml::is_only_drawing(&elem) {
            return Ok(None);
        }
        super::vml::rename(&mut elem, &numbers);
        self.drop_dead_links(origin, &shared)?;
        self.origins.0[origin].remember(shared);
        Ok(Some(elem.portable(there.scope())))
    }

    /// A copy of a slide as a part of its own, with the slide layout
    /// `layout` if it is of another file.
    pub(super) fn copy_slide(
        &mut self,
        origin: usize,
        slide: usize,
        layout: Option<&str>,
    ) -> Result<String, PptxError> {
        let from = &mut self.origins.0[origin];
        let part = from.read.slides[slide].part.clone();
        let mut shared = from.shared.clone();
        shared.remove(&key(&part));
        for rel in from.editor.relationships(&part)? {
            let is_left_out = rel.kind.ends_with("/comments")
                || (origin != OWN && rel.kind.ends_with("/notesSlide"));
            if is_left_out {
                shared.insert(key(&rel.target), String::new());
            } else if let Some(layout) = layout
                && rel.kind.ends_with("/slideLayout")
            {
                shared.insert(key(&rel.target), layout.to_owned());
            }
        }
        let new = self
            .editor
            .transplant(&mut from.editor, &part, &mut shared)?
            .ok_or_else(|| PptxError::Check(format!("{part}: missing")))?;
        self.drop_dead_links(origin, &shared)?;
        shared.remove(&key(&part));
        if origin == OWN {
            shared.insert(key(&part), part);
        } else {
            shared.insert(key(&part), String::new());
        }
        self.origins.0[origin].remember(shared);
        if let Some(mut tree) = self.editor.tree(&new, &[])? {
            forget_creation(&mut tree.root);
            if origin != OWN {
                fall_back(&mut tree.root, &is_zoom);
            }
            self.editor.put_tree(&new, &tree)?;
        }
        Ok(new)
    }

    /// Takes links to what was not copied out of the parts that were, such
    /// as those of a diagram: `went` says which are where.
    fn drop_dead_links(
        &mut self,
        origin: usize,
        went: &BTreeMap<String, String>,
    ) -> Result<(), PptxError> {
        let known = &self.origins.0[origin].shared;
        let new: Vec<String> = went
            .iter()
            .filter(|(from, here)| {
                known.get(*from) != Some(*here) && here.to_ascii_lowercase().ends_with(".xml")
            })
            .map(|(_, here)| here.clone())
            .collect();
        for part in new {
            let Some(mut tree) = self.editor.tree(&part, &[])? else {
                continue;
            };
            let ids: HashSet<String> = self
                .editor
                .relationships(&part)?
                .into_iter()
                .map(|rel| rel.id)
                .collect();
            tree.root.prune(&mut |elem| {
                is_link(elem.name())
                    && elem
                        .attr("r:id")
                        .is_some_and(|id| !id.is_empty() && !ids.contains(id))
            });
            self.editor.put_tree(&part, &tree)?;
        }
        Ok(())
    }

    /// Adds the styles of tables that this file does not know, for tables
    /// from another one.
    pub(super) fn copy_table_styles(&mut self, origin: usize) -> Result<(), PptxError> {
        if origin == OWN {
            return Ok(());
        }
        let main = self.origins.main().to_owned();
        let Some(here) = self.editor.related(&main, "/tableStyles")? else {
            return Ok(());
        };
        let from = &mut self.origins.0[origin];
        let main = from.read.main.clone();
        let there = match from.editor.related(&main, "/tableStyles")? {
            Some(part) => from.editor.tree(&part, &[])?,
            None => None,
        };
        let (Some(there), Some(mut tree)) = (there, self.editor.tree(&here, &[])?) else {
            return Ok(());
        };
        let id = |elem: &Elem| elem.attr("styleId").map(str::to_ascii_uppercase);
        let known: HashSet<String> = tree.root.elements().filter_map(id).collect();
        let used: HashSet<String> = self
            .now
            .shapes()
            .filter_map(|(_, shape)| match &shape.kind {
                kernova_slides::ShapeKind::Table(table) => table.style.clone(),
                _ => None,
            })
            .map(|style| style.to_ascii_uppercase())
            .collect();
        let missing: Vec<Elem> = there
            .root
            .children_named("a:tblStyle")
            .filter(|style| id(style).is_some_and(|id| used.contains(&id) && !known.contains(&id)))
            .map(|style| style.portable(tree.root.scope()))
            .collect();
        if !missing.is_empty() {
            for style in missing {
                tree.root.push(style);
            }
            self.editor.put_tree(&here, &tree)?;
        }
        Ok(())
    }
}

/// The relationship to the drawing of a diagram, as its data names it.
pub(super) fn drawing_of(data: &Elem) -> Option<String> {
    let mut found = None;
    data.walk(&mut |elem| {
        if elem.is("dsp:dataModelExt") && found.is_none() {
            found = elem.attr("relId").map(str::to_owned);
        }
    });
    found
}

impl Origin<'_> {
    /// Keeps where the parts that are shared went.
    fn remember(&mut self, went: BTreeMap<String, String>) {
        for (part, here) in went {
            if !self.shared.contains_key(&part)
                && self.editor.content_type(&part).is_some_and(is_shared)
            {
                self.shared.insert(part, here);
            }
        }
    }
}
