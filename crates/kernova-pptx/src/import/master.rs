//! Slide masters and layouts: what a slide's placeholders inherit, and the
//! theme its colours come from.

use super::shapes::xfrm_frame;
use super::styles::{Levels, MasterStyles, StyleLevel, levels, stack};
use super::theme::{ColorContext, ColorMap, Theme};
use super::{Budget, Warning, Warnings, read_xml, relationships};
use crate::package::{Package, rel_type};
use crate::vocab::placeholder_kind;
use crate::xml::Element;
use kernova_slides::{Color, Frame, Layout, PlaceholderKind, SlideSize};
use std::collections::HashMap;
use std::rc::Rc;

/// A placeholder on a layout or master, as far as slides inherit from it.
#[derive(Clone, Debug)]
pub(crate) struct PlaceholderInfo {
    pub kind: PlaceholderKind,
    pub index: u32,
    pub frame: Option<Frame>,
    /// The text style its `a:lstStyle` puts over the master's.
    pub levels: Option<Box<Levels>>,
}

/// A slide master.
#[derive(Debug, Default)]
pub(crate) struct Master {
    pub theme: Theme,
    pub color_map: ColorMap,
    pub placeholders: Vec<PlaceholderInfo>,
    pub background: Option<Color>,
    pub styles: MasterStyles,
}

/// A slide layout, with the master it belongs to.
#[derive(Debug, Default)]
pub(crate) struct LayoutInfo {
    pub master: Rc<Master>,
    pub layout: Layout,
    pub placeholders: Vec<PlaceholderInfo>,
    pub background: Option<Color>,
}

impl LayoutInfo {
    pub fn colors(&self) -> ColorContext<'_> {
        ColorContext {
            theme: &self.master.theme,
            map: &self.master.color_map,
            placeholder: None,
        }
    }

    /// The background a slide without its own shows: the layout's, or the
    /// master's, when it is a solid fill.
    pub fn background(&self) -> Option<Color> {
        self.background.or(self.master.background)
    }

    /// The layout's placeholder a slide's placeholder takes after: the one
    /// with its index, or else the first of its kind.
    fn on_layout(&self, kind: PlaceholderKind, index: u32) -> Option<&PlaceholderInfo> {
        let same_index = (index != 0)
            .then(|| self.placeholders.iter().find(|p| p.index == index))
            .flatten();
        same_index.or_else(|| self.placeholders.iter().find(|p| same_kind(p.kind, kind)))
    }

    /// The master's placeholder a placeholder of `kind` takes after.
    fn on_master(&self, kind: PlaceholderKind) -> Option<&PlaceholderInfo> {
        self.master
            .placeholders
            .iter()
            .find(|p| master_kind(p.kind) == master_kind(kind))
    }

    /// The frame a slide's placeholder without one of its own takes: that of
    /// the layout's matching placeholder, or else the master's.
    pub fn inherited_frame(&self, kind: PlaceholderKind, index: u32) -> Option<Frame> {
        let on_layout = self.on_layout(kind, index);
        if let Some(frame) = on_layout.and_then(|p| p.frame) {
            return Some(frame);
        }
        // A layout's placeholder without a frame takes the master's, matched
        // by kind alone.
        let kind = on_layout.map_or(kind, |p| p.kind);
        self.on_master(kind).and_then(|p| p.frame)
    }

    /// The text style a slide's placeholder has at a level: the master's
    /// style for its kind, under the master's placeholder's, under the
    /// layout's.
    pub fn text_style(&self, kind: PlaceholderKind, index: u32, level: usize) -> StyleLevel {
        let on_layout = self.on_layout(kind, index);
        let kind = on_layout.map_or(kind, |p| p.kind);
        let on_master = self.on_master(kind);
        stack(
            &[
                Some(self.master.styles.for_kind(kind)),
                on_master.and_then(|p| p.levels.as_deref()),
                on_layout.and_then(|p| p.levels.as_deref()),
            ],
            level,
        )
    }
}

/// Whether a slide's placeholder of kind `a` matches a layout's of kind
/// `b`: titles match titles of either kind.
fn same_kind(a: PlaceholderKind, b: PlaceholderKind) -> bool {
    a == b || (a.is_title() && b.is_title())
}

/// The kind of master placeholder each kind inherits from: masters have a
/// title, a body, and the date, footer and slide number.
fn master_kind(kind: PlaceholderKind) -> PlaceholderKind {
    use PlaceholderKind::*;
    match kind {
        Title | CenterTitle => Title,
        Date | Footer | SlideNumber | Header | SlideImage => kind,
        _ => Body,
    }
}

/// Reads the layouts and masters slides use, each once.
pub(crate) struct Masters {
    layouts: HashMap<String, Rc<LayoutInfo>>,
    masters: HashMap<String, Rc<Master>>,
    fallback: Rc<LayoutInfo>,
    /// Kernova's own layouts, as export writes them for this slide size.
    ours: HashMap<Layout, Rc<LayoutInfo>>,
    size: SlideSize,
}

impl Masters {
    pub fn new(size: SlideSize) -> Self {
        Masters {
            layouts: HashMap::new(),
            masters: HashMap::new(),
            fallback: Rc::new(LayoutInfo::default()),
            ours: HashMap::new(),
            size,
        }
    }

    /// The layout part, read if it was not yet; a default for a slide
    /// without a layout or with one that cannot be read.
    pub fn layout(
        &mut self,
        package: &mut Package<'_>,
        part: Option<&str>,
        budget: &mut Budget,
        warnings: &mut Warnings,
    ) -> Rc<LayoutInfo> {
        let Some(part) = part else {
            return self.fallback.clone();
        };
        if let Some(layout) = self.layouts.get(part) {
            return layout.clone();
        }
        let layout = match read_xml(package, part, budget) {
            Ok(Some(root)) if root.is("p:sldLayout") => {
                let rels = relationships(package, part, budget);
                let master = rels
                    .part_of_type(rel_type::SLIDE_MASTER)
                    .map(str::to_owned)
                    .map(|master| self.master(package, &master, budget, warnings))
                    .unwrap_or_default();
                Rc::new(layout_from(&root, master, warnings))
            }
            _ => self.fallback.clone(),
        };
        self.layouts.insert(part.to_owned(), layout.clone());
        layout
    }

    /// Kernova's own layout of a kind, as export writes it.
    pub fn ours(&mut self, layout: Layout) -> Rc<LayoutInfo> {
        if let Some(ours) = self.ours.get(&layout) {
            return ours.clone();
        }
        let parse = |xml: String| crate::xml::parse(xml.as_bytes()).ok();
        use crate::export::template::{slide_layout, slide_master, theme};
        let mut warnings = Warnings::default();
        let theme = parse(theme("Kernova"))
            .map(|root| Theme::parse(&root))
            .unwrap_or_default();
        let master = parse(slide_master(self.size))
            .map(|root| master_from(&root, theme, &mut warnings))
            .unwrap_or_default();
        let ours = parse(slide_layout(layout, self.size))
            .map(|root| layout_from(&root, Rc::new(master), &mut warnings))
            .unwrap_or_default();
        let ours = Rc::new(ours);
        self.ours.insert(layout, ours.clone());
        ours
    }

    fn master(
        &mut self,
        package: &mut Package<'_>,
        part: &str,
        budget: &mut Budget,
        warnings: &mut Warnings,
    ) -> Rc<Master> {
        if let Some(master) = self.masters.get(part) {
            return master.clone();
        }
        let master = match read_xml(package, part, budget) {
            Ok(Some(root)) if root.is("p:sldMaster") => {
                let rels = relationships(package, part, budget);
                let theme = rels
                    .part_of_type(rel_type::THEME)
                    .map(str::to_owned)
                    .and_then(|theme| read_xml(package, &theme, budget).ok().flatten())
                    .map(|root| Theme::parse(&root))
                    .unwrap_or_default();
                master_from(&root, theme, warnings)
            }
            _ => Master::default(),
        };
        let master = Rc::new(master);
        self.masters.insert(part.to_owned(), master.clone());
        master
    }
}

/// A master from its `p:sldMaster` and its theme.
fn master_from(root: &Element, theme: Theme, warnings: &mut Warnings) -> Master {
    let color_map = root
        .child("p:clrMap")
        .map(ColorMap::parse)
        .unwrap_or_default();
    let colors = ColorContext {
        theme: &theme,
        map: &color_map,
        placeholder: None,
    };
    let (placeholders, art) = placeholders(root, colors);
    if art {
        warnings.add(Warning::MasterArt);
    }
    let background = background(root, &colors, warnings);
    let styles = MasterStyles::parse(root, colors);
    Master {
        theme,
        color_map,
        placeholders,
        background,
        styles,
    }
}

/// A layout from its `p:sldLayout` and its master.
fn layout_from(root: &Element, master: Rc<Master>, warnings: &mut Warnings) -> LayoutInfo {
    let colors = ColorContext {
        theme: &master.theme,
        map: &master.color_map,
        placeholder: None,
    };
    let (placeholders, art) = placeholders(root, colors);
    if art {
        warnings.add(Warning::MasterArt);
    }
    let background = background(root, &colors, warnings);
    let layout = layout_kind(root.attr("type"), &placeholders);
    LayoutInfo {
        master,
        layout,
        placeholders,
        background,
    }
}

/// The placeholders of a layout or master, and whether it shows anything
/// else, such as a logo.
fn placeholders(root: &Element, colors: ColorContext<'_>) -> (Vec<PlaceholderInfo>, bool) {
    let mut list = Vec::new();
    let mut art = false;
    let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) else {
        return (list, art);
    };
    for shape in tree.elements() {
        let (nv, props) = match shape.name.as_str() {
            "p:sp" => (shape.child("p:nvSpPr"), shape.child("p:spPr")),
            "p:pic" => (shape.child("p:nvPicPr"), shape.child("p:spPr")),
            "p:graphicFrame" => (shape.child("p:nvGraphicFramePr"), None),
            "p:cxnSp" | "p:grpSp" | "mc:AlternateContent" => {
                art = true;
                continue;
            }
            _ => continue,
        };
        let ph = nv
            .and_then(|nv| nv.child("p:nvPr"))
            .and_then(|nv| nv.child("p:ph"));
        let Some(ph) = ph else {
            art = true;
            continue;
        };
        let frame = props
            .and_then(|props| props.child("a:xfrm"))
            .or_else(|| shape.child("p:xfrm"))
            .and_then(xfrm_frame)
            .map(|raw| raw.to_frame());
        let levels = shape
            .child("p:txBody")
            .and_then(|body| body.child("a:lstStyle"))
            .map(|list| Box::new(levels(list, colors)));
        list.push(PlaceholderInfo {
            kind: placeholder_kind(ph.attr("type")),
            index: ph
                .attr("idx")
                .and_then(|idx| idx.trim().parse().ok())
                .unwrap_or(0),
            frame,
            levels,
        });
    }
    (list, art)
}

/// A solid background (`p:bg/p:bgPr/a:solidFill`); a reference to the
/// theme's background styles counts as none. Gradients give their first
/// colour; pictures and patterns are dropped with a warning.
pub(crate) fn background(
    root: &Element,
    colors: &ColorContext<'_>,
    warnings: &mut Warnings,
) -> Option<Color> {
    let bg = root.child("p:cSld")?.child("p:bg")?;
    let props = bg.child("p:bgPr")?;
    for fill in props.elements() {
        match fill.name.as_str() {
            "a:solidFill" => return colors.resolve_in(fill),
            "a:gradFill" => {
                warnings.add(Warning::Backgrounds);
                return super::text::first_gradient_color(colors, fill);
            }
            "a:blipFill" | "a:pattFill" => {
                warnings.add(Warning::Backgrounds);
                return None;
            }
            _ => {}
        }
    }
    None
}

/// The layout a `p:sldLayout`'s `type` names, or one guessed from its
/// placeholders.
fn layout_kind(kind: Option<&str>, placeholders: &[PlaceholderInfo]) -> Layout {
    match kind {
        Some("title") => return Layout::Title,
        Some("secHead") => return Layout::SectionHeader,
        Some("twoObj" | "twoTxTwoObj" | "twoColTx" | "twoObjAndTx" | "txAndTwoObj") => {
            return Layout::TwoContent;
        }
        Some("titleOnly") => return Layout::TitleOnly,
        Some("blank") => return Layout::Blank,
        Some("obj" | "tx" | "txAndObj" | "objTx" | "picTx" | "vertTx" | "tbl" | "chart") => {
            return Layout::TitleAndContent;
        }
        _ => {}
    }
    use PlaceholderKind::*;
    let content = placeholders
        .iter()
        .filter(|p| !matches!(p.kind, Title | CenterTitle | Date | Footer | SlideNumber))
        .count();
    let center = placeholders.iter().any(|p| p.kind == CenterTitle);
    let title = placeholders.iter().any(|p| p.kind == Title);
    match (center, title, content) {
        (true, _, _) => Layout::Title,
        (_, true, 0) => Layout::TitleOnly,
        (_, true, 1) => Layout::TitleAndContent,
        (_, true, _) => Layout::TwoContent,
        (_, false, 0) => Layout::Blank,
        _ => Layout::TitleAndContent,
    }
}
