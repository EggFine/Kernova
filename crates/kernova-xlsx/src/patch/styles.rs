//! styles.xml: the file's formats stay as they are, and a cell format the
//! workbook needs is made from the one it started as.

use crate::colors::attributes;
use crate::vocab::{BUILTIN_FORMATS, PORTABLE_FORMATS, border_style_name};
use kernova_ooxml::tree::{Elem, Scope, Tree};
use kernova_sheet::{BorderLine, CellStyle, Color, HAlign, StyleId, VAlign, Workbook};
use std::collections::HashMap;
use std::sync::Arc;

/// The order of what styles.xml holds, and of what a font and a cell format
/// hold.
const PARTS: &[&str] = &[
    "x:numFmts",
    "x:fonts",
    "x:fills",
    "x:borders",
    "x:cellStyleXfs",
    "x:cellXfs",
    "x:cellStyles",
    "x:dxfs",
    "x:tableStyles",
    "x:colors",
    "x:extLst",
];
const FONT: &[&str] = &[
    "x:b",
    "x:i",
    "x:strike",
    "x:condense",
    "x:extend",
    "x:outline",
    "x:shadow",
    "x:u",
    "x:vertAlign",
    "x:sz",
    "x:color",
    "x:name",
    "x:family",
    "x:charset",
    "x:scheme",
];
const FORMAT: &[&str] = &["x:alignment", "x:protection", "x:extLst"];
const SIDES: &[&str] = &[
    "x:start",
    "x:left",
    "x:end",
    "x:right",
    "x:top",
    "x:bottom",
    "x:diagonal",
    "x:vertical",
    "x:horizontal",
];

pub(super) struct Styles<'a> {
    tree: Tree,
    changed: bool,
    now: &'a Workbook,
    /// Whether the file has a theme.
    has_theme: bool,
    /// How each format of the file looks.
    looks: Vec<CellStyle>,
    /// The format for each style of the workbook, once one is found.
    found: HashMap<StyleId, u32>,
    /// The same for cells that had a format of their own.
    over: HashMap<(u32, StyleId), u32>,
}

/// Which style of the source each of the workbook's styles is.
pub(super) struct SameStyles(Vec<Option<StyleId>>);

impl SameStyles {
    /// A workbook that has just been read has them in the source's order.
    /// One from a file of Kernova's own has the order it always had.
    pub fn new(base: &Workbook, now: &Workbook) -> Self {
        let key = |style: &CellStyle| {
            (
                style.file_format,
                style.font.clone(),
                style.font_size.map(f32::to_bits),
                style.number_format.clone(),
                (style.bold, style.italic),
            )
        };
        let known = base.styles();
        let mut places: HashMap<_, Vec<usize>> = HashMap::new();
        if known.len() != now.styles().len() || known != now.styles() {
            for (index, style) in known.iter().enumerate() {
                places.entry(key(style)).or_default().push(index);
            }
        }
        let find = |index: usize, style: &CellStyle| {
            if known.get(index) == Some(style) {
                return Some(index);
            }
            let same = places.get(&key(style))?;
            same.iter().copied().find(|index| known[*index] == *style)
        };
        SameStyles(
            now.styles()
                .iter()
                .enumerate()
                .map(|(index, style)| find(index, style).map(|index| StyleId(index as u32)))
                .collect(),
        )
    }

    /// Whether the style `base` of the source is the workbook's `now`.
    pub fn are_same(&self, base: StyleId, now: StyleId) -> bool {
        self.0.get(now.0 as usize) == Some(&Some(base))
    }
}

impl<'a> Styles<'a> {
    /// `looks` are the styles the file's formats were read as.
    pub fn new(tree: Tree, now: &'a Workbook, has_theme: bool, looks: Vec<CellStyle>) -> Self {
        // The workbook's first style is what a cell without a format has.
        let found = HashMap::from([(StyleId::DEFAULT, 0)]);
        Styles {
            tree,
            changed: false,
            now,
            has_theme,
            looks,
            found,
            over: HashMap::new(),
        }
    }

    pub fn finish(self) -> Option<Tree> {
        self.changed.then_some(self.tree)
    }

    /// The formats of the workbook's styles, for those that got one.
    pub fn found(&self) -> &HashMap<StyleId, u32> {
        &self.found
    }

    /// The format to write for a style of the workbook.
    pub fn format(&mut self, id: StyleId) -> u32 {
        if let Some(index) = self.found.get(&id) {
            return *index;
        }
        let style = self.now.style(id).clone();
        let from = style.file_format.map_or(0, |index| index as usize);
        let index = if style.file_format.is_some() && from < self.looks.len() {
            if style.looks_like(&self.looks[from]) {
                from as u32
            } else {
                self.derive(from, &style)
            }
        } else if let Some(index) = self
            .looks
            .iter()
            .position(|look| look.file_format.is_none() && look.looks_like(&style))
        {
            index as u32
        } else {
            self.derive(0, &style)
        };
        self.found.insert(id, index);
        index
    }

    /// The format to write for a style of the workbook in a cell that had
    /// the format `over`, which looks like nothing special.
    pub fn format_over(&mut self, over: u32, id: StyleId) -> u32 {
        let style = self.now.style(id).clone();
        let plain = self
            .looks
            .get(over as usize)
            .is_none_or(|look| look.file_format.is_none());
        if plain || style.file_format.is_some() {
            return self.format(id);
        }
        if let Some(index) = self.over.get(&(over, id)) {
            return *index;
        }
        let index = self.derive(over as usize, &style);
        self.over.insert((over, id), index);
        index
    }

    pub(super) fn highlight(&mut self, c: u32) -> usize {
        let scope = self.tree.root.scope().clone();
        let color = Elem::new(&scope, "x:bgColor").with("rgb", format!("FF{c:06X}"));
        let fill =
            Elem::new(&scope, "x:fill").holding(Elem::new(&scope, "x:patternFill").holding(color));
        self.add("x:dxfs", Elem::new(&scope, "x:dxf").holding(fill))
    }
    /// Adds an item to one of the lists, or finds the same one there.
    fn add(&mut self, list: &str, item: Elem) -> usize {
        let wanted = item.to_xml();
        let name = item.name().to_owned();
        let elem = self.tree.root.child_or_insert(list, PARTS);
        if elem.entries(&name).next().is_none() {
            // The file leaves its formats without what they count from.
            for first in first_of(elem.scope(), list) {
                elem.push(first);
            }
        }
        if let Some(index) = elem
            .entries(&name)
            .position(|known| known.to_xml() == wanted)
        {
            return index;
        }
        elem.push(item);
        let count = elem.entries(&name).count();
        elem.set_attr("count", count.to_string());
        self.changed = true;
        count - 1
    }

    fn item(&self, list: &str, name: &str, index: usize) -> Option<Elem> {
        let list = self.tree.root.child(list)?;
        let item = list.entries(name).nth(index)?;
        Some(item.portable(list.scope()))
    }

    /// The format `from` with only what looks different in `style`
    /// changed: a theme's font, an angle or a lock stay.
    fn derive(&mut self, from: usize, style: &CellStyle) -> u32 {
        let look = self.looks.get(from).cloned().unwrap_or_default();
        let scope = self.tree.root.scope().clone();
        let mut xf = self
            .item("x:cellXfs", "x:xf", from)
            .unwrap_or_else(|| Elem::new(&scope, "x:xf").with("xfId", "0"));
        let part = |xf: &Elem, name: &str| -> usize {
            xf.attr(name).and_then(|v| v.parse().ok()).unwrap_or(0)
        };
        if style.number_format != look.number_format {
            let id = self.number_format(style.number_format.as_deref());
            xf.set_attr("numFmtId", id.to_string());
            xf.set_attr("applyNumberFormat", "1");
        }
        let same_font = style.font == look.font
            && style.font_size == look.font_size
            && style.color == look.color
            && (style.bold, style.italic, style.underline, style.strike)
                == (look.bold, look.italic, look.underline, look.strike);
        if !same_font {
            let font = self
                .item("x:fonts", "x:font", part(&xf, "fontId"))
                .unwrap_or_else(|| Elem::new(&scope, "x:font"));
            let font = font_like(font, &look, style, self.has_theme);
            let id = self.add("x:fonts", font);
            xf.set_attr("fontId", id.to_string());
            xf.set_attr("applyFont", "1");
        }
        if style.fill != look.fill {
            let id = match style.fill {
                None => 0,
                Some(color) => {
                    let fill = Elem::new(&scope, "x:fill").holding(
                        Elem::new(&scope, "x:patternFill")
                            .with("patternType", "solid")
                            .holding(colored(&scope, "x:fgColor", color, self.has_theme))
                            .holding(Elem::new(&scope, "x:bgColor").with("indexed", "64")),
                    );
                    self.add("x:fills", fill)
                }
            };
            xf.set_attr("fillId", id.to_string());
            xf.set_attr("applyFill", "1");
        }
        if style.borders != look.borders {
            let mut border = self
                .item("x:borders", "x:border", part(&xf, "borderId"))
                .unwrap_or_else(|| Elem::new(&scope, "x:border"));
            let (new, old) = (&style.borders, &look.borders);
            for (name, other, new, old) in [
                ("x:left", "x:start", new.left, old.left),
                ("x:right", "x:end", new.right, old.right),
                ("x:top", "", new.top, old.top),
                ("x:bottom", "", new.bottom, old.bottom),
            ] {
                if new != old {
                    let name = if border.child(name).is_none() && border.child(other).is_some() {
                        other
                    } else {
                        name
                    };
                    let side: Option<BorderLine> = new;
                    border.put(border_side_elem(&scope, name, side, self.has_theme), SIDES);
                }
            }
            let id = self.add("x:borders", border);
            xf.set_attr("borderId", id.to_string());
            xf.set_attr("applyBorder", "1");
        }
        if (style.h_align, style.v_align, style.wrap) != (look.h_align, look.v_align, look.wrap) {
            align(&mut xf, &look, style);
            xf.set_attr("applyAlignment", "1");
        }
        self.add("x:cellXfs", xf) as u32
    }

    fn number_format(&mut self, code: Option<&str>) -> u32 {
        let Some(code) = code else {
            return 0;
        };
        if let Some((id, _)) = BUILTIN_FORMATS
            .iter()
            .find(|(id, known)| *known == code && PORTABLE_FORMATS.contains(id))
        {
            return *id;
        }
        let scope = self.tree.root.scope().clone();
        let mut last = 163;
        if let Some(list) = self.tree.root.child("x:numFmts") {
            for format in list.children_named("x:numFmt") {
                let Some(id) = format.attr("numFmtId").and_then(|id| id.parse().ok()) else {
                    continue;
                };
                if format.attr("formatCode") == Some(code) {
                    return id;
                }
                last = last.max(id);
            }
        }
        let id = last + 1;
        self.add(
            "x:numFmts",
            Elem::new(&scope, "x:numFmt")
                .with("numFmtId", id.to_string())
                .with("formatCode", code),
        );
        id
    }

    /// Whether the file has formats at all; one without has nothing to
    /// add to.
    pub fn is_usable(tree: &Tree) -> bool {
        tree.root
            .child("x:cellXfs")
            .is_some_and(|list| list.entries("x:xf").next().is_some())
    }
}

/// What a list of fonts, fills or borders starts with, for a file that has
/// none.
fn first_of(scope: &Arc<Scope>, list: &str) -> Vec<Elem> {
    let fill = |kind: &str| {
        Elem::new(scope, "x:fill")
            .holding(Elem::new(scope, "x:patternFill").with("patternType", kind))
    };
    match list {
        "x:fonts" => vec![
            Elem::new(scope, "x:font")
                .holding(
                    Elem::new(scope, "x:sz")
                        .with("val", kernova_sheet::DEFAULT_FONT_SIZE.to_string()),
                )
                .holding(Elem::new(scope, "x:name").with("val", kernova_sheet::DEFAULT_FONT)),
        ],
        "x:fills" => vec![fill("none"), fill("gray125")],
        "x:borders" => vec![Elem::new(scope, "x:border")],
        _ => Vec::new(),
    }
}

fn border_side_elem(
    scope: &Arc<Scope>,
    name: &str,
    side: Option<BorderLine>,
    has_theme: bool,
) -> Elem {
    let elem = Elem::new(scope, name);
    match side {
        None => elem,
        Some(line) => elem
            .with("style", border_style_name(line.kind))
            .holding(match line.color {
                Some(color) => colored(scope, "x:color", color, has_theme),
                None => Elem::new(scope, "x:color").with("indexed", "64"),
            }),
    }
}

/// An element that gives a colour.
pub(super) fn colored(scope: &Arc<Scope>, name: &str, color: Color, has_theme: bool) -> Elem {
    let attributes = attributes(color, has_theme).into_iter();
    attributes.fold(Elem::new(scope, name), |elem, (name, value)| {
        elem.with(name, value)
    })
}

/// `font` with what differs between `look` and `style` changed.
fn font_like(mut font: Elem, look: &CellStyle, style: &CellStyle, has_theme: bool) -> Elem {
    let scope = font.scope().clone();
    for (name, on, was) in [
        ("x:b", style.bold, look.bold),
        ("x:i", style.italic, look.italic),
        ("x:strike", style.strike, look.strike),
        ("x:u", style.underline, look.underline),
    ] {
        if on != was {
            font.remove(name);
            if on {
                font.insert_ordered(Elem::new(&scope, name), FONT);
            }
        }
    }
    if style.font_size != look.font_size {
        let size = style.font_size.unwrap_or(kernova_sheet::DEFAULT_FONT_SIZE);
        let size = crate::export::number(f64::from(size));
        font.put(Elem::new(&scope, "x:sz").with("val", size), FONT);
    }
    if style.color != look.color {
        let color = match style.color {
            Some(color) => colored(&scope, "x:color", color, has_theme),
            None => Elem::new(&scope, "x:color").with("theme", "1"),
        };
        font.put(color, FONT);
    }
    if style.font != look.font {
        let name = style.font.as_deref().unwrap_or(kernova_sheet::DEFAULT_FONT);
        font.put(Elem::new(&scope, "x:name").with("val", name), FONT);
        // What was said of the old font: a theme's place for it would win
        // over the name.
        for of_old in ["x:family", "x:charset", "x:scheme"] {
            font.remove(of_old);
        }
    }
    font
}

fn align(xf: &mut Elem, look: &CellStyle, style: &CellStyle) {
    let align = xf.child_or_insert("x:alignment", FORMAT);
    if style.h_align != look.h_align {
        let name = match style.h_align {
            HAlign::General => None,
            HAlign::Left => Some("left"),
            HAlign::Center => Some("center"),
            HAlign::Right => Some("right"),
            HAlign::Fill => Some("fill"),
            HAlign::Justify => Some("justify"),
            HAlign::CenterAcross => Some("centerContinuous"),
        };
        align.put_attr("horizontal", name);
        // An indent belongs to the sides.
        if !matches!(style.h_align, HAlign::Left | HAlign::Right) {
            align.remove_attr("indent");
        }
    }
    if style.v_align != look.v_align {
        let name = match style.v_align {
            VAlign::Bottom => None,
            VAlign::Center => Some("center"),
            VAlign::Top => Some("top"),
        };
        align.put_attr("vertical", name);
    }
    if style.wrap != look.wrap {
        align.put_attr("wrapText", style.wrap.then_some("1"));
    }
    if align.attrs().next().is_none() {
        xf.remove("x:alignment");
    }
}
