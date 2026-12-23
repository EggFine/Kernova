//! The pane's 线条: 无线条, 实线 or 渐变线, then how wide, 复合类型,
//! 短划线类型, 端点类型 and 连接类型, and the arrows of a line.

use super::super::fill::light_variation;
use super::super::line::{CAPS, COMPOUNDS, DASHES, JOINS, default_line, join_index};
use super::super::previews::Previews;
use super::super::{Change, LooksTheme, OnChange, Setting, numbered, part};
use super::fill::{GradientEditor, transparency, with_transparency};
use super::{ColourButton, NumberField, PT, SliderRow, row};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_slides::{Color, EndSize, Fill, LineEndKind, Outline};
use neo_ui::{Segmented, Select, SelectOption, SelectSize};
use std::rc::Rc;

/// The ends a line can have, as PowerPoint names them.
const ENDS: [(LineEndKind, &str); 6] = [
    (LineEndKind::None, "无"),
    (LineEndKind::Triangle, "箭头"),
    (LineEndKind::Arrow, "开放型箭头"),
    (LineEndKind::Stealth, "燕尾箭头"),
    (LineEndKind::Diamond, "菱形箭头"),
    (LineEndKind::Oval, "圆形箭头"),
];

/// How large an end is, wide by long, as PowerPoint's nine.
const END_SIZES: [(EndSize, EndSize, &str); 9] = [
    (EndSize::Small, EndSize::Small, "窄、短"),
    (EndSize::Small, EndSize::Medium, "窄、中等"),
    (EndSize::Small, EndSize::Large, "窄、长"),
    (EndSize::Medium, EndSize::Small, "中等宽、短"),
    (EndSize::Medium, EndSize::Medium, "中等宽、中等长"),
    (EndSize::Medium, EndSize::Large, "中等宽、长"),
    (EndSize::Large, EndSize::Small, "宽、短"),
    (EndSize::Large, EndSize::Medium, "宽、中等"),
    (EndSize::Large, EndSize::Large, "宽、长"),
];

/// The widest line PowerPoint takes, in points.
const WIDEST: f32 = 1584.0;

/// 线条: the kinds, then the line's settings.
#[derive(IntoElement)]
pub(crate) struct LinePane {
    id: SharedString,
    outline: Option<Outline>,
    theme: LooksTheme,
    clear: bool,
    arrows: bool,
    on_change: Option<OnChange<Option<Outline>>>,
}

impl LinePane {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        outline: Option<Outline>,
        theme: LooksTheme,
    ) -> Self {
        LinePane {
            id: id.into(),
            outline,
            theme,
            clear: true,
            arrows: false,
            on_change: None,
        }
    }

    /// Whether 无线条 is one of the kinds.
    #[allow(dead_code)] // The charts' pane takes it.
    pub(crate) fn clear(mut self, clear: bool) -> Self {
        self.clear = clear;
        self
    }

    /// Whether it sets the arrows at the ends: for a line, which has ends.
    pub(crate) fn arrows(mut self, arrows: bool) -> Self {
        self.arrows = arrows;
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Option<Outline>>) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

/// Hands on an edit of the line there is, made where there was none.
fn hand(
    on_change: &Option<OnChange<Option<Outline>>>,
    setting: Option<Setting>,
    edit: impl Fn(&mut Outline) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(on_change) = on_change {
        let change = Change {
            edit: Rc::new(move |outline: &mut Option<Outline>| {
                edit(outline.get_or_insert_with(default_line))
            }),
            done: false,
            setting,
        };
        on_change(change, window, cx);
    }
}

impl RenderOnce for LinePane {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let kinds: Vec<&str> = if self.clear {
            vec!["无线条", "实线", "渐变线"]
        } else {
            vec!["实线", "渐变线"]
        };
        let offset = usize::from(!self.clear);
        let kind: usize = match &self.outline {
            None => 0,
            Some(line) if matches!(line.ink, Fill::Gradient(_)) => 2,
            Some(_) => 1,
        };
        let on_kind = self.on_change.clone();
        let kinds_row = kinds
            .iter()
            .fold(
                Segmented::new(part(&self.id, "kind")).small().trough(),
                |all, name| all.child(*name),
            )
            .selected_index(kind.saturating_sub(offset))
            .on_click(move |at: &usize, window, cx| {
                let chosen = *at + offset;
                if chosen == kind {
                    return;
                }
                let Some(on_change) = &on_kind else {
                    return;
                };
                let change = Change::new(
                    move |outline: &mut Option<Outline>| match chosen {
                        0 => *outline = None,
                        1 => {
                            let line = outline.get_or_insert_with(default_line);
                            let color = line
                                .color()
                                .unwrap_or_else(|| default_line().color().unwrap_or(Color::BLACK));
                            line.ink = Fill::Solid(color);
                        }
                        _ => {
                            let line = outline.get_or_insert_with(default_line);
                            let color = line.color().unwrap_or(Color::BLACK);
                            line.ink = Fill::Gradient(light_variation(color, Some(0.0)));
                        }
                    },
                    false,
                );
                on_change(change, window, cx);
            });
        let mut body = div().flex().flex_col().gap_2().child(kinds_row);
        let Some(line) = self.outline.clone() else {
            return body;
        };
        match &line.ink {
            Fill::Gradient(gradient) => {
                let on_change = self.on_change.clone();
                body = body.child(
                    GradientEditor::new(part(&self.id, "gradient"), gradient.clone(), self.theme)
                        .on_change(Rc::new(move |edit, setting, window, cx| {
                            hand(
                                &on_change,
                                setting,
                                move |line| {
                                    if let Fill::Gradient(gradient) = &mut line.ink {
                                        edit(gradient);
                                    }
                                },
                                window,
                                cx,
                            );
                        })),
                );
            }
            ink => {
                let color = ink.color().unwrap_or(Color::BLACK);
                let on_colour = self.on_change.clone();
                let on_alpha = self.on_change.clone();
                body = body
                    .child(row(
                        "颜色",
                        ColourButton::new(
                            part(&self.id, "colour"),
                            "线条颜色",
                            Some(color),
                            self.theme,
                        )
                        .on_pick(move |picked, window, cx| {
                            if let Some(picked) = picked {
                                hand(
                                    &on_colour,
                                    None,
                                    move |line| {
                                        let alpha =
                                            line.color().map_or(picked.alpha(), |old| old.alpha());
                                        line.ink = Fill::Solid(picked.with_alpha(alpha));
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }),
                        cx,
                    ))
                    .child(
                        SliderRow::new(
                            part(&self.id, "alpha"),
                            "line-alpha",
                            "透明度",
                            transparency(color),
                        )
                        .on_change(Rc::new(
                            move |value, setting, window, cx| {
                                hand(
                                    &on_alpha,
                                    setting,
                                    move |line| {
                                        if let Fill::Solid(color) = &mut line.ink {
                                            *color = with_transparency(*color, value);
                                        }
                                    },
                                    window,
                                    cx,
                                );
                            },
                        )),
                    );
            }
        }
        let on_width = self.on_change.clone();
        body = body.child(row(
            "宽度",
            NumberField::new(part(&self.id, "width"), "线条宽度", line.width as f32 / PT)
                .range(0.0, WIDEST)
                .step(0.25)
                .unit("磅")
                .on_change(Rc::new(move |value, _, window, cx| {
                    hand(
                        &on_width,
                        None,
                        move |line| line.width = (value * PT).round() as i64,
                        window,
                        cx,
                    );
                })),
            cx,
        ));
        // 复合类型: a picture of each.
        let look = cx.theme();
        let (border, ring) = (look.border, look.primary);
        let compounds: Vec<AnyElement> = COMPOUNDS
            .into_iter()
            .enumerate()
            .map(|(index, (compound, name))| {
                let chosen = line.compound == compound;
                let sample = Outline {
                    compound,
                    width: 6 * PT as i64,
                    ..default_line()
                };
                let picture = Previews::line(&sample, &self.theme, (30.0, 16.0), cx);
                let on_change = self.on_change.clone();
                div()
                    .id(numbered(&self.id, "compound", index))
                    .w(px(34.))
                    .h(px(20.))
                    .p(px(1.))
                    .rounded_sm()
                    .border_1()
                    .border_color(if chosen { ring } else { border })
                    .when(chosen, |tile| tile.border_2())
                    .cursor_pointer()
                    .children(picture.map(|picture| img(picture).size_full()))
                    .tooltip(move |window, cx| neo_ui::Tooltip::new(name).build(window, cx))
                    .on_click(move |_, window, cx| {
                        hand(
                            &on_change,
                            None,
                            move |line| line.compound = compound,
                            window,
                            cx,
                        );
                    })
                    .into_any_element()
            })
            .collect();
        body = body.child(row(
            "复合类型",
            div().flex().flex_row().gap_1().children(compounds),
            cx,
        ));
        let dashes: Rc<[SelectOption<usize>]> = DASHES
            .iter()
            .enumerate()
            .map(|(index, (_, name))| SelectOption::new(index, *name))
            .collect();
        let dash_now = DASHES.iter().position(|(dash, _)| *dash == line.dash);
        let on_dash = self.on_change.clone();
        body = body.child(row(
            "短划线类型",
            Select::new(part(&self.id, "dash"), dashes)
                .selected(dash_now)
                .placeholder("自定义")
                .size(SelectSize::Small)
                .flex_1()
                .accessibility_label("短划线类型")
                .on_change(move |at: &usize, window, cx| {
                    let dash = DASHES[*at].0.clone();
                    hand(
                        &on_dash,
                        None,
                        move |line| line.dash = dash.clone(),
                        window,
                        cx,
                    );
                }),
            cx,
        ));
        let on_cap = self.on_change.clone();
        body = body.child(row(
            "端点类型",
            CAPS.into_iter()
                .fold(
                    Segmented::new(part(&self.id, "cap")).small().joined(),
                    |all, (_, name)| all.child(name),
                )
                .selected_index(
                    CAPS.iter()
                        .position(|(cap, _)| *cap == line.cap)
                        .unwrap_or(0),
                )
                .on_click(move |at: &usize, window, cx| {
                    let cap = CAPS[*at].0;
                    hand(&on_cap, None, move |line| line.cap = cap, window, cx);
                }),
            cx,
        ));
        let on_join = self.on_change.clone();
        body = body.child(row(
            "连接类型",
            JOINS
                .into_iter()
                .fold(
                    Segmented::new(part(&self.id, "join")).small().joined(),
                    |all, (_, name)| all.child(name),
                )
                .selected_index(join_index(line.join))
                .on_click(move |at: &usize, window, cx| {
                    let join = JOINS[*at].0;
                    hand(&on_join, None, move |line| line.join = join, window, cx);
                }),
            cx,
        ));
        if self.arrows {
            for (start, kind_label, size_label) in [
                (true, "开始箭头类型", "开始箭头粗细"),
                (false, "结尾箭头类型", "结尾箭头粗细"),
            ] {
                let end = if start { line.head } else { line.tail };
                let which = if start { "head" } else { "tail" };
                let kinds: Rc<[SelectOption<usize>]> = ENDS
                    .iter()
                    .enumerate()
                    .map(|(index, (_, name))| SelectOption::new(index, *name))
                    .collect();
                let on_kind = self.on_change.clone();
                body = body.child(row(
                    kind_label,
                    Select::new(part(&self.id, &format!("{which}-kind")), kinds)
                        .selected(ENDS.iter().position(|(kind, _)| *kind == end.kind))
                        .size(SelectSize::Small)
                        .flex_1()
                        .accessibility_label(kind_label)
                        .on_change(move |at: &usize, window, cx| {
                            let kind = ENDS[*at].0;
                            hand(
                                &on_kind,
                                None,
                                move |line| {
                                    let end = if start {
                                        &mut line.head
                                    } else {
                                        &mut line.tail
                                    };
                                    end.kind = kind;
                                },
                                window,
                                cx,
                            );
                        }),
                    cx,
                ));
                let sizes: Rc<[SelectOption<usize>]> = END_SIZES
                    .iter()
                    .enumerate()
                    .map(|(index, (_, _, name))| SelectOption::new(index, *name))
                    .collect();
                let on_size = self.on_change.clone();
                body =
                    body.child(row(
                        size_label,
                        Select::new(part(&self.id, &format!("{which}-size")), sizes)
                            .selected(END_SIZES.iter().position(|(wide, long, _)| {
                                *wide == end.width && *long == end.length
                            }))
                            .disabled(end.kind == LineEndKind::None)
                            .size(SelectSize::Small)
                            .flex_1()
                            .accessibility_label(size_label)
                            .on_change(move |at: &usize, window, cx| {
                                let (wide, long, _) = END_SIZES[*at];
                                hand(
                                    &on_size,
                                    None,
                                    move |line| {
                                        let end = if start {
                                            &mut line.head
                                        } else {
                                            &mut line.tail
                                        };
                                        (end.width, end.length) = (wide, long);
                                    },
                                    window,
                                    cx,
                                );
                            }),
                        cx,
                    ));
            }
        }
        body
    }
}
