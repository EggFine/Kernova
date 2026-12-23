//! 形状格式, the tab PowerPoint shows while shapes are selected: 形状样式's
//! 形状填充 and 形状轮廓 (its colour, 粗细, 虚线 and, for lines, 箭头), and
//! 排列. A fill also goes to a table: to the cell edited, or to all its
//! cells when none is. Pictures take neither, and tables take no outline.

use super::PresentationWindow;
use super::ribbon::arrange_menu;
use crate::looks::{Change, DASHES, EffectsMenu, FillMenu, LineMenu, LooksTheme};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_slides::{Effects, Fill, LineEndKind, Outline, Shape, ShapeId, ShapeKind};
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Button, DropdownMenu as _, MenuItem, Popover};
use std::rc::Rc;

/// The tab's id.
pub(super) const SHAPE_FORMAT: &str = "shape-format";

/// The line weights 粗细 offers, in points, as PowerPoint's.
const WEIGHTS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// The ends 箭头 offers a line: what its start and its end look like.
pub(super) const ARROWS: [(LineEndKind, LineEndKind, &str); 8] = [
    (LineEndKind::None, LineEndKind::None, "无箭头"),
    (LineEndKind::None, LineEndKind::Triangle, "末端箭头"),
    (LineEndKind::Triangle, LineEndKind::None, "始端箭头"),
    (LineEndKind::Triangle, LineEndKind::Triangle, "两端箭头"),
    (LineEndKind::None, LineEndKind::Stealth, "末端燕尾箭头"),
    (LineEndKind::None, LineEndKind::Oval, "末端圆点"),
    (LineEndKind::Oval, LineEndKind::Oval, "两端圆点"),
    (LineEndKind::None, LineEndKind::Diamond, "末端菱形"),
];

/// Whether the tab's menus are open: 形状填充, 形状轮廓 and 形状效果.
#[derive(Default)]
pub(super) struct ShapeTools {
    pub(super) fill_open: bool,
    pub(super) outline_open: bool,
    pub(super) effects_open: bool,
}

/// A shape 形状填充 fills: its id, whether it is a table, and the table's
/// cell edited, if any.
pub(super) type Filled = (ShapeId, bool, Option<(usize, usize)>);

/// Whether a geometry is a line, which takes no fill but may take arrows.
pub(super) fn is_line(preset: &str) -> bool {
    preset == "line" || preset == "lineInv" || preset.contains("Connector")
}

/// Whether a shape takes 形状填充: a shape that is not a line, or a table.
pub(super) fn takes_fill(shape: &Shape) -> bool {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => !is_line(&geometry.preset),
        ShapeKind::Table(_) => true,
        ShapeKind::Picture(_) => false,
    }
}

/// Whether a shape takes 形状轮廓: any shape drawn from a geometry.
pub(super) fn takes_outline(shape: &Shape) -> bool {
    matches!(shape.kind, ShapeKind::Geometry(_))
}

/// How a weight is written: 0.25 磅, 1 磅.
fn weight_text(points: f32) -> String {
    let text = format!("{points}");
    format!("{text} 磅")
}

impl PresentationWindow {
    /// The selected shapes on the slide shown.
    pub(super) fn selected_on_slide(&self) -> Vec<&Shape> {
        self.selected_shapes()
            .into_iter()
            .filter_map(|id| self.shape_on_slide(id))
            .collect()
    }

    /// Whether 形状格式 shows: a shape that takes a fill or a line is
    /// selected.
    pub(super) fn shape_format_shown(&self) -> bool {
        self.selected_on_slide()
            .into_iter()
            .any(|shape| takes_fill(shape) || takes_outline(shape))
    }

    /// The fill 形状填充 shows: of the cell edited, or of the first
    /// selected shape that takes one; a table's first cell's.
    pub(super) fn shape_fill_seen(&self) -> Fill {
        if let Some((id, row, column)) = self.editing_cell() {
            return match &self.shape_on_slide(id).map(|shape| &shape.kind) {
                Some(ShapeKind::Table(table)) => table
                    .cell(row, column)
                    .and_then(|cell| cell.fill.clone())
                    .unwrap_or_default(),
                _ => Fill::None,
            };
        }
        self.selected_on_slide()
            .into_iter()
            .find(|shape| takes_fill(shape))
            .and_then(|shape| match &shape.kind {
                ShapeKind::Geometry(geometry) => Some(geometry.fill.clone()),
                ShapeKind::Table(table) => table.cell(0, 0)?.fill.clone(),
                ShapeKind::Picture(_) => None,
            })
            .unwrap_or_default()
    }

    /// The line shown: of the first selected shape that takes one.
    pub(super) fn outline_shown(&self) -> Option<Outline> {
        self.selected_on_slide()
            .into_iter()
            .find_map(|shape| match &shape.kind {
                ShapeKind::Geometry(geometry) => Some(geometry.outline.clone()),
                _ => None,
            })
            .flatten()
    }

    /// Whether a line is among the selected shapes, for 箭头.
    pub(super) fn line_selected(&self) -> bool {
        self.selected_on_slide().into_iter().any(|shape| {
            matches!(&shape.kind, ShapeKind::Geometry(geometry) if is_line(&geometry.preset))
        })
    }

    /// What 形状填充 fills: each selected shape that takes a fill, with,
    /// for a table, the cell edited in it, if any.
    pub(super) fn shapes_to_fill(&self, _: &App) -> Vec<Filled> {
        let cell = self.editing_cell();
        self.selected_on_slide()
            .into_iter()
            .filter(|shape| takes_fill(shape))
            .map(|shape| {
                let table = matches!(shape.kind, ShapeKind::Table(_));
                let edited = cell
                    .filter(|(at, _, _)| *at == shape.id)
                    .map(|(_, row, column)| (row, column));
                (shape.id, table, edited)
            })
            .collect()
    }

    /// Fills each of `filled` with `fill`: a shape, or a table's cell
    /// edited or else all its cells.
    pub(super) fn fill_each(
        tx: &mut kernova_slides::Tx<'_>,
        filled: &[Filled],
        fill: &Fill,
    ) -> Result<(), kernova_slides::EditError> {
        for &(id, table, edited) in filled {
            if !table {
                tx.set_fill(id, fill.clone())?;
                continue;
            }
            tx.update_shape(id, |shape| {
                if let ShapeKind::Table(table) = &mut shape.kind {
                    for (r, row) in table.rows.iter_mut().enumerate() {
                        for (c, each) in row.cells.iter_mut().enumerate() {
                            if edited.is_none_or(|cell| cell == (r, c)) {
                                each.fill = Some(fill.clone());
                            }
                        }
                    }
                }
            })?;
        }
        Ok(())
    }

    /// 形状填充: the selected shapes filled with `fill`; in a table, the
    /// cell edited or else all its cells.
    #[cfg(test)]
    pub(super) fn fill_shapes(&mut self, fill: Fill, window: &mut Window, cx: &mut Context<Self>) {
        let filled = self.shapes_to_fill(cx);
        if filled.is_empty() {
            return;
        }
        self.try_edit(window, cx, move |tx| Self::fill_each(tx, &filled, &fill));
    }

    /// 形状轮廓: `change` gets each selected shape's line, `None` for no
    /// line, and changes it.
    pub(super) fn outline_shapes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Option<Outline>),
    ) {
        let lines: Vec<(ShapeId, Option<Outline>)> = self
            .selected_on_slide()
            .into_iter()
            .filter_map(|shape| match &shape.kind {
                ShapeKind::Geometry(geometry) => Some((shape.id, geometry.outline.clone())),
                _ => None,
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        self.try_edit(window, cx, |tx| {
            for (id, mut outline) in lines {
                change(&mut outline);
                tx.set_outline(id, outline)?;
            }
            Ok(())
        });
    }

    /// A line for a shape that may have none: the one it has, or the
    /// default shape style's.
    pub(super) fn some_line(outline: &mut Option<Outline>) -> &mut Outline {
        crate::looks::some_line(outline)
    }

    /// The theme as the menus of 填充, 线条 and 效果 take it.
    pub(super) fn looks_theme(&self) -> LooksTheme {
        let theme = self.presentation.theme();
        LooksTheme {
            palette: theme.palette(),
            dark: theme.dark,
            page: theme.background_color(),
        }
    }

    /// A change from 形状填充: made to each selected shape's fill, or a
    /// table's cell edited or else all its cells.
    pub(super) fn change_fills(
        &mut self,
        change: Change<Fill>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.done {
            self.home.shape.fill_open = false;
        }
        let filled = self.shapes_to_fill(cx);
        if filled.is_empty() {
            return;
        }
        self.mark_setting(change.setting);
        let edit = change.edit;
        self.try_edit(window, cx, move |tx| {
            for &(id, table, edited) in &filled {
                tx.update_shape(id, |shape| match &mut shape.kind {
                    ShapeKind::Geometry(geometry) if !table => edit(&mut geometry.fill),
                    ShapeKind::Table(table) => {
                        for (r, row) in table.rows.iter_mut().enumerate() {
                            for (c, each) in row.cells.iter_mut().enumerate() {
                                if edited.is_none_or(|cell| cell == (r, c)) {
                                    let mut fill = each.fill.clone().unwrap_or_default();
                                    edit(&mut fill);
                                    each.fill = Some(fill);
                                }
                            }
                        }
                    }
                    _ => {}
                })?;
            }
            Ok(())
        });
    }

    /// A change from 形状轮廓, made to each selected shape's line.
    pub(super) fn change_outlines(
        &mut self,
        change: Change<Option<Outline>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.done {
            self.home.shape.outline_open = false;
        }
        self.mark_setting(change.setting);
        let edit = change.edit;
        self.outline_shapes(window, cx, move |outline| edit(outline));
    }

    /// A change from 形状效果, made to each selected shape's effects.
    pub(super) fn change_shape_effects(
        &mut self,
        change: Change<Effects>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.done {
            self.home.shape.effects_open = false;
        }
        self.mark_setting(change.setting);
        let edit = change.edit;
        self.change_effects(window, cx, move |effects| edit(effects));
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

    /// Fills the selected shapes with a picture read from a file, stretched
    /// over them.
    pub(super) fn fill_shapes_with_picture(
        &mut self,
        read: Result<Vec<u8>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.shape.fill_open = false;
        let Some(data) = self.picture_read(read, "无法填充图片", window, cx) else {
            return;
        };
        let filled = self.shapes_to_fill(cx);
        if filled.is_empty() {
            return;
        }
        self.try_edit(window, cx, move |tx| {
            let image = tx.add_image(data)?;
            let fill = Fill::from(kernova_slides::picture_fill(image));
            Self::fill_each(tx, &filled, &fill)
        });
    }

    /// The picture in a file read, or `None` with the user told why not.
    pub(super) fn picture_read(
        &self,
        read: Result<Vec<u8>, String>,
        title: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<kernova_slides::ImageData> {
        let error = match read {
            Ok(bytes) => match kernova_slides::ImageData::from_bytes(bytes) {
                Some(data) => return Some(data),
                None => {
                    "这个文件不是能识别的图片（PNG、JPEG、GIF、BMP、TIFF 或 WebP）。".to_owned()
                }
            },
            Err(error) => error,
        };
        self.notify(neo_ui::Toast::error(error).title(title), window, cx);
        None
    }

    /// 形状格式's groups.
    pub(super) fn shape_format_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        vec![self.shape_styles_group(cx), self.shape_arrange_group(cx)]
    }

    /// 形状样式: 形状填充 and 形状轮廓, with the line's 粗细, 虚线 and 箭头.
    fn shape_styles_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let shapes = self.selected_on_slide();
        let fills = shapes.iter().any(|shape| takes_fill(shape));
        let lines = shapes.iter().any(|shape| takes_outline(shape));
        let outline = self.outline_shown();
        let theme = self.looks_theme();
        let shown = cx.entity().downgrade();
        let open = self.home.shape.fill_open;
        let fill_menu = FillMenu::new("shape-fill", self.shape_fill_seen(), theme)
            .label("形状填充")
            .clear("无填充")
            .pictures("形状", {
                let shown = shown.clone();
                Rc::new(move |read, window, cx| {
                    let _ = shown.update(cx, |this, cx| {
                        this.fill_shapes_with_picture(read, window, cx)
                    });
                })
            })
            .more("其他填充选项…", {
                let shown = shown.clone();
                Rc::new(move |_, cx| {
                    let _ = shown.update(cx, |this, cx| this.open_format_pane("填充与线条", cx));
                })
            })
            .on_change({
                let shown = shown.clone();
                Rc::new(move |change, window, cx| {
                    let _ = shown.update(cx, |this, cx| this.change_fills(change, window, cx));
                })
            });
        let fill_button = Popover::new("shape-fill-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.home.shape.fill_open = *open;
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("shape-fill", IconName::PaintBucket, "形状填充")
                    .caret()
                    .tooltip("形状填充：给所选形状或表格单元格换纯色、渐变、图片或图案")
                    .disabled(!fills)
                    .selected(open),
            )
            .p_2()
            .child(fill_menu);
        let open = self.home.shape.outline_open;
        let line_menu = LineMenu::new("shape-outline", outline.clone(), theme)
            .more("其他线条选项…", {
                let shown = shown.clone();
                Rc::new(move |_, cx| {
                    let _ = shown.update(cx, |this, cx| this.open_format_pane("填充与线条", cx));
                })
            })
            .on_change({
                let shown = shown.clone();
                Rc::new(move |change, window, cx| {
                    let _ = shown.update(cx, |this, cx| this.change_outlines(change, window, cx));
                })
            });
        let outline_button = Popover::new("shape-outline-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.home.shape.outline_open = *open;
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("shape-outline", IconName::PenLine, "形状轮廓")
                    .caret()
                    .tooltip("形状轮廓：所选形状线条的颜色、渐变和线型")
                    .disabled(!lines)
                    .selected(open),
            )
            .p_2()
            .child(line_menu);
        let open = self.home.shape.effects_open;
        let effects_menu = EffectsMenu::new("shape", self.effects_shown(), theme)
            .more("效果选项…", {
                let shown = shown.clone();
                move |_, _, cx| {
                    let _ = shown.update(cx, |this, cx| this.open_format_pane("效果", cx));
                }
            })
            .on_change({
                let shown = shown.clone();
                Rc::new(move |change, window, cx| {
                    let _ =
                        shown.update(cx, |this, cx| this.change_shape_effects(change, window, cx));
                })
            });
        let effects_button = Popover::new("shape-effects-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.home.shape.effects_open = *open;
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("shape-effects", IconName::Sparkles, "形状效果")
                    .caret()
                    .tooltip("形状效果：给所选形状加阴影、映像、发光或柔化边缘")
                    .disabled(!lines)
                    .selected(open),
            )
            .p_2()
            .child(effects_menu);
        let shown = cx.entity().downgrade();
        let width_now = outline.as_ref().map(|line| line.width);
        let weight = Button::new("shape-weight")
            .ghost()
            .compact()
            .icon(gpui_kit::component::Icon::default().path(crate::assets::LINE_WEIGHT))
            .label("粗细")
            .tooltip("粗细：所选形状线条的宽度")
            .disabled(!lines)
            .dropdown_menu(move |menu, _, _| {
                WEIGHTS.into_iter().fold(menu, |menu, points| {
                    let shown = shown.clone();
                    let width = (points * 12_700.0).round() as i64;
                    menu.item(
                        MenuItem::new(weight_text(points))
                            .checked(width_now == Some(width))
                            .on_click(move |_, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    this.outline_shapes(window, cx, move |outline| {
                                        Self::some_line(outline).width = width
                                    })
                                });
                            }),
                    )
                })
            });
        let shown = cx.entity().downgrade();
        let dash_now = outline.as_ref().map(|line| line.dash.clone());
        let dash = Button::new("shape-dash")
            .ghost()
            .compact()
            .icon(IconName::Ellipsis)
            .label("虚线")
            .tooltip("虚线：所选形状线条的样式")
            .disabled(!lines)
            .dropdown_menu(move |menu, _, _| {
                DASHES.into_iter().fold(menu, |menu, (dash, label)| {
                    let shown = shown.clone();
                    menu.item(
                        MenuItem::new(label)
                            .checked(dash_now.as_ref() == Some(&dash))
                            .on_click(move |_, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    this.outline_shapes(window, cx, |outline| {
                                        Self::some_line(outline).dash = dash.clone()
                                    })
                                });
                            }),
                    )
                })
            });
        let shown = cx.entity().downgrade();
        let ends_now = outline.map(|line| (line.head.kind, line.tail.kind));
        let arrows = Button::new("shape-arrows")
            .ghost()
            .compact()
            .icon(IconName::MoveRight)
            .label("箭头")
            .tooltip("箭头：所选线条两端的样子")
            .disabled(!self.line_selected())
            .dropdown_menu(move |menu, _, _| {
                ARROWS.into_iter().fold(menu, |menu, (head, tail, label)| {
                    let shown = shown.clone();
                    menu.item(
                        MenuItem::new(label)
                            .checked(ends_now == Some((head, tail)))
                            .on_click(move |_, window, cx| {
                                let _ = shown.update(cx, |this, cx| {
                                    this.outline_shapes(window, cx, move |outline| {
                                        let line = Self::some_line(outline);
                                        line.head.kind = head;
                                        line.tail.kind = tail;
                                    })
                                });
                            }),
                    )
                })
            });
        RibbonGroup::new("shape-styles", "形状样式")
            .icon(IconName::PaintBucket)
            .child(fill_button)
            .child(outline_button)
            .child(effects_button)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(weight))
                    .child(ribbon_row().child(dash))
                    .child(ribbon_row().child(arrows)),
            )
    }

    /// 排列, as 开始's 绘图 has it.
    fn shape_arrange_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let shown = cx.entity().downgrade();
        let arrange = Button::new("shape-arrange")
            .ghost()
            .icon(IconName::Layers)
            .label("排列")
            .tooltip("排列：所选对象的层次、对齐和旋转")
            .disabled(!self.any_selected())
            .dropdown_menu(move |menu, _, _| arrange_menu(menu, shown.clone()));
        RibbonGroup::new("shape-arrange-group", "排列")
            .icon(IconName::Layers)
            .child(arrange)
    }
}
