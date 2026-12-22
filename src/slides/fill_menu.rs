//! The fill menu that shapes, table cells and slides' backgrounds share,
//! as PowerPoint's 填充 is one for all of them: 纯色, 渐变, 图片 and 图案.
//! 形状格式's 形状填充 and 设计's 设置背景格式 both show it, and so does
//! the 设置形状格式 pane.
//!
//! Every colour it picks from the theme's is kept as the theme's, so a
//! fill changes with the theme. Its galleries are drawn as the slide draws
//! shapes, so each shows exactly what picking it gives.

use super::PresentationWindow;
use super::ribbon::{colour_menu, theme_color};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_editor::style_preview;
use kernova_slides::{
    Color, Fill, Gradient, GradientShape, Insets, Pattern, PatternFill, PictureMode, Stop, Theme,
    ThemeColor, ThemeSlot, picture_fill,
};
use neo_look::Hex;
use neo_ui::{Button, ColourMenu, Segmented};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// What a fill menu fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FillTarget {
    /// The selected shapes, or in a table the cell edited or else all its
    /// cells.
    Shapes,
    /// The chosen slides' backgrounds.
    Background,
}

/// The kinds of fill, as the menu's tabs name them.
pub(super) const KINDS: [&str; 4] = ["纯色", "渐变", "图片", "图案"];

/// The tab that shows a fill.
pub(super) fn kind_of(fill: &Fill) -> usize {
    match fill {
        Fill::None | Fill::Solid(_) => 0,
        Fill::Gradient(_) => 1,
        Fill::Picture(_) => 2,
        Fill::Pattern(_) => 3,
    }
}

/// One fill menu's state: whether it is open, the tab it shows, which end
/// of a gradient and which colour of a pattern its colour menu is for, and
/// the colours used lately.
#[derive(Default)]
pub(super) struct FillMenu {
    pub(super) open: bool,
    pub(super) kind: usize,
    pub(super) gradient_end: bool,
    pub(super) pattern_paper: bool,
    pub(super) recent: Vec<Hex>,
}

/// The ids of a menu's parts, so that each target's are its own.
struct Ids {
    panel: &'static str,
    kinds: &'static str,
    colours: &'static str,
    preset: &'static str,
    light: &'static str,
    dark: &'static str,
    direction: &'static str,
    ends: &'static str,
    gradient_colour: &'static str,
    picture_choose: &'static str,
    picture_fit: &'static str,
    pattern: &'static str,
    pattern_side: &'static str,
    pattern_colour: &'static str,
}

const SHAPE_IDS: Ids = Ids {
    panel: "shape-fill-panel",
    kinds: "shape-fill-kind",
    colours: "shape-fill-menu",
    preset: "shape-fill-gradient-preset",
    light: "shape-fill-light-variation",
    dark: "shape-fill-dark-variation",
    direction: "shape-fill-direction",
    ends: "shape-fill-gradient-end",
    gradient_colour: "shape-fill-gradient-colour",
    picture_choose: "shape-fill-picture-choose",
    picture_fit: "shape-fill-picture-fit",
    pattern: "shape-fill-pattern",
    pattern_side: "shape-fill-pattern-side",
    pattern_colour: "shape-fill-pattern-colour",
};

const BACKGROUND_IDS: Ids = Ids {
    panel: "background-panel",
    kinds: "background-kind",
    colours: "background-colour-menu",
    preset: "background-gradient-preset",
    light: "background-light-variation",
    dark: "background-dark-variation",
    direction: "background-direction",
    ends: "background-gradient-end",
    gradient_colour: "background-gradient-colour",
    picture_choose: "background-picture-choose",
    picture_fit: "background-picture-fit",
    pattern: "background-pattern",
    pattern_side: "background-pattern-side",
    pattern_colour: "background-pattern-colour",
};

impl FillTarget {
    fn ids(self) -> &'static Ids {
        match self {
            FillTarget::Shapes => &SHAPE_IDS,
            FillTarget::Background => &BACKGROUND_IDS,
        }
    }
}

/// The directions 渐变 offers: the angle, as DrawingML's runs from left to
/// right clockwise, its arrow and its name.
pub(super) const DIRECTIONS: [(f32, IconName, &str); 8] = [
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
fn patterns() -> impl Iterator<Item = Pattern> {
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

/// What the galleries' pictures are drawn with: two dots to the point, so
/// that they are sharp on any screen.
const PREVIEW_SCALE: f32 = 2.0;

/// The galleries' pictures, kept while they look the same.
#[derive(Default)]
pub(super) struct Previews {
    kept: RefCell<HashMap<u64, Arc<RenderImage>>>,
}

impl Previews {
    /// The picture for `look`, made by `make` the first time.
    pub(super) fn get(
        &self,
        look: &impl std::fmt::Debug,
        make: impl FnOnce() -> Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        let key = style_preview::look_key(look);
        if let Some(image) = self.kept.borrow().get(&key) {
            return Some(image.clone());
        }
        let image = make()?;
        let mut kept = self.kept.borrow_mut();
        // A theme or a colour changed: what was kept is for the old one.
        if kept.len() > 400 {
            kept.clear();
        }
        kept.insert(key, image.clone());
        Some(image)
    }

    /// A square of `fill`, `size` points large.
    pub(super) fn fill(
        &self,
        fill: &Fill,
        theme: &Theme,
        size: (f32, f32),
    ) -> Option<Arc<RenderImage>> {
        let palette = theme.palette();
        self.get(&("fill", fill, &palette, size), || {
            style_preview::fill_image(fill, &palette, size, PREVIEW_SCALE)
        })
    }
}

/// The colour a gradient's variations are made from: the fill's own, or
/// its first; the theme's first accent where it has none.
fn base_colour(fill: &Fill) -> Color {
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
pub(super) fn light_variation(color: Color, way: Option<f32>) -> Gradient {
    running(color.lit(0.4, 0.6), color.lit(0.8, 0.2), way)
}

/// PowerPoint's 深色变体 of a colour: from the colour to darker.
pub(super) fn dark_variation(color: Color, way: Option<f32>) -> Gradient {
    running(color, color.lit(0.6, 0.0), way)
}

/// The gradients a slide's background is offered ready-made, each between
/// two near shades of one colour so that text stays readable on all of it:
/// in a light theme, light tints of the first four accents and the two
/// light colours, under its dark text; in a dark theme, the two dark
/// colours and deep shades of the first accents, under its light text.
///
/// Their colours are the theme's, so they change with it.
pub(super) fn background_presets(theme: &Theme) -> Vec<Gradient> {
    let themed = |color: ThemeColor| Color::theme(color).resolved(&theme.palette());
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

impl PresentationWindow {
    pub(super) fn fill_menu(&self, target: FillTarget) -> &FillMenu {
        match target {
            FillTarget::Shapes => &self.home.shape.fill,
            FillTarget::Background => &self.home.background,
        }
    }

    pub(super) fn fill_menu_mut(&mut self, target: FillTarget) -> &mut FillMenu {
        match target {
            FillTarget::Shapes => &mut self.home.shape.fill,
            FillTarget::Background => &mut self.home.background,
        }
    }

    /// The fill the menu shows: the selected shape's or cell's, or the
    /// slide shown's background.
    pub(super) fn fill_seen(&self, target: FillTarget) -> Fill {
        match target {
            FillTarget::Shapes => self.shape_fill_seen(),
            FillTarget::Background => self.background_seen(),
        }
    }

    /// Fills the target with `fill`, in one step to undo.
    pub(super) fn set_fill_of(
        &mut self,
        target: FillTarget,
        fill: Fill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            FillTarget::Shapes => self.fill_shapes(fill, window, cx),
            FillTarget::Background => {
                let chosen = self.chosen_slides(cx);
                self.set_backgrounds(chosen, Some(fill), window, cx);
            }
        }
    }

    /// Opens a menu on the tab that shows what it fills now.
    pub(super) fn open_fill_menu(&mut self, target: FillTarget, open: bool) {
        let kind = kind_of(&self.fill_seen(target));
        let menu = self.fill_menu_mut(target);
        menu.open = open;
        if open {
            menu.kind = kind;
        }
    }

    /// The menu: its tabs and what the one chosen offers.
    pub(super) fn fill_panel(&self, target: FillTarget, cx: &mut Context<Self>) -> AnyElement {
        let ids = target.ids();
        let kind = self.fill_menu(target).kind;
        let kinds = KINDS
            .into_iter()
            .fold(Segmented::new(ids.kinds).small(), |kinds, name| {
                kinds.child(name)
            })
            .selected_index(kind)
            .on_click(cx.listener(move |this, chosen: &usize, _, cx| {
                this.fill_menu_mut(target).kind = *chosen;
                cx.notify();
            }));
        let body = match kind {
            1 => self.gradient_body(target, cx),
            2 => self.picture_body(target, cx),
            3 => self.pattern_body(target, cx),
            _ => self.solid_body(target, cx),
        };
        div()
            .id(ids.panel)
            .w(px(252.))
            .flex()
            .flex_col()
            .gap_2()
            .child(kinds)
            .child(body)
            .into_any_element()
    }

    /// 纯色: a colour menu, and for shapes 无填充.
    fn solid_body(&self, target: FillTarget, cx: &mut Context<Self>) -> AnyElement {
        let ids = target.ids();
        let shown = cx.entity().downgrade();
        let now = self.fill_seen(target).color();
        let (label, none) = match target {
            FillTarget::Shapes => ("形状填充", Some("无填充")),
            FillTarget::Background => ("背景颜色", None),
        };
        let menu = colour_menu(
            ids.colours,
            label,
            self.presentation.theme(),
            now,
            &self.fill_menu(target).recent,
        );
        let menu = match none {
            Some(none) => menu.none(none),
            None => menu,
        };
        menu.on_pick(move |colour, _, window, cx| {
            let _ = shown.update(cx, |this, cx| this.pick_solid(target, colour, window, cx));
        })
        .into_any_element()
    }

    fn pick_solid(
        &mut self,
        target: FillTarget,
        colour: Option<Hex>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = self.fill_menu_mut(target);
        menu.open = false;
        if let Some(colour) = colour {
            ColourMenu::remember(&mut menu.recent, colour);
        }
        let theme = self.presentation.theme();
        let fill = match colour {
            Some(colour) => Fill::Solid(theme_color(theme, colour)),
            None => Fill::None,
        };
        self.set_fill_of(target, fill, window, cx);
    }

    /// The gradient 渐变 starts from: the one there is, or one of the
    /// colour there is.
    pub(super) fn gradient_seen(&self, target: FillTarget) -> Gradient {
        let fill = self.fill_seen(target);
        match fill {
            Fill::Gradient(gradient) => gradient,
            other => match target {
                FillTarget::Shapes => light_variation(base_colour(&other), Some(90.0)),
                FillTarget::Background => {
                    let theme = self.presentation.theme();
                    let palette = theme.palette();
                    Gradient::linear(
                        other
                            .color()
                            .unwrap_or(Color::theme(ThemeSlot::Background1).resolved(&palette)),
                        Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.6))
                            .resolved(&palette),
                        90.0,
                    )
                }
            },
        }
    }

    /// 渐变: ready-made gradients (a background's presets, or a shape's
    /// 浅色变体 and 深色变体 of its colour), the direction, and the colour
    /// of each end.
    fn gradient_body(&self, target: FillTarget, cx: &mut Context<Self>) -> AnyElement {
        let ids = target.ids();
        let gradient = self.gradient_seen(target);
        // A ready-made one or a direction is ringed only when the fill is
        // a gradient already.
        let shown = matches!(self.fill_seen(target), Fill::Gradient(_)).then_some(&gradient);
        let theme = self.presentation.theme();
        let look = cx.theme();
        let (border, primary, muted) = (look.border, look.primary, look.muted_foreground);
        let tile =
            |id: ElementId, label: SharedString, preset: Gradient, cx: &mut Context<Self>| {
                let chosen = shown == Some(&preset);
                let picture = self
                    .home
                    .previews
                    .fill(&preset.clone().into(), theme, (28.0, 20.0));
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_fill_of(target, preset.clone().into(), window, cx)
                    }))
            };
        let heading = |text: &'static str| div().text_xs().text_color(muted).child(text);
        let mut body = div().flex().flex_col().gap_2();
        match target {
            FillTarget::Background => {
                let presets: Vec<_> = background_presets(theme)
                    .into_iter()
                    .enumerate()
                    .map(|(at, preset)| {
                        let label = SharedString::from(format!("预设渐变 {}", at + 1));
                        tile((ids.preset, at).into(), label, preset, cx)
                    })
                    .collect();
                body = body
                    .child(heading("预设渐变"))
                    .child(div().flex().flex_row().gap_1().children(presets));
            }
            FillTarget::Shapes => {
                let base = base_colour(&self.fill_seen(target));
                for (id, name, make) in [
                    (
                        ids.light,
                        "浅色变体",
                        light_variation as fn(Color, Option<f32>) -> Gradient,
                    ),
                    (ids.dark, "深色变体", dark_variation),
                ] {
                    let tiles: Vec<_> = VARIATIONS
                        .into_iter()
                        .enumerate()
                        .map(|(at, (way, label))| {
                            tile((id, at).into(), label.into(), make(base, way), cx)
                        })
                        .collect();
                    body = body
                        .child(heading(name))
                        .child(div().grid().grid_cols(9).gap_0p5().children(tiles));
                }
            }
        }
        let directions = DIRECTIONS.into_iter().map(|(angle, icon, label)| {
            let turned = gradient.clone().along(angle);
            let chosen = shown
                .and_then(Gradient::angle)
                .is_some_and(|now| (now - angle).abs() < 0.5);
            Button::new(SharedString::from(format!("{}-{angle}", ids.direction)))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .selected(chosen)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_fill_of(target, turned.clone().into(), window, cx)
                }))
        });
        let end = self.fill_menu(target).gradient_end;
        let ends = Segmented::new(ids.ends)
            .small()
            .child("起始颜色")
            .child("结束颜色")
            .selected_index(usize::from(end))
            .on_click(cx.listener(move |this, chosen: &usize, _, cx| {
                this.fill_menu_mut(target).gradient_end = *chosen == 1;
                cx.notify();
            }));
        let stop = if end {
            gradient.stops.last()
        } else {
            gradient.stops.first()
        }
        .map(|stop| stop.color);
        let shown = cx.entity().downgrade();
        let menu = colour_menu(
            ids.gradient_colour,
            if end { "结束颜色" } else { "起始颜色" },
            theme,
            stop,
            &self.fill_menu(target).recent,
        )
        .on_pick(move |colour, _, window, cx| {
            let Some(colour) = colour else {
                return;
            };
            let _ = shown.update(cx, |this, cx| {
                ColourMenu::remember(&mut this.fill_menu_mut(target).recent, colour);
                let mut gradient = this.gradient_seen(target);
                let at = if this.fill_menu(target).gradient_end {
                    gradient.stops.len().saturating_sub(1)
                } else {
                    0
                };
                if let Some(stop) = gradient.stops.get_mut(at) {
                    stop.color = theme_color(this.presentation.theme(), colour);
                }
                this.set_fill_of(target, gradient.into(), window, cx)
            });
        });
        body.child(heading("方向"))
            .child(div().flex().flex_row().gap_0p5().children(directions))
            .child(ends)
            .child(menu)
            .into_any_element()
    }

    /// 图片: a picture from a file, stretched over the shape or slide, or
    /// tiled.
    fn picture_body(&self, target: FillTarget, cx: &mut Context<Self>) -> AnyElement {
        let ids = target.ids();
        let tiled = match self.fill_seen(target) {
            Fill::Picture(picture) => Some(matches!(picture.mode, PictureMode::Tile { .. })),
            _ => None,
        };
        let choose =
            Button::new(ids.picture_choose)
                .outline()
                .icon(IconName::ImagePlus)
                .label("选择图片…")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_fill_picture(target, window, cx)
                }));
        let fit = Segmented::new(ids.picture_fit)
            .small()
            .child("拉伸")
            .child("平铺")
            .selected_index(usize::from(tiled.unwrap_or(false)))
            .disabled(tiled.is_none())
            .on_click(cx.listener(move |this, chosen: &usize, window, cx| {
                if let Fill::Picture(mut picture) = this.fill_seen(target) {
                    picture.mode = match *chosen {
                        1 => PictureMode::tiled(),
                        _ => PictureMode::default(),
                    };
                    this.set_fill_of(target, picture.into(), window, cx);
                }
            }));
        let muted = cx.theme().muted_foreground;
        let what = match target {
            FillTarget::Shapes => "拉伸铺满整个形状；平铺按图片原来的大小从左上角排开。",
            FillTarget::Background => "拉伸铺满整张幻灯片；平铺按图片原来的大小从左上角排开。",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(choose)
            .child(fit)
            .child(div().text_xs().text_color(muted).child(what))
            .into_any_element()
    }

    /// 选择图片…: a picture file to fill the target with.
    fn choose_fill_picture(
        &mut self,
        target: FillTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fill_menu_mut(target).open = false;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_spawn(async move { std::fs::read(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok(bytes) => this.fill_with_picture(target, bytes, window, cx),
                Err(error) => this.notify(
                    neo_ui::Toast::error(error.to_string()).title("无法打开图片"),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Fills the target with a picture, stretched over it.
    pub(super) fn fill_with_picture(
        &mut self,
        target: FillTarget,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = kernova_slides::ImageData::from_bytes(bytes) else {
            let title = match target {
                FillTarget::Shapes => "无法填充图片",
                FillTarget::Background => "无法设置背景",
            };
            self.notify(
                neo_ui::Toast::error(
                    "这个文件不是能识别的图片（PNG、JPEG、GIF、BMP、TIFF 或 WebP）。",
                )
                .title(title),
                window,
                cx,
            );
            return;
        };
        match target {
            FillTarget::Background => {
                let chosen = self.chosen_slides(cx);
                self.try_edit(window, cx, move |tx| {
                    let image = tx.add_image(data)?;
                    let background = Fill::from(picture_fill(image));
                    for slide in chosen {
                        tx.set_background(slide, Some(background.clone()))?;
                    }
                    Ok(())
                });
            }
            FillTarget::Shapes => {
                let filled = self.shapes_to_fill(cx);
                if filled.is_empty() {
                    return;
                }
                self.try_edit(window, cx, move |tx| {
                    let image = tx.add_image(data)?;
                    let fill = Fill::from(picture_fill(image));
                    Self::fill_each(tx, &filled, &fill)
                });
            }
        }
    }

    /// 图案: PowerPoint's 48 patterns, and their 前景 and 背景 colours.
    fn pattern_body(&self, target: FillTarget, cx: &mut Context<Self>) -> AnyElement {
        let ids = target.ids();
        let theme = self.presentation.theme();
        let now = match self.fill_seen(target) {
            Fill::Pattern(pattern) => Some(pattern),
            _ => None,
        };
        // A shape's new pattern is in the colour it has, a background's in
        // the first accent, on the theme's light.
        let ink = match target {
            FillTarget::Shapes => base_colour(&self.fill_seen(target)),
            FillTarget::Background => Color::theme(ThemeSlot::Accent1),
        };
        let (ink, paper) = now.map_or((ink, Color::theme(ThemeSlot::Background1)), |pattern| {
            (pattern.ink, pattern.paper)
        });
        let look = cx.theme();
        let (border, primary) = (look.border, look.primary);
        let tiles: Vec<_> = patterns()
            .enumerate()
            .map(|(at, pattern)| {
                let fill = PatternFill {
                    pattern,
                    ink,
                    paper,
                };
                let chosen = now.is_some_and(|now| now.pattern == pattern);
                let picture = self
                    .home
                    .previews
                    .fill(&Fill::Pattern(fill), theme, (24.0, 18.0));
                let label = SharedString::from(pattern_name(pattern));
                Button::new((ids.pattern, at))
                    .ghost()
                    .xsmall()
                    .p_0p5()
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .selected(chosen)
                    .border_1()
                    .border_color(if chosen { primary } else { border })
                    .children(picture.map(|picture| img(picture).w(px(24.)).h(px(18.))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_fill_of(target, Fill::Pattern(fill), window, cx)
                    }))
            })
            .collect();
        let side = self.fill_menu(target).pattern_paper;
        let sides = Segmented::new(ids.pattern_side)
            .small()
            .child("前景")
            .child("背景")
            .selected_index(usize::from(side))
            .on_click(cx.listener(move |this, chosen: &usize, _, cx| {
                this.fill_menu_mut(target).pattern_paper = *chosen == 1;
                cx.notify();
            }));
        let shown = cx.entity().downgrade();
        let menu = colour_menu(
            ids.pattern_colour,
            if side { "背景颜色" } else { "前景颜色" },
            theme,
            Some(if side { paper } else { ink }),
            &self.fill_menu(target).recent,
        )
        .on_pick(move |colour, _, window, cx| {
            let Some(colour) = colour else {
                return;
            };
            let _ = shown.update(cx, |this, cx| {
                ColourMenu::remember(&mut this.fill_menu_mut(target).recent, colour);
                let picked = theme_color(this.presentation.theme(), colour);
                let mut fill = match this.fill_seen(target) {
                    Fill::Pattern(pattern) => pattern,
                    _ => PatternFill {
                        pattern: Pattern::Percent50,
                        ink,
                        paper,
                    },
                };
                if this.fill_menu(target).pattern_paper {
                    fill.paper = picked;
                } else {
                    fill.ink = picked;
                }
                this.set_fill_of(target, Fill::Pattern(fill), window, cx)
            });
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

/// What PowerPoint calls a pattern.
pub(super) fn pattern_name(pattern: Pattern) -> &'static str {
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
