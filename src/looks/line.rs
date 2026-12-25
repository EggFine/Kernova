//! The line menu: 实线's colours or 渐变线's gradients, and how a line is
//! made (复合类型, 端点类型, 连接类型), as PowerPoint's 形状轮廓.

use super::fill::{dark_variation, light_variation};
use super::previews::Previews;
use super::{Change, LooksTheme, OnChange, OnMore, colour_menu, numbered, part};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::{
    Cap, Color, Compound, Dash, Fill, Gradient, Join, Outline, Share, ThemeColor, ThemeSlot,
};
use neo_ui::{Button, DropdownMenu as _, MenuItem, Segmented};

/// EMU in a point.
const PT: i64 = 12_700;

/// The dashes 虚线 offers, as PowerPoint names them.
pub(crate) const DASHES: [(Dash, &str); 8] = [
    (Dash::Solid, "实线"),
    (Dash::SystemDot, "圆点"),
    (Dash::SystemDash, "方点"),
    (Dash::Dash, "短划线"),
    (Dash::DashDot, "划线-点"),
    (Dash::LongDash, "长划线"),
    (Dash::LongDashDot, "长划线-点"),
    (Dash::LongDashDotDot, "长划线-点-点"),
];

/// 复合类型, as PowerPoint names them.
pub(crate) const COMPOUNDS: [(Compound, &str); 5] = [
    (Compound::Single, "单线"),
    (Compound::Double, "双线"),
    (Compound::ThickThin, "由粗到细"),
    (Compound::ThinThick, "由细到粗"),
    (Compound::Triple, "三线"),
];

/// 端点类型.
pub(crate) const CAPS: [(Cap, &str); 3] =
    [(Cap::Flat, "平"), (Cap::Square, "方"), (Cap::Round, "圆")];

/// 连接类型. A mitre is cut off past eight times the line's width, as
/// PowerPoint's.
pub(crate) const JOINS: [(Join, &str); 3] = [
    (Join::Round, "圆形"),
    (Join::Bevel, "棱台"),
    (Join::Miter(8.0), "斜接"),
];

/// The line weights 粗细 offers, in points, as PowerPoint's.
const WEIGHTS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// 粗细: `button` with a menu of line weights under it.
pub(crate) fn line_weights(
    button: Button,
    now: Option<&Outline>,
    on_change: OnChange<Option<Outline>>,
) -> impl IntoElement + use<> {
    let now = now.map(|line| line.width);
    let button = button.ghost().compact().label("粗细");
    button
        .icon(gpui_kit::component::Icon::default().path(crate::assets::LINE_WEIGHT))
        .dropdown_menu(move |menu, _, _| {
            WEIGHTS.into_iter().fold(menu, |menu, points| {
                let on_change = on_change.clone();
                let width = (points * PT as f32).round() as i64;
                let item = MenuItem::new(format!("{points} 磅")).checked(now == Some(width));
                menu.item(item.on_click(move |_, window, cx| {
                    let edit = move |line: &mut _| some_line(line).width = width;
                    on_change(Change::new(edit, true), window, cx)
                }))
            })
        })
}

/// 虚线: `button` with a menu of dashes under it.
pub(crate) fn line_dashes(
    button: Button,
    now: Option<&Outline>,
    on_change: OnChange<Option<Outline>>,
) -> impl IntoElement + use<> {
    let now = now.map(|line| line.dash.clone());
    let button = button.ghost().compact().label("虚线");
    button
        .icon(IconName::Ellipsis)
        .dropdown_menu(move |menu, _, _| {
            DASHES.into_iter().fold(menu, |menu, (dash, label)| {
                let on_change = on_change.clone();
                let item = MenuItem::new(label).checked(now.as_ref() == Some(&dash));
                menu.item(item.on_click(move |_, window, cx| {
                    let dash = dash.clone();
                    let edit = move |line: &mut _| some_line(line).dash = dash.clone();
                    on_change(Change::new(edit, true), window, cx)
                }))
            })
        })
}

/// Which of `JOINS` a join is.
pub(crate) fn join_index(join: Join) -> usize {
    match join {
        Join::Round => 0,
        Join::Bevel => 1,
        Join::Miter(_) => 2,
    }
}

/// The line a thing gets when it had none: PowerPoint's default shape
/// style's, the theme's first accent half shaded, ¾ 磅 wide.
pub(crate) fn default_line() -> Outline {
    let darker = ThemeColor {
        shade: Share(50_000),
        ..ThemeSlot::Accent1.into()
    };
    Outline::new(Color::theme(darker), PT)
}

/// A thing's line, made where it had none.
pub(crate) fn some_line(outline: &mut Option<Outline>) -> &mut Outline {
    outline.get_or_insert_with(default_line)
}

/// What a line menu keeps while it is open: 实线 or 渐变线.
struct LineState {
    gradient: bool,
}

/// The line menu, for one line or several alike.
#[derive(IntoElement)]
pub(crate) struct LineMenu {
    id: SharedString,
    outline: Option<Outline>,
    theme: LooksTheme,
    clear: &'static str,
    more: Option<(&'static str, OnMore)>,
    on_change: Option<OnChange<Option<Outline>>>,
}

impl LineMenu {
    /// A menu for `outline` as it is now, `None` for no line, its parts'
    /// ids starting with `id`.
    pub(crate) fn new(
        id: impl Into<SharedString>,
        outline: Option<Outline>,
        theme: LooksTheme,
    ) -> Self {
        LineMenu {
            id: id.into(),
            outline,
            theme,
            clear: "无轮廓",
            more: None,
            on_change: None,
        }
    }

    /// What the row that takes the line away says.
    #[allow(dead_code)] // For charts' lines, which say 无线条.
    pub(crate) fn clear(mut self, label: &'static str) -> Self {
        self.clear = label;
        self
    }

    #[allow(dead_code)] // The 设置形状格式 pane opens from it next.
    pub(crate) fn more(mut self, label: &'static str, on_more: OnMore) -> Self {
        self.more = Some((label, on_more));
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Option<Outline>>) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

/// Hands an edit of the line on.
fn hand(
    on_change: &Option<OnChange<Option<Outline>>>,
    done: bool,
    window: &mut Window,
    cx: &mut App,
    edit: impl Fn(&mut Option<Outline>) + 'static,
) {
    if let Some(on_change) = on_change {
        on_change(Change::new(edit, done), window, cx);
    }
}

impl RenderOnce for LineMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let gradient = self
            .outline
            .as_ref()
            .is_some_and(|line| matches!(line.ink, Fill::Gradient(_)));
        let state =
            window.use_keyed_state(part(&self.id, "state"), cx, |_, _| LineState { gradient });
        let tab = usize::from(state.read(cx).gradient);
        let kinds = Segmented::new(part(&self.id, "kind"))
            .small()
            .trough()
            .child("实线")
            .child("渐变线")
            .selected_index(tab)
            .on_click({
                let state = state.clone();
                move |chosen: &usize, _, cx| {
                    state.update(cx, |state, cx| {
                        state.gradient = *chosen == 1;
                        cx.notify();
                    })
                }
            });
        let body = if tab == 1 {
            self.gradient(cx)
        } else {
            let on_change = self.on_change.clone();
            let theme = self.theme;
            colour_menu(
                part(&self.id, "colour-menu"),
                "线条颜色",
                &self.theme,
                self.outline.as_ref().and_then(Outline::color),
                cx,
            )
            .none(self.clear)
            .on_pick(move |pick, window, cx| {
                let picked = theme.picked(pick);
                if let Some(color) = picked {
                    super::remember_colour(color, cx);
                }
                hand(&on_change, true, window, cx, move |outline| match picked {
                    Some(color) => some_line(outline).ink = color.into(),
                    None => *outline = None,
                });
            })
            .into_any_element()
        };
        let muted = cx.theme().muted_foreground;
        let row = |label: &'static str, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(label))
                .child(control)
        };
        let compound = self
            .outline
            .as_ref()
            .map_or(Compound::Single, |line| line.compound);
        let compounds: Vec<_> = COMPOUNDS
            .into_iter()
            .enumerate()
            .map(|(at, (each, name))| self.compound_tile(at, each, name, each == compound, cx))
            .collect();
        let cap = self.outline.as_ref().map_or(Cap::Flat, |line| line.cap);
        let on_change = self.on_change.clone();
        let caps = CAPS
            .into_iter()
            .fold(
                Segmented::new(part(&self.id, "cap")).small().joined(),
                |all, (_, name)| all.child(name),
            )
            .selected_index(CAPS.iter().position(|(each, _)| *each == cap).unwrap_or(0))
            .on_click(move |chosen: &usize, window, cx| {
                let cap = CAPS[*chosen].0;
                hand(&on_change, false, window, cx, move |outline| {
                    some_line(outline).cap = cap
                });
            });
        let join = self.outline.as_ref().map_or(Join::Round, |line| line.join);
        let on_change = self.on_change.clone();
        let joins = JOINS
            .into_iter()
            .fold(
                Segmented::new(part(&self.id, "join")).small().joined(),
                |all, (_, name)| all.child(name),
            )
            .selected_index(join_index(join))
            .on_click(move |chosen: &usize, window, cx| {
                let join = JOINS[*chosen].0;
                hand(&on_change, false, window, cx, move |outline| {
                    some_line(outline).join = join
                });
            });
        let more = self.more.clone().map(|(label, on_more)| {
            Button::new(part(&self.id, "more"))
                .ghost()
                .compact()
                .icon(IconName::SlidersHorizontal)
                .label(label)
                .on_click(move |_, window, cx| on_more(window, cx))
        });
        div()
            .id(part(&self.id, "panel"))
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_2()
            .child(kinds)
            .child(body)
            .child(row(
                "复合类型",
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .children(compounds)
                    .into_any_element(),
            ))
            .child(row("端点类型", caps.into_any_element()))
            .child(row("连接类型", joins.into_any_element()))
            .children(more)
    }
}

impl LineMenu {
    /// One of 复合类型's pictures: a thick line made that way.
    fn compound_tile(
        &self,
        at: usize,
        compound: Compound,
        name: &'static str,
        chosen: bool,
        cx: &mut App,
    ) -> Button {
        let line = Outline {
            compound,
            ..Outline::new(self.theme.text(), 6 * PT)
        };
        let picture = Previews::line(&line, &self.theme, (44.0, 20.0), cx);
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        let on_change = self.on_change.clone();
        Button::new(numbered(&self.id, "compound", at))
            .ghost()
            .xsmall()
            .p_0p5()
            .tooltip(name)
            .accessibility_label(name)
            .selected(chosen)
            .border_1()
            .border_color(if chosen { primary } else { border })
            .children(picture.map(|picture| img(picture).w(px(44.)).h(px(20.))))
            .on_click(move |_, window, cx| {
                hand(&on_change, false, window, cx, move |outline| {
                    some_line(outline).compound = compound
                });
            })
    }

    /// 渐变线: the line's colour in 浅色变体 and 深色变体.
    fn gradient(&self, cx: &mut App) -> AnyElement {
        let base = self
            .outline
            .as_ref()
            .and_then(|line| match &line.ink {
                Fill::Solid(color) => Some(*color),
                Fill::Gradient(gradient) => gradient.stops.first().map(|stop| stop.color),
                _ => None,
            })
            .unwrap_or(Color::theme(ThemeSlot::Accent1));
        let now = self.outline.as_ref().and_then(|line| match &line.ink {
            Fill::Gradient(gradient) => Some(gradient.clone()),
            _ => None,
        });
        let look = cx.theme();
        let (border, primary, muted) = (look.border, look.primary, look.muted_foreground);
        let ways = [
            (Some(0.0), "线性向右"),
            (Some(90.0), "线性向下"),
            (Some(45.0), "线性对角 - 左上到右下"),
            (Some(135.0), "线性对角 - 右上到左下"),
        ];
        let mut body = div().flex().flex_col().gap_2();
        for (name, label, make) in [
            (
                "light",
                "浅色变体",
                light_variation as fn(Color, Option<f32>) -> Gradient,
            ),
            ("dark", "深色变体", dark_variation),
        ] {
            let tiles: Vec<_> = ways
                .into_iter()
                .enumerate()
                .map(|(at, (way, tip))| {
                    let gradient = make(base, way);
                    let chosen = now.as_ref() == Some(&gradient);
                    let picture =
                        Previews::fill(&gradient.clone().into(), &self.theme, (36.0, 18.0), cx);
                    let on_change = self.on_change.clone();
                    Button::new(numbered(&self.id, name, at))
                        .ghost()
                        .xsmall()
                        .p_0p5()
                        .tooltip(tip)
                        .accessibility_label(tip)
                        .selected(chosen)
                        .border_1()
                        .border_color(if chosen { primary } else { border })
                        .children(picture.map(|picture| img(picture).w(px(36.)).h(px(18.))))
                        .on_click(move |_, window, cx| {
                            let ink = Fill::from(gradient.clone());
                            hand(&on_change, false, window, cx, move |outline| {
                                some_line(outline).ink = ink.clone()
                            });
                        })
                })
                .collect();
            body = body
                .child(div().text_xs().text_color(muted).child(label))
                .child(div().flex().flex_row().gap_1().children(tiles));
        }
        body.child(
            div()
                .text_xs()
                .text_color(muted)
                .child("渐变的方向和各处颜色在“设置形状格式”里细调。"),
        )
        .into_any_element()
    }
}
