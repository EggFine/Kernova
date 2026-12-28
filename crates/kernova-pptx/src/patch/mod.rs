//! Saving into the file a presentation came from.
//!
//! The source is read once more, as it was, and compared with the
//! presentation as it is now. What is the same is not written: parts
//! without a difference keep their bytes, and in the others only the
//! elements that differ change. What Kernova does not know is never
//! compared, so it stays.
//!
//! A slide that changed is done in two goes. First its shape tree is made
//! to hold the shapes the slide has now, in their order: the file's own,
//! copies of them, shapes from other slides and files, and new ones. Then
//! it is read back, and each shape gets the differences between what was
//! read and what the presentation has.

mod arrange;
mod check;
mod copies;
mod deck;
mod frames;
mod looks;
mod notes;
mod shape;
mod slides;
mod table;
mod text;
mod theme;
mod timing;
mod transition;
mod vml;

use crate::export::slide::{SlideRels, shape_part};
use crate::import::{Read, import, is_macro};
use crate::units::encode_uri;
use crate::vocab::{REL_HYPERLINK, REL_IMAGE};
use crate::{Exported, FileKind, PptxError};
use copies::Origins;
use kernova_ooxml::edit::Editor;
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Fill, ImageData, ImageId, Presentation, Shape, Slide, SourceFile};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

const REL_STEM: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const REL_STEM_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships/";

pub(crate) fn patch(
    now: &Presentation,
    source: &SourceFile,
    kind: Option<FileKind>,
) -> Result<Exported, PptxError> {
    let base = import(source)?;
    let main = base.main.clone();
    let mut editor = Editor::open(source.bytes())?;
    let convert =
        kind.is_some_and(|kind| editor.content_type(&base.main) != Some(kind.content_type()));
    let is_changed = !is_same(&base, now, source);
    if is_changed || convert {
        let mut origins = Origins::new(source, base)?;
        let mut patch = Patch {
            strict: is_strict(&mut editor)?,
            editor: &mut editor,
            origins: &mut origins,
            now,
            media: HashMap::new(),
        };
        if let Some(kind) = kind {
            patch.convert(kind)?;
        }
        if is_changed {
            patch.run()?;
            crate::native::write(patch.editor, now, &main)?;
        }
        patch.editor.sweep()?;
    }
    let edited = editor.finish()?;
    let look = match is_changed || convert {
        true => check::check(source.bytes(), &edited.bytes, now)?,
        false => None,
    };
    Ok(Exported {
        bytes: edited.bytes,
        signature_removed: edited.signature_removed,
        look_lost: look,
    })
}

/// Whether the file is written in Strict OOXML, by the relationship to its
/// main part.
fn is_strict(editor: &mut Editor<'_>) -> Result<bool, PptxError> {
    let rels = editor.relationships("")?;
    Ok(rels
        .iter()
        .any(|rel| rel.kind == format!("{REL_STEM_STRICT}officeDocument")))
}

/// Whether nobody has changed anything.
fn is_same(base: &Read, now: &Presentation, source: &SourceFile) -> bool {
    let was = &base.presentation;
    let pictures = Pictures::new(was.images(), now.images());
    was.meta() == now.meta()
        && was.slide_size() == now.slide_size()
        && is_same_theme(was, now, &pictures)
        && was.slides().len() == now.slides().len()
        && was.slides().iter().zip(now.slides()).all(|(was, now)| {
            was.origin.id() == now.origin.within(source)
                && is_same_slide(was, now, source, &pictures)
        })
}

fn is_same_theme(was: &Presentation, now: &Presentation, pictures: &Pictures<'_>) -> bool {
    let (was, now) = (was.theme(), now.theme());
    was.name == now.name
        && was.colors == now.colors
        && was.fonts == now.fonts
        && was.dark == now.dark
        && is_same_background(was.background.as_ref(), now.background.as_ref(), pictures)
}

fn is_same_background(was: Option<&Fill>, now: Option<&Fill>, pictures: &Pictures<'_>) -> bool {
    let (Some(was @ Fill::Picture(_)), Some(now)) = (was, now) else {
        return was == now;
    };
    let mut was = was.clone();
    looks::align(&mut was, now, pictures);
    was == *now
}

/// Whether a slide is what it was read as, down to its shapes being the
/// very ones of the file.
fn is_same_slide(was: &Slide, now: &Slide, source: &SourceFile, pictures: &Pictures<'_>) -> bool {
    was.hidden == now.hidden
        && was.notes == now.notes
        && was.transition == now.transition
        && was.entrance == now.entrance
        && was.timeline == now.timeline
        && was.layout_master == now.layout_master
        && was.advance == now.advance
        && looks_same(was, now, source, pictures)
}

/// Whether nothing on a slide of the file has changed.
fn looks_same(was: &Slide, now: &Slide, source: &SourceFile, pictures: &Pictures<'_>) -> bool {
    was.layout == now.layout
        && is_same_background(was.background.as_ref(), now.background.as_ref(), pictures)
        && was.shapes.len() == now.shapes.len()
        && was.shapes.iter().zip(&now.shapes).all(|(was, now)| {
            was.origin.id() == now.origin.within(source) && shape::is_same(was, now, pictures)
        })
}

/// The pictures a file has and those the presentation has, to tell which
/// are the same: their ids need not be.
struct Pictures<'p> {
    was: &'p BTreeMap<ImageId, ImageData>,
    now: &'p BTreeMap<ImageId, ImageData>,
    known: RefCell<HashMap<(ImageId, ImageId), bool>>,
}

impl<'p> Pictures<'p> {
    fn new(was: &'p BTreeMap<ImageId, ImageData>, now: &'p BTreeMap<ImageId, ImageData>) -> Self {
        Pictures {
            was,
            now,
            known: RefCell::default(),
        }
    }

    /// Takes two for the same.
    fn regard(&self, was: ImageId, now: ImageId) {
        self.known.borrow_mut().insert((was, now), true);
    }

    fn is_same(&self, was: ImageId, now: ImageId) -> bool {
        *self
            .known
            .borrow_mut()
            .entry((was, now))
            .or_insert_with(|| match (self.was.get(&was), self.now.get(&now)) {
                (Some(was), Some(now)) => copies::shows_same(was, now),
                _ => false,
            })
    }
}

struct Patch<'p, 'a> {
    editor: &'p mut Editor<'a>,
    /// The file itself first, then others that something was copied from.
    origins: &'p mut Origins<'a>,
    now: &'a Presentation,
    strict: bool,
    /// The parts of the presentation's pictures, as they are needed.
    media: HashMap<ImageId, String>,
}

impl<'a> Patch<'_, 'a> {
    /// Makes the file another kind: with or without macros, a presentation
    /// or a show.
    fn convert(&mut self, kind: FileKind) -> Result<(), PptxError> {
        let main = self.origins.main().to_owned();
        self.editor.set_content_type(&main, kind.content_type());
        if !kind.has_macros() {
            self.editor.unrelate(&main, |rel| is_macro(&rel.kind))?;
        }
        Ok(())
    }

    /// The type of a relationship as this file writes it.
    fn kind(&self, transitional: &str) -> String {
        rel_kind(transitional, self.strict)
    }

    /// Markup Kernova makes for the usual kind of file, as this one wants
    /// it.
    fn dialect(&self, markup: String) -> String {
        if !self.strict {
            return markup;
        }
        [
            ("presentationml/2006/main", "presentationml/main"),
            ("drawingml/2006/main", "drawingml/main"),
            ("drawingml/2006/table", "drawingml/table"),
            (
                "officeDocument/2006/relationships",
                "officeDocument/relationships",
            ),
        ]
        .iter()
        .fold(markup, |markup, (from, to)| {
            markup.replace(
                &format!("http://schemas.openxmlformats.org/{from}"),
                &format!("http://purl.oclc.org/ooxml/{to}"),
            )
        })
    }

    fn out(&mut self, part: &str) -> Out<'_, 'a> {
        Out {
            origins: self.origins,
            editor: self.editor,
            part: part.to_owned(),
            now: self.now,
            strict: self.strict,
            media: &mut self.media,
        }
    }
}

fn rel_kind(transitional: &str, strict: bool) -> String {
    match transitional.strip_prefix(REL_STEM) {
        Some(name) if strict => format!("{REL_STEM_STRICT}{name}"),
        _ => transitional.to_owned(),
    }
}

/// Where what a changed part refers to goes.
struct Out<'o, 'a> {
    editor: &'o mut Editor<'a>,
    origins: &'o Origins<'a>,
    /// The part that refers to it.
    part: String,
    now: &'o Presentation,
    strict: bool,
    media: &'o mut HashMap<ImageId, String>,
}

impl Out<'_, '_> {
    /// The relationship id of an address.
    fn link(&mut self, target: &str) -> Result<String, PptxError> {
        let kind = rel_kind(REL_HYPERLINK, self.strict);
        Ok(self
            .editor
            .relate(&self.part, &kind, &encode_uri(target), true)?)
    }

    /// The relationship id of a picture; `None` for one without data.
    fn image(&mut self, id: ImageId) -> Result<Option<String>, PptxError> {
        let Some(image) = self.now.image(id) else {
            return Ok(None);
        };
        let part = match self.media.get(&id) {
            Some(part) => part.clone(),
            None => {
                let known = self
                    .origins
                    .picture(image)
                    .filter(|part| self.editor.has_part(part));
                let part = match known {
                    Some(part) => part.to_owned(),
                    None => self.editor.add(
                        &format!("ppt/media/image1.{}", image.format.extension()),
                        image.format.mime_type(),
                        image.bytes.to_vec(),
                    )?,
                };
                self.media.insert(id, part.clone());
                part
            }
        };
        let kind = rel_kind(REL_IMAGE, self.strict);
        Ok(Some(self.editor.relate(&self.part, &kind, &part, false)?))
    }

    /// The element of a shape that is not from a file, to go beside `near`.
    fn new_shape(
        &mut self,
        near: &Elem,
        shape: &Shape,
        id: u32,
    ) -> Result<Option<Elem>, PptxError> {
        // Its relationships are numbered so that they are not mistaken for
        // the slide's until they have their own.
        let mut rels = SlideRels::from(1_000_000_000);
        let Some(markup) = shape_part(self.now, shape, id, &mut rels) else {
            return Ok(None);
        };
        let Some(Item::Elem(mut elem)) = near.fragment(&markup, "").into_iter().next() else {
            return Ok(None);
        };
        self.settle(&mut elem, &rels)?;
        Ok(Some(elem))
    }

    /// Gives markup Kernova wrote the relationships it is to have.
    fn settle(&mut self, elem: &mut Elem, rels: &SlideRels) -> Result<(), PptxError> {
        let mut used = HashSet::new();
        elem.walk(&mut |inner| {
            let ids = inner.attrs().filter(|(name, _)| name.starts_with("r:"));
            used.extend(ids.map(|(_, id)| id.to_owned()));
        });
        let mut ids: HashMap<String, String> = HashMap::new();
        for (image, id) in rels.images.iter().filter(|(_, id)| used.contains(*id)) {
            if let Some(real) = self.image(*image)? {
                ids.insert(id.clone(), real);
            }
        }
        for (id, target) in &rels.links {
            ids.insert(id.clone(), self.link(target)?);
        }
        elem.walk_mut(&mut |inner| replace_ids(inner, &ids));
        Ok(())
    }
}

/// Changes the relationship ids an element has.
fn replace_ids(elem: &mut Elem, ids: &HashMap<String, String>) {
    let changed: Vec<(String, String)> = elem
        .attrs()
        .filter(|(name, _)| name.starts_with("r:"))
        .filter_map(|(name, value)| Some((name.to_owned(), ids.get(value)?.clone())))
        .collect();
    for (name, value) in changed {
        elem.set_attr(&name, value);
    }
}
