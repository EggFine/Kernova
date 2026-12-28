//! Word drawings use the same position handles as ordinary pictures.
use super::Workspace;
use gpui_kit::{assets::IconName, *};
use kernova_document::figure::{Figure, Geometry, Plot};
use kernova_editor::Editor;
use neo_ui::{DropdownMenu as _, MenuItem, ribbon::RibbonButton};

fn selected(editor: &Editor) -> Option<Figure> {
    let image = editor.selected_picture()?;
    Some(
        editor
            .document()
            .image(image.image)?
            .figure
            .as_deref()?
            .clone(),
    )
}

impl Workspace {
    pub(super) fn figure_menu(&self) -> impl IntoElement {
        let weak = self.editor.downgrade();
        RibbonButton::new("figure-menu", IconName::Image, "形状和图表")
            .caret()
            .dropdown_menu(move |m, _, cx| {
                let active = weak.upgrade().and_then(|e| selected(e.read(cx)));
                [
                    "文本框",
                    "矩形",
                    "圆角矩形",
                    "椭圆",
                    "菱形",
                    "柱形图",
                    "折线图",
                    "饼图",
                    "编辑所选图形",
                ]
                .into_iter()
                .fold(m, |m, name| {
                    let editor = weak.clone();
                    let edit = name == "编辑所选图形";
                    m.item(
                        MenuItem::new(name)
                            .disabled(edit && active.is_none())
                            .on_click(move |_, w, cx| {
                                let Some(ed) = editor.upgrade() else {
                                    return;
                                };
                                let figure = match name {
                                    "编辑所选图形" => {
                                        let Some(f) = selected(ed.read(cx)) else {
                                            return;
                                        };
                                        f
                                    }
                                    "柱形图" | "折线图" | "饼图" => Figure::Chart {
                                        kind: match name {
                                            "柱形图" => Plot::Columns,
                                            "折线图" => Plot::Line,
                                            _ => Plot::Pie,
                                        },
                                        title: String::new(),
                                        values: vec![
                                            ("一季度".into(), 15.),
                                            ("二季度".into(), 23.),
                                            ("三季度".into(), 19.),
                                        ],
                                    },
                                    _ => Figure::shape(
                                        match name {
                                            "矩形" => Geometry::Rectangle,
                                            "圆角矩形" => Geometry::Rounded,
                                            "椭圆" => Geometry::Ellipse,
                                            "菱形" => Geometry::Diamond,
                                            _ => Geometry::TextBox,
                                        },
                                        String::new(),
                                    ),
                                };
                                dialog(ed, figure, edit, name, w, cx);
                            }),
                    )
                })
            })
    }
}

fn rgb(s: &str) -> Result<u32, String> {
    let digits = s.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("颜色请填六位十六进制数，例如 #087F87。".into());
    }
    u32::from_str_radix(digits, 16).map_err(|_| "颜色无效。".into())
}
fn optional(s: &str) -> Result<Option<u32>, String> {
    if s.trim().is_empty() || s.trim() == "无" {
        return Ok(None);
    }
    rgb(s).map(Some)
}
fn dialog(
    editor: Entity<Editor>,
    figure: Figure,
    edit: bool,
    name: &'static str,
    w: &mut Window,
    cx: &mut App,
) {
    let revision = editor.read(cx).revision();
    let selection = editor.read(cx).selection();
    let apply = move |f: Figure, w: &mut Window, cx: &mut App| -> Result<(), String> {
        let ed = editor.read(cx);
        if ed.revision() != revision || ed.selection() != selection {
            return Err("位置已改变，请重新选择。".into());
        }
        let (width, height) = if edit {
            let picture = ed.selected_picture().ok_or("请先选择图形。")?;
            (picture.width, picture.height)
        } else {
            f.size()
        };
        let data = f
            .picture(width, height)
            .ok_or("请检查字号、文本长度或图表数据。饼图需要非负值且合计大于零。")?;
        editor.update(cx, |e, cx| {
            if edit {
                e.replace_picture(data, w, cx);
            } else {
                e.insert_picture(data, w, cx);
            }
        });
        Ok(())
    };
    match figure {
        Figure::Shape {
            kind,
            text,
            fill,
            border,
            ink,
            points,
        } => {
            let hex =
                |color: Option<u32>| color.map_or_else(|| "无".to_owned(), |v| format!("#{v:06X}"));
            crate::entry::open(
                name,
                [
                    ("文字（用 \\n 换行）", text.replace('\n', "\\n")),
                    ("字号（磅）", points.to_string()),
                    ("文字颜色", hex(Some(ink))),
                    ("填充颜色或“无”", hex(fill)),
                    ("轮廓颜色或“无”", hex(border)),
                ],
                w,
                cx,
                move |v, w, cx| {
                    let points = v[1].trim().parse::<f32>().map_err(|_| "请填写字号。")?;
                    if !(3.0..=160.).contains(&points) {
                        return Err("字号范围为 3 至 160 磅。".into());
                    }
                    apply(
                        Figure::Shape {
                            kind,
                            text: v[0].replace("\\n", "\n"),
                            points: (points * 2.).round() / 2.,
                            ink: rgb(&v[2])?,
                            fill: optional(&v[3])?,
                            border: optional(&v[4])?,
                        },
                        w,
                        cx,
                    )
                },
            );
        }
        Figure::Chart {
            kind,
            title,
            values,
        } => {
            let source = values
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("；");
            crate::entry::open(
                name,
                [("图表标题", title), ("项目=数值，用分号分隔", source)],
                w,
                cx,
                move |v, w, cx| {
                    apply(
                        Figure::Chart {
                            kind,
                            title: v[0].clone(),
                            values: Figure::parse_values(&v[1])?,
                        },
                        w,
                        cx,
                    )
                },
            );
        }
    }
}
