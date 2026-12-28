//! Reading an XLSX package into a workbook.

use crate::XlsxError;
use crate::arrays::{Filled, Marks, meant};
use crate::colors::{Colors, theme_colors};
use crate::vocab::{PORTABLE_FORMATS, border_kind, border_style_name, builtin_format};
use crate::xstring::decode;
use kernova_ooxml::package::{Relationship, rel_type};
use kernova_ooxml::xml::{Element, parse_with};
use kernova_ooxml::{Package, is_legacy_office};
use kernova_sheet::format::Dates;
use kernova_sheet::formula::{Names, offset_text, parse};
use kernova_sheet::{
    AutoFilter, BorderLine, Borders, Calculation, Cell, CellContent, CellError, CellRange, CellRef,
    CellStyle, Color, ColumnFilter, Condition, Extent, FilterOp, HAlign, Metadata, PageScale,
    Paper, SheetProps, StyleId, Theme, VAlign, Value, Workbook, WorkbookBuilder, is_evaluable,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};

/// The most shared strings a workbook may have.
const MAX_SHARED_STRINGS: usize = 5_000_000;
/// The most cells one sheet may have.
const MAX_CELLS_PER_SHEET: usize = 5_000_000;
/// The most cells the whole workbook may have.
const MAX_CELLS: usize = 20_000_000;
/// The most bytes all parts may unpack to.
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// The most bytes the texts and formulas of all cells may come to. Cells
/// share a text and a formula in the file, so a small file can ask for a
/// lot of them.
const MAX_CELL_TEXT: i64 = 512 * 1024 * 1024;
/// The most styles a workbook may have, as in Excel.
const MAX_STYLES: usize = 65_000;

/// What to tell about the file: how Kernova shows it otherwise than Excel,
/// once for each kind, and what it does not show, counted.
#[derive(Default)]
struct Warnings {
    list: Vec<(&'static str, String)>,
    /// Name, what it is counted in, and how many.
    kept: Vec<(&'static str, &'static str, usize)>,
}

impl Warnings {
    fn add(&mut self, kind: &'static str, message: impl Into<String>) {
        if !self.list.iter().any(|(known, _)| *known == kind) {
            self.list.push((kind, message.into()));
        }
    }

    /// Notes `count` things Kernova does not show. They stay in the file.
    fn keep(&mut self, name: &'static str, unit: &'static str, count: usize) {
        if count == 0 {
            return;
        }
        match self.kept.iter_mut().find(|(known, _, _)| *known == name) {
            Some((_, _, known)) => *known += count,
            None => self.kept.push((name, unit, count)),
        }
    }

    /// Takes in what was found in one of the sheets.
    fn merge(&mut self, other: Warnings) {
        for (kind, message) in other.list {
            self.add(kind, message);
        }
        for (name, unit, count) in other.kept {
            self.keep(name, unit, count);
        }
    }

    /// The things that do not show, those missed most first.
    fn kept(&self) -> Vec<String> {
        const ORDER: [&str; 9] = [
            "宏（不会运行）",
            "图表",
            "图表工作表",
            "数据透视表",
            "切片器和日程表",
            "图片",
            "形状和文本框",
            "批注",
            "条件格式",
        ];
        let place = |name: &str| ORDER.iter().position(|known| *known == name);
        let mut kept = self.kept.clone();
        kept.sort_by_key(|(name, _, _)| place(name).unwrap_or(ORDER.len()));
        kept.iter()
            .map(|(name, unit, count)| match *unit {
                "" => (*name).to_owned(),
                unit => format!("{name} {count} {unit}"),
            })
            .collect()
    }
}

struct Reader<'a> {
    package: Package<'a>,
    bytes: u64,
}

impl Reader<'_> {
    fn bytes(&mut self, part: &str) -> Result<Option<Vec<u8>>, XlsxError> {
        let Some(data) = self.package.read(part)? else {
            return Ok(None);
        };
        self.bytes += data.len() as u64;
        if self.bytes > MAX_TOTAL_BYTES {
            return Err(XlsxError::TooLarge(part.to_owned()));
        }
        Ok(Some(data))
    }

    fn xml(&mut self, part: &str) -> Result<Option<Element>, XlsxError> {
        let Some(data) = self.bytes(part)? else {
            return Ok(None);
        };
        kernova_ooxml::xml::parse(&data)
            .map(Some)
            .map_err(|message| XlsxError::Xml {
                part: part.to_owned(),
                message,
            })
    }
}

impl Reader<'_> {
    /// Counts what the parts of a sheet hold that Kernova does not show. One
    /// that cannot be read is no reason not to open the workbook.
    fn note_parts(
        &mut self,
        rels: &[Relationship],
        warnings: &mut Warnings,
        builder: &mut WorkbookBuilder,
        index: usize,
    ) {
        for rel in rels.iter().filter(|rel| !rel.external) {
            let kind = rel.kind.rsplit('/').next().unwrap_or_default();
            if kind == "pivotTable" {
                warnings.keep("数据透视表", "个", 1);
            }
            if !matches!(kind, "comments" | "drawing") {
                continue;
            }
            let Ok(Some(part)) = self.xml(&rel.target) else {
                continue;
            };
            if kind == "comments" {
                let count = part
                    .child("x:commentList")
                    .map_or(0, |list| list.children_named("x:comment").count());
                warnings.keep("批注", "条", count);
                continue;
            }
            for anchor in part.elements() {
                if let Some(o) = crate::chart_objects::read(anchor) {
                    builder.object(index, o);
                    continue;
                }
                let (name, unit) = drawn(anchor);
                warnings.keep(name, unit, 1);
            }
        }
    }
}

/// What is drawn at a place on a sheet.
fn drawn(anchor: &Element) -> (&'static str, &'static str) {
    fn holds(elem: &Element, names: &[&str]) -> bool {
        names.contains(&&*elem.name) || elem.elements().any(|child| holds(child, names))
    }
    for (names, name, unit) in [
        (&["c:chart", "cx:chart"][..], "图表", "个"),
        (&["sle:slicer", "tsle:timeslicer"], "切片器和日程表", "个"),
        (&["dgm:relIds"], "SmartArt 图形", "个"),
        (&["xdr:sp", "xdr:cxnSp"], "形状和文本框", "个"),
        (&["xdr:pic"], "图片", "张"),
    ] {
        if holds(anchor, names) {
            return (name, unit);
        }
    }
    ("其他图形", "个")
}

/// A workbook read from a file, and where in the file it came from.
pub(crate) struct Read {
    pub workbook: Workbook,
    pub warnings: Vec<String>,
    pub kept: Vec<String>,
    /// The main part.
    pub main: String,
    /// The worksheets, in the order of the workbook's sheets.
    pub sheets: Vec<SheetPart>,
    pub styles: Option<String>,
    pub strings: Option<String>,
    /// The part that says which formulas spill, and what it says.
    pub metadata: Option<String>,
    pub marks: Marks,
    /// The workbook's style for each cell format of the file.
    pub formats: Vec<StyleId>,
    /// Whether it has a theme, whose colours formats may name.
    pub has_theme: bool,
}

pub(crate) struct SheetPart {
    pub part: String,
    /// Its place among all the file's sheets, those Kernova does not read
    /// included.
    pub tab: usize,
}

pub(crate) fn import(bytes: &[u8]) -> Result<Read, XlsxError> {
    if is_legacy_office(bytes) {
        return Err(XlsxError::Invalid(
            "这是旧版 Excel 97-2003 工作簿（.xls），或者是设有打开密码的 Excel 文件。Kernova 只能打开 .xlsx 格式的工作簿：请先在 Excel 或 WPS 中去掉密码，或者另存为 .xlsx。".into(),
        ));
    }
    let package = Package::open(bytes)?;
    let mut reader = Reader { package, bytes: 0 };
    let mut warnings = Warnings::default();
    let root = reader.package.relationships("")?;
    let main = root
        .part_of_type(rel_type::OFFICE_DOCUMENT)
        .map(str::to_owned)
        .unwrap_or_else(|| "xl/workbook.xml".to_owned());
    if main.to_ascii_lowercase().ends_with(".bin") {
        return Err(XlsxError::Invalid(
            "这是 Excel 二进制工作簿（.xlsb），Kernova 暂不支持。请在 Excel 中另存为 .xlsx 后再打开。".into(),
        ));
    }
    if reader.package.has_part("xl/vbaProject.bin") {
        warnings.keep("宏（不会运行）", "", 1);
    }
    let Some(workbook_xml) = reader.xml(&main)? else {
        return Err(XlsxError::Invalid(
            "这个文件不是 Excel 工作簿（.xlsx）：其中没有工作簿部分。".into(),
        ));
    };
    if !workbook_xml.is("x:workbook") {
        return Err(XlsxError::Invalid(
            "这个文件不是 Excel 工作簿（.xlsx）：主体部分不是工作簿。".into(),
        ));
    }
    let rels = reader.package.relationships(&main)?;
    let theme = match rels.part_of_type(rel_type::THEME).map(str::to_owned) {
        Some(part) => reader.xml(&part)?,
        None => None,
    };
    let has_theme = theme.is_some();
    // Its colours; its fonts are not read yet.
    let theme = Theme {
        colors: theme.as_ref().map(theme_colors).unwrap_or_default(),
        ..Theme::default()
    };
    let mut builder = Workbook::builder();
    let mut pending_pivots = Vec::new();
    let styles_part = rels.part_of_type(rel_type::STYLES).map(str::to_owned);
    let styles_xml = match &styles_part {
        Some(part) => reader.xml(part)?,
        None => None,
    };
    let colors = Colors::new(&theme, styles_xml.as_ref());
    builder.theme(theme);
    let formats = match &styles_xml {
        Some(styles) => read_styles(styles, &colors, &mut builder, &mut warnings),
        None => Formats::default(),
    };
    let strings_part = rels
        .part_of_type(rel_type::SHARED_STRINGS)
        .map(str::to_owned);
    let strings = match &strings_part {
        Some(part) => match reader.xml(part)? {
            Some(sst) => read_shared_strings(&sst, &mut warnings)?,
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    if let Some(core) = reader.xml("docProps/core.xml")? {
        builder.meta(read_core(&core));
    }
    // 定义的名称 of the whole workbook; Excel's own (_xlnm.), hidden ones
    // and those of one sheet are not Kernova's.
    if let Some(names) = workbook_xml.child("x:definedNames") {
        for defined in names.children_named("x:definedName") {
            let name = defined.attr("name").unwrap_or_default();
            let hidden = defined
                .attr("hidden")
                .is_some_and(|v| v == "1" || v == "true");
            if name.starts_with("_xlnm.") || hidden {
                continue;
            }
            if defined.attr("localSheetId").is_some() {
                warnings.add(
                    "sheet-names",
                    "只用于一张工作表的定义名称 Kernova 还不认得，用到它们的公式显示文件里存着的结果。",
                );
                continue;
            }
            let text = defined.text();
            let text = parse(&text).map_or(text.clone(), |expr| expr.to_text());
            if !builder.name(name, &text) {
                warnings.add(
                    "names",
                    "有的定义名称 Kernova 不认得，用到它们的公式显示文件里存着的结果。",
                );
            }
        }
    }
    let (calculation, keep) = read_calculation(&workbook_xml);
    builder.calculation(calculation);
    let metadata_part = rels.part_of_type("/sheetMetadata").map(str::to_owned);
    let marks = match &metadata_part {
        Some(part) => Marks::read(reader.xml(part)?.as_ref()),
        None => Marks::default(),
    };
    let names = builder.names().clone();
    if workbook_xml.child("x:externalReferences").is_some() {
        warnings.add(
            "external",
            "有公式引用了别的工作簿。Kernova 不去读那些文件，显示这个文件里存着的结果。",
        );
    }
    let active_tab: usize = workbook_xml
        .child("x:bookViews")
        .and_then(|v| v.child("x:workbookView"))
        .and_then(|v| v.attr("activeTab"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let sheets: Vec<Element> = workbook_xml
        .child("x:sheets")
        .map(|s| s.children_named("x:sheet").cloned().collect())
        .unwrap_or_default();
    let mut found = Vec::new();
    for (tab, entry) in sheets.iter().enumerate() {
        let Some(rel) = entry.attr("r:id").and_then(|id| rels.by_id(id)) else {
            continue;
        };
        if rel.kind.ends_with("/chartsheet") {
            warnings.keep("图表工作表", "张", 1);
        } else if !rel.kind.ends_with(rel_type::WORKSHEET) {
            warnings.keep("宏表和对话框工作表", "张", 1);
        } else {
            found.push((tab, entry, rel.target.clone()));
        }
    }
    let sheet_names: Vec<_> = found
        .iter()
        .map(|(_, entry, _)| entry.attr("name").unwrap_or("").to_owned())
        .collect();
    let text_left = AtomicI64::new(MAX_CELL_TEXT);
    let highlight_colors: Vec<Option<u32>> = styles_xml
        .as_ref()
        .and_then(|s| s.child("x:dxfs"))
        .into_iter()
        .flat_map(|dxfs| dxfs.children_named("x:dxf"))
        .map(|dxf| {
            let p = dxf.child("x:fill")?.child("x:patternFill")?;
            let color = p
                .child("x:bgColor")
                .or_else(|| p.child("x:fgColor"))?
                .attr("rgb")?;
            u32::from_str_radix(color, 16).ok().map(|v| v & 0xffffff)
        })
        .collect();
    let shared = Shared {
        highlight_colors: &highlight_colors,
        strings: &strings,
        formats: &formats,
        colors: &colors,
        from_1904: calculation.from_1904,
        text_left: &text_left,
        names: &names,
        marks: &marks,
        keep,
    };
    let mut total_cells = 0usize;
    let mut active = 0usize;
    let mut parts = Vec::new();
    // Several sheets at a time, each on a thread of its own.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    for group in found.chunks(threads) {
        let mut data = Vec::new();
        for (_, _, part) in group {
            data.push(reader.bytes(part)?);
        }
        let read: Vec<Option<Result<SheetRead, XlsxError>>> = std::thread::scope(|scope| {
            let running: Vec<_> = group
                .iter()
                .zip(&data)
                .map(|((_, _, part), bytes)| {
                    let bytes = bytes.as_deref()?;
                    Some(scope.spawn(move || read_sheet(part, bytes, shared)))
                })
                .collect();
            running
                .into_iter()
                .map(|thread| match thread?.join() {
                    Ok(read) => Some(read),
                    Err(panic) => std::panic::resume_unwind(panic),
                })
                .collect()
        });
        for ((tab, entry, part), read) in group.iter().zip(read) {
            let Some(read) = read else {
                warnings.add("missing", "文件里缺了有的工作表，打不开，已跳过。");
                continue;
            };
            let SheetRead {
                mut props,
                cells,
                several,
                results,
                warnings: noted,
            } = read?;
            warnings.merge(noted);
            if let Some(area) = print_area(&workbook_xml, *tab) {
                props.page.print_area = Some(area);
            }
            total_cells += cells.len();
            if total_cells > MAX_CELLS {
                return Err(XlsxError::TooLarge(part.clone()));
            }
            let sheet_rels = reader.package.relationships(part)?;
            props.name = entry.attr("name").unwrap_or("").to_owned();
            props.hidden = matches!(entry.attr("state"), Some("hidden" | "veryHidden"));
            let mut sheet_rels = sheet_rels;
            for rel in sheet_rels
                .list
                .iter()
                .filter(|r| !r.external && r.kind.ends_with("/table"))
            {
                if let Ok(Some(xml)) = reader.xml(&rel.target)
                    && let Some(table) = crate::table_objects::parse(&xml)
                {
                    props.tables.push(table);
                }
            }
            let links: Vec<_> = sheet_rels
                .list
                .iter()
                .filter(|r| !r.external && r.kind.ends_with("/pivotTable"))
                .collect();
            if links.len() == 1
                && let Ok(Some(t)) = reader.xml(&links[0].target)
                && let Ok(rels) = reader.package.relationships(&links[0].target)
                && let Some(cache) = rels.part_of_type("/pivotCacheDefinition")
                && let Ok(Some(def)) = reader.xml(cache)
                && let Some((p, area, formula)) = crate::pivots::parse(&t, &def, &sheet_names)
                && p.source.0 != builder.sheet_count() as u64 + 1
                && !cells
                    .iter()
                    .any(|(at, c)| area.contains(*at) && c.formula_text().is_some())
            {
                pending_pivots.push((builder.sheet_count(), p, area, formula));
                sheet_rels.list.retain(|r| !r.kind.ends_with("/pivotTable"));
            }
            let index = builder.sheet(props, cells);
            reader.note_parts(&sheet_rels.list, &mut warnings, &mut builder, index);
            builder.several(index, several);
            if keep {
                builder.results(index, results);
            }
            parts.push(SheetPart {
                part: part.clone(),
                tab: *tab,
            });
            if *tab == active_tab {
                active = index;
            }
        }
    }
    if builder.sheet_count() == 0 {
        return Err(XlsxError::Invalid(
            "这个 Excel 工作簿中没有 Kernova 能打开的工作表。".into(),
        ));
    }
    builder.active(active);
    let mut workbook = builder.build();
    for (index, p, area, formula) in pending_pivots {
        let out = workbook.sheets()[index].id();
        if !crate::pivots::restore(&mut workbook, out, p, area, &formula)? {
            warnings.keep("数据透视表", "个", 1);
        }
    }
    Ok(Read {
        workbook,
        kept: warnings.kept(),
        warnings: warnings.list.into_iter().map(|(_, text)| text).collect(),
        main,
        sheets: parts,
        styles: styles_part,
        strings: strings_part,
        metadata: metadata_part,
        marks,
        formats: formats.styles,
        has_theme,
    })
}

/// The cell formats of a file, by their place in it.
#[derive(Default)]
struct Formats {
    styles: Vec<StyleId>,
    /// Whether an empty cell with the format shows nothing.
    blank: Vec<bool>,
}

/// When the file wants its formulas calculated, and what is to become of
/// those that go round in a circle. Also whether they show what the file has
/// for them until someone calculates it by hand.
fn read_calculation(workbook: &Element) -> (Calculation, bool) {
    let from_1904 = workbook
        .child("x:workbookPr")
        .and_then(|properties| properties.attr("date1904"))
        .is_some_and(|value| value == "1" || value == "true");
    let usual = Calculation {
        from_1904,
        ..Calculation::default()
    };
    let Some(calc) = workbook.child("x:calcPr") else {
        return (usual, false);
    };
    let is = |name: &str, usual: bool| match calc.attr(name) {
        Some(value) => value == "1" || value == "true",
        None => usual,
    };
    let manual = calc.attr("calcMode") == Some("manual");
    let calculation = Calculation {
        manual,
        before_saving: is("calcOnSave", usual.before_saving),
        iterate: is("iterate", usual.iterate),
        iterations: calc
            .attr("iterateCount")
            .and_then(|count| count.parse().ok())
            .unwrap_or(usual.iterations),
        least_change: calc
            .attr("iterateDelta")
            .and_then(|change| change.parse().ok())
            .unwrap_or(usual.least_change),
        ..usual
    };
    (calculation, manual && !is("fullCalcOnLoad", false))
}

fn read_core(core: &Element) -> Metadata {
    let get = |name: &str| {
        core.child(name)
            .map(|e| e.text())
            .filter(|t| !t.trim().is_empty())
    };
    Metadata {
        title: get("dc:title"),
        author: get("dc:creator"),
        subject: get("dc:subject"),
        keywords: get("cp:keywords"),
        description: get("dc:description"),
    }
}

fn flag(element: Option<&Element>) -> bool {
    element.is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false" | "none")))
}

/// Whether a font, a fill, a border and a cell format hold nothing but what
/// a [`CellStyle`] does, written as Kernova writes it. Of a format that
/// holds more, the style remembers which it was.
struct Plain;

impl Plain {
    fn color(color: &Element) -> bool {
        match color.attrs.as_slice() {
            [(name, value)] => match name.as_str() {
                "rgb" => value.len() == 8 && value.starts_with("FF"),
                "theme" => value == "1",
                "indexed" => value == "64",
                _ => false,
            },
            _ => false,
        }
    }

    fn font(font: &Element) -> bool {
        font.elements().all(|e| match e.name.as_str() {
            "x:b" | "x:i" | "x:strike" => e.attrs.is_empty(),
            "x:u" => e.attrs.is_empty(),
            "x:sz" | "x:name" => true,
            "x:family" => e.attr("val") == Some("2"),
            "x:color" => Plain::color(e) && e.attr("indexed").is_none(),
            _ => false,
        }) && font.child("x:name").is_some()
            && font.child("x:sz").is_some()
    }

    fn fill(fill: &Element) -> bool {
        fill.child("x:patternFill")
            .is_some_and(|pattern| match pattern.attr("patternType") {
                None | Some("none") => true,
                Some("solid") => pattern
                    .child("x:fgColor")
                    .is_some_and(|c| c.attr("rgb").is_some() && Plain::color(c)),
                _ => false,
            })
    }

    fn border(border: &Element) -> bool {
        border.attrs.is_empty()
            && border.elements().all(|side| {
                let empty = side.attrs.is_empty() && side.elements().next().is_none();
                match side.name.as_str() {
                    "x:left" | "x:right" | "x:top" | "x:bottom" => {
                        empty
                            || side.attr("style").is_some_and(|style| {
                                border_kind(style).is_some_and(|k| border_style_name(k) == style)
                            }) && side
                                .child("x:color")
                                .is_some_and(|c| Plain::color(c) && c.attr("theme").is_none())
                    }
                    "x:diagonal" => empty,
                    _ => false,
                }
            })
    }

    fn format(xf: &Element) -> bool {
        xf.attrs.iter().all(|(name, value)| match name.as_str() {
            "numFmtId" => value
                .parse()
                .is_ok_and(|id: u32| id == 0 || id >= 164 || PORTABLE_FORMATS.contains(&id)),
            "xfId" => value == "0",
            "quotePrefix" | "pivotButton" => value == "0" || value == "false",
            _ => true,
        }) && xf.elements().all(|e| {
            e.is("x:alignment")
                && e.attrs.iter().all(|(name, value)| match name.as_str() {
                    "horizontal" => value != "distributed",
                    "vertical" => matches!(value.as_str(), "top" | "center" | "bottom"),
                    "wrapText" => true,
                    _ => false,
                })
        })
    }
}

/// Reads styles.xml's cell formats into workbook styles.
fn read_styles(
    styles: &Element,
    colors: &Colors,
    builder: &mut WorkbookBuilder,
    warnings: &mut Warnings,
) -> Formats {
    let mut formats: HashMap<u32, String> = HashMap::new();
    if let Some(list) = styles.child("x:numFmts") {
        for fmt in list.children_named("x:numFmt") {
            if let (Some(id), Some(code)) = (
                fmt.attr("numFmtId").and_then(|i| i.parse().ok()),
                fmt.attr("formatCode"),
            ) {
                formats.insert(id, code.to_owned());
            }
        }
    }
    struct Font {
        name: Option<String>,
        size: Option<f32>,
        bold: bool,
        italic: bool,
        underline: bool,
        strike: bool,
        color: Option<Color>,
    }
    let fonts: Vec<Font> = styles
        .child("x:fonts")
        .map(|list| {
            list.entries("x:font")
                .map(|font| Font {
                    name: font
                        .child("x:name")
                        .and_then(|n| n.attr("val"))
                        .map(str::to_owned),
                    size: font
                        .child("x:sz")
                        .and_then(|n| n.attr("val"))
                        .and_then(|v| v.parse().ok()),
                    bold: flag(font.child("x:b")),
                    italic: flag(font.child("x:i")),
                    underline: flag(font.child("x:u")),
                    strike: flag(font.child("x:strike")),
                    color: font.child("x:color").and_then(|c| colors.of_text(c)),
                })
                .collect()
        })
        .unwrap_or_default();
    let fills: Vec<Option<Color>> = styles
        .child("x:fills")
        .map(|list| {
            list.entries("x:fill")
                .map(|fill| {
                    if let Some(pattern) = fill.child("x:patternFill") {
                        match pattern.attr("patternType") {
                            Some("solid") => pattern
                                .child("x:fgColor")
                                .and_then(|c| colors.read(c))
                                .or(Some(Color::BLACK)),
                            None | Some("none") => None,
                            Some("gray125") | Some("gray0625") => None,
                            Some(_) => {
                                warnings.add("pattern", "单元格的图案填充显示成纯色。");
                                pattern.child("x:fgColor").and_then(|c| colors.read(c))
                            }
                        }
                    } else if fill.child("x:gradientFill").is_some() {
                        warnings.add("gradient", "单元格的渐变填充显示成其中第一个颜色。");
                        fill.child("x:gradientFill")
                            .and_then(|g| g.child("x:stop"))
                            .and_then(|s| s.child("x:color"))
                            .and_then(|c| colors.read(c))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let borders: Vec<Borders> = styles
        .child("x:borders")
        .map(|list| {
            list.entries("x:border")
                .map(|border| {
                    let side = |name: &str| {
                        let side = border.child(name)?;
                        let kind = border_kind(side.attr("style")?)?;
                        Some(BorderLine {
                            kind,
                            color: side.child("x:color").and_then(|c| colors.read(c)),
                        })
                    };
                    Borders {
                        left: side("x:left").or_else(|| side("x:start")),
                        right: side("x:right").or_else(|| side("x:end")),
                        top: side("x:top"),
                        bottom: side("x:bottom"),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let plain = |list: &str, item: &str, f: fn(&Element) -> bool| -> Vec<bool> {
        styles
            .child(list)
            .map(|list| list.children_named(item).map(f).collect())
            .unwrap_or_default()
    };
    let plain_fonts = plain("x:fonts", "x:font", Plain::font);
    let plain_fills = plain("x:fills", "x:fill", Plain::fill);
    let plain_borders = plain("x:borders", "x:border", Plain::border);
    let mut map = Formats::default();
    let Some(xfs) = styles.child("x:cellXfs") else {
        return map;
    };
    let mut usual: Option<CellStyle> = None;
    for (place, xf) in xfs.entries("x:xf").take(MAX_STYLES).enumerate() {
        let index = |name: &str| {
            xf.attr(name)
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
        };
        let mut style = CellStyle::default();
        let format_id = index("numFmtId") as u32;
        if format_id != 0 {
            match formats
                .get(&format_id)
                .map(String::as_str)
                .or_else(|| builtin_format(format_id))
            {
                Some(code) => style = style.with_format(code),
                None => warnings.add(
                    "numfmt",
                    "有些单元格用了 Kernova 不认识的内置数字格式，按“常规”显示。",
                ),
            }
        }
        if let Some(font) = fonts.get(index("fontId")) {
            style.font = font
                .name
                .clone()
                .filter(|n| n != kernova_sheet::DEFAULT_FONT);
            style.font_size = font.size.filter(|s| *s != kernova_sheet::DEFAULT_FONT_SIZE);
            style.bold = font.bold;
            style.italic = font.italic;
            style.underline = font.underline;
            style.strike = font.strike;
            style.color = font.color;
        }
        style.fill = fills.get(index("fillId")).copied().flatten();
        style.borders = borders.get(index("borderId")).copied().unwrap_or_default();
        if let Some(align) = xf.child("x:alignment") {
            style.h_align = match align.attr("horizontal") {
                Some("left") => HAlign::Left,
                Some("center") => HAlign::Center,
                Some("right") => HAlign::Right,
                Some("fill") => HAlign::Fill,
                Some("justify") | Some("distributed") => HAlign::Justify,
                Some("centerContinuous") => HAlign::CenterAcross,
                _ => HAlign::General,
            };
            style.v_align = match align.attr("vertical") {
                Some("top") => VAlign::Top,
                Some("center") | Some("justify") | Some("distributed") => VAlign::Center,
                _ => VAlign::Bottom,
            };
            style.wrap = align
                .attr("wrapText")
                .is_some_and(|v| v == "1" || v == "true");
            if align.attr("textRotation").is_some_and(|v| v != "0") {
                warnings.add("rotation", "单元格里转了方向的文字显示成平放的。");
            }
        }
        let is_plain = |list: &[bool], name: &str| list.get(index(name)).is_none_or(|p| *p);
        let plain = Plain::format(xf)
            && is_plain(&plain_fonts, "fontId")
            && is_plain(&plain_fills, "fillId")
            && is_plain(&plain_borders, "borderId");
        // One like that of a cell with no format shows nothing by itself.
        let usual = usual.get_or_insert_with(|| style.clone());
        map.blank.push(style.looks_like(usual));
        if place == 0 {
            // What a cell without a format has.
            builder.usual_style(style);
            map.styles.push(StyleId::DEFAULT);
            continue;
        }
        if !plain {
            style.file_format = Some(place as u32);
        }
        map.styles.push(builder.style(style));
    }
    map
}

fn read_shared_strings(sst: &Element, warnings: &mut Warnings) -> Result<Vec<String>, XlsxError> {
    let mut strings = Vec::new();
    for si in sst.children_named("x:si") {
        if strings.len() >= MAX_SHARED_STRINGS {
            return Err(XlsxError::TooLarge("xl/sharedStrings.xml".into()));
        }
        strings.push(rich_text(si, warnings));
    }
    Ok(strings)
}

/// The plain text of a string item: its `t`, or its runs' text.
fn rich_text(si: &Element, warnings: &mut Warnings) -> String {
    if let Some(t) = si.child("x:t") {
        return decode(&t.text()).into_owned();
    }
    let mut text = String::new();
    let mut runs = 0;
    for run in si.children_named("x:r") {
        runs += 1;
        if let Some(t) = run.child("x:t") {
            text.push_str(&decode(&t.text()));
        }
    }
    if runs > 1 || si.children_named("x:r").any(|r| r.child("x:rPr").is_some()) {
        warnings.add(
            "rich",
            "单元格里只给一部分文字设的格式不显示，整格是一种格式。",
        );
    }
    text
}

fn parse_place(text: &str) -> Option<CellRef> {
    text.parse().ok()
}

/// An ISO 8601 date and time as an Excel serial.
fn iso_serial(text: &str) -> Option<f64> {
    let (date, time) = text.split_once('T').unwrap_or((text, ""));
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    let mut serial = kernova_sheet::format::date_to_serial(y, m, d)?;
    if !time.is_empty() {
        let time = time.trim_end_matches('Z');
        let mut parts = time.split(':');
        let h: f64 = parts.next()?.parse().ok()?;
        let mi: f64 = parts.next().unwrap_or("0").parse().ok()?;
        let s: f64 = parts.next().unwrap_or("0").parse().ok()?;
        serial += (h * 3600.0 + mi * 60.0 + s) / 86_400.0;
    }
    Some(serial)
}

/// A sheet's 页面设置: its paper, orientation, scale and gridlines.
fn read_page_setup(xml: &Element, props: &mut SheetProps) {
    let yes = |v: &str| v == "1" || v == "true";
    if let Some(setup) = xml.child("x:pageSetup") {
        props.page.landscape = setup.attr("orientation") == Some("landscape");
        if let Some(paper) = setup
            .attr("paperSize")
            .and_then(|v| v.parse().ok())
            .and_then(Paper::from_xlsx_code)
        {
            props.page.paper = paper;
        }
        let fit = xml
            .child("x:sheetPr")
            .and_then(|p| p.child("x:pageSetUpPr"))
            .and_then(|p| p.attr("fitToPage"))
            .is_some_and(yes);
        let number = |name: &str| setup.attr(name).and_then(|v| v.parse::<u32>().ok());
        if fit {
            props.page.scale = PageScale::FitTo {
                wide: number("fitToWidth").unwrap_or(1),
                tall: number("fitToHeight").unwrap_or(1),
            };
        } else if let Some(scale) = number("scale") {
            props.page.scale = PageScale::Percent(scale.clamp(10, 400) as u16);
        }
    }
    props.page.gridlines = xml
        .child("x:printOptions")
        .and_then(|p| p.attr("gridLines"))
        .is_some_and(yes);
}

/// The print area the workbook names for its sheet at `tab`, such as
/// `销售!$A$1:$E$9`; the first, when it names several.
fn print_area(workbook: &Element, tab: usize) -> Option<CellRange> {
    let name = workbook
        .child("x:definedNames")?
        .elements()
        .find(|n| {
            n.attr("name") == Some("_xlnm.Print_Area")
                && n.attr("localSheetId").and_then(|v| v.parse::<usize>().ok()) == Some(tab)
        })?
        .text();
    let first = name.split(',').next()?;
    let place = first.rsplit_once('!').map_or(first, |(_, place)| place);
    let place = place.replace('$', "");
    place
        .parse::<CellRange>()
        .ok()
        .or_else(|| place.parse::<CellRef>().ok().map(CellRange::cell))
}

/// The sheet's `autoFilter`: its range and the conditions Kernova reads,
/// by the column's index on the sheet. Conditions it cannot read (colour,
/// top 10, dates) are left off, and say so.
fn read_auto_filter(xml: &Element, warnings: &mut Warnings) -> Option<AutoFilter> {
    let element = xml.child("x:autoFilter")?;
    let reference = element.attr("ref")?;
    let range = reference
        .parse::<CellRange>()
        .ok()
        .or_else(|| reference.parse::<CellRef>().ok().map(CellRange::cell))?;
    let mut filter = AutoFilter::new(range);
    for column in element.children_named("x:filterColumn") {
        let Some(id) = column.attr("colId").and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        let col = range.start.col + id;
        if col > range.end.col {
            continue;
        }
        let condition = if let Some(filters) = column.child("x:filters") {
            let blanks = filters
                .attr("blank")
                .is_some_and(|v| v == "1" || v == "true");
            let texts = filters
                .children_named("x:filter")
                .filter_map(|f| f.attr("val").map(str::to_owned))
                .collect();
            if filters.child("x:dateGroupItem").is_some() {
                warnings.add("filter-dates", "筛选里按日期分组的条件不显示。");
            }
            Some(ColumnFilter::Values { texts, blanks })
        } else if let Some(custom) = column.child("x:customFilters") {
            let and = custom.attr("and").is_some_and(|v| v == "1" || v == "true");
            let mut conditions = custom
                .children_named("x:customFilter")
                .map(|c| condition_of(c.attr("operator"), c.attr("val").unwrap_or_default()));
            conditions.next().map(|first| ColumnFilter::Custom {
                first,
                second: conditions.next(),
                and,
            })
        } else {
            warnings.add(
                "filter-other",
                "按颜色、前 10 项或动态条件筛选的列不显示条件，这些行照文件里的样子隐藏。",
            );
            None
        };
        if let Some(condition) = condition {
            filter.columns.insert(col, condition);
        }
    }
    Some(filter)
}

/// A `customFilter` as a condition: 等于 with `*`s at its ends is 开头是,
/// 结尾是 or 包含, as Excel writes them.
fn condition_of(operator: Option<&str>, val: &str) -> Condition {
    let wild = |text: &str| text.contains(['*', '?', '~']);
    let (starts, ends) = (val.starts_with('*'), val.ends_with('*'));
    let inner = val.trim_start_matches('*').trim_end_matches('*');
    let plain = !inner.is_empty() && !wild(inner);
    let (op, value) = match operator.unwrap_or("equal") {
        "notEqual" if starts && ends && plain => (FilterOp::NotContains, inner),
        "notEqual" => (FilterOp::NotEqual, val),
        "greaterThan" => (FilterOp::Greater, val),
        "greaterThanOrEqual" => (FilterOp::GreaterOrEqual, val),
        "lessThan" => (FilterOp::Less, val),
        "lessThanOrEqual" => (FilterOp::LessOrEqual, val),
        _ if starts && ends && plain => (FilterOp::Contains, inner),
        _ if ends && plain => (FilterOp::BeginsWith, inner),
        _ if starts && plain => (FilterOp::EndsWith, inner),
        _ => (FilterOp::Equal, val),
    };
    Condition {
        op,
        value: value.to_owned(),
    }
}

/// Counts what a worksheet part holds that Kernova does not show.
fn note_unshown(xml: &Element, warnings: &mut Warnings, handled: usize) {
    fn count(elem: &Element, names: &[&str]) -> usize {
        usize::from(names.contains(&&*elem.name))
            + elem
                .elements()
                .map(|child| count(child, names))
                .sum::<usize>()
    }
    // A rule may have a second half in the extensions, which has no
    // priority of its own.
    let rules: usize = xml
        .children_named("x:conditionalFormatting")
        .map(|list| list.children_named("x:cfRule").count())
        .sum();
    let list = |list: &str, item: &str| {
        xml.child(list)
            .map_or(0, |list| list.children_named(item).count())
    };
    let extensions = xml.child("x:extLst");
    let extended = |name: &str| extensions.map_or(0, |list| count(list, &[name]));
    let mut own_rules = 0;
    if let Some(extensions) = extensions {
        let mut open = vec![extensions];
        while let Some(elem) = open.pop() {
            own_rules += usize::from(elem.is("x14:cfRule") && elem.attr("priority").is_some());
            open.extend(elem.elements());
        }
    }
    warnings.keep("条件格式", "条", rules.saturating_sub(handled) + own_rules);
    warnings.keep(
        "数据验证",
        "条",
        list("x:dataValidations", "x:dataValidation") + extended("x14:dataValidation"),
    );
    warnings.keep("迷你图", "个", extended("x14:sparkline"));
    warnings.keep(
        "套用了表格格式的区域",
        "个",
        list("x:tableParts", "x:tablePart"),
    );
    warnings.keep("超链接", "个", list("x:hyperlinks", "x:hyperlink"));
    let controls = xml
        .child("x:controls")
        .map_or(0, |list| count(list, &["x:control"]));
    warnings.keep("控件", "个", controls);
    let objects = xml
        .child("x:oleObjects")
        .map_or(0, |list| list.entries("x:oleObject").count());
    warnings.keep("嵌入的文件", "个", objects);
    if xml.child("x:sheetProtection").is_some() {
        warnings.keep("工作表保护", "处", 1);
    }
}

fn text_len(value: &Value) -> usize {
    match value {
        Value::Text(text) => text.len(),
        _ => 0,
    }
}

/// A row that is hidden or has a height.
struct Line {
    row: u32,
    hidden: bool,
    height: Option<f64>,
}

/// What reading the sheets of a workbook takes, the same for all.
#[derive(Clone, Copy)]
struct Shared<'a> {
    highlight_colors: &'a [Option<u32>],
    strings: &'a [String],
    formats: &'a Formats,
    colors: &'a Colors,
    /// Whether days are counted from 1904.
    from_1904: bool,
    /// The bytes that texts and formulas may still come to.
    text_left: &'a AtomicI64,
    names: &'a Names,
    marks: &'a Marks,
    /// Whether to keep what formulas show in the cells around them.
    keep: bool,
}

/// The rows of a worksheet as they are read.
struct Rows<'a> {
    file: Shared<'a>,
    warnings: Warnings,
    cells: BTreeMap<CellRef, Cell>,
    lines: Vec<Line>,
    /// Shared formulas by index: the master's place and text.
    shared: HashMap<String, (CellRef, String)>,
    /// The cells that show values of formulas in others.
    filled: Filled,
    /// The formulas marked as working with arrays.
    several: Vec<CellRef>,
    next_row: u32,
}

impl Rows<'_> {
    fn read(&mut self, row: &Element) -> Result<(), XlsxError> {
        let r = row
            .attr("r")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|r| (1..=kernova_sheet::MAX_ROWS).contains(r))
            .map_or(self.next_row, |r| r - 1);
        self.next_row = r + 1;
        let custom = row
            .attr("customHeight")
            .is_some_and(|v| v == "1" || v == "true");
        let hidden = row.attr("hidden").is_some_and(|v| v == "1" || v == "true");
        let height = row.attr("ht").and_then(|v| v.parse::<f64>().ok());
        let height = height.filter(|_| custom);
        if hidden || height.is_some() {
            self.lines.push(Line {
                row: r,
                hidden,
                height,
            });
        }
        let mut next_col = 0u32;
        for c in row.children_named("x:c") {
            let at = c
                .attr("r")
                .and_then(parse_place)
                .unwrap_or(CellRef::new(r, next_col));
            next_col = at.col + 1;
            if !at.is_valid() {
                continue;
            }
            // A cell that names no format has the first.
            let format = c
                .attr("s")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let style = self
                .file
                .formats
                .styles
                .get(format)
                .copied()
                .unwrap_or(StyleId::DEFAULT);
            let kind = c.attr("t").unwrap_or("n");
            let v = c.child("x:v").map(|v| v.text());
            let value = match kind {
                "s" => v
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .and_then(|i| self.file.strings.get(i))
                    .map(|t| Value::Text(t.clone()))
                    .unwrap_or(Value::Empty),
                "str" => v.map_or(Value::Empty, |v| Value::Text(decode(&v).into_owned())),
                "inlineStr" => c
                    .child("x:is")
                    .map(|is| Value::Text(rich_text(is, &mut self.warnings)))
                    .unwrap_or(Value::Empty),
                "b" => v.map_or(Value::Empty, |v| {
                    Value::Bool(v.trim() == "1" || v.trim() == "true")
                }),
                "e" => v.map_or(Value::Empty, |v| {
                    Value::Error(CellError::parse(&v).unwrap_or(CellError::Value))
                }),
                "d" => {
                    let _dates = Dates::from_1904(self.file.from_1904);
                    v.and_then(|v| iso_serial(v.trim()))
                        .map_or(Value::Empty, Value::Number)
                }
                _ => v
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .map_or(Value::Empty, Value::Number),
            };
            let content = match c.child("x:f") {
                Some(f) => self.formula(at, c, f, value),
                None if self.filled.take(at, &value) => CellContent::default(),
                None => CellContent::Value(value),
            };
            let texts = match &content {
                CellContent::Value(value) => text_len(value),
                CellContent::Formula { text, cached, .. } => text.len() + text_len(cached),
            };
            if self
                .file
                .text_left
                .fetch_sub(texts as i64, Ordering::Relaxed)
                < texts as i64
            {
                return Err(XlsxError::TooLarge("worksheet".into()));
            }
            let blank = self.file.formats.blank.get(format).copied().unwrap_or(true)
                && content == CellContent::default();
            let cell = Cell { content, style };
            if !blank {
                self.cells.insert(at, cell);
                if self.cells.len() > MAX_CELLS_PER_SHEET {
                    return Err(XlsxError::TooLarge("worksheet".into()));
                }
            }
        }
        Ok(())
    }

    /// What a cell with the formula `f` holds, `value` being what the file
    /// shows there.
    fn formula(&mut self, at: CellRef, c: &Element, f: &Element, value: Value) -> CellContent {
        let text = f.text();
        let kind = f.attr("t").unwrap_or("normal");
        let text = match kind {
            "shared" => {
                let si = f.attr("si").unwrap_or("").to_owned();
                if !text.trim().is_empty() {
                    self.shared.insert(si, (at, text.clone()));
                    text
                } else {
                    match self.shared.get(&si) {
                        Some((master, master_text)) => offset_text(
                            master_text,
                            i64::from(at.row) - i64::from(master.row),
                            i64::from(at.col) - i64::from(master.col),
                        ),
                        _ => {
                            self.warnings.add(
                                "shared",
                                "有些共享公式 Kernova 读不出来，这些单元格只显示文件里存着的结果。",
                            );
                            String::new()
                        }
                    }
                }
            }
            "dataTable" => {
                self.warnings.add(
                    "datatable",
                    "模拟运算表只显示文件里存着的结果，不会重新计算。",
                );
                String::new()
            }
            _ => text,
        };
        if text.trim().is_empty() {
            return CellContent::Value(value);
        }
        let dynamic = self.file.marks.is_dynamic(c.attr("cm"));
        let array = kind == "array";
        let text = meant(&text, array || dynamic, self.file.names);
        let range = f.attr("ref").and_then(|range| range.parse().ok());
        let range = range
            .filter(|range: &CellRange| array && range.start == at)
            .unwrap_or(CellRange::cell(at));
        if array || dynamic {
            self.several.push(at);
        }
        if is_evaluable(&text) {
            self.filled.add(range, &value);
        } else {
            self.warnings.add(
                "unsupported",
                "有些公式用了 Kernova 还不支持的函数或写法，显示文件里存着的结果，改了相关的单元格也不会重新计算。",
            );
        }
        CellContent::Formula {
            text,
            cached: value,
            fills: (array && !dynamic).then(|| Extent::of(range)),
        }
    }
}

/// A worksheet as it was read.
struct SheetRead {
    props: SheetProps,
    cells: BTreeMap<CellRef, Cell>,
    /// The formulas marked as working with arrays.
    several: Vec<CellRef>,
    /// What it shows of those that fill several cells, where that is kept.
    results: Vec<(CellRange, Vec<Value>)>,
    warnings: Warnings,
}

fn read_sheet(part: &str, bytes: &[u8], shared: Shared<'_>) -> Result<SheetRead, XlsxError> {
    let mut rows = Rows {
        file: shared,
        warnings: Warnings::default(),
        cells: BTreeMap::new(),
        lines: Vec::new(),
        shared: HashMap::new(),
        filled: Filled::new(shared.keep),
        several: Vec::new(),
        next_row: 0,
    };
    let mut failed = None;
    let xml = parse_with(bytes, "x:sheetData", "x:row", &mut |row| {
        if failed.is_none() {
            failed = rows.read(&row).err();
        }
    })
    .map_err(|message| XlsxError::Xml {
        part: part.to_owned(),
        message,
    })?;
    if let Some(error) = failed {
        return Err(error);
    }
    let Rows {
        mut warnings,
        cells,
        lines,
        filled,
        several,
        ..
    } = rows;
    let (xml, colors) = (&xml, shared.colors);
    let warnings = &mut warnings;
    let mut props = SheetProps::default();
    if let Some(color) = xml
        .child("x:sheetPr")
        .and_then(|p| p.child("x:tabColor"))
        .and_then(|c| colors.read(c))
    {
        props.tab_color = Some(color);
    }
    read_page_setup(xml, &mut props);
    let mut filter = read_auto_filter(xml, warnings);
    if let Some(view) = xml
        .child("x:sheetViews")
        .and_then(|v| v.child("x:sheetView"))
    {
        let off = |name: &str| view.attr(name).is_some_and(|v| v == "0" || v == "false");
        props.gridlines_hidden = off("showGridLines");
        props.headings_hidden = off("showRowColHeaders");
        props.zoom = view
            .attr("zoomScale")
            .and_then(|zoom| zoom.trim().parse::<u16>().ok())
            .map(|zoom| zoom.clamp(10, 400))
            .filter(|zoom| *zoom != 100);
    }
    if let Some(pane) = xml
        .child("x:sheetViews")
        .and_then(|v| v.child("x:sheetView"))
        .and_then(|v| v.child("x:pane"))
    {
        let frozen = matches!(pane.attr("state"), Some("frozen") | Some("frozenSplit"));
        if frozen {
            let split = |name: &str| {
                pane.attr(name)
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0) as u32
            };
            let at = CellRef::new(split("ySplit"), split("xSplit"));
            props.frozen = (at.is_valid() && at != CellRef::new(0, 0)).then_some(at);
        } else {
            warnings.add("split", "拆分的窗格不显示拆分。");
        }
    }
    if let Some(cols) = xml.child("x:cols") {
        for col in cols.children_named("x:col") {
            let min: u32 = col.attr("min").and_then(|v| v.parse().ok()).unwrap_or(1);
            let max: u32 = col.attr("max").and_then(|v| v.parse().ok()).unwrap_or(min);
            let hidden = col.attr("hidden").is_some_and(|v| v == "1" || v == "true");
            let width: Option<f64> = col.attr("width").and_then(|v| v.parse().ok());
            let custom = col
                .attr("customWidth")
                .is_none_or(|v| v == "1" || v == "true");
            let width = if hidden {
                Some(0.0)
            } else {
                width.filter(|_| custom || col.attr("width").is_some())
            };
            let Some(width) = width else {
                continue;
            };
            if min == 0 || max < min {
                continue;
            }
            // A run reaching the last column sets every column's width;
            // Kernova keeps only the columns up to the last one used.
            let max = max
                .min(kernova_sheet::MAX_COLS)
                .min(min.saturating_add(1024));
            for c in min..=max {
                props
                    .columns
                    .insert(c - 1, width.clamp(0.0, kernova_sheet::MAX_COLUMN_WIDTH));
            }
        }
    }
    for line in lines {
        // A row the 筛选 hid keeps its height, to come back with it.
        let filtered = line.hidden
            && filter.as_ref().is_some_and(|filter| {
                filter.is_filtering()
                    && line.row > filter.range.start.row
                    && line.row <= filter.range.end.row
            });
        if filtered && let Some(filter) = &mut filter {
            filter.hidden.insert(line.row);
        }
        if line.hidden && !filtered {
            props.rows.insert(line.row, 0.0);
        } else if let Some(height) = line.height {
            props
                .rows
                .insert(line.row, height.clamp(0.0, kernova_sheet::MAX_ROW_HEIGHT));
        }
    }
    if let Some(merges) = xml.child("x:mergeCells") {
        for merge in merges.children_named("x:mergeCell") {
            if let Some(range) = merge.attr("ref").and_then(|r| r.parse::<CellRange>().ok()) {
                props.merges.push(range);
            }
        }
    }
    let mut recognized = vec![];
    for cf in xml.children_named("x:conditionalFormatting") {
        let Some(range) = cf.attr("sqref").and_then(|s| s.parse::<CellRange>().ok()) else {
            continue;
        };
        for rule in cf.children_named("x:cfRule") {
            use kernova_sheet::analysis::{Comparison, Highlight};
            if let Some(visual) = crate::visuals::read(rule) {
                props
                    .visuals
                    .push(kernova_sheet::analysis::VisualRule { range, visual });
                continue;
            }
            if rule.attr("type") == Some("cellIs")
                && let Some(comparison) = Comparison::ALL
                    .into_iter()
                    .find(|c| rule.attr("operator") == Some(c.operator()))
                && let Some(threshold) = rule
                    .child("x:formula")
                    .and_then(|v| v.text().trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                && let Some(rgb) = rule
                    .attr("dxfId")
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|n| shared.highlight_colors.get(n))
                    .copied()
                    .flatten()
            {
                let priority = rule
                    .attr("priority")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(usize::MAX);
                recognized.push((
                    priority,
                    Highlight {
                        range,
                        comparison,
                        threshold,
                        rgb,
                    },
                ));
            }
        }
    }
    recognized.sort_by_key(|v| v.0);
    props.highlights = recognized.into_iter().map(|v| v.1).collect();
    note_unshown(xml, warnings, props.highlights.len() + props.visuals.len());
    props.filter = filter;
    Ok(SheetRead {
        props,
        cells,
        several,
        results: filled.results(),
        warnings: std::mem::take(warnings),
    })
}
