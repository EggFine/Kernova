//! 设置形状格式, 设置图片格式 and 设置背景格式 down the slides' right side,
//! as PowerPoint's: the pages of [`crate::looks`] for what is selected,
//! and the slides' own 大小与属性 and 图片.
//!
//! - A shape: 填充与线条, 效果 and 大小与属性. A line has arrows and no
//!   fill.
//! - A table: its cells' 填充, and 大小与属性.
//! - A picture: 大小与属性, and 图片's 裁剪.
//! - Nothing selected: the slides' background, with 全部应用 and 重置背景.

use super::PresentationWindow;
use super::shape_format::{takes_fill, takes_outline};
use crate::looks::{
    Change, EffectsPane, FillPane, FormatPane, LinePane, NumberField, Section, page_presets, row,
};
use gpui_kit::*;
use kernova_slides::{Crop, Frame, ShapeId, ShapeKind};
use neo_ui::{Button, Checkbox};
use std::rc::Rc;

/// The pane's id: which tab it shows is kept under it.
pub(super) const PANE: &str = "slides-format-pane";

/// EMU in a centimetre.
const CM: f32 = 360_000.0;

/// The longest side a shape may have, in centimetres: as far as a slide
/// reaches, five times over.
const LONGEST: f32 = 720.0;

/// What the pane is for, from what is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Shapes,
    Table,
    Picture,
    Background,
}

impl For {
    fn title(self) -> &'static str {
        match self {
            For::Shapes | For::Table => "设置形状格式",
            For::Picture => "设置图片格式",
            For::Background => "设置背景格式",
        }
    }

    fn tabs(self) -> &'static [&'static str] {
        match self {
            For::Shapes => &["填充与线条", "效果", "大小与属性"],
            For::Table => &["填充", "大小与属性"],
            For::Picture => &["大小与属性", "图片"],
            For::Background => &[],
        }
    }
}

/// The pane's own state in the window.
#[derive(Default)]
pub(super) struct PaneState {
    pub(super) open: bool,
    /// 设置背景格式 opened while these shapes were selected: the pane is
    /// the background's until another is.
    background: Option<Vec<ShapeId>>,
    /// 锁定纵横比, once it is ticked or cleared: until then it is ticked
    /// for a picture, as PowerPoint's.
    lock_ratio: Option<bool>,
    /// When the pane and the assistant were last brought up, in the order
    /// things happened: where the window is too narrow for both, the later
    /// covers the earlier.
    opened: u64,
    sidebar_opened: u64,
    order: u64,
}

impl PaneState {
    fn next(&mut self) -> u64 {
        self.order += 1;
        self.order
    }

    /// The assistant opened, over the pane where both do not fit.
    pub(super) fn sidebar_brought_up(&mut self) {
        self.sidebar_opened = self.next();
    }
}

/// The least the slide is left between the slides and the panes on the
/// right before the later pane covers the earlier.
const MIDDLE_LEAST: Pixels = px(480.);

/// Which of 大小与属性's numbers a field sets.
#[derive(Clone, Copy)]
enum Side {
    Height,
    Width,
    Rotation,
    Left,
    Top,
}

impl PresentationWindow {
    /// What the pane is for now.
    fn pane_for(&self) -> For {
        let shown = self.selected_on_slide();
        let selected: Vec<ShapeId> = shown.iter().map(|shape| shape.id).collect();
        if shown.is_empty() || self.home.pane.background.as_ref() == Some(&selected) {
            return For::Background;
        }
        if shown
            .iter()
            .any(|shape| matches!(shape.kind, ShapeKind::Geometry(_)))
        {
            return For::Shapes;
        }
        if shown
            .iter()
            .any(|shape| matches!(shape.kind, ShapeKind::Table(_)))
        {
            return For::Table;
        }
        For::Picture
    }

    /// Opens the pane at the tab `tab` of what is selected: the menus'
    /// 其他…选项 rows and the right-click menu's 设置…格式 open it.
    pub(super) fn open_format_pane(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.home.pane.open = true;
        self.home.pane.opened = self.home.pane.next();
        self.home.pane.background = None;
        let tabs = self.pane_for().tabs();
        if let Some(at) = tabs.iter().position(|each| *each == tab) {
            FormatPane::show(PANE, at, cx);
        }
        self.home.shape.fill_open = false;
        self.home.shape.outline_open = false;
        self.home.shape.effects_open = false;
        self.home.background_open = false;
        cx.notify();
    }

    /// Opens the pane as 设置背景格式, whatever is selected.
    pub(super) fn open_background_pane(&mut self, cx: &mut Context<Self>) {
        self.open_format_pane("", cx);
        self.home.pane.background = Some(
            self.selected_on_slide()
                .iter()
                .map(|shape| shape.id)
                .collect(),
        );
        cx.notify();
    }

    /// Whether the pane and the assistant show: both where they leave the
    /// slide room enough, and the later brought up where they do not, over
    /// the other until it is closed.
    pub(super) fn panes_shown(&self, window: &Window, cx: &App) -> (bool, bool) {
        let (pane, sidebar) = (self.home.pane.open, self.sidebar.is_open());
        if !(pane && sidebar) {
            return (pane, sidebar);
        }
        let middle = window.viewport_size().width
            - px(super::PANE_WIDTH)
            - crate::looks::PANE_WIDTH
            - self.sidebar.width(cx);
        if middle >= MIDDLE_LEAST {
            (true, true)
        } else if self.home.pane.opened > self.home.pane.sidebar_opened {
            (true, false)
        } else {
            (false, true)
        }
    }

    /// Alt+I and the title bar's button: an assistant the pane covers is
    /// brought up over it, rather than closed.
    pub(super) fn assistant_button(
        &mut self,
        action: &crate::assistant::ToggleAssistant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.is_open() && !self.panes_shown(window, cx).1 {
            self.home.pane.sidebar_brought_up();
            cx.notify();
            return;
        }
        crate::assistant::SidebarHost::toggle_assistant(self, action, window, cx);
    }

    /// The pane, where it is open and the slides are shown as they are
    /// edited.
    pub(super) fn format_pane_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.home.pane.open {
            return None;
        }
        let shown = cx.entity().downgrade();
        let what = self.pane_for();
        let tabs = what.tabs();
        let tab = tabs
            .get(FormatPane::tab(PANE, tabs.len(), cx))
            .copied()
            .unwrap_or("");
        let theme = self.looks_theme();
        let mut pane = FormatPane::new(PANE, what.title()).tabs(tabs).on_close({
            let shown = shown.clone();
            move |_, cx| {
                let _ = shown.update(cx, |this, cx| {
                    this.home.pane.open = false;
                    cx.notify();
                });
            }
        });
        let on_fill = {
            let shown = shown.clone();
            Rc::new(
                move |change: Change<_>, window: &mut Window, cx: &mut App| {
                    let _ = shown.update(cx, |this, cx| this.change_fills(change, window, cx));
                },
            )
        };
        match (what, tab) {
            (For::Background, _) => {
                let fill = FillPane::new("pane-background", self.background_seen(), theme)
                    .clear(false)
                    .presets(page_presets(&theme))
                    .pictures("幻灯片", {
                        let shown = shown.clone();
                        Rc::new(move |read, window, cx| {
                            let _ = shown.update(cx, |this, cx| {
                                this.set_background_picture(read, window, cx)
                            });
                        })
                    })
                    .on_change({
                        let shown = shown.clone();
                        Rc::new(move |change, window, cx| {
                            let _ = shown
                                .update(cx, |this, cx| this.change_backgrounds(change, window, cx));
                        })
                    });
                pane = pane
                    .child(Section::new("pane-background-fill", "填充").child(fill))
                    .child(
                        div()
                            .px_3()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(self.apply_all_button(cx))
                            .child(self.reset_background_button(cx)),
                    );
            }
            (For::Shapes | For::Table, "填充与线条" | "填充") => {
                let shapes = self.selected_on_slide();
                let fills = shapes.iter().any(|shape| takes_fill(shape));
                let lines = what == For::Shapes && shapes.iter().any(|shape| takes_outline(shape));
                let arrows = self.line_selected();
                if fills {
                    let fill = FillPane::new("pane-fill", self.shape_fill_seen(), theme)
                        .pictures("形状", {
                            let shown = shown.clone();
                            Rc::new(move |read, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    this.fill_shapes_with_picture(read, window, cx)
                                });
                            })
                        })
                        .on_change(on_fill);
                    pane = pane.child(Section::new("pane-fill-section", "填充").child(fill));
                }
                if lines {
                    let line = LinePane::new("pane-line", self.outline_shown(), theme)
                        .arrows(arrows)
                        .on_change({
                            let shown = shown.clone();
                            Rc::new(move |change, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    this.change_outlines(change, window, cx)
                                });
                            })
                        });
                    pane = pane.child(Section::new("pane-line-section", "线条").child(line));
                }
            }
            (For::Shapes, "效果") => {
                pane = pane.child(
                    EffectsPane::new("pane-effects", self.effects_shown(), theme).on_change({
                        let shown = shown.clone();
                        Rc::new(move |change, window, cx| {
                            let _ = shown.update(cx, |this, cx| {
                                this.change_shape_effects(change, window, cx)
                            });
                        })
                    }),
                );
            }
            (For::Picture, "图片") => {
                pane = pane.child(self.crop_section(cx));
            }
            _ => {
                pane = pane
                    .child(self.size_section(cx))
                    .child(self.position_section(cx));
            }
        }
        Some(pane.into_any_element())
    }

    /// A number field of 大小与属性, setting `side` of every shape
    /// selected.
    fn frame_field(&self, side: Side, label: &'static str, cx: &mut Context<Self>) -> NumberField {
        let frame = self
            .selected_on_slide()
            .first()
            .map(|shape| shape.frame)
            .unwrap_or_default();
        let (value, least, most, step, unit) = match side {
            Side::Height => (frame.height as f32 / CM, 0.01, LONGEST, 0.1, "厘米"),
            Side::Width => (frame.width as f32 / CM, 0.01, LONGEST, 0.1, "厘米"),
            Side::Rotation => (frame.rotation as f32, 0.0, 359.9, 1.0, "°"),
            Side::Left => (frame.x as f32 / CM, -LONGEST, LONGEST, 0.1, "厘米"),
            Side::Top => (frame.y as f32 / CM, -LONGEST, LONGEST, 0.1, "厘米"),
        };
        let shown = cx.entity().downgrade();
        let id = match side {
            Side::Height => "pane-height",
            Side::Width => "pane-width",
            Side::Rotation => "pane-rotation",
            Side::Left => "pane-left",
            Side::Top => "pane-top",
        };
        NumberField::new(id, label, value)
            .range(least, most)
            .step(step)
            .places(if unit == "厘米" { 2 } else { 1 })
            .unit(unit)
            .width(px(128.))
            .on_change(Rc::new(move |value, _, window, cx| {
                let _ = shown.update(cx, |this, cx| this.set_side(side, value, window, cx));
            }))
    }

    /// Whether 锁定纵横比 is ticked.
    fn lock_ratio(&self) -> bool {
        self.home
            .pane
            .lock_ratio
            .unwrap_or(self.pane_for() == For::Picture)
    }

    /// Sets `side` of every shape selected to `value`. With 锁定纵横比 a
    /// new height or width keeps each shape's proportions.
    fn set_side(&mut self, side: Side, value: f32, window: &mut Window, cx: &mut Context<Self>) {
        let lock = self.lock_ratio();
        let emu = (f64::from(value) * f64::from(CM)).round() as i64;
        let changed: Vec<(ShapeId, Frame)> = self
            .selected_on_slide()
            .into_iter()
            .filter_map(|shape| {
                let frame = shape.frame;
                let mut next = frame;
                let keep = |from: i64, by: i64, to: i64| {
                    (from as f64 * to as f64 / by.max(1) as f64).round() as i64
                };
                match side {
                    Side::Height => {
                        if lock && frame.height > 0 {
                            next.width = keep(frame.width, frame.height, emu);
                        }
                        next.height = emu.max(1);
                    }
                    Side::Width => {
                        if lock && frame.width > 0 {
                            next.height = keep(frame.height, frame.width, emu);
                        }
                        next.width = emu.max(1);
                    }
                    Side::Rotation => next.rotation = f64::from(value).rem_euclid(360.0),
                    Side::Left => next.x = emu,
                    Side::Top => next.y = emu,
                }
                (next != frame).then_some((shape.id, next))
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        self.try_edit(window, cx, move |tx| {
            for (id, frame) in changed {
                tx.set_frame(id, frame)?;
            }
            Ok(())
        });
    }

    /// 大小: 高度, 宽度, 旋转 and 锁定纵横比.
    fn size_section(&self, cx: &mut Context<Self>) -> Section {
        let lock = Checkbox::new("pane-lock-ratio")
            .label("锁定纵横比")
            .checked(self.lock_ratio())
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.home.pane.lock_ratio = Some(*checked);
                cx.notify();
            }));
        // A table does not turn, as in PowerPoint.
        let turns = !matches!(self.pane_for(), For::Table);
        Section::new("pane-size", "大小")
            .child(row("高度", self.frame_field(Side::Height, "高度", cx), cx))
            .child(row("宽度", self.frame_field(Side::Width, "宽度", cx), cx))
            .children(turns.then(|| {
                row("旋转", self.frame_field(Side::Rotation, "旋转", cx), cx).into_any_element()
            }))
            .child(lock)
    }

    /// 位置: from the slide's top left corner.
    fn position_section(&self, cx: &mut Context<Self>) -> Section {
        Section::new("pane-position", "位置")
            .child(row(
                "水平位置",
                self.frame_field(Side::Left, "水平位置", cx),
                cx,
            ))
            .child(row(
                "垂直位置",
                self.frame_field(Side::Top, "垂直位置", cx),
                cx,
            ))
    }

    /// 裁剪: how much of the picture is cut off each side, and 重设.
    fn crop_section(&self, cx: &mut Context<Self>) -> Section {
        let crop = self
            .selected_on_slide()
            .into_iter()
            .find_map(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => Some(picture.crop),
                _ => None,
            })
            .unwrap_or_default();
        let field = |id: &'static str, label: &'static str, value: f64, set: fn(&mut Crop, f64)| {
            let shown = cx.entity().downgrade();
            NumberField::new(id, label, (value * 100.0) as f32)
                .range(0.0, 99.0)
                .step(1.0)
                .places(1)
                .unit("%")
                .width(px(128.))
                .on_change(Rc::new(move |value, _, window, cx| {
                    let _ = shown.update(cx, |this, cx| {
                        this.crop_pictures(window, cx, move |crop| {
                            set(crop, f64::from(value) / 100.0)
                        })
                    });
                }))
        };
        let reset = Button::new("pane-crop-reset")
            .outline()
            .compact()
            .label("重设")
            .disabled(crop.is_none())
            .on_click(cx.listener(|this, _, window, cx| {
                this.crop_pictures(window, cx, |crop| *crop = Crop::default())
            }));
        Section::new("pane-crop", "裁剪")
            .child(row(
                "左",
                field("pane-crop-left", "左裁剪", crop.left, |crop, v| {
                    crop.left = v
                }),
                cx,
            ))
            .child(row(
                "右",
                field("pane-crop-right", "右裁剪", crop.right, |crop, v| {
                    crop.right = v
                }),
                cx,
            ))
            .child(row(
                "上",
                field("pane-crop-top", "上裁剪", crop.top, |crop, v| {
                    crop.top = v
                }),
                cx,
            ))
            .child(row(
                "下",
                field("pane-crop-bottom", "下裁剪", crop.bottom, |crop, v| {
                    crop.bottom = v
                }),
                cx,
            ))
            .child(div().flex().flex_row().child(reset))
    }

    /// Crops every picture selected by `change`, where what is left of it
    /// is still some of the picture. As PowerPoint's, the picture keeps its
    /// size on the slide: its frame shrinks or grows with what is left and
    /// moves with the side cut.
    fn crop_pictures(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Crop),
    ) {
        let crops: Vec<(ShapeId, Crop, Frame)> = self
            .selected_on_slide()
            .into_iter()
            .filter_map(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => {
                    let mut crop = picture.crop;
                    change(&mut crop);
                    let frame = recropped(shape.frame, picture.crop, crop)?;
                    (crop != picture.crop).then_some((shape.id, crop, frame))
                }
                _ => None,
            })
            .collect();
        if crops.is_empty() {
            cx.notify();
            return;
        }
        self.try_edit(window, cx, move |tx| {
            for (id, crop, frame) in crops {
                tx.set_crop(id, crop)?;
                tx.set_frame(id, frame)?;
            }
            Ok(())
        });
    }
}

/// Where a picture cropped by `old` goes when cropped by `new` instead, for
/// the picture to stay as large: `None` where `new` leaves too little.
fn recropped(frame: Frame, old: Crop, new: Crop) -> Option<Frame> {
    let wide = |crop: Crop| 1.0 - crop.left - crop.right;
    let tall = |crop: Crop| 1.0 - crop.top - crop.bottom;
    if wide(new) < 0.01 || tall(new) < 0.01 || wide(old) <= 0.0 || tall(old) <= 0.0 {
        return None;
    }
    // The whole picture's size on the slide, as it is shown now.
    let whole_width = frame.width as f64 / wide(old);
    let whole_height = frame.height as f64 / tall(old);
    Some(Frame {
        x: frame.x + ((new.left - old.left) * whole_width).round() as i64,
        y: frame.y + ((new.top - old.top) * whole_height).round() as i64,
        width: ((whole_width * wide(new)).round() as i64).max(1),
        height: ((whole_height * tall(new)).round() as i64).max(1),
        ..frame
    })
}

#[cfg(test)]
mod tests {
    use super::recropped;
    use kernova_slides::{Crop, Frame};

    #[test]
    fn a_picture_cropped_keeps_its_size_and_place() {
        let frame = Frame {
            x: 1000,
            y: 2000,
            width: 8000,
            height: 4000,
            ..Frame::default()
        };
        let cut = Crop {
            left: 0.25,
            ..Crop::default()
        };
        let moved = recropped(frame, Crop::default(), cut).unwrap();
        assert_eq!((moved.x, moved.width), (3000, 6000));
        assert_eq!((moved.y, moved.height), (2000, 4000));
        // Taking the crop off puts it back.
        assert_eq!(recropped(moved, cut, Crop::default()), Some(frame));
        // Nothing left is refused.
        let all = Crop {
            left: 0.6,
            right: 0.4,
            ..Crop::default()
        };
        assert_eq!(recropped(frame, Crop::default(), all), None);
    }
}
