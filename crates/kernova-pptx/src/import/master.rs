//! Slide masters and layouts: what a slide's placeholders inherit, and the
//! theme its colours come from.

use super::shapes::xfrm_frame;
use super::styles::{Levels, MasterStyles, StyleLevel, levels, stack};
use super::theme::{ColorContext, ColorMap, Deck, Theme};
use super::{Kept, Tools, backgrounds, read_xml, relationships};
use crate::package::{Relationships, rel_type};
use crate::vocab::placeholder_kind;
use crate::xml::Element;
use kernova_slides::{Background, Frame, Layout, PlaceholderKind, SlideSize};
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
    pub background: Option<Background>,
    pub styles: MasterStyles,
    /// The style of text outside placeholders, where the presentation sets
    /// one.
    pub default_text: Option<Box<Levels>>,
    /// The presentation's theme: that of the first master.
    pub deck: Option<Rc<Deck>>,
}

/// A slide layout, with the master it belongs to.
#[derive(Debug, Default)]
pub(crate) struct LayoutInfo {
    pub master: Rc<Master>,
    pub layout: Layout,
    pub placeholders: Vec<PlaceholderInfo>,
    pub background: Option<Background>,
}

impl LayoutInfo {
    pub fn colors(&self) -> ColorContext<'_> {
        ColorContext {
            theme: &self.master.theme,
            map: &self.master.color_map,
            placeholder: None,
            deck: self.master.deck.as_deref(),
        }
    }

    /// The background a slide without its own shows: the layout's, or the
    /// master's, or else the plain one.
    pub fn background(&self) -> Background {
        let own = self.background.as_ref().or(self.master.background.as_ref());
        own.cloned()
            .unwrap_or(Background::Solid(self.colors().background()))
    }

    /// The style text outside placeholders has at a level.
    pub fn default_text(&self, level: usize) -> Option<&StyleLevel> {
        let levels = self.master.default_text.as_deref()?;
        levels.get(level)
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
    /// Kernova's own layouts, as export writes them for this slide size
    /// and the presentation's theme.
    ours: HashMap<Layout, Rc<LayoutInfo>>,
    size: SlideSize,
    /// The first master, whose theme is the presentation's.
    first: Rc<Master>,
    /// The presentation's theme, once it is known.
    deck: Option<Rc<Deck>>,
    /// The presentation's `p:defaultTextStyle`.
    default_text: Option<Element>,
}

impl Masters {
    /// For a presentation with this first master and default text style.
    pub fn new(
        size: SlideSize,
        first: Option<&str>,
        default_text: Option<Element>,
        tools: &mut Tools<'_>,
    ) -> Self {
        let mut masters = Masters {
            layouts: HashMap::new(),
            masters: HashMap::new(),
            fallback: Rc::new(LayoutInfo::default()),
            ours: HashMap::new(),
            size,
            first: Rc::new(Master::default()),
            deck: None,
            default_text,
        };
        if let Some(first) = first {
            masters.first = masters.master(first, None, tools);
        }
        masters.deck = Some(Rc::new(Deck::from(&masters.theme())));
        masters
    }

    /// The presentation's theme: that of its first master.
    pub fn theme(&self) -> kernova_slides::Theme {
        let master = &self.first;
        master
            .theme
            .for_deck(&master.color_map, master.background.clone())
    }

    /// The layout part, read if it was not yet; a default for a slide
    /// without a layout or with one that cannot be read.
    ///
    /// `colors` is the colour map of a slide with one of its own.
    pub fn layout(
        &mut self,
        part: Option<&str>,
        colors: Option<&Element>,
        tools: &mut Tools<'_>,
    ) -> Rc<LayoutInfo> {
        let Some(part) = part else {
            return self.fallback.clone();
        };
        let key = map_key(part, colors);
        if let Some(layout) = self.layouts.get(&key) {
            return layout.clone();
        }
        let layout = match read_xml(tools.parts, part, tools.budget) {
            Ok(Some(root)) if root.is("p:sldLayout") => {
                let rels = relationships(tools.parts, part, tools.budget);
                let colors = colors.or_else(|| color_override(&root));
                let master = rels
                    .part_of_type(rel_type::SLIDE_MASTER)
                    .map(str::to_owned)
                    .map(|master| self.master(&master, colors, tools))
                    .unwrap_or_default();
                Rc::new(layout_from(&root, master, &rels, tools))
            }
            _ => self.fallback.clone(),
        };
        self.layouts.insert(key, layout.clone());
        layout
    }

    /// Kernova's own layout of a kind, as export writes it.
    pub fn ours(&mut self, layout: Layout) -> Rc<LayoutInfo> {
        if let Some(ours) = self.ours.get(&layout) {
            return ours.clone();
        }
        let parse = |xml: String| crate::xml::parse(xml.as_bytes()).ok();
        use crate::export::template::{default_text_part, slide_layout, slide_master};
        let color_map = ColorMap::plain(self.first.color_map.is_dark());
        let colors = ColorContext {
            theme: &self.first.theme,
            map: &color_map,
            placeholder: None,
            deck: self.deck.as_deref(),
        };
        let master = parse(slide_master(
            self.size,
            &kernova_slides::Theme::default(),
            None,
        ));
        let master = master.map_or_else(Master::default, |root| Master {
            placeholders: placeholders(&root, colors).0,
            styles: MasterStyles::parse(&root, colors),
            default_text: parse(default_text_part()).map(|list| Box::new(levels(&list, colors))),
            background: None,
            theme: colors.theme.clone(),
            color_map: color_map.clone(),
            deck: self.deck.clone(),
        });
        let placeholders = parse(slide_layout(layout, self.size))
            .map(|root| placeholders(&root, colors).0)
            .unwrap_or_default();
        let ours = Rc::new(LayoutInfo {
            master: Rc::new(master),
            layout,
            placeholders,
            background: None,
        });
        self.ours.insert(layout, ours.clone());
        ours
    }

    fn master(
        &mut self,
        part: &str,
        colors: Option<&Element>,
        tools: &mut Tools<'_>,
    ) -> Rc<Master> {
        let key = map_key(part, colors);
        if let Some(master) = self.masters.get(&key) {
            return master.clone();
        }
        let master = match read_xml(tools.parts, part, tools.budget) {
            Ok(Some(root)) if root.is("p:sldMaster") => {
                let rels = relationships(tools.parts, part, tools.budget);
                let theme = rels
                    .part_of_type(rel_type::THEME)
                    .map(str::to_owned)
                    .and_then(|part| {
                        let root = read_xml(tools.parts, &part, tools.budget).ok().flatten()?;
                        let mut theme = Theme::parse(&root);
                        theme.rels = relationships(tools.parts, &part, tools.budget);
                        Some(theme)
                    })
                    .unwrap_or_default();
                let map = colors.or_else(|| root.child("p:clrMap"));
                let map = map.map(ColorMap::parse).unwrap_or_default();
                self.master_from(&root, theme, map, &rels, tools)
            }
            _ => Master::default(),
        };
        let master = Rc::new(master);
        self.masters.insert(key, master.clone());
        master
    }

    /// A master from its `p:sldMaster` and its theme.
    fn master_from(
        &self,
        root: &Element,
        theme: Theme,
        color_map: ColorMap,
        rels: &Relationships,
        tools: &mut Tools<'_>,
    ) -> Master {
        // The first one read is the first one there is.
        let deck = self
            .deck
            .clone()
            .unwrap_or_else(|| Rc::new(Deck::from(&theme.for_deck(&color_map, None))));
        let colors = ColorContext {
            theme: &theme,
            map: &color_map,
            placeholder: None,
            deck: Some(&deck),
        };
        let (placeholders, art) = placeholders(root, colors);
        if art {
            tools.warnings.keep(Kept::MasterArt, 1);
        }
        let background = backgrounds::own(root, &colors, rels, tools);
        let styles = MasterStyles::parse(root, colors);
        let default_text = self
            .default_text
            .as_ref()
            .map(|list| Box::new(levels(list, colors)));
        Master {
            placeholders,
            background,
            styles,
            default_text,
            theme,
            color_map,
            deck: Some(deck),
        }
    }
}

/// What a part read with a colour map of a slide's own is remembered by.
fn map_key(part: &str, colors: Option<&Element>) -> String {
    let mut key = part.to_ascii_lowercase();
    for (name, value) in colors.into_iter().flat_map(|colors| &colors.attrs) {
        key.push_str(&format!("|{name}={value}"));
    }
    key
}

/// The colour map a slide or layout has in place of its master's.
pub(crate) fn color_override(root: &Element) -> Option<&Element> {
    root.child("p:clrMapOvr")?.child("a:overrideClrMapping")
}

/// A layout from its `p:sldLayout` and its master.
fn layout_from(
    root: &Element,
    master: Rc<Master>,
    rels: &Relationships,
    tools: &mut Tools<'_>,
) -> LayoutInfo {
    let colors = ColorContext {
        theme: &master.theme,
        map: &master.color_map,
        placeholder: None,
        deck: master.deck.as_deref(),
    };
    let (placeholders, art) = placeholders(root, colors);
    if art {
        tools.warnings.keep(Kept::MasterArt, 1);
    }
    let background = backgrounds::own(root, &colors, rels, tools);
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

/// The kind of a slide layout.
pub(crate) fn kind_of(root: &Element) -> Layout {
    let map = ColorMap::default();
    let colors = ColorContext {
        theme: &Theme::default(),
        map: &map,
        placeholder: None,
        deck: None,
    };
    layout_kind(root.attr("type"), &placeholders(root, colors).0)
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
