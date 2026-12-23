//! The pane's 填充 and the gradient editor it shares with 线条: 无填充,
//! 纯色, 渐变 with its type, direction, angle and stops, 图片 and 图案,
//! each with what PowerPoint sets there.

use super::super::fill::{
    DIRECTIONS, base_colour, choose_picture, dark_variation, kind_of, light_variation,
    pattern_name, patterns,
};
use super::super::previews::Previews;
use super::super::{Change, LooksTheme, OnChange, OnPicture, Setting, numbered, part};
use super::{ColourButton, NumberField, OnNumber, SliderRow, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_slides::{
    Color, Fill, Gradient, GradientShape, Insets, MAX_STOPS, PatternFill, PictureMode, Share, Stop,
    ThemeSlot,
};
use neo_ui::{Button, Checkbox, Popover, Segmented};
use std::rc::Rc;

/// The kinds of fill, as the pane lists them.
const KINDS: [&str; 5] = ["无填充", "纯色", "渐变", "图片", "图案"];

/// A colour's transparency, as the pane writes it: 0 to 100.
pub(super) fn transparency(color: Color) -> f32 {
    ((1.0 - color.alpha().fraction() as f32) * 100.0).round()
}

/// A colour with the transparency `percent`.
pub(super) fn with_transparency(color: Color, percent: f32) -> Color {
    color.with_alpha(Share::of(f64::from(1.0 - percent / 100.0)))
}

/// What the fill page keeps while it is shown: 图片 chosen before there
/// is a picture, and which stop of a gradient its controls are for.
struct FillPaneState {
    picture: bool,
}

/// 填充: the kinds, then the settings of the one there is.
#[derive(IntoElement)]
pub(crate) struct FillPane {
    id: SharedString,
    fill: Fill,
    theme: LooksTheme,
    clear: bool,
    presets: Vec<Gradient>,
    pictures: Option<(&'static str, OnPicture)>,
    on_change: Option<OnChange<Fill>>,
}

impl FillPane {
    pub(crate) fn new(id: impl Into<SharedString>, fill: Fill, theme: LooksTheme) -> Self {
        FillPane {
            id: id.into(),
            fill,
            theme,
            clear: true,
            presets: Vec::new(),
            pictures: None,
            on_change: None,
        }
    }

    /// Whether 无填充 is one of the kinds: not for a slide's background.
    pub(crate) fn clear(mut self, clear: bool) -> Self {
        self.clear = clear;
        self
    }

    /// The gradients 预设渐变 offers first, as a background's.
    pub(crate) fn presets(mut self, presets: Vec<Gradient>) -> Self {
        self.presets = presets;
        self
    }

    /// 图片, for what a picture fills (形状, 幻灯片), handing the file read.
    pub(crate) fn pictures(mut self, what: &'static str, on_picture: OnPicture) -> Self {
        self.pictures = Some((what, on_picture));
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Fill>) -> Self {
        self.on_change = Some(on_change);
        self
    }

    /// Hands on a change to the fill there is, if it is of `kind` still.
    fn hand(&self, setting: Option<Setting>, edit: impl Fn(&mut Fill) + 'static) -> Hand {
        let on_change = self.on_change.clone();
        let edit = Rc::new(edit);
        Rc::new(move |window, cx| {
            if let Some(on_change) = &on_change {
                let edit = edit.clone();
                let change = Change {
                    edit: Rc::new(move |fill: &mut Fill| edit(fill)),
                    done: false,
                    setting,
                };
                on_change(change, window, cx);
            }
        })
    }

    /// The gradient 渐变 starts from: the first ready-made one, or the
    /// colour there is in 浅色变体.
    fn first_gradient(&self) -> Gradient {
        self.presets
            .first()
            .cloned()
            .unwrap_or_else(|| light_variation(base_colour(&self.fill), Some(90.0)))
    }
}

type Hand = Rc<dyn Fn(&mut Window, &mut App)>;

impl RenderOnce for FillPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(part(&self.id, "state"), cx, |_, _| FillPaneState {
            picture: false,
        });
        let picture_chosen = state.read(cx).picture;
        // The kinds shown: 无填充 where it may be clear, 图片 where there
        // can be pictures.
        let shown: Vec<usize> = (0..KINDS.len())
            .filter(|kind| (*kind != 0 || self.clear) && (*kind != 3 || self.pictures.is_some()))
            .collect();
        let kind = match &self.fill {
            Fill::None => 0,
            _ if picture_chosen && !matches!(self.fill, Fill::Picture(_)) => 3,
            fill => kind_of(fill) + 1,
        };
        let at = shown.iter().position(|each| *each == kind).unwrap_or(0);
        let kinds = shown
            .iter()
            .fold(
                Segmented::new(part(&self.id, "kind")).small().trough(),
                |all, kind| all.child(KINDS[*kind]),
            )
            .selected_index(at)
            .on_click({
                let shown = shown.clone();
                let state = state.clone();
                let (fill, theme, gradient) =
                    (self.fill.clone(), self.theme, self.first_gradient());
                let on_change = self.on_change.clone();
                move |at: &usize, window, cx| {
                    let kind = shown[*at];
                    state.update(cx, |state, cx| {
                        state.picture = kind == 3;
                        cx.notify();
                    });
                    let base = base_colour(&fill);
                    let new = match kind {
                        0 => Some(Fill::None),
                        1 => Some(Fill::Solid(base)),
                        2 => Some(Fill::Gradient(gradient.clone())),
                        4 => Some(Fill::Pattern(PatternFill {
                            pattern: patterns()
                                .next()
                                .unwrap_or(kernova_slides::Pattern::Percent5),
                            ink: base,
                            paper: Color::theme(ThemeSlot::Background1),
                        })),
                        _ => None,
                    };
                    let _ = theme;
                    match (new, &on_change) {
                        (Some(new), Some(on_change)) if kind_of_pane(&fill) != kind => on_change(
                            Change::new(move |now: &mut Fill| *now = new.clone(), false),
                            window,
                            cx,
                        ),
                        _ => window.refresh(),
                    }
                }
            });
        let body = match kind {
            1 => Some(self.solid(cx)),
            2 => Some(self.gradient(cx)),
            3 => Some(self.picture(cx)),
            4 => Some(self.pattern(cx)),
            _ => None,
        };
        div().flex().flex_col().gap_2().child(kinds).children(body)
    }
}

/// Which of the pane's kinds a fill is.
fn kind_of_pane(fill: &Fill) -> usize {
    match fill {
        Fill::None => 0,
        fill => kind_of(fill) + 1,
    }
}

impl FillPane {
    /// 纯色: its colour and transparency.
    fn solid(&self, cx: &mut App) -> AnyElement {
        let color = self.fill.color().unwrap_or(Color::BLACK);
        let on_colour = self.on_change.clone();
        let colour =
            ColourButton::new(part(&self.id, "solid"), "填充颜色", Some(color), self.theme)
                .on_pick(move |picked, window, cx| {
                    if let (Some(picked), Some(on_change)) = (picked, &on_colour) {
                        on_change(
                            Change::new(
                                move |fill: &mut Fill| {
                                    let alpha =
                                        fill.color().map_or(picked.alpha(), |old| old.alpha());
                                    *fill = Fill::Solid(picked.with_alpha(alpha));
                                },
                                false,
                            ),
                            window,
                            cx,
                        );
                    }
                });
        let on_alpha = self.on_change.clone();
        let alpha = SliderRow::new(
            part(&self.id, "solid-alpha"),
            "fill-solid-alpha",
            "透明度",
            transparency(color),
        )
        .on_change(Rc::new(move |value, setting, window, cx| {
            if let Some(on_change) = &on_alpha {
                let change = Change {
                    edit: Rc::new(move |fill: &mut Fill| {
                        if let Fill::Solid(color) = fill {
                            *color = with_transparency(*color, value);
                        }
                    }),
                    done: false,
                    setting,
                };
                on_change(change, window, cx);
            }
        }));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(row("颜色", colour, cx))
            .child(alpha)
            .into_any_element()
    }

    /// 渐变: the gradient editor, and 与形状一起旋转.
    fn gradient(&self, cx: &mut App) -> AnyElement {
        let Fill::Gradient(gradient) = &self.fill else {
            return div().into_any_element();
        };
        let on_change = self.on_change.clone();
        let editor = GradientEditor::new(part(&self.id, "gradient"), gradient.clone(), self.theme)
            .kinds(true)
            .presets(self.presets.clone())
            .on_change(Rc::new(move |edit, setting, window, cx| {
                if let Some(on_change) = &on_change {
                    let change = Change {
                        edit: Rc::new(move |fill: &mut Fill| {
                            if let Fill::Gradient(gradient) = fill {
                                edit(gradient);
                            }
                        }),
                        done: false,
                        setting,
                    };
                    on_change(change, window, cx);
                }
            }));
        let turns = gradient.turns;
        let on_turns = self.hand(None, move |fill| {
            if let Fill::Gradient(gradient) = fill {
                gradient.turns = !turns;
            }
        });
        let _ = cx;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(editor)
            .child(
                Checkbox::new(part(&self.id, "gradient-turns"))
                    .label("与形状一起旋转")
                    .checked(turns)
                    .on_click(move |_, window, cx| on_turns(window, cx)),
            )
            .into_any_element()
    }

    /// 图片: where it comes from, stretched or tiled, its transparency and
    /// whether it turns with the shape.
    fn picture(&self, cx: &mut App) -> AnyElement {
        let insert = self.pictures.clone().map(|(what, on_picture)| {
            let label: SharedString = format!("插入{what}图片…").into();
            Button::new(part(&self.id, "picture-choose"))
                .outline()
                .compact()
                .icon(IconName::Image)
                .label("插入…")
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(move |_, window, cx| choose_picture(on_picture.clone(), window, cx))
        });
        let mut body =
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(row("图片源", div().children(insert), cx));
        if let Fill::Picture(picture) = &self.fill {
            let tiled = matches!(picture.mode, PictureMode::Tile { .. });
            let on_mode = self.on_change.clone();
            let fit = Segmented::new(part(&self.id, "picture-fit"))
                .small()
                .joined()
                .child("拉伸")
                .child("平铺")
                .selected_index(usize::from(tiled))
                .on_click(move |at: &usize, window, cx| {
                    let tile = *at == 1;
                    if let Some(on_change) = &on_mode {
                        on_change(
                            Change::new(
                                move |fill: &mut Fill| {
                                    if let Fill::Picture(picture) = fill {
                                        picture.mode = if tile {
                                            PictureMode::tiled()
                                        } else {
                                            PictureMode::default()
                                        };
                                    }
                                },
                                false,
                            ),
                            window,
                            cx,
                        );
                    }
                });
            let on_alpha = self.on_change.clone();
            let alpha = SliderRow::new(
                part(&self.id, "picture-alpha"),
                "fill-picture-alpha",
                "透明度",
                ((1.0 - picture.alpha) * 100.0).round(),
            )
            .on_change(Rc::new(move |value, setting, window, cx| {
                if let Some(on_change) = &on_alpha {
                    let change = Change {
                        edit: Rc::new(move |fill: &mut Fill| {
                            if let Fill::Picture(picture) = fill {
                                picture.alpha = 1.0 - value / 100.0;
                            }
                        }),
                        done: false,
                        setting,
                    };
                    on_change(change, window, cx);
                }
            }));
            let turns = picture.turns;
            let on_turns = self.hand(None, move |fill| {
                if let Fill::Picture(picture) = fill {
                    picture.turns = !turns;
                }
            });
            body = body.child(row("放置方式", fit, cx)).child(alpha).child(
                Checkbox::new(part(&self.id, "picture-turns"))
                    .label("与形状一起旋转")
                    .checked(turns)
                    .on_click(move |_, window, cx| on_turns(window, cx)),
            );
        }
        body.into_any_element()
    }

    /// 图案: the 48 patterns, then 前景 and 背景.
    fn pattern(&self, cx: &mut App) -> AnyElement {
        let Fill::Pattern(now) = &self.fill else {
            return div().into_any_element();
        };
        let now = *now;
        let look = cx.theme();
        let (border, ring) = (look.border, look.primary);
        let tiles: Vec<AnyElement> = patterns()
            .enumerate()
            .map(|(at, pattern)| {
                let chosen = pattern == now.pattern;
                let fill = Fill::Pattern(PatternFill { pattern, ..now });
                let picture = Previews::fill(&fill, &self.theme, (22.0, 22.0), cx);
                let name = pattern_name(pattern);
                let on_change = self.on_change.clone();
                div()
                    .id(numbered(&self.id, "pattern", at))
                    .size(px(26.))
                    .p(px(1.))
                    .rounded_sm()
                    .border_1()
                    .border_color(if chosen { ring } else { border })
                    .when(chosen, |tile| tile.border_2())
                    .cursor_pointer()
                    .children(picture.map(|picture| img(picture).size_full()))
                    .tooltip(move |window, cx| neo_ui::Tooltip::new(name).build(window, cx))
                    .on_click(move |_, window, cx| {
                        if let Some(on_change) = &on_change {
                            on_change(
                                Change::new(
                                    move |fill: &mut Fill| {
                                        if let Fill::Pattern(fill) = fill {
                                            fill.pattern = pattern;
                                        }
                                    },
                                    false,
                                ),
                                window,
                                cx,
                            );
                        }
                    })
                    .into_any_element()
            })
            .collect();
        let colour = |which: &'static str, label: &'static str, color: Color, ink: bool| {
            let on_change = self.on_change.clone();
            ColourButton::new(part(&self.id, which), label, Some(color), self.theme).on_pick(
                move |picked, window, cx| {
                    if let (Some(picked), Some(on_change)) = (picked, &on_change) {
                        on_change(
                            Change::new(
                                move |fill: &mut Fill| {
                                    if let Fill::Pattern(fill) = fill {
                                        if ink {
                                            fill.ink = picked;
                                        } else {
                                            fill.paper = picked;
                                        }
                                    }
                                },
                                false,
                            ),
                            window,
                            cx,
                        );
                    }
                },
            )
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(3.))
                    .children(tiles),
            )
            .child(row(
                "前景",
                colour("pattern-ink", "前景颜色", now.ink, true),
                cx,
            ))
            .child(row(
                "背景",
                colour("pattern-paper", "背景颜色", now.paper, false),
                cx,
            ))
            .into_any_element()
    }
}

/// Hears an edit to a gradient, and the slider it comes from if it does.
pub(super) type OnGradient =
    Rc<dyn Fn(Rc<dyn Fn(&mut Gradient)>, Option<Setting>, &mut Window, &mut App)>;

/// Which stop of a gradient the editor's controls are for.
struct StopChosen(usize);

/// A gradient's settings, for a fill or a line: 预设渐变, 类型, 方向,
/// 角度 and 渐变光圈 with each stop's colour, place and transparency.
#[derive(IntoElement)]
pub(super) struct GradientEditor {
    id: SharedString,
    gradient: Gradient,
    theme: LooksTheme,
    kinds: bool,
    presets: Vec<Gradient>,
    on_change: Option<OnGradient>,
}

impl GradientEditor {
    pub(super) fn new(id: impl Into<SharedString>, gradient: Gradient, theme: LooksTheme) -> Self {
        GradientEditor {
            id: id.into(),
            gradient,
            theme,
            kinds: false,
            presets: Vec::new(),
            on_change: None,
        }
    }

    /// Whether it offers 类型: a fill's gradient can run from a point, a
    /// line's runs across.
    pub(super) fn kinds(mut self, kinds: bool) -> Self {
        self.kinds = kinds;
        self
    }

    pub(super) fn presets(mut self, presets: Vec<Gradient>) -> Self {
        self.presets = presets;
        self
    }

    pub(super) fn on_change(mut self, on_change: OnGradient) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

/// Hands on an edit to a gradient.
fn hand_gradient(
    on_change: &Option<OnGradient>,
    setting: Option<Setting>,
    edit: impl Fn(&mut Gradient) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(on_change) = on_change {
        on_change(Rc::new(edit), setting, window, cx);
    }
}

/// Where a stop moved to `at` goes among the others, keeping them in
/// order, and which it is then.
pub(super) fn move_stop(gradient: &mut Gradient, from: usize, at: f32) -> usize {
    if from >= gradient.stops.len() {
        return 0;
    }
    let moved = Stop {
        at: at.clamp(0.0, 1.0),
        ..gradient.stops.remove(from)
    };
    let to = gradient
        .stops
        .iter()
        .position(|each| each.at > moved.at)
        .unwrap_or(gradient.stops.len());
    gradient.stops.insert(to, moved);
    to
}

/// A stop added after the stop `after`, halfway to the next one (or to
/// the one before, after the last), in the colour the gradient has there.
pub(super) fn add_stop(gradient: &mut Gradient, after: usize) -> usize {
    let count = gradient.stops.len();
    if count == 0 || count >= MAX_STOPS {
        return after;
    }
    let after = after.min(count - 1);
    let here = gradient.stops[after].at;
    let place = match gradient.stops.get(after + 1) {
        Some(next) => (here + next.at) / 2.0,
        None => (here + gradient.stops[after.saturating_sub(1)].at) / 2.0,
    };
    let stop = Stop {
        at: place,
        color: gradient.color_at(place),
    };
    let to = gradient
        .stops
        .iter()
        .position(|each| each.at > place)
        .unwrap_or(count);
    gradient.stops.insert(to, stop);
    to
}

impl RenderOnce for GradientEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let chosen = window.use_keyed_state(part(&self.id, "stop"), cx, |_, _| StopChosen(0));
        let count = self.gradient.stops.len();
        let at = chosen.read(cx).0.min(count.saturating_sub(1));
        let look = cx.theme();
        let (border, primary, foreground) = (look.border, look.primary, look.foreground);
        let on_change = self.on_change.clone();
        let mut body = div().flex().flex_col().gap_2();
        body = body.child(row("预设渐变", self.presets_button(window, cx), cx));
        if self.kinds {
            let kind = match self.gradient.shape {
                GradientShape::Linear { .. } => 0,
                GradientShape::Circle { .. } => 1,
                GradientShape::Rectangle { .. } => 2,
                GradientShape::Path { .. } => 3,
            };
            let on_kind = on_change.clone();
            let kinds = ["线性", "射线", "矩形", "路径"]
                .into_iter()
                .fold(
                    Segmented::new(part(&self.id, "kind")).small().trough(),
                    |all, name| all.child(name),
                )
                .selected_index(kind)
                .on_click(move |chosen: &usize, window, cx| {
                    let chosen = *chosen;
                    hand_gradient(
                        &on_kind,
                        None,
                        move |gradient| {
                            let centre = Insets::point(0.5, 0.5);
                            gradient.shape = match chosen {
                                1 => GradientShape::Circle { focus: centre },
                                2 => GradientShape::Rectangle { focus: centre },
                                3 => GradientShape::Path { focus: centre },
                                _ => GradientShape::Linear {
                                    angle: 90.0,
                                    scaled: false,
                                },
                            };
                        },
                        window,
                        cx,
                    );
                });
            // Too wide for a row with its name: the names say what it is.
            body = body.child(kinds);
        }
        if let Some(angle) = self.gradient.angle() {
            let directions =
                DIRECTIONS
                    .into_iter()
                    .enumerate()
                    .map(|(index, (each, icon, label))| {
                        let on_change = on_change.clone();
                        Button::new(numbered(&self.id, "direction", index))
                            .ghost()
                            .xsmall()
                            .icon(icon)
                            .tooltip(label)
                            .accessibility_label(label)
                            .selected((angle.rem_euclid(360.0) - each).abs() < 0.5)
                            .on_click(move |_, window, cx| {
                                hand_gradient(
                                    &on_change,
                                    None,
                                    move |gradient| *gradient = gradient.clone().along(each),
                                    window,
                                    cx,
                                );
                            })
                    });
            let on_angle = on_change.clone();
            body = body
                .child(row(
                    "方向",
                    div()
                        .w(px(4.0 * 34.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_0p5()
                        .children(directions),
                    cx,
                ))
                .child(row(
                    "角度",
                    NumberField::new(part(&self.id, "angle"), "角度", angle.rem_euclid(360.0))
                        .range(0.0, 359.9)
                        .step(1.0)
                        .unit("°")
                        .on_change(Rc::new(move |value, _, window, cx| {
                            hand_gradient(
                                &on_angle,
                                None,
                                move |gradient| *gradient = gradient.clone().along(value),
                                window,
                                cx,
                            );
                        })),
                    cx,
                ));
        }
        // 渐变光圈: the gradient across, with a mark for each stop.
        const BAR: f32 = 180.0;
        let across: Fill = self.gradient.clone().along(0.0).into();
        let bar = Previews::fill(&across, &self.theme, (BAR, 14.0), cx);
        let palette = self.theme.palette;
        let marks: Vec<AnyElement> = self
            .gradient
            .stops
            .iter()
            .enumerate()
            .map(|(index, stop)| {
                let label = SharedString::from(format!("渐变光圈 {}", index + 1));
                let chosen = chosen.clone();
                div()
                    .id(numbered(&self.id, "stop", index))
                    .absolute()
                    .top(px(16.))
                    .left(px(stop.at * BAR - 6.))
                    .size(px(12.))
                    .rounded_sm()
                    .border_2()
                    .border_color(if index == at { primary } else { foreground })
                    .bg(kernova_editor::layout::to_hsla(
                        stop.color.resolved(&palette),
                    ))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        neo_ui::Tooltip::new(label.clone()).build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        chosen.update(cx, |chosen, cx| {
                            chosen.0 = index;
                            cx.notify();
                        });
                        window.refresh();
                    })
                    .into_any_element()
            })
            .collect();
        let stops = div()
            .relative()
            .w(px(BAR))
            .h(px(30.))
            .children(bar.map(|bar| {
                img(bar)
                    .w(px(BAR))
                    .h(px(14.))
                    .rounded_sm()
                    .border_1()
                    .border_color(border)
            }))
            .children(marks);
        let add = {
            let (on_change, chosen) = (on_change.clone(), chosen.clone());
            let mut after = self.gradient.clone();
            let new = add_stop(&mut after, at);
            Button::new(part(&self.id, "stop-add"))
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .tooltip("添加渐变光圈")
                .accessibility_label("添加渐变光圈")
                .disabled(count >= MAX_STOPS)
                .on_click(move |_, window, cx| {
                    chosen.update(cx, |chosen, _| chosen.0 = new);
                    hand_gradient(
                        &on_change,
                        None,
                        move |gradient| {
                            add_stop(gradient, at);
                        },
                        window,
                        cx,
                    );
                })
        };
        let remove = {
            let (on_change, chosen) = (on_change.clone(), chosen.clone());
            Button::new(part(&self.id, "stop-remove"))
                .ghost()
                .xsmall()
                .icon(IconName::Minus)
                .tooltip("删除渐变光圈")
                .accessibility_label("删除渐变光圈")
                .disabled(count <= 2)
                .on_click(move |_, window, cx| {
                    chosen.update(cx, |chosen, _| chosen.0 = at.saturating_sub(1));
                    hand_gradient(
                        &on_change,
                        None,
                        move |gradient| {
                            if gradient.stops.len() > 2 && at < gradient.stops.len() {
                                gradient.stops.remove(at);
                            }
                        },
                        window,
                        cx,
                    );
                })
        };
        let Some(stop) = self.gradient.stops.get(at).copied() else {
            return body.into_any_element();
        };
        let on_colour = on_change.clone();
        let colour = ColourButton::new(
            part(&self.id, "stop-colour"),
            "光圈颜色",
            Some(stop.color),
            self.theme,
        )
        .on_pick(move |picked, window, cx| {
            if let Some(picked) = picked {
                hand_gradient(
                    &on_colour,
                    None,
                    move |gradient| {
                        if let Some(stop) = gradient.stops.get_mut(at) {
                            stop.color = picked.with_alpha(stop.color.alpha());
                        }
                    },
                    window,
                    cx,
                );
            }
        });
        let on_place: OnNumber = {
            let (on_change, chosen) = (on_change.clone(), chosen.clone());
            let gradient = self.gradient.clone();
            Rc::new(move |value, setting, window, cx| {
                // The stop chosen goes with it past the others.
                let to = move_stop(&mut gradient.clone(), at, value / 100.0);
                chosen.update(cx, |chosen, _| chosen.0 = to);
                hand_gradient(
                    &on_change,
                    setting,
                    move |gradient| {
                        move_stop(gradient, at, value / 100.0);
                    },
                    window,
                    cx,
                );
            })
        };
        let on_alpha: OnNumber = {
            let on_change = on_change.clone();
            Rc::new(move |value, setting, window, cx| {
                hand_gradient(
                    &on_change,
                    setting,
                    move |gradient| {
                        if let Some(stop) = gradient.stops.get_mut(at) {
                            stop.color = with_transparency(stop.color, value);
                        }
                    },
                    window,
                    cx,
                );
            })
        };
        body.child(row(
            "渐变光圈",
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(stops)
                .child(div().flex().flex_row().gap_1().child(add).child(remove)),
            cx,
        ))
        .child(row("颜色", colour, cx))
        .child(
            SliderRow::new(
                part(&self.id, "stop-place"),
                "gradient-stop-place",
                "位置",
                (stop.at * 100.0).round(),
            )
            .on_change(on_place),
        )
        .child(
            SliderRow::new(
                part(&self.id, "stop-alpha"),
                "gradient-stop-alpha",
                "透明度",
                transparency(stop.color),
            )
            .on_change(on_alpha),
        )
        .into_any_element()
    }
}

impl GradientEditor {
    /// 预设渐变: a button with the gradient there is, opening the
    /// ready-made ones: those given, then 浅色变体 and 深色变体 of its
    /// first colour.
    fn presets_button(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let open = window.use_keyed_state(part(&self.id, "presets-open"), cx, |_, _| false);
        let shown = *open.read(cx);
        let look = cx.theme();
        let (border, ring) = (look.border, look.primary);
        // The colour the variations are of: the theme's own where the
        // first stop is a lighter or darker theme colour.
        let base = self.gradient.stops.first().map_or(Color::BLACK, |stop| {
            match stop.color.theme_color() {
                Some(theme) => Color::theme(theme.slot),
                None => stop.color,
            }
        });
        let ways = [Some(90.0), Some(0.0), Some(45.0), None];
        let mut all: Vec<Gradient> = self.presets.clone();
        all.extend(ways.iter().map(|way| light_variation(base, *way)));
        all.extend(ways.iter().map(|way| dark_variation(base, *way)));
        let tiles: Vec<AnyElement> = all
            .into_iter()
            .enumerate()
            .map(|(index, gradient)| {
                let chosen = gradient == self.gradient;
                let fill: Fill = gradient.clone().into();
                let picture = Previews::fill(&fill, &self.theme, (36.0, 36.0), cx);
                let (on_change, open) = (self.on_change.clone(), open.clone());
                div()
                    .id(numbered(&self.id, "preset", index))
                    .size(px(42.))
                    .p(px(2.))
                    .rounded_md()
                    .border_1()
                    .border_color(if chosen { ring } else { border })
                    .when(chosen, |tile| tile.border_2())
                    .cursor_pointer()
                    .children(picture.map(|picture| img(picture).size_full().rounded_sm()))
                    .on_click(move |_, window, cx| {
                        open.update(cx, |open, cx| {
                            *open = false;
                            cx.notify();
                        });
                        let gradient = gradient.clone();
                        hand_gradient(
                            &on_change,
                            None,
                            move |now| {
                                let turns = now.turns;
                                *now = Gradient {
                                    turns,
                                    ..gradient.clone()
                                };
                            },
                            window,
                            cx,
                        );
                    })
                    .into_any_element()
            })
            .collect();
        let now: Fill = self.gradient.clone().into();
        let picture = Previews::fill(&now, &self.theme, (18.0, 18.0), cx);
        Popover::new(part(&self.id, "presets-popover"))
            .open(shown)
            // The pane is at the window's right: the menu opens leftwards.
            .anchor(Anchor::TopRight)
            .on_open_change(move |now: &bool, _, cx| {
                open.update(cx, |open, cx| {
                    *open = *now;
                    cx.notify();
                })
            })
            .trigger(
                Button::new(part(&self.id, "presets"))
                    .outline()
                    .compact()
                    .tooltip("预设渐变")
                    .accessibility_label("预设渐变")
                    .selected(shown)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .children(picture.map(|picture| {
                                img(picture)
                                    .size(px(18.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(border)
                            }))
                            .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size_3()),
                    ),
            )
            .p_2()
            .child(
                div()
                    .w(px(4.0 * 46.0))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .children(tiles),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{add_stop, move_stop, transparency, with_transparency};
    use kernova_slides::{Color, Gradient};

    fn two() -> Gradient {
        Gradient::linear(Color::BLACK, Color::WHITE, 90.0)
    }

    #[test]
    fn a_stop_is_added_halfway_and_moved_stops_keep_their_order() {
        let mut gradient = two();
        assert_eq!(add_stop(&mut gradient, 0), 1);
        assert_eq!(gradient.stops.len(), 3);
        assert!((gradient.stops[1].at - 0.5).abs() < 1e-6);
        let to = move_stop(&mut gradient, 1, 1.0);
        assert_eq!(to, 2);
        assert!(
            gradient
                .stops
                .windows(2)
                .all(|pair| pair[0].at <= pair[1].at)
        );
    }

    #[test]
    fn transparency_is_written_in_percent() {
        let color = with_transparency(Color::BLACK, 30.0);
        assert_eq!(transparency(color), 30.0);
        assert_eq!(transparency(Color::BLACK), 0.0);
    }
}
