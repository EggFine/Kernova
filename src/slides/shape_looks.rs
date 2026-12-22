//! 形状格式's 形状轮廓 and 形状效果, as PowerPoint's: a line's colour or
//! gradient and how it is made (复合类型, 端点类型, 连接类型), and a
//! shape's 阴影, 映像, 发光 and 柔化边缘 from galleries of PowerPoint's
//! presets. Each gallery's pictures are the shape drawn with that effect.

use super::PresentationWindow;
use super::fill_menu::{dark_variation, light_variation};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_editor::style_preview;
use kernova_slides::{
    Cap, Color, Compound, Corner, Effects, Fill, Glow, Gradient, InnerShadow, Join, Outline,
    Reflection, Shadow, ShapeId, ShapeKind, Share, ThemeSlot,
};
use neo_ui::ribbon::RibbonButton;
use neo_ui::{Button, Popover, Segmented};
use std::sync::Arc;

/// EMU in a point.
const PT: i64 = 12_700;

/// 复合类型, as PowerPoint names them.
pub(super) const COMPOUNDS: [(Compound, &str); 5] = [
    (Compound::Single, "单线"),
    (Compound::Double, "双线"),
    (Compound::ThickThin, "由粗到细"),
    (Compound::ThinThick, "由细到粗"),
    (Compound::Triple, "三线"),
];

/// 端点类型.
pub(super) const CAPS: [(Cap, &str); 3] =
    [(Cap::Flat, "平"), (Cap::Square, "方"), (Cap::Round, "圆")];

/// 连接类型. A mitre is cut off past eight times the line's width, as
/// PowerPoint's.
pub(super) const JOINS: [(Join, &str); 3] = [
    (Join::Round, "圆形"),
    (Join::Bevel, "棱台"),
    (Join::Miter(8.0), "斜接"),
];

/// Which of `JOINS` a join is.
fn join_index(join: Join) -> usize {
    match join {
        Join::Round => 0,
        Join::Bevel => 1,
        Join::Miter(_) => 2,
    }
}

/// A preset of one of 形状效果's galleries: its name, and what it does to
/// a shape's effects.
pub(super) struct Preset {
    pub(super) name: &'static str,
    pub(super) apply: fn(&mut Effects),
}

macro_rules! preset {
    ($name:literal, |$effects:ident| $body:expr) => {
        Preset {
            name: $name,
            apply: |$effects: &mut Effects| $body,
        }
    };
}

/// PowerPoint's 外部 shadows: thrown four points blurred and three away,
/// in black at 40 %.
fn outer(direction: f32, align: Corner) -> Shadow {
    Shadow {
        direction,
        align,
        ..Shadow::default()
    }
}

/// PowerPoint's 内部 shadows: five points blurred and four in, in black at
/// 50 %.
fn inner(direction: f32) -> InnerShadow {
    InnerShadow {
        direction,
        ..InnerShadow::default()
    }
}

fn set_outer(effects: &mut Effects, shadow: Shadow) {
    effects.shadow = Some(shadow);
    effects.inner_shadow = None;
}

fn set_inner(effects: &mut Effects, shadow: InnerShadow) {
    effects.inner_shadow = Some(shadow);
    effects.shadow = None;
}

/// 阴影: 无阴影, nine 外部 and nine 内部, in the order PowerPoint lays
/// them out three by three.
pub(super) const SHADOWS: [Preset; 19] = [
    preset!("无阴影", |e| {
        e.shadow = None;
        e.inner_shadow = None;
    }),
    preset!("偏移：右下", |e| set_outer(
        e,
        outer(45.0, Corner::TopLeft)
    )),
    preset!("偏移：下", |e| set_outer(e, outer(90.0, Corner::Top))),
    preset!("偏移：左下", |e| set_outer(
        e,
        outer(135.0, Corner::TopRight)
    )),
    preset!("偏移：右", |e| set_outer(e, outer(0.0, Corner::Left))),
    preset!("偏移：中心", |e| set_outer(
        e,
        Shadow {
            blur: 5 * PT,
            distance: 0,
            scale_x: 1.02,
            scale_y: 1.02,
            align: Corner::Center,
            ..Shadow::default()
        }
    )),
    preset!("偏移：左", |e| set_outer(
        e,
        outer(180.0, Corner::Right)
    )),
    preset!("偏移：右上", |e| set_outer(
        e,
        outer(315.0, Corner::BottomLeft)
    )),
    preset!("偏移：上", |e| set_outer(
        e,
        outer(270.0, Corner::Bottom)
    )),
    preset!("偏移：左上", |e| set_outer(
        e,
        outer(225.0, Corner::BottomRight)
    )),
    preset!("内部：左上", |e| set_inner(e, inner(225.0))),
    preset!("内部：上", |e| set_inner(e, inner(270.0))),
    preset!("内部：右上", |e| set_inner(e, inner(315.0))),
    preset!("内部：左", |e| set_inner(e, inner(180.0))),
    preset!("内部：中", |e| set_inner(
        e,
        InnerShadow {
            blur: 9 * PT,
            distance: 0,
            ..InnerShadow::default()
        }
    )),
    preset!("内部：右", |e| set_inner(e, inner(0.0))),
    preset!("内部：左下", |e| set_inner(e, inner(135.0))),
    preset!("内部：下", |e| set_inner(e, inner(90.0))),
    preset!("内部：右下", |e| set_inner(e, inner(45.0))),
];

/// A reflection as PowerPoint's: how far down the shape it reaches and how
/// far below it starts.
fn reflection(end: f32, distance: i64) -> Reflection {
    Reflection {
        start_alpha: if end < 0.4 { 0.52 } else { 0.5 },
        end,
        distance,
        ..Reflection::default()
    }
}

/// 映像: 无映像 and PowerPoint's nine 映像变体.
pub(super) const REFLECTIONS: [Preset; 10] = [
    preset!("无映像", |e| e.reflection = None),
    preset!("紧密映像：接触", |e| e.reflection =
        Some(reflection(0.35, 0))),
    preset!("半映像：接触", |e| e.reflection =
        Some(reflection(0.55, 0))),
    preset!("全映像：接触", |e| e.reflection =
        Some(reflection(0.9, 0))),
    preset!("紧密映像：4 磅偏移", |e| e.reflection =
        Some(reflection(0.35, 4 * PT))),
    preset!("半映像：4 磅偏移", |e| e.reflection =
        Some(reflection(0.55, 4 * PT))),
    preset!("全映像：4 磅偏移", |e| e.reflection =
        Some(reflection(0.9, 4 * PT))),
    preset!("紧密映像：8 磅偏移", |e| e.reflection =
        Some(reflection(0.35, 8 * PT))),
    preset!("半映像：8 磅偏移", |e| e.reflection =
        Some(reflection(0.55, 8 * PT))),
    preset!("全映像：8 磅偏移", |e| e.reflection =
        Some(reflection(0.9, 8 * PT))),
];

/// 发光's sizes, in points, and the theme's accents it comes in.
pub(super) const GLOW_SIZES: [i64; 4] = [5, 8, 11, 18];
pub(super) const GLOW_ACCENTS: [ThemeSlot; 6] = [
    ThemeSlot::Accent1,
    ThemeSlot::Accent2,
    ThemeSlot::Accent3,
    ThemeSlot::Accent4,
    ThemeSlot::Accent5,
    ThemeSlot::Accent6,
];

/// A glow of PowerPoint's 发光变体: the accent at 40 %, `points` wide.
pub(super) fn glow(accent: ThemeSlot, points: i64) -> Glow {
    Glow {
        color: Color::theme(accent).with_alpha(Share::of(0.4)),
        radius: points * PT,
    }
}

/// 柔化边缘's sizes, in points; 0 is 无柔化边缘.
pub(super) const SOFT_EDGES: [f32; 7] = [0.0, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0];

/// 形状效果's tabs.
pub(super) const EFFECT_KINDS: [&str; 4] = ["阴影", "映像", "发光", "柔化边缘"];

/// The size of a gallery's picture, in points.
const TILE: (f32, f32) = (52.0, 40.0);

impl PresentationWindow {
    /// Opens 形状轮廓 on the tab that shows the line there is.
    pub(super) fn open_outline_menu(&mut self, open: bool) {
        let gradient = self
            .outline_shown()
            .is_some_and(|line| matches!(line.ink, Fill::Gradient(_)));
        self.home.shape.outline_open = open;
        if open {
            self.home.shape.outline_kind = usize::from(gradient);
        }
    }

    /// 形状轮廓: 实线's colours or 渐变线's gradients, and the line's
    /// 复合类型, 端点类型 and 连接类型.
    pub(super) fn outline_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let outline = self.outline_shown();
        let kind = self.home.shape.outline_kind;
        let kinds = Segmented::new("shape-outline-kind")
            .small()
            .child("实线")
            .child("渐变线")
            .selected_index(kind)
            .on_click(cx.listener(|this, chosen: &usize, _, cx| {
                this.home.shape.outline_kind = *chosen;
                cx.notify();
            }));
        let body = if kind == 1 {
            self.gradient_line_body(outline.as_ref(), cx)
        } else {
            let shown = cx.entity().downgrade();
            super::ribbon::colour_menu(
                "shape-outline-menu",
                "形状轮廓",
                self.presentation.theme(),
                outline.as_ref().and_then(Outline::color),
                &self.home.shape.recent,
            )
            .none("无轮廓")
            .on_pick(move |colour, _, window, cx| {
                let _ = shown.update(cx, |this, cx| this.pick_outline(colour, window, cx));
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
        let compound = outline
            .as_ref()
            .map_or(Compound::Single, |line| line.compound);
        let compounds =
            div()
                .flex()
                .flex_row()
                .gap_1()
                .children(COMPOUNDS.into_iter().enumerate().map(|(at, (each, name))| {
                    self.compound_tile(at, each, name, each == compound, cx)
                }));
        let cap = outline.as_ref().map_or(Cap::Flat, |line| line.cap);
        let caps = CAPS
            .into_iter()
            .fold(
                Segmented::new("shape-outline-cap").small(),
                |all, (_, name)| all.child(name),
            )
            .selected_index(CAPS.iter().position(|(each, _)| *each == cap).unwrap_or(0))
            .on_click(cx.listener(|this, chosen: &usize, window, cx| {
                let cap = CAPS[*chosen].0;
                this.outline_shapes(window, cx, move |outline| {
                    Self::some_line(outline).cap = cap
                });
            }));
        let join = outline.as_ref().map_or(Join::Round, |line| line.join);
        let joins = JOINS
            .into_iter()
            .fold(
                Segmented::new("shape-outline-join").small(),
                |all, (_, name)| all.child(name),
            )
            .selected_index(join_index(join))
            .on_click(cx.listener(|this, chosen: &usize, window, cx| {
                let join = JOINS[*chosen].0;
                this.outline_shapes(window, cx, move |outline| {
                    Self::some_line(outline).join = join
                });
            }));
        div()
            .id("shape-outline-panel")
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_2()
            .child(kinds)
            .child(body)
            .child(row("复合类型", compounds.into_any_element()))
            .child(row("端点类型", caps.into_any_element()))
            .child(row("连接类型", joins.into_any_element()))
            .into_any_element()
    }

    /// One of 复合类型's pictures: a thick line made that way.
    fn compound_tile(
        &self,
        at: usize,
        compound: Compound,
        name: &'static str,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let theme = self.presentation.theme();
        let palette = theme.palette();
        let paper = theme.background_color();
        let line = Outline {
            compound,
            ..Outline::new(theme.text_color(), 6 * PT)
        };
        let picture = self
            .home
            .previews
            .get(&("compound", &line, &palette, paper), || {
                style_preview::line_image(&line, &palette, paper, (44.0, 20.0), 2.0)
            });
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        Button::new(("shape-outline-compound", at))
            .ghost()
            .xsmall()
            .p_0p5()
            .tooltip(name)
            .accessibility_label(name)
            .selected(chosen)
            .border_1()
            .border_color(if chosen { primary } else { border })
            .children(picture.map(|picture| img(picture).w(px(44.)).h(px(20.))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.outline_shapes(window, cx, move |outline| {
                    Self::some_line(outline).compound = compound
                });
            }))
    }

    /// 渐变线: the line's colour in 浅色变体 and 深色变体, and the colour
    /// of each end.
    fn gradient_line_body(&self, outline: Option<&Outline>, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.presentation.theme();
        let base = outline
            .and_then(|line| match &line.ink {
                Fill::Solid(color) => Some(*color),
                Fill::Gradient(gradient) => gradient.stops.first().map(|stop| stop.color),
                _ => None,
            })
            .unwrap_or(Color::theme(ThemeSlot::Accent1));
        let now = outline.and_then(|line| match &line.ink {
            Fill::Gradient(gradient) => Some(gradient.clone()),
            _ => None,
        });
        let look = cx.theme();
        let (border, primary, muted) = (look.border, look.primary, look.muted_foreground);
        let mut body = div().flex().flex_col().gap_2();
        let ways = [
            (Some(0.0), "线性向右"),
            (Some(90.0), "线性向下"),
            (Some(45.0), "线性对角 - 左上到右下"),
            (Some(135.0), "线性对角 - 右上到左下"),
        ];
        for (id, name, make) in [
            (
                "shape-outline-light",
                "浅色变体",
                light_variation as fn(Color, Option<f32>) -> Gradient,
            ),
            ("shape-outline-dark", "深色变体", dark_variation),
        ] {
            let tiles: Vec<_> = ways
                .into_iter()
                .enumerate()
                .map(|(at, (way, label))| {
                    let gradient = make(base, way);
                    let chosen = now.as_ref() == Some(&gradient);
                    let picture =
                        self.home
                            .previews
                            .fill(&gradient.clone().into(), theme, (36.0, 18.0));
                    Button::new((id, at))
                        .ghost()
                        .xsmall()
                        .p_0p5()
                        .tooltip(label)
                        .accessibility_label(label)
                        .selected(chosen)
                        .border_1()
                        .border_color(if chosen { primary } else { border })
                        .children(picture.map(|picture| img(picture).w(px(36.)).h(px(18.))))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let ink = Fill::from(gradient.clone());
                            this.outline_shapes(window, cx, move |outline| {
                                Self::some_line(outline).ink = ink.clone()
                            });
                        }))
                })
                .collect();
            body = body
                .child(div().text_xs().text_color(muted).child(name))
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

    /// The effects shown: of the first selected shape that takes them.
    pub(super) fn effects_shown(&self) -> Effects {
        self.selected_on_slide()
            .into_iter()
            .find_map(|shape| match &shape.kind {
                ShapeKind::Geometry(geometry) => Some(geometry.effects.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// 形状效果: `change` changes each selected shape's effects.
    pub(super) fn change_effects(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Effects),
    ) {
        let shapes: Vec<(ShapeId, Effects)> = self
            .selected_on_slide()
            .into_iter()
            .filter_map(|shape| match &shape.kind {
                ShapeKind::Geometry(geometry) => Some((shape.id, geometry.effects.clone())),
                _ => None,
            })
            .collect();
        if shapes.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            for (id, mut effects) in shapes {
                change(&mut effects);
                tx.set_effects(id, effects)?;
            }
            Ok(())
        });
    }

    /// A picture of the theme's first accent drawn with `effects`, on the
    /// slide's own colour. Soft edges as wide as a slide's shapes take
    /// would fade a picture this small away, so the picture shows them
    /// narrower, each wider than the one before.
    fn effect_picture(&self, effects: &Effects) -> Option<Arc<RenderImage>> {
        let mut effects = effects.clone();
        if let Some(edge) = effects.soft_edge {
            let points = edge as f32 / PT as f32;
            effects.soft_edge = Some((points.sqrt() * 1.3 * PT as f32).round() as i64);
        }
        let effects = &effects;
        let theme = self.presentation.theme();
        let palette = theme.palette();
        let paper = theme.background_color();
        let fill = Color::theme(ThemeSlot::Accent1);
        self.home
            .previews
            .get(&("effect", effects, &palette, paper), || {
                style_preview::effect_image(fill, effects, &palette, paper, TILE, 2.0)
            })
    }

    /// One tile of 形状效果's galleries.
    fn effect_tile(
        &self,
        id: ElementId,
        name: SharedString,
        apply: impl Fn(&mut Effects) + Clone + 'static,
        now: &Effects,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut shown = Effects::default();
        apply(&mut shown);
        let mut picked = now.clone();
        apply(&mut picked);
        let chosen = picked == *now;
        let picture = self.effect_picture(&shown);
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        let (width, height) = (px(TILE.0), px(TILE.1));
        Button::new(id)
            .ghost()
            .xsmall()
            .p_0p5()
            .tooltip(name.clone())
            .accessibility_label(name)
            .selected(chosen)
            .border_1()
            .border_color(if chosen { primary } else { border })
            .children(picture.map(|picture| img(picture).w(width).h(height)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.home.shape.effects_open = false;
                let apply = apply.clone();
                this.change_effects(window, cx, move |effects| apply(effects));
            }))
    }

    /// A gallery's first row: no effect of its kind.
    fn effect_none(
        &self,
        id: ElementId,
        name: &'static str,
        apply: impl Fn(&mut Effects) + Clone + 'static,
        now: &Effects,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut picked = now.clone();
        apply(&mut picked);
        Button::new(id)
            .ghost()
            .compact()
            .w_full()
            .justify_start()
            .icon(IconName::Ban)
            .label(name)
            .selected(picked == *now)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.home.shape.effects_open = false;
                let apply = apply.clone();
                this.change_effects(window, cx, move |effects| apply(effects));
            }))
    }

    /// 形状效果: 阴影, 映像, 发光 and 柔化边缘, each a gallery of
    /// PowerPoint's presets.
    pub(super) fn effects_button(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let open = self.home.shape.effects_open;
        let kind = self.home.shape.effects_kind;
        let now = self.effects_shown();
        let kinds = EFFECT_KINDS
            .into_iter()
            .fold(Segmented::new("shape-effects-kind").small(), |all, name| {
                all.child(name)
            })
            .selected_index(kind)
            .on_click(cx.listener(|this, chosen: &usize, _, cx| {
                this.home.shape.effects_kind = *chosen;
                cx.notify();
            }));
        let tiles = |list: &'static [Preset], id: &'static str, cx: &mut Context<Self>| {
            list.iter()
                .enumerate()
                .skip(1)
                .map(|(at, preset)| {
                    let apply = preset.apply;
                    self.effect_tile((id, at).into(), preset.name.into(), apply, &now, cx)
                })
                .collect::<Vec<_>>()
        };
        let none = |list: &'static [Preset], id: &'static str, cx: &mut Context<Self>| {
            let preset = &list[0];
            self.effect_none((id, 0usize).into(), preset.name, preset.apply, &now, cx)
        };
        let (none, sections) = match kind {
            1 => (
                none(&REFLECTIONS, "shape-reflection", cx),
                vec![("映像变体", 3, tiles(&REFLECTIONS, "shape-reflection", cx))],
            ),
            2 => {
                let none = self.effect_none(
                    ("shape-glow", 0usize).into(),
                    "无发光",
                    |effects: &mut Effects| effects.glow = None,
                    &now,
                    cx,
                );
                let mut glows = Vec::new();
                for (row, points) in GLOW_SIZES.into_iter().enumerate() {
                    for (column, accent) in GLOW_ACCENTS.into_iter().enumerate() {
                        let name = format!("发光：{points} 磅；着色 {}", column + 1);
                        let at = 1 + row * GLOW_ACCENTS.len() + column;
                        glows.push(self.effect_tile(
                            ("shape-glow", at).into(),
                            name.into(),
                            move |effects: &mut Effects| effects.glow = Some(glow(accent, points)),
                            &now,
                            cx,
                        ));
                    }
                }
                (none, vec![("发光变体", 6, glows)])
            }
            3 => {
                let soft = |at: usize, points: f32, cx: &mut Context<Self>| {
                    let edge = (points * PT as f32).round() as i64;
                    let apply =
                        move |effects: &mut Effects| effects.soft_edge = (edge > 0).then_some(edge);
                    let id = ("shape-soft-edge", at).into();
                    if points == 0.0 {
                        self.effect_none(id, "无柔化边缘", apply, &now, cx)
                    } else {
                        self.effect_tile(id, format!("{points} 磅").into(), apply, &now, cx)
                    }
                };
                let none = soft(0, SOFT_EDGES[0], cx);
                let edges = SOFT_EDGES
                    .into_iter()
                    .enumerate()
                    .skip(1)
                    .map(|(at, points)| soft(at, points, cx))
                    .collect();
                (none, vec![("柔化边缘变体", 3, edges)])
            }
            _ => {
                let mut outer = tiles(&SHADOWS, "shape-shadow", cx);
                let inner = outer.split_off(9);
                (
                    none(&SHADOWS, "shape-shadow", cx),
                    vec![("外部", 3, outer), ("内部", 3, inner)],
                )
            }
        };
        let muted = cx.theme().muted_foreground;
        let note = match kind {
            0 => "外部和内部阴影只能有一种。",
            1 => "映像落在形状下方，渐渐淡出。",
            2 => "发光的颜色跟着主题的着色走。",
            _ => "柔化边缘让形状的边缘渐渐淡出。",
        };
        let on_open_change = cx.listener(|this, open: &bool, _, cx| {
            this.home.shape.effects_open = *open;
            cx.notify();
        });
        Popover::new("shape-effects-popover")
            .open(open)
            .on_open_change(on_open_change)
            .trigger(
                RibbonButton::new("shape-effects", IconName::Sparkles, "形状效果")
                    .caret()
                    .tooltip("形状效果：给所选形状加阴影、映像、发光或柔化边缘")
                    .disabled(!enabled)
                    .selected(open),
            )
            .p_2()
            .child(
                div()
                    .id("shape-effects-panel")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(kinds)
                    .child(none)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .children(sections.into_iter().map(|(heading, columns, tiles)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(muted).child(heading))
                                    .child(div().grid().grid_cols(columns).gap_1().children(tiles))
                            })),
                    )
                    .child(div().text_xs().text_color(muted).child(note)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Effects, PT, REFLECTIONS, Reflection, SHADOWS, Shadow, ThemeSlot, glow};

    #[test]
    fn outer_and_inner_shadows_replace_each_other_and_none_clears_both() {
        let mut effects = Effects::default();
        (SHADOWS[1].apply)(&mut effects);
        assert!(effects.shadow.is_some() && effects.inner_shadow.is_none());
        (SHADOWS[10].apply)(&mut effects);
        assert!(effects.shadow.is_none() && effects.inner_shadow.is_some());
        (SHADOWS[0].apply)(&mut effects);
        assert!(effects.is_none());
        // 偏移：右下 is the shadow PowerPoint gives first.
        let mut first = Effects::default();
        (SHADOWS[1].apply)(&mut first);
        assert_eq!(first.shadow, Some(Shadow::default()));
    }

    #[test]
    fn reflections_reach_down_and_move_away_as_named() {
        let mut effects = Effects::default();
        (REFLECTIONS[9].apply)(&mut effects);
        let full = effects.reflection.unwrap();
        assert_eq!((full.end, full.distance), (0.9, 8 * PT));
        (REFLECTIONS[2].apply)(&mut effects);
        assert_eq!(effects.reflection, Some(Reflection::default()));
        (REFLECTIONS[0].apply)(&mut effects);
        assert!(effects.is_none());
    }

    #[test]
    fn a_glow_keeps_the_themes_accent() {
        let glow = glow(ThemeSlot::Accent3, 8);
        assert_eq!(glow.radius, 8 * PT);
        assert_eq!(
            glow.color.theme_color().map(|c| c.slot),
            Some(ThemeSlot::Accent3)
        );
        assert!((glow.color.alpha().fraction() - 0.4).abs() < 1e-6);
    }
}
