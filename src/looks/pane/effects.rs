//! The pane's 效果: 阴影, 映像, 发光 and 柔化边缘, each from a preset, then
//! by its colour, transparency, size, blur, angle and distance, as
//! PowerPoint's sections have them.

use super::super::effects::EffectsGallery;
use super::super::previews::Previews;
use super::super::{Change, LooksTheme, OnChange, Setting, part};
use super::fill::{transparency, with_transparency};
use super::{ColourButton, OnNumber, PT, Section, SliderRow, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::{Color, Effects};
use neo_ui::{Button, Popover};
use std::rc::Rc;

/// The sections, as PowerPoint names them.
const SECTIONS: [&str; 4] = ["阴影", "映像", "发光", "柔化边缘"];

/// 效果: a section for each kind of effect.
#[derive(IntoElement)]
pub(crate) struct EffectsPane {
    id: SharedString,
    effects: Effects,
    theme: LooksTheme,
    on_change: Option<OnChange<Effects>>,
}

impl EffectsPane {
    pub(crate) fn new(id: impl Into<SharedString>, effects: Effects, theme: LooksTheme) -> Self {
        EffectsPane {
            id: id.into(),
            effects,
            theme,
            on_change: None,
        }
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Effects>) -> Self {
        self.on_change = Some(on_change);
        self
    }

    /// A handler of a slider, making `edit` with its value.
    fn number(&self, edit: impl Fn(&mut Effects, f32) + 'static) -> OnNumber {
        let (on_change, edit) = (self.on_change.clone(), Rc::new(edit));
        Rc::new(move |value, setting, window, cx| {
            if let Some(on_change) = &on_change {
                let edit = edit.clone();
                on_change(
                    Change {
                        edit: Rc::new(move |effects: &mut Effects| edit(effects, value)),
                        done: false,
                        setting,
                    },
                    window,
                    cx,
                );
            }
        })
    }

    /// A colour button for the colour `get` reads and `set` sets.
    fn colour(
        &self,
        which: &str,
        label: &'static str,
        now: Option<Color>,
        set: impl Fn(&mut Effects, Color) + 'static,
    ) -> ColourButton {
        let on_change = self.on_change.clone();
        let set = Rc::new(set);
        ColourButton::new(part(&self.id, which), label, now, self.theme)
            .disabled(now.is_none())
            .on_pick(move |picked, window, cx| {
                if let (Some(picked), Some(on_change)) = (picked, &on_change) {
                    let set = set.clone();
                    on_change(
                        Change::new(move |effects: &mut Effects| set(effects, picked), false),
                        window,
                        cx,
                    );
                }
            })
    }

    /// 预设: a button with the effect of `kind` there is, opening its
    /// gallery.
    fn presets(&self, kind: usize, window: &mut Window, cx: &mut App) -> AnyElement {
        let id = part(&self.id, &format!("presets-{kind}"));
        let open = window.use_keyed_state(part(&id, "open"), cx, |_, _| false);
        let shown = *open.read(cx);
        let mut alone = Effects::default();
        match kind {
            0 => {
                alone.shadow = self.effects.shadow;
                alone.inner_shadow = self.effects.inner_shadow;
            }
            1 => alone.reflection = self.effects.reflection,
            2 => alone.glow = self.effects.glow,
            _ => alone.soft_edge = self.effects.soft_edge,
        }
        let picture = Previews::effect(&alone, &self.theme, (26.0, 20.0), cx);
        let border = cx.theme().border;
        let on_change = self.on_change.clone();
        let gallery =
            EffectsGallery::new(part(&id, "gallery"), kind, self.effects.clone(), self.theme)
                .on_change({
                    let open = open.clone();
                    Rc::new(move |change: Change<Effects>, window, cx| {
                        open.update(cx, |open, cx| {
                            *open = false;
                            cx.notify();
                        });
                        if let Some(on_change) = &on_change {
                            on_change(
                                Change {
                                    done: false,
                                    ..change
                                },
                                window,
                                cx,
                            );
                        }
                    })
                });
        let label = SECTIONS[kind];
        Popover::new(part(&id, "popover"))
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
                Button::new(id.clone())
                    .outline()
                    .compact()
                    .tooltip(format!("{label}预设"))
                    .accessibility_label(format!("{label}预设"))
                    .selected(shown)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .children(picture.map(|picture| {
                                img(picture)
                                    .w(px(26.))
                                    .h(px(20.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(border)
                            }))
                            .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size_3()),
                    ),
            )
            .p_2()
            .child(gallery)
            .into_any_element()
    }

    /// 阴影: the shadow there is, outside or inside.
    fn shadow(&self, window: &mut Window, cx: &mut App) -> Section {
        let effects = &self.effects;
        let outer = effects.shadow;
        let inner = effects.inner_shadow;
        let has = outer.is_some() || inner.is_some();
        let color = outer
            .map(|shadow| shadow.color)
            .or(inner.map(|shadow| shadow.color));
        let (blur, distance, direction) = match (outer, inner) {
            (Some(shadow), _) => (shadow.blur, shadow.distance, shadow.direction),
            (_, Some(shadow)) => (shadow.blur, shadow.distance, shadow.direction),
            _ => (0, 0, 0.0),
        };
        let size = outer.map_or(100.0, |shadow| (shadow.scale_x * 100.0).round());
        Section::new(part(&self.id, "shadow"), SECTIONS[0])
            .open(has)
            .child(row("预设", self.presets(0, window, cx), cx))
            .child(row(
                "颜色",
                self.colour("shadow-colour", "阴影颜色", color, |effects, picked| {
                    if let Some(shadow) = &mut effects.shadow {
                        shadow.color = picked.with_alpha(shadow.color.alpha());
                    }
                    if let Some(shadow) = &mut effects.inner_shadow {
                        shadow.color = picked.with_alpha(shadow.color.alpha());
                    }
                }),
                cx,
            ))
            .child(
                SliderRow::new(
                    part(&self.id, "shadow-alpha"),
                    "shadow-alpha",
                    "透明度",
                    color.map_or(0.0, transparency),
                )
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(shadow) = &mut effects.shadow {
                        shadow.color = with_transparency(shadow.color, value);
                    }
                    if let Some(shadow) = &mut effects.inner_shadow {
                        shadow.color = with_transparency(shadow.color, value);
                    }
                })),
            )
            .child(
                SliderRow::new(part(&self.id, "shadow-size"), "shadow-size", "大小", size)
                    .range(1.0, 200.0)
                    .disabled(outer.is_none())
                    .on_change(self.number(|effects, value| {
                        if let Some(shadow) = &mut effects.shadow {
                            shadow.scale_x = value / 100.0;
                            shadow.scale_y = value / 100.0;
                        }
                    })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "shadow-blur"),
                    "shadow-blur",
                    "模糊",
                    blur as f32 / PT,
                )
                .range(0.0, 100.0)
                .unit("磅")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    let blur = (value * PT).round() as i64;
                    if let Some(shadow) = &mut effects.shadow {
                        shadow.blur = blur;
                    }
                    if let Some(shadow) = &mut effects.inner_shadow {
                        shadow.blur = blur;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "shadow-angle"),
                    "shadow-angle",
                    "角度",
                    direction.rem_euclid(360.0).round(),
                )
                .range(0.0, 359.0)
                .unit("°")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(shadow) = &mut effects.shadow {
                        shadow.direction = value;
                    }
                    if let Some(shadow) = &mut effects.inner_shadow {
                        shadow.direction = value;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "shadow-distance"),
                    "shadow-distance",
                    "距离",
                    distance as f32 / PT,
                )
                .range(0.0, 200.0)
                .unit("磅")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    let distance = (value * PT).round() as i64;
                    if let Some(shadow) = &mut effects.shadow {
                        shadow.distance = distance;
                    }
                    if let Some(shadow) = &mut effects.inner_shadow {
                        shadow.distance = distance;
                    }
                })),
            )
    }

    /// 映像: how see-through it starts, how far down it reaches, how far
    /// off it is and how blurred.
    fn reflection(&self, window: &mut Window, cx: &mut App) -> Section {
        let reflection = self.effects.reflection;
        let has = reflection.is_some();
        let now = reflection.unwrap_or_default();
        Section::new(part(&self.id, "reflection"), SECTIONS[1])
            .open(has)
            .child(row("预设", self.presets(1, window, cx), cx))
            .child(
                SliderRow::new(
                    part(&self.id, "reflection-alpha"),
                    "reflection-alpha",
                    "透明度",
                    ((1.0 - now.start_alpha) * 100.0).round(),
                )
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(reflection) = &mut effects.reflection {
                        reflection.start_alpha = 1.0 - value / 100.0;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "reflection-size"),
                    "reflection-size",
                    "大小",
                    (now.end * 100.0).round(),
                )
                .range(1.0, 100.0)
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(reflection) = &mut effects.reflection {
                        reflection.end = value / 100.0;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "reflection-distance"),
                    "reflection-distance",
                    "距离",
                    now.distance as f32 / PT,
                )
                .range(0.0, 100.0)
                .step(0.1)
                .unit("磅")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(reflection) = &mut effects.reflection {
                        reflection.distance = (value * PT).round() as i64;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "reflection-blur"),
                    "reflection-blur",
                    "模糊",
                    now.blur as f32 / PT,
                )
                .range(0.0, 100.0)
                .step(0.1)
                .unit("磅")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(reflection) = &mut effects.reflection {
                        reflection.blur = (value * PT).round() as i64;
                    }
                })),
            )
    }

    /// 发光: its colour, size and transparency.
    fn glow(&self, window: &mut Window, cx: &mut App) -> Section {
        let glow = self.effects.glow;
        let has = glow.is_some();
        Section::new(part(&self.id, "glow"), SECTIONS[2])
            .open(has)
            .child(row("预设", self.presets(2, window, cx), cx))
            .child(row(
                "颜色",
                self.colour(
                    "glow-colour",
                    "发光颜色",
                    glow.map(|glow| glow.color),
                    |effects, picked| {
                        if let Some(glow) = &mut effects.glow {
                            glow.color = picked.with_alpha(glow.color.alpha());
                        }
                    },
                ),
                cx,
            ))
            .child(
                SliderRow::new(
                    part(&self.id, "glow-size"),
                    "glow-size",
                    "大小",
                    glow.map_or(0.0, |glow| glow.radius as f32 / PT),
                )
                .range(0.0, 150.0)
                .unit("磅")
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(glow) = &mut effects.glow {
                        glow.radius = (value * PT).round() as i64;
                    }
                })),
            )
            .child(
                SliderRow::new(
                    part(&self.id, "glow-alpha"),
                    "glow-alpha",
                    "透明度",
                    glow.map_or(0.0, |glow| transparency(glow.color)),
                )
                .disabled(!has)
                .on_change(self.number(|effects, value| {
                    if let Some(glow) = &mut effects.glow {
                        glow.color = with_transparency(glow.color, value);
                    }
                })),
            )
    }

    /// 柔化边缘: how far in the edge fades.
    fn soft_edge(&self, window: &mut Window, cx: &mut App) -> Section {
        let soft = self.effects.soft_edge;
        Section::new(part(&self.id, "soft-edge"), SECTIONS[3])
            .open(soft.is_some())
            .child(row("预设", self.presets(3, window, cx), cx))
            .child(
                SliderRow::new(
                    part(&self.id, "soft-edge-size"),
                    "soft-edge-size",
                    "大小",
                    soft.map_or(0.0, |edge| edge as f32 / PT),
                )
                .range(0.0, 100.0)
                .step(0.5)
                .unit("磅")
                .on_change(self.number(|effects, value| {
                    effects.soft_edge = (value > 0.0).then(|| (value * PT).round() as i64);
                })),
            )
    }
}

impl RenderOnce for EffectsPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let _: Option<Setting> = None;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.shadow(window, cx))
            .child(self.reflection(window, cx))
            .child(self.glow(window, cx))
            .child(self.soft_edge(window, cx))
    }
}
