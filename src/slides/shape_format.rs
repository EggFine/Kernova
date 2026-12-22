//! 形状格式, the tab PowerPoint shows while shapes are selected: 形状样式's
//! 形状填充 and 形状轮廓 (its colour, 粗细, 虚线 and, for lines, 箭头), and
//! 排列. A fill also goes to a table: to the cell edited, or to all its
//! cells when none is. Pictures take neither, and tables take no outline.

use super::PresentationWindow;
use super::fill_menu::{FillMenu, FillTarget};
use super::ribbon::arrange_menu;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_slides::{
    Color, Dash, Fill, LineEndKind, Outline, Shape, ShapeId, ShapeKind, Share, ThemeColor,
    ThemeSlot,
};
use neo_look::Hex;
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Button, ColourMenu, DropdownMenu as _, MenuItem, Popover};

/// The tab's id.
pub(super) const SHAPE_FORMAT: &str = "shape-format";

/// The colour a shape's line gets when it had none: PowerPoint's default
/// shape style's, the theme's first accent darker.
fn default_line() -> Color {
    Color::theme(ThemeColor {
        shade: Share(50_000),
        ..ThemeSlot::Accent1.into()
    })
}

/// The line weights 粗细 offers, in points, as PowerPoint's.
const WEIGHTS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// The dashes 虚线 offers, as PowerPoint names them.
const DASHES: [(Dash, &str); 8] = [
    (Dash::Solid, "实线"),
    (Dash::SystemDot, "圆点"),
    (Dash::SystemDash, "方点"),
    (Dash::Dash, "短划线"),
    (Dash::DashDot, "划线-点"),
    (Dash::LongDash, "长划线"),
    (Dash::LongDashDot, "长划线-点"),
    (Dash::LongDashDotDot, "长划线-点-点"),
];

/// The ends 箭头 offers a line: what its start and its end look like.
const ARROWS: [(LineEndKind, LineEndKind, &str); 8] = [
    (LineEndKind::None, LineEndKind::None, "无箭头"),
    (LineEndKind::None, LineEndKind::Triangle, "末端箭头"),
    (LineEndKind::Triangle, LineEndKind::None, "始端箭头"),
    (LineEndKind::Triangle, LineEndKind::Triangle, "两端箭头"),
    (LineEndKind::None, LineEndKind::Stealth, "末端燕尾箭头"),
    (LineEndKind::None, LineEndKind::Oval, "末端圆点"),
    (LineEndKind::Oval, LineEndKind::Oval, "两端圆点"),
    (LineEndKind::None, LineEndKind::Diamond, "末端菱形"),
];

/// The tab's menus: 形状填充's, and whether 形状轮廓's is open with the
/// line colours used lately.
#[derive(Default)]
pub(super) struct ShapeTools {
    pub(super) fill: FillMenu,
    pub(super) outline_open: bool,
    /// 形状轮廓's tab: 实线 or 渐变线.
    pub(super) outline_kind: usize,
    pub(super) recent: Vec<Hex>,
    /// Whether 形状效果 is open, and its tab: 阴影, 映像, 发光 or 柔化边缘.
    pub(super) effects_open: bool,
    pub(super) effects_kind: usize,
}

/// A shape 形状填充 fills: its id, whether it is a table, and the table's
/// cell edited, if any.
pub(super) type Filled = (ShapeId, bool, Option<(usize, usize)>);

/// Whether a geometry is a line, which takes no fill but may take arrows.
pub(super) fn is_line(preset: &str) -> bool {
    preset == "line" || preset == "lineInv" || preset.contains("Connector")
}

/// Whether a shape takes 形状填充: a shape that is not a line, or a table.
fn takes_fill(shape: &Shape) -> bool {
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
    fn line_selected(&self) -> bool {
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
        outline.get_or_insert_with(|| Outline::new(default_line(), 12_700))
    }

    pub(super) fn pick_outline(
        &mut self,
        colour: Option<Hex>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home.shape.outline_open = false;
        if let Some(colour) = colour {
            ColourMenu::remember(&mut self.home.shape.recent, colour);
        }
        let theme = self.presentation.theme();
        let picked = colour.map(|colour| super::ribbon::theme_color(theme, colour));
        self.outline_shapes(window, cx, move |outline| match picked {
            Some(color) => Self::some_line(outline).ink = color.into(),
            None => *outline = None,
        });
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
        let open = self.home.shape.fill.open;
        let fill_button = Popover::new("shape-fill-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.open_fill_menu(FillTarget::Shapes, *open);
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
            .child(self.fill_panel(FillTarget::Shapes, cx));
        let open = self.home.shape.outline_open;
        let outline_button = Popover::new("shape-outline-popover")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.open_outline_menu(*open);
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
            .child(self.outline_panel(cx));
        let effects_button = self.effects_button(lines, cx);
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
