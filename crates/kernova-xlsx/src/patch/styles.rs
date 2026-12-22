//! styles.xml: the file's formats stay as they are, and a cell format the
//! workbook needs is made from the one it started as.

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
    /// How each format of the file looks.
    looks: Vec<CellStyle>,
    /// The format for each style of the workbook, once one is found.
    found: HashMap<StyleId, u32>,
    /// The same for cells that had a format of their own.
    over: HashMap<(u32, StyleId), u32>,
}

impl<'a> Styles<'a> {
    /// `looks` are the styles the file's formats were read as.
    pub fn new(tree: Tree, now: &'a Workbook, looks: Vec<CellStyle>) -> Self {
        // The workbook's first style is what a cell without a format has.
        let found = HashMap::from([(StyleId::DEFAULT, 0)]);
        Styles {
            tree,
            changed: false,
            now,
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
            // What the style does not say is as the file's first format
            // has it, its usual font for one.
            self.make(0, &CellStyle::default(), &style)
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

    /// Adds an item to one of the lists, or finds the same one there.
    fn add(&mut self, list: &str, item: Elem) -> usize {
        let wanted = item.to_xml();
        let elem = self.tree.root.child_or_insert(list, PARTS);
        if let Some(index) = elem
            .elements()
            .filter(|known| known.is(item.name()))
            .position(|known| known.to_xml() == wanted)
        {
            return index;
        }
        elem.push(item);
        let count = elem.elements().count();
        elem.set_attr("count", count.to_string());
        self.changed = true;
        count - 1
    }

    fn item(&self, list: &str, index: usize) -> Option<Elem> {
        self.tree.root.child(list)?.elements().nth(index).cloned()
    }

    /// The format `from` with only what looks different in `style`
    /// changed: a theme's font, an angle or a lock stay.
    fn derive(&mut self, from: usize, style: &CellStyle) -> u32 {
        let look = self.looks[from].clone();
        self.make(from, &look, style)
    }

    fn make(&mut self, from: usize, look: &CellStyle, style: &CellStyle) -> u32 {
        let scope = self.tree.root.scope().clone();
        let mut xf = self
            .item("x:cellXfs", from)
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
                .item("x:fonts", part(&xf, "fontId"))
                .unwrap_or_else(|| Elem::new(&scope, "x:font"));
            let font = font_like(font, look, style);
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
                            .holding(Elem::new(&scope, "x:fgColor").with("rgb", argb(color)))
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
                .item("x:borders", part(&xf, "borderId"))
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
                    border.put(border_side_elem(&scope, name, side), SIDES);
                }
            }
            let id = self.add("x:borders", border);
            xf.set_attr("borderId", id.to_string());
            xf.set_attr("applyBorder", "1");
        }
        if (style.h_align, style.v_align, style.wrap) != (look.h_align, look.v_align, look.wrap) {
            align(&mut xf, look, style);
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
        [
            "x:fonts",
            "x:fills",
            "x:borders",
            "x:cellStyleXfs",
            "x:cellXfs",
        ]
        .iter()
        .all(|list| {
            tree.root
                .child(list)
                .is_some_and(|list| list.elements().next().is_some())
        })
    }
}

fn border_side_elem(scope: &Arc<Scope>, name: &str, side: Option<BorderLine>) -> Elem {
    let elem = Elem::new(scope, name);
    match side {
        None => elem,
        Some(line) => {
            let color = Elem::new(scope, "x:color");
            elem.with("style", border_style_name(line.kind))
                .holding(match line.color {
                    Some(rgb) => color.with("rgb", argb(rgb)),
                    None => color.with("indexed", "64"),
                })
        }
    }
}

fn argb(color: Color) -> String {
    format!("FF{}", color.to_hex())
}

/// `font` with what differs between `look` and `style` changed.
fn font_like(mut font: Elem, look: &CellStyle, style: &CellStyle) -> Elem {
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
        let color = Elem::new(&scope, "x:color");
        let color = match style.color {
            Some(color_) => color.with("rgb", argb(color_)),
            None => color.with("theme", "1"),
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
