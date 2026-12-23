//! What a cell says of itself besides its value: digits kept as text, of
//! which a number would lose some, have the small green corner Excel gives
//! numbers stored as text, and a button beside the cell that makes them
//! numbers all the same.

use super::WorkbookWindow;
use super::grid::{SheetGrid, to_cell_range, to_ref};
use super::objects::Pane;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_sheet::{CellContent, CellRange, CellRef, Value, long_digits, parse_number};
use neo_ui::grid::{DataGrid, GridCell};
use neo_ui::{Button, DropdownMenu as _, MenuItem};

/// The code of 文本.
const TEXT: &str = "@";
/// How long the sides of a corner are, at 100%.
const CORNER: f32 = 6.0;
/// The button beside the cell, and how far from it.
const BUTTON: f32 = 22.0;
const GAP: f32 = 4.0;

impl SheetGrid {
    /// Whether a cell holds digits kept as text for a number would lose
    /// some of them.
    fn keeps_digits(&self, at: CellRef) -> bool {
        let Some(cell) = self.current_sheet().cell(at) else {
            return false;
        };
        let CellContent::Value(Value::Text(text)) = &cell.content else {
            return false;
        };
        // In 文本 they are what was asked for.
        long_digits(text).is_some() && self.workbook.style(cell.style).format_code() != TEXT
    }
}

/// Paints the corners of the cells in a pane.
pub(super) fn paint_corners(
    pane: &Pane,
    grid: &Entity<DataGrid<SheetGrid>>,
    window: &mut Window,
    cx: &mut App,
) {
    let grid = grid.read(cx);
    let (rows, cols) = (grid.rows(), grid.columns());
    let from = pane.on_sheet(pane.clip.origin);
    let to = pane.on_sheet(pane.clip.bottom_right());
    let rows_shown = rows.index_at(from.y)..=rows.index_at(to.y);
    let cols_shown = cols.index_at(from.x)..=cols.index_at(to.x);
    let mut corners = Vec::new();
    for row in rows_shown {
        if rows.is_hidden(row) {
            continue;
        }
        for col in cols_shown.clone() {
            let place = GridCell { row, col };
            if !cols.is_hidden(col) && grid.delegate().keeps_digits(to_ref(place)) {
                corners.push(pane.on_screen(cols.start(col), rows.start(row)));
            }
        }
    }
    let side = px(CORNER * grid.zoom());
    for at in corners {
        let mut path = PathBuilder::fill();
        path.move_to(at);
        path.line_to(at + point(side, px(0.0)));
        path.line_to(at + point(px(0.0), side));
        path.close();
        if let Ok(path) = path.build() {
            // Office's green, on the sheet's paper in either look.
            window.paint_path(path, rgb(0x217346));
        }
    }
}

impl WorkbookWindow {
    /// The button beside the active cell when it keeps digits as text.
    pub(super) fn digits_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let grid = self.grid.read(cx);
        let active = grid.selection().active();
        if grid.edit().read(cx).is_editing() || !grid.delegate().keeps_digits(to_ref(active)) {
            return None;
        }
        let sheet = self.sheet_bounds.get();
        let cell = grid.cell_bounds(active)?;
        // To its left as Excel has it, for the digits run on to the right;
        // there where nothing is left of it but the headings.
        let headings = match self.sheet_grid(cx).current_sheet().props().headings_hidden {
            true => px(0.0),
            false => px(super::view::HEADINGS.0),
        };
        let left = cell.left() - sheet.left() - px(GAP + BUTTON);
        let x = match left >= headings {
            true => left,
            false => cell.right() - sheet.left() + px(GAP),
        };
        let at = point(x, cell.top() - sheet.top());
        if at.y < px(0.0) || at.x + px(BUTTON) > sheet.size.width {
            return None;
        }
        let book = cx.entity().downgrade();
        let button = Button::new("digits-as-text")
            .outline()
            .xsmall()
            .icon(IconName::TriangleAlert)
            .tooltip("以文本形式存储，免得丢位数")
            .dropdown_menu(move |menu, _, _| {
                let (convert, keep) = (book.clone(), book.clone());
                menu.label("以文本形式存储，免得丢位数")
                    .item(
                        MenuItem::new("转换为数字")
                            .description("数字只有前 15 位，后面的会变成 0")
                            .on_click(move |_, window, cx| {
                                let _ =
                                    convert.update(cx, |this, cx| this.make_numbers(window, cx));
                            }),
                    )
                    .item(
                        MenuItem::new("设为文本格式")
                            .description("不再提示")
                            .on_click(move |_, window, cx| {
                                let _ = keep.update(cx, |this, cx| this.keep_as_text(window, cx));
                            }),
                    )
            });
        let button = div().absolute().left(at.x).top(at.y).child(button);
        Some(button.into_any_element())
    }

    /// The cells with text in what is selected.
    fn selected_texts(&self, cx: &App) -> Vec<(CellRef, String)> {
        let ranges = self.grid.read(cx).selection().ranges();
        let sheet = self.sheet_grid(cx).current_sheet();
        let cells = ranges
            .iter()
            .flat_map(|range| sheet.cells_in(to_cell_range(*range)));
        let texts = cells.filter_map(|(at, cell)| match &cell.content {
            CellContent::Value(Value::Text(text)) => Some((at, text.clone())),
            _ => None,
        });
        texts.collect()
    }

    /// 转换为数字: the selected text that reads as numbers.
    fn make_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet_grid(cx).sheet;
        let texts = self.selected_texts(cx).into_iter();
        let numbers: Vec<(CellRef, f64)> = texts
            .filter_map(|(at, text)| Some((at, parse_number(&text)?.0)))
            .collect();
        self.edit_sheets("无法转换为数字", window, cx, |tx| {
            for (at, number) in numbers {
                tx.set_value(sheet, at, Value::Number(number))?;
            }
            Ok(None)
        });
    }

    /// Makes the format of the selected digits 文本, which leaves nothing to
    /// say of them.
    fn keep_as_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet_grid(cx).sheet;
        let texts = self.selected_texts(cx).into_iter();
        let digits = texts.filter(|(_, text)| long_digits(text).is_some());
        let cells: Vec<CellRef> = digits.map(|(at, _)| at).collect();
        self.edit_sheets("无法更改格式", window, cx, |tx| {
            for at in cells {
                tx.update_style(sheet, CellRange::cell(at), |style| {
                    style.number_format = Some(TEXT.into());
                })?;
            }
            Ok(None)
        });
    }
}
