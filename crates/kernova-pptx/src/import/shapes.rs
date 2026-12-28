//! Reading a slide's shape tree (`p:spTree`) into shapes: `p:sp`,
//! `p:cxnSp`, `p:pic`, tables in `p:graphicFrame`, and groups, which are
//! flattened into the shapes they hold. What Kernova has no shape for gets
//! a [card](kernova_ooxml::cards).

use super::images::Images;
use super::looks::{Looks, cell_font_color, font_color};
use super::master::LayoutInfo;
use super::styles::{Levels, levels};
use super::text::TextContext;
use super::theme::ColorContext;
use super::{Budget, Kept, Tools, Warning, Warnings};
use crate::package::{Parts, Relationships};
use crate::units::{coordinate, emu, is_true, length, parse_number, percentage};
use crate::vocab::{URI_CHART, URI_CHARTEX, URI_DIAGRAM, URI_TABLE, placeholder_kind};
use crate::xml::Element;
use kernova_ooxml::cards::Card;
use kernova_slides::{
    Adjustment, Crop, Fill, Frame, Geometry, MAX_ADJUSTMENTS, MAX_TABLE_SIZE, Picture, PictureMode,
    Placeholder, Shape, ShapeId, ShapeKind, Table, TableCell, TableRow, TextBody, is_guid,
    is_preset_geometry,
};

/// The most shapes read from one slide; a file with more is hostile or
/// broken.
const MAX_SHAPES: usize = 10_000;

/// A frame in floating point, while group transforms are applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RawFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl RawFrame {
    pub fn to_frame(self) -> Frame {
        let mut frame = Frame {
            x: emu(self.x),
            y: emu(self.y),
            width: emu(self.width).max(0),
            height: emu(self.height).max(0),
            rotation: if self.rotation.is_finite() {
                // Keep the 1/60000 of a degree PPTX holds.
                (self.rotation * 60_000.0).round() / 60_000.0
            } else {
                0.0
            },
            flip_h: self.flip_h,
            flip_v: self.flip_v,
        };
        frame.normalize();
        frame
    }
}

/// The frame an `a:xfrm` or `p:xfrm` gives, or `None` when it has neither
/// an offset nor an extent.
pub(crate) fn xfrm_frame(xfrm: &Element) -> Option<RawFrame> {
    let off = xfrm.child("a:off");
    let ext = xfrm.child("a:ext");
    if off.is_none() && ext.is_none() {
        return None;
    }
    let get = |element: Option<&Element>, name: &str, read: fn(&str) -> Option<f64>| {
        element
            .and_then(|e| e.attr(name))
            .and_then(read)
            .unwrap_or(0.0)
    };
    Some(RawFrame {
        x: get(off, "x", coordinate),
        y: get(off, "y", coordinate),
        width: get(ext, "cx", length),
        height: get(ext, "cy", length),
        rotation: xfrm
            .attr("rot")
            .and_then(parse_number)
            .map_or(0.0, |rot| (rot / 60_000.0).rem_euclid(360.0)),
        flip_h: xfrm.attr("flipH").is_some_and(is_true),
        flip_v: xfrm.attr("flipV").is_some_and(is_true),
    })
}

/// A group's transform from its children's coordinates to its parent's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GroupTransform {
    frame: RawFrame,
    child_x: f64,
    child_y: f64,
    child_width: f64,
    child_height: f64,
}

impl GroupTransform {
    pub fn parse(xfrm: &Element) -> Option<GroupTransform> {
        let frame = xfrm_frame(xfrm)?;
        let off = xfrm.child("a:chOff");
        let ext = xfrm.child("a:chExt");
        let get = |element: Option<&Element>, name: &str, read: fn(&str) -> Option<f64>| {
            element.and_then(|e| e.attr(name)).and_then(read)
        };
        Some(GroupTransform {
            frame,
            child_x: get(off, "x", coordinate).unwrap_or(frame.x),
            child_y: get(off, "y", coordinate).unwrap_or(frame.y),
            child_width: get(ext, "cx", length).unwrap_or(frame.width),
            child_height: get(ext, "cy", length).unwrap_or(frame.height),
        })
    }

    /// Maps a frame in the group's child coordinates to its parent's: the
    /// child space is scaled onto the group's frame, then mirrored and
    /// turned with the group. A child turned by other than a quarter turn
    /// in a group scaled unevenly would be skewed, which a frame cannot
    /// show; it keeps its own proportions instead.
    pub fn apply(&self, child: RawFrame) -> RawFrame {
        let g = &self.frame;
        let scale = |outer: f64, inner: f64| if inner > 0.0 { outer / inner } else { 1.0 };
        let sx = scale(g.width, self.child_width);
        let sy = scale(g.height, self.child_height);
        // A child turned a quarter has its width along the group's height.
        let quarter = (child.rotation.rem_euclid(180.0) - 90.0).abs() < 45.0;
        let (sw, sh) = if quarter { (sy, sx) } else { (sx, sy) };
        let mut cx = g.x + (child.x + child.width / 2.0 - self.child_x) * sx;
        let mut cy = g.y + (child.y + child.height / 2.0 - self.child_y) * sy;
        let (width, height) = (child.width * sw, child.height * sh);
        let (gx, gy) = (g.x + g.width / 2.0, g.y + g.height / 2.0);
        let mut rotation = child.rotation;
        let (mut flip_h, mut flip_v) = (child.flip_h, child.flip_v);
        if g.flip_h {
            cx = 2.0 * gx - cx;
            rotation = -rotation;
            flip_h = !flip_h;
        }
        if g.flip_v {
            cy = 2.0 * gy - cy;
            rotation = -rotation;
            flip_v = !flip_v;
        }
        if g.rotation != 0.0 {
            let (sin, cos) = g.rotation.to_radians().sin_cos();
            let (dx, dy) = (cx - gx, cy - gy);
            cx = gx + dx * cos - dy * sin;
            cy = gy + dx * sin + dy * cos;
            rotation += g.rotation;
        }
        let finite = |v: f64, or: f64| if v.is_finite() { v } else { or };
        RawFrame {
            x: finite(cx - width / 2.0, 0.0),
            y: finite(cy - height / 2.0, 0.0),
            width: finite(width, 0.0),
            height: finite(height, 0.0),
            rotation: finite(rotation, 0.0).rem_euclid(360.0),
            flip_h,
            flip_v,
        }
    }

    /// Maps a frame in the group's parent's coordinates to those of its
    /// children: what [`GroupTransform::apply`] makes this frame of.
    pub fn undo(&self, frame: RawFrame) -> RawFrame {
        let g = &self.frame;
        let scale = |outer: f64, inner: f64| {
            if inner > 0.0 && outer > 0.0 {
                outer / inner
            } else {
                1.0
            }
        };
        let sx = scale(g.width, self.child_width);
        let sy = scale(g.height, self.child_height);
        let (gx, gy) = (g.x + g.width / 2.0, g.y + g.height / 2.0);
        let mut cx = frame.x + frame.width / 2.0;
        let mut cy = frame.y + frame.height / 2.0;
        let mut rotation = frame.rotation;
        let (mut flip_h, mut flip_v) = (frame.flip_h, frame.flip_v);
        if g.rotation != 0.0 {
            let (sin, cos) = (-g.rotation).to_radians().sin_cos();
            let (dx, dy) = (cx - gx, cy - gy);
            cx = gx + dx * cos - dy * sin;
            cy = gy + dx * sin + dy * cos;
            rotation -= g.rotation;
        }
        if g.flip_v {
            cy = 2.0 * gy - cy;
            rotation = -rotation;
            flip_v = !flip_v;
        }
        if g.flip_h {
            cx = 2.0 * gx - cx;
            rotation = -rotation;
            flip_h = !flip_h;
        }
        let quarter = (rotation.rem_euclid(180.0) - 90.0).abs() < 45.0;
        let (sw, sh) = if quarter { (sy, sx) } else { (sx, sy) };
        let (width, height) = (frame.width / sw, frame.height / sh);
        RawFrame {
            x: self.child_x + (cx - g.x) / sx - width / 2.0,
            y: self.child_y + (cy - g.y) / sy - height / 2.0,
            width,
            height,
            rotation: rotation.rem_euclid(360.0),
            flip_h,
            flip_v,
        }
    }
}

/// Where a shape was read from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShapeSource {
    /// Its element in the shape tree: which child element of the tree, then
    /// which of that one's, and so on, as groups and alternatives hold it.
    pub path: Vec<usize>,
    /// The shape is only a card for what the file has there.
    pub card: bool,
    /// The text style the shape sets for itself (`a:lstStyle`).
    pub levels: Option<Box<Levels>>,
}

/// Reads the shapes of one slide.
pub(crate) struct ShapeReader<'s> {
    pub package: &'s mut dyn Parts,
    pub rels: &'s Relationships,
    pub layout: &'s LayoutInfo,
    pub images: &'s mut Images,
    pub budget: &'s mut Budget,
    pub warnings: &'s mut Warnings,
    pub shapes: Vec<Shape>,
    /// Where each of `shapes` is.
    pub sources: Vec<ShapeSource>,
    path: Vec<usize>,
    /// The groups around the shapes being read, outermost first.
    groups: Vec<GroupTransform>,
    /// The fill of the innermost group, for `a:grpFill`.
    group_fill: Vec<Fill>,
}

impl<'s> ShapeReader<'s> {
    pub fn new(rels: &'s Relationships, layout: &'s LayoutInfo, tools: &'s mut Tools<'_>) -> Self {
        ShapeReader {
            package: &mut *tools.parts,
            rels,
            layout,
            images: &mut *tools.images,
            budget: &mut *tools.budget,
            warnings: &mut *tools.warnings,
            shapes: Vec::new(),
            sources: Vec::new(),
            path: Vec::new(),
            groups: Vec::new(),
            group_fill: Vec::new(),
        }
    }

    fn colors(&self) -> ColorContext<'s> {
        self.layout.colors()
    }

    /// Reads the shapes in a shape tree or group, in order.
    pub fn read_tree(&mut self, tree: &Element) {
        for (index, child) in tree.elements().enumerate() {
            if self.shapes.len() >= MAX_SHAPES {
                self.warnings.add(Warning::TooManyShapes);
                return;
            }
            self.path.push(index);
            self.read_shape(child);
            self.path.pop();
        }
    }

    fn read_shape(&mut self, element: &Element) {
        if is_hidden(element) {
            self.warnings.keep(Kept::Hidden, 1);
            return;
        }
        let before = self.shapes.len();
        match element.name.as_str() {
            "p:sp" => self.geometry(element, false),
            "p:cxnSp" => self.geometry(element, true),
            "p:pic" => self.picture(element),
            "p:grpSp" => self.group(element),
            "p:graphicFrame" => self.graphic_frame(element),
            "mc:AlternateContent" => {
                let formula = element
                    .children_named("mc:Choice")
                    .any(|choice| holds(choice, "a14:m"));
                self.warnings.keep(Kept::Formulas, formula.into());
                if let Some((index, chosen)) = alternative(element) {
                    self.path.push(index);
                    self.read_tree(chosen);
                    self.path.pop();
                }
            }
            "p:contentPart" => {
                let nv = element.child("p14:nvContentPartPr");
                let name = nv
                    .and_then(|nv| nv.child("p14:cNvPr"))
                    .and_then(|c| c.attr("name"))
                    .unwrap_or_default()
                    .to_owned();
                let frame = self.frame(element.child("p14:xfrm")).unwrap_or_default();
                self.warnings.keep(Kept::Ink, 1);
                self.card(Card::Ink, name, None, frame);
            }
            _ => {}
        }
        if self.shapes.len() == before + 1
            && let Some(nv) = element.elements().find(|e| e.child("p:cNvPr").is_some())
        {
            let s = &mut self.shapes[before];
            if let Some(id) = nv
                .child("p:cNvPr")
                .and_then(|n| n.attr("id"))
                .and_then(|s| s.parse::<u32>().ok())
            {
                s.id = ShapeId(u64::from(id));
            }
            if let Some(c) = nv.child("p:cNvCxnSpPr") {
                let end = |key| c.child(key)?.attr("id")?.parse().ok().map(ShapeId);
                // Only take ownership of our two supported midpoint sites.
                if let (Some(from), Some(to)) = (end("a:stCxn"), end("a:endCxn"))
                    && from != to
                    && c.child("a:stCxn")
                        .and_then(|e| e.attr("idx"))
                        .is_some_and(|i| matches!(i, "1" | "3"))
                    && c.child("a:endCxn")
                        .and_then(|e| e.attr("idx"))
                        .is_some_and(|i| matches!(i, "1" | "3"))
                {
                    s.binding = Some(kernova_slides::Binding::Connector { from, to });
                }
            }
            if let Some(props) = nv.child("p:nvPr")
                && matches!(s.kind, ShapeKind::Picture(_))
            {
                let link = props
                    .child("a:videoFile")
                    .or_else(|| props.child("a:audioFile"))
                    .and_then(|e| e.attr("r:link"))
                    .or_else(|| props.child("a:wavAudioFile")?.attr("r:embed"))
                    .or_else(|| {
                        props
                            .child("p:extLst")?
                            .elements()
                            .find_map(|e| e.child("p14:media")?.attr("r:embed"))
                    });
                if let Some(r) = link.and_then(|id| self.rels.by_id(id))
                    && !r.external
                    && ["/audio", "/video", "/media"]
                        .iter()
                        .any(|s| r.kind.ends_with(s))
                    && self.budget.left > 0
                    && let Ok(Some(data)) = self.package.read(&r.target)
                {
                    let enough = self.budget.left >= data.len() as u64;
                    self.budget.left = self.budget.left.saturating_sub(data.len() as u64);
                    if enough && kernova_slides::clip_format(&data).is_some() {
                        s.binding = Some(kernova_slides::Binding::Clip { data: data.into() });
                    }
                }
            }
        }
    }

    /// Puts a card where the file has something Kernova has no shape for.
    fn card(&mut self, card: Card, name: String, placeholder: Option<Placeholder>, frame: Frame) {
        if let Some(image) = self.images.card(card, frame.width, frame.height) {
            let picture = Picture::from(image);
            self.push(name, placeholder, frame, ShapeKind::Picture(picture));
            if let Some(source) = self.sources.last_mut() {
                source.card = true;
            }
        }
    }

    /// The frame of a shape's transform, through its groups, or `None`
    /// when it has none.
    fn frame(&self, xfrm: Option<&Element>) -> Option<Frame> {
        let mut raw = xfrm_frame(xfrm?)?;
        for group in self.groups.iter().rev() {
            raw = group.apply(raw);
        }
        Some(raw.to_frame())
    }

    /// The name, placeholder and frame common to every kind of shape.
    fn common(
        &mut self,
        nv: Option<&Element>,
        xfrm: Option<&Element>,
    ) -> (String, Option<Placeholder>, Frame) {
        let name = nv
            .and_then(|nv| nv.child("p:cNvPr"))
            .and_then(|c| c.attr("name"))
            .unwrap_or_default()
            .to_owned();
        let placeholder = nv
            .and_then(|nv| nv.child("p:nvPr"))
            .and_then(|nv| nv.child("p:ph"))
            .map(|ph| Placeholder {
                kind: placeholder_kind(ph.attr("type")),
                index: ph
                    .attr("idx")
                    .and_then(|idx| idx.trim().parse().ok())
                    .unwrap_or(0),
            });
        let frame = self.frame(xfrm).or_else(|| {
            let placeholder = placeholder.filter(|_| self.groups.is_empty())?;
            self.layout
                .inherited_frame(placeholder.kind, placeholder.index)
        });
        if nv.and_then(|nv| nv.child("p:nvPr")).is_some_and(|nv| {
            [
                "a:videoFile",
                "a:audioFile",
                "a:wavAudioFile",
                "a:audioCd",
                "a:quickTimeFile",
            ]
            .iter()
            .any(|name| nv.child(name).is_some())
                || has_media_extension(nv)
        }) {
            self.warnings.keep(Kept::Media, 1);
        }
        (name, placeholder, frame.unwrap_or_default())
    }

    fn push(
        &mut self,
        name: String,
        placeholder: Option<Placeholder>,
        frame: Frame,
        kind: ShapeKind,
    ) {
        let mut shape = Shape::new(ShapeId(0), name, frame, kind);
        shape.placeholder = placeholder;
        self.shapes.push(shape);
        self.sources.push(ShapeSource {
            path: self.path.clone(),
            card: false,
            levels: None,
        });
    }

    fn geometry(&mut self, element: &Element, connector: bool) {
        let nv = element.child(if connector { "p:nvCxnSpPr" } else { "p:nvSpPr" });
        let props = element.child("p:spPr");
        let (name, placeholder, frame) = self.common(nv, props.and_then(|p| p.child("a:xfrm")));
        let text_box = nv
            .and_then(|nv| nv.child("p:cNvSpPr"))
            .and_then(|c| c.attr("txBox"))
            .is_some_and(is_true);
        let style = element.child("p:style");
        let colors = self.colors();
        let style_of = |name: &str| style.and_then(|style| style.child(name));
        let custom = props
            .and_then(|p| p.child("a:custGeom"))
            .and_then(kernova_ooxml::shapes::form::read_custom);
        let (preset, adjustments) = if custom.is_some() {
            ("rect".into(), vec![])
        } else {
            self.preset(props)
        };
        let fill = match props.and_then(|p| self.fill(p)) {
            Some(fill) => fill,
            None if connector => Fill::None,
            None => {
                let reference = style_of("a:fillRef");
                self.looks().style_fill(reference).unwrap_or_default()
            }
        };
        let line = props.and_then(|p| p.child("a:ln"));
        let outline = self.looks().outline(line, style_of("a:lnRef"));
        let effects = self.looks().effects(props, style_of("a:effectRef"));
        // A rectangle that shows a picture and nothing else is a picture.
        if let Some(blip) = props.and_then(|p| p.child("a:blipFill"))
            && preset == "rect"
            && custom.is_none()
            && outline.is_none()
            && effects.is_none()
            && is_plain_picture(&fill)
            && element.child("p:txBody").is_none_or(text_is_empty)
            && let Some(picture) = self.blip(blip)
        {
            self.push(name, placeholder, frame, ShapeKind::Picture(picture));
            return;
        }
        let font_color = font_color(style, &fill, placeholder, &colors);
        let text = match element.child("p:txBody") {
            Some(body) => {
                let context = TextContext {
                    colors,
                    theme: &self.layout.master.theme,
                    rels: self.rels,
                };
                context.body(body, font_color, self.warnings)
            }
            None => TextBody::default(),
        };
        let geometry = Geometry {
            preset,
            adjustments,
            custom,
            fill,
            outline,
            effects,
            text,
            text_box,
        };
        self.push(name, placeholder, frame, ShapeKind::Geometry(geometry));
        let own = element
            .child("p:txBody")
            .and_then(|body| body.child("a:lstStyle"))
            .filter(|list| list.elements().next().is_some());
        if let (Some(own), Some(source)) = (own, self.sources.last_mut()) {
            source.levels = Some(Box::new(levels(own, colors)));
        }
    }

    /// The preset geometry of a shape's properties and its adjustments;
    /// other geometries become rectangles.
    fn preset(&mut self, props: Option<&Element>) -> (String, Vec<Adjustment>) {
        let Some(props) = props else {
            return ("rect".into(), Vec::new());
        };
        if let Some(geometry) = props.child("a:prstGeom") {
            if let Some(preset) = geometry.attr("prst").filter(|p| is_preset_geometry(p)) {
                let mut adjustments = Vec::new();
                for guide in geometry
                    .child("a:avLst")
                    .into_iter()
                    .flat_map(|list| list.children_named("a:gd"))
                {
                    let value = guide
                        .attr("fmla")
                        .and_then(|f| f.trim().strip_prefix("val "))
                        .and_then(|v| v.trim().parse::<i32>().ok());
                    match (guide.attr("name"), value) {
                        (Some(name), Some(value)) if adjustments.len() < MAX_ADJUSTMENTS => {
                            adjustments.push(Adjustment {
                                name: name.to_owned(),
                                value,
                            });
                        }
                        _ => self.warnings.add(Warning::Adjustments),
                    }
                }
                return (preset.to_owned(), adjustments);
            }
            self.warnings.add(Warning::CustomGeometry);
        } else if props.child("a:custGeom").is_some() {
            self.warnings.add(Warning::CustomGeometry);
        }
        ("rect".into(), Vec::new())
    }

    /// Reads how something looks with what is around this slide's shapes.
    fn looks(&mut self) -> Looks<'_> {
        Looks {
            parts: &mut *self.package,
            images: &mut *self.images,
            warnings: &mut *self.warnings,
            colors: self.layout.colors(),
            rels: self.rels,
        }
    }

    /// The fill that `props` gives, `None` when it leaves it to something
    /// else.
    fn fill(&mut self, props: &Element) -> Option<Fill> {
        let group = self.group_fill.last().cloned();
        self.looks().fill(props, group.as_ref())
    }

    fn picture(&mut self, element: &Element) {
        let nv = element.child("p:nvPicPr");
        let props = element.child("p:spPr");
        let (name, placeholder, frame) = self.common(nv, props.and_then(|p| p.child("a:xfrm")));
        match element.child("p:blipFill").and_then(|blip| self.blip(blip)) {
            Some(picture) => self.push(name, placeholder, frame, ShapeKind::Picture(picture)),
            None => {
                self.warnings.keep(Kept::Pictures, 1);
                self.card(Card::Picture, name, placeholder, frame);
            }
        }
    }

    /// The picture an `a:blipFill`'s `a:blip` shows, with its crop.
    fn blip(&mut self, fill: &Element) -> Option<Picture> {
        let id = fill.child("a:blip")?.attr("r:embed")?;
        let rel = self.rels.by_id(id).filter(|rel| !rel.external)?;
        let target = rel.target.clone();
        let image = self.images.get(self.package, &target, self.warnings)?;
        let crop = fill
            .child("a:srcRect")
            .map(|rect| {
                let side = |name: &str| {
                    rect.attr(name)
                        .and_then(percentage)
                        .map_or(0.0, |v| (v * 100_000.0).round() / 100_000.0)
                };
                Crop {
                    left: side("l"),
                    top: side("t"),
                    right: side("r"),
                    bottom: side("b"),
                }
            })
            .unwrap_or_default();
        Some(Picture {
            crop,
            ..image.into()
        })
    }

    fn group(&mut self, element: &Element) {
        self.warnings.add(Warning::Groups);
        let props = element.child("p:grpSpPr");
        let transform = props
            .and_then(|p| p.child("a:xfrm"))
            .and_then(GroupTransform::parse);
        let fill = props
            .and_then(|p| self.fill(p))
            .unwrap_or_else(|| self.group_fill.last().cloned().unwrap_or_default());
        let pushed = transform.is_some();
        if let Some(transform) = transform {
            self.groups.push(transform);
        }
        self.group_fill.push(fill);
        self.read_tree(element);
        self.group_fill.pop();
        if pushed {
            self.groups.pop();
        }
    }

    fn graphic_frame(&mut self, element: &Element) {
        let Some(data) = element
            .child("a:graphic")
            .and_then(|g| g.child("a:graphicData"))
        else {
            return;
        };
        let uri = data.attr("uri").unwrap_or_default();
        let nv = element.child("p:nvGraphicFramePr");
        let (name, placeholder, mut frame) = self.common(nv, element.child("p:xfrm"));
        if uri == URI_DIAGRAM
            && let Some(r) = data
                .child("dgm:relIds")
                .and_then(|ids| ids.attr("r:dm"))
                .and_then(|id| self.rels.by_id(id))
            && !r.external
            && r.kind.ends_with("/diagramData")
            && let Ok(Some(model)) = super::read_xml(self.package, &r.target, self.budget)
            && let Some(text) = crate::diagrams::read(&model)
        {
            self.push(
                name,
                placeholder,
                frame,
                ShapeKind::Geometry(Geometry {
                    text: TextBody::from_text(&text),
                    ..Default::default()
                }),
            );
            self.shapes.last_mut().unwrap().binding = Some(kernova_slides::Binding::Process);
            return;
        }
        if uri == URI_TABLE
            && let Some(table) = data.child("a:tbl")
        {
            // PowerPoint does not turn or mirror tables.
            frame.rotation = 0.0;
            frame.flip_h = false;
            frame.flip_v = false;
            let table = self.table(table);
            self.push(name, placeholder, frame, ShapeKind::Table(table));
            return;
        }
        let (card, kept) = if uri == URI_CHART || uri.ends_with("/chart") || uri == URI_CHARTEX {
            (Card::Chart, Kept::Charts)
        } else if uri == URI_DIAGRAM || uri.ends_with("/diagram") {
            (Card::Diagram, Kept::SmartArt)
        } else {
            (Card::Object, Kept::Objects)
        };
        self.warnings.keep(kept, 1);
        // An embedded object comes with a picture of itself.
        if card == Card::Object
            && let Some(fill) = object_picture(data).and_then(|picture| picture.child("p:blipFill"))
            && let Some(picture) = self.blip(fill)
        {
            self.push(name, placeholder, frame, ShapeKind::Picture(picture));
            if let Some(source) = self.sources.last_mut() {
                source.card = true;
            }
            return;
        }
        self.card(card, name, placeholder, frame);
    }

    fn table(&mut self, element: &Element) -> Table {
        let props = element.child("a:tblPr");
        let flag = |name: &str| props.and_then(|p| p.attr(name)).is_some_and(is_true);
        let style = props
            .and_then(|p| p.child("a:tableStyleId"))
            .map(|id| id.text().trim().to_owned())
            .filter(|id| is_guid(id));
        let columns: Vec<i64> = element
            .child("a:tblGrid")
            .map(|grid| {
                grid.children_named("a:gridCol")
                    .take(MAX_TABLE_SIZE)
                    .map(|col| col.attr("w").and_then(length).map_or(0, emu))
                    .collect()
            })
            .unwrap_or_default();
        let colors = self.colors();
        let context = TextContext {
            colors,
            theme: &self.layout.master.theme,
            rels: self.rels,
        };
        let mut rows = Vec::new();
        for row in element.children_named("a:tr").take(MAX_TABLE_SIZE) {
            let width = columns.len().max(1);
            if self.budget.cells < width {
                self.warnings.add(Warning::TooManyCells);
                break;
            }
            self.budget.cells -= width;
            let height = row.attr("h").and_then(length).map_or(0, emu);
            let mut cells = Vec::new();
            for cell in row.children_named("a:tc").take(MAX_TABLE_SIZE) {
                let span = |name: &str| {
                    cell.attr(name)
                        .and_then(parse_number)
                        .map_or(1, |n| n.clamp(1.0, MAX_TABLE_SIZE as f64) as u32)
                };
                let covered = cell.attr("hMerge").is_some_and(is_true)
                    || cell.attr("vMerge").is_some_and(is_true);
                let cell_props = cell.child("a:tcPr");
                let fill = cell_props.and_then(|p| self.looks().fill(p, None));
                let is_header = flag("firstRow") && style.is_some() && rows.is_empty();
                let font_color = cell_font_color(fill.as_ref(), is_header, &colors);
                let mut text = cell
                    .child("a:txBody")
                    .map(|body| context.body(body, font_color, self.warnings))
                    .unwrap_or_default();
                if let Some(anchor) = cell_props.and_then(|p| p.attr("anchor")) {
                    text.anchor = match anchor {
                        "t" => Some(kernova_slides::VerticalAnchor::Top),
                        "ctr" => Some(kernova_slides::VerticalAnchor::Middle),
                        "b" => Some(kernova_slides::VerticalAnchor::Bottom),
                        _ => None,
                    };
                }
                if cell_props.is_some_and(|p| {
                    ["a:lnL", "a:lnR", "a:lnT", "a:lnB"]
                        .iter()
                        .any(|name| p.child(name).is_some())
                }) {
                    self.warnings.add(Warning::TableBorders);
                }
                cells.push(TableCell {
                    text,
                    fill,
                    column_span: if covered { 1 } else { span("gridSpan") },
                    row_span: if covered { 1 } else { span("rowSpan") },
                });
            }
            rows.push(TableRow { height, cells });
        }
        let mut table = Table {
            columns,
            rows,
            style,
            first_row: flag("firstRow"),
            band_rows: flag("bandRow"),
        };
        // Rows with too few or too many cells, and spans that do not fit,
        // are put right when the presentation is built; say so here.
        let width = table.columns.len();
        if table.rows.iter().any(|row| row.cells.len() != width) {
            self.warnings.add(Warning::BrokenTables);
        }
        if table.columns.is_empty() {
            table.columns = vec![0; table.rows.iter().map(|r| r.cells.len()).max().unwrap_or(1)];
        }
        table
    }
}

/// Whether the `p:nvPr` holds a PowerPoint 2010 media extension.
fn has_media_extension(nv: &Element) -> bool {
    nv.child("p:extLst").is_some_and(|list| {
        list.children_named("p:ext")
            .flat_map(|ext| ext.elements())
            .any(|e| e.is("p14:media") || e.name.ends_with("}media"))
    })
}

/// Whether a fill shows its picture as one that stands by itself.
fn is_plain_picture(fill: &Fill) -> bool {
    matches!(fill, Fill::Picture(picture)
        if picture.alpha == 1.0 && picture.mode == PictureMode::default())
}

/// Whether a text body shows no characters. The picture that stands for a
/// formula holds a space.
fn text_is_empty(body: &Element) -> bool {
    body.children_named("a:p").all(|p| {
        p.elements()
            .filter(|e| e.is("a:r") || e.is("a:fld"))
            .all(|r| r.child("a:t").is_none_or(|t| t.text().trim().is_empty()))
    })
}

/// The branch of an `mc:AlternateContent` to read, and its place among its
/// elements. The fallback is what an older PowerPoint shows, which a reader
/// of the base format should understand, unless it only says that something
/// is missing.
pub(crate) fn alternative(element: &Element) -> Option<(usize, &Element)> {
    let branch = |name: &str| {
        element
            .elements()
            .enumerate()
            .find(|(_, branch)| branch.is(name) && branch.elements().next().is_some())
    };
    let (choice, fallback) = (branch("mc:Choice"), branch("mc:Fallback"));
    let holds = |branch: Option<(usize, &Element)>, name: &str| {
        branch.is_some_and(|(_, branch)| branch.child(name).is_some())
    };
    if holds(choice, "p:graphicFrame") && holds(fallback, "p:sp") {
        return choice;
    }
    fallback.or(choice)
}

/// Whether an element with the name is somewhere inside `element`.
fn holds(element: &Element, name: &str) -> bool {
    element.elements().any(|e| e.is(name) || holds(e, name))
}

/// Whether the shape is one that the selection pane has hidden.
fn is_hidden(element: &Element) -> bool {
    element
        .elements()
        .next()
        .filter(|nv| nv.name.starts_with("p:nv"))
        .and_then(|nv| nv.child("p:cNvPr"))
        .and_then(|c| c.attr("hidden"))
        .is_some_and(is_true)
}

/// The `p:pic` that shows an embedded object.
fn object_picture(data: &Element) -> Option<&Element> {
    let object = data.elements().find_map(|e| match e.name.as_str() {
        "p:oleObj" => Some(e),
        "mc:AlternateContent" => e
            .elements()
            .filter_map(|branch| branch.child("p:oleObj"))
            .find(|object| object.child("p:pic").is_some()),
        _ => None,
    })?;
    object.child("p:pic")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(x: f64, y: f64, width: f64, height: f64) -> RawFrame {
        RawFrame {
            x,
            y,
            width,
            height,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
        }
    }

    fn group(frame: RawFrame, child: (f64, f64, f64, f64)) -> GroupTransform {
        GroupTransform {
            frame,
            child_x: child.0,
            child_y: child.1,
            child_width: child.2,
            child_height: child.3,
        }
    }

    #[test]
    fn groups_scale_and_move_their_children() {
        // Child space 0..100 shown at 1000..1200 × 500..700: twice the size.
        let g = group(raw(1000.0, 500.0, 200.0, 200.0), (0.0, 0.0, 100.0, 100.0));
        let out = g.apply(raw(10.0, 20.0, 30.0, 40.0));
        assert_eq!(out, raw(1020.0, 540.0, 60.0, 80.0));
    }

    #[test]
    fn groups_turn_and_mirror_their_children() {
        let mut frame = raw(0.0, 0.0, 200.0, 100.0);
        frame.rotation = 90.0;
        let g = group(frame, (0.0, 0.0, 200.0, 100.0));
        // A child at the group's left end moves to its top when the group
        // turns a quarter clockwise about its centre (100, 50).
        let out = g.apply(raw(0.0, 25.0, 50.0, 50.0));
        assert!(
            (out.x - 75.0).abs() < 1e-9 && (out.y - -50.0).abs() < 1e-9,
            "{out:?}"
        );
        assert_eq!(out.rotation, 90.0);

        let mut frame = raw(0.0, 0.0, 200.0, 100.0);
        frame.flip_h = true;
        let g = group(frame, (0.0, 0.0, 200.0, 100.0));
        let mut child = raw(0.0, 0.0, 50.0, 50.0);
        child.rotation = 30.0;
        let out = g.apply(child);
        assert_eq!((out.x, out.y), (150.0, 0.0));
        assert!(out.flip_h && !out.flip_v);
        assert_eq!(out.rotation, 330.0);
    }

    #[test]
    fn what_groups_do_can_be_undone() {
        for turn in [0.0, 30.0, 90.0, 200.0, 270.0] {
            for (flip_h, flip_v) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut frame = raw(1000.0, -500.0, 300.0, 800.0);
                (frame.rotation, frame.flip_h, frame.flip_v) = (turn, flip_h, flip_v);
                let g = group(frame, (50.0, 60.0, 600.0, 200.0));
                for child_turn in [0.0, 45.5, 100.0, 315.0] {
                    let mut child = raw(70.0, 80.0, 90.0, 40.0);
                    (child.rotation, child.flip_h) = (child_turn, flip_v);
                    let back = g.undo(g.apply(child));
                    for (a, b) in [
                        (child.x, back.x),
                        (child.y, back.y),
                        (child.width, back.width),
                        (child.height, back.height),
                        (child.rotation, back.rotation),
                    ] {
                        assert!((a - b).abs() < 1e-6, "{child:?} {back:?}");
                    }
                    assert_eq!((child.flip_h, child.flip_v), (back.flip_h, back.flip_v));
                }
            }
        }
    }

    #[test]
    fn empty_child_extents_do_not_divide_by_zero() {
        let g = group(raw(10.0, 10.0, 100.0, 100.0), (0.0, 0.0, 0.0, 0.0));
        let out = g.apply(raw(1.0, 2.0, 3.0, 4.0));
        assert!(out.x.is_finite() && out.width == 3.0);
    }

    #[test]
    fn frames_keep_pptx_precision() {
        let mut r = raw(1.4, 2.6, 3.5, -1.0);
        r.rotation = 33.333_333_333;
        let frame = r.to_frame();
        assert_eq!((frame.x, frame.y, frame.width, frame.height), (1, 3, 4, 0));
        assert_eq!((frame.rotation * 60_000.0).round(), 2_000_000.0);
    }
}
