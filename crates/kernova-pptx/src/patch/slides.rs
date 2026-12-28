//! The slides: which part each is in, and what is on them.

use super::arrange::{self, Wanted, arrange, highest_id, renumber};
use super::copies::OWN;
use super::looks::{Look, align, color_text};
use super::shape::{self, Around};
use super::timing::{self, Moved};
use super::{Patch, Pictures, frames, is_same_background, is_same_slide, transition};
use crate::PptxError;
use crate::export::slide::{SlideRels, background_fill};
use crate::export::template;
use crate::import::backgrounds::looks_alike;
use crate::import::master::LayoutInfo;
use crate::import::theme::ColorContext;
use crate::import::{Reader, SlideRead};
use crate::package::Parts;
use crate::vocab::*;
use crate::xml::Writer;
use kernova_ooxml::shapes::Spelled;
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{
    Color, Fill, Layout, OtherEffect, Placeholder, PlaceholderKind, Presentation, Shape, ShapeKind,
    Slide, ThemeSlot,
};
use std::collections::{HashMap, HashSet};

/// Fixes the colours and fonts of the theme that are others on a slide with
/// these colours, because its master has a theme of its own.
fn respell(elem: &mut Elem, colors: &ColorContext<'_>) {
    elem.walk_mut(&mut |inner| {
        if (inner.is("a:latin") || inner.is("a:ea"))
            && let Some(font) = inner.attr("typeface")
            && colors.spell_font(font) != font
        {
            let font = colors.spell_font(font).to_owned();
            inner.set_attr("typeface", font);
        }
        if inner.is("a:schemeClr")
            && let Some(color) = colors.of_deck(&inner.to_xml())
            && colors.spell(color) != Spelled::of(color)
        {
            *inner = colors.spell(color).element(inner);
        }
    });
}

/// The children of `p:cSld`.
const SLIDE_DATA: &[&str] = &[
    "p:bg",
    "p:spTree",
    "p:custDataLst",
    "p:controls",
    "p:extLst",
];

/// The children of `p:bgPr`.
const BACKGROUND_PROPS: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:effectLst",
    "a:effectDag",
    "p:extLst",
];

/// Where a slide of the presentation comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Home {
    /// It is this slide of the file.
    Own(usize),
    /// It is a copy of one of this file, or another.
    Copy {
        origin: usize,
        slide: usize,
    },
    New,
}

/// Puts a shape in front of the others.
pub(super) fn append(tree: &mut Elem, shape: Elem) {
    let items = tree.items_mut();
    let end = items
        .iter()
        .position(|item| item.is("p:extLst"))
        .unwrap_or(items.len());
    items.insert(end, shape.into());
}

/// Where a shape on a slide is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Take {
    /// The slide's own shape at this place.
    Own(usize),
    /// A copy of that.
    Copy(usize),
    /// A copy of a shape of a file: its number among the origins, the slide
    /// and the place on it.
    Other(usize, usize, usize),
    New,
}

fn missing(part: &str) -> PptxError {
    PptxError::Check(format!("{part}: missing"))
}

impl<'a> Patch<'_, 'a> {
    /// Does all of it.
    pub(super) fn run(&mut self) -> Result<(), PptxError> {
        let restyled = self.restyle()?;
        let homes = self.homes()?;
        let main = self.origins.main().to_owned();
        let root = self.editor.read_xml(&main)?.ok_or_else(|| missing(&main))?;
        let mut reader = Reader::new(self.editor, &main, &root);

        let mut parts: Vec<String> = Vec::new();
        for (index, home) in homes.iter().enumerate() {
            let slide = &self.now.slides()[index];
            let part = match *home {
                Home::Own(slide) => self.origins.own().read.slides[slide].part.clone(),
                Home::Copy { origin, slide } if origin == OWN => {
                    self.copy_slide(origin, slide, None)?
                }
                Home::Copy {
                    origin,
                    slide: from,
                } => {
                    let near = self.near(&parts, &homes);
                    let layout = self.layout(slide.layout, near.as_deref())?;
                    self.copy_table_styles(origin)?;
                    self.copy_slide(origin, from, layout.as_deref())?
                }
                Home::New => {
                    let near = self.near(&parts, &homes);
                    let layout = self.layout(slide.layout, near.as_deref())?;
                    self.blank_slide(layout.as_deref())?
                }
            };
            parts.push(part);
        }
        for (index, home) in homes.iter().enumerate() {
            let slide = &self.now.slides()[index];
            if let Home::Own(was) = *home
                && !restyled
            {
                let own = self.origins.own();
                let pictures = Pictures::new(own.read.presentation.images(), self.now.images());
                let was = &own.read.presentation.slides()[was];
                if is_same_slide(was, slide, own.source(), &pictures) {
                    continue;
                }
            }
            self.slide(slide, *home, &parts[index], &mut reader)?;
        }
        let shows = self.deck(&homes, &parts)?;
        self.properties(&homes, &shows)
    }

    /// Where each slide comes from. Of several that were one slide of the
    /// file, the one that still is what it was stays that.
    fn homes(&mut self) -> Result<Vec<Home>, PptxError> {
        let now = self.now;
        let mut homes = Vec::new();
        for slide in now.slides() {
            let origin = match slide.origin.source() {
                Some(source) => self.origins.find(source)?,
                None => None,
            };
            let home = origin
                .zip(slide.origin.id())
                .and_then(|(origin, id)| Some((origin, self.origins.get(origin).slide(id)?)));
            homes.push(match home {
                Some((OWN, slide)) => Home::Own(slide),
                Some((origin, slide)) => Home::Copy { origin, slide },
                None => Home::New,
            });
        }
        let own = self.origins.own();
        let pictures = Pictures::new(own.read.presentation.images(), now.images());
        let mut first: HashMap<usize, (usize, bool)> = HashMap::new();
        for (index, home) in homes.iter().enumerate() {
            let Home::Own(slide) = *home else { continue };
            let known = first.get(&slide);
            if known.is_some_and(|(_, same)| *same) {
                continue;
            }
            let was = &own.read.presentation.slides()[slide];
            let same = is_same_slide(was, &now.slides()[index], own.source(), &pictures);
            if same || known.is_none() {
                first.insert(slide, (index, same));
            }
        }
        for (index, home) in homes.iter_mut().enumerate() {
            if let Home::Own(slide) = *home
                && first.get(&slide).is_none_or(|(first, _)| *first != index)
            {
                *home = Home::Copy { origin: OWN, slide };
            }
        }
        Ok(homes)
    }

    /// The slide before the one that comes next, or else any the file has:
    /// a new one is to look like it.
    fn near(&self, parts: &[String], homes: &[Home]) -> Option<String> {
        parts.last().cloned().or_else(|| {
            homes.iter().find_map(|home| match home {
                Home::Own(slide) => Some(self.origins.own().read.slides[*slide].part.clone()),
                _ => None,
            })
        })
    }

    fn blank_slide(&mut self, layout: Option<&str>) -> Result<String, PptxError> {
        let mut w = Writer::new();
        w.open("p:sld", &template::root_namespaces());
        w.open("p:cSld", &[]);
        template::tree_start(&mut w);
        w.close("p:spTree");
        w.close("p:cSld");
        w.open("p:clrMapOvr", &[]);
        w.empty("a:masterClrMapping", &[]);
        w.close("p:clrMapOvr");
        w.close("p:sld");
        let markup = self.dialect(w.finish());
        let part = self
            .editor
            .add("ppt/slides/slide1.xml", CT_SLIDE, markup.into_bytes())?;
        if let Some(layout) = layout {
            let kind = self.kind(REL_SLIDE_LAYOUT);
            self.editor.relate(&part, &kind, layout, false)?;
        }
        Ok(part)
    }

    /// The file's slide layout of a kind, of the master that the slide
    /// `near` has, or else the first one: a new one if there is none.
    fn layout(&mut self, layout: Layout, near: Option<&str>) -> Result<Option<String>, PptxError> {
        let mut master = None;
        if let Some(near) = near
            && let Some(layout) = self.editor.related(near, "/slideLayout")?
        {
            master = self.editor.related(&layout, "/slideMaster")?;
        }
        if master.is_none() {
            master = self.first_master()?;
        }
        let Some(master) = master else {
            return Ok(None);
        };
        let rels = self.editor.relationships(&master)?;
        let layouts: Vec<String> = self
            .editor
            .read_xml(&master)?
            .as_ref()
            .and_then(|root| root.child("p:sldLayoutIdLst"))
            .into_iter()
            .flat_map(|list| list.children_named("p:sldLayoutId"))
            .filter_map(|entry| entry.attr("r:id"))
            .filter_map(|id| rels.iter().find(|rel| rel.id == id))
            .map(|rel| rel.target.clone())
            .collect();
        let mut like = None;
        for part in layouts {
            let Some(root) = self.editor.read_xml(&part)? else {
                continue;
            };
            if root.attr("type") == Some(template::layout_type(layout)) {
                return Ok(Some(part));
            }
            if like.is_none() && crate::import::master::kind_of(&root) == layout {
                like = Some(part);
            }
        }
        match like {
            Some(part) => Ok(Some(part)),
            None => self.add_layout(layout, &master).map(Some),
        }
    }

    pub(super) fn first_master(&mut self) -> Result<Option<String>, PptxError> {
        let main = self.origins.main().to_owned();
        let rels = self.editor.relationships(&main)?;
        let root = self.editor.read_xml(&main)?;
        let id = root
            .as_ref()
            .and_then(|root| root.child("p:sldMasterIdLst"))
            .and_then(|list| list.child("p:sldMasterId"))
            .and_then(|entry| entry.attr("r:id"));
        let listed = id.and_then(|id| rels.iter().find(|rel| rel.id == id));
        let any = || rels.iter().find(|rel| rel.kind.ends_with("/slideMaster"));
        Ok(listed.or_else(any).map(|rel| rel.target.clone()))
    }

    /// Gives a master one of Kernova's own layouts.
    fn add_layout(&mut self, layout: Layout, master: &str) -> Result<String, PptxError> {
        let markup = self.dialect(template::slide_layout(layout, self.now.slide_size()));
        let part = self.editor.add(
            "ppt/slideLayouts/slideLayout1.xml",
            CT_SLIDE_LAYOUT,
            markup.into_bytes(),
        )?;
        let kind = self.kind(REL_SLIDE_MASTER);
        self.editor.relate(&part, &kind, master, false)?;
        let kind = self.kind(REL_SLIDE_LAYOUT);
        let rel = self.editor.relate(master, &kind, &part, false)?;

        // Masters and layouts have numbers that no two share.
        let main = self.origins.main().to_owned();
        let mut highest = template::MASTER_ID;
        let mut masters = vec![main.clone()];
        masters.extend(
            self.editor
                .relationships(&main)?
                .into_iter()
                .filter(|rel| rel.kind.ends_with("/slideMaster"))
                .map(|rel| rel.target),
        );
        for part in masters {
            if let Some(tree) = self.editor.tree(&part, &[])? {
                tree.root.walk(&mut |elem| {
                    if matches!(elem.name(), "p:sldMasterId" | "p:sldLayoutId")
                        && let Some(id) = elem.attr("id").and_then(|id| id.trim().parse().ok())
                    {
                        highest = highest.max(id);
                    }
                });
            }
        }
        if let Some(mut tree) = self.editor.tree(master, &[])? {
            const ORDER: &[&str] = &[
                "p:cSld",
                "p:clrMap",
                "p:sldLayoutIdLst",
                "p:transition",
                "p:timing",
                "p:hf",
                "p:txStyles",
                "p:extLst",
            ];
            let list = tree.root.child_or_insert("p:sldLayoutIdLst", ORDER);
            let entry = Elem::new(list.scope(), "p:sldLayoutId")
                .with("id", (highest + 1).to_string())
                .with("r:id", rel);
            list.push(entry);
            self.editor.put_tree(master, &tree)?;
        }
        Ok(part)
    }

    /// Makes the slide `part` what `now` is.
    fn slide(
        &mut self,
        now: &'a Slide,
        home: Home,
        part: &str,
        reader: &mut Reader,
    ) -> Result<(), PptxError> {
        let mut tree = self.editor.tree(part, &[])?.ok_or_else(|| missing(part))?;
        let root = &mut tree.root;
        let before = references(root);
        let mut read = self.read(part, root, reader)?;
        let relayout = read.slide.layout != now.layout;
        if relayout && let Some(layout) = self.layout(now.layout, Some(part))? {
            self.editor
                .unrelate(part, |rel| rel.kind.ends_with("/slideLayout"))?;
            let kind = self.kind(REL_SLIDE_LAYOUT);
            self.editor.relate(part, &kind, &layout, false)?;
            read = self.read(part, root, reader)?;
        }

        // The shapes, each in its place.
        let takes = self.takes(now, home, &read, reader)?;
        let own_places = takes.iter().enumerate();
        let in_place = takes.len() == read.sources.len()
            && own_places.clone().all(|(at, take)| *take == Take::Own(at));
        let mut changed_groups = HashSet::new();
        if !in_place {
            let mut wanted = Vec::with_capacity(takes.len());
            let shapes = shape_tree(root, part)?;
            let mut next = 1 + highest_id(shapes);
            for (shape, take) in now.shapes.iter().zip(&takes) {
                let copy = match *take {
                    Take::Own(place) => {
                        wanted.push(Wanted::Own(place));
                        continue;
                    }
                    Take::Copy(place) => {
                        let (origin, slide) = match home {
                            Home::Own(slide) => (OWN, slide),
                            Home::Copy { origin, slide } => (origin, slide),
                            Home::New => (OWN, 0),
                        };
                        self.copy_shape(origin, (slide, place), part, shapes, false)?
                    }
                    Take::Other(origin, slide, place) => {
                        self.copy_table_styles(origin)?;
                        self.copy_shape(origin, (slide, place), part, shapes, true)?
                    }
                    Take::New => None,
                };
                match copy {
                    Some(mut copy) => {
                        renumber(&mut copy, &mut next);
                        wanted.push(match *take {
                            Take::Copy(place) => Wanted::Copy(place, Box::new(copy)),
                            _ => Wanted::Other(Box::new(copy)),
                        });
                    }
                    None => {
                        next += 1;
                        let made = self.out(part).new_shape(shapes, shape, next - 1)?;
                        let Some(made) = made else {
                            return Err(PptxError::Check(format!("{part}: {}", shape.name)));
                        };
                        wanted.push(Wanted::Other(Box::new(made)));
                    }
                }
            }
            changed_groups = arrange(shape_tree(root, part)?, &read.sources, wanted);
            read = self.read(part, root, reader)?;
        }
        if read.sources.len() != now.shapes.len() {
            return Err(PptxError::Check(format!(
                "{part}: {} != {}",
                read.sources.len(),
                now.shapes.len()
            )));
        }
        if self.placeholders(now, &takes, relayout, shape_tree(root, part)?, &read) {
            read = self.read(part, root, reader)?;
        }

        // What each says.
        let was = normal(&read, reader);
        let ours = reader.masters.ours(read.slide.layout);
        let rels = Parts::relationships(self.editor, part)?;
        let pictures = Pictures::new(&reader.images.data, self.now.images());
        let around = Around {
            layout: &read.layout,
            ours: &ours,
            rels: &rels,
            pictures: &pictures,
        };
        let shapes = shape_tree(root, part)?;
        let mut sources = read.sources.clone();
        let mut moved: HashMap<u32, Moved> = HashMap::new();
        for (at, now_shape) in now.shapes.iter().enumerate() {
            if takes[at] == Take::New {
                // Written as for a slide that has the presentation's theme.
                if let Some(elem) = frames::at_mut(shapes, &sources[at].path) {
                    respell(elem, &around.layout.colors());
                }
                continue;
            }
            let was = &was.shapes[at];
            let mut shape = now_shape.clone();
            shape.placeholder = was.placeholder;
            color_text(&mut shape, self.now.theme());
            if sources[at].card
                && let (ShapeKind::Picture(was), ShapeKind::Picture(now)) =
                    (&was.kind, &mut shape.kind)
                && self
                    .origins
                    .shows_card(&now_shape.origin, now.image, self.now)
            {
                // A card is drawn for the size it has, and says nothing of
                // what is there.
                pictures.regard(was.image, now.image);
                now.crop = was.crop;
            }
            if shape::is_same(was, &shape, &pictures) {
                continue;
            }
            if was.frame != shape.frame {
                changed_groups.extend(groups_around(shapes, &sources[at].path));
            }
            let mut out = self.out(part);
            let patched = shape::patch(&mut out, shapes, &mut sources, at, was, &shape, &around)?;
            let id = frames::at(shapes, &sources[at].path).and_then(shape::id_of);
            if let (Some(places), Some(id), ShapeKind::Geometry(geometry)) =
                (patched.paragraphs, id, &shape.kind)
            {
                let levels = geometry.text.paragraphs.iter().map(|p| p.level).collect();
                moved.insert(id, Moved { places, levels });
            }
        }
        frames::refit(shapes, &changed_groups);
        let targets = now
            .shapes
            .iter()
            .zip(&sources)
            .filter(|(s, _)| s.builds())
            .filter_map(|(_, source)| frames::at(shapes, &source.path).and_then(shape::id_of))
            .collect::<Vec<_>>();
        let changed = !in_place
            || (now.timeline.paragraphs
                && was
                    .shapes
                    .iter()
                    .map(|s| was.timeline.count(s))
                    .ne(now.shapes.iter().map(|s| now.timeline.count(s))))
            || was
                .shapes
                .iter()
                .map(Shape::builds)
                .ne(now.shapes.iter().map(Shape::builds));
        crate::builds::patch(root, &was, now, &targets, changed);

        // What is around them.
        if read.slide.hidden != now.hidden {
            root.put_attr("show", now.hidden.then_some("0"));
        }
        if !is_same_background(was.background.as_ref(), now.background.as_ref(), &pictures) {
            let mut was = was.background.clone();
            if let (Some(was), Some(now)) = (&mut was, &now.background) {
                align(was, now, &pictures);
            }
            let now = now.background.as_ref();
            self.background(root, part, was.as_ref(), now, &read.layout)?;
        }
        let wanted = now.transition.and_then(|transition| transition.other);
        let like = match wanted {
            Some(other) if was.transition.and_then(|was| was.other) != wanted => {
                self.transition_like(other, root)?
            }
            _ => None,
        };
        transition::change(
            root,
            (was.transition, was.advance),
            (now.transition, now.advance),
            like,
        );
        if was.notes != now.notes {
            self.notes(part, &read.layout, &now.notes)?;
        }
        if !in_place || !moved.is_empty() {
            let mut alive = HashSet::new();
            root.walk(&mut |elem| {
                if matches!(elem.name(), "p:cNvPr" | "p14:cNvPr")
                    && let Some(id) = elem.attr("id").and_then(|id| id.trim().parse().ok())
                {
                    alive.insert(id);
                }
            });
            timing::follow(root, &alive, &moved);
            arrange::release_connectors(shape_tree(root, part)?);
        }
        self.release(part, &before, root)?;
        self.editor.put_tree(part, &tree)?;
        Ok(())
    }

    /// A transition with an effect that Kernova does not know, from a slide
    /// that has it.
    fn transition_like(
        &mut self,
        other: OtherEffect,
        there: &Elem,
    ) -> Result<Option<Elem>, PptxError> {
        let (origin, part) = match self.origins.with_transition(other) {
            Some((origin, part)) => (origin, part.to_owned()),
            None => return Ok(None),
        };
        let tree = self.origins.editor(origin).tree(&part, &[])?;
        Ok(tree
            .filter(|tree| tree.root.scope().strict() == there.scope().strict())
            .and_then(|tree| Some(transition::of(&tree.root)?.portable(there.scope()))))
    }

    /// The slide as it stands.
    fn read(
        &mut self,
        part: &str,
        root: &Elem,
        reader: &mut Reader,
    ) -> Result<SlideRead, PptxError> {
        reader.refill();
        reader
            .slide_from(self.editor, part, &root.to_xml())
            .ok_or_else(|| PptxError::Check(format!("{part}: unreadable")))
    }

    /// Where the shapes of a slide are taken from.
    fn takes(
        &mut self,
        now: &'a Slide,
        home: Home,
        read: &SlideRead,
        reader: &Reader,
    ) -> Result<Vec<Take>, PptxError> {
        let here = match home {
            Home::Own(slide) => Some((OWN, slide)),
            Home::Copy { origin, slide } => Some((origin, slide)),
            Home::New => None,
        };
        if let Some((origin, slide)) = here {
            let known = self.origins.get(origin).read.slides[slide].shapes.len();
            if known != read.sources.len() {
                return Err(PptxError::Check(format!(
                    "{}: {} != {known}",
                    self.origins.get(origin).read.slides[slide].part,
                    read.sources.len()
                )));
            }
        }
        let mut takes = Vec::with_capacity(now.shapes.len());
        for shape in &now.shapes {
            let origin = match shape.origin.source() {
                Some(source) => self.origins.find(source)?,
                None => None,
            };
            let place = origin.zip(shape.origin.id()).and_then(|(origin, id)| {
                let (slide, place) = self.origins.get(origin).shape(id)?;
                Some((origin, slide, place))
            });
            takes.push(match place {
                Some((origin, slide, place)) if here == Some((origin, slide)) => Take::Own(place),
                Some((origin, slide, place)) => Take::Other(origin, slide, place),
                None => Take::New,
            });
        }
        // Of several that were one shape, the one that still is what it was
        // stays that.
        let pictures = Pictures::new(&reader.images.data, self.now.images());
        let mut first: HashMap<usize, (usize, bool)> = HashMap::new();
        for (at, take) in takes.iter().enumerate() {
            let Take::Own(place) = *take else { continue };
            let known = first.get(&place);
            if known.is_some_and(|(_, same)| *same) {
                continue;
            }
            let same = shape::is_same(&read.slide.shapes[place], &now.shapes[at], &pictures);
            if same || known.is_none() {
                first.insert(place, (at, same));
            }
        }
        for (at, take) in takes.iter_mut().enumerate() {
            if let Take::Own(place) = *take
                && first.get(&place).is_none_or(|(first, _)| *first != at)
            {
                *take = Take::Copy(place);
            }
        }
        Ok(takes)
    }

    /// Makes shapes the placeholders they are now, by the numbers the
    /// layout of the slide has for them. Tells whether any changed.
    fn placeholders(
        &mut self,
        now: &Slide,
        takes: &[Take],
        relayout: bool,
        shapes: &mut Elem,
        read: &SlideRead,
    ) -> bool {
        let mut fixed: Vec<Option<Placeholder>> = Vec::new();
        for (at, shape) in now.shapes.iter().enumerate() {
            let was = read.slide.shapes[at].placeholder;
            let stays = matches!(takes[at], Take::Own(_)) && !relayout;
            fixed.push(
                shape
                    .placeholder
                    .filter(|_| stays && was == shape.placeholder),
            );
        }
        let mut claimed: Vec<Placeholder> = fixed.iter().flatten().copied().collect();
        let mut changed = false;
        for (at, shape) in now.shapes.iter().enumerate() {
            let was = read.slide.shapes[at].placeholder;
            let wanted = match (fixed[at], shape.placeholder) {
                (Some(_), _) => continue,
                (None, None) => None,
                (None, Some(placeholder)) => {
                    let fitting = fit(placeholder, &read.layout, &claimed);
                    claimed.push(fitting);
                    Some(fitting)
                }
            };
            let Some(elem) = frames::at_mut(shapes, &read.sources[at].path) else {
                continue;
            };
            if was != wanted {
                shape::set_placeholder(elem, wanted);
                changed = true;
            }
            if takes[at] == Take::New
                && let Some(placeholder) = wanted
            {
                undress(elem, shape, placeholder, &read.layout);
                changed = true;
            }
        }
        changed
    }

    /// Gives a slide, or the master, a background of its own, or none.
    pub(super) fn background(
        &mut self,
        root: &mut Elem,
        part: &str,
        was: Option<&Fill>,
        now: Option<&Fill>,
        layout: &LayoutInfo,
    ) -> Result<(), PptxError> {
        let Some(data) = root.child_mut("p:cSld") else {
            return Ok(());
        };
        // What it has is changed into another of its kind.
        if let (Some(was), Some(now)) = (was, now)
            && let Some(props) = data.at_mut(&["p:bg", "p:bgPr"])
        {
            let (was, now) = (Look::Fill(Some(was)), Look::Fill(Some(now)));
            let colors = layout.colors();
            return self
                .out(part)
                .change_look(props, was, now, BACKGROUND_PROPS, &colors);
        }
        data.remove("p:bg");
        let theme = self.now.theme();
        let theirs = theme.background.clone().unwrap_or_else(|| {
            let color = Color::theme(ThemeSlot::Background1);
            Fill::Solid(color.resolved(&theme.palette()))
        });
        // A layout can have one that is not the theme's.
        let now = match now {
            None if !looks_alike(&layout.background(), &theirs) => &theirs,
            None => return Ok(()),
            Some(now) => now,
        };
        let mut rels = SlideRels::from(1_000_000_000);
        let mut w = Writer::fragment();
        let colors = layout.colors();
        background_fill(&mut w, self.now, now, &mut rels, &|color| {
            colors.spell(color)
        });
        if let Some(Item::Elem(mut background)) = data.fragment(&w.finish(), "").into_iter().next()
        {
            self.out(part).settle(&mut background, &rels)?;
            data.insert_ordered(background, SLIDE_DATA);
        }
        Ok(())
    }

    /// Takes off the relationships of a slide to what it does not show any
    /// more.
    fn release(
        &mut self,
        part: &str,
        before: &HashSet<String>,
        root: &Elem,
    ) -> Result<(), PptxError> {
        let after = references(root);
        let mut gone: HashSet<String> = before.difference(&after).cloned().collect();
        if gone.is_empty() {
            return Ok(());
        }
        // A diagram's data names the relationship to its drawing.
        for rel in self.editor.relationships(part)? {
            if gone.contains(&rel.id)
                && rel.kind.ends_with("/diagramData")
                && let Some(data) = self.editor.tree(&rel.target, &[])?
            {
                gone.extend(super::copies::drawing_of(&data.root));
            }
        }
        self.editor.unrelate(part, |rel| gone.contains(&rel.id))?;
        Ok(())
    }
}

/// The relationships a slide refers to.
fn references(root: &Elem) -> HashSet<String> {
    super::copies::ids(root).into_iter().collect()
}

fn shape_tree<'e>(root: &'e mut Elem, part: &str) -> Result<&'e mut Elem, PptxError> {
    root.at_mut(&["p:cSld", "p:spTree"])
        .ok_or_else(|| missing(&format!("{part}: p:spTree")))
}

/// The numbers of the groups around a shape.
fn groups_around(shapes: &Elem, path: &[usize]) -> Vec<u32> {
    (1..path.len())
        .filter_map(|end| frames::at(shapes, &path[..end]))
        .filter(|elem| elem.is("p:grpSp"))
        .filter_map(shape::id_of)
        .collect()
}

/// A slide that was read, put in the form the slides of a presentation are
/// in.
fn normal(read: &SlideRead, reader: &Reader) -> Slide {
    let mut builder = Presentation::builder();
    builder.slide_size = reader.size;
    builder.images = reader.images.data.clone();
    builder.slides.push(read.slide.clone());
    let mut slide = read.slide.clone();
    if let Some(built) = builder.build().slides().first()
        && built.shapes.len() == slide.shapes.len()
    {
        slide = built.clone();
    }
    slide
}

/// Whether a placeholder can hold what another can.
fn is_content(kind: PlaceholderKind) -> bool {
    use PlaceholderKind::*;
    matches!(
        kind,
        Body | Object | Picture | Table | Chart | Diagram | Media | ClipArt | Subtitle
    )
}

/// The placeholder of a layout that one of a slide takes after: the same
/// one if there is, or else the next of its kind, or that can hold the
/// same.
fn fit(wanted: Placeholder, layout: &LayoutInfo, claimed: &[Placeholder]) -> Placeholder {
    let is_free = |index: u32, kind: PlaceholderKind| {
        !claimed
            .iter()
            .any(|known| known.index == index && (index != 0 || known.kind == kind))
    };
    let same_kind =
        |kind: PlaceholderKind| kind == wanted.kind || (kind.is_title() && wanted.kind.is_title());
    let free = || {
        layout
            .placeholders
            .iter()
            .filter(|known| is_free(known.index, known.kind))
    };
    let found = free()
        .find(|known| known.index == wanted.index && same_kind(known.kind))
        .or_else(|| free().find(|known| same_kind(known.kind)))
        .or_else(|| free().find(|known| is_content(known.kind) && is_content(wanted.kind)));
    match found {
        Some(known) => Placeholder {
            // A picture stays one in a place for anything.
            kind: known.kind,
            index: known.index,
        },
        None => wanted,
    }
}

/// Leaves out of a new placeholder what its layout says as well.
fn undress(elem: &mut Elem, shape: &Shape, placeholder: Placeholder, layout: &LayoutInfo) {
    let Some(props) = elem.child_mut("p:spPr") else {
        return;
    };
    if layout.inherited_frame(placeholder.kind, placeholder.index) == Some(shape.frame) {
        props.remove("a:xfrm");
    }
    if let ShapeKind::Geometry(geometry) = &shape.kind {
        if geometry.preset == "rect" && geometry.adjustments.is_empty() && geometry.custom.is_none()
        {
            props.remove("a:prstGeom");
        }
        if geometry.fill.is_none() {
            props.remove("a:noFill");
        }
    }
}
