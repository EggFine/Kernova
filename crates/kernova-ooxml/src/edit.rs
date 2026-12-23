//! Changing a package in place.
//!
//! An [`Editor`] starts from the bytes of an Office file and gives back a
//! file with the parts it was told to change, add or remove. Every other
//! entry is copied as it is, still compressed: Kernova neither unpacks it
//! nor has to know what it is. A file nothing was changed in comes back
//! byte for byte.

use crate::package::{Package, Parts, Relationship, Relationships, rels_part, resolve, split_part};
use crate::tree::{Elem, Scope, Tree};
use crate::{OpcError, xml};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Write};
use zip::write::{SimpleFileOptions, ZipWriter};

const CONTENT_TYPES: &str = "[Content_Types].xml";
const CT_ORDER: &[&str] = &["ct:Default", "ct:Override"];
const RELATIONSHIPS: &str = "application/vnd.openxmlformats-package.relationships+xml";
/// The relationship from the package to its digital signatures.
const SIGNATURES: &str = "/digital-signature/origin";

/// A part's name as names are compared: without regard to case.
pub fn key(part: &str) -> String {
    part.trim_start_matches('/').to_ascii_lowercase()
}

/// What a package became.
#[derive(Clone, Debug)]
pub struct Edited {
    pub bytes: Vec<u8>,
    /// The file was signed, and is not any more: a change voids a
    /// signature, so it was taken out, as Office does.
    pub signature_removed: bool,
}

/// What to write for a part.
#[derive(Clone, Debug)]
struct Content {
    /// The name to write, as the package has it or as it was added.
    name: String,
    bytes: Vec<u8>,
}

/// A part of the package itself with nothing in it, written without
/// prefixes as every program does.
fn blank(root: &str, namespace: &str) -> Tree {
    let markup = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <{root} xmlns=\"{namespace}\"/>"
    );
    Tree::parse(markup.as_bytes(), &[]).expect("well formed")
}

/// What does not hold together in a package: relationships to parts that
/// are not there or with the same id, and parts without a content type.
fn faults(bytes: &[u8]) -> Result<Vec<String>, OpcError> {
    let mut editor = Editor::open(bytes)?;
    let names = editor.package.names().to_vec();
    let mut found = Vec::new();
    for name in names.iter().filter(|name| !name.ends_with('/')) {
        let id = key(name);
        if id == key(CONTENT_TYPES) {
            continue;
        }
        if editor.content_type(name).is_none() {
            found.push(format!("{name}: no content type"));
        }
        let Some(source) = id.strip_suffix(".rels") else {
            continue;
        };
        let source = source.replacen("_rels/", "", 1);
        let mut ids = HashSet::new();
        for rel in editor.relationships(&source)? {
            if !rel.external && !editor.package.has_part(&rel.target) {
                found.push(format!("{source}: {} is not there", rel.target));
            }
            if !ids.insert(rel.id.clone()) {
                found.push(format!("{source}: {} is there twice", rel.id));
            }
        }
    }
    Ok(found)
}

/// What does not hold together in a package that was made from another one,
/// where it did.
pub fn new_faults(before: &[u8], after: &[u8]) -> Result<Vec<String>, OpcError> {
    let known: HashSet<String> = faults(before)?.into_iter().collect();
    let mut found = faults(after)?;
    found.retain(|fault| !known.contains(fault));
    let (mut before, mut after) = (Package::open(before)?, Package::open(after)?);
    for name in after.names().to_vec() {
        let is_markup = [".xml", ".rels", ".vml"]
            .iter()
            .any(|ending| key(&name).ends_with(ending));
        if !is_markup || before.checksum(&name) == after.checksum(&name) {
            continue;
        }
        let Some(fault) = after
            .read(&name)?
            .and_then(|bytes| xml::markup_fault(&bytes))
        else {
            continue;
        };
        let old = before
            .read(&name)?
            .and_then(|bytes| xml::markup_fault(&bytes));
        if old.as_ref() != Some(&fault) {
            found.push(format!("{name}: {fault}"));
        }
    }
    Ok(found)
}

/// The relationships of one part, being changed.
#[derive(Clone, Debug)]
struct Rels {
    tree: Tree,
    changed: bool,
}

/// An Office file being changed.
pub struct Editor<'a> {
    source: &'a [u8],
    package: Package<'a>,
    types: Tree,
    types_changed: bool,
    /// New content by the part's key.
    written: BTreeMap<String, Content>,
    removed: BTreeSet<String>,
    /// Relationships read so far, by their source part's key.
    rels: BTreeMap<String, Rels>,
}

impl Parts for Editor<'_> {
    fn has_part(&self, part: &str) -> bool {
        Editor::has_part(self, part)
    }

    fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, OpcError> {
        Editor::read(self, part)
    }

    fn relationships(&mut self, part: &str) -> Result<Relationships, OpcError> {
        Ok(Relationships {
            list: Editor::relationships(self, part)?,
        })
    }

    fn content_type_of(&mut self, part: &str) -> Result<Option<String>, OpcError> {
        Ok(Editor::content_type(self, part).map(str::to_owned))
    }
}

impl<'a> Editor<'a> {
    pub fn open(source: &'a [u8]) -> Result<Self, OpcError> {
        let mut package = Package::open(source)?;
        let types = match package.read(CONTENT_TYPES)? {
            Some(bytes) => parse(CONTENT_TYPES, &bytes, &[])?,
            None => blank(
                "Types",
                "http://schemas.openxmlformats.org/package/2006/content-types",
            ),
        };
        Ok(Editor {
            source,
            package,
            types,
            types_changed: false,
            written: BTreeMap::new(),
            removed: BTreeSet::new(),
            rels: BTreeMap::new(),
        })
    }

    pub fn has_part(&self, part: &str) -> bool {
        let part = key(part);
        !self.removed.contains(&part)
            && (self.written.contains_key(&part) || self.package.has_part(&part))
    }

    /// Whether anything has been changed yet.
    pub fn is_changed(&self) -> bool {
        self.types_changed
            || !self.written.is_empty()
            || !self.removed.is_empty()
            || self.rels.values().any(|rels| rels.changed)
    }

    /// The names of the parts, as the package stands.
    pub fn parts(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.package
            .names()
            .iter()
            .chain(self.written.values().map(|content| &content.name))
            .filter(|name| !name.ends_with('/') && !self.removed.contains(&key(name)))
            .filter(|name| seen.insert(key(name)))
            .cloned()
            .collect()
    }

    pub fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, OpcError> {
        let part = key(part);
        if self.removed.contains(&part) {
            return Ok(None);
        }
        if let Some(content) = self.written.get(&part) {
            return Ok(Some(content.bytes.clone()));
        }
        self.package.read(&part)
    }

    /// A part to change; put back with [`Editor::put_tree`]. See
    /// [`Tree::parse`] for `opaque`.
    pub fn tree(&mut self, part: &str, opaque: &[&str]) -> Result<Option<Tree>, OpcError> {
        match self.read(part)? {
            Some(bytes) => parse(part, &bytes, opaque).map(Some),
            None => Ok(None),
        }
    }

    /// A part's meaning, as it stands.
    pub fn read_xml(&mut self, part: &str) -> Result<Option<xml::Element>, OpcError> {
        match self.read(part)? {
            Some(bytes) => xml::parse(&bytes)
                .map(Some)
                .map_err(|message| OpcError::Xml {
                    part: part.to_owned(),
                    message,
                }),
            None => Ok(None),
        }
    }

    pub fn put_tree(&mut self, part: &str, tree: &Tree) -> Result<(), OpcError> {
        self.put(part, tree.write().into_bytes())
    }

    /// Gives a part new content. The same content as before is no change.
    pub fn put(&mut self, part: &str, bytes: Vec<u8>) -> Result<(), OpcError> {
        let id = key(part);
        // What is there may be broken.
        let is_same = matches!(self.read(part), Ok(Some(old)) if old == bytes);
        if !self.removed.contains(&id) && is_same {
            return Ok(());
        }
        self.removed.remove(&id);
        let name = self
            .package
            .entry_name(part)
            .unwrap_or_else(|| part.trim_start_matches('/').to_owned());
        self.written.insert(id, Content { name, bytes });
        Ok(())
    }

    /// Adds a part, named after `like` (`xl/charts/chart1.xml`) with the
    /// first number that is free, and returns its name.
    pub fn add(
        &mut self,
        like: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<String, OpcError> {
        let name = self.free_name(like);
        self.set_content_type(&name, content_type);
        self.put(&name, bytes)?;
        Ok(name)
    }

    /// The first name like `like` no part has, counting its number up.
    pub fn free_name(&self, like: &str) -> String {
        let like = like.trim_start_matches('/');
        if !self.has_part(like) && !self.has_part(&rels_part(like)) {
            return like.to_owned();
        }
        let (dir, file) = split_part(like);
        let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let folder = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        (1u32..)
            .map(|n| {
                if extension.is_empty() {
                    format!("{folder}{base}{n}")
                } else {
                    format!("{folder}{base}{n}.{extension}")
                }
            })
            .find(|name| !self.has_part(name) && !self.has_part(&rels_part(name)))
            .expect("some number is free")
    }

    /// Takes a part out, with its relationships and its content type.
    pub fn remove(&mut self, part: &str) {
        let id = key(part);
        for gone in [id.clone(), key(&rels_part(&id))] {
            self.written.remove(&gone);
            if self.package.has_part(&gone) {
                self.removed.insert(gone);
            }
        }
        self.rels.remove(&id);
        let before = self.types.root.items().len();
        self.types
            .root
            .items_mut()
            .retain(|item| !item.as_elem().is_some_and(|elem| overrides(elem, &id)));
        if self.types.root.items().len() != before {
            self.types_changed = true;
        }
    }

    // ----- Content types -----------------------------------------------------

    pub fn content_type(&self, part: &str) -> Option<&str> {
        let id = key(part);
        let types = &self.types.root;
        types
            .elements()
            .find(|elem| overrides(elem, &id))
            .or_else(|| {
                let extension = id.rsplit_once('.')?.1;
                types.children_named("ct:Default").find(|elem| {
                    elem.attr("Extension")
                        .is_some_and(|known| known.eq_ignore_ascii_case(extension))
                })
            })
            .and_then(|elem| elem.attr("ContentType"))
    }

    pub fn set_content_type(&mut self, part: &str, content_type: &str) {
        if self.content_type(part) == Some(content_type) {
            return;
        }
        self.types_changed = true;
        let id = key(part);
        let types = &mut self.types.root;
        if let Some(elem) = types.elements_mut().find(|elem| overrides(elem, &id)) {
            elem.set_attr("ContentType", content_type);
            return;
        }
        let scope = types.scope().clone();
        let extension = id.rsplit_once('.').map_or("", |(_, extension)| extension);
        // Pictures and the like are told by their extension; XML never is.
        let known = types.children_named("ct:Default").any(|elem| {
            elem.attr("Extension")
                .is_some_and(|known| known.eq_ignore_ascii_case(extension))
        });
        let elem = if !known && !matches!(extension, "" | "xml" | "bin") {
            Elem::new(&scope, "ct:Default").with("Extension", extension)
        } else {
            Elem::new(&scope, "ct:Override")
                .with("PartName", format!("/{}", part.trim_start_matches('/')))
        };
        types.insert_ordered(elem.with("ContentType", content_type), CT_ORDER);
    }

    // ----- Relationships -----------------------------------------------------

    fn load_rels(&mut self, source: &str) -> Result<&mut Rels, OpcError> {
        let id = key(source);
        if !self.rels.contains_key(&id) {
            let part = rels_part(&id);
            let tree = self.tree(&part, &[])?.unwrap_or_else(|| {
                blank(
                    "Relationships",
                    "http://schemas.openxmlformats.org/package/2006/relationships",
                )
            });
            self.rels.insert(
                id.clone(),
                Rels {
                    tree,
                    changed: false,
                },
            );
        }
        Ok(self.rels.get_mut(&id).expect("just read"))
    }

    /// The relationships of a part as they stand; `""` names the package.
    pub fn relationships(&mut self, source: &str) -> Result<Vec<Relationship>, OpcError> {
        let (dir, _) = split_part(source);
        let dir = dir.to_owned();
        let rels = self.load_rels(source)?;
        Ok(rels
            .tree
            .root
            .elements()
            .filter_map(|elem| relationship(elem, &dir))
            .collect())
    }

    /// The first part related with a type ending in `suffix`.
    pub fn related(&mut self, source: &str, suffix: &str) -> Result<Option<String>, OpcError> {
        Ok(self
            .relationships(source)?
            .into_iter()
            .find(|rel| !rel.external && rel.kind.ends_with(suffix))
            .map(|rel| rel.target))
    }

    /// Relates a part to another, or to an address outside the package, and
    /// returns the relationship's id: an old one if they are already
    /// related so.
    pub fn relate(
        &mut self,
        source: &str,
        kind: &str,
        target: &str,
        external: bool,
    ) -> Result<String, OpcError> {
        let known = self.relationships(source)?;
        if let Some(rel) = known.iter().find(|rel| {
            rel.external == external
                && rel.kind == kind
                && if external {
                    rel.target == target
                } else {
                    key(&rel.target) == key(target)
                }
        }) {
            return Ok(rel.id.clone());
        }
        self.relate_anew(source, kind, target, external)
    }

    /// Relates a part to another even if they are related already.
    pub fn relate_anew(
        &mut self,
        source: &str,
        kind: &str,
        target: &str,
        external: bool,
    ) -> Result<String, OpcError> {
        let next = self
            .relationships(source)?
            .iter()
            .filter_map(|rel| {
                let digits = rel.id.trim_start_matches(|c: char| !c.is_ascii_digit());
                digits.parse::<u32>().ok()
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let id = format!("rId{next}");
        let written = if external {
            target.to_owned()
        } else {
            relative(split_part(source).0, target)
        };
        let rels = self.load_rels(source)?;
        let mut elem = Elem::new(&rels.tree.root.scope().clone(), "rel:Relationship")
            .with("Id", &id)
            .with("Type", kind)
            .with("Target", written);
        if external {
            elem.set_attr("TargetMode", "External");
        }
        rels.tree.root.push(elem);
        rels.changed = true;
        Ok(id)
    }

    /// Takes off the relationships `f` picks.
    pub fn unrelate(
        &mut self,
        source: &str,
        mut f: impl FnMut(&Relationship) -> bool,
    ) -> Result<(), OpcError> {
        let (dir, _) = split_part(source);
        let dir = dir.to_owned();
        let rels = self.load_rels(source)?;
        let before = rels.tree.root.items().len();
        rels.tree.root.items_mut().retain(|item| {
            !item
                .as_elem()
                .and_then(|elem| relationship(elem, &dir))
                .is_some_and(|rel| f(&rel))
        });
        rels.changed |= rels.tree.root.items().len() != before;
        Ok(())
    }

    /// The parts that can be reached from the package's relationships.
    fn reachable(&mut self) -> Result<BTreeSet<String>, OpcError> {
        let mut found = BTreeSet::new();
        let mut open = vec![String::new()];
        while let Some(source) = open.pop() {
            for rel in self.relationships(&source)? {
                let target = key(&rel.target);
                if !rel.external && self.has_part(&target) && found.insert(target.clone()) {
                    open.push(target);
                }
            }
        }
        Ok(found)
    }

    /// The parts nothing led to in the first place, or cannot be told to:
    /// these are left alone.
    fn reachable_at_first(&self) -> Result<BTreeSet<String>, OpcError> {
        Editor::open(self.source)?.reachable()
    }

    /// Takes out the parts that could be reached when the package was
    /// opened and cannot be any more: a deleted slide's chart, its data and
    /// its pictures.
    pub fn sweep(&mut self) -> Result<(), OpcError> {
        let before = self.reachable_at_first()?;
        let after = self.reachable()?;
        let added: Vec<String> = self
            .written
            .keys()
            .filter(|part| !self.package.has_part(part) && !part.ends_with(".rels"))
            .cloned()
            .collect();
        for part in before.iter().chain(&added) {
            if !after.contains(part) && self.has_part(part) {
                self.remove(part);
            }
        }
        Ok(())
    }

    /// Copies a part of another package into this one, with everything it
    /// is related to, and returns its new name. Parts named in `shared`
    /// (from there, by [`key`], to here) are not copied: the relationship
    /// goes to the one given, or is left out where that is empty.
    pub fn transplant(
        &mut self,
        from: &mut Editor<'_>,
        part: &str,
        shared: &mut BTreeMap<String, String>,
    ) -> Result<Option<String>, OpcError> {
        if let Some(here) = shared.get(&key(part)) {
            return Ok(Some(here.clone()).filter(|here| !here.is_empty()));
        }
        let Some(bytes) = from.read(part)? else {
            return Ok(None);
        };
        let content_type = from
            .content_type(part)
            .unwrap_or("application/octet-stream")
            .to_owned();
        let name = self.add(part, &content_type, bytes)?;
        shared.insert(key(part), name.clone());
        self.copy_relationships(from, part, &name, shared)?;
        Ok(Some(name))
    }

    /// Gives `to` the relationships `part` has in another package, under
    /// the same ids, copying what they lead to.
    pub fn copy_relationships(
        &mut self,
        from: &mut Editor<'_>,
        part: &str,
        to: &str,
        shared: &mut BTreeMap<String, String>,
    ) -> Result<(), OpcError> {
        for rel in from.relationships(part)? {
            let target = if rel.external {
                rel.target.clone()
            } else {
                match self.transplant(from, &rel.target, shared)? {
                    Some(target) => target,
                    None => continue,
                }
            };
            let written = if rel.external {
                target
            } else {
                relative(split_part(to).0, &target)
            };
            let rels = self.load_rels(to)?;
            let mut elem = Elem::new(&rels.tree.root.scope().clone(), "rel:Relationship")
                .with("Id", &rel.id)
                .with("Type", &rel.kind)
                .with("Target", written);
            if rel.external {
                elem.set_attr("TargetMode", "External");
            }
            rels.tree.root.push(elem);
            rels.changed = true;
        }
        Ok(())
    }

    /// Changes what the file's properties say, such as `dc:title`; `None`
    /// takes one out. A file without any gets them.
    pub fn set_core_properties(
        &mut self,
        changes: &[(&str, Option<&str>)],
    ) -> Result<(), OpcError> {
        if changes.is_empty() {
            return Ok(());
        }
        const CORE: &str =
            "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
        let known = self
            .related("", "/metadata/core-properties")?
            .filter(|part| self.has_part(part));
        let (part, tree) = match known {
            Some(part) => {
                let tree = self.tree(&part, &[])?;
                (part, tree)
            }
            None => {
                let part = self.add(
                    "docProps/core.xml",
                    "application/vnd.openxmlformats-package.core-properties+xml",
                    Vec::new(),
                )?;
                self.relate("", CORE, &part, false)?;
                (part, None)
            }
        };
        let mut tree = tree.unwrap_or_else(|| {
            let scope = Scope::of(&["cp", "dc", "dcterms"]);
            Tree::new(Elem::new(&scope, "cp:coreProperties"))
        });
        let root = &mut tree.root;
        for (name, value) in changes {
            match value {
                Some(text) => {
                    if root.child(name).is_none() {
                        root.push(Elem::new(&root.scope().clone(), name));
                    }
                    if let Some(elem) = root.child_mut(name) {
                        elem.set_text(text);
                    }
                }
                None => root.remove(name),
            }
        }
        self.put_tree(&part, &tree)
    }

    /// The file. One in which nothing was changed is the source itself.
    pub fn finish(mut self) -> Result<Edited, OpcError> {
        if !self.is_changed() {
            return Ok(Edited {
                bytes: self.source.to_vec(),
                signature_removed: false,
            });
        }
        let signatures: Vec<String> = self
            .relationships("")?
            .into_iter()
            .filter(|rel| rel.kind.ends_with(SIGNATURES))
            .map(|rel| rel.target)
            .collect();
        if !signatures.is_empty() {
            self.unrelate("", |rel| rel.kind.ends_with(SIGNATURES))?;
            for origin in &signatures {
                for signature in self.relationships(origin)? {
                    if !signature.external {
                        self.remove(&signature.target);
                    }
                }
                self.remove(origin);
            }
        }
        // Relationships become parts like the others.
        for (source, rels) in std::mem::take(&mut self.rels) {
            if !rels.changed {
                continue;
            }
            // Beside its part, and spelled like it.
            let name = match self.written.get(&source) {
                Some(content) => Some(content.name.clone()),
                None => self.package.entry_name(&source),
            };
            let part = rels_part(name.as_deref().unwrap_or(&source));
            if rels.tree.root.elements().next().is_none() && !source.is_empty() {
                let id = key(&part);
                self.written.remove(&id);
                if self.package.has_part(&id) {
                    self.removed.insert(id);
                }
            } else {
                self.set_content_type(&part, RELATIONSHIPS);
                self.put(&part, rels.tree.write().into_bytes())?;
            }
        }
        if self.types_changed {
            let types = self.types.write().into_bytes();
            self.put(CONTENT_TYPES, types)?;
        }

        let mut zip = ZipWriter::new(Cursor::new(Vec::with_capacity(self.source.len())));
        let add = |zip: &mut ZipWriter<Cursor<Vec<u8>>>, content: &Content| {
            // Pictures and the like are compressed already.
            let packed = content.name.rsplit_once('.').is_some_and(|(_, extension)| {
                matches!(
                    extension.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "mp4" | "mp3" | "xlsx" | "docx"
                )
            });
            let method = if packed {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            };
            let options = SimpleFileOptions::default().compression_method(method);
            zip.start_file(&content.name, options)?;
            zip.write_all(&content.bytes)?;
            Ok::<_, OpcError>(())
        };
        let mut done = HashSet::new();
        // The content types come first, as Office writes them.
        let types = key(CONTENT_TYPES);
        if !self.package.has_part(CONTENT_TYPES)
            && let Some(content) = self.written.get(&types)
        {
            add(&mut zip, content)?;
            done.insert(types);
        }
        for name in self.package.names().to_vec() {
            let id = key(&name);
            if self.removed.contains(&id) || !is_safe(&name) {
                continue;
            }
            match self.written.get(&id) {
                Some(content) => {
                    if done.insert(id) {
                        add(&mut zip, content)?;
                    }
                }
                None => self.package.copy_entry(&name, &mut zip)?,
            }
        }
        for (id, content) in &self.written {
            if !done.contains(id) {
                add(&mut zip, content)?;
            }
        }
        Ok(Edited {
            bytes: zip.finish()?.into_inner(),
            signature_removed: !signatures.is_empty(),
        })
    }
}

fn parse(part: &str, bytes: &[u8], opaque: &[&str]) -> Result<Tree, OpcError> {
    Tree::parse(bytes, opaque).map_err(|message| OpcError::Xml {
        part: part.trim_start_matches('/').to_owned(),
        message,
    })
}

/// Whether a content type element is the override of the part.
fn overrides(elem: &Elem, id: &str) -> bool {
    elem.is("ct:Override") && elem.attr("PartName").is_some_and(|name| key(name) == id)
}

fn relationship(elem: &Elem, dir: &str) -> Option<Relationship> {
    let external = elem
        .attr("TargetMode")
        .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
    let target = elem.attr("Target")?.trim();
    Some(Relationship {
        id: elem.attr("Id")?.to_owned(),
        kind: elem.attr("Type").unwrap_or_default().to_owned(),
        target: if external {
            target.to_owned()
        } else {
            resolve(dir, target)
        },
        external,
    })
}

/// The path from a folder to a part.
pub fn relative(dir: &str, part: &str) -> String {
    let part = part.trim_start_matches('/');
    let from: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = part.split('/').collect();
    let shared = from
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
        .count();
    let mut path: Vec<&str> = vec![".."; from.len() - shared];
    path.extend(&to[shared..]);
    path.join("/")
}

/// Whether an entry's name stays inside the package. One that does not is
/// no part of an Office file, and is not passed on.
fn is_safe(name: &str) -> bool {
    !name.starts_with('/')
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|segment| segment != "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PackageWriter;

    const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const KIND: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    fn rels(list: &[(&str, &str, &str)]) -> String {
        let list: String = list
            .iter()
            .map(|(id, kind, target)| {
                format!(r#"<Relationship Id="{id}" Type="{KIND}/{kind}" Target="{target}"/>"#)
            })
            .collect();
        format!(r#"<Relationships xmlns="{RELS_NS}">{list}</Relationships>"#)
    }

    /// A deck of two slides that share a picture, one with a chart.
    fn deck() -> Vec<u8> {
        let mut writer = PackageWriter::new();
        let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="r"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/ppt/slides/slide1.xml" ContentType="slide"/><Override PartName="/ppt/slides/slide2.xml" ContentType="slide"/><Override PartName="/ppt/charts/chart1.xml" ContentType="chart"/></Types>"#;
        for (name, content) in [
            ("[Content_Types].xml", types.to_owned()),
            (
                "_rels/.rels",
                rels(&[("rId1", "officeDocument", "ppt/presentation.xml")]),
            ),
            ("ppt/presentation.xml", "<p/>".to_owned()),
            (
                "ppt/_rels/presentation.xml.rels",
                rels(&[
                    ("rId1", "slide", "slides/slide1.xml"),
                    ("rId2", "slide", "/ppt/slides/slide2.xml"),
                ]),
            ),
            ("ppt/slides/slide1.xml", "<s>1</s>".to_owned()),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[
                    ("rId7", "image", "../media/image1.png"),
                    ("rId3", "chart", "../charts/chart1.xml"),
                ]),
            ),
            ("ppt/slides/slide2.xml", "<s>2</s>".to_owned()),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                rels(&[("rId1", "image", "../media/image1.png")]),
            ),
            ("ppt/charts/chart1.xml", "<c/>".to_owned()),
            ("ppt/media/image1.png", "png".to_owned()),
            ("orphan/notes.xml", "<n/>".to_owned()),
        ] {
            writer.add(name, &content).unwrap();
        }
        writer.finish().unwrap()
    }

    fn names(bytes: &[u8]) -> Vec<String> {
        Package::open(bytes).unwrap().names().to_vec()
    }

    fn text(bytes: &[u8], part: &str) -> String {
        let bytes = Package::open(bytes).unwrap().read(part).unwrap().unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn nothing_changed_is_the_same_file() {
        let source = deck();
        let mut editor = Editor::open(&source).unwrap();
        let tree = editor.tree("ppt/slides/slide1.xml", &[]).unwrap().unwrap();
        editor.put_tree("ppt/slides/slide1.xml", &tree).unwrap();
        editor.relationships("ppt/slides/slide1.xml").unwrap();
        editor.sweep().unwrap();
        assert!(!editor.is_changed());
        assert_eq!(editor.finish().unwrap().bytes, source);
    }

    #[test]
    fn one_part_changes_and_the_others_do_not() {
        let source = deck();
        let mut editor = Editor::open(&source).unwrap();
        editor
            .put("/ppt/Slides/slide1.xml", b"<s>new</s>".to_vec())
            .unwrap();
        let edited = editor.finish().unwrap().bytes;
        assert_eq!(names(&edited), names(&source), "same entries, same order");
        for name in names(&source) {
            let expected = if name == "ppt/slides/slide1.xml" {
                "<s>new</s>".to_owned()
            } else {
                text(&source, &name)
            };
            assert_eq!(text(&edited, &name), expected, "{name}");
        }
    }

    #[test]
    fn a_removed_slide_takes_only_what_was_its_own() {
        let source = deck();
        let mut editor = Editor::open(&source).unwrap();
        editor
            .unrelate("ppt/presentation.xml", |rel| {
                rel.target == "ppt/slides/slide1.xml"
            })
            .unwrap();
        editor.sweep().unwrap();
        let edited = editor.finish().unwrap().bytes;
        let left = names(&edited);
        for gone in [
            "ppt/slides/slide1.xml",
            "ppt/slides/_rels/slide1.xml.rels",
            "ppt/charts/chart1.xml",
        ] {
            assert!(!left.iter().any(|name| name == gone), "{gone}");
        }
        // Slide 2 still shows the picture, and nobody knows the orphan.
        for kept in [
            "ppt/media/image1.png",
            "ppt/slides/slide2.xml",
            "orphan/notes.xml",
        ] {
            assert!(left.iter().any(|name| name == kept), "{kept}");
        }
        let types = text(&edited, "[Content_Types].xml");
        assert!(
            !types.contains("chart1") && !types.contains("slide1"),
            "{types}"
        );
        assert!(types.contains("slide2"));
    }

    #[test]
    fn parts_are_added_with_names_ids_and_types_of_their_own() {
        let source = deck();
        let mut editor = Editor::open(&source).unwrap();
        let slide = "ppt/slides/slide2.xml";
        let chart = editor
            .add("ppt/charts/chart1.xml", "chart", b"<c>2</c>".to_vec())
            .unwrap();
        assert_eq!(chart, "ppt/charts/chart2.xml");
        let id = editor
            .relate(slide, &format!("{KIND}/chart"), &chart, false)
            .unwrap();
        assert_eq!(id, "rId2");
        let again = editor
            .relate(slide, &format!("{KIND}/chart"), &chart, false)
            .unwrap();
        assert_eq!(again, id);
        let link = editor
            .relate(
                slide,
                &format!("{KIND}/hyperlink"),
                "https://a.b/?c&d",
                true,
            )
            .unwrap();
        assert_eq!(link, "rId3");
        editor
            .add("ppt/media/image1.gif", "image/gif", b"gif".to_vec())
            .unwrap();
        let edited = editor.finish().unwrap().bytes;
        let written = text(&edited, "ppt/slides/_rels/slide2.xml.rels");
        assert!(
            written.contains(r#"Target="../charts/chart2.xml""#),
            "{written}"
        );
        assert!(
            written.contains(r#"Target="https://a.b/?c&amp;d" TargetMode="External""#),
            "{written}"
        );
        let types = text(&edited, "[Content_Types].xml");
        assert!(types.contains(r#"<Default Extension="gif" ContentType="image/gif"/><Override"#));
        assert!(
            types.contains(r#"<Override PartName="/ppt/charts/chart2.xml" ContentType="chart"/>"#)
        );
    }

    #[test]
    fn copies_bring_what_they_need() {
        let source = deck();
        let mut from = Editor::open(&source).unwrap();
        let mut editor = Editor::open(&source).unwrap();
        // The picture is shared rather than copied.
        let mut shared = BTreeMap::from([(
            "ppt/media/image1.png".to_owned(),
            "ppt/media/image1.png".to_owned(),
        )]);
        let copy = editor
            .transplant(&mut from, "ppt/slides/slide1.xml", &mut shared)
            .unwrap()
            .unwrap();
        assert_eq!(copy, "ppt/slides/slide3.xml");
        assert_eq!(editor.content_type(&copy), Some("slide"));
        let rels = editor.relationships(&copy).unwrap();
        let targets: Vec<_> = rels
            .iter()
            .map(|rel| (rel.id.as_str(), rel.target.as_str()))
            .collect();
        assert_eq!(
            targets,
            [
                ("rId7", "ppt/media/image1.png"),
                ("rId3", "ppt/charts/chart2.xml")
            ]
        );
    }

    #[test]
    fn a_changed_file_loses_its_signature() {
        let mut writer = PackageWriter::new();
        let sig = "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature";
        writer.add("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/_xmlsignatures/sig1.xml" ContentType="sig"/></Types>"#).unwrap();
        writer.add("_rels/.rels", &format!(r#"<Relationships xmlns="{RELS_NS}"><Relationship Id="rId1" Type="{KIND}/officeDocument" Target="a.xml"/><Relationship Id="rId2" Type="{sig}/origin" Target="_xmlsignatures/origin.sigs"/></Relationships>"#)).unwrap();
        writer.add("a.xml", "<a/>").unwrap();
        writer.add("_xmlsignatures/origin.sigs", "").unwrap();
        writer.add("_xmlsignatures/_rels/origin.sigs.rels", &format!(r#"<Relationships xmlns="{RELS_NS}"><Relationship Id="rId1" Type="{sig}/signature" Target="sig1.xml"/></Relationships>"#)).unwrap();
        writer.add("_xmlsignatures/sig1.xml", "<s/>").unwrap();
        let source = writer.finish().unwrap();
        let untouched = Editor::open(&source).unwrap().finish().unwrap();
        assert!(!untouched.signature_removed);
        assert_eq!(untouched.bytes, source);
        let mut editor = Editor::open(&source).unwrap();
        editor.put("a.xml", b"<b/>".to_vec()).unwrap();
        let edited = editor.finish().unwrap();
        assert!(edited.signature_removed);
        assert_eq!(
            names(&edited.bytes),
            ["[Content_Types].xml", "_rels/.rels", "a.xml"]
        );
        assert!(!text(&edited.bytes, "_rels/.rels").contains("signature"));
        assert!(!text(&edited.bytes, "[Content_Types].xml").contains("sig1"));
    }

    #[test]
    fn names_that_leave_the_package_are_not_passed_on() {
        let mut writer = PackageWriter::new();
        for name in [
            "[Content_Types].xml",
            "../evil.xml",
            "a\\b.xml",
            "/c.xml",
            "ok.xml",
        ] {
            writer.add(name, "<x/>").unwrap();
        }
        let source = writer.finish().unwrap();
        let mut editor = Editor::open(&source).unwrap();
        editor.put("ok.xml", b"<y/>".to_vec()).unwrap();
        assert_eq!(
            names(&editor.finish().unwrap().bytes),
            ["[Content_Types].xml", "ok.xml"]
        );
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative("ppt/slides", "ppt/charts/chart1.xml"),
            "../charts/chart1.xml"
        );
        assert_eq!(
            relative("ppt", "ppt/slides/slide1.xml"),
            "slides/slide1.xml"
        );
        assert_eq!(relative("", "word/document.xml"), "word/document.xml");
        assert_eq!(
            relative("xl/worksheets", "docProps/a.xml"),
            "../../docProps/a.xml"
        );
    }
}
