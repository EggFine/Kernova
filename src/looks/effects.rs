//! 形状效果's galleries: a shape's 阴影, 映像, 发光 and 柔化边缘 from
//! PowerPoint's presets, each tile the shape drawn with that effect.

use super::previews::Previews;
use super::{Change, LooksTheme, OnChange, numbered, part};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::{
    Color, Corner, Effects, Glow, InnerShadow, Reflection, Shadow, Share, ThemeSlot,
};
use std::rc::Rc;

/// What an effects menu does with its row for more settings: told the
/// tab shown.
type OnMoreAt = Rc<dyn Fn(usize, &mut Window, &mut App)>;
use neo_ui::{Button, Segmented};

/// EMU in a point.
const PT: i64 = 12_700;

/// A preset of one of 形状效果's galleries: its name, and what it does to
/// a shape's effects.
pub(crate) struct Preset {
    pub(crate) name: &'static str,
    pub(crate) apply: fn(&mut Effects),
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
pub(crate) const SHADOWS: [Preset; 19] = [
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
pub(crate) const REFLECTIONS: [Preset; 10] = [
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
pub(crate) const GLOW_SIZES: [i64; 4] = [5, 8, 11, 18];
pub(crate) const GLOW_ACCENTS: [ThemeSlot; 6] = [
    ThemeSlot::Accent1,
    ThemeSlot::Accent2,
    ThemeSlot::Accent3,
    ThemeSlot::Accent4,
    ThemeSlot::Accent5,
    ThemeSlot::Accent6,
];

/// A glow of PowerPoint's 发光变体: the accent at 40 %, `points` wide.
pub(crate) fn glow(accent: ThemeSlot, points: i64) -> Glow {
    Glow {
        color: Color::theme(accent).with_alpha(Share::of(0.4)),
        radius: points * PT,
    }
}

/// 柔化边缘's sizes, in points; 0 is 无柔化边缘.
pub(crate) const SOFT_EDGES: [f32; 7] = [0.0, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0];

/// 形状效果's tabs.
pub(crate) const EFFECT_KINDS: [&str; 4] = ["阴影", "映像", "发光", "柔化边缘"];

/// The size of a gallery's picture, in points.
const TILE: (f32, f32) = (52.0, 40.0);

/// Hands an edit of the effects on.
fn hand(
    on_change: &Option<OnChange<Effects>>,
    done: bool,
    window: &mut Window,
    cx: &mut App,
    edit: impl Fn(&mut Effects) + 'static,
) {
    if let Some(on_change) = on_change {
        on_change(Change::new(edit, done), window, cx);
    }
}

/// One of 形状效果's galleries: no effect of its kind on a row of its own,
/// then its presets.
#[derive(IntoElement)]
pub(crate) struct EffectsGallery {
    id: SharedString,
    kind: usize,
    effects: Effects,
    theme: LooksTheme,
    on_change: Option<OnChange<Effects>>,
}

impl EffectsGallery {
    /// The gallery of `kind`, one of [`EFFECT_KINDS`], for `effects` as
    /// they are now, its parts' ids starting with `id`.
    pub(crate) fn new(
        id: impl Into<SharedString>,
        kind: usize,
        effects: Effects,
        theme: LooksTheme,
    ) -> Self {
        EffectsGallery {
            id: id.into(),
            kind,
            effects,
            theme,
            on_change: None,
        }
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Effects>) -> Self {
        self.on_change = Some(on_change);
        self
    }

    /// A picture of `effects`. Soft edges as wide as a slide's shapes take
    /// would fade a picture this small away, so the picture shows them
    /// narrower, each wider than the one before.
    fn picture(&self, effects: &Effects, cx: &mut App) -> Option<std::sync::Arc<RenderImage>> {
        let mut effects = effects.clone();
        if let Some(edge) = effects.soft_edge {
            let points = edge as f32 / PT as f32;
            effects.soft_edge = Some((points.sqrt() * 1.3 * PT as f32).round() as i64);
        }
        Previews::effect(&effects, &self.theme, TILE, cx)
    }

    /// One tile, picking `apply`.
    fn tile(
        &self,
        id: ElementId,
        name: SharedString,
        apply: impl Fn(&mut Effects) + Clone + 'static,
        cx: &mut App,
    ) -> Button {
        let mut shown = Effects::default();
        apply(&mut shown);
        let mut picked = self.effects.clone();
        apply(&mut picked);
        let chosen = picked == self.effects;
        let picture = self.picture(&shown, cx);
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        let on_change = self.on_change.clone();
        Button::new(id)
            .ghost()
            .xsmall()
            .p_0p5()
            // A button is lower than the picture by itself.
            .h(px(TILE.1 + 6.0))
            .tooltip(name.clone())
            .accessibility_label(name)
            .selected(chosen)
            .border_1()
            .border_color(if chosen { primary } else { border })
            .children(picture.map(|picture| img(picture).w(px(TILE.0)).h(px(TILE.1))))
            .on_click(move |_, window, cx| hand(&on_change, true, window, cx, apply.clone()))
    }

    /// The first row: no effect of the kind.
    fn none(
        &self,
        id: ElementId,
        name: &'static str,
        apply: impl Fn(&mut Effects) + Clone + 'static,
    ) -> Button {
        let mut picked = self.effects.clone();
        apply(&mut picked);
        let on_change = self.on_change.clone();
        Button::new(id)
            .ghost()
            .compact()
            .w_full()
            .justify_start()
            .icon(IconName::Ban)
            .label(name)
            .selected(picked == self.effects)
            .on_click(move |_, window, cx| hand(&on_change, true, window, cx, apply.clone()))
    }
}

impl RenderOnce for EffectsGallery {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let tiles = |list: &'static [Preset], name: &str, cx: &mut App| {
            list.iter()
                .enumerate()
                .skip(1)
                .map(|(at, preset)| {
                    self.tile(
                        numbered(&id, name, at),
                        preset.name.into(),
                        preset.apply,
                        cx,
                    )
                })
                .collect::<Vec<_>>()
        };
        let none = |list: &'static [Preset], name: &str| {
            let preset = &list[0];
            self.none(numbered(&id, name, 0), preset.name, preset.apply)
        };
        let (none, sections) = match self.kind {
            1 => (
                none(&REFLECTIONS, "reflection"),
                vec![("映像变体", 3, tiles(&REFLECTIONS, "reflection", cx))],
            ),
            2 => {
                let none = self.none(
                    numbered(&id, "glow", 0),
                    "无发光",
                    |effects: &mut Effects| effects.glow = None,
                );
                let mut glows = Vec::new();
                for (row, points) in GLOW_SIZES.into_iter().enumerate() {
                    for (column, accent) in GLOW_ACCENTS.into_iter().enumerate() {
                        let name = format!("发光：{points} 磅；着色 {}", column + 1);
                        let at = 1 + row * GLOW_ACCENTS.len() + column;
                        glows.push(self.tile(
                            numbered(&id, "glow", at),
                            name.into(),
                            move |effects: &mut Effects| effects.glow = Some(glow(accent, points)),
                            cx,
                        ));
                    }
                }
                (none, vec![("发光变体", 6, glows)])
            }
            3 => {
                let soft = |points: f32| {
                    let edge = (points * PT as f32).round() as i64;
                    move |effects: &mut Effects| effects.soft_edge = (edge > 0).then_some(edge)
                };
                let none = self.none(numbered(&id, "soft-edge", 0), "无柔化边缘", soft(0.0));
                let edges = SOFT_EDGES
                    .into_iter()
                    .enumerate()
                    .skip(1)
                    .map(|(at, points)| {
                        self.tile(
                            numbered(&id, "soft-edge", at),
                            format!("{points} 磅").into(),
                            soft(points),
                            cx,
                        )
                    })
                    .collect();
                (none, vec![("柔化边缘变体", 3, edges)])
            }
            _ => {
                let mut outer = tiles(&SHADOWS, "shadow", cx);
                let inner = outer.split_off(9);
                (
                    none(&SHADOWS, "shadow"),
                    vec![("外部", 3, outer), ("内部", 3, inner)],
                )
            }
        };
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .flex_col()
            .gap_2()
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
    }
}

/// 形状效果: tabs of 阴影, 映像, 发光 and 柔化边缘, each a gallery.
#[derive(IntoElement)]
pub(crate) struct EffectsMenu {
    id: SharedString,
    effects: Effects,
    theme: LooksTheme,
    more: Option<(&'static str, OnMoreAt)>,
    on_change: Option<OnChange<Effects>>,
}

impl EffectsMenu {
    pub(crate) fn new(id: impl Into<SharedString>, effects: Effects, theme: LooksTheme) -> Self {
        EffectsMenu {
            id: id.into(),
            effects,
            theme,
            more: None,
            on_change: None,
        }
    }

    /// A row at the end that opens more settings, told the tab shown.
    #[allow(dead_code)] // The 设置形状格式 pane opens from it next.
    pub(crate) fn more(
        mut self,
        label: &'static str,
        on_more: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.more = Some((label, Rc::new(on_more)));
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Effects>) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

impl RenderOnce for EffectsMenu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // It opens again on the tab it showed last.
        let kind = super::tab_shown(&self.id, cx).unwrap_or(0);
        let kinds = EFFECT_KINDS
            .into_iter()
            .fold(
                Segmented::new(part(&self.id, "effects-kind"))
                    .small()
                    .trough(),
                |all, name| all.child(name),
            )
            .selected_index(kind)
            .on_click({
                let id = self.id.clone();
                move |chosen: &usize, window, cx| {
                    super::show_tab(id.clone(), *chosen, cx);
                    window.refresh();
                }
            });
        let muted = cx.theme().muted_foreground;
        let note = match kind {
            0 => "外部和内部阴影只能有一种。",
            1 => "映像落在形状下方，渐渐淡出。",
            2 => "发光的颜色跟着主题的着色走。",
            _ => "柔化边缘让形状的边缘渐渐淡出。",
        };
        let more = self.more.clone().map(|(label, on_more)| {
            Button::new(part(&self.id, "effects-more"))
                .ghost()
                .compact()
                .icon(IconName::SlidersHorizontal)
                .label(label)
                .on_click(move |_, window, cx| on_more(kind, window, cx))
        });
        let mut gallery = EffectsGallery::new(self.id.clone(), kind, self.effects, self.theme);
        if let Some(on_change) = self.on_change {
            gallery = gallery.on_change(on_change);
        }
        div()
            .id(part(&self.id, "effects-panel"))
            .flex()
            .flex_col()
            .gap_2()
            .child(kinds)
            .child(gallery)
            .child(div().text_xs().text_color(muted).child(note))
            .children(more)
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
