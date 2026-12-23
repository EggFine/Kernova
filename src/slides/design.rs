//! PowerPoint's 设计 tab, as far as Kernova's slides go: 主题 and 变体 (in
//! `themes`), and 自定义's 幻灯片大小 (标准 4:3, 宽屏 16:9 or a size of
//! one's own, with the content scaled to the new size; when it would have
//! to shrink, 确保适合 or 最大化 is asked first) and 设置背景格式 (a colour,
//! a gradient or a picture for the chosen slides, 全部应用 and 重置背景).

use super::PresentationWindow;
use crate::looks::{Change, FillMenu, page_presets};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_slides::{
    Fill, Frame, MAX_FONT_SIZE, MAX_SLIDE_SIDE, MIN_FONT_SIZE, MIN_SLIDE_SIDE, RunFormat, Shape,
    ShapeId, ShapeKind, SlideId, SlideSize, Spacing, TextBody, picture_fill,
};
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{
    Button, Dialog, DialogFooter, DropdownMenu as _, Input, MenuItem, Popover, Segmented, Select,
    SelectOption, field, fields,
};
use std::rc::Rc;

/// EMU in a centimetre.
const EMU_PER_CM: f64 = 360_000.0;

/// The sizes the 幻灯片大小 dialog offers, as PowerPoint names them.
pub(super) const PRESETS: [(&str, SlideSize); 4] = [
    ("宽屏", SlideSize::WIDESCREEN),
    ("全屏显示 (4:3)", SlideSize::STANDARD),
    (
        "全屏显示 (16:9)",
        SlideSize {
            width: 9_144_000,
            height: 5_143_500,
        },
    ),
    (
        "全屏显示 (16:10)",
        SlideSize {
            width: 9_144_000,
            height: 5_715_000,
        },
    ),
];

/// A length in centimetres as the dialog writes it: at most two decimals,
/// without trailing zeros.
pub(super) fn cm_text(emu: i64) -> String {
    let text = format!("{:.2}", emu as f64 / EMU_PER_CM);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A length typed in centimetres, with or without its unit.
pub(super) fn parse_cm(text: &str) -> Option<i64> {
    let number = text
        .trim()
        .trim_end_matches("厘米")
        .trim_end_matches("cm")
        .trim();
    let value: f64 = number.parse().ok()?;
    value
        .is_finite()
        .then(|| (value * EMU_PER_CM).round() as i64)
}

/// How content goes into a slide of another shape, as PowerPoint asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    /// 确保适合: scaled so all of it fits, centred.
    Ensure,
    /// 最大化: scaled so it fills the slide, centred; some may be off it.
    Maximize,
}

/// Whether going from `old` to `new` needs 确保适合 or 最大化 asked: the
/// slide changes its shape and the content would have to shrink to fit.
/// Growing, or keeping the shape, has one answer.
pub(super) fn needs_asking(old: SlideSize, new: SlideSize) -> bool {
    let sx = new.width as f64 / old.width as f64;
    let sy = new.height as f64 / old.height as f64;
    (sx / sy - 1.0).abs() > 1e-4 && sx.min(sy) < 1.0
}

/// How the content is scaled and moved when the slide goes from one size
/// to another: the same scale both ways, so nothing is stretched, and
/// centred on the new slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rescale {
    pub(super) scale: f64,
    dx: f64,
    dy: f64,
}

impl Rescale {
    pub(super) fn new(old: SlideSize, new: SlideSize, fit: Fit) -> Self {
        let sx = new.width as f64 / old.width as f64;
        let sy = new.height as f64 / old.height as f64;
        let scale = match fit {
            Fit::Ensure => sx.min(sy),
            Fit::Maximize => sx.max(sy),
        };
        Rescale {
            scale,
            dx: (new.width as f64 - old.width as f64 * scale) / 2.0,
            dy: (new.height as f64 - old.height as f64 * scale) / 2.0,
        }
    }

    fn length(&self, value: i64) -> i64 {
        (value as f64 * self.scale).round() as i64
    }

    pub(super) fn frame(&self, frame: Frame) -> Frame {
        Frame {
            x: (frame.x as f64 * self.scale + self.dx).round() as i64,
            y: (frame.y as f64 * self.scale + self.dy).round() as i64,
            width: self.length(frame.width),
            height: self.length(frame.height),
            ..frame
        }
    }

    /// Scales `shape`: its frame, a table's columns and rows, and its text,
    /// whose runs that leave their size to the master get the size they
    /// showed (`inherited`, by level) scaled.
    pub(super) fn shape(&self, shape: &mut Shape, inherited: &dyn Fn(u8) -> f32) {
        shape.frame = self.frame(shape.frame);
        let unscaled = (self.scale - 1.0).abs() < 1e-9;
        match &mut shape.kind {
            ShapeKind::Geometry(geometry) if !unscaled => self.text(&mut geometry.text, inherited),
            ShapeKind::Table(table) => {
                for column in &mut table.columns {
                    *column = self.length(*column).max(1);
                }
                for row in &mut table.rows {
                    row.height = self.length(row.height).max(1);
                    if !unscaled {
                        for cell in &mut row.cells {
                            self.text(&mut cell.text, inherited);
                        }
                    }
                }
                // The frame is what the columns and rows add up to.
                shape.frame.width = table.columns.iter().sum();
                shape.frame.height = table.rows.iter().map(|row| row.height).sum();
            }
            ShapeKind::Geometry(_) | ShapeKind::Picture(_) => {}
        }
    }

    fn text(&self, text: &mut TextBody, inherited: &dyn Fn(u8) -> f32) {
        let scale = self.scale as f32;
        let points = |spacing: &mut Option<Spacing>| {
            if let Some(Spacing::Points(value)) = spacing {
                *value = (*value * scale * 10.0).round() / 10.0;
            }
        };
        for paragraph in &mut text.paragraphs {
            let level = paragraph.level;
            for run in &mut paragraph.runs {
                let size = run.format.size.unwrap_or_else(|| inherited(level));
                let scaled = (size * scale * 10.0).round() / 10.0;
                run.format.size = Some(scaled.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE));
            }
            points(&mut paragraph.line_spacing);
            points(&mut paragraph.space_before);
            points(&mut paragraph.space_after);
        }
    }
}

impl PresentationWindow {
    /// 设计's groups: 主题, 变体 and 自定义.
    pub(super) fn design_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let mut groups = self.theme_groups(cx);
        groups.push(
            RibbonGroup::new("design-customize", "自定义")
                .icon(IconName::Proportions)
                .fold_order(1)
                .child(self.slide_size_button(cx))
                .child(self.background_button(cx))
                .child(
                    ribbon_rows()
                        .child(ribbon_row().child(self.apply_all_button(cx)))
                        .child(ribbon_row().child(self.reset_background_button(cx))),
                ),
        );
        groups
    }

    /// 幻灯片大小: 标准 and 宽屏, with the one in use checked, and
    /// 自定义幻灯片大小….
    fn slide_size_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let size = self.presentation.slide_size();
        let shown = cx.entity().downgrade();
        RibbonButton::new("slide-size", IconName::Proportions, "幻灯片大小")
            .caret()
            .tooltip("幻灯片大小：标准 4:3、宽屏 16:9 或自定义")
            .dropdown_menu(move |menu, _, _| {
                let pick = |preset: SlideSize| {
                    let shown = shown.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ =
                            shown.update(cx, |this, cx| this.choose_slide_size(preset, window, cx));
                    }
                };
                let custom = shown.clone();
                let described = |size: SlideSize| {
                    format!("{} × {} 厘米", cm_text(size.width), cm_text(size.height))
                };
                menu.item(
                    MenuItem::new("标准 (4:3)")
                        .description(described(SlideSize::STANDARD))
                        .checked(size == SlideSize::STANDARD)
                        .on_click(pick(SlideSize::STANDARD)),
                )
                .item(
                    MenuItem::new("宽屏 (16:9)")
                        .description(described(SlideSize::WIDESCREEN))
                        .checked(size == SlideSize::WIDESCREEN)
                        .on_click(pick(SlideSize::WIDESCREEN)),
                )
                .separator()
                .item(
                    MenuItem::new("自定义幻灯片大小…").on_click(move |_, window, cx| {
                        let _ = custom.update(cx, |this, cx| this.slide_size_dialog(window, cx));
                    }),
                )
            })
    }

    /// Goes to `size`: at once when the content has one way to fit,
    /// otherwise after asking 确保适合 or 最大化.
    pub(super) fn choose_slide_size(
        &mut self,
        size: SlideSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.presentation.slide_size();
        if size == old || !size.is_valid() {
            return;
        }
        let content = self
            .presentation
            .slides()
            .iter()
            .any(|slide| !slide.shapes.is_empty());
        if !content || !needs_asking(old, size) {
            self.resize_slides(size, Fit::Ensure, window, cx);
            return;
        }
        let shown = cx.entity().downgrade();
        neo_ui::Question::new("内容要怎样放进新的幻灯片大小？")
            .detail("确保适合：内容按比例缩小，整个留在幻灯片上。")
            .detail("最大化：内容保持大小，可能有一部分超出幻灯片。")
            .primary("确保适合")
            .answer("最大化")
            .answer("取消")
            .escape(2)
            .w(px(420.))
            .ask(window, cx, move |answer, window, cx| {
                let fit = match answer {
                    0 => Some(Fit::Ensure),
                    1 => Some(Fit::Maximize),
                    _ => None,
                };
                let _ = shown.update(cx, |this, cx| {
                    if let Some(fit) = fit {
                        this.resize_slides(size, fit, window, cx);
                    }
                    // Back on the slide, so that its keys, F5 among them,
                    // work at once.
                    window.focus(&this.focus, cx);
                });
            });
    }

    /// Sets the slide size and scales every slide's shapes to it, in one
    /// step to undo.
    pub(super) fn resize_slides(
        &mut self,
        size: SlideSize,
        fit: Fit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let presentation = self.presentation.clone();
        let rescale = Rescale::new(presentation.slide_size(), size, fit);
        let changed: Vec<(ShapeId, Shape)> = presentation
            .slides()
            .iter()
            .enumerate()
            .flat_map(|(index, slide)| {
                let presentation = &presentation;
                slide.shapes.iter().filter_map(move |shape| {
                    let inherited = |level: u8| {
                        kernova_editor::slide_view::shape_defaults(
                            presentation,
                            index,
                            shape.id,
                            level,
                            &RunFormat::default(),
                        )
                        .map_or(18.0, |(style, _, _)| style.size)
                    };
                    let mut scaled = shape.clone();
                    rescale.shape(&mut scaled, &inherited);
                    (scaled != *shape).then_some((shape.id, scaled))
                })
            })
            .collect();
        self.try_edit(window, cx, move |tx| {
            tx.set_slide_size(size)?;
            for (id, shape) in changed {
                tx.update_shape(id, move |each| *each = shape)?;
            }
            Ok(())
        });
    }

    /// 自定义幻灯片大小…: a size from PowerPoint's list, or its width and
    /// height in centimetres, and which way the slide is turned.
    pub(super) fn slide_size_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.presentation.slide_size();
        let width = cx.new(|cx| InputState::new(window, cx).default_value(cm_text(size.width)));
        let height = cx.new(|cx| InputState::new(window, cx).default_value(cm_text(size.height)));
        let form = cx.new(|cx| SizeForm::new(size, width, height, cx));
        let shown = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let (form, shown) = (form.clone(), shown.clone());
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some(size) = form.update(cx, |form, cx| form.validated(cx)) else {
                        return false;
                    };
                    // After the dialog has closed, so that a question it
                    // asks is not taken for the dialog.
                    let shown = shown.clone();
                    window.defer(cx, move |window, cx| {
                        let _ =
                            shown.update(cx, |this, cx| this.choose_slide_size(size, window, cx));
                    });
                    true
                }
            };
            let ok = {
                let apply = apply.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title("幻灯片大小")
                .w(px(360.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-slide-size").child(
                        Button::new("apply-slide-size")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    // ----- 设置背景格式 ------------------------------------------------------------

    /// The slide shown's own background; `None` shows the theme's.
    fn background_shown(&self) -> Option<Fill> {
        self.presentation
            .slides()
            .get(self.current)
            .and_then(|slide| slide.background.clone())
    }

    /// What the slide shown shows: its own background or the theme's.
    pub(super) fn background_seen(&self) -> Fill {
        self.presentation
            .slides()
            .get(self.current)
            .map(|slide| self.presentation.background_of(slide))
            .unwrap_or_else(|| self.presentation.theme().slide_background())
    }

    /// 设置背景格式: 纯色, 渐变, 图片 or 图案 for the chosen slides, from
    /// the fill menu shapes share.
    fn background_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.home.background_open;
        let theme = self.looks_theme();
        let shown = cx.entity().downgrade();
        let menu = FillMenu::new("background", self.background_seen(), theme)
            .label("背景颜色")
            .presets(page_presets(&theme))
            .pictures("幻灯片", {
                let shown = shown.clone();
                Rc::new(move |read, window, cx| {
                    let _ =
                        shown.update(cx, |this, cx| this.set_background_picture(read, window, cx));
                })
            })
            .more("其他背景选项…", {
                let shown = shown.clone();
                Rc::new(move |_, cx| {
                    let _ = shown.update(cx, |this, cx| this.open_background_pane(cx));
                })
            })
            .on_change(Rc::new(move |change, window, cx| {
                let _ = shown.update(cx, |this, cx| this.change_backgrounds(change, window, cx));
            }));
        Popover::new("background-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.home.background_open = *open;
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("format-background", IconName::PaintBucket, "设置背景格式")
                    .caret()
                    .tooltip("设置背景格式：给所选幻灯片换纯色、渐变、图片或图案背景")
                    .disabled(self.slide_count() == 0)
                    .selected(open),
            )
            .p_2()
            .child(menu)
    }

    /// A change from 设置背景格式, made to each chosen slide's background
    /// as it shows now, in one step to undo.
    pub(super) fn change_backgrounds(
        &mut self,
        change: Change<Fill>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.done {
            self.home.background_open = false;
        }
        let chosen = self.chosen_slides(cx);
        let backgrounds: Vec<(SlideId, Fill)> = self
            .presentation
            .slides()
            .iter()
            .filter(|slide| chosen.contains(&slide.id))
            .map(|slide| {
                let mut fill = self.presentation.background_of(slide);
                (change.edit)(&mut fill);
                (slide.id, fill)
            })
            .collect();
        self.mark_setting(change.setting);
        self.try_edit(window, cx, move |tx| {
            for (slide, fill) in backgrounds {
                tx.set_background(slide, Some(fill))?;
            }
            Ok(())
        });
    }

    /// Makes a picture read from a file the chosen slides' background,
    /// stretched over them.
    pub(super) fn set_background_picture(
        &mut self,
        read: Result<Vec<u8>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.background_open = false;
        let Some(data) = self.picture_read(read, "无法设置背景", window, cx) else {
            return;
        };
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

    /// 全部应用: every slide gets the background of the slide shown.
    pub(super) fn apply_all_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let any = self.slide_count() > 0;
        Button::new("background-apply-all")
            .ghost()
            .compact()
            .icon(IconName::CopyPlus)
            .label("全部应用")
            .tooltip("全部应用：所有幻灯片都用这张幻灯片的背景")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                let background = this.background_shown();
                let all: Vec<SlideId> = this.presentation.slides().iter().map(|s| s.id).collect();
                this.set_backgrounds(all, background, window, cx);
            }))
    }

    /// 重置背景: the chosen slides go back to the theme's background.
    pub(super) fn reset_background_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.chosen_slides(cx);
        let coloured = self
            .presentation
            .slides()
            .iter()
            .any(|slide| chosen.contains(&slide.id) && slide.background.is_some());
        Button::new("background-reset")
            .ghost()
            .compact()
            .icon(IconName::RotateCcw)
            .label("重置背景")
            .tooltip("重置背景：所选幻灯片回到主题的背景")
            .disabled(!coloured)
            .on_click(cx.listener(|this, _, window, cx| {
                let chosen = this.chosen_slides(cx);
                this.set_backgrounds(chosen, None, window, cx);
            }))
    }

    /// Gives `slides` the background `background`, in one step to undo;
    /// `None` gives them the theme's.
    pub(super) fn set_backgrounds(
        &mut self,
        slides: Vec<SlideId>,
        background: Option<Fill>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.try_edit(window, cx, move |tx| {
            for slide in slides {
                tx.set_background(slide, background.clone())?;
            }
            Ok(())
        });
    }
}

/// The 幻灯片大小 dialog's form.
struct SizeForm {
    width: Entity<InputState>,
    height: Entity<InputState>,
    /// The size whose sides the inputs were given, so that a side left as
    /// written keeps its exact length, which two decimals may round.
    given: SlideSize,
    options: Rc<[SelectOption<usize>]>,
    error: Option<SharedString>,
    _edits: [Subscription; 2],
}

impl SizeForm {
    fn new(
        size: SlideSize,
        width: Entity<InputState>,
        height: Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let edited = |form: &mut SizeForm,
                      _: Entity<InputState>,
                      event: &InputEvent,
                      cx: &mut Context<SizeForm>| {
            if matches!(event, InputEvent::Change) {
                form.error = None;
                cx.notify();
            }
        };
        let edits = [cx.subscribe(&width, edited), cx.subscribe(&height, edited)];
        let options = PRESETS
            .iter()
            .map(|(name, _)| *name)
            .chain(["自定义"])
            .enumerate()
            .map(|(at, name)| SelectOption::new(at, name))
            .collect();
        SizeForm {
            width,
            height,
            given: size,
            options,
            error: None,
            _edits: edits,
        }
    }

    /// A side as typed, or its exact length when left as it was given.
    fn side(&self, input: &Entity<InputState>, given: i64, cx: &App) -> Option<i64> {
        let text = input.read(cx).value();
        if text.trim() == cm_text(given) {
            return Some(given);
        }
        parse_cm(&text)
    }

    fn typed(&self, cx: &App) -> Option<SlideSize> {
        Some(SlideSize {
            width: self.side(&self.width, self.given.width, cx)?,
            height: self.side(&self.height, self.given.height, cx)?,
        })
    }

    /// Which of [`PRESETS`] the typed size is, either way round; the last
    /// option, 自定义, when none.
    fn preset(&self, cx: &App) -> usize {
        let Some(size) = self.typed(cx) else {
            return PRESETS.len();
        };
        PRESETS
            .iter()
            .position(|(_, preset)| {
                size == *preset || (size.width == preset.height && size.height == preset.width)
            })
            .unwrap_or(PRESETS.len())
    }

    fn portrait(&self, cx: &App) -> bool {
        self.typed(cx).is_some_and(|size| size.height > size.width)
    }

    /// Writes `size` into the inputs.
    fn show(&mut self, size: SlideSize, window: &mut Window, cx: &mut Context<Self>) {
        self.given = size;
        self.error = None;
        let (width, height) = (cm_text(size.width), cm_text(size.height));
        self.width
            .update(cx, |input, cx| input.set_value(width, window, cx));
        self.height
            .update(cx, |input, cx| input.set_value(height, window, cx));
        cx.notify();
    }

    fn validated(&mut self, cx: &mut Context<Self>) -> Option<SlideSize> {
        match self.typed(cx) {
            Some(size) if size.is_valid() => {
                self.error = None;
                Some(size)
            }
            _ => {
                self.error = Some(
                    format!(
                        "宽度和高度要在 {} 到 {} 厘米之间。",
                        cm_text(MIN_SLIDE_SIDE),
                        cm_text(MAX_SLIDE_SIDE)
                    )
                    .into(),
                );
                cx.notify();
                None
            }
        }
    }
}

impl Render for SizeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let portrait = self.portrait(cx);
        fields()
            .child(
                field().label("幻灯片大小").control(
                    Select::new("slide-size-preset", self.options.clone())
                        .selected(Some(self.preset(cx)))
                        .on_change(cx.listener(|this, at: &usize, window, cx| {
                            if let Some((_, preset)) = PRESETS.get(*at) {
                                let mut size = *preset;
                                if this.portrait(cx) {
                                    size = SlideSize {
                                        width: size.height,
                                        height: size.width,
                                    };
                                }
                                this.show(size, window, cx);
                            }
                        })),
                ),
            )
            .child(
                field()
                    .label("宽度（厘米）")
                    .control(Input::new(&self.width)),
            )
            .child(
                field()
                    .label("高度（厘米）")
                    .control(Input::new(&self.height)),
            )
            .child(
                field().label("方向").child(
                    Segmented::new("slide-orientation")
                        .small()
                        .joined()
                        .child("横向")
                        .child("纵向")
                        .selected_index(usize::from(portrait))
                        .on_click(cx.listener(move |this, chosen: &usize, window, cx| {
                            if (*chosen == 1) != this.portrait(cx)
                                && let Some(size) = this.typed(cx)
                            {
                                this.show(
                                    SlideSize {
                                        width: size.height,
                                        height: size.width,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        })),
                ),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Fit, PRESETS, Rescale, cm_text, needs_asking, parse_cm};
    use kernova_slides::{Frame, SlideSize};

    #[test]
    fn centimetres_are_written_short_and_read_with_or_without_the_unit() {
        assert_eq!(cm_text(SlideSize::WIDESCREEN.width), "33.87");
        assert_eq!(cm_text(SlideSize::STANDARD.width), "25.4");
        assert_eq!(cm_text(SlideSize::STANDARD.height), "19.05");
        assert_eq!(cm_text(PRESETS[2].1.height), "14.29");
        assert_eq!(parse_cm("25.4"), Some(9_144_000));
        assert_eq!(parse_cm(" 20 厘米"), Some(7_200_000));
        assert_eq!(parse_cm("20cm"), Some(7_200_000));
        assert_eq!(parse_cm("二十"), None);
        assert_eq!(parse_cm("inf"), None);
    }

    #[test]
    fn only_a_change_of_shape_that_shrinks_is_asked() {
        let (wide, standard) = (SlideSize::WIDESCREEN, SlideSize::STANDARD);
        assert!(needs_asking(wide, standard));
        assert!(!needs_asking(standard, wide));
        let half = SlideSize {
            width: wide.width / 2,
            height: wide.height / 2,
        };
        assert!(!needs_asking(wide, half), "the same shape, smaller");
    }

    #[test]
    fn content_is_scaled_alike_both_ways_and_centred() {
        let (wide, standard) = (SlideSize::WIDESCREEN, SlideSize::STANDARD);
        let whole = Frame::new(0, 0, wide.width, wide.height);
        // 确保适合 from 16:9 to 4:3: three quarters, centred top to bottom.
        let fit = Rescale::new(wide, standard, Fit::Ensure);
        assert!((fit.scale - 0.75).abs() < 1e-9);
        let fitted = fit.frame(whole);
        assert_eq!((fitted.x, fitted.width), (0, standard.width));
        assert_eq!(fitted.y * 2 + fitted.height, standard.height);
        // 最大化 keeps the size and cuts the sides off, as much each side.
        let max = Rescale::new(wide, standard, Fit::Maximize);
        let filled = max.frame(whole);
        assert_eq!((filled.y, filled.height), (0, standard.height));
        assert_eq!(filled.x * 2 + filled.width, standard.width);
        assert!(filled.x < 0);
    }
}
