//! PowerPoint's 切换 tab: 切换到此幻灯片 (the effect), 效果选项, and 计时
//! (持续时间, 应用到全部, and 换片方式: 单击鼠标时 and 设置自动换片时间),
//! for the slides chosen in the slide pane.

use super::PresentationWindow;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_slides::{Advance, Effect, SlideId, Transition};
use neo_ui::ribbon::{RibbonButton, RibbonGallery, RibbonGalleryItem, RibbonGroup, ribbon_rows};
use neo_ui::{Checkbox, DropdownMenu as _, MenuItem, Select, SelectOption, SelectSize};
use std::rc::Rc;

pub(super) const TRANSITIONS: &str = "transitions";

/// The durations 持续时间 offers, in seconds.
const DURATIONS: [f32; 12] = [
    0.25, 0.5, 0.7, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0,
];

/// The waits 设置自动换片时间 offers, in seconds.
const WAITS: [f32; 12] = [
    0.0, 1.0, 2.0, 3.0, 5.0, 10.0, 15.0, 20.0, 30.0, 45.0, 60.0, 120.0,
];

/// Seconds as 持续时间 shows them: 01.25.
pub(super) fn seconds_text(seconds: f32) -> String {
    format!("{seconds:05.2}")
}

/// Seconds as 设置自动换片时间 shows them: 00:05.00.
pub(super) fn wait_text(seconds: f32) -> String {
    let minutes = (seconds / 60.0).floor();
    format!("{:02}:{:05.2}", minutes as u32, seconds - minutes * 60.0)
}

/// The icon of an effect in 切换到此幻灯片, `None` being 无.
fn icon(effect: Option<Effect>) -> IconName {
    match effect {
        None => IconName::Ban,
        Some(Effect::Cut { .. }) => IconName::Scissors,
        Some(Effect::Fade { .. }) => IconName::Blend,
        Some(Effect::Push { .. }) => IconName::ArrowRightToLine,
        Some(Effect::Wipe { .. }) => IconName::Eraser,
        Some(Effect::Split { .. }) => IconName::SquareSplitHorizontal,
        Some(Effect::Uncover { .. }) => IconName::PanelRightOpen,
        Some(Effect::Cover { .. }) => IconName::PanelLeftClose,
        Some(Effect::Flash) => IconName::Zap,
    }
}

impl PresentationWindow {
    fn edit_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.presentation.slides().get(self.current) else {
            return;
        };
        let t = page.timeline;
        let chosen = self.chosen_slides(cx);
        let weak = cx.weak_entity();
        crate::entry::open(
            "动画时间线",
            [
                (
                    "单击显示（段落或对象）",
                    if t.paragraphs { "段落" } else { "对象" }.to_string(),
                ),
                (
                    "对象顺序（正序或倒序）",
                    if t.reverse { "倒序" } else { "正序" }.to_string(),
                ),
                ("淡入或擦入时长（毫秒）", t.duration().to_string()),
            ],
            window,
            cx,
            move |v, w, cx| {
                let paragraphs = match v[0].trim() {
                    "段落" => true,
                    "对象" => false,
                    _ => return Err("请输入段落或对象。".into()),
                };
                let reverse = match v[1].trim() {
                    "倒序" => true,
                    "正序" => false,
                    _ => return Err("请输入正序或倒序。".into()),
                };
                let Some(duration_ms) = v[2]
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .filter(|n| (50..=30000).contains(n))
                else {
                    return Err("请输入 50 到 30000 毫秒。".into());
                };
                let timeline = kernova_slides::Timeline {
                    paragraphs,
                    reverse,
                    duration_ms,
                };
                let _ = weak.update(cx, |this, cx| {
                    this.try_edit(w, cx, |tx| {
                        for &id in &chosen {
                            tx.set_timeline(id, timeline)?;
                        }
                        Ok(())
                    })
                });
                Ok(())
            },
        );
    }

    /// The transition of the slide shown, which 切换 shows.
    fn transition_shown(&self) -> (Option<Transition>, Advance) {
        self.presentation
            .slides()
            .get(self.current)
            .map(|slide| (slide.transition, slide.advance))
            .unwrap_or_default()
    }

    /// 切换's groups: 切换到此幻灯片 and 计时.
    pub(super) fn transition_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let any = self.slide_count() > 0;
        let (transition, advance) = self.transition_shown();
        let effects: Vec<Option<Effect>> = std::iter::once(None)
            .chain(Effect::ALL.into_iter().map(Some))
            .collect();
        let selected = effects
            .iter()
            .position(|effect| match (effect, transition) {
                (None, None) => true,
                (Some(effect), Some(now)) => now.is(*effect),
                _ => false,
            })
            .map(|at| format!("{at}"));
        let items = effects.iter().enumerate().map(|(at, effect)| {
            let label = effect.map_or("无", Effect::name);
            RibbonGalleryItem::new(format!("{at}"), label).icon(icon(*effect))
        });
        let shown = cx.entity().downgrade();
        let gallery = RibbonGallery::new("transition-gallery", "切换到此幻灯片")
            .items(items)
            .selected(selected)
            .visible(5)
            .on_select(move |id, window, cx| {
                let Some(at) = id.parse::<usize>().ok() else {
                    return;
                };
                let effect = std::iter::once(None)
                    .chain(Effect::ALL.into_iter().map(Some))
                    .nth(at)
                    .flatten();
                let _ = shown.update(cx, |this, cx| this.pick_effect(effect, window, cx));
            });

        let shown = cx.entity().downgrade();
        let options = RibbonButton::new(
            "transition-options",
            IconName::SlidersHorizontal,
            "效果选项",
        )
        .caret()
        .tooltip("效果选项：这个切换的方向或做法")
        // An effect that only the file knows has its own, which are not
        // those of the one played in its place.
        .disabled(
            transition.is_none_or(|now| now.other.is_some() || now.effect.options().len() < 2),
        )
        .dropdown_menu(move |menu, _, _| {
            let Some(now) = transition else {
                return menu;
            };
            now.effect.options().into_iter().fold(menu, |menu, option| {
                let shown = shown.clone();
                menu.item(
                    MenuItem::new(option.option_name())
                        .checked(option == now.effect)
                        .on_click(move |_, window, cx| {
                            let _ = shown.update(cx, |this, cx| {
                                this.change_transitions(window, cx, move |transition| {
                                    if let Some(transition) = transition {
                                        *transition = transition.with_effect(option);
                                    }
                                })
                            });
                        }),
                )
            })
        });

        use kernova_slides::Entrance;
        let picked = self
            .presentation
            .slides()
            .get(self.current)
            .and_then(|s| s.entrance);
        let target = cx.entity().downgrade();
        let entrance = RibbonButton::new("object-animation", IconName::Zap, "对象动画")
            .caret()
            .tooltip("按堆叠顺序逐个显示正文对象，标题和页脚始终显示。设置后会替换本页的现有动画。")
            .disabled(!any)
            .dropdown_menu(move |menu, _, _| {
                [
                    ("无", None),
                    ("单击出现", Some(Entrance::Appear)),
                    ("逐个淡入", Some(Entrance::Fade)),
                    ("逐个擦入", Some(Entrance::Wipe)),
                ]
                .into_iter()
                .fold(menu, |menu, (label, effect)| {
                    let target = target.clone();
                    menu.item(MenuItem::new(label).checked(effect == picked).on_click(
                        move |_, window, cx| {
                            let _ = target.update(cx, |this, cx| {
                                let chosen = this.chosen_slides(cx);
                                this.try_edit(window, cx, move |tx| {
                                    for id in chosen {
                                        tx.set_entrance(id, effect)?;
                                    }
                                    Ok(())
                                })
                            });
                        },
                    ))
                })
            });
        vec![
            RibbonGroup::new("transition-effects", "切换到此幻灯片")
                .icon(IconName::Blend)
                .fold_order(2)
                .child(gallery)
                .child(options),
            RibbonGroup::new("entrances", "动画")
                .icon(IconName::Zap)
                .child(entrance)
                .child(
                    RibbonButton::new("timeline", IconName::Zap, "时间线")
                        .disabled(!any)
                        .tooltip(
                            "按对象或段落放映，调整对象顺序和时长。设置后将替换选中页的原动画。",
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.edit_timeline(w, cx))),
                ),
            self.timing_group(transition, advance, any, cx),
        ]
    }

    /// 计时: 持续时间, 应用到全部, and 换片方式.
    fn timing_group(
        &self,
        transition: Option<Transition>,
        advance: Advance,
        any: bool,
        cx: &mut Context<Self>,
    ) -> RibbonGroup {
        let seconds = transition.map(|transition| transition.seconds);
        let durations: Rc<[SelectOption<usize>]> = DURATIONS
            .iter()
            .enumerate()
            .map(|(at, seconds)| SelectOption::new(at, seconds_text(*seconds)))
            .collect();
        let duration = Select::new("transition-duration", durations)
            .size(SelectSize::Compact)
            .disabled(seconds.is_none())
            .selected(
                seconds.and_then(|now| DURATIONS.iter().position(|s| (s - now).abs() < 0.005)),
            )
            .shown_text(
                seconds
                    .map(seconds_text)
                    .unwrap_or_else(|| seconds_text(0.0)),
            )
            .accessibility_label("持续时间（秒）")
            .on_change(cx.listener(|this, at: &usize, window, cx| {
                let seconds = DURATIONS[*at];
                this.change_transitions(window, cx, move |transition| {
                    if let Some(transition) = transition {
                        transition.seconds = seconds;
                    }
                });
            }));
        let waits: Rc<[SelectOption<usize>]> = WAITS
            .iter()
            .enumerate()
            .map(|(at, seconds)| SelectOption::new(at, wait_text(*seconds)))
            .collect();
        let after = advance.after;
        let wait = Select::new("transition-wait", waits)
            .size(SelectSize::Compact)
            .disabled(!any || after.is_none())
            .selected(after.and_then(|now| WAITS.iter().position(|s| (s - now).abs() < 0.005)))
            .shown_text(wait_text(after.unwrap_or(0.0)))
            .accessibility_label("自动换片时间")
            .on_change(cx.listener(|this, at: &usize, window, cx| {
                let seconds = WAITS[*at];
                this.change_advances(window, cx, move |advance| advance.after = Some(seconds));
            }));
        let label = |text: &'static str| div().text_xs().w(rems(4.5)).child(text);
        let on_click = Checkbox::new("transition-on-click")
            .label("单击鼠标时")
            .checked(advance.on_click)
            .disabled(!any)
            .on_click(cx.listener(|this, on: &bool, window, cx| {
                let on = *on;
                this.change_advances(window, cx, move |advance| advance.on_click = on);
            }));
        let timed = Checkbox::new("transition-after")
            .label("设置自动换片时间")
            .checked(after.is_some())
            .disabled(!any)
            .on_click(cx.listener(|this, on: &bool, window, cx| {
                let on = *on;
                this.change_advances(window, cx, move |advance| {
                    advance.after = on.then_some(advance.after.unwrap_or(0.0));
                });
            }));
        let apply_all = neo_ui::Button::new("transition-apply-all")
            .ghost()
            .compact()
            .icon(IconName::CopyCheck)
            .label("应用到全部")
            .tooltip("应用到全部：所有幻灯片都用这张幻灯片的切换和计时")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| this.apply_transition_to_all(window, cx)));
        RibbonGroup::new("transition-timing", "计时")
            .icon(IconName::Timer)
            .fold_order(1)
            .child(
                ribbon_rows()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(label("持续时间"))
                            .child(div().w(rems(5.)).child(duration)),
                    )
                    .child(apply_all),
            )
            .child(
                ribbon_rows()
                    .child(div().text_xs().child("换片方式"))
                    .child(on_click)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(timed)
                            .child(div().w(rems(6.5)).child(wait)),
                    ),
            )
    }

    /// Gives the chosen slides `effect` (`None` takes theirs off), taking
    /// as long as PowerPoint makes it, or keeping the time they had when
    /// it is the same effect.
    pub(super) fn pick_effect(
        &mut self,
        effect: Option<Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_transitions(window, cx, move |transition| {
            *transition = match (effect, *transition) {
                (None, _) => None,
                (Some(effect), Some(now)) if now.is(effect) => Some(now),
                (Some(effect), _) => Some(Transition::new(effect)),
            };
        });
    }

    /// Changes the chosen slides' transitions with `f`, in one step to
    /// undo.
    pub(super) fn change_transitions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Option<Transition>) + 'static,
    ) {
        let chosen = self.chosen_slides(cx);
        let slides: Vec<(SlideId, Option<Transition>)> = self
            .presentation
            .slides()
            .iter()
            .filter(|slide| chosen.contains(&slide.id))
            .map(|slide| {
                let mut transition = slide.transition;
                f(&mut transition);
                (slide.id, transition)
            })
            .collect();
        self.try_edit(window, cx, move |tx| {
            for (slide, transition) in slides {
                tx.set_transition(slide, transition)?;
            }
            Ok(())
        });
    }

    /// Changes when the show goes on from the chosen slides, in one step.
    pub(super) fn change_advances(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Advance) + 'static,
    ) {
        let chosen = self.chosen_slides(cx);
        let slides: Vec<(SlideId, Advance)> = self
            .presentation
            .slides()
            .iter()
            .filter(|slide| chosen.contains(&slide.id))
            .map(|slide| {
                let mut advance = slide.advance;
                f(&mut advance);
                (slide.id, advance)
            })
            .collect();
        self.try_edit(window, cx, move |tx| {
            for (slide, advance) in slides {
                tx.set_advance(slide, advance)?;
            }
            Ok(())
        });
    }

    /// 应用到全部: every slide gets the transition and timing of the slide
    /// shown.
    fn apply_transition_to_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (transition, advance) = self.transition_shown();
        let all: Vec<SlideId> = self.presentation.slides().iter().map(|s| s.id).collect();
        self.try_edit(window, cx, move |tx| {
            for slide in all {
                tx.set_transition(slide, transition)?;
                tx.set_advance(slide, advance)?;
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{seconds_text, wait_text};

    #[test]
    fn times_read_as_powerpoint_writes_them() {
        assert_eq!(seconds_text(0.7), "00.70");
        assert_eq!(seconds_text(1.25), "01.25");
        assert_eq!(wait_text(5.0), "00:05.00");
        assert_eq!(wait_text(75.5), "01:15.50");
    }
}
