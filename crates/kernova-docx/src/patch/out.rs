//! What a part that changes refers to: addresses, pictures, and copies of
//! things with parts of their own.

use super::objects;
use super::props::made;
use crate::DocxError;
use crate::export::{encode_uri, write_picture};
use crate::vocab::{REL_HYPERLINK, REL_IMAGE};
use kernova_document::{Document, ImageId, InlineImage};
use kernova_ooxml::edit::{Editor, key};
use kernova_ooxml::tree::{Elem, Scope};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

const REL_STEM: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const REL_STEM_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships/";

/// What goes on across the parts of a file being changed.
pub(super) struct Shared<'a> {
    pub editor: Editor<'a>,
    /// The file as it was, to copy from.
    pub source: Editor<'a>,
    pub strict: bool,
    /// The parts of the pictures, as they are needed.
    pub media: HashMap<ImageId, String>,
    /// The number of the last drawing.
    pub last_drawing: u32,
    /// Notes that are in the text once more: the mark that names one, its
    /// number and that of the copy.
    pub notes: Vec<(String, i64, i64)>,
    pub added: crate::export::scholar::Notes,
    pub added_ids: [Vec<i64>; 2],
    pub last_note: [Option<i64>; 2],
    /// The part of the body, the only one that can have notes.
    pub main: String,
}

impl Shared<'_> {
    /// The type of a relationship as this file writes it.
    pub fn kind(&self, transitional: &str) -> String {
        match transitional.strip_prefix(REL_STEM) {
            Some(name) if self.strict => format!("{REL_STEM_STRICT}{name}"),
            _ => transitional.to_owned(),
        }
    }
}

/// Where what a changed part refers to goes.
pub(super) struct Out<'o, 'a> {
    pub shared: &'o mut Shared<'a>,
    /// The part that refers to it.
    pub part: String,
    pub now: &'o Document,
    /// The parts of the file's pictures.
    pub pictures: &'o HashMap<ImageId, String>,
}

impl Out<'_, '_> {
    /// The relationship id of an address.
    pub fn link(&mut self, target: &str) -> Result<String, DocxError> {
        let kind = self.shared.kind(REL_HYPERLINK);
        let editor = &mut self.shared.editor;
        Ok(editor.relate(&self.part, &kind, &encode_uri(target), true)?)
    }

    /// The relationship id of a picture; `None` for one without data.
    fn image(&mut self, id: ImageId) -> Result<Option<String>, DocxError> {
        let Some(image) = self.now.image(id) else {
            return Ok(None);
        };
        if let Some(chart) = crate::figures::chart(image) {
            let part = self.shared.editor.add(
                "word/charts/chart1.xml",
                crate::figures::MIME,
                crate::figures::part(chart).into_bytes(),
            )?;
            let kind = self.shared.kind(crate::figures::REL);
            return Ok(Some(
                self.shared.editor.relate(&self.part, &kind, &part, false)?,
            ));
        }
        if image.figure.as_deref().is_some_and(|f| f.valid()) {
            return Ok(Some(String::new()));
        }
        let (image, _) = image.word_source();
        let known = self
            .shared
            .media
            .get(&id)
            .or_else(|| self.pictures.get(&id));
        let part = match known.filter(|part| self.shared.editor.has_part(part)) {
            Some(part) => part.clone(),
            None => self.shared.editor.add(
                &format!("word/media/image1.{}", image.format.extension()),
                image.format.mime_type(),
                image.bytes.to_vec(),
            )?,
        };
        self.shared.media.insert(id, part.clone());
        let kind = self.shared.kind(REL_IMAGE);
        let editor = &mut self.shared.editor;
        Ok(Some(editor.relate(&self.part, &kind, &part, false)?))
    }

    /// The `w:drawing` of a picture that is not from the file.
    pub fn new_drawing(
        &mut self,
        scope: &Arc<Scope>,
        image: InlineImage,
        outline: Option<&kernova_document::WrapPolygon>,
    ) -> Result<Option<Elem>, DocxError> {
        let Some(id) = self.image(image.image)? else {
            return Ok(None);
        };
        let number = self.next_drawing();
        let name = format!("image{number}");
        Ok(Some(made(scope, "w:drawing", |w| {
            write_picture(
                w,
                &image,
                &id,
                &name,
                number,
                self.now.image(image.image),
                outline,
            )
        })))
    }

    fn next_drawing(&mut self) -> u32 {
        self.shared.last_drawing += 1;
        self.shared.last_drawing
    }

    /// The mark of a note, for a note of its own with the same text.
    fn copy_note(&mut self, mark: &Elem) -> Result<Option<Elem>, DocxError> {
        let id = mark
            .attr("w:id")
            .and_then(|id| id.trim().parse::<i64>().ok());
        let Some(id) = id.filter(|_| key(&self.part) == key(&self.shared.main)) else {
            return Ok(None);
        };
        let suffix = if mark.is("w:footnoteReference") {
            "/footnotes"
        } else {
            "/endnotes"
        };
        let Shared { source, main, .. } = &mut *self.shared;
        let Some(part) = source.related(main, suffix)? else {
            return Ok(None);
        };
        let copy = self
            .shared
            .next_note(suffix == "/endnotes", Some(&part), id)?;
        self.shared.notes.push((mark.name().to_owned(), id, copy));
        Ok(Some(mark.clone().with("w:id", copy.to_string())))
    }

    /// An object of the file, from its part `from`, to stand in this part.
    /// If it is `elsewhere` as well, what it alone may refer to is copied.
    pub fn copy_object(
        &mut self,
        elem: &Elem,
        from: &str,
        elsewhere: bool,
        there: &Scope,
    ) -> Result<Option<Elem>, DocxError> {
        let is_here = key(from) == key(&self.part);
        if is_here && !elsewhere {
            return Ok(Some(elem.clone()));
        }
        if elem.is("w:footnoteReference") || elem.is("w:endnoteReference") {
            return self.copy_note(elem);
        }
        let mut copy = elem.portable(there);
        let mut ids: HashSet<String> = HashSet::new();
        copy.walk(&mut |inner| {
            let refs = inner.attrs().filter(|(name, _)| name.starts_with("r:"));
            ids.extend(refs.map(|(_, id)| id.to_owned()));
        });
        let rels = self.shared.source.relationships(from)?;
        let mut renamed: HashMap<String, String> = HashMap::new();
        for id in ids {
            let Some(rel) = rels.iter().find(|rel| rel.id == id) else {
                continue;
            };
            // Pictures can be shown by many; a chart has a part of its own.
            let is_shared = rel.external || rel.kind.ends_with("/image") || !elsewhere;
            let target = if is_shared {
                rel.target.clone()
            } else {
                let mut shared = BTreeMap::new();
                let Shared { editor, source, .. } = &mut *self.shared;
                match editor.transplant(source, &rel.target, &mut shared)? {
                    Some(target) => target,
                    None => continue,
                }
            };
            let kind = self.shared.kind(&rel.kind);
            let editor = &mut self.shared.editor;
            renamed.insert(id, editor.relate(&self.part, &kind, &target, rel.external)?);
        }
        copy.walk_mut(&mut |inner| {
            let changed: Vec<(String, String)> = (inner.attrs())
                .filter(|(name, _)| name.starts_with("r:"))
                .filter_map(|(name, id)| Some((name.to_owned(), renamed.get(id)?.clone())))
                .collect();
            for (name, id) in changed {
                inner.set_attr(&name, id);
            }
        });
        if elsewhere {
            let mut next = || self.next_drawing();
            objects::renumber(&mut copy, &mut next);
        }
        Ok(Some(copy))
    }
}

impl Shared<'_> {
    fn next_note(&mut self, end: bool, part: Option<&str>, minimum: i64) -> Result<i64, DocxError> {
        let last = &mut self.last_note[usize::from(end)];
        if last.is_none() {
            let source = match part {
                Some(part) => self.source.read_xml(part)?,
                None => None,
            };
            *last = source
                .iter()
                .flat_map(|root| root.elements())
                .filter_map(|n| n.attr("w:id")?.parse::<i64>().ok())
                .max();
        }
        let id = last
            .unwrap_or(0)
            .max(minimum)
            .checked_add(1)
            .ok_or_else(|| DocxError::Invalid("脚注编号过大。".into()))?;
        *last = Some(id);
        Ok(id)
    }
}
impl Out<'_, '_> {
    pub fn scholar(
        &mut self,
        run: &kernova_document::Run,
        scope: &Arc<Scope>,
    ) -> Result<Option<Elem>, DocxError> {
        use kernova_document::scholar::Content;
        let Some(content) = run.props.content() else {
            return Ok(None);
        };
        let tag = match content {
            Content::Note { .. } => "w:r",
            Content::Reference { .. } => "w:fldSimple",
            _ if run.text != content.label(0) => return Ok(None),
            _ => "m:oMath",
        };
        let mut elem = made(scope, tag, |w| {
            self.shared.added.write(w, run);
        });
        if let Content::Note { end, .. } = content {
            let suffix = if *end { "/endnotes" } else { "/footnotes" };
            let part = self.shared.source.related(&self.shared.main, suffix)?;
            let id = self.shared.next_note(*end, part.as_deref(), 0)?;
            self.shared.added_ids[usize::from(*end)].push(id);
            if let Some(mark) = elem.child_mut(if *end {
                "w:endnoteReference"
            } else {
                "w:footnoteReference"
            }) {
                mark.set_attr("w:id", id.to_string());
            }
        }
        Ok(Some(elem))
    }
}

impl Out<'_, '_> {
    /// Change text in a single-paragraph note without changing its reference,
    /// numbering, paragraph style, or sibling notes. Embedded objects and
    /// multi-paragraph notes cannot be safely replaced by this editor.
    pub(super) fn revise_note(
        &mut self,
        mark: &Elem,
        end: bool,
        spans: &[kernova_document::scholar::NoteSpan],
    ) -> Result<(), DocxError> {
        let unsupported =
            || DocxError::Check("注释含多段、修订或其他对象，请保留原注释或另存为 KND。".into());
        let (suffix, name, reference) = if end {
            ("/endnotes", "w:endnote", "w:endnoteRef")
        } else {
            ("/footnotes", "w:footnote", "w:footnoteRef")
        };
        let id = mark.attr("w:id").ok_or_else(unsupported)?;
        let editor = &mut self.shared.editor;
        let part = editor
            .related(&self.shared.main, suffix)?
            .ok_or_else(unsupported)?;
        let mut tree = editor.tree(&part, &[])?.ok_or_else(unsupported)?;
        let note = tree
            .root
            .elements_mut()
            .find(|n| n.is(name) && n.attr("w:id") == Some(id))
            .ok_or_else(unsupported)?;
        if note.elements().count() != 1 {
            return Err(unsupported());
        }
        let p = note.child_mut("w:p").ok_or_else(unsupported)?;
        if p.elements().any(|item| {
            if item.is("w:pPr") {
                return false;
            }
            !item.is("w:r")
                || item
                    .elements()
                    .any(|e| !e.is("w:rPr") && !e.is("w:t") && !e.is(reference) && !e.is("w:tab"))
                || (item.child(reference).is_some() && item.child("w:t").is_some())
        }) {
            return Err(unsupported());
        }
        let mut revised = made(p.scope(), "w:p", |w| {
            w.open("w:p", &[]);
            crate::export::scholar::write_spans(w, spans);
            w.close("w:p");
        });
        p.items_mut().retain(|item| {
            item.as_elem()
                .is_none_or(|e| e.is("w:pPr") || e.child(reference).is_some())
        });
        p.items_mut().append(revised.items_mut());
        editor.put_tree(&part, &tree)?;
        Ok(())
    }
}
