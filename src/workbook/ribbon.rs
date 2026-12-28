//! The workbook window's ribbon: Excel's 开始 tab, with its 剪贴板, 字体,
//! 对齐方式, 数字 and 编辑 groups. Each command restyles the selection
//! through the workbook's edits, so that Ctrl+Z takes it back; the buttons
//! show the formatting of the active cell, as Excel's do.

use super::WorkbookWindow;
use super::charts::{CHART_DESIGN, INSERT};
use super::find::FindMode;
use super::grid::{MOST_CELLS, to_cell_range, to_ref};
use super::paste::Fill;
use crate::colours;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_editor::fonts::{self, FontBook};
use kernova_sheet::{
    BorderKind, BorderLine, Borders, CellRange, CellStyle, Color, DEFAULT_FONT_SIZE, HAlign,
    PasteOptions, PasteWhat, StyleId, VAlign,
};
use neo_look::Hex;
use neo_ui::grid::{GridRange, PasteCells};
use neo_ui::ribbon::{Ribbon, RibbonGroup, RibbonSplitButton, RibbonTab, ribbon_row, ribbon_rows};
use neo_ui::{Button, DropdownMenu as _, MenuItem, Popover, Select, SelectOption, SelectSize};
use std::rc::Rc;

actions!(
    kernova_workbook_format,
    [
        ToggleBold,
        ToggleItalic,
        ToggleUnderline,
        ToggleStrike,
        ToggleRibbon
    ]
);

/// The sizes the size list offers, in points, as Excel's list.
pub(super) const SIZES: [f32; 17] = [
    8., 9., 10., 10.5, 11., 12., 14., 16., 18., 20., 22., 24., 26., 28., 36., 48., 72.,
];

/// The number formats the list offers, as Chinese Excel names them: the
/// name, and the code (`None` for 常规).
pub(super) const NUMBER_FORMATS: [(&str, Option<&str>); 9] = [
    ("常规", None),
    ("数字", Some("0.00")),
    ("货币", Some(CURRENCY)),
    ("短日期", Some("yyyy/m/d")),
    ("长日期", Some("yyyy\"年\"m\"月\"d\"日\"")),
    ("时间", Some("h:mm:ss")),
    ("百分比", Some("0.00%")),
    ("科学记数", Some("0.00E+00")),
    ("文本", Some("@")),
];

/// Chinese Excel's currency format, as 货币 and the currency button set it.
const CURRENCY: &str = "¥#,##0.00;¥-#,##0.00";
/// 百分比样式: Excel's button shows whole percents.
pub(super) const PERCENT: &str = "0%";
/// 千位分隔样式.
pub(super) const THOUSANDS: &str = "#,##0.00";

/// What a border command draws, as the border menu of Excel's 开始 offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BorderPreset {
    Bottom,
    Top,
    Left,
    Right,
    None,
    All,
    Outside,
    ThickOutside,
    DoubleBottom,
    ThickBottom,
}

impl BorderPreset {
    pub(super) const ALL: [BorderPreset; 10] = [
        BorderPreset::Bottom,
        BorderPreset::Top,
        BorderPreset::Left,
        BorderPreset::Right,
        BorderPreset::None,
        BorderPreset::All,
        BorderPreset::Outside,
        BorderPreset::ThickOutside,
        BorderPreset::DoubleBottom,
        BorderPreset::ThickBottom,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            BorderPreset::Bottom => "下框线",
            BorderPreset::Top => "上框线",
            BorderPreset::Left => "左框线",
            BorderPreset::Right => "右框线",
            BorderPreset::None => "无框线",
            BorderPreset::All => "所有框线",
            BorderPreset::Outside => "外侧框线",
            BorderPreset::ThickOutside => "粗外侧框线",
            BorderPreset::DoubleBottom => "双底框线",
            BorderPreset::ThickBottom => "粗下框线",
        }
    }
}

/// How 合并后居中's menu merges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MergeKind {
    /// 合并后居中: one cell, its content centred.
    Center,
    /// 跨越合并: each row of the selection on its own.
    Across,
    /// 合并单元格: one cell, its alignment kept.
    Cells,
}

/// The format painter: the styles it picked up, row by row, and whether it
/// stays on (a double click) until Escape or another click on it.
pub(super) struct Painter {
    styles: Vec<Vec<CellStyle>>,
    sticky: bool,
}

/// The ribbon's own state: whether it is folded, the lists it offers, its
/// colour menus and the colours and border its buttons apply.
pub(super) struct HomeTab {
    /// The ribbon's tab shown: 开始 or 页面布局.
    pub(super) tab: &'static str,
    pub(super) collapsed: crate::state::RibbonVisibility,
    font_options: Rc<[SelectOption<SharedString>]>,
    size_options: Rc<[SelectOption<usize>]>,
    number_options: Rc<[SelectOption<usize>]>,
    fill_open: bool,
    color_open: bool,
    fill_recent: Vec<Hex>,
    color_recent: Vec<Hex>,
    /// What the fill and font colour buttons apply: those used last,
    /// Excel's yellow and red to begin with. `None` is no fill, or the
    /// automatic colour.
    last_fill: Option<Color>,
    last_color: Option<Color>,
    last_border: BorderPreset,
    pub(super) painter: Option<Painter>,
}

impl HomeTab {
    pub(super) fn new(window: &Window) -> Self {
        let fonts = FontBook::new(window.text_system().all_font_names());
        HomeTab {
            collapsed: Default::default(),
            font_options: crate::workspace::font_options(&fonts, false),
            size_options: SIZES
                .iter()
                .enumerate()
                .map(|(at, points)| SelectOption::new(at, size_text(*points)))
                .collect(),
            tab: HOME,
            number_options: NUMBER_FORMATS
                .iter()
                .enumerate()
                .map(|(at, (name, _))| SelectOption::new(at, *name))
                .collect(),
            fill_open: false,
            color_open: false,
            fill_recent: Vec::new(),
            color_recent: Vec::new(),
            last_fill: Some(Color::rgb(0xFF, 0xFF, 0x00)),
            last_color: Some(Color::rgb(0xFF, 0x00, 0x00)),
            last_border: BorderPreset::Bottom,
            painter: None,
        }
    }

    /// Offers these fonts in place of the system's, for a test that needs
    /// fonts this machine may not have.
    #[cfg(test)]
    pub(super) fn use_fonts(&mut self, fonts: FontBook) {
        self.font_options = crate::workspace::font_options(&fonts, false);
    }
}

/// A size as the list writes it: 10.5, or 11 without a point.
fn size_text(points: f32) -> String {
    if points.fract() == 0. {
        format!("{points:.0}")
    } else {
        format!("{points}")
    }
}

/// The next size up or down Excel's list, from any size.
pub(super) fn step_size(points: f32, up: bool) -> f32 {
    if up {
        SIZES
            .iter()
            .copied()
            .find(|size| *size > points + 0.01)
            .unwrap_or_else(|| (points / 10.).floor() * 10. + 10.)
    } else {
        SIZES
            .iter()
            .rev()
            .copied()
            .find(|size| *size < points - 0.01)
            .unwrap_or(1f32.max(points - 1.))
    }
}

/// A format code with one decimal place more (`more`) or less: 0.00 to
/// 0.000 or 0.0, in every section of the code. General starts from the
/// decimals `value` shows in it. Codes with no number in them, such as a
/// date's, come back as they are.
pub(super) fn step_decimals(code: Option<&str>, value: Option<f64>, more: bool) -> Option<String> {
    let code = code.filter(|code| !code.eq_ignore_ascii_case("general"));
    let Some(code) = code else {
        let shown = value
            .map(kernova_sheet::format::general)
            .unwrap_or_default();
        let decimals = match shown.split_once('.') {
            Some((_, after)) if !shown.contains('E') => after.len(),
            _ => 0,
        };
        let decimals = if more {
            decimals + 1
        } else {
            decimals.saturating_sub(1)
        };
        return Some(if decimals == 0 {
            "0".into()
        } else {
            format!("0.{}", "0".repeat(decimals))
        });
    };
    let sections: Vec<String> = split_sections(code)
        .into_iter()
        .map(|section| step_section(&section, more))
        .collect();
    Some(sections.join(";"))
}

/// A code's sections, split at the semicolons outside quotes.
fn split_sections(code: &str) -> Vec<String> {
    let mut sections = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for ch in code.chars() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if ch == ';' && !quoted {
            sections.push(String::new());
            continue;
        }
        sections.last_mut().expect("one section").push(ch);
    }
    sections
}

fn step_section(section: &str, more: bool) -> String {
    let chars: Vec<char> = section.chars().collect();
    // Where each character is: in quotes, escaped or in brackets, which
    // hold no digit placeholders.
    let mut literal = vec![false; chars.len()];
    let (mut quoted, mut bracket, mut escaped) = (false, false, false);
    for (at, ch) in chars.iter().enumerate() {
        if escaped {
            literal[at] = true;
            escaped = false;
        } else if *ch == '\\' {
            literal[at] = true;
            escaped = true;
        } else if *ch == '"' {
            literal[at] = true;
            quoted = !quoted;
        } else if quoted {
            literal[at] = true;
        } else if *ch == '[' {
            literal[at] = true;
            bracket = true;
        } else if *ch == ']' {
            literal[at] = true;
            bracket = false;
        } else if bracket {
            literal[at] = true;
        }
    }
    let placeholder = |at: usize| !literal[at] && matches!(chars[at], '0' | '#' | '?');
    // The mantissa ends at an exponent.
    let end = (0..chars.len())
        .find(|at| !literal[*at] && matches!(chars[*at], 'E' | 'e'))
        .unwrap_or(chars.len());
    let point = (0..end).find(|at| !literal[*at] && chars[*at] == '.');
    let mut out = chars.clone();
    match point {
        Some(point) => {
            let last = (point + 1..end)
                .take_while(|at| placeholder(*at))
                .last()
                .unwrap_or(point);
            if more {
                out.insert(last + 1, '0');
            } else if last > point {
                out.remove(last);
                if last == point + 1 {
                    out.remove(point);
                }
            }
        }
        None if more => {
            if let Some(last) = (0..end).rfind(|at| placeholder(*at)) {
                out.insert(last + 1, '0');
                out.insert(last + 1, '.');
            }
        }
        None => {}
    }
    out.into_iter().collect()
}

/// A change to a cell's look, kept for F4 to make again.
pub(super) type Restyle = Rc<dyn Fn(&mut CellStyle)>;

impl WorkbookWindow {
    /// The style of the active cell, which the buttons show.
    pub(super) fn active_style(&self, cx: &App) -> CellStyle {
        let book = self.sheet_grid(cx);
        let at = to_ref(self.grid.read(cx).selection().active());
        let style = book
            .current_sheet()
            .cell(at)
            .map_or(StyleId::DEFAULT, |cell| cell.style);
        book.workbook.style(style).clone()
    }

    /// The selection's ranges, as the workbook names them.
    fn selected_ranges(&self, cx: &App) -> Vec<CellRange> {
        self.grid
            .read(cx)
            .selection()
            .ranges()
            .iter()
            .map(|range| to_cell_range(*range))
            .collect()
    }

    /// Changes the style of every selected cell with `f`, as one edit.
    /// Typing in a cell is kept first, as Excel keeps it when a command
    /// is given.
    pub(super) fn restyle(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut CellStyle) + 'static,
    ) {
        self.restyle_with(&(Rc::new(f) as Restyle), window, cx);
    }

    fn restyle_with(&mut self, f: &Restyle, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let ranges = self.selected_ranges(cx);
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for range in &ranges {
                    tx.update_style(sheet, *range, |style| f(style))?;
                }
                Ok(())
            });
            cx.notify();
        });
        let again = f.clone();
        self.done(cx, move |this, window, cx| {
            this.restyle_with(&again, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    fn toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.active_style(cx).bold;
        self.restyle(window, cx, move |style| style.bold = on);
    }

    fn toggle_italic(&mut self, _: &ToggleItalic, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.active_style(cx).italic;
        self.restyle(window, cx, move |style| style.italic = on);
    }

    fn toggle_underline(
        &mut self,
        _: &ToggleUnderline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = !self.active_style(cx).underline;
        self.restyle(window, cx, move |style| style.underline = on);
    }

    fn toggle_strike(&mut self, _: &ToggleStrike, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.active_style(cx).strike;
        self.restyle(window, cx, move |style| style.strike = on);
    }

    fn toggle_ribbon(&mut self, _: &ToggleRibbon, window: &mut Window, cx: &mut Context<Self>) {
        self.home.collapsed.toggle(window);
        cx.notify();
    }

    /// The format painter's button: a click picks up the selection's
    /// formats for one paint, a double click for as many as wanted, and a
    /// click while it is on puts it down.
    fn pick_up_formats(&mut self, sticky: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.home.painter.is_some() && !sticky {
            self.home.painter = None;
        } else {
            let selection = self.grid.read(cx).selection().clone();
            let source = selection.last();
            let book = self.sheet_grid(cx);
            let sheet = book.current_sheet();
            let styles = source
                .rows()
                .take(256)
                .map(|row| {
                    source
                        .cols()
                        .take(256)
                        .map(|col| {
                            sheet
                                .cell(to_ref(neo_ui::grid::GridCell::new(row, col)))
                                .map(|cell| book.workbook.style(cell.style).clone())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .collect();
            self.home.painter = Some(Painter { styles, sticky });
        }
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// Paints the formats picked up over the selection, repeating them as
    /// Excel does when the selection is bigger. Called once a selection is
    /// made with the painter on.
    pub(super) fn paint_formats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(painter) = self.home.painter.take() else {
            return;
        };
        let ranges: Vec<GridRange> = self.grid.read(cx).selection().ranges().to_vec();
        let rows = painter.styles.len();
        let cols = painter.styles.first().map_or(0, Vec::len);
        if rows > 0 && cols > 0 {
            self.grid.update(cx, |grid, cx| {
                let book = grid.delegate_mut();
                let sheet = book.sheet;
                let _ = book.edit(|tx| {
                    let mut left = MOST_CELLS;
                    for range in &ranges {
                        for row in range.rows() {
                            for col in range.cols() {
                                if left == 0 {
                                    return Ok(());
                                }
                                left -= 1;
                                let style = painter.styles
                                    [((row - range.start.row) as usize) % rows]
                                    [((col - range.start.col) as usize) % cols]
                                    .clone();
                                let at = to_ref(neo_ui::grid::GridCell::new(row, col));
                                tx.set_style(sheet, CellRange::cell(at), style)?;
                            }
                        }
                    }
                    Ok(())
                });
                cx.notify();
            });
        }
        if painter.sticky {
            self.home.painter = Some(painter);
        }
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// Draws a border preset around or through each selected range.
    pub(super) fn apply_border(
        &mut self,
        preset: BorderPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.last_border = preset;
        self.commit_typing(window, cx);
        let ranges = self.selected_ranges(cx);
        let line = |kind: BorderKind| Some(BorderLine { kind, color: None });
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for range in &ranges {
                    let (top, bottom) = (range.start.row, range.end.row);
                    let (left, right) = (range.start.col, range.end.col);
                    let strip = |r0: u32, r1: u32, c0: u32, c1: u32| {
                        CellRange::new(
                            kernova_sheet::CellRef::new(r0, c0),
                            kernova_sheet::CellRef::new(r1, c1),
                        )
                    };
                    let top_row = strip(top, top, left, right);
                    let bottom_row = strip(bottom, bottom, left, right);
                    let left_col = strip(top, bottom, left, left);
                    let right_col = strip(top, bottom, right, right);
                    match preset {
                        BorderPreset::None => {
                            tx.update_style(sheet, *range, |s| s.borders = Borders::default())?
                        }
                        BorderPreset::All => {
                            tx.update_style(sheet, *range, |s| s.borders = Borders::all_thin())?
                        }
                        BorderPreset::Bottom => tx.update_style(sheet, bottom_row, |s| {
                            s.borders.bottom = line(BorderKind::Thin)
                        })?,
                        BorderPreset::Top => tx.update_style(sheet, top_row, |s| {
                            s.borders.top = line(BorderKind::Thin)
                        })?,
                        BorderPreset::Left => tx.update_style(sheet, left_col, |s| {
                            s.borders.left = line(BorderKind::Thin)
                        })?,
                        BorderPreset::Right => tx.update_style(sheet, right_col, |s| {
                            s.borders.right = line(BorderKind::Thin)
                        })?,
                        BorderPreset::DoubleBottom => tx.update_style(sheet, bottom_row, |s| {
                            s.borders.bottom = line(BorderKind::Double)
                        })?,
                        BorderPreset::ThickBottom => tx.update_style(sheet, bottom_row, |s| {
                            s.borders.bottom = line(BorderKind::Medium)
                        })?,
                        BorderPreset::Outside | BorderPreset::ThickOutside => {
                            let kind = if preset == BorderPreset::Outside {
                                BorderKind::Thin
                            } else {
                                BorderKind::Medium
                            };
                            tx.update_style(sheet, top_row, |s| s.borders.top = line(kind))?;
                            tx.update_style(sheet, bottom_row, |s| s.borders.bottom = line(kind))?;
                            tx.update_style(sheet, left_col, |s| s.borders.left = line(kind))?;
                            tx.update_style(sheet, right_col, |s| s.borders.right = line(kind))?;
                        }
                    }
                }
                Ok(())
            });
            cx.notify();
        });
        self.done(cx, move |this, window, cx| {
            this.apply_border(preset, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// 合并后居中 and its menu. On a merged cell it undoes the merge, as
    /// Excel's button does. When more than the top left cell holds
    /// something, it asks first, as only that cell's content is kept.
    pub(super) fn merge_cells(
        &mut self,
        kind: MergeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let ranges = self.selected_ranges(cx);
        let book = self.sheet_grid(cx);
        let sheet = book.current_sheet();
        let active = to_ref(self.grid.read(cx).selection().active());
        if kind == MergeKind::Center && sheet.props().merges.iter().any(|m| m.contains(active)) {
            self.unmerge_cells(window, cx);
            return;
        }
        // The areas to merge: each range, or each of its rows.
        let areas: Vec<CellRange> = ranges
            .iter()
            .flat_map(|range| -> Vec<CellRange> {
                if kind == MergeKind::Across {
                    (range.start.row..=range.end.row)
                        .map(|row| {
                            CellRange::new(
                                kernova_sheet::CellRef::new(row, range.start.col),
                                kernova_sheet::CellRef::new(row, range.end.col),
                            )
                        })
                        .collect()
                } else {
                    vec![*range]
                }
            })
            .filter(|area| area.len() > 1 && area.len() <= MOST_CELLS)
            .collect();
        if areas.is_empty() {
            return;
        }
        let loses = areas.iter().any(|area| {
            sheet
                .cells_in(*area)
                .filter(|(_, cell)| !cell.is_blank())
                .nth(1)
                .is_some()
        });
        let merge = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.grid.update(cx, |grid, cx| {
                let book = grid.delegate_mut();
                let sheet = book.sheet;
                let _ = book.edit(|tx| {
                    for area in &areas {
                        tx.merge(sheet, *area)?;
                        if kind != MergeKind::Cells {
                            tx.update_style(sheet, CellRange::cell(area.start), |s| {
                                s.h_align = HAlign::Center
                            })?;
                        }
                    }
                    Ok(())
                });
                cx.notify();
            });
            this.done(cx, move |this, window, cx| {
                this.merge_cells(kind, window, cx)
            });
            this.focus_grid(window, cx);
            cx.notify();
        };
        if loses {
            self.ask(
                super::Asked {
                    title: "合并单元格时，仅保留左上角的值，而放弃其他值。".into(),
                    detail: Vec::new(),
                    answers: &[
                        ("确定", super::Answer::Primary),
                        ("取消", super::Answer::Normal),
                    ],
                    escape: 1,
                },
                window,
                cx,
                move |this, answer, window, cx| {
                    if answer == 0 {
                        merge(this, window, cx);
                    }
                },
            );
        } else {
            merge(self, window, cx);
        }
    }

    pub(super) fn unmerge_cells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let ranges = self.selected_ranges(cx);
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for range in &ranges {
                    tx.unmerge(sheet, *range)?;
                }
                Ok(())
            });
            cx.notify();
        });
        self.done(cx, |this, window, cx| this.unmerge_cells(window, cx));
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// 清除's three: everything, the formats, or the contents.
    pub(super) fn clear_cells(&mut self, what: Clear, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_typing(window, cx);
        let ranges = self.selected_ranges(cx);
        self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let _ = book.edit(|tx| {
                for range in &ranges {
                    match what {
                        Clear::All => tx.clear(sheet, *range)?,
                        Clear::Formats => {
                            let usual = tx.workbook().style(StyleId::DEFAULT).clone();
                            tx.update_style(sheet, *range, |s| *s = usual.clone())?
                        }
                        Clear::Contents => tx.clear_contents(sheet, *range)?,
                    }
                }
                Ok(())
            });
            cx.notify();
        });
        self.done(cx, move |this, window, cx| {
            this.clear_cells(what, window, cx)
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// One more or one fewer decimal place, from the active cell's format
    /// and value, in every selected cell.
    fn step_decimals(&mut self, more: bool, window: &mut Window, cx: &mut Context<Self>) {
        let style = self.active_style(cx);
        let book = self.sheet_grid(cx);
        let at = to_ref(self.grid.read(cx).selection().active());
        let value = book
            .current_sheet()
            .cell(at)
            .and_then(|cell| match cell.computed() {
                kernova_sheet::Value::Number(x) => Some(*x),
                _ => None,
            });
        let Some(code) = step_decimals(style.number_format.as_deref(), value, more) else {
            return;
        };
        self.restyle_numbers(window, cx, move |style| {
            style.number_format = Some(code.clone());
        });
    }

    pub(super) fn ribbon(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on_chart = self.chosen_chart(cx).is_some();
        // 图表设计 goes away with the chart selected.
        if self.home.tab == CHART_DESIGN && !on_chart {
            self.home.tab = HOME;
        }
        let groups = if self.home.tab == INSERT {
            self.insert_groups(window, cx)
        } else if self.home.tab == CHART_DESIGN {
            self.chart_design_groups(cx)
        } else if self.home.tab == PAGE_LAYOUT {
            self.page_layout_groups(cx)
        } else if self.home.tab == VIEW {
            self.view_groups(cx)
        } else if self.home.tab == DATA {
            self.data_groups(cx)
        } else if self.home.tab == FORMULAS {
            self.formula_groups(cx)
        } else {
            let style = self.active_style(cx);
            vec![
                self.clipboard_group(cx),
                self.font_group(&style, window, cx),
                self.alignment_group(&style, cx),
                self.number_group(&style, cx),
                self.editing_group(cx),
            ]
        };
        let book = cx.entity().downgrade();
        Ribbon::new("workbook-ribbon")
            .tab(RibbonTab::app("file", "文件"))
            .tab(RibbonTab::new(HOME, "开始"))
            .tab(RibbonTab::new(INSERT, "插入"))
            .tab(RibbonTab::new(PAGE_LAYOUT, "页面布局"))
            .tab(RibbonTab::new(FORMULAS, "公式"))
            .tab(RibbonTab::new(DATA, "数据"))
            .tab(RibbonTab::new(VIEW, "视图"))
            .tab(
                RibbonTab::new(CHART_DESIGN, "图表设计")
                    .contextual()
                    .hidden(!on_chart),
            )
            .selected(self.home.tab)
            .collapsed(self.home.collapsed.folded(window))
            .collapse_shortcut("Ctrl+F1")
            .content_focus(&self.grid.focus_handle(cx))
            // 文件 opens the backstage, at 打开.
            .on_app(move |_, window, cx| {
                let _ = book.update(cx, |this, cx| {
                    this.open_backstage(super::print::BackstagePage::Open, window, cx)
                });
            })
            .on_select(cx.listener(|this, id: &SharedString, window, cx| {
                this.home.tab = [INSERT, PAGE_LAYOUT, FORMULAS, DATA, VIEW, CHART_DESIGN]
                    .into_iter()
                    .find(|tab| *tab == id.as_ref())
                    .unwrap_or(HOME);
                if !this.home.collapsed.folded(window) {
                    this.focus_sheet(window, cx);
                }
                cx.notify();
            }))
            .on_collapse(cx.listener(|this, collapsed: &bool, window, cx| {
                this.home.collapsed.set(*collapsed, window);
                this.focus_grid(window, cx);
                cx.notify();
            }))
            .groups(groups)
            .into_any_element()
    }

    /// A small icon button whose command is the window's.
    fn small(
        &self,
        tool: Tool,
        selected: bool,
        cx: &mut Context<Self>,
        command: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        Button::new(tool.id)
            .ghost()
            .compact()
            .icon(tool.icon)
            .accessibility_label(tool.label)
            .tooltip(tool.tooltip)
            .selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| command(this, window, cx)))
    }

    fn clipboard_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        // To the cells, or to the objects selected over them.
        let sheet = cx.entity();
        let send = move |action: Box<dyn Action>| {
            let sheet = sheet.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let focus = sheet.read(cx).sheet_focus(cx);
                window.focus(&focus, cx);
                focus.dispatch_action(action.as_ref(), window, cx);
            }
        };
        let book = cx.entity().downgrade();
        let paste = RibbonSplitButton::new("paste", IconName::ClipboardPaste, "粘贴")
            .large()
            .tooltip("粘贴 (Ctrl+V)")
            .arrow_label("粘贴选项")
            .on_click(send(Box::new(PasteCells)))
            .menu(move |menu, _, _| {
                let item = |label: &'static str, options: PasteOptions| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.paste_as(options, window, cx));
                    })
                };
                let only = |what| PasteOptions {
                    what,
                    ..PasteOptions::default()
                };
                let special = {
                    let book = book.clone();
                    MenuItem::new("选择性粘贴… (Ctrl+Alt+V)").on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.ask_paste_special(window, cx));
                    })
                };
                menu.item(item("粘贴", PasteOptions::default()))
                    .item(item("公式", only(PasteWhat::Formulas)))
                    .item(item("值", only(PasteWhat::Values)))
                    .item(item("格式", only(PasteWhat::Formats)))
                    .item(item("列宽", only(PasteWhat::ColumnWidths)))
                    .item(item(
                        "转置",
                        PasteOptions {
                            transpose: true,
                            ..PasteOptions::default()
                        },
                    ))
                    .separator()
                    .item(special)
            });
        let labelled =
            |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
                Button::new(id)
                    .ghost()
                    .compact()
                    .icon(icon)
                    .label(label)
                    .tooltip(tip)
            };
        let painting = self.home.painter.is_some();
        let painter = labelled(
            "format-painter",
            IconName::Paintbrush,
            "格式刷",
            "格式刷：单击用一次，双击一直用到按 Esc",
        )
        .selected(painting)
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.pick_up_formats(event.click_count() >= 2, window, cx)
        }));
        RibbonGroup::new("clipboard", "剪贴板")
            .icon(IconName::Clipboard)
            .fold_order(4)
            .child(paste)
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            labelled("cut", IconName::Scissors, "剪切", "剪切 (Ctrl+X)")
                                .on_click(send(Box::new(neo_ui::grid::CutCells))),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            labelled("copy", IconName::Copy, "复制", "复制 (Ctrl+C)")
                                .on_click(send(Box::new(neo_ui::grid::CopyCells))),
                        ),
                    )
                    .child(ribbon_row().child(painter)),
            )
    }

    fn font_group(&self, style: &CellStyle, _: &mut Window, cx: &mut Context<Self>) -> RibbonGroup {
        // One of the theme's fonts by the name it has now.
        let family = self.sheet_grid(cx).workbook.fonts_of(style).0;
        let family = SharedString::from(family.to_owned());
        let points = style.font_size.unwrap_or(DEFAULT_FONT_SIZE);
        let size_at = SIZES.iter().position(|size| (size - points).abs() < 0.01);
        let first_row = ribbon_row()
            .child(
                div().flex_none().w(rems(7.5)).child(
                    Select::new("cell-font", self.home.font_options.clone())
                        .size(SelectSize::Compact)
                        .searchable(true)
                        .menu_width(rems(15.))
                        .selected(Some(family.clone()))
                        .shown_text(fonts::display_name(&family).to_owned())
                        .accessibility_label("字体")
                        .on_change(cx.listener(|this, family: &SharedString, window, cx| {
                            let family = family.to_string();
                            this.restyle(window, cx, move |style| {
                                style.font = Some(family.clone())
                            });
                        })),
                ),
            )
            .child(
                div().flex_none().w(rems(4.)).child(
                    Select::new("cell-font-size", self.home.size_options.clone())
                        .size(SelectSize::Compact)
                        .selected(size_at)
                        .shown_text(size_text(points))
                        .accessibility_label("字号")
                        .on_change(cx.listener(|this, at: &usize, window, cx| {
                            let points = SIZES[*at];
                            this.restyle(window, cx, move |style| style.font_size = Some(points));
                        })),
                ),
            )
            .child(self.small(
                Tool {
                    id: "grow-font",
                    icon: IconName::AArrowUp,
                    label: "增大字号",
                    tooltip: "增大字号",
                },
                false,
                cx,
                |this, window, cx| {
                    this.restyle(window, cx, move |style| {
                        let now = style.font_size.unwrap_or(DEFAULT_FONT_SIZE);
                        style.font_size = Some(step_size(now, true));
                    })
                },
            ))
            .child(self.small(
                Tool {
                    id: "shrink-font",
                    icon: IconName::AArrowDown,
                    label: "减小字号",
                    tooltip: "减小字号",
                },
                false,
                cx,
                |this, window, cx| {
                    this.restyle(window, cx, move |style| {
                        let now = style.font_size.unwrap_or(DEFAULT_FONT_SIZE);
                        style.font_size = Some(step_size(now, false));
                    })
                },
            ));
        let second_row = ribbon_row()
            .child(self.small(
                Tool {
                    id: "bold",
                    icon: IconName::Bold,
                    label: "加粗",
                    tooltip: "加粗 (Ctrl+B)",
                },
                style.bold,
                cx,
                |this, window, cx| this.toggle_bold(&ToggleBold, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "italic",
                    icon: IconName::Italic,
                    label: "倾斜",
                    tooltip: "倾斜 (Ctrl+I)",
                },
                style.italic,
                cx,
                |this, window, cx| this.toggle_italic(&ToggleItalic, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "underline",
                    icon: IconName::Underline,
                    label: "下划线",
                    tooltip: "下划线 (Ctrl+U)",
                },
                style.underline,
                cx,
                |this, window, cx| this.toggle_underline(&ToggleUnderline, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "strike",
                    icon: IconName::Strikethrough,
                    label: "删除线",
                    tooltip: "删除线 (Ctrl+5)",
                },
                style.strike,
                cx,
                |this, window, cx| this.toggle_strike(&ToggleStrike, window, cx),
            ))
            .child(self.border_button(cx))
            .child(self.colour_button(Colouring::Fill, style, cx))
            .child(self.colour_button(Colouring::Text, style, cx));
        RibbonGroup::new("font", "字体")
            .icon(IconName::Type)
            .fold_order(2)
            .child(ribbon_rows().child(first_row).child(second_row))
    }

    fn border_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.home.last_border;
        let book = cx.entity().downgrade();
        RibbonSplitButton::new("borders", IconName::Grid2x2, "边框")
            .tooltip(format!("边框：{}", last.label()))
            .arrow_label("边框选项")
            .on_click(cx.listener(move |this, _, window, cx| this.apply_border(last, window, cx)))
            .menu(move |menu, _, _| {
                BorderPreset::ALL.iter().fold(menu, |menu, preset| {
                    let book = book.clone();
                    let preset = *preset;
                    menu.item(
                        MenuItem::new(preset.label()).on_click(move |_, window, cx| {
                            let _ =
                                book.update(cx, |this, cx| this.apply_border(preset, window, cx));
                        }),
                    )
                })
            })
    }

    fn colour_button(
        &self,
        what: Colouring,
        style: &CellStyle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, icon, label, last, open, now) = match what {
            Colouring::Fill => (
                "fill-color",
                IconName::PaintBucket,
                "填充颜色",
                self.home.last_fill,
                self.home.fill_open,
                style.fill,
            ),
            Colouring::Text => (
                "font-color",
                IconName::Baseline,
                "字体颜色",
                self.home.last_color,
                self.home.color_open,
                style.color,
            ),
        };
        let (menu_id, recent) = match what {
            Colouring::Fill => ("fill-color-menu", &self.home.fill_recent),
            Colouring::Text => ("font-color-menu", &self.home.color_recent),
        };
        let palette = self.sheet_grid(cx).workbook.theme().palette();
        let book = cx.entity().downgrade();
        let menu =
            colours::menu(menu_id, label, palette, now, recent).on_pick(move |pick, window, cx| {
                let color = colours::picked(&palette, pick);
                let _ = book.update(cx, |this, cx| this.apply_colour(what, color, window, cx));
            });
        let menu = match what {
            Colouring::Fill => menu.none("无填充"),
            Colouring::Text => menu.automatic("自动"),
        };
        let on_open_change = cx.listener(move |this, open: &bool, _, cx| {
            match what {
                Colouring::Fill => this.home.fill_open = *open,
                Colouring::Text => this.home.color_open = *open,
            }
            cx.notify();
        });
        let last_name = match (last, what) {
            (Some(colour), _) => colours::name(colour),
            (None, Colouring::Fill) => "无填充".into(),
            (None, Colouring::Text) => "自动".into(),
        };
        RibbonSplitButton::new(id, icon, label)
            .tooltip(format!("{label}：{last_name}"))
            .arrow_label(format!("{label}选项"))
            .on_click(
                cx.listener(move |this, _, window, cx| this.apply_colour(what, last, window, cx)),
            )
            .with_arrow(move |arrow| {
                Popover::new(SharedString::from(format!("{id}-popover")))
                    .open(open)
                    .on_open_change(on_open_change)
                    .trigger(arrow.selected(open))
                    .p_2()
                    .child(menu)
                    .into_any_element()
            })
    }

    fn apply_colour(
        &mut self,
        what: Colouring,
        color: Option<Color>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match what {
            Colouring::Fill => {
                self.home.fill_open = false;
                self.home.last_fill = color;
                if let Some(color) = color {
                    colours::remember(&mut self.home.fill_recent, color);
                }
                self.restyle(window, cx, move |style| style.fill = color);
            }
            Colouring::Text => {
                self.home.color_open = false;
                self.home.last_color = color;
                if let Some(color) = color {
                    colours::remember(&mut self.home.color_recent, color);
                }
                self.restyle(window, cx, move |style| style.color = color);
            }
        }
    }

    fn alignment_group(&self, style: &CellStyle, cx: &mut Context<Self>) -> RibbonGroup {
        let v = |this: &mut Self, align: VAlign, window: &mut Window, cx: &mut Context<Self>| {
            this.restyle(window, cx, move |style| style.v_align = align)
        };
        // A second click on the alignment shown goes back to 常规, as in
        // Excel.
        let h = |this: &mut Self, align: HAlign, window: &mut Window, cx: &mut Context<Self>| {
            let align = if this.active_style(cx).h_align == align {
                HAlign::General
            } else {
                align
            };
            this.restyle(window, cx, move |style| style.h_align = align)
        };
        let wrap = Button::new("wrap-text")
            .ghost()
            .compact()
            .icon(IconName::TextWrap)
            .label("自动换行")
            .tooltip("自动换行：文字在格子里折成几行")
            .selected(style.wrap)
            .on_click(cx.listener(|this, _, window, cx| {
                let on = !this.active_style(cx).wrap;
                this.restyle(window, cx, move |style| style.wrap = on);
            }));
        let book = cx.entity().downgrade();
        let merge = RibbonSplitButton::new("merge-center", IconName::TableCellsMerge, "合并后居中")
            .tooltip("合并后居中：把选中的格子合成一个，内容居中")
            .arrow_label("合并选项")
            .on_click(
                cx.listener(|this, _, window, cx| this.merge_cells(MergeKind::Center, window, cx)),
            )
            .menu(move |menu, _, _| {
                let item = |label: &'static str, kind: Option<MergeKind>| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| match kind {
                            Some(kind) => this.merge_cells(kind, window, cx),
                            None => this.unmerge_cells(window, cx),
                        });
                    })
                };
                menu.item(item("合并后居中", Some(MergeKind::Center)))
                    .item(item("跨越合并", Some(MergeKind::Across)))
                    .item(item("合并单元格", Some(MergeKind::Cells)))
                    .item(item("取消单元格合并", None))
            });
        let first_row = ribbon_row()
            .child(self.small(
                Tool {
                    id: "align-top",
                    icon: IconName::AlignVerticalJustifyStart,
                    label: "顶端对齐",
                    tooltip: "顶端对齐",
                },
                style.v_align == VAlign::Top,
                cx,
                move |this, window, cx| v(this, VAlign::Top, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "align-middle",
                    icon: IconName::AlignVerticalJustifyCenter,
                    label: "垂直居中",
                    tooltip: "垂直居中",
                },
                style.v_align == VAlign::Center,
                cx,
                move |this, window, cx| v(this, VAlign::Center, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "align-bottom",
                    icon: IconName::AlignVerticalJustifyEnd,
                    label: "底端对齐",
                    tooltip: "底端对齐",
                },
                style.v_align == VAlign::Bottom,
                cx,
                move |this, window, cx| v(this, VAlign::Bottom, window, cx),
            ))
            .child(wrap);
        let second_row = ribbon_row()
            .child(self.small(
                Tool {
                    id: "align-left",
                    icon: IconName::TextAlignStart,
                    label: "左对齐",
                    tooltip: "左对齐",
                },
                style.h_align == HAlign::Left,
                cx,
                move |this, window, cx| h(this, HAlign::Left, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "align-center",
                    icon: IconName::TextAlignCenter,
                    label: "居中",
                    tooltip: "居中",
                },
                style.h_align == HAlign::Center,
                cx,
                move |this, window, cx| h(this, HAlign::Center, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "align-right",
                    icon: IconName::TextAlignEnd,
                    label: "右对齐",
                    tooltip: "右对齐",
                },
                style.h_align == HAlign::Right,
                cx,
                move |this, window, cx| h(this, HAlign::Right, window, cx),
            ))
            .child(merge);
        RibbonGroup::new("alignment", "对齐方式")
            .icon(IconName::TextAlignCenter)
            .fold_order(1)
            .child(ribbon_rows().child(first_row).child(second_row))
    }

    fn number_group(&self, style: &CellStyle, cx: &mut Context<Self>) -> RibbonGroup {
        let code = style.number_format.as_deref();
        let chosen = NUMBER_FORMATS
            .iter()
            .position(|(_, known)| match (known, code) {
                (None, None) => true,
                (None, Some(code)) => code.eq_ignore_ascii_case("general"),
                (Some(known), Some(code)) => *known == code,
                (Some(_), None) => false,
            });
        let shown = chosen.map_or("自定义", |at| NUMBER_FORMATS[at].0);
        let list = div().flex_none().w(rems(7.5)).child(
            Select::new("number-format", self.home.number_options.clone())
                .size(SelectSize::Compact)
                .selected(chosen)
                .shown_text(shown)
                .accessibility_label("数字格式")
                .on_change(cx.listener(|this, at: &usize, window, cx| {
                    let code = NUMBER_FORMATS[*at].1.map(str::to_owned);
                    this.restyle_numbers(window, cx, move |style| {
                        style.number_format = code.clone()
                    });
                })),
        );
        let set = |code: &'static str| {
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.restyle_numbers(window, cx, move |style| {
                    style.number_format = Some(code.into())
                })
            }
        };
        let second_row = ribbon_row()
            .child(self.small(
                Tool {
                    id: "currency",
                    icon: IconName::Coins,
                    label: "货币格式",
                    tooltip: "货币格式：¥1,234.50",
                },
                code == Some(CURRENCY),
                cx,
                set(CURRENCY),
            ))
            .child(self.small(
                Tool {
                    id: "percent",
                    icon: IconName::Percent,
                    label: "百分比样式",
                    tooltip: "百分比样式：12%",
                },
                code == Some(PERCENT),
                cx,
                set(PERCENT),
            ))
            .child(self.small(
                Tool {
                    id: "thousands",
                    icon: IconName::Hash,
                    label: "千位分隔样式",
                    tooltip: "千位分隔样式：1,234.50",
                },
                code == Some(THOUSANDS),
                cx,
                set(THOUSANDS),
            ))
            .child(self.small(
                Tool {
                    id: "more-decimals",
                    icon: IconName::DecimalsArrowRight,
                    label: "增加小数位数",
                    tooltip: "增加小数位数",
                },
                false,
                cx,
                |this, window, cx| this.step_decimals(true, window, cx),
            ))
            .child(self.small(
                Tool {
                    id: "fewer-decimals",
                    icon: IconName::DecimalsArrowLeft,
                    label: "减少小数位数",
                    tooltip: "减少小数位数",
                },
                false,
                cx,
                |this, window, cx| this.step_decimals(false, window, cx),
            ));
        RibbonGroup::new("number", "数字")
            .icon(IconName::Hash)
            .fold_order(3)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(list))
                    .child(second_row),
            )
    }

    fn editing_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let book = cx.entity().downgrade();
        let clear = Button::new("clear")
            .ghost()
            .compact()
            .icon(IconName::Eraser)
            .label("清除")
            .tooltip("清除：全部、格式或内容")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, what: Clear| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.clear_cells(what, window, cx));
                    })
                };
                menu.item(item("全部清除", Clear::All))
                    .item(item("清除格式", Clear::Formats))
                    .item(item("清除内容", Clear::Contents))
            });
        let book = cx.entity().downgrade();
        let fill = Button::new("fill")
            .ghost()
            .compact()
            .icon(IconName::ArrowDownToLine)
            .label("填充")
            .tooltip("填充：向下、向右、向上、向左或序列")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, fill: Fill| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.fill(fill, window, cx));
                    })
                };
                let series = {
                    let book = book.clone();
                    MenuItem::new("序列…").on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| this.ask_series(window, cx));
                    })
                };
                menu.item(item("向下 (Ctrl+D)", Fill::Down))
                    .item(item("向右 (Ctrl+R)", Fill::Right))
                    .item(item("向上", Fill::Up))
                    .item(item("向左", Fill::Left))
                    .separator()
                    .item(series)
            });
        let book = cx.entity().downgrade();
        let find = Button::new("find-select")
            .ghost()
            .compact()
            .icon(IconName::Search)
            .label("查找和选择")
            .tooltip("查找、替换和定位")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str,
                            run: fn(
                    &mut WorkbookWindow,
                    &mut Window,
                    &mut Context<WorkbookWindow>,
                )| {
                    let book = book.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = book.update(cx, |this, cx| run(this, window, cx));
                    })
                };
                menu.item(item("查找… (Ctrl+F)", |this, window, cx| {
                    this.open_find(FindMode::Find, window, cx)
                }))
                .item(item("替换… (Ctrl+H)", |this, window, cx| {
                    this.open_find(FindMode::Replace, window, cx)
                }))
                .item(item("转到… (Ctrl+G)", |this, window, cx| {
                    this.ask_go_to(window, cx)
                }))
                .item(item("定位条件…", |this, window, cx| {
                    this.ask_go_to_special(window, cx)
                }))
            });
        let sort_filter = self.sort_filter_menu(cx);
        RibbonGroup::new("editing", "编辑")
            .icon(IconName::Eraser)
            .fold_order(5)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(fill).child(sort_filter))
                    .child(ribbon_row().child(clear))
                    .child(ribbon_row().child(find)),
            )
    }

    /// The window's format keys and the ribbon's fold, as the root's
    /// actions.
    pub(super) fn format_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::toggle_italic))
            .on_action(cx.listener(Self::toggle_underline))
            .on_action(cx.listener(Self::toggle_strike))
            .on_action(cx.listener(Self::toggle_ribbon))
    }
}

/// The ribbon's tabs.
const HOME: &str = "home";
const PAGE_LAYOUT: &str = "page-layout";
const VIEW: &str = "view";
const DATA: &str = "data";
const FORMULAS: &str = "formulas";

/// A small button: its id, icon, the name it is read by, and its tooltip.
struct Tool {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tooltip: &'static str,
}

/// What a colour button colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Colouring {
    Fill,
    Text,
}

/// What 清除 clears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Clear {
    All,
    Formats,
    Contents,
}

pub(super) fn bind_keys(cx: &mut App) {
    let key = |mac: &'static str, other: &'static str| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let context = Some(super::CONTEXT);
    cx.bind_keys([
        KeyBinding::new(key("cmd-b", "ctrl-b"), ToggleBold, context),
        KeyBinding::new(key("cmd-i", "ctrl-i"), ToggleItalic, context),
        KeyBinding::new(key("cmd-u", "ctrl-u"), ToggleUnderline, context),
        KeyBinding::new("ctrl-2", ToggleBold, context),
        KeyBinding::new("ctrl-3", ToggleItalic, context),
        KeyBinding::new("ctrl-4", ToggleUnderline, context),
        // Excel's strikethrough is Ctrl+5.
        KeyBinding::new(key("cmd-shift-x", "ctrl-5"), ToggleStrike, context),
        KeyBinding::new("ctrl-f1", ToggleRibbon, context),
    ]);
}

#[cfg(test)]
mod rules {
    use super::*;

    #[::core::prelude::v1::test]
    fn decimals_go_up_and_down_in_each_section() {
        assert_eq!(
            step_decimals(Some("0.00"), None, true).as_deref(),
            Some("0.000")
        );
        assert_eq!(
            step_decimals(Some("0.00"), None, false).as_deref(),
            Some("0.0")
        );
        assert_eq!(
            step_decimals(Some("0.0"), None, false).as_deref(),
            Some("0")
        );
        assert_eq!(step_decimals(Some("0"), None, false).as_deref(), Some("0"));
        assert_eq!(step_decimals(Some("0"), None, true).as_deref(), Some("0.0"));
        assert_eq!(
            step_decimals(Some("#,##0"), None, true).as_deref(),
            Some("#,##0.0")
        );
        assert_eq!(
            step_decimals(Some("0%"), None, true).as_deref(),
            Some("0.0%")
        );
        assert_eq!(
            step_decimals(Some(CURRENCY), None, true).as_deref(),
            Some("¥#,##0.000;¥-#,##0.000")
        );
        assert_eq!(
            step_decimals(Some("0.00E+00"), None, false).as_deref(),
            Some("0.0E+00")
        );
        // Words in quotes are left alone.
        assert_eq!(
            step_decimals(Some("0\"元.0\""), None, true).as_deref(),
            Some("0.0\"元.0\"")
        );
        // A date has no decimals to change.
        assert_eq!(
            step_decimals(Some("yyyy/m/d"), None, true).as_deref(),
            Some("yyyy/m/d")
        );
    }

    #[::core::prelude::v1::test]
    fn general_starts_from_the_decimals_it_shows() {
        assert_eq!(
            step_decimals(None, Some(1.5), true).as_deref(),
            Some("0.00")
        );
        assert_eq!(step_decimals(None, Some(1.5), false).as_deref(), Some("0"));
        assert_eq!(
            step_decimals(None, Some(12.0), true).as_deref(),
            Some("0.0")
        );
        assert_eq!(
            step_decimals(Some("General"), Some(0.125), false).as_deref(),
            Some("0.00")
        );
        assert_eq!(step_decimals(None, None, true).as_deref(), Some("0.0"));
    }

    #[::core::prelude::v1::test]
    fn sizes_step_through_excels_list() {
        assert_eq!(step_size(11., true), 12.);
        assert_eq!(step_size(11., false), 10.5);
        assert_eq!(step_size(13., true), 14.);
        assert_eq!(step_size(13., false), 12.);
        assert_eq!(step_size(72., true), 80.);
        assert_eq!(step_size(8., false), 7.);
        assert_eq!(size_text(10.5), "10.5");
        assert_eq!(size_text(11.), "11");
    }
}
