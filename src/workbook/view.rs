//! 视图, as Excel has it: 冻结窗格 (the panes at the active cell, the top
//! row or the first column, and undoing them), showing the formula bar,
//! the gridlines and the headings, and 缩放 (a dialog, 100% and 缩放到选定
//! 区域).

use super::WorkbookWindow;
use super::grid::{column_pixels, row_pixels, to_cell_range, to_ref};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_sheet::CellRef;
use neo_ui::ribbon::{RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, DropdownMenu as _, Input, MenuItem, Segmented, Toast,
    field, fields,
};

/// Room the headings take at 100%, about: the row numbers' width and the
/// column letters' height, in logical pixels.
pub(super) const HEADINGS: (f32, f32) = (46.0, 22.0);

/// 缩放's choices, as Excel's dialog lists them; `None` is 恰好容纳选定区域.
const ZOOMS: [(Option<f32>, &str); 6] = [
    (Some(200.0), "200%"),
    (Some(100.0), "100%"),
    (Some(75.0), "75%"),
    (Some(50.0), "50%"),
    (Some(25.0), "25%"),
    (None, "恰好容纳选定区域"),
];

/// The zoom at which a range `size` pixels wide and tall at 100% fills a
/// view of `room`, as Excel's 缩放到选定区域 makes it: a whole percent from
/// 10% to 400%. The `headings`, as wide and tall as they are at 100%, take
/// room too, and grow with the zoom only from half to twice their size.
pub(super) fn zoom_to_fit(size: (f32, f32), room: (f32, f32), headings: (f32, f32)) -> f32 {
    if size.0 <= 0.0 || size.1 <= 0.0 || room.0 <= 0.0 || room.1 <= 0.0 {
        return 100.0;
    }
    let axis = |size: f32, room: f32, heading: f32| {
        let fit = room / (size + heading);
        if fit > 2.0 {
            (room - 2.0 * heading) / size
        } else if fit < 0.5 {
            (room - 0.5 * heading) / size
        } else {
            fit
        }
    };
    let fit = axis(size.0, room.0, headings.0).min(axis(size.1, room.1, headings.1)) * 100.0;
    fit.floor().clamp(super::LEAST_ZOOM, super::MOST_ZOOM)
}

impl WorkbookWindow {
    /// 冻结窗格: the rows above and the columns left of the active cell; on
    /// panes frozen already, 取消冻结窗格.
    pub(super) fn freeze_at_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let frozen = self.sheet_grid(cx).current_sheet().props().frozen;
        if frozen.is_some() {
            self.freeze(None, window, cx);
            return;
        }
        let active = to_ref(self.grid.read(cx).selection().active());
        if active == CellRef::new(0, 0) {
            return;
        }
        self.freeze(Some(active), window, cx);
    }

    /// Freezes the panes at `at`, or unfreezes them, in one undoable edit.
    pub(super) fn freeze(
        &mut self,
        at: Option<CellRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let result = book.edit(|tx| tx.freeze(sheet, at));
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
        self.focus_grid(window, cx);
    }

    /// 网格线 and 标题 for the sheet shown.
    pub(super) fn set_shown(
        &mut self,
        gridlines: Option<bool>,
        headings: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let props = self.sheet_grid(cx).current_sheet().props();
        let gridlines = gridlines.unwrap_or(!props.gridlines_hidden);
        let headings = headings.unwrap_or(!props.headings_hidden);
        let result = self.grid.update(cx, |grid, cx| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            let result = book.edit(|tx| tx.set_sheet_view(sheet, gridlines, headings));
            cx.notify();
            result
        });
        if let Err(error) = result {
            self.notify(Toast::error(error.to_string()), window, cx);
        }
    }

    /// 缩放到选定区域: the range selected last fills the view.
    pub(super) fn zoom_to_selection(&mut self, cx: &mut Context<Self>) {
        let range = to_cell_range(self.grid.read(cx).selection().last());
        let props = self.sheet_grid(cx).current_sheet().props();
        // Past a few thousand lines the zoom is the least anyway.
        let width: f32 = (range.start.col..=range.end.col.min(range.start.col + 2000))
            .map(|col| {
                column_pixels(
                    props
                        .columns
                        .get(&col)
                        .copied()
                        .unwrap_or(kernova_sheet::DEFAULT_COLUMN_WIDTH),
                )
            })
            .sum();
        let height: f32 = (range.start.row..=range.end.row.min(range.start.row + 2000))
            .map(|row| {
                row_pixels(
                    props
                        .rows
                        .get(&row)
                        .copied()
                        .unwrap_or(kernova_sheet::DEFAULT_ROW_HEIGHT),
                )
            })
            .sum();
        let bounds = self.sheet_bounds.get();
        let headings = if props.headings_hidden {
            (0.0, 0.0)
        } else {
            HEADINGS
        };
        let room = (
            f32::from(bounds.size.width) - 20.0,
            f32::from(bounds.size.height) - 20.0,
        );
        let percent = zoom_to_fit((width, height), room, headings);
        self.set_zoom(percent, cx);
        let start = super::grid::to_cell(range.start);
        self.grid.update(cx, |grid, cx| grid.scroll_to(start, cx));
    }

    /// 缩放: Excel's dialog, with a percentage of one's own.
    pub(super) fn ask_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_dialog(window, cx);
        let now = (self.grid.read(cx).zoom() * 100.0).round();
        let form = cx.new(|cx| ZoomForm {
            chosen: ZOOMS.iter().position(|(zoom, _)| *zoom == Some(now)),
            custom: cx
                .new(|cx| InputState::new(window, cx).default_value(format!("{}", now as i32))),
            error: None,
        });
        let book = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let form = form.clone();
                let book = book.clone();
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(zoom) = form.update(cx, |form, cx| form.validated(cx)) else {
                        return false;
                    };
                    let _ = book.update(cx, |this, cx| {
                        match zoom {
                            Some(percent) => this.set_zoom(percent, cx),
                            None => this.zoom_to_selection(cx),
                        }
                        this.focus_grid(window, cx);
                    });
                    true
                }
            };
            let ok = {
                let apply = apply.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title("缩放")
                .w(px(460.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-zoom").child(
                        Button::new("apply-zoom")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    /// 视图's groups: 显示, 缩放 and 窗口.
    pub(super) fn view_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let props = self.sheet_grid(cx).current_sheet().props();
        let (gridlines, headings) = (!props.gridlines_hidden, !props.headings_hidden);
        let frozen = props.frozen.is_some();
        let book = cx.entity().downgrade();
        let freeze = Button::new("freeze-panes")
            .ghost()
            .compact()
            .icon(IconName::Snowflake)
            .label("冻结窗格")
            .tooltip("冻结窗格：滚动时让一部分行列保持可见")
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
                menu.item(item(
                    if frozen {
                        "取消冻结窗格"
                    } else {
                        "冻结窗格"
                    },
                    |this, window, cx| this.freeze_at_active(window, cx),
                ))
                .item(item("冻结首行", |this, window, cx| {
                    this.freeze(Some(CellRef::new(1, 0)), window, cx)
                }))
                .item(item("冻结首列", |this, window, cx| {
                    this.freeze(Some(CellRef::new(0, 1)), window, cx)
                }))
            });
        let show = RibbonGroup::new("show", "显示")
            .icon(IconName::Grid3x3)
            .fold_order(1)
            .child(
                ribbon_rows()
                    .child(
                        Checkbox::new("show-formula-bar")
                            .label("编辑栏")
                            .checked(self.formula_bar_shown)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.formula_bar_shown = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("show-gridlines")
                            .label("网格线")
                            .checked(gridlines)
                            .on_click(cx.listener(|this, on: &bool, window, cx| {
                                this.set_shown(Some(*on), None, window, cx)
                            })),
                    )
                    .child(
                        Checkbox::new("show-headings")
                            .label("标题")
                            .checked(headings)
                            .on_click(cx.listener(|this, on: &bool, window, cx| {
                                this.set_shown(None, Some(*on), window, cx)
                            })),
                    ),
            );
        let small = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(tip)
        };
        let zoom = RibbonGroup::new("zoom", "缩放")
            .icon(IconName::Search)
            .fold_order(2)
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            small("zoom-dialog", IconName::Search, "缩放", "缩放：选择大小")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.ask_zoom(window, cx)),
                                ),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small("zoom-100", IconName::Percent, "100%", "缩放到 100%")
                                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(100.0, cx))),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            small(
                                "zoom-selection",
                                IconName::Maximize2,
                                "缩放到选定区域",
                                "缩放到选定区域：让选中的格子正好占满窗口",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_to_selection(cx))),
                        ),
                    ),
            );
        let panes = RibbonGroup::new("window", "窗口")
            .icon(IconName::Snowflake)
            .fold_order(3)
            .child(ribbon_rows().child(ribbon_row().child(freeze)));
        vec![show, zoom, panes]
    }
}

struct ZoomForm {
    /// One of [`ZOOMS`], or `None` for the percentage typed.
    chosen: Option<usize>,
    custom: Entity<InputState>,
    error: Option<SharedString>,
}

impl ZoomForm {
    /// The zoom chosen: a percentage, or `None` to fit the selection.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<Option<f32>> {
        if let Some(at) = self.chosen {
            return Some(ZOOMS[at].0);
        }
        let text = self
            .custom
            .read(cx)
            .value()
            .trim()
            .trim_end_matches('%')
            .to_owned();
        match text.parse::<f32>() {
            Ok(percent) if (super::LEAST_ZOOM..=super::MOST_ZOOM).contains(&percent) => {
                self.error = None;
                cx.notify();
                Some(Some(percent.round()))
            }
            _ => {
                self.error = Some("请输入 10 到 400 之间的数。".into());
                cx.notify();
                None
            }
        }
    }
}

impl Render for ZoomForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity().downgrade();
        let choices = ZOOMS
            .iter()
            .fold(Segmented::new("zoom-choice"), |choices, (_, label)| {
                choices.child(*label)
            })
            .when_some(self.chosen, |choices, at| choices.selected_index(at))
            .when(self.chosen.is_none(), |choices| choices.unselected())
            .on_click({
                let form = form.clone();
                move |at, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        form.chosen = Some(*at);
                        cx.notify();
                    });
                }
            });
        let custom = Checkbox::new("zoom-custom")
            .label("自定义")
            .checked(self.chosen.is_none())
            .on_click(move |on, _, cx| {
                let _ = form.update(cx, |form, cx| {
                    form.chosen = if *on { None } else { Some(1) };
                    cx.notify();
                });
            });
        fields()
            .child(field().label("缩放比例").child(choices))
            .child(
                field().child(
                    gpui_kit::component::h_flex()
                        .gap_2()
                        .child(custom)
                        .child(div().w(px(90.)).child(Input::new(&self.custom)))
                        .child("%"),
                ),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

#[cfg(test)]
mod rules {
    use super::*;

    #[::core::prelude::v1::test]
    fn zoom_to_fit_takes_the_tighter_way_in_whole_percents() {
        let none = (0.0, 0.0);
        // 640 by 300 pixels in a view of 960 by 300: as tall as it can be.
        assert_eq!(zoom_to_fit((640.0, 300.0), (960.0, 300.0), none), 100.0);
        assert_eq!(zoom_to_fit((320.0, 60.0), (960.0, 600.0), none), 300.0);
        assert_eq!(
            zoom_to_fit((64.0, 20.0), (960.0, 600.0), none),
            400.0,
            "at most 400%"
        );
        assert_eq!(
            zoom_to_fit((30000.0, 20.0), (960.0, 600.0), none),
            10.0,
            "at least 10%"
        );
        assert_eq!(zoom_to_fit((1000.0, 20.0), (960.0, 600.0), none), 96.0);
        // The headings grow with the zoom, but no more than twice.
        let headings = (46.0, 22.0);
        assert_eq!(
            zoom_to_fit((457.0, 300.0), (1006.0, 900.0), headings),
            200.0
        );
        assert_eq!(
            zoom_to_fit((345.0, 120.0), (1220.0, 501.0), headings),
            326.0
        );
        assert_eq!(
            zoom_to_fit((800.0, 120.0), (1006.0, 900.0), headings),
            118.0
        );
    }
}
