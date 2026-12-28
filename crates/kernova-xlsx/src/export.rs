//! Writing a workbook as an XLSX package.

use crate::XlsxError;
use crate::arrays::{METADATA, METADATA_CT};
use crate::colors::attributes;
use crate::vocab::{
    BUILTIN_FORMATS, CT_NS, MAIN_NS, PKG_REL_NS, PORTABLE_FORMATS, REL_NS, REL_TYPE,
    border_style_name,
};
use crate::xstring::encode;
use kernova_ooxml::PackageWriter;
use kernova_ooxml::tree::{Elem, Item, Scope, fragment};
use kernova_ooxml::xml::Writer;
use kernova_sheet::formula::parse;
use kernova_sheet::{
    AutoFilter, BorderLine, Borders, Calculation, Cell, CellContent, CellError, CellRange, CellRef,
    CellStyle, Color, ColumnFilter, Condition, FilterOp, HAlign, PageScale, Sheet, VAlign, Value,
    Workbook, column_name,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(crate) const SHEET_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

/// The main part's content type in an `.xlsx` file.
pub(crate) const WORKBOOK_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
/// The same in an `.xlsm` file. Excel refuses to open a file whose
/// extension and content type disagree, macros or not.
pub(crate) const MACRO_WORKBOOK_CT: &str = "application/vnd.ms-excel.sheet.macroEnabled.main+xml";

pub(crate) fn export(workbook: &Workbook, macro_enabled: bool) -> Result<Vec<u8>, XlsxError> {
    let mut package = PackageWriter::new();
    let sheets = workbook.sheets();
    let main = if macro_enabled {
        MACRO_WORKBOOK_CT
    } else {
        WORKBOOK_CT
    };
    let mut strings = SharedStrings::default();
    let active = workbook.sheet_index(workbook.active()).unwrap_or(0);
    let mut spills = false;
    for (index, sheet) in sheets.iter().enumerate() {
        let mut cells = CellWriter {
            workbook,
            strings: &mut strings,
            spills: false,
        };
        // Compress each part before building the next sheet. The package
        // relationships and content types depend on spills found here.
        let part = worksheet(workbook, sheet, index == active, Some(&mut cells));
        package.add(&format!("xl/worksheets/sheet{}.xml", index + 1), &part)?;
        spills |= cells.spills;
    }
    package.add(
        "[Content_Types].xml",
        &content_types(sheets.len(), main, spills),
    )?;
    package.add("_rels/.rels", &root_rels())?;
    package.add("docProps/core.xml", &core(workbook))?;
    package.add("docProps/app.xml", &app(workbook))?;
    package.add("xl/workbook.xml", &workbook_part(workbook))?;
    package.add(
        "xl/_rels/workbook.xml.rels",
        &workbook_rels(sheets.len(), spills),
    )?;
    let styles = Styles::new(workbook.styles());
    package.add(
        "xl/styles.xml",
        &styles.write_with_highlights(&highlight_colors(workbook)),
    )?;
    if spills {
        package.add("xl/metadata.xml", METADATA)?;
    }
    package.add("xl/sharedStrings.xml", &strings.write())?;
    Ok(package.finish()?)
}

fn content_types(sheets: usize, main: &str, spills: bool) -> String {
    let mut w = Writer::new();
    w.open("Types", &[("xmlns", CT_NS)]);
    w.empty(
        "Default",
        &[
            ("Extension", "rels"),
            (
                "ContentType",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
        ],
    );
    w.empty(
        "Default",
        &[("Extension", "xml"), ("ContentType", "application/xml")],
    );
    w.empty(
        "Override",
        &[("PartName", "/xl/workbook.xml"), ("ContentType", main)],
    );
    for i in 1..=sheets {
        w.empty(
            "Override",
            &[
                ("PartName", &format!("/xl/worksheets/sheet{i}.xml")),
                ("ContentType", SHEET_CT),
            ],
        );
    }
    w.empty(
        "Override",
        &[
            ("PartName", "/xl/styles.xml"),
            (
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
            ),
        ],
    );
    w.empty(
        "Override",
        &[
            ("PartName", "/xl/sharedStrings.xml"),
            (
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
            ),
        ],
    );
    if spills {
        w.empty(
            "Override",
            &[
                ("PartName", "/xl/metadata.xml"),
                ("ContentType", METADATA_CT),
            ],
        );
    }
    w.empty(
        "Override",
        &[
            ("PartName", "/docProps/core.xml"),
            (
                "ContentType",
                "application/vnd.openxmlformats-package.core-properties+xml",
            ),
        ],
    );
    w.empty(
        "Override",
        &[
            ("PartName", "/docProps/app.xml"),
            (
                "ContentType",
                "application/vnd.openxmlformats-officedocument.extended-properties+xml",
            ),
        ],
    );
    w.close("Types");
    w.finish()
}

fn root_rels() -> String {
    let mut w = Writer::new();
    w.open("Relationships", &[("xmlns", PKG_REL_NS)]);
    w.empty(
        "Relationship",
        &[
            ("Id", "rId1"),
            ("Type", &format!("{REL_TYPE}/officeDocument")),
            ("Target", "xl/workbook.xml"),
        ],
    );
    w.empty("Relationship", &[("Id", "rId2"), ("Type", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"), ("Target", "docProps/core.xml")]);
    w.empty(
        "Relationship",
        &[
            ("Id", "rId3"),
            ("Type", &format!("{REL_TYPE}/extended-properties")),
            ("Target", "docProps/app.xml"),
        ],
    );
    w.close("Relationships");
    w.finish()
}

fn core(workbook: &Workbook) -> String {
    let meta = workbook.meta();
    let mut w = Writer::new();
    w.open(
        "cp:coreProperties",
        &[
            (
                "xmlns:cp",
                "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
            ),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
            ("xmlns:dcterms", "http://purl.org/dc/terms/"),
            ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"),
        ],
    );
    for (name, value) in [
        ("dc:title", &meta.title),
        ("dc:creator", &meta.author),
        ("dc:subject", &meta.subject),
        ("cp:keywords", &meta.keywords),
        ("dc:description", &meta.description),
    ] {
        if let Some(value) = value {
            w.text_element(name, &[], value);
        }
    }
    w.close("cp:coreProperties");
    w.finish()
}

fn app(workbook: &Workbook) -> String {
    let mut w = Writer::new();
    w.open(
        "Properties",
        &[(
            "xmlns",
            "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        )],
    );
    w.text_element("Application", &[], "Kernova");
    w.text_element("DocSecurity", &[], "0");
    let _ = workbook;
    w.close("Properties");
    w.finish()
}

/// A sheet's name as a reference writes it, quoted where it has to be.
/// `销售!$A$1:$D$5`, as Excel's defined names refer to a range.
pub(crate) fn absolute_range(sheet: &str, range: CellRange) -> String {
    let corner = |at: kernova_sheet::CellRef| format!("${}${}", column_name(at.col), at.row + 1);
    format!(
        "{}!{}:{}",
        sheet_reference_name(sheet),
        corner(range.start),
        corner(range.end)
    )
}

/// A 筛选 as the sheet's `autoFilter`, its columns by their place in it.
fn write_auto_filter(w: &mut Writer, filter: &AutoFilter) {
    let reference = format!("{}:{}", filter.range.start, filter.range.end);
    if filter.columns.is_empty() {
        w.empty("autoFilter", &[("ref", &reference)]);
        return;
    }
    w.open("autoFilter", &[("ref", &reference)]);
    for (col, condition) in &filter.columns {
        let id = (col - filter.range.start.col).to_string();
        w.open("filterColumn", &[("colId", &id)]);
        match condition {
            ColumnFilter::Values { texts, blanks } => {
                let attrs: &[(&str, &str)] = if *blanks { &[("blank", "1")] } else { &[] };
                if texts.is_empty() {
                    w.empty("filters", attrs);
                } else {
                    w.open("filters", attrs);
                    for text in texts {
                        w.empty("filter", &[("val", text)]);
                    }
                    w.close("filters");
                }
            }
            ColumnFilter::Custom { first, second, and } => {
                let attrs: &[(&str, &str)] = if *and && second.is_some() {
                    &[("and", "1")]
                } else {
                    &[]
                };
                w.open("customFilters", attrs);
                for condition in std::iter::once(first).chain(second) {
                    let (operator, val) = custom_filter(condition);
                    let mut attrs = Vec::new();
                    if let Some(operator) = operator {
                        attrs.push(("operator", operator));
                    }
                    attrs.push(("val", val.as_str()));
                    w.empty("customFilter", &attrs);
                }
                w.close("customFilters");
            }
        }
        w.close("filterColumn");
    }
    w.close("autoFilter");
}

/// The same as an element, for a sheet that has others around it.
pub(crate) fn auto_filter(scope: &Arc<Scope>, filter: &AutoFilter) -> Elem {
    let mut w = Writer::fragment();
    write_auto_filter(&mut w, filter);
    fragment(&w.finish(), "x", scope)
        .into_iter()
        .find_map(|item| match item {
            Item::Elem(elem) => Some(elem),
            _ => None,
        })
        .expect("it was just written")
}

/// A condition as a `customFilter`: its operator (none for 等于) and its
/// value, where 开头是, 结尾是 and 包含 are 等于 with `*`s, as Excel
/// writes them.
fn custom_filter(condition: &Condition) -> (Option<&'static str>, String) {
    let value = &condition.value;
    match condition.op {
        FilterOp::Equal => (None, value.clone()),
        FilterOp::NotEqual => (Some("notEqual"), value.clone()),
        FilterOp::Greater => (Some("greaterThan"), value.clone()),
        FilterOp::GreaterOrEqual => (Some("greaterThanOrEqual"), value.clone()),
        FilterOp::Less => (Some("lessThan"), value.clone()),
        FilterOp::LessOrEqual => (Some("lessThanOrEqual"), value.clone()),
        FilterOp::BeginsWith => (None, format!("{value}*")),
        FilterOp::EndsWith => (None, format!("*{value}")),
        FilterOp::Contains => (None, format!("*{value}*")),
        FilterOp::NotContains => (Some("notEqual"), format!("*{value}*")),
    }
}

fn sheet_reference_name(name: &str) -> String {
    let plain = name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit());
    if plain {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

fn workbook_part(workbook: &Workbook) -> String {
    let mut w = Writer::new();
    w.open("workbook", &[("xmlns", MAIN_NS), ("xmlns:r", REL_NS)]);
    match workbook.calculation().from_1904 {
        true => w.empty("workbookPr", &[("date1904", "1")]),
        false => w.empty("workbookPr", &[]),
    }
    let active = workbook
        .sheet_index(workbook.active())
        .unwrap_or(0)
        .to_string();
    let first = workbook
        .sheets()
        .iter()
        .position(|s| !s.hidden())
        .unwrap_or(0)
        .to_string();
    w.open("bookViews", &[]);
    w.empty(
        "workbookView",
        &[("firstSheet", &first), ("activeTab", &active)],
    );
    w.close("bookViews");
    w.open("sheets", &[]);
    for (index, sheet) in workbook.sheets().iter().enumerate() {
        let id = (index + 1).to_string();
        let rid = format!("rId{}", index + 1);
        let mut attrs = vec![("name", sheet.name()), ("sheetId", id.as_str())];
        if sheet.hidden() {
            attrs.push(("state", "hidden"));
        }
        attrs.push(("r:id", rid.as_str()));
        w.empty("sheet", &attrs);
    }
    w.close("sheets");
    let areas: Vec<(usize, String)> = workbook
        .sheets()
        .iter()
        .enumerate()
        .filter_map(|(index, sheet)| {
            let area = sheet.props().page.print_area?;
            let corner = |at: kernova_sheet::CellRef| {
                format!("${}${}", kernova_sheet::column_name(at.col), at.row + 1)
            };
            Some((
                index,
                format!(
                    "{}!{}:{}",
                    sheet_reference_name(sheet.name()),
                    corner(area.start),
                    corner(area.end)
                ),
            ))
        })
        .collect();
    // The range of each sheet's 筛选, named as Excel names it.
    let filters: Vec<(usize, String)> = workbook
        .sheets()
        .iter()
        .enumerate()
        .filter_map(|(index, sheet)| {
            let range = sheet.props().filter.as_ref()?.range;
            Some((index, absolute_range(sheet.name(), range)))
        })
        .collect();
    let names: Vec<(&str, String)> = workbook
        .names()
        .map(|defined| {
            let text = parse(&defined.refers_to)
                .map_or_else(|_| defined.refers_to.clone(), |expr| expr.to_file_text());
            (defined.name.as_str(), text)
        })
        .collect();
    if !areas.is_empty() || !filters.is_empty() || !names.is_empty() {
        w.open("definedNames", &[]);
        for (name, text) in &names {
            w.text_element("definedName", &[("name", name)], text);
        }
        for (index, range) in &filters {
            let index = index.to_string();
            w.text_element(
                "definedName",
                &[
                    ("name", "_xlnm._FilterDatabase"),
                    ("localSheetId", &index),
                    ("hidden", "1"),
                ],
                range,
            );
        }
        for (index, area) in &areas {
            let index = index.to_string();
            w.text_element(
                "definedName",
                &[("name", "_xlnm.Print_Area"), ("localSheetId", &index)],
                area,
            );
        }
        w.close("definedNames");
    }
    let options = calculation(&workbook.calculation());
    let mut attrs = vec![("calcId", "191029")];
    attrs.extend(options.iter().filter_map(|(name, value)| {
        let value = value.as_deref()?;
        Some((*name, value))
    }));
    w.empty("calcPr", &attrs);
    w.close("workbook");
    w.finish()
}

fn workbook_rels(sheets: usize, spills: bool) -> String {
    let mut w = Writer::new();
    w.open("Relationships", &[("xmlns", PKG_REL_NS)]);
    for i in 1..=sheets {
        w.empty(
            "Relationship",
            &[
                ("Id", &format!("rId{i}")),
                ("Type", &format!("{REL_TYPE}/worksheet")),
                ("Target", &format!("worksheets/sheet{i}.xml")),
            ],
        );
    }
    w.empty(
        "Relationship",
        &[
            ("Id", &format!("rId{}", sheets + 1)),
            ("Type", &format!("{REL_TYPE}/styles")),
            ("Target", "styles.xml"),
        ],
    );
    w.empty(
        "Relationship",
        &[
            ("Id", &format!("rId{}", sheets + 2)),
            ("Type", &format!("{REL_TYPE}/sharedStrings")),
            ("Target", "sharedStrings.xml"),
        ],
    );
    if spills {
        w.empty(
            "Relationship",
            &[
                ("Id", &format!("rId{}", sheets + 3)),
                ("Type", &format!("{REL_TYPE}/sheetMetadata")),
                ("Target", "metadata.xml"),
            ],
        );
    }
    w.close("Relationships");
    w.finish()
}

/// Whether the files written here have a theme. Without one Excel takes a
/// place in it for another colour, so that every colour is written as it
/// looks.
const HAS_THEME: bool = false;

/// An element that gives a colour.
fn colored(w: &mut Writer, name: &str, color: Color) {
    let attributes = attributes(color, HAS_THEME);
    let attributes = attributes
        .iter()
        .map(|(name, value)| (*name, value.as_str()));
    w.empty(name, &attributes.collect::<Vec<_>>());
}

/// A font as styles.xml keeps it.
#[derive(Clone, PartialEq)]
struct Font {
    name: String,
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<Color>,
}

impl Font {
    fn of(style: &CellStyle) -> Font {
        Font {
            name: style
                .font
                .clone()
                .unwrap_or_else(|| kernova_sheet::DEFAULT_FONT.into()),
            size: style.font_size.unwrap_or(kernova_sheet::DEFAULT_FONT_SIZE),
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            strike: style.strike,
            color: style.color,
        }
    }
}

/// The fonts, fills, borders and number formats the cell styles use, each
/// kept once, and one `xf` for each workbook style, in order.
struct Styles {
    formats: Vec<(u32, String)>,
    fonts: Vec<Font>,
    fills: Vec<Option<Color>>,
    borders: Vec<Borders>,
    xfs: Vec<(u32, usize, usize, usize, CellStyle)>,
}

fn index_of<T: PartialEq>(list: &mut Vec<T>, item: T) -> usize {
    match list.iter().position(|x| *x == item) {
        Some(i) => i,
        None => {
            list.push(item);
            list.len() - 1
        }
    }
}

impl Styles {
    fn new(styles: &[CellStyle]) -> Self {
        let mut this = Styles {
            formats: Vec::new(),
            // The first is the workbook's usual font, which the width of
            // its columns is measured in.
            fonts: vec![Font::of(styles.first().unwrap_or(&CellStyle::default()))],
            // The first two fills are required as they are.
            fills: vec![None, None],
            borders: vec![Borders::default()],
            xfs: Vec::new(),
        };
        for style in styles {
            let format = this.format_id(style.number_format.as_deref());
            let font = index_of(&mut this.fonts, Font::of(style));
            let fill = match style.fill {
                None => 0,
                Some(color) => match this.fills.iter().skip(2).position(|f| *f == Some(color)) {
                    Some(i) => i + 2,
                    None => {
                        this.fills.push(Some(color));
                        this.fills.len() - 1
                    }
                },
            };
            let border = index_of(&mut this.borders, style.borders);
            this.xfs.push((format, font, fill, border, style.clone()));
        }
        this
    }

    fn format_id(&mut self, code: Option<&str>) -> u32 {
        let Some(code) = code else {
            return 0;
        };
        if let Some((id, _)) = BUILTIN_FORMATS
            .iter()
            .find(|(id, c)| *c == code && PORTABLE_FORMATS.contains(id))
        {
            return *id;
        }
        if let Some((id, _)) = self.formats.iter().find(|(_, c)| c == code) {
            return *id;
        }
        let id = 164 + self.formats.len() as u32;
        self.formats.push((id, code.to_owned()));
        id
    }

    fn write(&self) -> String {
        self.write_with_highlights(&[])
    }
    fn write_with_highlights(&self, colors: &[u32]) -> String {
        let mut w = Writer::new();
        w.open("styleSheet", &[("xmlns", MAIN_NS)]);
        if !self.formats.is_empty() {
            w.open("numFmts", &[("count", &self.formats.len().to_string())]);
            for (id, code) in &self.formats {
                w.empty(
                    "numFmt",
                    &[("numFmtId", &id.to_string()), ("formatCode", code)],
                );
            }
            w.close("numFmts");
        }
        w.open("fonts", &[("count", &self.fonts.len().to_string())]);
        for font in &self.fonts {
            w.open("font", &[]);
            if font.bold {
                w.empty("b", &[]);
            }
            if font.italic {
                w.empty("i", &[]);
            }
            if font.strike {
                w.empty("strike", &[]);
            }
            if font.underline {
                w.empty("u", &[]);
            }
            w.empty("sz", &[("val", &number(f64::from(font.size)))]);
            match font.color {
                Some(color) => colored(&mut w, "color", color),
                None => w.empty("color", &[("theme", "1")]),
            }
            w.empty("name", &[("val", &font.name)]);
            w.empty("family", &[("val", "2")]);
            w.close("font");
        }
        w.close("fonts");
        w.open("fills", &[("count", &self.fills.len().to_string())]);
        for (i, fill) in self.fills.iter().enumerate() {
            w.open("fill", &[]);
            match (i, fill) {
                (0, _) => w.empty("patternFill", &[("patternType", "none")]),
                (1, _) => w.empty("patternFill", &[("patternType", "gray125")]),
                (_, Some(color)) => {
                    w.open("patternFill", &[("patternType", "solid")]);
                    colored(&mut w, "fgColor", *color);
                    w.empty("bgColor", &[("indexed", "64")]);
                    w.close("patternFill");
                }
                (_, None) => w.empty("patternFill", &[("patternType", "none")]),
            }
            w.close("fill");
        }
        w.close("fills");
        w.open("borders", &[("count", &self.borders.len().to_string())]);
        for borders in &self.borders {
            w.open("border", &[]);
            for (name, side) in [
                ("left", borders.left),
                ("right", borders.right),
                ("top", borders.top),
                ("bottom", borders.bottom),
            ] {
                border_side(&mut w, name, side);
            }
            w.empty("diagonal", &[]);
            w.close("border");
        }
        w.close("borders");
        w.open("cellStyleXfs", &[("count", "1")]);
        w.empty(
            "xf",
            &[
                ("numFmtId", "0"),
                ("fontId", "0"),
                ("fillId", "0"),
                ("borderId", "0"),
            ],
        );
        w.close("cellStyleXfs");
        w.open("cellXfs", &[("count", &self.xfs.len().to_string())]);
        for (format, font, fill, border, style) in &self.xfs {
            let (format, font, fill, border) = (
                format.to_string(),
                font.to_string(),
                fill.to_string(),
                border.to_string(),
            );
            let mut attrs = vec![
                ("numFmtId", format.as_str()),
                ("fontId", font.as_str()),
                ("fillId", fill.as_str()),
                ("borderId", border.as_str()),
                ("xfId", "0"),
            ];
            if format != "0" {
                attrs.push(("applyNumberFormat", "1"));
            }
            if font != "0" {
                attrs.push(("applyFont", "1"));
            }
            if fill != "0" {
                attrs.push(("applyFill", "1"));
            }
            if border != "0" {
                attrs.push(("applyBorder", "1"));
            }
            let horizontal = match style.h_align {
                HAlign::General => None,
                HAlign::Left => Some("left"),
                HAlign::Center => Some("center"),
                HAlign::Right => Some("right"),
                HAlign::Fill => Some("fill"),
                HAlign::Justify => Some("justify"),
                HAlign::CenterAcross => Some("centerContinuous"),
            };
            let vertical = match style.v_align {
                VAlign::Bottom => None,
                VAlign::Center => Some("center"),
                VAlign::Top => Some("top"),
            };
            let aligned = horizontal.is_some() || vertical.is_some() || style.wrap;
            if aligned {
                attrs.push(("applyAlignment", "1"));
                w.open("xf", &attrs);
                let mut align = Vec::new();
                if let Some(h) = horizontal {
                    align.push(("horizontal", h));
                }
                if let Some(v) = vertical {
                    align.push(("vertical", v));
                }
                if style.wrap {
                    align.push(("wrapText", "1"));
                }
                w.empty("alignment", &align);
                w.close("xf");
            } else {
                w.empty("xf", &attrs);
            }
        }
        w.close("cellXfs");
        w.open("cellStyles", &[("count", "1")]);
        w.empty(
            "cellStyle",
            &[("name", "Normal"), ("xfId", "0"), ("builtinId", "0")],
        );
        w.close("cellStyles");
        if colors.is_empty() {
            w.empty("dxfs", &[("count", "0")]);
        } else {
            w.open("dxfs", &[("count", &colors.len().to_string())]);
            for c in colors {
                w.open("dxf", &[]);
                w.open("fill", &[]);
                w.open("patternFill", &[]);
                w.empty("bgColor", &[("rgb", &format!("FF{c:06X}"))]);
                w.close("patternFill");
                w.close("fill");
                w.close("dxf");
            }
            w.close("dxfs");
        }
        w.empty(
            "tableStyles",
            &[
                ("count", "0"),
                ("defaultTableStyle", "TableStyleMedium2"),
                ("defaultPivotStyle", "PivotStyleLight16"),
            ],
        );
        w.close("styleSheet");
        w.finish()
    }
}

fn border_side(w: &mut Writer, name: &str, side: Option<BorderLine>) {
    match side {
        None => w.empty(name, &[]),
        Some(line) => {
            w.open(name, &[("style", border_style_name(line.kind))]);
            match line.color {
                Some(color) => colored(w, "color", color),
                None => w.empty("color", &[("indexed", "64")]),
            }
            w.close(name);
        }
    }
}

#[derive(Default)]
struct SharedStrings<'book> {
    list: Vec<&'book str>,
    index: HashMap<&'book str, usize>,
    count: usize,
}

impl<'book> SharedStrings<'book> {
    fn add(&mut self, text: &'book str) -> usize {
        self.count += 1;
        *self.index.entry(text).or_insert_with(|| {
            self.list.push(text);
            self.list.len() - 1
        })
    }

    fn write(&self) -> String {
        let mut w = Writer::new();
        w.open(
            "sst",
            &[
                ("xmlns", MAIN_NS),
                ("count", &self.count.to_string()),
                ("uniqueCount", &self.list.len().to_string()),
            ],
        );
        for text in &self.list {
            w.open("si", &[]);
            let preserve = text.starts_with(char::is_whitespace)
                || text.ends_with(char::is_whitespace)
                || text.contains('\n');
            let attrs = if preserve {
                &[("xml:space", "preserve")][..]
            } else {
                &[]
            };
            w.text_element("t", attrs, &encode(text));
            w.close("si");
        }
        w.close("sst");
        w.finish()
    }
}

/// A number as SpreadsheetML writes it.
pub(crate) fn number(n: f64) -> String {
    let abs = n.abs();
    if n != 0.0 && !(1e-5..1e15).contains(&abs) {
        format!("{n:E}")
    } else {
        format!("{n}")
    }
}

/// A sheet's part. Without `strings`, its cells and rows are left out, for
/// one that is put into a file with others.
fn worksheet<'book>(
    workbook: &'book Workbook,
    sheet: &'book Sheet,
    active: bool,
    cells: Option<&mut CellWriter<'book, '_>>,
) -> String {
    let props = sheet.props();
    let mut w = Writer::new();
    w.open("worksheet", &[("xmlns", MAIN_NS), ("xmlns:r", REL_NS)]);
    let fit = matches!(props.page.scale, PageScale::FitTo { .. });
    if props.tab_color.is_some() || fit {
        w.open("sheetPr", &[]);
        if let Some(color) = props.tab_color {
            colored(&mut w, "tabColor", color);
        }
        if fit {
            w.empty("pageSetUpPr", &[("fitToPage", "1")]);
        }
        w.close("sheetPr");
    }
    let used = workbook.used_range(sheet.id());
    let dimension = used.map_or_else(|| "A1".to_owned(), array_range);
    w.empty("dimension", &[("ref", &dimension)]);
    w.open("sheetViews", &[]);
    let mut view = vec![("workbookViewId", "0")];
    if active {
        view.push(("tabSelected", "1"));
    }
    if props.gridlines_hidden {
        view.push(("showGridLines", "0"));
    }
    if props.headings_hidden {
        view.push(("showRowColHeaders", "0"));
    }
    let zoom = props.zoom.map(|percent| percent.to_string());
    if let Some(zoom) = &zoom {
        // Excel writes the zoom of the normal view both ways.
        view.push(("zoomScale", zoom));
        view.push(("zoomScaleNormal", zoom));
    }
    match props.frozen {
        Some(at) => {
            w.open("sheetView", &view);
            let (x, y) = (at.col.to_string(), at.row.to_string());
            let pane = match (at.row > 0, at.col > 0) {
                (true, true) => "bottomRight",
                (true, false) => "bottomLeft",
                _ => "topRight",
            };
            let top_left = at.to_string();
            let mut attrs = Vec::new();
            if at.col > 0 {
                attrs.push(("xSplit", x.as_str()));
            }
            if at.row > 0 {
                attrs.push(("ySplit", y.as_str()));
            }
            attrs.extend([
                ("topLeftCell", top_left.as_str()),
                ("activePane", pane),
                ("state", "frozen"),
            ]);
            w.empty("pane", &attrs);
            w.empty("selection", &[("pane", pane)]);
            w.close("sheetView");
        }
        None => w.empty("sheetView", &view),
    }
    w.close("sheetViews");
    w.empty("sheetFormatPr", &[("defaultRowHeight", "15")]);
    if !props.columns.is_empty() {
        w.open("cols", &[]);
        // Runs of columns with the same width share one element.
        let mut runs: Vec<(u32, u32, f64)> = Vec::new();
        for (&col, &width) in &props.columns {
            match runs.last_mut() {
                Some(last) if last.1 + 1 == col && last.2 == width => last.1 = col,
                _ => runs.push((col, col, width)),
            }
        }
        for (min, max, width) in runs {
            let (min, max, width) = ((min + 1).to_string(), (max + 1).to_string(), number(width));
            let mut attrs = vec![
                ("min", min.as_str()),
                ("max", max.as_str()),
                ("width", width.as_str()),
                ("customWidth", "1"),
            ];
            if width == "0" {
                attrs.push(("hidden", "1"));
            }
            w.empty("col", &attrs);
        }
        w.close("cols");
    }
    match cells {
        Some(cells) => write_cells(&mut w, sheet, cells),
        None => w.empty("sheetData", &[]),
    }
    if let Some(filter) = &props.filter {
        write_auto_filter(&mut w, filter);
    }
    if !props.merges.is_empty() {
        w.open("mergeCells", &[("count", &props.merges.len().to_string())]);
        for merge in &props.merges {
            w.empty(
                "mergeCell",
                &[("ref", &format!("{}:{}", merge.start, merge.end))],
            );
        }
        w.close("mergeCells");
    }
    if !props.highlights.is_empty() {
        let colors = highlight_colors(workbook);
        for (i, rule) in props.highlights.iter().enumerate() {
            let id = colors.binary_search(&rule.rgb).unwrap();
            w.open(
                "conditionalFormatting",
                &[("sqref", &format!("{}:{}", rule.range.start, rule.range.end))],
            );
            w.open(
                "cfRule",
                &[
                    ("type", "cellIs"),
                    ("operator", rule.comparison.operator()),
                    ("dxfId", &id.to_string()),
                    ("priority", &(i + 1).to_string()),
                ],
            );
            w.text_element("formula", &[], &rule.threshold.to_string());
            w.close("cfRule");
            w.close("conditionalFormatting");
        }
    }
    for (i, rule) in props.visuals.iter().enumerate() {
        w.open(
            "conditionalFormatting",
            &[("sqref", &format!("{}:{}", rule.range.start, rule.range.end))],
        );
        crate::visuals::write(&mut w, rule.visual, (i + 1 + props.highlights.len()) as u64);
        w.close("conditionalFormatting");
    }
    if props.page.gridlines {
        w.empty("printOptions", &[("gridLines", "1")]);
    }
    w.empty(
        "pageMargins",
        &[
            ("left", "0.7"),
            ("right", "0.7"),
            ("top", "0.75"),
            ("bottom", "0.75"),
            ("header", "0.3"),
            ("footer", "0.3"),
        ],
    );
    if !props.page.is_default() {
        let paper = props.page.paper.xlsx_code().to_string();
        let orientation = if props.page.landscape {
            "landscape"
        } else {
            "portrait"
        };
        let mut attrs = vec![
            ("paperSize", paper),
            ("orientation", orientation.to_owned()),
        ];
        match props.page.scale {
            PageScale::Percent(percent) => attrs.push(("scale", percent.to_string())),
            PageScale::FitTo { wide, tall } => {
                attrs.push(("fitToWidth", wide.to_string()));
                attrs.push(("fitToHeight", tall.to_string()));
            }
        }
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        w.empty("pageSetup", &attrs);
    }
    w.close("worksheet");
    w.finish()
}

/// The part of a new sheet for a file that has others, with no cells yet.
pub(crate) fn blank_sheet(workbook: &Workbook, sheet: &Sheet) -> String {
    worksheet(workbook, sheet, false, None)
}

/// The part with the formats of a workbook that has none.
pub(crate) fn blank_styles() -> String {
    Styles::new(&[CellStyle::default()]).write()
}

/// Writes the cells of a sheet.
struct CellWriter<'book, 'writer> {
    workbook: &'book Workbook,
    strings: &'writer mut SharedStrings<'book>,
    /// Whether one of them has a formula marked as one that may spill.
    spills: bool,
}

fn write_cells<'book>(w: &mut Writer, sheet: &'book Sheet, cells: &mut CellWriter<'book, '_>) {
    let props = sheet.props();
    w.open("sheetData", &[]);
    let mut spilled = spilled(cells.workbook, sheet).into_iter().peekable();
    let mut held = sheet.cells().peekable();
    // Everything there is to write, row by row.
    let all = std::iter::from_fn(|| {
        let first = held.peek().map(|(at, _)| *at);
        let other = spilled.peek().map(|(at, _)| *at);
        let at = first.into_iter().chain(other).min()?;
        let cell = held.next_if(|(there, _)| *there == at);
        let value = spilled.next_if(|(there, _)| *there == at);
        Some((
            at,
            cell.map(|(_, cell)| cell),
            value.map(|(_, value)| value),
        ))
    });
    let mut all = all.peekable();
    let mut others: Vec<u32> = props.rows.keys().copied().collect();
    let filtered = props.filter.as_ref().map(|filter| &filter.hidden);
    others.extend(filtered.into_iter().flatten().copied());
    others.sort_unstable();
    others.dedup();
    let mut others = others.into_iter().peekable();
    loop {
        let next = all.peek().map(|(at, ..)| at.row);
        let Some(row) = next.into_iter().chain(others.peek().copied()).min() else {
            break;
        };
        others.next_if_eq(&row);
        let r = (row + 1).to_string();
        let height = props.rows.get(&row).map(|h| number(*h));
        let mut attrs = vec![("r", r.as_str())];
        if let Some(height) = &height {
            attrs.push(("ht", height));
            attrs.push(("customHeight", "1"));
            if height == "0" {
                attrs.push(("hidden", "1"));
            }
        }
        if sheet.filtered_out(row) && height.as_deref() != Some("0") {
            attrs.push(("hidden", "1"));
        }
        if next != Some(row) {
            w.empty("row", &attrs);
            continue;
        }
        w.open("row", &attrs);
        while let Some((at, cell, spilled)) = all.next_if(|(at, ..)| at.row == row) {
            cells.write(w, sheet, at, cell, spilled);
        }
        w.close("row");
    }
    w.close("sheetData");
}

/// What the formulas of a sheet show in other cells than their own.
pub(crate) fn spilled(workbook: &Workbook, sheet: &Sheet) -> BTreeMap<CellRef, Value> {
    let mut found = BTreeMap::new();
    for range in workbook.spills(sheet.id()) {
        for at in range.iter().skip(1) {
            found.insert(at, workbook.value(sheet.id(), at));
        }
    }
    found
}

impl<'book> CellWriter<'book, '_> {
    fn write(
        &mut self,
        w: &mut Writer,
        sheet: &Sheet,
        at: CellRef,
        cell: Option<&'book Cell>,
        spilled: Option<Value>,
    ) {
        let place = format!("{}{}", column_name(at.col), at.row + 1);
        let style = cell
            .filter(|c| !c.style.is_default())
            .map(|c| c.style.0.to_string());
        let mut attrs = vec![("r", place.as_str())];
        if let Some(style) = &style {
            attrs.push(("s", style));
        }
        let (formula, value) = match cell.map(|cell| &cell.content) {
            Some(CellContent::Formula { cached, .. }) => {
                (self.workbook.file_formula(sheet.id(), at), cached)
            }
            None | Some(CellContent::Value(Value::Empty)) => {
                (None, spilled.as_ref().unwrap_or(&Value::Empty))
            }
            Some(CellContent::Value(Value::Text(text))) => {
                attrs.push(("t", "s"));
                w.open("c", &attrs);
                w.text_element("v", &[], &self.strings.add(text).to_string());
                w.close("c");
                return;
            }
            Some(CellContent::Value(value)) => (None, value),
        };
        let (kind, value) = file_value(value, formula.is_some());
        if let Some(kind) = kind {
            attrs.push(("t", kind));
        }
        if formula.is_none() && value.is_none() {
            w.empty("c", &attrs);
            return;
        }
        let array = formula.as_ref().and_then(|formula| formula.array);
        if array.is_some_and(|array| array.dynamic) {
            self.spills = true;
            attrs.push(("cm", "1"));
        }
        w.open("c", &attrs);
        if let Some(formula) = formula {
            let range = array.map(|array| array_range(array.range));
            let attrs = match &range {
                Some(range) => vec![("t", "array"), ("ref", range.as_str())],
                None => Vec::new(),
            };
            w.text_element("f", &attrs, &formula.text);
        }
        if let Some(value) = value {
            w.text_element("v", &[], &value);
        }
        w.close("c");
    }
}

/// The cells an array formula fills, as its `ref`.
pub(crate) fn array_range(range: CellRange) -> String {
    if range.len() == 1 {
        range.start.to_string()
    } else {
        format!("{}:{}", range.start, range.end)
    }
}

/// The type of a value that is not in the list of strings, and the value.
pub(crate) fn file_value(value: &Value, formula: bool) -> (Option<&'static str>, Option<String>) {
    match value {
        Value::Number(n) => (None, Some(number(*n))),
        Value::Text(text) => (Some("str"), Some(encode(text).into_owned())),
        Value::Bool(b) => (Some("b"), Some(if *b { "1" } else { "0" }.to_owned())),
        Value::Empty => (None, None),
        Value::Error(CellError::Circular) if formula => (None, None),
        Value::Error(error) => (Some("e"), Some(error_text(*error).to_owned())),
    }
}

/// The attributes of `calcPr` that say how a workbook is calculated; those
/// that say nothing special are left out.
pub(crate) fn calculation(options: &Calculation) -> [(&'static str, Option<String>); 6] {
    let usual = Calculation::default();
    let on = |on: bool| on.then(|| "1".to_owned());
    [
        ("calcMode", options.manual.then(|| "manual".to_owned())),
        // By hand, Excel is not to do it on opening either.
        ("fullCalcOnLoad", on(!options.manual)),
        (
            "iterateCount",
            (options.iterations != usual.iterations).then(|| options.iterations.to_string()),
        ),
        ("iterate", on(options.iterate)),
        (
            "iterateDelta",
            (options.least_change != usual.least_change).then(|| number(options.least_change)),
        ),
        (
            "calcOnSave",
            (!options.before_saving).then(|| "0".to_owned()),
        ),
    ]
}

pub(crate) fn error_text(error: CellError) -> &'static str {
    match error {
        CellError::Circular => "#VALUE!",
        other => other.as_str(),
    }
}

fn highlight_colors(book: &Workbook) -> Vec<u32> {
    let mut colors = book
        .sheets()
        .iter()
        .flat_map(|s| s.props().highlights.iter().map(|h| h.rgb))
        .collect::<Vec<_>>();
    colors.sort_unstable();
    colors.dedup();
    colors
}
