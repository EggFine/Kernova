//! The fill menu: 纯色, 渐变, 图片 and 图案, as PowerPoint's 填充 is one for
//! shapes, table cells, slides' backgrounds and charts' parts.

use super::previews::Previews;
use super::{Change, LooksTheme, OnChange, OnMore, OnPicture, colour_menu, numbered, part};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::{
    Color, Fill, Gradient, GradientShape, Insets, Pattern, PatternFill, PictureMode, Stop,
    ThemeColor, ThemeSlot,
};
use neo_ui::{Button, Segmented};

/// The kinds of fill, as the menu's tabs name them.
const KINDS: [&str; 4] = ["纯色", "渐变", "图片", "图案"];

/// The tab that shows a fill.
pub(crate) fn kind_of(fill: &Fill) -> usize {
    match fill {
        Fill::None | Fill::Solid(_) => 0,
        Fill::Gradient(_) => 1,
        Fill::Picture(_) => 2,
        Fill::Pattern(_) => 3,
    }
}

/// The directions 渐变 offers: the angle, as DrawingML's runs from left to
/// right clockwise, its arrow and its name.
pub(crate) const DIRECTIONS: [(f32, IconName, &str); 8] = [
    (0.0, IconName::ArrowRight, "从左到右"),
    (45.0, IconName::ArrowDownRight, "从左上到右下"),
    (90.0, IconName::ArrowDown, "从上到下"),
    (135.0, IconName::ArrowDownLeft, "从右上到左下"),
    (180.0, IconName::ArrowLeft, "从右到左"),
    (225.0, IconName::ArrowUpLeft, "从右下到左上"),
    (270.0, IconName::ArrowUp, "从下到上"),
    (315.0, IconName::ArrowUpRight, "从左下到右上"),
];

/// The ways PowerPoint's 浅色变体 and 深色变体 run, as its gallery lays
/// them out three by three: the eight directions and 从中心 in the
/// middle. `None` is 从中心.
const VARIATIONS: [(Option<f32>, &str); 9] = [
    (Some(45.0), "线性对角 - 左上到右下"),
    (Some(90.0), "线性向下"),
    (Some(135.0), "线性对角 - 右上到左下"),
    (Some(0.0), "线性向右"),
    (None, "从中心"),
    (Some(180.0), "线性向左"),
    (Some(315.0), "线性对角 - 左下到右上"),
    (Some(270.0), "线性向上"),
    (Some(225.0), "线性对角 - 右下到左上"),
];

/// The patterns 图案 offers, as PowerPoint's gallery of 48: the 54 a file
/// may have but the six PowerPoint shows by other names.
pub(crate) fn patterns() -> impl Iterator<Item = Pattern> {
    Pattern::ALL.iter().copied().filter(|pattern| {
        !matches!(
            pattern,
            Pattern::Horizontal
                | Pattern::Vertical
                | Pattern::DownDiagonal
                | Pattern::UpDiagonal
                | Pattern::Cross
                | Pattern::DiagonalCross
        )
    })
}

/// The colour a fill's variations and patterns are made from: the fill's
/// own, or its first; the theme's first accent where it has none.
pub(crate) fn base_colour(fill: &Fill) -> Color {
    match fill {
        Fill::Solid(color) => *color,
        Fill::Gradient(gradient) => gradient
            .stops
            .first()
            .map_or(Color::theme(ThemeSlot::Accent1), |stop| stop.color),
        Fill::Pattern(pattern) => pattern.ink,
        Fill::None | Fill::Picture(_) => Color::theme(ThemeSlot::Accent1),
    }
}

/// A gradient between two colours that runs `way`: at an angle, or out
/// from the middle.
fn running(from: Color, to: Color, way: Option<f32>) -> Gradient {
    match way {
        Some(angle) => Gradient::linear(from, to, angle),
        None => Gradient {
            stops: vec![
                Stop {
                    at: 0.0,
                    color: from,
                },
                Stop { at: 1.0, color: to },
            ],
            shape: GradientShape::Path {
                focus: Insets::point(0.5, 0.5),
            },
            turns: true,
        },
    }
}

/// PowerPoint's 浅色变体 of a colour: from much lighter to a little
/// lighter. A theme's colour stays the theme's.
pub(crate) fn light_variation(color: Color, way: Option<f32>) -> Gradient {
    running(color.lit(0.4, 0.6), color.lit(0.8, 0.2), way)
}

/// PowerPoint's 深色变体 of a colour: from the colour to darker.
pub(crate) fn dark_variation(color: Color, way: Option<f32>) -> Gradient {
    running(color, color.lit(0.6, 0.0), way)
}

/// Ready-made gradients for a page's background, each between two near
/// shades of one colour so that text stays readable on all of it: on a
/// light page, light tints of the first four accents and the two light
/// colours, under its dark text; on a dark page, the two dark colours and
/// deep shades of the first accents, under its light text.
///
/// Their colours are the theme's, so they change with it.
pub(crate) fn page_presets(theme: &LooksTheme) -> Vec<Gradient> {
    let themed = |color: ThemeColor| Color::theme(color).resolved(&theme.palette);
    let two = |from: ThemeColor, to: ThemeColor| Gradient::linear(themed(from), themed(to), 90.0);
    let accents = [
        ThemeSlot::Accent1,
        ThemeSlot::Accent2,
        ThemeSlot::Accent3,
        ThemeSlot::Accent4,
    ];
    if theme.dark {
        let mut presets = vec![two(ThemeSlot::Dark1.into(), ThemeSlot::Dark2.into())];
        presets.extend(accents.map(|accent| {
            two(
                ThemeColor::darker(accent, 0.6),
                ThemeColor::darker(accent, 0.4),
            )
        }));
        presets
    } else {
        let mut presets: Vec<Gradient> = accents
            .map(|accent| {
                two(
                    ThemeColor::lighter(accent, 0.85),
                    ThemeColor::lighter(accent, 0.55),
                )
            })
            .into();
        presets.push(two(ThemeSlot::Light1.into(), ThemeSlot::Light2.into()));
        presets
    }
}

/// What a fill menu keeps while it is open.
struct FillState {
    kind: usize,
    gradient_end: bool,
    pattern_paper: bool,
}

/// The fill menu, for one fill or several alike.
#[derive(IntoElement)]
pub(crate) struct FillMenu {
    id: SharedString,
    fill: Fill,
    theme: LooksTheme,
    label: &'static str,
    clear: Option<&'static str>,
    presets: Option<Vec<Gradient>>,
    pictures: Option<(OnPicture, &'static str)>,
    more: Option<(&'static str, OnMore)>,
    on_change: Option<OnChange<Fill>>,
}

impl FillMenu {
    /// A menu for `fill` as it is now, its parts' ids starting with `id`.
    pub(crate) fn new(id: impl Into<SharedString>, fill: Fill, theme: LooksTheme) -> Self {
        FillMenu {
            id: id.into(),
            fill,
            theme,
            label: "填充颜色",
            clear: None,
            presets: None,
            pictures: None,
            more: None,
            on_change: None,
        }
    }

    /// What its colour menu is called.
    pub(crate) fn label(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    /// A row that leaves the thing unfilled, such as 无填充.
    pub(crate) fn clear(mut self, label: &'static str) -> Self {
        self.clear = Some(label);
        self
    }

    /// Ready-made gradients in place of the 浅色变体 and 深色变体 of the
    /// colour there is, as a page's background has.
    pub(crate) fn presets(mut self, presets: Vec<Gradient>) -> Self {
        self.presets = Some(presets);
        self
    }

    /// 图片: a picture file chosen is read and handed to `on_picture`,
    /// whose window makes it a picture of its own and fills with it. `what`
    /// says what the picture covers, as 形状 or 幻灯片. Without it the
    /// menu has no 图片.
    pub(crate) fn pictures(mut self, what: &'static str, on_picture: OnPicture) -> Self {
        self.pictures = Some((on_picture, what));
        self
    }

    /// A row at the end that opens more settings, such as 其他填充选项….
    #[allow(dead_code)] // The 设置形状格式 pane opens from it next.
    pub(crate) fn more(mut self, label: &'static str, on_more: OnMore) -> Self {
        self.more = Some((label, on_more));
        self
    }

    pub(crate) fn on_change(mut self, on_change: OnChange<Fill>) -> Self {
        self.on_change = Some(on_change);
        self
    }
}

/// Hands a new fill on.
fn hand(
    on_change: &Option<OnChange<Fill>>,
    fill: Fill,
    done: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(on_change) = on_change {
        on_change(
            Change::new(move |now: &mut Fill| *now = fill.clone(), done),
            window,
            cx,
        );
    }
}

impl RenderOnce for FillMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kind = kind_of(&self.fill);
        let state = window.use_keyed_state(part(&self.id, "state"), cx, |_, _| FillState {
            kind,
            gradient_end: false,
            pattern_paper: false,
        });
        let shown: Vec<usize> = (0..KINDS.len())
            .filter(|kind| *kind != 2 || self.pictures.is_some())
            .collect();
        let chosen = state.read(cx).kind;
        let tab = shown.iter().position(|kind| *kind == chosen).unwrap_or(0);
        let kinds = shown
            .iter()
            .fold(
                Segmented::new(part(&self.id, "kind")).small().trough(),
                |all, kind| all.child(KINDS[*kind]),
            )
            .selected_index(tab)
            .on_click({
                let (state, shown) = (state.clone(), shown.clone());
                move |at: &usize, _, cx| {
                    let kind = shown[*at];
                    state.update(cx, |state, cx| {
                        state.kind = kind;
                        cx.notify();
                    });
                }
            });
        let body = match shown[tab] {
            1 => self.gradient(&state, cx),
            2 => self.picture(cx),
            3 => self.pattern(&state, cx),
            _ => self.solid(cx),
        };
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
            .w(px(252.))
            .flex()
            .flex_col()
            .gap_2()
            .child(kinds)
            .child(body)
            .children(more)
    }
}

impl FillMenu {
    /// 纯色: a colour menu, with 无填充 where the thing may be clear.
    fn solid(&self, cx: &mut App) -> AnyElement {
        let menu = colour_menu(
            part(&self.id, "colour-menu"),
            self.label,
            &self.theme,
            self.fill.color(),
            cx,
        );
        let menu = match self.clear {
            Some(clear) => menu.none(clear),
            None => menu,
        };
        let (theme, on_change) = (self.theme, self.on_change.clone());
        menu.on_pick(move |colour, _, window, cx| {
            if let Some(colour) = colour {
                super::remember_colour(colour, cx);
            }
            let fill = match colour {
                Some(colour) => Fill::Solid(theme.picked(colour)),
                None => Fill::None,
            };
            hand(&on_change, fill, true, window, cx);
        })
        .into_any_element()
    }

    /// The gradient 渐变 starts from: the one there is, or else the first
    /// ready-made one, or the colour there is in 浅色变体.
    fn gradient_seen(&self) -> Gradient {
        match &self.fill {
            Fill::Gradient(gradient) => gradient.clone(),
            other => match self.presets.as_ref().and_then(|presets| presets.first()) {
                Some(first) => first.clone(),
                None => light_variation(base_colour(other), Some(90.0)),
            },
        }
    }

    /// 渐变: ready-made gradients, the direction, and the colour of each
    /// end.
    fn gradient(&self, state: &Entity<FillState>, cx: &mut App) -> AnyElement {
        let gradient = self.gradient_seen();
        // A ready-made one or a direction is ringed only when the fill is a
        // gradient already.
        let now = matches!(self.fill, Fill::Gradient(_)).then_some(&gradient);
        let look = cx.theme();
        let (border, primary, muted) = (look.border, look.primary, look.muted_foreground);
        let theme = self.theme;
        let tile = |id: ElementId, label: SharedString, preset: Gradient, cx: &mut App| {
            let chosen = now == Some(&preset);
            let picture = Previews::fill(&preset.clone().into(), &theme, (28.0, 20.0), cx);
            let on_change = self.on_change.clone();
            Button::new(id)
                .ghost()
                .xsmall()
                .p_0p5()
                .tooltip(label.clone())
                .accessibility_label(label)
                .selected(chosen)
                .border_1()
                .border_color(if chosen { primary } else { border })
                .children(picture.map(|picture| img(picture).w(px(28.)).h(px(20.))))
                .on_click(move |_, window, cx| {
                    hand(&on_change, preset.clone().into(), false, window, cx)
                })
        };
        let heading = |text: &'static str| div().text_xs().text_color(muted).child(text);
        let mut body = div().flex().flex_col().gap_2();
        match &self.presets {
            Some(presets) => {
                let tiles: Vec<_> = presets
                    .iter()
                    .enumerate()
                    .map(|(at, preset)| {
                        let label = SharedString::from(format!("预设渐变 {}", at + 1));
                        tile(
                            numbered(&self.id, "gradient-preset", at),
                            label,
                            preset.clone(),
                            cx,
                        )
                    })
                    .collect();
                body = body
                    .child(heading("预设渐变"))
                    .child(div().flex().flex_row().gap_1().children(tiles));
            }
            None => {
                let base = base_colour(&self.fill);
                for (name, label, make) in [
                    (
                        "light-variation",
                        "浅色变体",
                        light_variation as fn(Color, Option<f32>) -> Gradient,
                    ),
                    ("dark-variation", "深色变体", dark_variation),
                ] {
                    let tiles: Vec<_> = VARIATIONS
                        .into_iter()
                        .enumerate()
                        .map(|(at, (way, tip))| {
                            tile(
                                numbered(&self.id, name, at),
                                tip.into(),
                                make(base, way),
                                cx,
                            )
                        })
                        .collect();
                    body = body
                        .child(heading(label))
                        .child(div().grid().grid_cols(9).gap_0p5().children(tiles));
                }
            }
        }
        let directions: Vec<_> = DIRECTIONS
            .into_iter()
            .map(|(angle, icon, label)| {
                let turned = gradient.clone().along(angle);
                let chosen = now
                    .and_then(Gradient::angle)
                    .is_some_and(|now| (now - angle).abs() < 0.5);
                let on_change = self.on_change.clone();
                Button::new(part(&self.id, &format!("direction-{angle}")))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .tooltip(label)
                    .accessibility_label(label)
                    .selected(chosen)
                    .on_click(move |_, window, cx| {
                        hand(&on_change, turned.clone().into(), false, window, cx)
                    })
            })
            .collect();
        let end = state.read(cx).gradient_end;
        let ends = Segmented::new(part(&self.id, "gradient-end"))
            .small()
            .trough()
            .child("起始颜色")
            .child("结束颜色")
            .selected_index(usize::from(end))
            .on_click({
                let state = state.clone();
                move |chosen: &usize, _, cx| {
                    state.update(cx, |state, cx| {
                        state.gradient_end = *chosen == 1;
                        cx.notify();
                    })
                }
            });
        let stop = if end {
            gradient.stops.last()
        } else {
            gradient.stops.first()
        }
        .map(|stop| stop.color);
        let on_change = self.on_change.clone();
        let menu = colour_menu(
            part(&self.id, "gradient-colour"),
            if end { "结束颜色" } else { "起始颜色" },
            &theme,
            stop,
            cx,
        )
        .on_pick(move |colour, _, window, cx| {
            let Some(colour) = colour else {
                return;
            };
            super::remember_colour(colour, cx);
            let mut gradient = gradient.clone();
            let at = if end {
                gradient.stops.len().saturating_sub(1)
            } else {
                0
            };
            if let Some(stop) = gradient.stops.get_mut(at) {
                stop.color = theme.picked(colour);
            }
            hand(&on_change, gradient.into(), false, window, cx)
        });
        body.child(heading("方向"))
            .child(div().flex().flex_row().gap_0p5().children(directions))
            .child(ends)
            .child(menu)
            .into_any_element()
    }

    /// 图片: a picture from a file, stretched over the thing, or tiled.
    fn picture(&self, cx: &mut App) -> AnyElement {
        let Some((on_picture, what)) = self.pictures.clone() else {
            return div().into_any_element();
        };
        let tiled = match &self.fill {
            Fill::Picture(picture) => Some(matches!(picture.mode, PictureMode::Tile { .. })),
            _ => None,
        };
        let choose = Button::new(part(&self.id, "picture-choose"))
            .outline()
            .icon(IconName::ImagePlus)
            .label("选择图片…")
            .on_click(move |_, window, cx| choose_picture(on_picture.clone(), window, cx));
        let fill = self.fill.clone();
        let on_change = self.on_change.clone();
        let fit = Segmented::new(part(&self.id, "picture-fit"))
            .small()
            .joined()
            .child("拉伸")
            .child("平铺")
            .selected_index(usize::from(tiled.unwrap_or(false)))
            .disabled(tiled.is_none())
            .on_click(move |chosen: &usize, window, cx| {
                if let Fill::Picture(mut picture) = fill.clone() {
                    picture.mode = match *chosen {
                        1 => PictureMode::tiled(),
                        _ => PictureMode::default(),
                    };
                    hand(&on_change, picture.into(), false, window, cx);
                }
            });
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(choose)
            .child(fit)
            .child(div().text_xs().text_color(muted).child(format!(
                "拉伸铺满整个{what}；平铺按图片原来的大小从左上角排开。"
            )))
            .into_any_element()
    }

    /// 图案: PowerPoint's 48 patterns, and their 前景 and 背景 colours.
    fn pattern(&self, state: &Entity<FillState>, cx: &mut App) -> AnyElement {
        let now = match &self.fill {
            Fill::Pattern(pattern) => Some(*pattern),
            _ => None,
        };
        // A new pattern is in the colour there is, or the first accent where
        // there is none or a background's, on the theme's light.
        let ink = match (&self.fill, &self.presets) {
            (_, Some(_)) => Color::theme(ThemeSlot::Accent1),
            (fill, None) => base_colour(fill),
        };
        let (ink, paper) = now.map_or((ink, Color::theme(ThemeSlot::Background1)), |pattern| {
            (pattern.ink, pattern.paper)
        });
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        let theme = self.theme;
        let tiles: Vec<_> = patterns()
            .enumerate()
            .map(|(at, pattern)| {
                let fill = PatternFill {
                    pattern,
                    ink,
                    paper,
                };
                let chosen = now.is_some_and(|now| now.pattern == pattern);
                let picture = Previews::fill(&Fill::Pattern(fill), &theme, (24.0, 18.0), cx);
                let label = SharedString::from(pattern_name(pattern));
                let on_change = self.on_change.clone();
                Button::new(numbered(&self.id, "pattern", at))
                    .ghost()
                    .xsmall()
                    .p_0p5()
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .selected(chosen)
                    .border_1()
                    .border_color(if chosen { primary } else { border })
                    .children(picture.map(|picture| img(picture).w(px(24.)).h(px(18.))))
                    .on_click(move |_, window, cx| {
                        hand(&on_change, Fill::Pattern(fill), false, window, cx)
                    })
            })
            .collect();
        let side = state.read(cx).pattern_paper;
        let sides = Segmented::new(part(&self.id, "pattern-side"))
            .small()
            .trough()
            .child("前景")
            .child("背景")
            .selected_index(usize::from(side))
            .on_click({
                let state = state.clone();
                move |chosen: &usize, _, cx| {
                    state.update(cx, |state, cx| {
                        state.pattern_paper = *chosen == 1;
                        cx.notify();
                    })
                }
            });
        let on_change = self.on_change.clone();
        let menu = colour_menu(
            part(&self.id, "pattern-colour"),
            if side { "背景颜色" } else { "前景颜色" },
            &theme,
            Some(if side { paper } else { ink }),
            cx,
        )
        .on_pick(move |colour, _, window, cx| {
            let Some(colour) = colour else {
                return;
            };
            super::remember_colour(colour, cx);
            let picked = theme.picked(colour);
            let mut fill = now.unwrap_or(PatternFill {
                pattern: Pattern::Percent50,
                ink,
                paper,
            });
            if side {
                fill.paper = picked;
            } else {
                fill.ink = picked;
            }
            hand(&on_change, Fill::Pattern(fill), false, window, cx)
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().grid().grid_cols(8).gap_0p5().children(tiles))
            .child(sides)
            .child(menu)
            .into_any_element()
    }
}

/// 选择图片…: asks for a picture file and hands what it reads on.
pub(super) fn choose_picture(on_picture: OnPicture, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("选择".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_spawn(async move { std::fs::read(&path) })
                .await
                .map_err(|error| error.to_string());
            let _ = cx.update(|window, cx| on_picture(read, window, cx));
        })
        .detach();
}

/// What PowerPoint calls a pattern.
pub(crate) fn pattern_name(pattern: Pattern) -> &'static str {
    use Pattern::*;
    match pattern {
        Percent5 => "5%",
        Percent10 => "10%",
        Percent20 => "20%",
        Percent25 => "25%",
        Percent30 => "30%",
        Percent40 => "40%",
        Percent50 => "50%",
        Percent60 => "60%",
        Percent70 => "70%",
        Percent75 => "75%",
        Percent80 => "80%",
        Percent90 => "90%",
        LightDownDiagonal => "浅色下对角线",
        LightUpDiagonal => "浅色上对角线",
        DarkDownDiagonal => "深色下对角线",
        DarkUpDiagonal => "深色上对角线",
        WideDownDiagonal => "宽下对角线",
        WideUpDiagonal => "宽上对角线",
        LightVertical => "浅色竖线",
        LightHorizontal => "浅色横线",
        NarrowVertical => "窄竖线",
        NarrowHorizontal => "窄横线",
        DarkVertical => "深色竖线",
        DarkHorizontal => "深色横线",
        DashedDownDiagonal => "下对角虚线",
        DashedUpDiagonal => "上对角虚线",
        DashedHorizontal => "横虚线",
        DashedVertical => "竖虚线",
        SmallConfetti => "小纸屑",
        LargeConfetti => "大纸屑",
        ZigZag => "之字形",
        Wave => "波浪线",
        DiagonalBrick => "对角砖形",
        HorizontalBrick => "横向砖形",
        Weave => "编织物",
        Plaid => "苏格兰方格呢",
        Divot => "草皮",
        DottedGrid => "点式网格",
        DottedDiamond => "点式菱形",
        Shingle => "瓦形",
        Trellis => "棚架",
        Sphere => "球体",
        SmallGrid => "小网格",
        LargeGrid => "大网格",
        SmallCheck => "小棋盘",
        LargeCheck => "大棋盘",
        OutlinedDiamond => "轮廓式菱形",
        SolidDiamond => "实心菱形",
        Horizontal => "横线",
        Vertical => "竖线",
        DownDiagonal => "下对角线",
        UpDiagonal => "上对角线",
        Cross => "十字",
        DiagonalCross => "对角十字",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Color, Pattern, ThemeSlot, dark_variation, light_variation, pattern_name, patterns,
    };

    #[test]
    fn the_gallery_has_powerpoints_48_patterns() {
        assert_eq!(patterns().count(), 48);
        let names: std::collections::HashSet<_> =
            Pattern::ALL.iter().map(|p| pattern_name(*p)).collect();
        assert_eq!(names.len(), Pattern::ALL.len());
    }

    #[test]
    fn variations_keep_the_themes_colour() {
        let accent = Color::theme(ThemeSlot::Accent2);
        for gradient in [
            light_variation(accent, Some(90.0)),
            dark_variation(accent, None),
        ] {
            for stop in &gradient.stops {
                assert_eq!(
                    stop.color.theme_color().map(|c| c.slot),
                    Some(ThemeSlot::Accent2)
                );
            }
        }
        let light = light_variation(accent, Some(0.0));
        let lum = |c: Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
        assert!(lum(light.stops[0].color) > lum(light.stops[1].color));
        assert!(lum(light.stops[1].color) > lum(accent));
        let dark = dark_variation(accent, Some(0.0));
        assert!(lum(dark.stops[1].color) < lum(accent));
    }
}
