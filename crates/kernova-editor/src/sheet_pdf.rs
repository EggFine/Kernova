//! Writing a workbook as PDF, as Excel prints it: each visible sheet's
//! print area, or the range it uses, on pages of its paper (A4 upright
//! unless its page setup says otherwise) with 1.8 cm margins, shrunk as
//! its scale says, split across columns and rows and numbered down, then
//! over. Only the active sheet or the cells selected can print instead.
//!
//! Columns and rows keep their sizes (Excel's character widths become
//! points as at 100%), rows without a set height grow to fit wrapped or
//! large text, and gridlines are left out, as in Excel's default print.
//! Cells show their fills, borders, merges and values in their number
//! formats, aligned as Excel aligns them (numbers right, text left,
//! logical values and errors centred, unless the style says otherwise),
//! with text that does not wrap running on over empty neighbours and
//! numbers too wide for their column shown as `#`. Text stays real text.
//! Charts, shapes and pictures lie over the cells they are held by, cut
//! where the pages are.

mod objects;

use crate::fonts::FontBook;
use crate::layout::to_hsla;
use crate::pdf::{GlyphWriter, PdfError, PdfFile, fill};
use crate::text_box::{BoxParagraph, BoxRun, BoxStyle, TextBox, draw_text_box, layout_text_box};
use gpui_kit::WindowTextSystem;
use kernova_document::{Alignment, Color};
use kernova_sheet::format::{general_in, is_general};
use kernova_sheet::{
    BorderKind, BorderLine, CellRange, CellRef, CellStyle, DEFAULT_FONT_SIZE, HAlign, PageScale,
    PageSetup, Sheet, SheetId, VAlign, Value, Workbook,
};
use krilla::geom::{Path, PathBuilder, Rect, Transform};
use krilla::page::PageSettings;
use krilla::paint::{FillRule, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::surface::Surface;
use std::collections::HashMap;

/// 1.8 cm on every side.
const MARGIN: f32 = 51.02;
/// How thick the line around a chart is, in points.
const LINE: f32 = 0.75;
/// The space between a cell's edge and its text, in points.
const PAD: f32 = 2.0;
/// Printed gridlines: hairlines in Excel's light grey.
const GRIDLINE: Color = Color::rgb(0xBF, 0xBF, 0xBF);

/// What to print, as Excel's 打印 page offers it.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintWhat {
    /// 打印整个工作簿: every visible sheet.
    Workbook,
    /// 打印活动工作表.
    Sheet(SheetId),
    /// 打印选定区域: the ranges selected on a sheet, each on pages of its
    /// own.
    Selection(SheetId, Vec<CellRange>),
}

/// How to print: what, and whether the sheets' print areas count.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintOptions {
    pub what: PrintWhat,
    /// 忽略打印区域: print what the sheet uses even where it names a
    /// print area.
    pub ignore_print_area: bool,
}

impl Default for PrintOptions {
    fn default() -> Self {
        PrintOptions {
            what: PrintWhat::Workbook,
            ignore_print_area: false,
        }
    }
}

/// A column width in Excel's characters, in points: Calibri 11's digits
/// are 7 pixels wide, with 5 pixels of padding, at 96 pixels to the inch.
pub fn column_points(width: f64) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    ((width * 7.0 + 5.0).round() * 0.75) as f32
}

/// Lays out a workbook's visible sheets and writes them as a PDF.
pub fn export_workbook_pdf(
    workbook: &Workbook,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    export_workbook_pdf_with(workbook, &PrintOptions::default(), fonts, text_system)
}

/// The ranges of each sheet that print, as `options` asks: the ranges
/// selected, the sheet's print area, or what it uses.
fn printed<'a>(workbook: &'a Workbook, options: &PrintOptions) -> Vec<(&'a Sheet, CellRange)> {
    let area = |sheet: &Sheet| -> Option<CellRange> {
        match sheet.props().page.print_area {
            Some(area) if !options.ignore_print_area => Some(area),
            _ => objects::used_with_objects(workbook, sheet),
        }
    };
    match &options.what {
        PrintWhat::Workbook => workbook
            .sheets()
            .iter()
            .filter(|sheet| !sheet.hidden())
            .filter_map(|sheet| Some((sheet, area(sheet)?)))
            .collect(),
        PrintWhat::Sheet(id) => workbook
            .sheet(*id)
            .and_then(|sheet| Some((sheet, area(sheet)?)))
            .into_iter()
            .collect(),
        PrintWhat::Selection(id, ranges) => workbook
            .sheet(*id)
            .map(|sheet| ranges.iter().map(|range| (sheet, *range)).collect())
            .unwrap_or_default(),
    }
}

/// How much smaller a sheet prints, as its 调整为合适大小 says: a
/// percentage, or shrunk (never grown) to fit so many pages, rounded down
/// to a whole percent as Excel rounds it.
fn scale_of(page: &PageSetup, width: f32, height: f32, room: (f32, f32)) -> f32 {
    match page.scale {
        PageScale::Percent(percent) => f32::from(percent) / 100.0,
        PageScale::FitTo { wide, tall } => {
            let across = if wide > 0 && width > 0.0 {
                room.0 * wide as f32 / width
            } else {
                f32::INFINITY
            };
            let down = if tall > 0 && height > 0.0 {
                room.1 * tall as f32 / height
            } else {
                f32::INFINITY
            };
            let scale = across.min(down).min(1.0);
            ((scale * 100.0).floor() / 100.0).max(0.1)
        }
    }
}

/// Lays out what `options` prints and writes it as a PDF: each range on
/// pages of its sheet's paper, the way up its page setup says, shrunk as
/// it says, split down and then over.
pub fn export_workbook_pdf_with(
    workbook: &Workbook,
    options: &PrintOptions,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Result<PdfFile, PdfError> {
    let mut glyphs = GlyphWriter::new(text_system);
    let mut pdf = krilla::Document::new();
    let mut kept = objects::Kept::default();
    let mut pages = 0;
    for (sheet, area) in printed(workbook, options) {
        let setup = &sheet.props().page;
        let (page_width, page_height) = setup.page_points();
        let layout = SheetLayout::new(workbook, sheet, area, fonts, text_system);
        let room = (page_width - 2.0 * MARGIN, page_height - 2.0 * MARGIN);
        let total_width: f32 = layout.cols.iter().map(|(_, w)| w).sum();
        let total_height: f32 = layout.rows.iter().map(|(_, h)| h).sum();
        let scale = scale_of(setup, total_width, total_height, room);
        let strips = split(&layout.cols, room.0 / scale);
        let bands = split(&layout.rows, room.1 / scale);
        let before = |lines: &[(u32, f32)], first: u32| -> f32 {
            let lines = lines.iter().take_while(|(line, _)| *line < first);
            lines.map(|(_, size)| size).sum()
        };
        for strip in &strips {
            for band in &bands {
                let Some(settings) = PageSettings::from_wh(page_width, page_height) else {
                    return Err(PdfError::Write("页面大小不对".into()));
                };
                let mut page = pdf.start_page_with(settings);
                let mut surface = page.surface();
                surface
                    .push_transform(&Transform::from_row(scale, 0.0, 0.0, scale, MARGIN, MARGIN));
                layout.page(&mut surface, &mut glyphs, strip, band, setup.gridlines);
                let corner = (
                    before(&layout.cols, strip[0].0),
                    before(&layout.rows, band[0].0),
                );
                let total = |lines: &[(u32, f32)]| lines.iter().map(|(_, size)| size).sum();
                let size: (f32, f32) = (total(strip), total(band));
                // As far as the page's cells go, and the line of a frame
                // that ends with them.
                let clip = rect_path(-LINE / 2.0, -LINE / 2.0, size.0 + LINE, size.1 + LINE);
                if let Some(clip) = clip {
                    surface.push_clip_path(&clip, &FillRule::NonZero);
                    let page = (corner, size);
                    layout.objects(
                        &mut surface,
                        &mut glyphs,
                        &mut kept,
                        page,
                        fonts,
                        text_system,
                    );
                    surface.pop();
                }
                surface.pop();
                surface.finish();
                page.finish();
                pages += 1;
            }
        }
    }
    if pages == 0 {
        return Err(PdfError::Write(
            "没有可打印的内容：要打印的工作表是空的，或者都已隐藏。".into(),
        ));
    }
    let meta = workbook.meta();
    let mut metadata = krilla::metadata::Metadata::new()
        .creator("Kernova".into())
        .language("zh-CN".into());
    if let Some(title) = &meta.title {
        metadata = metadata.title(title.clone());
    }
    if let Some(author) = &meta.author {
        metadata = metadata.authors(vec![author.clone()]);
    }
    if let Some(subject) = &meta.subject {
        metadata = metadata.description(subject.clone());
    }
    pdf.set_metadata(metadata);
    let bytes = pdf
        .finish()
        .map_err(|error| PdfError::Write(format!("{error:?}")))?;
    Ok(PdfFile { bytes, pages })
}

/// Splits columns or rows, `(index, size)`, into runs that fit `limit`;
/// one wider than the limit gets a run of its own.
fn split(items: &[(u32, f32)], limit: f32) -> Vec<Vec<(u32, f32)>> {
    let mut runs: Vec<Vec<(u32, f32)>> = Vec::new();
    let mut current: Vec<(u32, f32)> = Vec::new();
    let mut total = 0.0;
    for &(index, size) in items {
        if !current.is_empty() && total + size > limit + 0.01 {
            runs.push(std::mem::take(&mut current));
            total = 0.0;
        }
        current.push((index, size));
        total += size;
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

/// A cell's text, laid out once.
struct CellText {
    text: TextBox,
    v_align: VAlign,
    /// Text that may run on over empty cells to its right.
    overflow: bool,
}

struct SheetLayout<'a> {
    workbook: &'a Workbook,
    sheet: &'a Sheet,
    cols: Vec<(u32, f32)>,
    rows: Vec<(u32, f32)>,
    widths: HashMap<u32, f32>,
    heights: HashMap<u32, f32>,
    texts: HashMap<CellRef, CellText>,
}

fn box_style(workbook: &Workbook, style: &CellStyle) -> BoxStyle {
    let (latin, other) = workbook.fonts_of(style);
    let other = other.filter(|name| !name.is_empty());
    BoxStyle {
        size: style.font_size.unwrap_or(DEFAULT_FONT_SIZE),
        font: Some(latin.to_owned()),
        font_east_asian: style
            .font
            .is_some()
            .then(|| other.unwrap_or(latin).to_owned()),
        bold: style.bold,
        italic: style.italic,
        underline: style.underline,
        strike: style.strike,
        color: style.color.unwrap_or(Color::BLACK),
        ..BoxStyle::default()
    }
}

fn paragraph(text: &str, style: &BoxStyle, align: Alignment) -> BoxParagraph {
    BoxParagraph {
        runs: vec![BoxRun {
            text: text.to_owned(),
            style: style.clone(),
        }],
        alignment: align,
        end_style: style.clone(),
        ..BoxParagraph::default()
    }
}

impl<'a> SheetLayout<'a> {
    fn new(
        workbook: &'a Workbook,
        sheet: &'a Sheet,
        used: CellRange,
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Self {
        let widths: HashMap<u32, f32> = (used.start.col..=used.end.col)
            .map(|c| (c, column_points(sheet.column_width(c))))
            .collect();
        let mut texts = HashMap::new();
        let mut grown: HashMap<u32, f32> = HashMap::new();
        for (at, value) in workbook.filled(sheet.id()) {
            let merge = sheet.merge_at(at);
            if merge.is_some_and(|m| m.start != at) {
                continue;
            }
            let style = workbook.cell_style(sheet.id(), at);
            let shown = workbook.display(sheet.id(), at);
            if shown.is_empty() {
                continue;
            }
            let align = match style.h_align {
                HAlign::Left | HAlign::Fill => Alignment::Left,
                HAlign::Center | HAlign::CenterAcross => Alignment::Center,
                HAlign::Right => Alignment::Right,
                HAlign::Justify => Alignment::Justify,
                HAlign::General => match *value {
                    Value::Number(_) => Alignment::Right,
                    Value::Bool(_) | Value::Error(_) => Alignment::Center,
                    _ => Alignment::Left,
                },
            };
            let width: f32 = match merge {
                Some(m) => (m.start.col..=m.end.col)
                    .map(|c| column_points(sheet.column_width(c)))
                    .sum(),
                None => widths.get(&at.col).copied().unwrap_or(0.0),
            };
            let inner = (width - 2.0 * PAD).max(1.0);
            let boxed = box_style(workbook, style);
            let line = |text: &str| {
                let text = [paragraph(text, &boxed, align)];
                layout_text_box(&text, inner, style.wrap, fonts, text_system)
            };
            // Its own width, and not how far right it reaches.
            let fits = |text: &TextBox| {
                let widths = text.lines.iter().map(|line| line.width);
                widths.fold(0.0, f32::max) <= inner + 0.5
            };
            let mut text = line(&shown);
            if let Value::Number(n) = *value
                && !style.wrap
                && !fits(&text)
            {
                // Excel shows a number too wide for its column with fewer
                // decimals in 常规, and else as #s.
                let narrower = (1..shown.len())
                    .rev()
                    .filter(|_| is_general(style.format_code()))
                    .map_while(|most| general_in(n, most))
                    .map(|text| line(&text))
                    .find(|text| fits(text));
                text = narrower.unwrap_or_else(|| {
                    let hash = line("#").lines.first().map_or(1.0, |line| line.width);
                    let count = (inner / hash.max(1.0)).floor().max(1.0) as usize;
                    line(&"#".repeat(count))
                });
            }
            if merge.is_none() && !sheet.props().rows.contains_key(&at.row) {
                let entry = grown.entry(at.row).or_insert(0.0);
                *entry = entry.max(text.height + 2.0 * 1.5);
            }
            let overflow = !style.wrap
                && merge.is_none()
                && align == Alignment::Left
                && matches!(*value, Value::Text(_));
            texts.insert(
                at,
                CellText {
                    text,
                    v_align: style.v_align,
                    overflow,
                },
            );
        }
        let heights: HashMap<u32, f32> = (used.start.row..=used.end.row)
            .map(|r| {
                // A row the 筛选 hides does not print, as in Excel.
                if sheet.filtered_out(r) {
                    return (r, 0.0);
                }
                let set = sheet.props().rows.get(&r).map(|h| *h as f32);
                let height = set.unwrap_or_else(|| {
                    (kernova_sheet::DEFAULT_ROW_HEIGHT as f32)
                        .max(grown.get(&r).copied().unwrap_or(0.0))
                });
                (r, height)
            })
            .collect();
        let cols = (used.start.col..=used.end.col)
            .map(|c| (c, widths[&c]))
            .collect();
        let rows = (used.start.row..=used.end.row)
            .map(|r| (r, heights[&r]))
            .collect();
        SheetLayout {
            workbook,
            sheet,
            cols,
            rows,
            widths,
            heights,
            texts,
        }
    }

    /// Draws one page's columns and rows, from the top left of the
    /// surface; the caller places and scales it.
    fn page(
        &self,
        surface: &mut Surface<'_>,
        glyphs: &mut GlyphWriter<'_>,
        strip: &[(u32, f32)],
        band: &[(u32, f32)],
        gridlines: bool,
    ) {
        let mut xs = HashMap::new();
        let mut x = 0.0;
        for &(c, w) in strip {
            xs.insert(c, x);
            x += w;
        }
        let mut ys = HashMap::new();
        let mut y = 0.0;
        for &(r, h) in band {
            ys.insert(r, y);
            y += h;
        }
        let (right, bottom) = (x, y);
        let (c0, c1) = (strip[0].0, strip[strip.len() - 1].0);
        let (r0, r1) = (band[0].0, band[band.len() - 1].0);
        let Some(page_clip) = rect_path(0.0, 0.0, right, bottom) else {
            return;
        };
        surface.push_clip_path(&page_clip, &FillRule::NonZero);
        // The rectangle of a cell, or of the merge it starts; `None` for
        // cells a merge covers.
        let bounds = |at: CellRef| -> Option<(f32, f32, f32, f32)> {
            let (x, y) = (*xs.get(&at.col)?, *ys.get(&at.row)?);
            match self.sheet.merge_at(at) {
                Some(m) if m.start != at => None,
                Some(m) => {
                    let w: f32 = (m.start.col..=m.end.col).map(|c| self.width(c)).sum();
                    let h: f32 = (m.start.row..=m.end.row).map(|r| self.height(r)).sum();
                    Some((x, y, w, h))
                }
                None => Some((x, y, self.width(at.col), self.height(at.row))),
            }
        };
        let in_page = |at: &CellRef| (r0..=r1).contains(&at.row) && (c0..=c1).contains(&at.col);
        let cells: Vec<(CellRef, &kernova_sheet::Cell)> =
            self.sheet.cells().filter(|(at, _)| in_page(at)).collect();
        // Fills, then borders, then text.
        for (at, cell) in &cells {
            let style = self.workbook.style(cell.style);
            if let (Some(color), Some((x, y, w, h))) = (style.fill, bounds(*at))
                && let Some(path) = rect_path(x, y, w, h)
            {
                surface.set_fill(Some(fill(to_hsla(color))));
                surface.draw_path(&path);
            }
        }
        surface.set_fill(None);
        if gridlines {
            let mut builder = PathBuilder::new();
            for x in xs.values().copied().chain([right]) {
                builder.move_to(x, 0.0);
                builder.line_to(x, bottom);
            }
            for y in ys.values().copied().chain([bottom]) {
                builder.move_to(0.0, y);
                builder.line_to(right, y);
            }
            if let Some(path) = builder.finish() {
                surface.set_stroke(Some(Stroke {
                    paint: fill(to_hsla(GRIDLINE)).paint,
                    width: 0.25,
                    ..Stroke::default()
                }));
                surface.draw_path(&path);
                surface.set_stroke(None);
            }
        }
        for (at, cell) in &cells {
            let style = self.workbook.style(cell.style);
            if style.borders.is_none() {
                continue;
            }
            let Some((x, y, w, h)) = bounds(*at) else {
                continue;
            };
            // A hidden row or column draws no borders either.
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let sides = [
                (style.borders.top, (x, y, x + w, y)),
                (style.borders.bottom, (x, y + h, x + w, y + h)),
                (style.borders.left, (x, y, x, y + h)),
                (style.borders.right, (x + w, y, x + w, y + h)),
            ];
            for (line, (x1, y1, x2, y2)) in sides {
                let Some(line) = line else {
                    continue;
                };
                let mut builder = PathBuilder::new();
                builder.move_to(x1, y1);
                builder.line_to(x2, y2);
                if let Some(path) = builder.finish() {
                    surface.set_stroke(Some(border_stroke(line)));
                    surface.draw_path(&path);
                }
            }
        }
        surface.set_stroke(None);
        let mut texts: Vec<_> = self.texts.iter().filter(|(at, _)| in_page(at)).collect();
        texts.sort_unstable_by_key(|(at, _)| **at);
        for (at, text) in texts {
            let Some((x, y, w, h)) = bounds(*at) else {
                continue;
            };
            // Text that does not wrap runs on over empty cells to its right.
            let mut clip_w = w;
            if text.overflow && text.text.width > w - 2.0 * PAD {
                let mut c = at.col + 1;
                while c <= c1
                    && clip_w - 2.0 * PAD < text.text.width
                    && self
                        .workbook
                        .value(self.sheet.id(), CellRef::new(at.row, c))
                        .is_empty()
                    && self.sheet.merge_at(CellRef::new(at.row, c)).is_none()
                {
                    clip_w += self.width(c);
                    c += 1;
                }
            }
            let top = match text.v_align {
                VAlign::Top => y + 1.0,
                VAlign::Center => y + (h - text.text.height) / 2.0,
                VAlign::Bottom => y + h - text.text.height - 1.0,
            };
            let Some(clip) = rect_path(x, y, clip_w, h) else {
                continue;
            };
            surface.push_clip_path(&clip, &FillRule::NonZero);
            draw_text_box(glyphs, surface, &text.text, x + PAD, top);
            surface.pop();
        }
        surface.pop();
    }

    fn width(&self, col: u32) -> f32 {
        self.widths
            .get(&col)
            .copied()
            .unwrap_or_else(|| column_points(self.sheet.column_width(col)))
    }

    fn height(&self, row: u32) -> f32 {
        self.heights
            .get(&row)
            .copied()
            .unwrap_or(self.sheet.row_height(row) as f32)
    }
}

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Option<Path> {
    let rect = Rect::from_xywh(x, y, w.max(0.01), h.max(0.01))?;
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    builder.finish()
}

fn border_stroke(line: BorderLine) -> Stroke {
    let (width, dash): (f32, &[f32]) = match line.kind {
        BorderKind::Thin => (0.5, &[]),
        BorderKind::Medium => (1.0, &[]),
        BorderKind::Thick => (1.5, &[]),
        BorderKind::Dashed => (0.5, &[3.0, 1.5]),
        BorderKind::Dotted => (0.5, &[0.75, 0.75]),
        BorderKind::Double => (1.5, &[]),
    };
    Stroke {
        paint: fill(to_hsla(line.color.unwrap_or(Color::BLACK))).paint,
        width,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Miter,
        dash: (!dash.is_empty()).then(|| StrokeDash {
            array: dash.to_vec(),
            offset: 0.0,
        }),
        ..Stroke::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_widths_in_points() {
        assert_eq!(column_points(8.43), 48.0);
        assert_eq!(column_points(0.0), 0.0);
        assert_eq!(column_points(10.0), 56.25);
    }

    #[test]
    fn splits_into_runs_that_fit() {
        let items: Vec<(u32, f32)> = (0..10).map(|i| (i, 100.0)).collect();
        let runs = split(&items, 250.0);
        assert_eq!(runs.len(), 5);
        assert_eq!(runs[0].len(), 2);
        let runs = split(&[(0, 900.0), (1, 10.0)], 250.0);
        assert_eq!(runs.len(), 2);
    }
}
