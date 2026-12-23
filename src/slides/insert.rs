//! PowerPoint's 插入 tab: 文本框 and 形状, drawn on the slide with the
//! pointer (a click gives the usual size, a drag the size dragged, Shift
//! keeps it square or a line at 45°, Esc stops); 图片 from a file, fitted
//! to the slide and in its middle; 表格 from a grid of rows and columns
//! or the 插入表格 dialog; 页眉和页脚 (the date, the slide's number and a
//! footer, on this slide or all of them); and 链接 (Ctrl+K) on the text
//! selected or the selected shapes. A table or picture goes into an empty
//! content placeholder that is selected, as in PowerPoint.

use super::{PresentationWindow, Toast};
use crate::frame_edit::Pt;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_editor::slide_view::slide_points;
use kernova_slides::{
    Alignment, Color, Frame, Geometry, LineEndKind, Placeholder, PlaceholderKind, RunFormat, Shape,
    ShapeId, ShapeKind, Table, TextBody, TextParagraph, TextRun,
};
use neo_ui::{Button, Checkbox, Dialog, DialogFooter, Input, Segmented, Select, SelectOption};
use neo_ui::{field, fields};

actions!(
    kernova_presentation,
    [
        InsertTextBox,
        InsertPicture,
        InsertTableDialog,
        InsertLink,
        HeaderFooter,
        StopPlacing
    ]
);

const EMU_PER_PT: f64 = 12_700.0;

fn emu(points: f64) -> i64 {
    (points * EMU_PER_PT).round() as i64
}

/// A shape 形状 offers: its preset, its name in the gallery, and, for a
/// line, whether it has an arrowhead at its start and its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShapeChoice {
    pub(super) preset: &'static str,
    pub(super) name: &'static str,
    pub(super) arrows: (bool, bool),
}

const fn shape(preset: &'static str, name: &'static str) -> ShapeChoice {
    ShapeChoice {
        preset,
        name,
        arrows: (false, false),
    }
}

const fn line(preset: &'static str, name: &'static str, start: bool, end: bool) -> ShapeChoice {
    ShapeChoice {
        preset,
        name,
        arrows: (start, end),
    }
}

/// 形状's gallery, in PowerPoint's groups.
pub(super) const SHAPES: &[(&str, &[ShapeChoice])] = &[
    (
        "线条",
        &[
            line("line", "直线", false, false),
            line("straightConnector1", "直线箭头", false, true),
            line("straightConnector1", "双箭头", true, true),
            line("bentConnector3", "连接符：肘形", false, false),
            line("bentConnector3", "连接符：肘形箭头", false, true),
            line("curvedConnector3", "连接符：曲线", false, false),
            line("curvedConnector3", "连接符：曲线箭头", false, true),
        ],
    ),
    (
        "矩形",
        &[
            shape("rect", "矩形"),
            shape("roundRect", "矩形：圆角"),
            shape("snip1Rect", "矩形：剪去单角"),
            shape("snip2SameRect", "矩形：剪去同侧角"),
            shape("round1Rect", "矩形：单圆角"),
            shape("round2SameRect", "矩形：圆顶角"),
        ],
    ),
    (
        "基本形状",
        &[
            shape("ellipse", "椭圆"),
            shape("triangle", "等腰三角形"),
            shape("rtTriangle", "直角三角形"),
            shape("parallelogram", "平行四边形"),
            shape("trapezoid", "梯形"),
            shape("diamond", "菱形"),
            shape("pentagon", "五边形"),
            shape("hexagon", "六边形"),
            shape("heptagon", "七边形"),
            shape("octagon", "八边形"),
            shape("decagon", "十边形"),
            shape("dodecagon", "十二边形"),
            shape("teardrop", "泪滴形"),
            shape("frame", "框架"),
            shape("corner", "L 形"),
            shape("plus", "十字形"),
            shape("can", "圆柱形"),
            shape("cube", "立方体"),
            shape("donut", "圆环"),
            shape("heart", "心形"),
            shape("lightningBolt", "闪电形"),
            shape("moon", "新月形"),
            shape("cloud", "云形"),
            shape("foldedCorner", "折角形"),
        ],
    ),
    (
        "箭头总汇",
        &[
            shape("rightArrow", "箭头：右"),
            shape("leftArrow", "箭头：左"),
            shape("upArrow", "箭头：上"),
            shape("downArrow", "箭头：下"),
            shape("leftRightArrow", "箭头：左右"),
            shape("upDownArrow", "箭头：上下"),
            shape("quadArrow", "箭头：十字"),
            shape("notchedRightArrow", "箭头：燕尾形"),
            shape("homePlate", "箭头：五边形"),
            shape("chevron", "箭头：V 形"),
        ],
    ),
    (
        "公式形状",
        &[
            shape("mathPlus", "加号"),
            shape("mathMinus", "减号"),
            shape("mathMultiply", "乘号"),
            shape("mathDivide", "除号"),
            shape("mathEqual", "等号"),
            shape("mathNotEqual", "不等号"),
        ],
    ),
    (
        "流程图",
        &[
            shape("flowChartProcess", "流程图：过程"),
            shape("flowChartAlternateProcess", "流程图：可选过程"),
            shape("flowChartDecision", "流程图：决策"),
            shape("flowChartInputOutput", "流程图：数据"),
            shape("flowChartPredefinedProcess", "流程图：预定义过程"),
            shape("flowChartDocument", "流程图：文档"),
            shape("flowChartTerminator", "流程图：终止"),
            shape("flowChartPreparation", "流程图：准备"),
            shape("flowChartManualInput", "流程图：手动输入"),
            shape("flowChartManualOperation", "流程图：手动操作"),
            shape("flowChartConnector", "流程图：联系"),
            shape("flowChartOffpageConnector", "流程图：离页连接符"),
            shape("flowChartPunchedCard", "流程图：卡片"),
            shape("flowChartMerge", "流程图：合并"),
            shape("flowChartExtract", "流程图：摘录"),
            shape("flowChartDelay", "流程图：延期"),
            shape("flowChartMagneticDisk", "流程图：磁盘"),
        ],
    ),
    (
        "星与旗帜",
        &[
            shape("irregularSeal1", "爆炸形：8 pt"),
            shape("star4", "星形：四角"),
            shape("star5", "星形：五角"),
            shape("star6", "星形：六角"),
            shape("star7", "星形：七角"),
            shape("star8", "星形：八角"),
            shape("star10", "星形：十角"),
            shape("star12", "星形：十二角"),
            shape("star16", "星形：十六角"),
            shape("star24", "星形：二十四角"),
            shape("star32", "星形：三十二角"),
        ],
    ),
    (
        "标注",
        &[
            shape("wedgeRectCallout", "对话气泡：矩形"),
            shape("wedgeRoundRectCallout", "对话气泡：圆角矩形"),
            shape("wedgeEllipseCallout", "对话气泡：椭圆形"),
            shape("cloudCallout", "思想气泡：云"),
        ],
    ),
];

/// What a press on the slide draws next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placing {
    TextBox,
    Shape(ShapeChoice),
}

impl Placing {
    fn is_line(self) -> bool {
        matches!(self, Placing::Shape(choice)
            if choice.preset == "line" || choice.preset.contains("Connector"))
    }
}

/// The size a click without a drag gives: PowerPoint's inch for a shape,
/// a line an inch long, a text box four inches wide and a line tall.
const CLICKED_SHAPE: f64 = 72.0;
const CLICKED_TEXT_BOX: (f64, f64) = (288.0, 36.0);
/// A drag shorter than this, in points, is a click.
const CLICK_REACH: f64 = 3.0;

/// The frame a press at `from` and a let go at `to` draw, in points:
/// for a line, from one to the other, flipped to go the way dragged.
fn drawn_frame(placing: Placing, from: Pt, to: Pt, square: bool, slide: (f64, f64)) -> Frame {
    let (mut dx, mut dy) = (to.x - from.x, to.y - from.y);
    let clicked = dx.hypot(dy) < CLICK_REACH;
    if clicked {
        let (width, height) = match placing {
            Placing::TextBox => CLICKED_TEXT_BOX,
            _ if placing.is_line() => (CLICKED_SHAPE, 0.0),
            Placing::Shape(_) => (CLICKED_SHAPE, CLICKED_SHAPE),
        };
        // Kept on the slide when clicked near its right or bottom edge.
        let x = from.x.min(slide.0 - width).max(0.0);
        let y = from.y.min(slide.1 - height.max(1.0)).max(0.0);
        return Frame::new(emu(x), emu(y), emu(width), emu(height));
    }
    if square {
        if placing.is_line() {
            // Along the nearest of the eight directions.
            let angle = dy.atan2(dx);
            let step = std::f64::consts::FRAC_PI_4;
            let snapped = (angle / step).round() * step;
            let length = dx.hypot(dy);
            dx = length * snapped.cos();
            dy = length * snapped.sin();
            if dx.abs() < 1e-6 {
                dx = 0.0;
            }
            if dy.abs() < 1e-6 {
                dy = 0.0;
            }
        } else {
            let side = dx.abs().max(dy.abs());
            dx = side.copysign(dx);
            dy = side.copysign(dy);
        }
    }
    let mut frame = Frame::new(
        emu(from.x.min(from.x + dx)),
        emu(from.y.min(from.y + dy)),
        emu(dx.abs()),
        emu(dy.abs()),
    );
    if placing.is_line() {
        frame.flip_h = dx < 0.0;
        frame.flip_v = dy < 0.0;
    }
    frame
}

/// The empty placeholder selected that a table or picture goes into: one
/// for any content, or for that kind.
fn empty_placeholder_for(shape: &Shape, kind: PlaceholderKind) -> bool {
    let Some(placeholder) = shape.placeholder else {
        return false;
    };
    let empty = match &shape.kind {
        ShapeKind::Geometry(geometry) => geometry.text.is_empty(),
        _ => false,
    };
    empty && (placeholder.kind == PlaceholderKind::Object || placeholder.kind == kind)
}

impl PresentationWindow {
    // ----- 文本框 and 形状 -------------------------------------------------------

    pub(super) fn placing(&self) -> Option<Placing> {
        self.placing
    }

    pub(super) fn start_placing(
        &mut self,
        placing: Placing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.placing = Some(placing);
        self.drawing = None;
        self.home.shapes_open = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn insert_text_box(
        &mut self,
        _: &InsertTextBox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_placing(Placing::TextBox, window, cx);
    }

    pub(super) fn stop_placing(&mut self, _: &StopPlacing, _: &mut Window, cx: &mut Context<Self>) {
        self.placing = None;
        self.drawing = None;
        cx.notify();
    }

    /// The box being drawn, for the slide to show.
    pub(super) fn drawn_box(&self) -> Option<crate::frame_edit::Rect> {
        let (from, to) = self.drawing?;
        Some(crate::frame_edit::Rect::spanning(from, to))
    }

    pub(super) fn is_drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// A press on the slide while 文本框 or a shape is chosen.
    pub(super) fn drawing_down(&mut self, at: Pt, cx: &mut Context<Self>) {
        self.drawing = Some((at, at));
        cx.notify();
    }

    pub(super) fn drawing_move(&mut self, at: Pt, square: bool, cx: &mut Context<Self>) {
        let (Some(placing), Some((from, _))) = (self.placing, self.drawing) else {
            return;
        };
        let to = if square {
            // The box the frame will be, for the slide to show.
            let frame = drawn_frame(placing, from, at, true, (f64::MAX, f64::MAX));
            let x = if at.x < from.x {
                from.x - frame.width as f64 / EMU_PER_PT
            } else {
                from.x + frame.width as f64 / EMU_PER_PT
            };
            let y = if at.y < from.y {
                from.y - frame.height as f64 / EMU_PER_PT
            } else {
                from.y + frame.height as f64 / EMU_PER_PT
            };
            Pt::new(x, y)
        } else {
            at
        };
        self.drawing = Some((from, to));
        cx.notify();
    }

    /// Letting go: the text box or shape goes on the slide, selected, a text
    /// box with the caret in it.
    pub(super) fn drawing_up(
        &mut self,
        at: Pt,
        square: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(placing), Some((from, _))) = (self.placing.take(), self.drawing.take()) else {
            return;
        };
        cx.notify();
        let Some(slide) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let (width, height) = slide_points(&self.presentation);
        let frame = drawn_frame(
            placing,
            from,
            at,
            square,
            (f64::from(width), f64::from(height)),
        );
        let added = self.try_edit(window, cx, |tx| match placing {
            Placing::TextBox => tx.add_text_box(slide, frame, ""),
            Placing::Shape(choice) => {
                let id = tx.add_geometry(slide, choice.preset, frame)?;
                tx.update_shape(id, |shape| {
                    let ShapeKind::Geometry(geometry) = &mut shape.kind else {
                        return;
                    };
                    // Text typed in it sits in its middle, centred, as in
                    // the shapes PowerPoint draws.
                    geometry.text.anchor = Some(kernova_slides::VerticalAnchor::Middle);
                    geometry.text.paragraphs = vec![TextParagraph {
                        alignment: Some(Alignment::Center),
                        ..TextParagraph::default()
                    }];
                    if let Some(outline) = &mut geometry.outline {
                        if choice.arrows.0 {
                            outline.head = LineEndKind::Triangle.into();
                        }
                        if choice.arrows.1 {
                            outline.tail = LineEndKind::Triangle.into();
                        }
                    }
                })?;
                Ok(id)
            }
        });
        let Some(id) = added else {
            return;
        };
        self.select_shapes(vec![id], cx);
        if placing == Placing::TextBox {
            self.start_editing(id, (0, 0), (0, 0), cx);
        }
    }

    // ----- 图片 ------------------------------------------------------------------

    pub(super) fn insert_picture(
        &mut self,
        _: &InsertPicture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("插入".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_spawn({
                    let path = path.clone();
                    async move { std::fs::read(&path) }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok(bytes) => this.insert_picture_bytes(bytes, window, cx),
                Err(error) => this.notify(
                    Toast::error(error.to_string()).title("无法插入图片"),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Puts a picture on the slide: into the empty content or picture
    /// placeholder selected, as large as fits it; otherwise as large as it
    /// is, made smaller to fit the slide, in the slide's middle.
    pub(super) fn insert_picture_bytes(
        &mut self,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slide) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let Some(data) = kernova_slides::ImageData::from_bytes(bytes.clone()) else {
            self.notify(
                Toast::error("这个文件不是能识别的图片（PNG、JPEG、GIF、BMP、TIFF 或 WebP）。")
                    .title("无法插入图片"),
                window,
                cx,
            );
            return;
        };
        let into = self.selected_placeholder(PlaceholderKind::Picture);
        let frame = into.map(|(_, _, frame)| {
            let (width, height) = data.natural_size();
            fit_into(frame, f64::from(width), f64::from(height))
        });
        let added = self.try_edit(window, cx, |tx| {
            let id = tx.insert_picture(slide, bytes, frame)?;
            if let Some((placeholder, old, _)) = into {
                tx.remove_shape(old)?;
                tx.update_shape(id, |shape| shape.placeholder = Some(placeholder))?;
            }
            Ok(id)
        });
        if let Some(id) = added {
            self.select_shapes(vec![id], cx);
        }
    }

    /// The empty placeholder that takes `kind` a table or picture goes
    /// into, as PowerPoint fills one: the one shape selected, if it is such
    /// a placeholder, or with nothing selected the slide's first: its
    /// placeholder, id and frame.
    fn selected_placeholder(&self, kind: PlaceholderKind) -> Option<(Placeholder, ShapeId, Frame)> {
        let found = |shape: &Shape| {
            empty_placeholder_for(shape, kind)
                .then(|| shape.placeholder.map(|p| (p, shape.id, shape.frame)))
                .flatten()
        };
        match self.selected_shapes()[..] {
            [id] => found(self.shape_on_slide(id)?),
            [] => self
                .presentation
                .slides()
                .get(self.current)?
                .shapes
                .iter()
                .find_map(found),
            _ => None,
        }
    }

    // ----- 表格 ------------------------------------------------------------------

    /// Puts a table of `rows` by `columns` on the slide: in the empty
    /// content placeholder selected, as wide as it; otherwise an inch and a
    /// half to each column, as wide as fits, in the slide's middle.
    pub(super) fn insert_table(
        &mut self,
        rows: usize,
        columns: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.table_open = false;
        self.home.table_hover = None;
        let Some(slide) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let (width, height) = slide_points(&self.presentation);
        let (width, height) = (f64::from(width), f64::from(height));
        let into = self.selected_placeholder(PlaceholderKind::Table);
        let row_height = 28.8;
        let frame = match into {
            Some((_, _, frame)) => Frame::new(
                frame.x,
                frame.y,
                frame.width,
                emu(row_height * rows as f64).min(frame.height.max(emu(row_height))),
            ),
            None => {
                let table_width = (108.0 * columns as f64).min(width - 72.0).max(72.0);
                let table_height = (row_height * rows as f64)
                    .min(height - 72.0)
                    .max(row_height);
                Frame::new(
                    emu((width - table_width) / 2.0),
                    emu((height - table_height) / 2.0),
                    emu(table_width),
                    emu(table_height),
                )
            }
        };
        let z = into.and_then(|(_, id, _)| {
            self.presentation.slides()[self.current]
                .shapes
                .iter()
                .position(|shape| shape.id == id)
        });
        // A dark theme's new tables take a dark style, as its templates in
        // PowerPoint set them to; tables already there keep theirs.
        let dark = self.presentation.theme().dark;
        let added = self.try_edit(window, cx, |tx| {
            let id = match into {
                Some((placeholder, old, _)) => {
                    let mut shape = Shape::new(
                        ShapeId(0),
                        format!(
                            "Table {}",
                            tx.presentation().slide(slide).map_or(1, |s| s.shapes.len())
                        ),
                        frame,
                        ShapeKind::Table(Table::new(rows, columns, frame.width, frame.height)),
                    );
                    shape.placeholder = Some(placeholder);
                    tx.remove_shape(old)?;
                    tx.insert_shape(slide, z.unwrap_or(0), shape)?
                }
                None => tx.add_table(slide, rows, columns, frame)?,
            };
            if dark {
                tx.update_shape(id, |shape| {
                    if let ShapeKind::Table(table) = &mut shape.kind {
                        table.style = Some(kernova_slides::DARK_TABLE_STYLE.into());
                    }
                })?;
            }
            Ok(id)
        });
        if let Some(id) = added {
            self.select_shapes(vec![id], cx);
        }
    }

    pub(super) fn hover_table(&mut self, size: Option<(usize, usize)>, cx: &mut Context<Self>) {
        if self.home.table_hover != size {
            self.home.table_hover = size;
            cx.notify();
        }
    }

    /// 插入表格…: the number of columns and rows, five by two to begin
    /// with, as in PowerPoint.
    pub(super) fn insert_table_dialog(
        &mut self,
        _: &InsertTableDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.table_open = false;
        let columns = cx.new(|cx| InputState::new(window, cx).default_value("5"));
        let rows = cx.new(|cx| InputState::new(window, cx).default_value("2"));
        let form = cx.new(|_| TableForm {
            columns,
            rows,
            error: None,
        });
        let first = form.read(cx).columns.clone();
        window.defer(cx, move |window, cx| {
            first.update(cx, |input, cx| input.focus(window, cx));
        });
        let shown = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let (form, shown) = (form.clone(), shown.clone());
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some((rows, columns)) = form.update(cx, |form, cx| form.validated(cx))
                    else {
                        return false;
                    };
                    let _ =
                        shown.update(cx, |this, cx| this.insert_table(rows, columns, window, cx));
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
                .title("插入表格")
                .w(px(320.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new().cancel("cancel-table").child(
                        Button::new("apply-table")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }

    // ----- 链接 ------------------------------------------------------------------

    /// 链接 (Ctrl+K): the text a link shows and its address, for the text
    /// selected or the selected shapes.
    pub(super) fn insert_link(
        &mut self,
        _: &InsertLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_format() {
            return;
        }
        let (text, address) = self.link_draft();
        let editing = address.is_some();
        let form = cx.new(|cx| LinkForm {
            text: text.map(|text| cx.new(|cx| InputState::new(window, cx).default_value(text))),
            address: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("https://")
                    .default_value(address.unwrap_or_default())
            }),
            error: None,
        });
        let address = form.read(cx).address.clone();
        window.defer(cx, move |window, cx| {
            address.update(cx, |input, cx| input.focus(window, cx));
        });
        let shown = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = {
                let (form, shown) = (form.clone(), shown.clone());
                move |window: &mut Window, cx: &mut App| -> bool {
                    let Some((text, address)) = form.update(cx, |form, cx| form.validated(cx))
                    else {
                        return false;
                    };
                    let _ = shown.update(cx, |this, cx| {
                        this.set_text_link(text, Some(address), window, cx)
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
            let remove = {
                let shown = shown.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = shown.update(cx, |this, cx| this.set_text_link(None, None, window, cx));
                    window.close_dialog(cx);
                }
            };
            dialog
                .title(if editing {
                    "编辑链接"
                } else {
                    "插入链接"
                })
                .w(px(480.))
                .child(form.clone())
                .on_ok(move |_, window, cx| apply(window, cx))
                .footer(
                    DialogFooter::new()
                        .when(editing, |footer| {
                            footer.start(
                                Button::new("remove-link")
                                    .danger()
                                    .label("删除链接")
                                    .on_click(remove),
                            )
                        })
                        .cancel("cancel-link")
                        .child(
                            Button::new("apply-link")
                                .primary()
                                .label("确定")
                                .on_click(ok),
                        ),
                )
        });
    }

    // ----- 页眉和页脚 ------------------------------------------------------------

    /// 页眉和页脚: the date, the slide's number and a footer, as the slide
    /// shown has them to begin with.
    pub(super) fn header_footer(
        &mut self,
        _: &HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.footers_now();
        let fixed = cx.new(|cx| {
            InputState::new(window, cx).default_value(match &now.date {
                Some(DateKind::Fixed(text)) => text.clone(),
                _ => String::new(),
            })
        });
        let footer = cx.new(|cx| {
            InputState::new(window, cx).default_value(now.footer.clone().unwrap_or_default())
        });
        let form = cx.new(|_| FooterForm {
            date: now.date.is_some(),
            fixed_date: matches!(now.date, Some(DateKind::Fixed(_))),
            format: match &now.date {
                Some(DateKind::Auto(field)) => DATE_FORMATS
                    .iter()
                    .position(|(each, _)| each == field)
                    .unwrap_or(0),
                _ => 0,
            },
            fixed,
            number: now.number,
            footer_on: now.footer.is_some(),
            footer,
            not_on_title: true,
            format_options: DATE_FORMATS
                .iter()
                .enumerate()
                .map(|(at, (field, _))| SelectOption::new(at, date_text(field)))
                .collect(),
        });
        let shown = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let apply = |all: bool| {
                let (form, shown) = (form.clone(), shown.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let footers = form.read(cx).footers(cx);
                    let _ =
                        shown.update(cx, |this, cx| this.apply_footers(&footers, all, window, cx));
                    window.close_dialog(cx);
                }
            };
            dialog
                .title("页眉和页脚")
                .w(px(440.))
                .child(form.clone())
                .footer(
                    DialogFooter::new()
                        .cancel("cancel-footers")
                        .child(
                            Button::new("apply-footers")
                                .label("应用")
                                .on_click(apply(false)),
                        )
                        .child(
                            Button::new("apply-footers-all")
                                .primary()
                                .label("全部应用")
                                .on_click(apply(true)),
                        ),
                )
        });
    }

    /// The date, number and footer the slide shown has.
    fn footers_now(&self) -> Footers {
        let mut now = Footers {
            date: None,
            number: false,
            footer: None,
            not_on_title: true,
        };
        let Some(slide) = self.presentation.slides().get(self.current) else {
            return now;
        };
        for shape in &slide.shapes {
            let (Some(placeholder), Some(text)) = (shape.placeholder, shape.text()) else {
                continue;
            };
            match placeholder.kind {
                PlaceholderKind::Date => {
                    let field = text.runs().find_map(|run| run.field.clone());
                    now.date = Some(match field {
                        Some(field) if field.starts_with("datetime") => DateKind::Auto(field),
                        _ => DateKind::Fixed(text.plain_text()),
                    });
                }
                PlaceholderKind::SlideNumber => now.number = true,
                PlaceholderKind::Footer => now.footer = Some(text.plain_text()),
                _ => {}
            }
        }
        now
    }

    /// Puts the date, number and footer on the slide shown, or on all the
    /// slides: each in its place at the bottom, in small grey text, as
    /// PowerPoint's master has them; what is turned off goes.
    pub(super) fn apply_footers(
        &mut self,
        footers: &Footers,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let size = self.presentation.slide_size();
        let slides: Vec<(kernova_slides::SlideId, bool)> = self
            .presentation
            .slides()
            .iter()
            .enumerate()
            .filter(|(index, _)| all || *index == self.current)
            .map(|(_, slide)| (slide.id, slide.layout == kernova_slides::Layout::Title))
            .collect();
        let today = jiff::ZonedDateTime::now();
        let wanted = |kind: PlaceholderKind| -> Option<Vec<TextRun>> {
            match kind {
                PlaceholderKind::Date => footers.date.as_ref().map(|date| match date {
                    DateKind::Auto(field) => vec![TextRun {
                        field: Some(field.clone()),
                        ..TextRun::new(format_date(field, &today))
                    }],
                    DateKind::Fixed(text) => vec![TextRun::new(text.clone())],
                }),
                PlaceholderKind::SlideNumber => footers.number.then(|| {
                    vec![TextRun {
                        field: Some("slidenum".into()),
                        ..TextRun::new("‹#›")
                    }]
                }),
                PlaceholderKind::Footer => {
                    footers.footer.clone().map(|text| vec![TextRun::new(text)])
                }
                _ => None,
            }
        };
        self.try_edit(window, cx, |tx| {
            for (slide, title) in &slides {
                for (kind, index, name, frame, alignment) in FOOTERS {
                    let runs = if *title && footers.not_on_title && all {
                        None
                    } else {
                        wanted(kind)
                    };
                    let existing: Vec<ShapeId> = tx
                        .presentation()
                        .slide(*slide)
                        .map(|s| {
                            s.shapes
                                .iter()
                                .filter(|shape| shape.placeholder.is_some_and(|p| p.kind == kind))
                                .map(|shape| shape.id)
                                .collect()
                        })
                        .unwrap_or_default();
                    match (runs, existing.first()) {
                        (None, _) => {
                            for id in existing {
                                tx.remove_shape(id)?;
                            }
                        }
                        (Some(runs), Some(id)) => {
                            let paragraph = TextParagraph {
                                runs: runs.iter().map(|run| footer_run(run.clone())).collect(),
                                alignment: Some(alignment),
                                ..TextParagraph::default()
                            };
                            tx.set_paragraphs(*id, vec![paragraph])?;
                        }
                        (Some(runs), None) => {
                            let paragraph = TextParagraph {
                                runs: runs.into_iter().map(footer_run).collect(),
                                alignment: Some(alignment),
                                ..TextParagraph::default()
                            };
                            let mut shape = Shape::new(
                                ShapeId(0),
                                name,
                                size.scale_from_default(frame),
                                ShapeKind::Geometry(Geometry {
                                    text: TextBody {
                                        paragraphs: vec![paragraph],
                                        ..TextBody::default()
                                    },
                                    ..Geometry::default()
                                }),
                            );
                            shape.placeholder = Some(Placeholder { kind, index });
                            tx.add_shape(*slide, shape)?;
                        }
                    }
                }
            }
            Ok(())
        });
    }
}

/// A picture of `width` by `height` as large as fits `frame`, in its
/// middle.
fn fit_into(frame: Frame, width: f64, height: f64) -> Frame {
    let (fw, fh) = (frame.width as f64, frame.height as f64);
    let scale = (fw / width.max(1.0)).min(fh / height.max(1.0));
    let (w, h) = (width * scale, height * scale);
    Frame::new(
        frame.x + ((fw - w) / 2.0).round() as i64,
        frame.y + ((fh - h) / 2.0).round() as i64,
        w.round() as i64,
        h.round() as i64,
    )
}

/// The footers at the bottom of PowerPoint's 16:9 master: the kind, its
/// index, its name, its frame and its alignment.
type FooterPlace = (
    PlaceholderKind,
    u32,
    &'static str,
    (i64, i64, i64, i64),
    Alignment,
);

const FOOTERS: [FooterPlace; 3] = [
    (
        PlaceholderKind::Date,
        10,
        "Date Placeholder",
        (838_200, 6_356_350, 2_743_200, 365_125),
        Alignment::Left,
    ),
    (
        PlaceholderKind::Footer,
        11,
        "Footer Placeholder",
        (4_038_600, 6_356_350, 4_114_800, 365_125),
        Alignment::Center,
    ),
    (
        PlaceholderKind::SlideNumber,
        12,
        "Slide Number Placeholder",
        (8_610_600, 6_356_350, 2_743_200, 365_125),
        Alignment::Right,
    ),
];

/// A footer's run, in the master's 12 point grey.
fn footer_run(run: TextRun) -> TextRun {
    TextRun {
        format: RunFormat {
            size: Some(12.0),
            color: Some(Color::rgb(0x89, 0x89, 0x89)),
            ..run.format
        },
        ..run
    }
}

/// The dates 自动更新 offers: the field and how it shows today.
const DATE_FORMATS: [(&str, &str); 3] = [
    ("datetime1", "%Y/%-m/%-d"),
    ("datetime4", "%Y年%-m月%-d日"),
    ("datetime2", "%Y年%-m月%-d日%A"),
];

fn format_date(field: &str, when: &jiff::ZonedDateTime) -> String {
    let pattern = DATE_FORMATS
        .iter()
        .find(|(each, _)| *each == field)
        .map_or("%Y/%-m/%-d", |(_, pattern)| pattern);
    let text = when.strftime(pattern).to_string();
    // Chinese weekday names, as PowerPoint writes them.
    [
        ("Monday", "星期一"),
        ("Tuesday", "星期二"),
        ("Wednesday", "星期三"),
        ("Thursday", "星期四"),
        ("Friday", "星期五"),
        ("Saturday", "星期六"),
        ("Sunday", "星期日"),
    ]
    .iter()
    .fold(text, |text, (english, chinese)| {
        text.replace(english, chinese)
    })
}

fn date_text(field: &str) -> String {
    format_date(field, &jiff::ZonedDateTime::now())
}

/// How the date shows: today's, as a field, or text that stays.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DateKind {
    Auto(String),
    Fixed(String),
}

/// What 页眉和页脚 puts on the slides.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Footers {
    pub(super) date: Option<DateKind>,
    pub(super) number: bool,
    pub(super) footer: Option<String>,
    /// 标题幻灯片中不显示: title slides get none of them.
    pub(super) not_on_title: bool,
}

struct FooterForm {
    date: bool,
    fixed_date: bool,
    format: usize,
    fixed: Entity<InputState>,
    number: bool,
    footer_on: bool,
    footer: Entity<InputState>,
    not_on_title: bool,
    format_options: std::rc::Rc<[SelectOption<usize>]>,
}

impl FooterForm {
    fn footers(&self, cx: &App) -> Footers {
        Footers {
            date: self.date.then(|| {
                if self.fixed_date {
                    DateKind::Fixed(self.fixed.read(cx).value().to_string())
                } else {
                    DateKind::Auto(DATE_FORMATS[self.format].0.into())
                }
            }),
            number: self.number,
            footer: self
                .footer_on
                .then(|| self.footer.read(cx).value().to_string()),
            not_on_title: self.not_on_title,
        }
    }
}

impl Render for FooterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        fields()
            .child(
                field().child(
                    Checkbox::new("footer-date")
                        .label("日期和时间")
                        .checked(self.date)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.date = *on;
                            cx.notify();
                        })),
                ),
            )
            .when(self.date, |form| {
                form.child(
                    field().child(
                        Segmented::new("footer-date-kind")
                            .small()
                            .trough()
                            .child("自动更新")
                            .child("固定")
                            .selected_index(usize::from(self.fixed_date))
                            .on_click(cx.listener(|this, chosen: &usize, _, cx| {
                                this.fixed_date = *chosen == 1;
                                cx.notify();
                            })),
                    ),
                )
                .child(if self.fixed_date {
                    field().child(Input::new(&self.fixed)).into_any_element()
                } else {
                    field()
                        .child(
                            Select::new("footer-date-format", self.format_options.clone())
                                .selected(Some(self.format))
                                .accessibility_label("日期格式")
                                .on_change(cx.listener(|this, at: &usize, _, cx| {
                                    this.format = *at;
                                    cx.notify();
                                })),
                        )
                        .into_any_element()
                })
            })
            .child(
                field().child(
                    Checkbox::new("footer-number")
                        .label("幻灯片编号")
                        .checked(self.number)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.number = *on;
                            cx.notify();
                        })),
                ),
            )
            .child(
                field().child(
                    Checkbox::new("footer-text")
                        .label("页脚")
                        .checked(self.footer_on)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.footer_on = *on;
                            cx.notify();
                        })),
                ),
            )
            .when(self.footer_on, |form| {
                form.child(field().child(Input::new(&self.footer)))
            })
            .child(
                field().child(
                    gpui_kit::component::v_flex()
                        .gap_1()
                        .child(
                            Checkbox::new("footer-not-on-title")
                                .label("标题幻灯片中不显示")
                                .checked(self.not_on_title)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.not_on_title = *on;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("“应用”只改这一张，“全部应用”改所有幻灯片。"),
                        ),
                ),
            )
    }
}

struct TableForm {
    columns: Entity<InputState>,
    rows: Entity<InputState>,
    error: Option<SharedString>,
}

impl TableForm {
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let number =
            |input: &Entity<InputState>| input.read(cx).value().trim().parse::<usize>().ok();
        match (number(&self.rows), number(&self.columns)) {
            (Some(rows), Some(columns))
                if (1..=75).contains(&rows) && (1..=75).contains(&columns) =>
            {
                self.error = None;
                Some((rows, columns))
            }
            _ => {
                self.error = Some("列数和行数要在 1 到 75 之间。".into());
                cx.notify();
                None
            }
        }
    }
}

impl Render for TableForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .child(field().label("列数").child(Input::new(&self.columns)))
            .child(field().label("行数").child(Input::new(&self.rows)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

struct LinkForm {
    text: Option<Entity<InputState>>,
    address: Entity<InputState>,
    error: Option<SharedString>,
}

impl LinkForm {
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<(Option<String>, String)> {
        let address = kernova_editor::links::normalize_address(&self.address.read(cx).value());
        if address.is_empty() {
            self.error = Some("请填写链接的地址，例如 https://example.com。".into());
            cx.notify();
            return None;
        }
        self.error = None;
        let text = self
            .text
            .as_ref()
            .map(|text| text.read(cx).value().trim().to_owned());
        Some((text, address))
    }
}

impl Render for LinkForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .when_some(self.text.clone(), |form, text| {
                form.child(field().label("要显示的文字").child(Input::new(&text)))
            })
            .child(field().label("地址").child(Input::new(&self.address)))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

pub(super) fn bind_keys(cx: &mut App, key: impl Fn(&'static str, &'static str) -> &'static str) {
    cx.bind_keys([
        KeyBinding::new("escape", StopPlacing, Some("SlideView && Placing")),
        KeyBinding::new(key("cmd-k", "ctrl-k"), InsertLink, Some("SlideView")),
    ]);
}

#[cfg(test)]
mod tests {
    use super::{Placing, SHAPES, drawn_frame, emu, format_date};
    use crate::frame_edit::Pt;

    #[test]
    fn a_click_draws_the_usual_size_and_a_drag_what_is_dragged() {
        let slide = (960.0, 540.0);
        let shape = Placing::Shape(SHAPES[1].1[0]);
        let clicked = drawn_frame(
            shape,
            Pt::new(100.0, 100.0),
            Pt::new(101.0, 100.0),
            false,
            slide,
        );
        assert_eq!((clicked.width, clicked.height), (emu(72.0), emu(72.0)));
        // Near the edge it stays on the slide.
        let edge = drawn_frame(
            shape,
            Pt::new(950.0, 530.0),
            Pt::new(950.0, 530.0),
            false,
            slide,
        );
        assert_eq!((edge.x, edge.y), (emu(888.0), emu(468.0)));
        let dragged = drawn_frame(
            shape,
            Pt::new(300.0, 200.0),
            Pt::new(100.0, 250.0),
            false,
            slide,
        );
        assert_eq!(
            (dragged.x, dragged.y, dragged.width, dragged.height),
            (emu(100.0), emu(200.0), emu(200.0), emu(50.0))
        );
        // Shift keeps it square.
        let square = drawn_frame(
            shape,
            Pt::new(100.0, 100.0),
            Pt::new(160.0, 120.0),
            true,
            slide,
        );
        assert_eq!((square.width, square.height), (emu(60.0), emu(60.0)));
    }

    #[test]
    fn a_line_goes_the_way_it_was_dragged() {
        let slide = (960.0, 540.0);
        let line = Placing::Shape(SHAPES[0].1[0]);
        let up = drawn_frame(
            line,
            Pt::new(100.0, 200.0),
            Pt::new(300.0, 100.0),
            false,
            slide,
        );
        assert!(!up.flip_h && up.flip_v);
        // With Shift it is level, upright or at 45°.
        let level = drawn_frame(
            line,
            Pt::new(100.0, 100.0),
            Pt::new(300.0, 120.0),
            true,
            slide,
        );
        assert_eq!(level.height, 0);
        let slanted = drawn_frame(
            line,
            Pt::new(100.0, 100.0),
            Pt::new(200.0, 190.0),
            true,
            slide,
        );
        assert_eq!(slanted.width, slanted.height);
    }

    #[test]
    fn every_gallery_shape_is_a_preset_powerpoint_knows() {
        for (_, choices) in SHAPES {
            for choice in *choices {
                assert!(
                    kernova_slides::is_preset_geometry(choice.preset),
                    "{} ({})",
                    choice.name,
                    choice.preset
                );
            }
        }
    }

    #[test]
    fn dates_show_as_powerpoint_writes_them() {
        let when: jiff::ZonedDateTime = "2026-12-22T09:00[Asia/Shanghai]".parse().expect("a time");
        assert_eq!(format_date("datetime1", &when), "2026/12/22");
        assert_eq!(format_date("datetime4", &when), "2026年12月22日");
        assert_eq!(format_date("datetime2", &when), "2026年12月22日星期二");
    }
}
