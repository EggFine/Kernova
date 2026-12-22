//! Writing slides: their shapes, text, pictures and tables.

use super::template::{placeholder, root_namespaces, tree_start, xfrm};
use crate::color::Spelled;
use crate::transition;
use crate::vocab::{DASHES, LINE_ENDS, URI_TABLE};
use crate::xml::Writer;
use kernova_slides::{
    Alignment, Bullet, Color, Geometry, ImageId, Outline, PlaceholderKind, Presentation, RunFormat,
    Shape, ShapeKind, Slide, Spacing, Table, TextBody, TextParagraph, TextRun, VerticalAlign,
    VerticalAnchor,
};
use std::collections::BTreeMap;

/// A slide's relationships beyond its layout: pictures and hyperlinks.
pub(crate) struct SlideRels {
    /// Relationship ids of pictures, by image.
    pub images: BTreeMap<ImageId, String>,
    /// External hyperlink targets and their relationship ids, in order.
    pub links: Vec<(String, String)>,
    next: usize,
}

impl SlideRels {
    /// Counts its ids up from `next`.
    pub fn from(next: usize) -> Self {
        SlideRels {
            images: BTreeMap::new(),
            links: Vec::new(),
            next,
        }
    }

    fn next_id(&mut self) -> String {
        let id = format!("rId{}", self.next);
        self.next += 1;
        id
    }

    fn image(&mut self, image: ImageId) -> String {
        if let Some(id) = self.images.get(&image) {
            return id.clone();
        }
        let id = self.next_id();
        self.images.insert(image, id.clone());
        id
    }

    fn link(&mut self, target: &str) -> String {
        if let Some((id, _)) = self.links.iter().find(|(_, t)| t == target) {
            return id.clone();
        }
        let id = self.next_id();
        self.links.push((id.clone(), target.to_owned()));
        id
    }
}

/// Writes one slide part.
pub(crate) fn slide_part(pres: &Presentation, slide: &Slide, rels: &mut SlideRels) -> String {
    let mut w = Writer::new();
    let mut attrs = root_namespaces().to_vec();
    if slide.hidden {
        attrs.push(("show", "0"));
    }
    w.open("p:sld", &attrs);
    w.open("p:cSld", &[]);
    if let Some(background) = &slide.background {
        background_fill(&mut w, pres, background, rels, &Spelled::of);
    }
    tree_start(&mut w);
    let mut fields = FieldIds::default();
    for (n, shape) in slide.shapes.iter().enumerate() {
        let id = (n + 2).to_string();
        let mut writer = ShapeWriter {
            w: &mut w,
            rels,
            fields: &mut fields,
        };
        match &shape.kind {
            ShapeKind::Geometry(geometry) => writer.geometry(&id, shape, geometry),
            ShapeKind::Picture(picture) => {
                if pres.image(picture.image).is_some() {
                    writer.picture(&id, shape, picture);
                }
            }
            ShapeKind::Table(table) => writer.table(&id, shape, table),
        }
    }
    w.close("p:spTree");
    w.close("p:cSld");
    w.open("p:clrMapOvr", &[]);
    w.empty("a:masterClrMapping", &[]);
    w.close("p:clrMapOvr");
    transition::write(&mut w, slide.transition.as_ref(), &slide.advance);
    w.close("p:sld");
    w.finish()
}

/// The element of one shape, for a slide that has others. `None` for a
/// picture without its data.
pub(crate) fn shape_part(
    pres: &Presentation,
    shape: &Shape,
    id: u32,
    rels: &mut SlideRels,
) -> Option<String> {
    let mut w = Writer::fragment();
    let mut writer = ShapeWriter {
        w: &mut w,
        rels,
        fields: &mut FieldIds::default(),
    };
    let id = id.to_string();
    match &shape.kind {
        ShapeKind::Geometry(geometry) => writer.geometry(&id, shape, geometry),
        ShapeKind::Picture(picture) => {
            pres.image(picture.image)?;
            writer.picture(&id, shape, picture);
        }
        ShapeKind::Table(table) => writer.table(&id, shape, table),
    }
    Some(w.finish())
}

/// Gives each field its own id, a GUID as `a:fld` requires.
#[derive(Default)]
struct FieldIds {
    count: u64,
}

impl FieldIds {
    fn next(&mut self) -> String {
        self.count += 1;
        format!("{{5C1D2B2A-6F3E-4D8B-9A1C-{:012X}}}", self.count)
    }
}

struct ShapeWriter<'a> {
    w: &'a mut Writer,
    rels: &'a mut SlideRels,
    fields: &'a mut FieldIds,
}

impl ShapeWriter<'_> {
    /// `p:cNvPr`, the non-visual properties every shape starts with.
    fn name(&mut self, id: &str, shape: &Shape) {
        self.w
            .empty("p:cNvPr", &[("id", id), ("name", &shape.name)]);
    }

    fn placeholder(&mut self, shape: &Shape) {
        match shape.placeholder {
            Some(ph) => {
                self.w.open("p:nvPr", &[]);
                placeholder(self.w, ph.kind, ph.index, None);
                self.w.close("p:nvPr");
            }
            None => self.w.empty("p:nvPr", &[]),
        }
    }

    fn geometry(&mut self, id: &str, shape: &Shape, geometry: &Geometry) {
        let line = matches!(geometry.preset.as_str(), "line" | "lineInv")
            || geometry.preset.contains("Connector");
        // Lines without text are written as connectors, as PowerPoint draws
        // them.
        let connector = line
            && shape.placeholder.is_none()
            && !geometry.text_box
            && geometry.text.is_empty()
            && geometry.text == TextBody::default();
        let (root, nv, c_nv) = if connector {
            ("p:cxnSp", "p:nvCxnSpPr", "p:cNvCxnSpPr")
        } else {
            ("p:sp", "p:nvSpPr", "p:cNvSpPr")
        };
        self.w.open(root, &[]);
        self.w.open(nv, &[]);
        self.name(id, shape);
        match (shape.placeholder.is_some(), geometry.text_box) {
            (true, _) => {
                self.w.open(c_nv, &[]);
                self.w.empty("a:spLocks", &[("noGrp", "1")]);
                self.w.close(c_nv);
            }
            (false, true) => self.w.empty(c_nv, &[("txBox", "1")]),
            (false, false) => self.w.empty(c_nv, &[]),
        }
        self.placeholder(shape);
        self.w.close(nv);
        self.w.open("p:spPr", &[]);
        xfrm(self.w, "a:xfrm", &shape.frame);
        self.w.open("a:prstGeom", &[("prst", &geometry.preset)]);
        if geometry.adjustments.is_empty() {
            self.w.empty("a:avLst", &[]);
        } else {
            self.w.open("a:avLst", &[]);
            for adjustment in &geometry.adjustments {
                let formula = format!("val {}", adjustment.value);
                self.w
                    .empty("a:gd", &[("name", &adjustment.name), ("fmla", &formula)]);
            }
            self.w.close("a:avLst");
        }
        self.w.close("a:prstGeom");
        match geometry.fill {
            Some(color) => solid_fill(self.w, color),
            None => self.w.empty("a:noFill", &[]),
        }
        if let Some(outline) = &geometry.outline {
            write_outline(self.w, outline);
        }
        self.w.close("p:spPr");
        if !connector {
            let indent = !matches!(
                shape.placeholder.map(|p| p.kind),
                Some(PlaceholderKind::Body | PlaceholderKind::Object)
            );
            self.text_body("p:txBody", &geometry.text, geometry.text_box, indent);
        }
        self.w.close(root);
    }

    fn picture(&mut self, id: &str, shape: &Shape, picture: &kernova_slides::Picture) {
        let rid = self.rels.image(picture.image);
        self.w.open("p:pic", &[]);
        self.w.open("p:nvPicPr", &[]);
        self.name(id, shape);
        self.w.open("p:cNvPicPr", &[]);
        self.w.empty("a:picLocks", &[("noChangeAspect", "1")]);
        self.w.close("p:cNvPicPr");
        self.placeholder(shape);
        self.w.close("p:nvPicPr");
        self.w.open("p:blipFill", &[]);
        self.w.empty("a:blip", &[("r:embed", &rid)]);
        if !picture.crop.is_none() {
            let side = |v: f64| ((v * 100_000.0).round() as i64).to_string();
            let (l, t, r, b) = (
                side(picture.crop.left),
                side(picture.crop.top),
                side(picture.crop.right),
                side(picture.crop.bottom),
            );
            self.w
                .empty("a:srcRect", &[("l", &l), ("t", &t), ("r", &r), ("b", &b)]);
        }
        self.w.open("a:stretch", &[]);
        self.w.empty("a:fillRect", &[]);
        self.w.close("a:stretch");
        self.w.close("p:blipFill");
        self.w.open("p:spPr", &[]);
        xfrm(self.w, "a:xfrm", &shape.frame);
        self.w.open("a:prstGeom", &[("prst", "rect")]);
        self.w.empty("a:avLst", &[]);
        self.w.close("a:prstGeom");
        self.w.close("p:spPr");
        self.w.close("p:pic");
    }

    fn table(&mut self, id: &str, shape: &Shape, table: &Table) {
        self.w.open("p:graphicFrame", &[]);
        self.w.open("p:nvGraphicFramePr", &[]);
        self.name(id, shape);
        self.w.open("p:cNvGraphicFramePr", &[]);
        self.w.empty("a:graphicFrameLocks", &[("noGrp", "1")]);
        self.w.close("p:cNvGraphicFramePr");
        self.placeholder(shape);
        self.w.close("p:nvGraphicFramePr");
        xfrm(self.w, "p:xfrm", &shape.frame);
        self.w.open("a:graphic", &[]);
        self.w.open("a:graphicData", &[("uri", URI_TABLE)]);
        self.w.open("a:tbl", &[]);
        let mut props = Vec::new();
        if table.first_row {
            props.push(("firstRow", "1"));
        }
        if table.band_rows {
            props.push(("bandRow", "1"));
        }
        match &table.style {
            Some(style) => {
                self.w.open("a:tblPr", &props);
                self.w.text_element("a:tableStyleId", &[], style);
                self.w.close("a:tblPr");
            }
            None => self.w.empty("a:tblPr", &props),
        }
        self.w.open("a:tblGrid", &[]);
        for width in &table.columns {
            self.w.empty("a:gridCol", &[("w", &width.to_string())]);
        }
        self.w.close("a:tblGrid");
        // Which cells others cover, and from where: a cell covered from the
        // left is a horizontal merge, from above a vertical one.
        let mut owner: Vec<Vec<Option<(usize, usize)>>> =
            vec![vec![None; table.columns.len()]; table.rows.len()];
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if owner[r][c].is_some() {
                    continue;
                }
                let rows = owner.iter_mut().enumerate().skip(r);
                for (rr, line) in rows.take(cell.row_span as usize) {
                    let columns = line.iter_mut().enumerate().skip(c);
                    for (cc, slot) in columns.take(cell.column_span as usize) {
                        if (rr, cc) != (r, c) {
                            *slot = Some((r, c));
                        }
                    }
                }
            }
        }
        for (r, row) in table.rows.iter().enumerate() {
            self.w.open("a:tr", &[("h", &row.height.to_string())]);
            for (c, cell) in row.cells.iter().enumerate() {
                let (row_span, column_span) =
                    (cell.row_span.to_string(), cell.column_span.to_string());
                let mut attrs = Vec::new();
                match owner[r][c] {
                    Some((from_row, from_column)) => {
                        if c > from_column {
                            attrs.push(("hMerge", "1"));
                        }
                        if r > from_row {
                            attrs.push(("vMerge", "1"));
                        }
                    }
                    None => {
                        if cell.row_span > 1 {
                            attrs.push(("rowSpan", row_span.as_str()));
                        }
                        if cell.column_span > 1 {
                            attrs.push(("gridSpan", column_span.as_str()));
                        }
                    }
                }
                self.w.open("a:tc", &attrs);
                let anchor = cell.text.anchor;
                let mut text = cell.text.clone();
                text.anchor = None;
                self.text_body("a:txBody", &text, false, true);
                let anchor = anchor.map(anchor_value);
                let mut cell_attrs = Vec::new();
                if let Some(anchor) = anchor {
                    cell_attrs.push(("anchor", anchor));
                }
                match cell.fill {
                    Some(color) => {
                        self.w.open("a:tcPr", &cell_attrs);
                        solid_fill(self.w, color);
                        self.w.close("a:tcPr");
                    }
                    None => self.w.empty("a:tcPr", &cell_attrs),
                }
                self.w.close("a:tc");
            }
            self.w.close("a:tr");
        }
        self.w.close("a:tbl");
        self.w.close("a:graphicData");
        self.w.close("a:graphic");
        self.w.close("p:graphicFrame");
    }

    /// A text body. `indent` gives bulleted paragraphs a hanging indent of
    /// their own, which placeholders for body text take from the master.
    fn text_body(&mut self, name: &str, text: &TextBody, text_box: bool, indent: bool) {
        self.w.open(name, &[]);
        let mut attrs = vec![("rtlCol", "0")];
        attrs.insert(0, ("wrap", if text.wrap { "square" } else { "none" }));
        if let Some(anchor) = text.anchor {
            attrs.push(("anchor", anchor_value(anchor)));
        }
        if text_box {
            self.w.open("a:bodyPr", &attrs);
            self.w.empty("a:spAutoFit", &[]);
            self.w.close("a:bodyPr");
        } else {
            self.w.empty("a:bodyPr", &attrs);
        }
        self.w.empty("a:lstStyle", &[]);
        for paragraph in &text.paragraphs {
            self.paragraph(paragraph, indent);
        }
        if text.paragraphs.is_empty() {
            self.w.empty("a:p", &[]);
        }
        self.w.close(name);
    }

    fn paragraph(&mut self, paragraph: &TextParagraph, indent: bool) {
        self.w.open("a:p", &[]);
        paragraph_props(self.w, paragraph, indent);
        for run in &paragraph.runs {
            self.run(run);
        }
        self.w.close("a:p");
    }

    fn run(&mut self, run: &TextRun) {
        if let Some(field) = &run.field {
            let id = self.fields.next();
            self.w.open("a:fld", &[("id", &id), ("type", field)]);
            self.run_props("a:rPr", &run.format);
            self.w.text_element("a:t", &[], &run.text);
            self.w.close("a:fld");
            return;
        }
        for (n, line) in run.text.split('\n').enumerate() {
            if n > 0 {
                self.run_props_in("a:br", &run.format);
            }
            if !line.is_empty() {
                self.w.open("a:r", &[]);
                self.run_props("a:rPr", &run.format);
                self.w.text_element("a:t", &[], line);
                self.w.close("a:r");
            }
        }
    }

    /// An element holding only character properties, such as `a:br`.
    fn run_props_in(&mut self, name: &str, format: &RunFormat) {
        self.w.open(name, &[]);
        self.run_props("a:rPr", format);
        self.w.close(name);
    }

    fn run_props(&mut self, name: &str, format: &RunFormat) {
        let size = format
            .size
            .map(|s| ((s * 100.0).round() as i64).to_string());
        let flag = |value: bool| if value { "1" } else { "0" };
        let mut attrs = vec![("lang", "zh-CN"), ("altLang", "en-US")];
        if let Some(size) = &size {
            attrs.push(("sz", size));
        }
        if let Some(bold) = format.bold {
            attrs.push(("b", flag(bold)));
        }
        if let Some(italic) = format.italic {
            attrs.push(("i", flag(italic)));
        }
        if let Some(underline) = format.underline {
            attrs.push(("u", if underline { "sng" } else { "none" }));
        }
        if let Some(strike) = format.strike {
            attrs.push(("strike", if strike { "sngStrike" } else { "noStrike" }));
        }
        if let Some(align) = format.vertical_align {
            attrs.push((
                "baseline",
                match align {
                    VerticalAlign::Superscript => "30000",
                    VerticalAlign::Subscript => "-25000",
                    VerticalAlign::Baseline => "0",
                },
            ));
        }
        let link = format.link.as_deref().map(|target| self.rels.link(target));
        let empty = format.color.is_none()
            && format.font.is_none()
            && format.font_east_asian.is_none()
            && link.is_none();
        if empty {
            self.w.empty(name, &attrs);
            return;
        }
        self.w.open(name, &attrs);
        if let Some(color) = format.color {
            solid_fill(self.w, color);
        }
        if let Some(font) = &format.font {
            self.w.empty("a:latin", &[("typeface", font)]);
        }
        if let Some(font) = &format.font_east_asian {
            self.w.empty("a:ea", &[("typeface", font)]);
        }
        if let Some(link) = &link {
            self.w.empty("a:hlinkClick", &[("r:id", link)]);
        }
        self.w.close(name);
    }
}

pub(crate) fn anchor_value(anchor: VerticalAnchor) -> &'static str {
    match anchor {
        VerticalAnchor::Top => "t",
        VerticalAnchor::Middle => "ctr",
        VerticalAnchor::Bottom => "b",
    }
}

/// `a:pPr`, when the paragraph sets anything.
fn paragraph_props(w: &mut Writer, paragraph: &TextParagraph, indent: bool) {
    let level = paragraph.level.to_string();
    let mut attrs = Vec::new();
    // Margins so that a bullet hangs, or so that text without one does not.
    let (margin, hanging) = match &paragraph.bullet {
        Some(Bullet::None) if !indent => (
            Some((i64::from(paragraph.level) * 457_200).to_string()),
            Some("0".to_owned()),
        ),
        Some(Bullet::Char { .. } | Bullet::Numbered { .. }) if indent => (
            Some((285_750 + i64::from(paragraph.level) * 457_200).to_string()),
            Some("-285750".to_owned()),
        ),
        _ => (None, None),
    };
    if let Some(margin) = &margin {
        attrs.push(("marL", margin.as_str()));
    }
    if paragraph.level > 0 {
        attrs.push(("lvl", level.as_str()));
    }
    if let Some(hanging) = &hanging {
        attrs.push(("indent", hanging.as_str()));
    }
    if let Some(alignment) = paragraph.alignment {
        attrs.push((
            "algn",
            match alignment {
                Alignment::Left => "l",
                Alignment::Center => "ctr",
                Alignment::Right => "r",
                Alignment::Justify => "just",
            },
        ));
    }
    let has_children = paragraph.line_spacing.is_some()
        || paragraph.space_before.is_some()
        || paragraph.space_after.is_some()
        || paragraph.bullet.is_some();
    if !has_children {
        if !attrs.is_empty() {
            w.empty("a:pPr", &attrs);
        }
        return;
    }
    w.open("a:pPr", &attrs);
    for (name, spacing) in [
        ("a:lnSpc", paragraph.line_spacing),
        ("a:spcBef", paragraph.space_before),
        ("a:spcAft", paragraph.space_after),
    ] {
        if let Some(spacing) = spacing {
            w.open(name, &[]);
            match spacing {
                Spacing::Lines(lines) => {
                    let value = ((f64::from(lines) * 100_000.0).round() as i64).to_string();
                    w.empty("a:spcPct", &[("val", &value)]);
                }
                Spacing::Points(points) => {
                    let value = ((f64::from(points) * 100.0).round() as i64).to_string();
                    w.empty("a:spcPts", &[("val", &value)]);
                }
            }
            w.close(name);
        }
    }
    match &paragraph.bullet {
        Some(Bullet::None) => w.empty("a:buNone", &[]),
        Some(Bullet::Char { char, font }) => {
            if let Some(font) = font {
                w.empty("a:buFont", &[("typeface", font)]);
            }
            w.empty("a:buChar", &[("char", char)]);
        }
        Some(Bullet::Numbered { scheme, start }) => {
            let start = start.to_string();
            let mut attrs = vec![("type", scheme.as_str())];
            if start != "1" {
                attrs.push(("startAt", &start));
            }
            w.empty("a:buAutoNum", &attrs);
        }
        None => {}
    }
    w.close("a:pPr");
}

/// A slide's `p:bg`: a colour, a gradient, or a picture stretched over the
/// slide or tiled. `spell` says how colours are written.
pub(crate) fn background_fill(
    w: &mut Writer,
    pres: &Presentation,
    background: &kernova_slides::Background,
    rels: &mut SlideRels,
    spell: &dyn Fn(Color) -> Spelled,
) {
    use kernova_slides::Background;
    if let Background::Picture(picture) = background
        && pres.image(picture.image).is_none()
    {
        return;
    }
    w.open("p:bg", &[]);
    w.open("p:bgPr", &[]);
    match background {
        Background::Solid(color) => {
            w.open("a:solidFill", &[]);
            spell(*color).write(w);
            w.close("a:solidFill");
        }
        Background::Gradient(gradient) => {
            w.open("a:gradFill", &[("rotWithShape", "1")]);
            w.open("a:gsLst", &[]);
            for stop in &gradient.stops {
                let at = ((stop.position.clamp(0.0, 1.0) * 100_000.0).round() as i64).to_string();
                w.open("a:gs", &[("pos", &at)]);
                spell(stop.color).write(w);
                w.close("a:gs");
            }
            w.close("a:gsLst");
            let angle = ((gradient.angle.rem_euclid(360.0) * 60_000.0).round() as i64).to_string();
            w.empty("a:lin", &[("ang", &angle), ("scaled", "0")]);
            w.close("a:gradFill");
        }
        Background::Picture(picture) => {
            let rid = rels.image(picture.image);
            w.open("a:blipFill", &[("dpi", "0"), ("rotWithShape", "1")]);
            w.empty("a:blip", &[("r:embed", &rid)]);
            w.empty("a:srcRect", &[]);
            if picture.tile {
                w.empty(
                    "a:tile",
                    &[
                        ("tx", "0"),
                        ("ty", "0"),
                        ("sx", "100000"),
                        ("sy", "100000"),
                        ("flip", "none"),
                        ("algn", "tl"),
                    ],
                );
            } else {
                w.open("a:stretch", &[]);
                w.empty("a:fillRect", &[]);
                w.close("a:stretch");
            }
            w.close("a:blipFill");
        }
    }
    w.empty("a:effectLst", &[]);
    w.close("p:bgPr");
    w.close("p:bg");
}

pub(crate) fn solid_fill(w: &mut Writer, color: Color) {
    w.open("a:solidFill", &[]);
    Spelled::of(color).write(w);
    w.close("a:solidFill");
}

fn write_outline(w: &mut Writer, outline: &Outline) {
    let width = outline.width.to_string();
    w.open("a:ln", &[("w", &width)]);
    solid_fill(w, outline.color);
    let dash = DASHES
        .iter()
        .find(|(dash, _)| *dash == outline.dash)
        .map_or("solid", |(_, name)| name);
    w.empty("a:prstDash", &[("val", dash)]);
    for (name, end) in [("a:headEnd", outline.head), ("a:tailEnd", outline.tail)] {
        if end != kernova_slides::LineEnd::None {
            let value = LINE_ENDS
                .iter()
                .find(|(e, _)| *e == end)
                .map_or("none", |(_, name)| name);
            w.empty(name, &[("type", value)]);
        }
    }
    w.close("a:ln");
}

/// A notes slide holding a slide's notes.
pub(crate) fn notes_part(notes: &str) -> String {
    let mut w = Writer::new();
    w.open("p:notes", &root_namespaces());
    w.open("p:cSld", &[]);
    tree_start(&mut w);
    super::template::notes_placeholders(&mut w, false, Some(notes));
    w.close("p:spTree");
    w.close("p:cSld");
    w.open("p:clrMapOvr", &[]);
    w.empty("a:masterClrMapping", &[]);
    w.close("p:clrMapOvr");
    w.close("p:notes");
    w.finish()
}
