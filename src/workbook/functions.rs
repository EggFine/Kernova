//! 插入函数, as Excel has it (the dialog, fx and Shift+F3), and the menus of
//! the function library: one of the five hundred functions, found by its
//! name, by its category or by what it does.

use super::WorkbookWindow;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::formula::{Category, FunctionHelp, function_help, functions_in};
use neo_ui::{
    Button, Dialog, DialogFooter, DropdownMenu as _, Input, Menu, MenuItem, Select, SelectOption,
    SmoothUniformListExt as _, SmoothUniformScroll, field, fields,
};
use std::rc::Rc;

/// What 常用函数 lists before any has been used, as in Excel.
const USUAL: [&str; 10] = [
    "SUM",
    "AVERAGE",
    "IF",
    "HYPERLINK",
    "COUNT",
    "MAX",
    "SIN",
    "SUMIF",
    "PMT",
    "STDEV.S",
];

/// Those people look for most, the first first. Of functions that answer a
/// search equally well, these come before the others.
const SOUGHT: [&str; 48] = [
    "SUM",
    "AVERAGE",
    "IF",
    "COUNT",
    "COUNTA",
    "MAX",
    "MIN",
    "ROUND",
    "XLOOKUP",
    "VLOOKUP",
    "SUMIFS",
    "SUMIF",
    "COUNTIFS",
    "COUNTIF",
    "AVERAGEIFS",
    "AVERAGEIF",
    "IFERROR",
    "IFS",
    "INDEX",
    "MATCH",
    "XMATCH",
    "HLOOKUP",
    "FILTER",
    "SORT",
    "UNIQUE",
    "AND",
    "OR",
    "NOT",
    "LEFT",
    "RIGHT",
    "MID",
    "LEN",
    "TEXT",
    "TEXTJOIN",
    "TRIM",
    "SUBSTITUTE",
    "FIND",
    "TODAY",
    "NOW",
    "DATE",
    "DATEDIF",
    "WORKDAY",
    "NETWORKDAYS",
    "RANK.EQ",
    "MEDIAN",
    "SUMPRODUCT",
    "PMT",
    "STDEV.S",
];

/// The functions put in since Kernova started, the last first.
#[derive(Default)]
struct Used(Vec<&'static str>);

impl Global for Used {}

/// 常用函数: those used lately, then Excel's own list, ten in all.
fn usual(cx: &App) -> Vec<&'static FunctionHelp> {
    let used = cx.try_global::<Used>().map_or(&[][..], |used| &used.0);
    let mut names: Vec<&str> = used.to_vec();
    names.extend(USUAL.iter().filter(|name| !used.contains(name)));
    names.truncate(USUAL.len());
    names.into_iter().filter_map(function_help).collect()
}

/// Which functions the dialog lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Usual,
    All,
    Of(Category),
}

/// The functions that answer `query`, the best first: the name itself, names
/// that start with it, names that hold it, what the functions do, what their
/// arguments are; and only if there is none, those whose words have all its
/// characters somewhere.
fn answers(
    query: &str,
    among: impl Iterator<Item = &'static FunctionHelp>,
) -> Vec<&'static FunctionHelp> {
    let query = query.trim().to_lowercase();
    let rank = |help: &FunctionHelp| -> Option<u8> {
        let name = help.name.to_lowercase();
        if name == query {
            Some(0)
        } else if name.starts_with(&query) {
            Some(1)
        } else if name.contains(&query) {
            Some(2)
        } else if help.summary.to_lowercase().contains(&query) {
            Some(3)
        } else if help.args.iter().any(|arg| arg.about.contains(&*query)) {
            Some(4)
        } else {
            query
                .chars()
                .filter(|c| !c.is_whitespace())
                .all(|c| help.summary.contains(c))
                .then_some(5)
        }
    };
    let mut found: Vec<(u8, usize, &'static FunctionHelp)> = among
        .filter_map(|help| {
            let sought = SOUGHT.iter().position(|name| *name == help.name);
            Some((rank(help)?, sought.unwrap_or(SOUGHT.len()), help))
        })
        .collect();
    if found.iter().any(|(rank, ..)| *rank < 5) {
        found.retain(|(rank, ..)| *rank < 5);
    }
    found.sort_by_key(|(rank, sought, _)| (*rank, *sought));
    found.into_iter().map(|(.., help)| help).collect()
}

impl WorkbookWindow {
    /// Starts typing `=NAME(` in the active cell, or adds `NAME(` to what
    /// is being typed.
    pub(super) fn insert_function(
        &mut self,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let used = &mut cx.default_global::<Used>().0;
        used.retain(|known| *known != name);
        used.insert(0, name);
        used.truncate(USUAL.len());
        self.grid.update(cx, |grid, cx| {
            let edit = grid.edit();
            let typed = edit.read(cx).is_editing().then(|| edit.read(cx).text(cx));
            let text = match typed {
                Some(typed) if typed.starts_with('=') => format!("{typed}{name}("),
                _ => format!("={name}("),
            };
            grid.cancel_edit(window, cx);
            grid.begin_edit(Some(text.into()), window, cx);
        });
        cx.notify();
    }

    /// 插入函数: Excel's dialog, to look for a function by what it does or
    /// by category, and start typing it.
    pub(super) fn ask_insert_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("函数的名称，或者想做什么，如“四舍五入”")
        });
        let form = cx.new(|cx| {
            let typed = cx.subscribe(&search, |form: &mut InsertFunctionForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.search(cx);
                }
            });
            let mut form = InsertFunctionForm {
                search: search.clone(),
                shown: Shown::Usual,
                listed: Rc::default(),
                chosen: 0,
                scroll: SmoothUniformScroll::new(),
                put_in: Rc::new(|_, _| {}),
                _typed: typed,
            };
            form.list(cx);
            form
        });
        let book = cx.entity().downgrade();
        let apply: PutIn = {
            let form = form.downgrade();
            Rc::new(move |window, cx| {
                let chosen = form
                    .read_with(cx, |form, _| form.listed.get(form.chosen).copied())
                    .ok()
                    .flatten();
                if let Some(chosen) = chosen {
                    window.close_dialog(cx);
                    let _ =
                        book.update(cx, |this, cx| this.insert_function(chosen.name, window, cx));
                }
            })
        };
        form.update(cx, |form, _| form.put_in = apply.clone());
        Dialog::open(window, cx, move |dialog, _, cx| {
            let none = form.read(cx).listed.is_empty();
            let (on_ok, on_click) = (apply.clone(), apply.clone());
            dialog
                .title("插入函数")
                .w(px(560.))
                .child(form.clone())
                .on_ok(move |_, window, cx| {
                    on_ok(window, cx);
                    false
                })
                .footer(
                    DialogFooter::new().cancel("cancel-function").child(
                        Button::new("apply-function")
                            .primary()
                            .label("确定")
                            .disabled(none)
                            .on_click(move |_, window, cx| on_click(window, cx)),
                    ),
                )
        });
        let focus = search.read(cx).focus_handle(cx);
        cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
    }

    /// A button of 函数库 that drops the functions of a category.
    pub(super) fn library(
        id: &'static str,
        label: &'static str,
        category: Category,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let book = cx.entity().downgrade();
        library_button(id, label).dropdown_menu(move |menu, _, _| {
            functions_menu(menu, &book, functions_in(Some(category)))
        })
    }

    /// 最近使用的函数.
    pub(super) fn used_functions(cx: &mut Context<Self>) -> impl IntoElement {
        let book = cx.entity().downgrade();
        library_button("functions-used", "最近使用的函数")
            .dropdown_menu(move |menu, _, cx| functions_menu(menu, &book, usual(cx).into_iter()))
    }

    /// 其他函数: the categories that have no button.
    pub(super) fn other_functions(cx: &mut Context<Self>) -> impl IntoElement {
        let book = cx.entity().downgrade();
        library_button("functions-other", "其他函数").dropdown_menu(move |menu, _, _| {
            [
                Category::Statistical,
                Category::Engineering,
                Category::Database,
                Category::Information,
                Category::Web,
                Category::Compatibility,
            ]
            .into_iter()
            .fold(menu, |menu, category| {
                let book = book.clone();
                menu.submenu(category.label(), move |menu, _, _| {
                    functions_menu(menu, &book, functions_in(Some(category)))
                })
            })
        })
    }
}

fn library_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .compact()
        .label(label)
        .tooltip(format!("{label}：选一个，开始输入它的参数"))
}

/// The functions to choose from, and 插入函数 to look for others.
fn functions_menu(
    menu: Menu,
    book: &WeakEntity<WorkbookWindow>,
    functions: impl Iterator<Item = &'static FunctionHelp>,
) -> Menu {
    let more = book.clone();
    functions
        .fold(menu, |menu, help| {
            let book = book.clone();
            menu.item(MenuItem::new(help.name).on_click(move |_, window, cx| {
                let _ = book.update(cx, |this, cx| this.insert_function(help.name, window, cx));
            }))
        })
        .separator()
        .item(MenuItem::new("插入函数…").on_click(move |_, window, cx| {
            let _ = more.update(cx, |this, cx| this.ask_insert_function(window, cx));
        }))
}

/// What 确定 does.
type PutIn = Rc<dyn Fn(&mut Window, &mut App)>;

/// The 插入函数 dialog.
struct InsertFunctionForm {
    search: Entity<InputState>,
    shown: Shown,
    /// What the search and the category leave.
    listed: Rc<Vec<&'static FunctionHelp>>,
    chosen: usize,
    scroll: SmoothUniformScroll,
    /// For a double click.
    put_in: PutIn,
    _typed: Subscription,
}

impl InsertFunctionForm {
    /// Lists the functions again, with the first chosen.
    fn list(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value();
        let query = query.trim();
        self.listed = Rc::new(match self.shown {
            Shown::Usual => usual(cx),
            shown => {
                let category = match shown {
                    Shown::Of(category) => Some(category),
                    _ => None,
                };
                if query.is_empty() {
                    functions_in(category).collect()
                } else {
                    answers(query, functions_in(category))
                }
            }
        });
        self.choose(0, cx);
    }

    /// Something else is looked for: among all functions, unless a category
    /// was chosen.
    fn search(&mut self, cx: &mut Context<Self>) {
        if self.shown == Shown::Usual {
            self.shown = Shown::All;
        }
        self.list(cx);
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        self.chosen = at.min(self.listed.len().saturating_sub(1));
        self.scroll
            .handle()
            .scroll_to_item(self.chosen, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// The arrows go through the list while the search has the focus.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        let to = match keystroke.key.as_str() {
            "down" => self.chosen.saturating_add(1),
            "up" => self.chosen.saturating_sub(1),
            "pagedown" => self.chosen.saturating_add(ROWS_SHOWN - 1),
            "pageup" => self.chosen.saturating_sub(ROWS_SHOWN - 1),
            _ => return,
        };
        cx.stop_propagation();
        self.choose(to, cx);
    }
}

/// How many functions the list shows at once, and how tall each is.
const ROWS_SHOWN: usize = 9;
const ROW: Pixels = px(26.);

impl Render for InsertFunctionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let options: Rc<[SelectOption<Shown>]> = [
            SelectOption::new(Shown::Usual, "常用函数"),
            SelectOption::new(Shown::All, "全部"),
        ]
        .into_iter()
        .chain(
            Category::ALL
                .iter()
                .map(|category| SelectOption::new(Shown::Of(*category), category.label())),
        )
        .collect();
        let categories = Select::new("function-category", options)
            .selected(Some(self.shown))
            .on_change({
                let form = form.clone();
                move |shown, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.shown = *shown;
                        form.list(cx);
                    });
                }
            });
        let theme = cx.theme();
        let (accent, accent_text, quiet, hovered) = (
            theme.accent,
            theme.accent_foreground,
            theme.muted_foreground,
            theme.muted,
        );
        let radius = theme.radius;
        let listed = self.listed.clone();
        let chosen = self.chosen;
        let count = listed.len();
        let list = if count == 0 {
            div()
                .p_2()
                .text_sm()
                .text_color(quiet)
                .child("没有找到合适的函数。换一个说法，或者在“全部”里找。")
                .into_any_element()
        } else {
            uniform_list("function-rows", count, move |range, _, _| {
                range
                    .map(|at| {
                        let help = listed[at];
                        let on = at == chosen;
                        let form = form.clone();
                        div()
                            .id(ElementId::NamedInteger("function-item".into(), at as u64))
                            .test_support()
                            .role(Role::ListBoxOption)
                            .aria_label(help.name)
                            .aria_selected(on)
                            .aria_position_in_set(at + 1)
                            .aria_size_of_set(count)
                            .w_full()
                            .h(ROW)
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_3()
                            .rounded(radius)
                            .text_sm()
                            .cursor_pointer()
                            .when(on, |row| row.bg(accent).text_color(accent_text))
                            .when(!on, |row| row.hover(|row| row.bg(hovered)))
                            .child(
                                div()
                                    .w(px(150.))
                                    .flex_shrink_0()
                                    .truncate()
                                    .child(help.name),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .when(!on, |about| about.text_color(quiet))
                                    .child(help.summary),
                            )
                            .on_click(move |event, window, cx| {
                                let twice = event.click_count() > 1;
                                let put_in = form.update(cx, |form, cx| {
                                    form.choose(at, cx);
                                    form.put_in.clone()
                                });
                                if let (true, Ok(put_in)) = (twice, put_in) {
                                    put_in(window, cx);
                                }
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .h(ROW * ROWS_SHOWN as f32)
            .smooth_scrollbar("function-scroll", &self.scroll)
            .into_any_element()
        };
        let about = self.listed.get(self.chosen).map(|help| {
            v_flex()
                .id("function-about")
                .gap_1()
                .text_sm()
                .child(div().font_weight(FontWeight::BOLD).child(help.syntax()))
                .child(help.summary)
        });
        // The dialog leaves less under its title than there is between
        // fields, and the first would stick to it.
        div()
            .pt_3()
            .capture_key_down(cx.listener(Self::key_down))
            .child(
                fields()
                    .child(
                        field()
                            .label("搜索函数")
                            .child(Input::new(&self.search).accessibility_label("搜索函数")),
                    )
                    .child(field().label("选择类别").child(categories))
                    .child(
                        field().label("选择函数").child(
                            div()
                                .id("function-list")
                                .role(Role::ListBox)
                                .aria_label("选择函数")
                                .h(ROW * ROWS_SHOWN as f32 + px(10.))
                                .border_1()
                                .border_color(theme.border)
                                .rounded_md()
                                .p_1()
                                .child(list),
                        ),
                    )
                    // Room for two lines of what it does, so that the dialog
                    // keeps its height from one function to the next.
                    .child(field().child(div().min_h(px(68.)).children(about))),
            )
    }
}

#[cfg(test)]
mod rules {
    use super::*;

    fn first(query: &str) -> &'static str {
        answers(query, functions_in(None))
            .first()
            .map_or("", |help| help.name)
    }

    #[::core::prelude::v1::test]
    fn the_functions_people_mean_come_first() {
        for (query, name) in [
            ("round", "ROUND"),
            ("lookup", "LOOKUP"),
            ("四舍五入", "ROUND"),
            ("平均", "AVERAGE"),
            ("最大", "MAX"),
            ("工作日", "WORKDAY"),
        ] {
            assert_eq!(first(query), name, "{query}");
        }
        assert!(answers("没有这种函数吧龘", functions_in(None)).is_empty());
        for name in USUAL.iter().chain(&SOUGHT) {
            assert!(function_help(name).is_some(), "{name}");
        }
    }
}
