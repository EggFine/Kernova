//! 函数参数, the second step of Excel's 插入函数: a box for each argument of
//! a function, what each gives and what the whole does while they are
//! filled in, and cells picked in the sheet. It stands beside the sheet, as
//! the formula builder of Excel for the Mac does, so that it hides none of
//! the cells to pick.

use super::WorkbookWindow;
use super::grid::{to_cell, to_ref};
use super::typing;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::formula::{
    Expr, FunctionHelp, call_around, first_call, function_help, parse, references_in,
};
use kernova_sheet::{CellRef, SheetId, Value, Workbook};
use neo_ui::grid::{GridDelegate as _, GridHit, GridSelection};
use neo_ui::{Button, Input, Toast};
use std::cell::Cell;
use std::ops::Range;

/// The pane's width.
const WIDTH: Pixels = px(320.);
/// The most arguments Excel takes.
const MOST_ARGUMENTS: usize = 255;
/// How many values of a range or an array are shown.
const SHOWN: usize = 8;

/// The function whose arguments are being filled in.
pub(super) struct Arguments {
    /// The cell the formula goes to.
    sheet: SheetId,
    at: CellRef,
    /// The formula round the function's call.
    before: String,
    after: String,
    help: &'static FunctionHelp,
    inputs: Vec<Entity<InputState>>,
    /// The argument being filled in: the one whose box had the focus last,
    /// as seen when the pane is drawn.
    current: Cell<usize>,
    /// What each argument gives, and the whole formula; empty while there
    /// is nothing to say.
    gives: Vec<String>,
    result: String,
    /// Why there is no result yet.
    lacks: String,
    /// Where cells were picked last: the argument, the place of their
    /// reference in it and its text since, for the next ones to replace.
    picked: Option<(usize, Range<usize>, String)>,
    /// The sheet shown, to tell another sheet from other cells.
    shown: SheetId,
    scroll: ScrollHandle,
    /// What was being typed, to go back to.
    typed: Option<SharedString>,
    _heard: Vec<Subscription>,
}

/// The value as a formula has it: text in quotes.
pub(super) fn written(value: &Value) -> String {
    match value {
        Value::Text(text) => format!("\"{}\"", text.replace('"', "\"\"")),
        Value::Empty => "0".into(),
        value => kernova_sheet::typed_text(value, "General"),
    }
}

/// Values row by row, as an array in a formula; no more than a few.
fn said(rows: &[Vec<Value>]) -> String {
    if let [row] = rows
        && let [value] = &row[..]
    {
        return written(value);
    }
    let mut left = SHOWN;
    let mut out = String::from("{");
    'rows: for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            if left == 0 {
                out.push('…');
                break 'rows;
            }
            left -= 1;
            out.push_str(match (r, c) {
                (0, 0) => "",
                (_, 0) => ";",
                _ => ",",
            });
            out.push_str(&written(value));
        }
    }
    out.push('}');
    // An array's `;` and `…` read as one.
    out.replace(";…", "…").replace(",…", "…")
}

/// What an argument gives. Of a range only the first cells are read, for it
/// may be whole columns.
fn gives(workbook: &Workbook, sheet: SheetId, at: CellRef, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let formula = format!("={text}");
    if let [found] = &references_in(&formula)[..]
        && found.span == (1..formula.len())
    {
        let from = match &found.sheet {
            Some(name) => workbook.sheet_by_name(name).map(|sheet| sheet.id()),
            None => Some(sheet),
        };
        let Some(from) = from else {
            return "#REF!".into();
        };
        let range = found.range;
        let rows: Vec<Vec<Value>> = (range.start.row..=range.end.row)
            .take(SHOWN + 1)
            .map(|row| {
                (range.start.col..=range.end.col)
                    .take(SHOWN + 1)
                    .map(|col| workbook.value(from, CellRef::new(row, col)))
                    .collect()
            })
            .collect();
        return said(&rows);
    }
    workbook
        .evaluate(sheet, at, text)
        .map(|rows| said(&rows))
        .unwrap_or_default()
}

/// An argument as the formula is to have it: text that is no formula, such
/// as `苹果` or `>100`, goes in quotes, as Excel puts it.
fn quoted(workbook: &Workbook, text: &str, named: bool) -> String {
    let text = text.trim();
    if text.is_empty() || text.starts_with('"') || text.starts_with('{') {
        return text.to_owned();
    }
    let is_text = match parse(text) {
        Ok(Expr::Name(name)) => !named && workbook.defined_name(&name).is_none(),
        Ok(_) => false,
        Err(_) => true,
    };
    if is_text {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

impl Arguments {
    /// Whether names may be those that LET or LAMBDA give.
    fn has_names(&self) -> bool {
        let before = self.before.to_uppercase();
        ["LET(", "LAMBDA("].iter().any(|f| before.contains(f))
            || matches!(self.help.name, "LET" | "LAMBDA")
    }

    fn texts(&self, cx: &App) -> Vec<String> {
        self.inputs
            .iter()
            .map(|input| input.read(cx).value().trim().to_owned())
            .collect()
    }

    /// The formula with the arguments as they are.
    fn formula(&self, workbook: &Workbook, cx: &App) -> String {
        let named = self.has_names();
        let mut args: Vec<String> = self
            .texts(cx)
            .iter()
            .map(|text| quoted(workbook, text, named))
            .collect();
        while args.last().is_some_and(String::is_empty) {
            args.pop();
        }
        let (before, name, after) = (&self.before, self.help.name, &self.after);
        format!("{before}{name}({}){after}", args.join(","))
    }

    /// The formula so far, what the boxes give and what it gives.
    #[cfg(test)]
    pub(super) fn so_far(&self, workbook: &Workbook, cx: &App) -> (String, Vec<String>, String) {
        let formula = self.formula(workbook, cx);
        let result = format!("{}{}", self.result, self.lacks);
        (formula, self.gives.clone(), result)
    }

    /// How many boxes there are: one for each argument, and of those that
    /// go on as many more as are filled in and the next.
    fn boxes(&self, filled: usize) -> usize {
        let named = self
            .help
            .args
            .iter()
            .filter(|arg| arg.name != "...")
            .count();
        if named == self.help.args.len() {
            return named.max(filled);
        }
        let repeated = self.help.repeated();
        let more = (filled + repeated).saturating_sub(named).div_ceil(repeated);
        (named + more * repeated).min(MOST_ARGUMENTS)
    }
}

impl WorkbookWindow {
    /// The `fx` button and Shift+F3: the arguments of the function the caret
    /// is in, or of the first one of a formula, or 插入函数 to choose one.
    pub(super) fn function_or_arguments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let edit = grid.edit();
        let edit = edit.read(cx);
        let book = grid.delegate();
        let (text, caret) = if edit.is_editing() {
            let text = edit.text(cx).to_string();
            let caret = edit.caret(cx).map_or(text.len(), |caret| caret.offset);
            (text, Some(caret))
        } else {
            let at = to_ref(grid.selection().active());
            // An array's formula is put in with keys of its own.
            let text = match book.array_formula(at) {
                Some(_) => String::new(),
                None => book.own_text(at).to_string(),
            };
            let caret = first_call(&text);
            (text, caret)
        };
        let known = caret
            .filter(|_| text.starts_with('=') && self.arguments.is_none())
            .filter(|caret| {
                call_around(&text, *caret).is_some_and(|call| function_help(&call.name).is_some())
            });
        match known {
            Some(caret) => self.open_arguments(&text, caret, window, cx),
            None => self.ask_insert_function(window, cx),
        }
    }

    /// Puts a function in the formula being typed, or in one of the
    /// arguments being filled in, or in a formula of its own, and asks for
    /// its arguments.
    pub(super) fn put_function(
        &mut self,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut text, mut caret) = match &self.arguments {
            Some(arguments) => {
                // Into the argument, where its caret is.
                let input = &arguments.inputs.get(arguments.current.get());
                let before: usize = arguments
                    .texts(cx)
                    .iter()
                    .take(arguments.current.get())
                    .map(|text| text.len() + 1)
                    .sum();
                let own = input.map_or(0, |input| input.read(cx).cursor());
                let start = arguments.before.len() + arguments.help.name.len() + 1;
                let args = arguments.texts(cx).join(",");
                let text = format!(
                    "{}{}({args}){}",
                    arguments.before, arguments.help.name, arguments.after
                );
                (text, start + before + own)
            }
            None => {
                let edit = self.grid.read(cx).edit();
                let edit = edit.read(cx);
                let text = edit.text(cx).to_string();
                if edit.is_editing() && text.starts_with('=') {
                    let caret = edit.caret(cx).map_or(text.len(), |caret| caret.offset);
                    (text, caret)
                } else {
                    ("=".to_owned(), 1)
                }
            }
        };
        caret = caret.min(text.len());
        // After a number, a reference or a bracket it is added to it.
        let joins = text[..caret]
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, ')' | '"' | '%' | '#'));
        let call = format!("{}{name}()", if joins { "+" } else { "" });
        text.insert_str(caret, &call);
        self.open_arguments(&text, caret + call.len() - 1, window, cx);
    }

    /// Asks for the arguments of the call round `caret`.
    fn open_arguments(
        &mut self,
        text: &str,
        caret: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(call) = call_around(text, caret) else {
            return;
        };
        let Some(help) = function_help(&call.name) else {
            return;
        };
        let filled: Vec<String> = call
            .args
            .iter()
            .map(|arg| text[arg.clone()].trim().to_owned())
            .collect();
        let (sheet, at, typed) = match self.arguments.take() {
            Some(open) => (open.sheet, open.at, open.typed),
            None => {
                let grid = self.grid.read(cx);
                let edit = grid.edit();
                let edit = edit.read(cx);
                let typed = edit.is_editing().then(|| edit.text(cx));
                let at = to_ref(grid.selection().active());
                (grid.delegate().sheet, at, typed)
            }
        };
        self.grid
            .update(cx, |grid, cx| grid.cancel_edit(window, cx));
        self.arguments = Some(Arguments {
            sheet,
            at,
            before: text[..call.span.start].to_owned(),
            after: text[call.span.end..].to_owned(),
            help,
            inputs: Vec::new(),
            current: Cell::new(call.at),
            gives: Vec::new(),
            result: String::new(),
            lacks: String::new(),
            picked: None,
            shown: self.sheet_grid(cx).sheet,
            scroll: ScrollHandle::new(),
            typed,
            _heard: Vec::new(),
        });
        self.add_boxes(&filled, window, cx);
        self.weigh_arguments(window, cx);
        self.focus_argument(window, cx);
        cx.notify();
    }

    /// Makes boxes until there is one for each argument, from `texts`.
    fn add_boxes(&mut self, texts: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let Some(arguments) = &self.arguments else {
            return;
        };
        let filled = arguments
            .texts(cx)
            .iter()
            .rposition(|text| !text.is_empty())
            .map_or(0, |last| last + 1)
            .max(texts.len());
        for at in arguments.inputs.len()..arguments.boxes(filled) {
            let text = texts.get(at).cloned().unwrap_or_default();
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let heard =
                cx.subscribe_in(
                    &input,
                    window,
                    move |this, _, event, window, cx| match event {
                        InputEvent::Change => {
                            this.add_boxes(&[], window, cx);
                            this.weigh_arguments(window, cx);
                        }
                        InputEvent::PressEnter { .. } => this.keep_arguments(window, cx),
                        InputEvent::Focus | InputEvent::Blur => {}
                    },
                );
            if let Some(arguments) = &mut self.arguments {
                arguments.inputs.push(input);
                arguments._heard.push(heard);
            }
        }
    }

    fn focus_argument(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self
            .arguments
            .as_ref()
            .and_then(|arguments| arguments.inputs.get(arguments.current.get()));
        match input {
            Some(input) => input.clone().update(cx, |input, cx| {
                input.focus(window, cx);
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            }),
            None => self.focus_grid(window, cx),
        }
    }

    /// Works out what the arguments and the formula give.
    fn weigh_arguments(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(arguments) = &self.arguments else {
            return;
        };
        let workbook = &self.sheet_grid(cx).workbook;
        let (sheet, at) = (arguments.sheet, arguments.at);
        let named = arguments.has_names();
        let texts = arguments.texts(cx);
        let each: Vec<String> = texts
            .iter()
            .map(|text| {
                let text = quoted(workbook, text, named);
                let given = gives(workbook, sheet, at, &text);
                // A name LET gives means nothing here.
                if named && given == "#NAME?" {
                    String::new()
                } else {
                    given
                }
            })
            .collect();
        let required = |name: &str| !name.starts_with('[') && name != "...";
        let missing: Vec<&str> = arguments
            .help
            .args
            .iter()
            .enumerate()
            .filter(|(at, arg)| required(arg.name) && texts.get(*at).is_none_or(String::is_empty))
            .map(|(_, arg)| arg.name)
            .collect();
        let formula = arguments.formula(workbook, cx);
        let result = match missing.is_empty() {
            true => workbook.evaluate(sheet, at, formula.trim_start_matches('=')),
            false => None,
        };
        let lacks = match (&result, &missing[..]) {
            (Some(_), _) => String::new(),
            (None, []) => match parse(formula.trim_start_matches('=')) {
                Err(error) => error.to_string(),
                Ok(_) => "Kernova 算不出这个公式".into(),
            },
            (None, missing) => format!("还要填 {}", missing.join("、")),
        };
        if let Some(arguments) = &mut self.arguments {
            arguments.gives = each;
            arguments.result = result.map(|rows| said(&rows)).unwrap_or_default();
            arguments.lacks = lacks;
        }
        self.show_in_bar(Some(formula), cx);
        cx.notify();
    }

    /// Has the formula bar show the formula so far, or the active cell's
    /// again.
    pub(super) fn show_in_bar(&mut self, formula: Option<String>, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            grid.delegate_mut().writing = formula.map(SharedString::from);
            grid.refresh(cx);
        });
    }

    /// Cells were selected in the sheet while the arguments are filled in:
    /// their reference goes into the argument.
    pub(super) fn cells_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let book = grid.delegate();
        let sheet = book.sheet;
        let Some(arguments) = &mut self.arguments else {
            return;
        };
        // Going to another sheet picks nothing there yet.
        if std::mem::replace(&mut arguments.shown, sheet) != sheet {
            return;
        }
        let Some(input) = arguments.inputs.get(arguments.current.get()).cloned() else {
            return;
        };
        let range = grid.selection().last();
        let mut reference = book.reference_text(range, cx).to_string();
        if sheet != arguments.sheet {
            let name = book.current_sheet().name().to_owned();
            let own = Expr::Ref(kernova_sheet::formula::Reference::new(
                Some(name),
                kernova_sheet::formula::Area::Cell(kernova_sheet::formula::Addr {
                    row: 0,
                    col: 0,
                    row_abs: false,
                    col_abs: false,
                }),
            ))
            .to_text();
            let prefix = own.strip_suffix("A1").unwrap_or_default();
            reference.insert_str(0, prefix);
        }
        let text = input.read(cx).value().to_string();
        let place = match &arguments.picked {
            Some((at, place, left)) if *at == arguments.current.get() && *left == text => {
                place.clone()
            }
            _ => {
                let selected = input.read(cx).selected_range();
                let before = text[..selected.start].trim_end();
                let open = before
                    .chars()
                    .last()
                    .is_none_or(|c| "=+-*/^&(,:<>{;".contains(c));
                if open || !selected.is_empty() {
                    selected
                } else {
                    0..text.len()
                }
            }
        };
        let mut new = text;
        new.replace_range(place.clone(), &reference);
        let place = place.start..place.start + reference.len();
        arguments.picked = Some((arguments.current.get(), place.clone(), new.clone()));
        input.update(cx, |input, cx| {
            input.set_value(new, window, cx);
            input.set_selected_range(place.end..place.end, cx);
        });
        self.add_boxes(&[], window, cx);
        self.weigh_arguments(window, cx);
    }

    /// The mouse was let go of over the sheet: what it picked is in the
    /// argument, which takes the keys again.
    pub(super) fn picking_ended(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hit = self.grid.read(cx).hit_test(at);
        if self.arguments.is_none()
            || !matches!(
                hit,
                Some(GridHit::Cell(_) | GridHit::ColumnHeader(_) | GridHit::RowHeader(_))
            )
        {
            return;
        }
        // Also for the cells that were selected before.
        self.cells_picked(window, cx);
        self.focus_argument(window, cx);
    }

    /// Back to the cell the formula goes to.
    fn back_to_target(
        &mut self,
        arguments: &Arguments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(arguments.sheet, window, cx);
        let at = to_cell(arguments.at);
        self.grid.update(cx, |grid, cx| {
            grid.set_selection(GridSelection::cell(at), cx);
            grid.scroll_to(at, cx);
        });
        self.focus_grid(window, cx);
        cx.notify();
    }

    /// 确定: the formula goes into its cell. One that cannot stays here.
    pub(super) fn keep_arguments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(arguments) = self.arguments.take() else {
            return;
        };
        let formula = arguments.formula(&self.sheet_grid(cx).workbook, cx);
        self.show_in_bar(None, cx);
        let (sheet, at) = (arguments.sheet, arguments.at);
        let prefs = crate::state::current(cx).typing;
        let result = self.grid.update(cx, |grid, cx| {
            let result = grid
                .delegate_mut()
                .edit(|tx| typing::fill(tx, sheet, &[at], &formula, &prefs));
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.arguments = Some(arguments);
            self.show_in_bar(Some(formula), cx);
            self.notify(Toast::error(error.to_string()), window, cx);
            return;
        }
        self.back_to_target(&arguments, window, cx);
    }

    /// 取消: the cell stays as it was, and what was being typed is typed
    /// on.
    pub(super) fn drop_arguments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(arguments) = self.arguments.take() else {
            return;
        };
        self.show_in_bar(None, cx);
        self.back_to_target(&arguments, window, cx);
        if let Some(typed) = arguments.typed {
            self.grid.update(cx, |grid, cx| {
                grid.begin_edit(Some(typed), window, cx);
            });
        }
    }

    /// The pane beside the sheet.
    pub(super) fn arguments_pane(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let arguments = self.arguments.as_ref()?;
        let focused =
            |input: &Entity<InputState>| input.read(cx).focus_handle(cx).is_focused(window);
        if let Some(at) = arguments.inputs.iter().position(focused)
            && arguments.current.replace(at) != at
        {
            arguments.scroll.scroll_to_item(at);
        }
        let theme = cx.theme();
        let (quiet, danger) = (theme.muted_foreground, theme.danger);
        let help = arguments.help;
        let workbook = &self.sheet_grid(cx).workbook;
        let equals = |given: &str| {
            let wrong = given.starts_with('#');
            div()
                .min_w_0()
                .text_xs()
                .truncate()
                .text_color(if wrong { danger } else { quiet })
                .child(if given.is_empty() {
                    SharedString::default()
                } else {
                    format!("= {given}").into()
                })
        };
        let boxes = arguments.inputs.iter().enumerate().map(|(at, input)| {
            let name = help.arg_name(at).unwrap_or_default();
            let required = !name.starts_with('[');
            let name: SharedString = name.trim_matches(['[', ']']).to_owned().into();
            let about = help.arg_at(at).map_or("", |at| help.args[at].about);
            // The space under a box is its own, for scrolling to it to leave
            // some.
            v_flex()
                .gap_1()
                .pb_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_sm()
                                .when(required, |label| label.font_weight(FontWeight::BOLD))
                                .child(name.clone()),
                        )
                        .child(
                            equals(arguments.gives.get(at).map_or("", String::as_str))
                                .flex_1()
                                .text_right(),
                        ),
                )
                .child(Input::new(input).accessibility_label(name))
                .when(at == arguments.current.get() && !about.is_empty(), |box_| {
                    box_.child(div().text_xs().text_color(quiet).child(about))
                })
        });
        let formula = arguments.formula(workbook, cx);
        let target = if self.sheet_grid(cx).sheet == arguments.sheet {
            arguments.at.to_string()
        } else {
            let sheet = workbook.sheet(arguments.sheet);
            format!(
                "{}!{}",
                sheet.map_or("", |sheet| sheet.name()),
                arguments.at
            )
        };
        let none = arguments.inputs.is_empty();
        Some(
            v_flex()
                .id("function-arguments")
                .test_support()
                .role(Role::Form)
                .aria_label("函数参数")
                .w(WIDTH)
                .h_full()
                .flex_shrink_0()
                .border_l_1()
                .border_color(theme.border)
                .bg(theme.background)
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                        cx.stop_propagation();
                        this.drop_arguments(window, cx);
                    }
                }))
                .child(
                    v_flex()
                        .px_4()
                        .pt_3()
                        .pb_2()
                        .gap_1()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(div().font_weight(FontWeight::BOLD).child(help.name))
                                .child(div().text_xs().text_color(quiet).child(target)),
                        )
                        .child(div().text_sm().text_color(quiet).child(help.summary)),
                )
                .child(
                    v_flex()
                        .id("function-boxes")
                        .track_scroll(&arguments.scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_4()
                        .pt_2()
                        .when(none, |list| {
                            list.child(div().text_sm().child("这个函数不需要参数。"))
                        })
                        .children(boxes),
                )
                .child(
                    v_flex()
                        .px_4()
                        .py_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .when(!self.formula_bar_shown, |foot| {
                            foot.child(div().text_xs().text_color(quiet).child(formula))
                        })
                        .child(
                            h_flex()
                                .gap_1()
                                .text_sm()
                                .child("计算结果")
                                .child(equals(&arguments.result).flex_1().text_sm()),
                        )
                        .when(!arguments.lacks.is_empty(), |foot| {
                            let lacks = arguments.lacks.clone();
                            foot.child(div().text_xs().text_color(quiet).child(lacks))
                        })
                        .child(
                            h_flex()
                                .justify_end()
                                .gap_2()
                                .child(Button::new("cancel-arguments").label("取消").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.drop_arguments(window, cx)
                                    }),
                                ))
                                .child(
                                    Button::new("apply-arguments")
                                        .primary()
                                        .label("确定")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.keep_arguments(window, cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
