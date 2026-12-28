//! 插入: 页面, 表格, 插图, 链接 and 页眉和页脚, as Word lays them out.

use super::home::workspace_button;
use super::{EditorCommand, Small, group};
use crate::workspace::{InsertLink, InsertPicture, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_editor::Formatting;
use neo_ui::Popover;
use neo_ui::ribbon::{RibbonButton, RibbonGroup};

/// The rows and columns the insert-table grid offers, as Word's does.
const TABLE_GRID: (usize, usize) = (8, 10);

impl Workspace {
    pub(super) fn insert_groups(
        &mut self,
        formatting: &Formatting,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let page_break: EditorCommand = |e, w, cx| e.insert_page_break_action(w, cx);
        vec![
            group("pages", "页面", IconName::FilePlus).child(self.large_button(
                Small {
                    id: "insert-page-break",
                    icon: IconName::SeparatorHorizontal,
                    label: "分页",
                    tooltip: "插入分页符 (Ctrl+Enter)",
                },
                page_break,
                cx,
            )),
            group("tables", "表格", IconName::Table).child(self.table_picker(formatting, cx)),
            group("illustrations", "插图", IconName::Image)
                .child(workspace_button(
                    "insert-picture",
                    IconName::ImagePlus,
                    "图片",
                    "插入图片…",
                    cx,
                    |this, window, cx| this.choose_picture(&InsertPicture, window, cx),
                ))
                .child(self.figure_menu()),
            group("links", "链接", IconName::Link).child(workspace_button(
                "insert-link",
                IconName::Link,
                "链接",
                "添加超链接 (Ctrl+K)",
                cx,
                |this, window, cx| this.insert_link(&InsertLink, window, cx),
            )),
            self.page_text_group(cx),
            self.academic_group(cx),
        ]
    }

    /// The insert-table button and its grid: pointing at a square picks a
    /// table that size, clicking inserts it.
    fn table_picker(&self, formatting: &Formatting, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.format.table_picker_open;
        let (rows, columns) = self.format.table_size;
        let theme = cx.theme();
        let squares = (0..TABLE_GRID.0).map(|row| {
            h_flex()
                .gap(px(2.))
                .children((0..TABLE_GRID.1).map(|column| {
                    let size = (row + 1, column + 1);
                    let picked = row < rows && column < columns;
                    KitButton::new(ElementId::NamedInteger(
                        "table-size".into(),
                        (row * TABLE_GRID.1 + column) as u64,
                    ))
                    .ghost()
                    .p_0()
                    .size(px(16.))
                    .child(
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(if picked { theme.primary } else { theme.border })
                            .bg(if picked {
                                theme.primary.opacity(0.25)
                            } else {
                                theme.background
                            }),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.format.table_size != size {
                            this.format.table_size = size;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.format.table_picker_open = false;
                        this.format.table_size = (0, 0);
                        this.editor.update(cx, |editor, cx| {
                            editor.insert_table(size.0, size.1, window, cx)
                        });
                        this.focus_editor(window, cx);
                    }))
                }))
        });
        let title = if rows == 0 {
            "插入表格".to_owned()
        } else {
            format!("{rows} 行 × {columns} 列")
        };
        Popover::new("insert-table")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.format.table_picker_open = *open;
                this.format.table_size = (0, 0);
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("insert-table-button", IconName::Table, "表格")
                    .caret()
                    .tooltip(if formatting.table.is_some() {
                        "表格里不能再插入表格"
                    } else {
                        "添加表格"
                    })
                    .disabled(formatting.table.is_some())
                    .selected(open),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(div().pb_1().text_sm().child(title))
                    .children(squares),
            )
    }
}

impl Workspace {
    fn academic_group(&self, cx: &App) -> RibbonGroup {
        use kernova_document::scholar::{Content, NoteSpan};
        use neo_ui::{DropdownMenu as _, MenuItem};
        let mut g = group("academic", "公式和引用", IconName::FileText);
        let weak = self.editor.downgrade();
        let plugins = crate::state::current(cx).extensions;
        if plugins.iter().any(|p| !p.snippets.is_empty()) {
            g = g.child(
                RibbonButton::new("plugin-snippets", IconName::BookOpen, "片段")
                    .caret()
                    .dropdown_menu(move |mut menu, _, _| {
                        for ext in &plugins {
                            for (name, content) in &ext.snippets {
                                let content = content.clone();
                                let weak = weak.clone();
                                menu = menu.item(
                                    MenuItem::new(format!("{} · {name}", ext.name)).on_click(
                                        move |_, window, cx| {
                                            let _ = weak.update(cx, |editor, cx| {
                                                if editor.selected_picture().is_some() {
                                                    return;
                                                }
                                                let selection = editor.selection();
                                                let selected = if selection.anchor == selection.head
                                                {
                                                    String::new()
                                                } else {
                                                    let Ok(fragment) = editor
                                                        .document()
                                                        .copy_fragment(selection.range())
                                                    else {
                                                        return;
                                                    };
                                                    fragment
                                                        .iter()
                                                        .map(|p| p.text())
                                                        .collect::<Vec<_>>()
                                                        .join("\n")
                                                };
                                                editor.insert(
                                                    &crate::extensions::expand(&content, &selected),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                );
                            }
                        }
                        menu
                    }),
            );
        }
        for (id, title, options) in [
            (
                "formula-menu",
                "公式",
                &[
                    "分式",
                    "根式",
                    "上标幂",
                    "上下标",
                    "求和",
                    "积分",
                    "矩阵",
                    "嵌套公式",
                    "编辑选中公式",
                ][..],
            ),
            (
                "source-menu",
                "引用",
                &["插入引文", "生成参考文献", "脚注", "尾注", "编辑选中注释"][..],
            ),
        ] {
            let weak = self.editor.downgrade();
            g = g.child(
                RibbonButton::new(id, IconName::FileText, title)
                    .caret()
                    .dropdown_menu(move |m, _, cx| {
                        let has_eq=weak.upgrade().is_some_and(|e|e.read(cx).selected_equation().is_some());
                        let has_note=weak.upgrade().is_some_and(|e|e.read(cx).selected_note().is_some());
                        options.iter().copied().fold(m, |menu, option| {
                            let editor = weak.clone();
                            menu.item(MenuItem::new(option).disabled((option=="编辑选中注释"&&!has_note)||(option=="编辑选中公式"&&!has_eq)).on_click(move |_, w, cx| {
                                let Some(ed) = editor.upgrade() else { return };
                                if formula_dialog(option, &ed, w, cx) { return; }
                                if option=="编辑选中注释"{
                                    let Some((range,end,text))=ed.read(cx).selected_note() else{return;};
                                    let revision=ed.read(cx).revision();
                                    crate::entry::open(if end{"编辑尾注"}else{"编辑脚注"},[("注释正文，可用 **粗体**、*斜体*、__下划线__",text.clone())],w,cx,move|v,w,cx|{
                                        if v[0]==text{return Ok(());}
                                        let spans=NoteSpan::parse(&v[0]);
                                        if spans.iter().all(|s|s.text.trim().is_empty()){return Err("请填写注释正文。".into())}
                                        if ed.read(cx).revision()!=revision||ed.read(cx).selected_note()!=Some((range,end,text.clone())){
                                            return Err("文档已改变，请重新选择注释。".into());
                                        }
                                        if !ed.update(cx,|e,cx|e.revise_note(range,end,spans,w,cx)){return Err("无法修改此注释。".into());}
                                        Ok(())
                                    });
                                    return;
                                }
                                if option == "生成参考文献" {
                                    ed.update(cx, |e, cx| e.bibliography(w, cx));
                                    return;
                                }
                                let add = move |values: &[String], w: &mut Window, cx: &mut App| {
                                    if values.iter().any(|s| s.trim().is_empty()) {
                                        return Err("请填写所有内容。".into());
                                    }
                                    let first = values[0].clone();
                                    let item = match option {
                                        "分式" => Content::Fraction {
                                            top: first,
                                            bottom: values[1].clone(),
                                        },
                                        "上标幂" => Content::Power {
                                            base: first,
                                            exponent: values[1].clone(),
                                        },
                                        "根式" => Content::Radical(first),
                                        "插入引文" => Content::Reference {
                                            author: first,
                                            title: values[1].clone(),
                                            year: values[2].clone(),
                                        },
                                        _ => {
                                            let spans = NoteSpan::parse(&first);
                                            if spans.is_empty() {
                                                return Err("请填写注释正文。".into());
                                            }
                                            Content::Note {
                                                end: option == "尾注",
                                                spans,
                                            }
                                        }
                                    };
                                    ed.update(cx, |ed, cx| ed.insert_scholar(item, w, cx));
                                    Ok(())
                                };
                                let field = |label| (label, String::new());
                                match option {
                                    "分式" => crate::entry::open(
                                        option,
                                        [field("分子"), field("分母")],
                                        w,
                                        cx,
                                        add,
                                    ),
                                    "上标幂" => crate::entry::open(
                                        option,
                                        [field("底数"), field("指数")],
                                        w,
                                        cx,
                                        add,
                                    ),
                                    "根式" => {
                                        crate::entry::open(option, [field("被开方数")], w, cx, add)
                                    }
                                    "插入引文" => crate::entry::open(
                                        option,
                                        [field("作者"), field("标题"), field("年份")],
                                        w,
                                        cx,
                                        add,
                                    ),
                                    _ => crate::entry::open(
                                        option,
                                        [field("注释正文，可用 **粗体**、*斜体*、__下划线__")],
                                        w,
                                        cx,
                                        add,
                                    ),
                                }
                            }))
                        })
                    }),
            );
        }
        g
    }
}

fn formula_dialog(
    option: &'static str,
    editor: &Entity<kernova_editor::Editor>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let ed = editor.clone();
    let current = ed.read(cx);
    let revision = current.revision();
    let selection = current.selection();
    let mut target = None;
    let source = match option {
        "上下标" => "x_{i}^{2}".to_owned(),
        "求和" => r"\sum_{i=1}^{n}{x_i}".to_owned(),
        "积分" => r"\int_{0}^{1}{x^2 dx}".to_owned(),
        "矩阵" => r"\begin{bmatrix}a&b\\c&d\end{bmatrix}".to_owned(),
        "嵌套公式" => r"\frac{\sqrt{x_1^2+y_1^2}}{2}".to_owned(),
        "编辑选中公式" => {
            let Some((range, tex)) = current.selected_equation() else {
                return true;
            };
            target = Some(range);
            tex
        }
        _ => return false,
    };
    crate::entry::open(
        option,
        [("公式（TeX 子集，花括号内可嵌套公式）", source.clone())],
        window,
        cx,
        move |values, w, cx| {
            if target.is_some() && values[0] == source {
                return Ok(());
            }
            let expr = kernova_document::scholar::Equation::parse(&values[0])?;
            let current = ed.read(cx);
            if current.revision() != revision || current.selection() != selection {
                return Err("文档或选区已改变，请重新选择公式位置。".into());
            }
            if let Some(range) = target {
                if !ed.update(cx, |e, cx| e.revise_equation(range, expr, w, cx)) {
                    return Err("无法修改此公式。".into());
                }
            } else {
                ed.update(cx, |e, cx| e.insert_scholar(expr.content(), w, cx));
            }
            Ok(())
        },
    );
    true
}
