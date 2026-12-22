//! Reading an XLSX package into a workbook.

use crate::XlsxError;
use crate::vocab::{DEFAULT_THEME, border_kind, builtin_format, indexed_color};
use kernova_ooxml::xml::Element;
use kernova_ooxml::{Package, is_legacy_office, package::rel_type};
use kernova_sheet::formula::{offset_text, parse};
use kernova_sheet::{
    AutoFilter, BorderLine, Borders, Cell, CellContent, CellError, CellRange, CellRef, CellStyle,
    Color, ColumnFilter, Condition, FilterOp, HAlign, Metadata, PageScale, Paper, SheetProps,
    StyleId, VAlign, Value, Workbook, WorkbookBuilder, is_evaluable, parse_column,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The most shared strings a workbook may have.
const MAX_SHARED_STRINGS: usize = 5_000_000;
/// The most cells one sheet may have.
const MAX_CELLS_PER_SHEET: usize = 5_000_000;
/// The most cells the whole workbook may have.
const MAX_CELLS: usize = 20_000_000;
/// The most bytes all parts may unpack to.
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// The most styles a workbook may have, as in Excel.
const MAX_STYLES: usize = 65_000;

/// Warnings, once for each kind.
#[derive(Default)]
struct Warnings {
    seen: HashSet<&'static str>,
    list: Vec<String>,
}

impl Warnings {
    fn add(&mut self, kind: &'static str, message: impl Into<String>) {
        if self.seen.insert(kind) {
            self.list.push(message.into());
        }
    }
}

struct Reader<'a> {
    package: Package<'a>,
    bytes: u64,
}

impl Reader<'_> {
    fn xml(&mut self, part: &str) -> Result<Option<Element>, XlsxError> {
        let Some(data) = self.package.read(part)? else {
            return Ok(None);
        };
        self.bytes += data.len() as u64;
        if self.bytes > MAX_TOTAL_BYTES {
            return Err(XlsxError::TooLarge(part.to_owned()));
        }
        kernova_ooxml::xml::parse(&data)
            .map(Some)
            .map_err(|message| XlsxError::Xml {
                part: part.to_owned(),
                message,
            })
    }
}

pub(crate) fn import(bytes: &[u8]) -> Result<crate::ImportedWorkbook, XlsxError> {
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
        warnings.add("macros", "工作簿中的宏（VBA）已丢弃。");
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
        Some(part) => reader
            .xml(&part)?
            .map(|t| theme_colors(&t))
            .unwrap_or(DEFAULT_THEME),
        None => DEFAULT_THEME,
    };
    let mut builder = Workbook::builder();
    let style_map = match rels.part_of_type(rel_type::STYLES).map(str::to_owned) {
        Some(part) => match reader.xml(&part)? {
            Some(styles) => read_styles(&styles, &theme, &mut builder, &mut warnings),
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let strings = match rels
        .part_of_type(rel_type::SHARED_STRINGS)
        .map(str::to_owned)
    {
        Some(part) => match reader.xml(&part)? {
            Some(sst) => read_shared_strings(&sst, &mut warnings)?,
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    if let Some(core) = reader.xml("docProps/core.xml")? {
        builder.meta(read_core(&core));
    }
    let date1904 = workbook_xml
        .child("x:workbookPr")
        .and_then(|p| p.attr("date1904"))
        .is_some_and(|v| v == "1" || v == "true");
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
                    "只用于一张工作表的定义名称未导入，使用它们的公式会显示 #NAME?。",
                );
                continue;
            }
            let text = defined.text();
            let text = parse(&text).map_or(text.clone(), |expr| expr.to_text());
            if !builder.name(name, &text) {
                warnings.add("names", "有的定义名称 Kernova 不认得，未导入。");
            }
        }
    }
    if workbook_xml.child("x:externalReferences").is_some() {
        warnings.add(
            "external",
            "对其他工作簿的外部链接未导入，相关公式保留文件中的计算结果。",
        );
    }
    if workbook_xml.child("x:pivotCaches").is_some() {
        warnings.add("pivot", "数据透视表未导入，只保留了单元格中的数值。");
    }
    let active_tab: usize = workbook_xml
        .child("x:bookViews")
        .and_then(|v| v.child("x:workbookView"))
        .and_then(|v| v.attr("activeTab"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut total_cells = 0usize;
    let mut active = 0usize;
    let sheets: Vec<Element> = workbook_xml
        .child("x:sheets")
        .map(|s| s.children_named("x:sheet").cloned().collect())
        .unwrap_or_default();
    for (tab, entry) in sheets.iter().enumerate() {
        let name = entry.attr("name").unwrap_or("").to_owned();
        let Some(rel) = entry.attr("r:id").and_then(|id| rels.by_id(id)) else {
            continue;
        };
        if rel.kind.ends_with("/chartsheet") {
            warnings.add("chartsheet", "图表工作表未导入。");
            continue;
        }
        if !rel.kind.ends_with(rel_type::WORKSHEET) {
            warnings.add("othersheet", "宏表和对话框工作表未导入。");
            continue;
        }
        let part = rel.target.clone();
        let Some(xml) = reader.xml(&part)? else {
            warnings.add("missing", "有工作表在文件中缺失，已跳过。");
            continue;
        };
        let state = entry.attr("state").unwrap_or("visible");
        let hidden = state == "hidden" || state == "veryHidden";
        let (mut props, cells) = read_sheet(
            &xml,
            &strings,
            &style_map,
            &theme,
            &mut builder,
            date1904,
            &mut warnings,
        )?;
        if let Some(area) = print_area(&workbook_xml, tab) {
            props.page.print_area = Some(area);
        }
        total_cells += cells.len();
        if total_cells > MAX_CELLS {
            return Err(XlsxError::TooLarge(part));
        }
        let sheet_rels = reader.package.relationships(&part)?;
        if sheet_rels
            .list
            .iter()
            .any(|r| r.kind.ends_with("/comments") || r.kind.ends_with("/threadedComment"))
        {
            warnings.add("comments", "批注未导入。");
        }
        if sheet_rels
            .list
            .iter()
            .any(|r| r.kind.ends_with("/pivotTable"))
        {
            warnings.add("pivot", "数据透视表未导入，只保留了单元格中的数值。");
        }
        props.name = name;
        props.hidden = hidden;
        let index = builder.sheet(props, cells);
        if tab == active_tab {
            active = index;
        }
    }
    if builder.sheet_count() == 0 {
        return Err(XlsxError::Invalid(
            "这个 Excel 工作簿中没有 Kernova 能打开的工作表。".into(),
        ));
    }
    if date1904 {
        warnings.add(
            "1904",
            "工作簿使用 1904 日期系统，日期已换算为 1900 日期系统；用公式计算出的日期可能与原文件不同。",
        );
    }
    builder.active(active);
    Ok(crate::ImportedWorkbook {
        workbook: builder.build(),
        warnings: warnings.list,
    })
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

fn theme_colors(theme: &Element) -> [Color; 12] {
    let mut colors = DEFAULT_THEME;
    let Some(scheme) = theme
        .child("a:themeElements")
        .and_then(|e| e.child("a:clrScheme"))
    else {
        return colors;
    };
    // SpreadsheetML numbers lt1 before dk1, and lt2 before dk2.
    let order = [
        "a:lt1",
        "a:dk1",
        "a:lt2",
        "a:dk2",
        "a:accent1",
        "a:accent2",
        "a:accent3",
        "a:accent4",
        "a:accent5",
        "a:accent6",
        "a:hlink",
        "a:folHlink",
    ];
    for (i, name) in order.iter().enumerate() {
        let Some(entry) = scheme.child(name) else {
            continue;
        };
        let hex = entry
            .child("a:srgbClr")
            .and_then(|c| c.attr("val"))
            .or_else(|| entry.child("a:sysClr").and_then(|c| c.attr("lastClr")));
        if let Some(color) = hex.and_then(Color::from_hex) {
            colors[i] = color;
        }
    }
    colors
}

/// A colour element's colour: `rgb`, `theme` with its `tint`, or
/// `indexed`. `None` for automatic colours.
fn color_of(element: &Element, theme: &[Color; 12]) -> Option<Color> {
    if element
        .attr("auto")
        .is_some_and(|v| v == "1" || v == "true")
    {
        return None;
    }
    let base = if let Some(rgb) = element.attr("rgb") {
        let hex = if rgb.len() == 8 { &rgb[2..] } else { rgb };
        Color::from_hex(hex)?
    } else if let Some(index) = element.attr("theme").and_then(|t| t.parse::<usize>().ok()) {
        *theme.get(index)?
    } else {
        let index = element
            .attr("indexed")
            .and_then(|t| t.parse::<u32>().ok())?;
        if index == 64 {
            return None;
        }
        indexed_color(index)?
    };
    let tint: f64 = element
        .attr("tint")
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0);
    if tint == 0.0 || !tint.is_finite() {
        return Some(base);
    }
    let tint = tint.clamp(-1.0, 1.0);
    let channel = |c: u8| {
        let c = f64::from(c);
        let v = if tint < 0.0 {
            c * (1.0 + tint)
        } else {
            c + (255.0 - c) * tint
        };
        v.round().clamp(0.0, 255.0) as u8
    };
    Some(Color::rgb(
        channel(base.r),
        channel(base.g),
        channel(base.b),
    ))
}

fn flag(element: Option<&Element>) -> bool {
    element.is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false" | "none")))
}

/// Reads styles.xml's cell formats into workbook styles, giving the style
/// of each `xf` by its place.
fn read_styles(
    styles: &Element,
    theme: &[Color; 12],
    builder: &mut WorkbookBuilder,
    warnings: &mut Warnings,
) -> Vec<StyleId> {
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
            list.children_named("x:font")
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
                    color: font.child("x:color").and_then(|c| color_of(c, theme)),
                })
                .collect()
        })
        .unwrap_or_default();
    let fills: Vec<Option<Color>> = styles
        .child("x:fills")
        .map(|list| {
            list.children_named("x:fill")
                .map(|fill| {
                    if let Some(pattern) = fill.child("x:patternFill") {
                        match pattern.attr("patternType") {
                            Some("solid") => pattern
                                .child("x:fgColor")
                                .and_then(|c| color_of(c, theme))
                                .or(Some(Color::BLACK)),
                            None | Some("none") => None,
                            Some("gray125") | Some("gray0625") => None,
                            Some(_) => {
                                warnings.add("pattern", "单元格的图案填充已改为纯色填充。");
                                pattern.child("x:fgColor").and_then(|c| color_of(c, theme))
                            }
                        }
                    } else if fill.child("x:gradientFill").is_some() {
                        warnings.add("gradient", "单元格的渐变填充已改为第一个颜色的纯色填充。");
                        fill.child("x:gradientFill")
                            .and_then(|g| g.child("x:stop"))
                            .and_then(|s| s.child("x:color"))
                            .and_then(|c| color_of(c, theme))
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
            list.children_named("x:border")
                .map(|border| {
                    let side = |name: &str| {
                        let side = border.child(name)?;
                        let kind = border_kind(side.attr("style")?)?;
                        Some(BorderLine {
                            kind,
                            color: side.child("x:color").and_then(|c| color_of(c, theme)),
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
    let Some(xfs) = styles.child("x:cellXfs") else {
        return Vec::new();
    };
    let mut map = Vec::new();
    for xf in xfs.children_named("x:xf").take(MAX_STYLES) {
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
                    "有些单元格使用了 Kernova 不认识的内置数字格式，已按“常规”显示。",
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
            style.color = font.color.filter(|c| *c != Color::BLACK);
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
                warnings.add("rotation", "单元格中文字的旋转方向未导入。");
            }
        }
        map.push(builder.style(style));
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
        return t.text();
    }
    let mut text = String::new();
    let mut runs = 0;
    for run in si.children_named("x:r") {
        runs += 1;
        if let Some(t) = run.child("x:t") {
            text.push_str(&t.text());
        }
    }
    if runs > 1 || si.children_named("x:r").any(|r| r.child("x:rPr").is_some()) {
        warnings.add(
            "rich",
            "单元格内的部分文字格式（富文本）已丢弃，只保留了文字。",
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

fn is_date_code(code: &str) -> bool {
    let mut quoted = false;
    for c in code.chars() {
        match c {
            '"' => quoted = !quoted,
            'y' | 'Y' | 'd' | 'D' if !quoted => return true,
            _ => {}
        }
    }
    false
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
                warnings.add("filter-dates", "筛选中按日期分组的条件未导入。");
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
                "筛选中按颜色、前 10 项或动态条件筛选的列未导入，这些行照文件里的样子隐藏。",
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

#[allow(clippy::too_many_arguments)]
fn read_sheet(
    xml: &Element,
    strings: &[String],
    style_map: &[StyleId],
    theme: &[Color; 12],
    builder: &mut WorkbookBuilder,
    date1904: bool,
    warnings: &mut Warnings,
) -> Result<(SheetProps, BTreeMap<CellRef, Cell>), XlsxError> {
    let _ = builder;
    let mut props = SheetProps::default();
    if let Some(color) = xml
        .child("x:sheetPr")
        .and_then(|p| p.child("x:tabColor"))
        .and_then(|c| color_of(c, theme))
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
            warnings.add("split", "拆分窗格未导入。");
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
    let mut cells: BTreeMap<CellRef, Cell> = BTreeMap::new();
    // Shared formulas by index: the master's place and text.
    let mut shared: HashMap<String, (CellRef, Option<String>)> = HashMap::new();
    let mut next_row = 0u32;
    if let Some(data) = xml.child("x:sheetData") {
        for row in data.children_named("x:row") {
            let r = row
                .attr("r")
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|r| (1..=kernova_sheet::MAX_ROWS).contains(r))
                .map_or(next_row, |r| r - 1);
            next_row = r + 1;
            let custom = row
                .attr("customHeight")
                .is_some_and(|v| v == "1" || v == "true");
            let hidden = row.attr("hidden").is_some_and(|v| v == "1" || v == "true");
            // A row the 筛选 hid keeps its height, to come back with it.
            let filtered = hidden
                && filter.as_ref().is_some_and(|filter| {
                    filter.is_filtering() && r > filter.range.start.row && r <= filter.range.end.row
                });
            if filtered && let Some(filter) = &mut filter {
                filter.hidden.insert(r);
            }
            if hidden && !filtered {
                props.rows.insert(r, 0.0);
            } else if custom
                && let Some(height) = row.attr("ht").and_then(|v| v.parse::<f64>().ok())
            {
                props
                    .rows
                    .insert(r, height.clamp(0.0, kernova_sheet::MAX_ROW_HEIGHT));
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
                let style = c
                    .attr("s")
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|s| style_map.get(s).copied())
                    .unwrap_or(StyleId::DEFAULT);
                let kind = c.attr("t").unwrap_or("n");
                let v = c.child("x:v").map(|v| v.text());
                let value = match kind {
                    "s" => v
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .and_then(|i| strings.get(i))
                        .map(|t| Value::Text(t.clone()))
                        .unwrap_or(Value::Empty),
                    "str" => v.map_or(Value::Empty, Value::Text),
                    "inlineStr" => c
                        .child("x:is")
                        .map(|is| Value::Text(rich_text(is, warnings)))
                        .unwrap_or(Value::Empty),
                    "b" => v.map_or(Value::Empty, |v| {
                        Value::Bool(v.trim() == "1" || v.trim() == "true")
                    }),
                    "e" => v.map_or(Value::Empty, |v| {
                        Value::Error(CellError::parse(&v).unwrap_or(CellError::Value))
                    }),
                    "d" => v
                        .and_then(|v| iso_serial(v.trim()))
                        .map_or(Value::Empty, Value::Number),
                    _ => v
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .filter(|n| n.is_finite())
                        .map_or(Value::Empty, Value::Number),
                };
                let value = match value {
                    Value::Number(n) if date1904 && !c.child("x:f").is_some() => {
                        let code = builder_style_code(style, style_map, builder);
                        if code.as_deref().is_some_and(is_date_code) {
                            Value::Number(n + 1462.0)
                        } else {
                            Value::Number(n)
                        }
                    }
                    other => other,
                };
                let mut content = CellContent::Value(value.clone());
                if let Some(f) = c.child("x:f") {
                    let text = f.text();
                    let kind = f.attr("t").unwrap_or("normal");
                    let formula = match kind {
                        "shared" => {
                            let si = f.attr("si").unwrap_or("").to_owned();
                            if !text.trim().is_empty() {
                                let canonical = parse(&text).ok().map(|e| e.to_text());
                                shared.insert(si, (at, canonical.clone()));
                                canonical.or(Some(text.clone()))
                            } else {
                                match shared.get(&si) {
                                    Some((master, Some(master_text))) => offset_text(
                                        master_text,
                                        i64::from(at.row) - i64::from(master.row),
                                        i64::from(at.col) - i64::from(master.col),
                                    ),
                                    _ => {
                                        warnings.add("shared", "有些共享公式 Kernova 无法读取，这些单元格只保留了计算结果。");
                                        None
                                    }
                                }
                            }
                        }
                        "array" => {
                            warnings.add(
                                "array",
                                "数组公式已作为普通公式导入，结果可能与 Excel 不同。",
                            );
                            Some(text.clone())
                        }
                        "dataTable" => {
                            warnings.add("datatable", "模拟运算表未导入，只保留了计算结果。");
                            None
                        }
                        _ => Some(text.clone()),
                    };
                    if let Some(formula) = formula.filter(|t| !t.trim().is_empty()) {
                        let formula = formula.strip_prefix('=').unwrap_or(&formula).to_owned();
                        let text = match parse(&formula) {
                            Ok(expr) => expr.to_text(),
                            Err(_) => formula,
                        };
                        if !is_evaluable(&text) {
                            warnings.add(
                                "unsupported",
                                "有些公式使用了 Kernova 暂不支持的函数或写法，这些公式保留了文件中的计算结果，修改相关单元格后不会重新计算。",
                            );
                        }
                        content = CellContent::Formula {
                            text,
                            cached: value,
                        };
                    }
                }
                let cell = Cell { content, style };
                if !cell.is_blank() {
                    cells.insert(at, cell);
                    if cells.len() > MAX_CELLS_PER_SHEET {
                        return Err(XlsxError::TooLarge("worksheet".into()));
                    }
                }
            }
        }
    }
    if let Some(merges) = xml.child("x:mergeCells") {
        for merge in merges.children_named("x:mergeCell") {
            if let Some(range) = merge.attr("ref").and_then(|r| r.parse::<CellRange>().ok()) {
                props.merges.push(range);
            }
        }
    }
    for (name, kind, message) in [
        ("x:drawing", "drawing", "图片、图表和形状未导入。"),
        ("x:legacyDrawing", "comments", "批注未导入。"),
        ("x:conditionalFormatting", "conditional", "条件格式未导入。"),
        ("x:dataValidations", "validation", "数据验证未导入。"),
        (
            "x:tableParts",
            "tables",
            "表格（套用表格格式）已作为普通单元格导入。",
        ),
        ("x:hyperlinks", "hyperlinks", "超链接未导入，只保留了文字。"),
        ("x:sheetProtection", "protection", "工作表保护未导入。"),
    ] {
        if xml.child(name).is_some() {
            warnings.add(kind, message);
        }
    }
    let _ = parse_column;
    props.filter = filter;
    Ok((props, cells))
}

/// The number format of a style the builder holds.
fn builder_style_code(
    style: StyleId,
    _map: &[StyleId],
    builder: &WorkbookBuilder,
) -> Option<String> {
    builder.style_code(style)
}
