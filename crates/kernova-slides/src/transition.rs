//! How a slide comes on in the slide show: PowerPoint's 切换 (the effect,
//! its options and how long it takes) and 换片方式 (on a click, after a
//! time, or both).

use crate::{EditError, SlideId, Tx};
use serde::{Deserialize, Serialize};

/// The longest a transition or an automatic advance may be set to take, in
/// seconds, as PowerPoint's boxes allow.
pub const MAX_TRANSITION_SECONDS: f32 = 59.99;

/// The longest wait before the show goes on by itself: PowerPoint's box
/// takes up to 99 minutes 59.99 seconds.
pub const MAX_ADVANCE_SECONDS: f32 = 99.0 * 60.0 + 59.99;

/// A side of the slide: where a slide comes in from, or goes out to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Bottom, Side::Left, Side::Right, Side::Top];
}

/// A side or a corner, for the effects that also move diagonally.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Way {
    pub const ALL: [Way; 8] = [
        Way::Right,
        Way::Top,
        Way::Left,
        Way::Bottom,
        Way::TopRight,
        Way::BottomRight,
        Way::TopLeft,
        Way::BottomLeft,
    ];

    /// How far across and down the way points: -1, 0 or 1 each.
    pub fn vector(self) -> (f32, f32) {
        match self {
            Way::Left => (-1.0, 0.0),
            Way::Right => (1.0, 0.0),
            Way::Top => (0.0, -1.0),
            Way::Bottom => (0.0, 1.0),
            Way::TopLeft => (-1.0, -1.0),
            Way::TopRight => (1.0, -1.0),
            Way::BottomLeft => (-1.0, 1.0),
            Way::BottomRight => (1.0, 1.0),
        }
    }
}

impl From<Side> for Way {
    fn from(side: Side) -> Way {
        match side {
            Side::Left => Way::Left,
            Side::Right => Way::Right,
            Side::Top => Way::Top,
            Side::Bottom => Way::Bottom,
        }
    }
}

/// The effect of a transition, with its 效果选项. Directions say where the
/// new slide comes in from, or for 揭开 where the old one goes out to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "camelCase")]
pub enum Effect {
    /// 切出: the new slide at once, or after a moment of black.
    Cut {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        through_black: bool,
    },
    /// 淡入淡出: the old slide fades into the new one, or out to black and
    /// the new one in from it.
    Fade {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        through_black: bool,
    },
    /// 推入: the new slide pushes the old one off the other side.
    Push { from: Side },
    /// 擦除: the new slide is wiped on from one side.
    Wipe { from: Side },
    /// 分割: the new slide opens from the middle, or closes in from both
    /// edges, across or up and down.
    Split { vertical: bool, outward: bool },
    /// 揭开: the old slide slides off, showing the new one under it.
    Uncover { to: Way },
    /// 覆盖: the new slide slides on over the old one.
    Cover { from: Way },
    /// 闪光: a flash of white between the slides.
    Flash,
}

impl Effect {
    /// The effects in the order 切换 shows them, each with its first
    /// option.
    pub const ALL: [Effect; 8] = [
        Effect::Cut {
            through_black: false,
        },
        Effect::Fade {
            through_black: false,
        },
        Effect::Push { from: Side::Bottom },
        Effect::Wipe { from: Side::Right },
        Effect::Split {
            vertical: true,
            outward: true,
        },
        Effect::Uncover { to: Way::Left },
        Effect::Cover { from: Way::Right },
        Effect::Flash,
    ];

    /// The effect's name in Chinese PowerPoint.
    pub fn name(self) -> &'static str {
        match self {
            Effect::Cut { .. } => "切出",
            Effect::Fade { .. } => "淡入/淡出",
            Effect::Push { .. } => "推入",
            Effect::Wipe { .. } => "擦除",
            Effect::Split { .. } => "分割",
            Effect::Uncover { .. } => "揭开",
            Effect::Cover { .. } => "覆盖",
            Effect::Flash => "闪光",
        }
    }

    /// Whether `other` is the same effect, whatever its options.
    pub fn same_kind(self, other: Effect) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// How long PowerPoint makes the effect take when it is picked, in
    /// seconds.
    pub fn default_seconds(self) -> f32 {
        match self {
            Effect::Cut { .. } => 0.01,
            Effect::Fade { .. } => 0.7,
            Effect::Push { .. } | Effect::Wipe { .. } | Effect::Uncover { .. } => 1.0,
            Effect::Cover { .. } => 1.0,
            Effect::Split { .. } => 1.5,
            Effect::Flash => 0.75,
        }
    }

    /// The 效果选项 the effect offers, its own among them.
    pub fn options(self) -> Vec<Effect> {
        match self {
            Effect::Cut { .. } => vec![
                Effect::Cut {
                    through_black: false,
                },
                Effect::Cut {
                    through_black: true,
                },
            ],
            Effect::Fade { .. } => vec![
                Effect::Fade {
                    through_black: false,
                },
                Effect::Fade {
                    through_black: true,
                },
            ],
            Effect::Push { .. } => Side::ALL.map(|from| Effect::Push { from }).to_vec(),
            Effect::Wipe { .. } => [Side::Right, Side::Top, Side::Left, Side::Bottom]
                .map(|from| Effect::Wipe { from })
                .to_vec(),
            Effect::Split { .. } => [(true, false), (true, true), (false, false), (false, true)]
                .map(|(vertical, outward)| Effect::Split { vertical, outward })
                .to_vec(),
            Effect::Uncover { .. } => Way::ALL.map(|to| Effect::Uncover { to }).to_vec(),
            Effect::Cover { .. } => Way::ALL.map(|from| Effect::Cover { from }).to_vec(),
            Effect::Flash => vec![Effect::Flash],
        }
    }

    /// The option's name, as 效果选项 lists it.
    pub fn option_name(self) -> &'static str {
        let way = |way: Way, to: bool| match (way, to) {
            (Way::Left, false) => "自左侧",
            (Way::Right, false) => "自右侧",
            (Way::Top, false) => "自顶部",
            (Way::Bottom, false) => "自底部",
            (Way::TopLeft, false) => "自左上部",
            (Way::TopRight, false) => "自右上部",
            (Way::BottomLeft, false) => "自左下部",
            (Way::BottomRight, false) => "自右下部",
            (Way::Left, true) => "向左",
            (Way::Right, true) => "向右",
            (Way::Top, true) => "向上",
            (Way::Bottom, true) => "向下",
            (Way::TopLeft, true) => "向左上",
            (Way::TopRight, true) => "向右上",
            (Way::BottomLeft, true) => "向左下",
            (Way::BottomRight, true) => "向右下",
        };
        match self {
            Effect::Cut {
                through_black: false,
            }
            | Effect::Fade {
                through_black: false,
            } => "平滑",
            Effect::Cut {
                through_black: true,
            }
            | Effect::Fade {
                through_black: true,
            } => "全黑",
            Effect::Push { from } | Effect::Wipe { from } => way(from.into(), false),
            Effect::Split {
                vertical: true,
                outward: false,
            } => "中央向左右收缩",
            Effect::Split {
                vertical: true,
                outward: true,
            } => "中央向左右展开",
            Effect::Split {
                vertical: false,
                outward: false,
            } => "中央向上下收缩",
            Effect::Split {
                vertical: false,
                outward: true,
            } => "中央向上下展开",
            Effect::Uncover { to } => way(to, true),
            Effect::Cover { from } => way(from, false),
            Effect::Flash => "闪光",
        }
    }
}

/// An effect of a PowerPoint file that Kernova does not have, such as 溶解:
/// a number that only this effect with these options has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OtherEffect(pub u32);

/// How a slide comes on: its effect and how long it takes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    #[serde(flatten)]
    pub effect: Effect,
    /// Seconds, 0.01 to [`MAX_TRANSITION_SECONDS`].
    pub seconds: f32,
    /// What it really is when Kernova does not have the effect: `effect` is
    /// played in its place, and a PowerPoint file keeps its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<OtherEffect>,
}

impl Transition {
    /// The effect, taking as long as PowerPoint makes it.
    pub fn new(effect: Effect) -> Self {
        Transition {
            effect,
            seconds: effect.default_seconds(),
            other: None,
        }
    }

    /// Whether it is this effect, whatever its options.
    pub fn is(&self, effect: Effect) -> bool {
        self.other.is_none() && self.effect.same_kind(effect)
    }

    /// The same with another effect, taking as long as before.
    pub fn with_effect(self, effect: Effect) -> Self {
        Transition {
            effect,
            other: None,
            ..self
        }
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        if self.seconds.is_finite() && (0.01..=MAX_TRANSITION_SECONDS).contains(&self.seconds) {
            Ok(())
        } else {
            Err(EditError::Invalid(
                "a transition takes from 0.01 to 59.99 seconds",
            ))
        }
    }

    pub(crate) fn repair(&mut self) {
        self.seconds = if self.seconds.is_finite() {
            self.seconds.clamp(0.01, MAX_TRANSITION_SECONDS)
        } else {
            self.effect.default_seconds()
        };
    }
}

/// When the show goes on from a slide: 单击鼠标时, 设置自动换片时间, or
/// both. With neither, only the keyboard goes on, as in PowerPoint.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Advance {
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub on_click: bool,
    /// Seconds to wait before going on by itself, 0 to
    /// [`MAX_ADVANCE_SECONDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<f32>,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

impl Default for Advance {
    fn default() -> Self {
        Advance {
            on_click: true,
            after: None,
        }
    }
}

impl Advance {
    pub(crate) fn is_default(&self) -> bool {
        *self == Advance::default()
    }

    pub(crate) fn check(&self) -> Result<(), EditError> {
        match self.after {
            Some(after) if !(after.is_finite() && (0.0..=MAX_ADVANCE_SECONDS).contains(&after)) => {
                Err(EditError::Invalid(
                    "a slide waits from 0 to 99 minutes 59.99 seconds",
                ))
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn repair(&mut self) {
        self.after = self
            .after
            .filter(|after| after.is_finite())
            .map(|after| after.clamp(0.0, MAX_ADVANCE_SECONDS));
    }
}

impl Tx<'_> {
    /// Gives the slide a transition, or takes it off with `None`.
    pub fn set_transition(
        &mut self,
        slide: SlideId,
        transition: Option<Transition>,
    ) -> Result<(), EditError> {
        if let Some(transition) = &transition {
            transition.check()?;
        }
        self.update_props(slide, |props| props.transition = transition)
    }

    /// Sets when the show goes on from the slide.
    pub fn set_advance(&mut self, slide: SlideId, advance: Advance) -> Result<(), EditError> {
        advance.check()?;
        self.update_props(slide, |props| props.advance = advance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_offers_itself_among_its_options() {
        for effect in Effect::ALL {
            let options = effect.options();
            assert!(options.contains(&effect), "{effect:?}");
            assert!(options.iter().all(|option| option.same_kind(effect)));
            let names: std::collections::HashSet<_> =
                options.iter().map(|option| option.option_name()).collect();
            assert_eq!(names.len(), options.len(), "{effect:?}");
        }
    }

    #[test]
    fn transitions_read_and_write_flat() {
        let transition = Transition {
            effect: Effect::Push { from: Side::Left },
            seconds: 1.25,
            other: None,
        };
        let json = serde_json::to_value(transition).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"effect": "push", "from": "left", "seconds": 1.25})
        );
        assert_eq!(
            serde_json::from_value::<Transition>(json).unwrap(),
            transition
        );
        let cut: Transition =
            serde_json::from_value(serde_json::json!({"effect": "cut", "seconds": 0.01})).unwrap();
        assert_eq!(
            cut.effect,
            Effect::Cut {
                through_black: false
            }
        );
        assert_eq!(
            serde_json::to_value(Advance::default()).unwrap(),
            serde_json::json!({})
        );
    }

    #[test]
    fn times_out_of_range_are_refused_and_repaired() {
        let mut long = Transition {
            effect: Effect::Flash,
            seconds: 90.0,
            other: None,
        };
        assert!(long.check().is_err());
        long.repair();
        assert_eq!(long.seconds, MAX_TRANSITION_SECONDS);
        let mut broken = Transition {
            effect: Effect::Fade {
                through_black: false,
            },
            seconds: f32::NAN,
            other: None,
        };
        broken.repair();
        assert_eq!(broken.seconds, 0.7);
        let mut wait = Advance {
            on_click: true,
            after: Some(-3.0),
        };
        assert!(wait.check().is_err());
        wait.repair();
        assert_eq!(wait.after, Some(0.0));
    }
}
