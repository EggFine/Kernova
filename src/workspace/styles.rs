//! 样式: the pane beside the document that lists its styles, gives them to
//! the selection and leads to changing them, as Word's pane of that name
//! does, and the dialog that makes and changes one.

pub(super) mod describe;
mod dialog;
mod list;
#[cfg(test)]
mod tests;

pub(crate) use list::StylePaneLook;

use super::Workspace;
use crate::state;
use describe::describe;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Color, StyleId, StyleKind, Styles};
use kernova_editor::layout::to_hsla;
use kernova_editor::legible::legible;
use kernova_editor::{Editor, EditorEvent};
use list::{Listed, Row, rows};
use neo_ui::split::{Split, SplitAxis, SplitEvent, SplitPane, SplitState};
use neo_ui::{
    Button, Checkbox, ContextMenuExt as _, DropdownMenu as _, HoverRow, Menu, MenuItem, RowSurface,
    SmoothUniformListExt as _, SmoothUniformScroll, more_button, track_open_row,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops;
use std::rc::Rc;

actions!(kernova_styles, [ToggleStylePane]);

/// How wide the pane is at first, at least and at most, and how narrow it
/// may make the document.
const WIDTH: f32 = 264.;
const LEAST: f32 = 208.;
const MOST: f32 = 420.;
const DOCUMENT: f32 = 320.;

/// The largest text a style's name shows in, in pixels.
const LARGEST: f32 = 20.;

/// The pane, while it is open.
pub(super) struct StylePane {
    workspace: WeakEntity<Workspace>,
    editor: Entity<Editor>,
    rows: Vec<Row>,
    /// What the rows were made from.
    styles: Styles,
    used: Rc<BTreeSet<StyleId>>,
    look: StylePaneLook,
    /// The styles at the cursor: the text's own first, if it has one.
    at_cursor: Vec<StyleId>,
    /// The focus of each row that had it. One of the rows is a Tab stop, and
    /// the arrow keys go on from there.
    focus: BTreeMap<StyleId, FocusHandle>,
    stop: Option<StyleId>,
    /// The row whose menu is open.
    open_menu: Option<StyleId>,
    scroll: SmoothUniformScroll,
    /// The rows drawn last: only those in sight are.
    drawn: ops::Range<usize>,
    split: Entity<SplitState>,
    _subscriptions: [Subscription; 2],
}

impl StylePane {
    fn new(workspace: &Workspace, cx: &mut Context<Self>, owner: WeakEntity<Workspace>) -> Self {
        let editor = workspace.editor.clone();
        let look = state::current(cx).styles;
        let width = look.width.unwrap_or(WIDTH).clamp(LEAST, MOST);
        let split = cx.new(|_| {
            SplitState::new(SplitAxis::Horizontal)
                .pane(SplitPane::new().min(px(DOCUMENT)).grows())
                .pane(
                    SplitPane::new()
                        .size(px(width))
                        .min(px(LEAST))
                        .max(px(MOST)),
                )
        });
        let resized = cx.subscribe(&split, |this, split, event, cx| {
            if let SplitEvent::Resized { .. } = event
                && let Some(width) = split.read(cx).size(1)
            {
                this.change_look(|look| look.width = Some(f32::from(width)), cx);
            }
        });
        let changed = cx.subscribe(&editor, |this, _, event, cx| match event {
            EditorEvent::Edited => this.follow(true, cx),
            EditorEvent::SelectionChanged => this.follow(false, cx),
            _ => {}
        });
        let mut pane = StylePane {
            workspace: owner,
            editor,
            rows: Vec::new(),
            styles: Styles::empty(),
            used: Rc::default(),
            look,
            at_cursor: Vec::new(),
            focus: BTreeMap::new(),
            stop: None,
            open_menu: None,
            scroll: SmoothUniformScroll::new(),
            drawn: 0..0,
            split,
            _subscriptions: [resized, changed],
        };
        pane.follow(true, cx);
        pane
    }

    /// Follows a change of the document, or of the selection alone.
    fn follow(&mut self, is_edit: bool, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let mut at_cursor: Vec<StyleId> = editor.character_style().into_iter().collect();
        at_cursor.push(editor.formatting().style);
        let moved = at_cursor != self.at_cursor;
        let mut changed = false;
        if is_edit {
            let used = editor.styles_used();
            if *editor.document().styles() != self.styles {
                self.styles = editor.document().styles().clone();
                changed = true;
            }
            changed |= used != self.used;
            self.used = used;
        }
        if !moved && !changed {
            return;
        }
        self.at_cursor = at_cursor;
        self.list(cx);
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        let doc = self.editor.read(cx).document();
        self.rows = rows(doc, self.look, &self.used, &self.at_cursor);
        let is_there = |id: &StyleId| self.rows.iter().any(|row| row.id == *id);
        self.focus.retain(|id, _| is_there(id));
        self.stop = self.stop.take().filter(is_there);
        cx.notify();
    }

    fn change_look(&mut self, change: impl FnOnce(&mut StylePaneLook), cx: &mut Context<Self>) {
        change(&mut self.look);
        let look = self.look;
        state::update(cx, |state| state.styles = look);
        self.list(cx);
    }

    /// The style marked as the one at the cursor.
    fn current(&self) -> Option<&StyleId> {
        self.at_cursor.first()
    }

    /// The row that Tab goes to.
    fn tab_stop(&self) -> Option<&StyleId> {
        let stop = self.stop.as_ref().or(self.current());
        stop.or(self.rows.first().map(|row| &row.id))
    }

    /// The row that has the focus.
    fn focused(&self, window: &Window) -> Option<usize> {
        self.rows.iter().position(|row| {
            let focus = self.focus.get(&row.id);
            focus.is_some_and(|focus| focus.is_focused(window))
        })
    }

    /// Puts the focus on the row `steps` from the one that has it, or on the
    /// first or the last.
    fn step(&mut self, steps: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let at = self
            .focused(window)
            .unwrap_or(0)
            .saturating_add_signed(steps)
            .min(last);
        self.focus_row(at, window, cx);
    }

    fn focus_row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(at) else {
            return;
        };
        self.stop = Some(row.id.clone());
        let focus = self.focus.entry(row.id.clone());
        let focus = focus.or_insert_with(|| cx.focus_handle()).clone();
        window.focus(&focus, cx);
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Puts the focus on the row that Tab goes to.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stop = self.tab_stop().cloned();
        let at = self
            .rows
            .iter()
            .position(|row| Some(&row.id) == stop.as_ref());
        self.focus_row(at.unwrap_or(0), window, cx);
    }

    fn pressed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        match key.key.as_str() {
            "up" => self.step(-1, window, cx),
            "down" => self.step(1, window, cx),
            "pageup" => self.step(-10, window, cx),
            "pagedown" => self.step(10, window, cx),
            "home" => self.focus_row(0, window, cx),
            "end" => self.focus_row(self.rows.len().saturating_sub(1), window, cx),
            "escape" => self.back_to_text(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn back_to_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.editor.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn apply(&mut self, id: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.use_style(id, window, cx));
        self.back_to_text(window, cx);
    }

    /// The commands for one style.
    fn commands(this: &WeakEntity<Self>, row: &Row, menu: Menu, cx: &App) -> Menu {
        let Some(pane) = this.upgrade() else {
            return menu;
        };
        let editor = pane.read(cx).editor.clone();
        let uses = editor.read(cx).count_uses(&row.id);
        let (id, title, is_quick) = (row.id.clone(), row.title.clone(), row.is_quick);
        let on_editor = |f: fn(&mut Editor, &StyleId, &mut Window, &mut Context<Editor>)| {
            let (editor, id) = (editor.clone(), id.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| f(editor, &id, window, cx));
                let focus = editor.focus_handle(cx);
                window.focus(&focus, cx);
            }
        };
        let workspace = pane.read(cx).workspace.clone();
        let changed = id.clone();
        let change = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.modify_style(&changed, window, cx)
            });
        };
        let where_used = match uses {
            0 => "没有用到".to_owned(),
            uses => format!("转到用它的地方（共 {uses} 处）"),
        };
        menu.item(
            MenuItem::new(format!("更新“{title}”以匹配所选内容"))
                .on_click(on_editor(Editor::match_style_to_selection)),
        )
        .item(MenuItem::new("修改…").on_click(change))
        .separator()
        .item(
            MenuItem::new(where_used)
                .disabled(uses == 0)
                .on_click(on_editor(Editor::go_to_style)),
        )
        .separator()
        .item(
            MenuItem::new(match is_quick {
                true => "从样式库中删除",
                false => "添加到样式库",
            })
            .on_click(on_editor(|editor, id, window, cx| {
                let Some(mut style) = editor.document().styles().get(id).cloned() else {
                    return;
                };
                let mut listing = style.listing();
                listing.quick = !listing.quick;
                style.listing = Some(listing);
                editor.put_style(style, false, window, cx);
            })),
        )
    }

    fn row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let row = self.rows[at].clone();
        let id = row.id.clone();
        let is_current = self.current() == Some(&id);
        let is_stop = self.tab_stop() == Some(&id);
        let focus = self.focus.entry(id.clone());
        let focus = focus.or_insert_with(|| cx.focus_handle()).clone();
        let name = SharedString::from(format!("style-{}", id.as_str()));
        let element = HoverRow::new(("style-row", at), window, cx)
            .surface(RowSurface::Page)
            .selected(is_current)
            .track_focus(&focus.tab_stop(is_stop))
            .role(Role::ListItem)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.rows.len());
        let hover = element.hover_state();
        let menu_is_open = self.open_menu.as_ref() == Some(&id);
        let theme = cx.theme();
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        let grounds = [theme.background, theme.accent];
        let title = div().flex_1().min_w_0().truncate().child(row.title.clone());
        let title = match self.look.preview {
            true => {
                let workspace = self.workspace.upgrade();
                let family = workspace.map(|workspace| {
                    let fonts = &workspace.read(cx).format.fonts;
                    let theme = &self.editor.read(cx).document().theme().fonts;
                    let family = row.run.font_family_east_asia.as_deref();
                    fonts.east_asian(family.map(|family| theme.resolve(family)))
                });
                let size = row.run.font_size.unwrap_or(10.5) * 96. / 72.;
                let color = row.run.color.filter(|color| *color != Color::BLACK);
                let color = color.map_or(foreground, |color| {
                    (grounds.iter()).fold(to_hsla(color), |color, ground| legible(color, *ground))
                });
                title
                    .when_some(family, |title, family| title.font_family(family))
                    .text_size(px(size.clamp(12., LARGEST)))
                    .text_color(color)
                    .when(row.run.bold == Some(true), |title| {
                        title.font_weight(FontWeight::BOLD)
                    })
                    .when(row.run.italic == Some(true), |title| title.italic())
                    .when(row.run.underline == Some(true), |title| title.underline())
                    .when(row.run.strikethrough == Some(true), |title| {
                        title.line_through()
                    })
            }
            false => title.text_sm(),
        };
        let (mark, kind) = match row.kind {
            StyleKind::Paragraph => ("¶", "段落样式"),
            StyleKind::Character => ("a", "字符样式"),
        };
        let said = {
            let editor = self.editor.clone();
            let id = id.clone();
            move |cx: &App| {
                let doc = editor.read(cx).document();
                let style = doc.styles().get(&id);
                style.map_or_else(String::new, |style| describe(doc, style))
            }
        };
        let label = format!("{}，{kind}", row.title);
        let this = cx.entity().downgrade();
        let commands = {
            let (this, row) = (this.clone(), row.clone());
            move |menu: Menu, _: &mut Window, cx: &mut App| Self::commands(&this, &row, menu, cx)
        };
        let more = more_button(("style-more", at))
            .xsmall()
            .tab_stop(false)
            .accessibility_label(format!("“{}”的命令", row.title))
            .dropdown_menu_with_anchor(Anchor::TopRight, commands.clone())
            .on_open_change({
                let id = id.clone();
                cx.listener(move |this, open: &bool, _, cx| {
                    track_open_row(&mut this.open_menu, id.clone(), *open);
                    cx.notify();
                })
            });
        let shows_more = hover.hovered || menu_is_open;
        let tall = if self.look.preview { 2.125 } else { 1.75 };
        let title_said = row.title.clone();
        let content = element
            .h(rems(tall))
            .w_full()
            .pl_2()
            .pr_1()
            .gap_2()
            .aria_label(label)
            .on_click(cx.listener(move |this, _, window, cx| this.apply(id.clone(), window, cx)))
            .child(title)
            .child(
                h_flex()
                    .flex_none()
                    .w_6()
                    .justify_center()
                    .text_sm()
                    .text_color(muted)
                    .map(|end| match shows_more {
                        true => end.child(more),
                        false => end.child(mark),
                    }),
            );
        div()
            .id(name)
            .w_full()
            .child(content)
            .tooltip(move |window, cx| {
                let (title, said) = (title_said.clone(), said(cx));
                neo_ui::tooltip(format!("{title}（{kind}）\n{said}"))(window, cx)
            })
            .test_support()
            .context_menu(commands)
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.workspace.clone();
        h_flex()
            .flex_none()
            .w_full()
            .pl_3()
            .pr_1p5()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("样式"),
            )
            .child(
                Button::new("new-style")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .accessibility_label("新建样式")
                    .tooltip("按所选内容的格式新建样式")
                    .on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |workspace, cx| {
                            workspace.new_style(StyleKind::Paragraph, window, cx)
                        });
                    }),
            )
            .child(self.look_menu(cx))
            .child(
                Button::new("close-styles")
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label("关闭样式窗格")
                    .tooltip("关闭 (Ctrl+Alt+Shift+S)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let workspace = this.workspace.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = workspace.update(cx, |workspace, cx| {
                                workspace.show_styles(false, window, cx)
                            });
                        });
                    })),
            )
    }

    /// Which styles are listed, and in what order.
    fn look_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let this = cx.entity().downgrade();
        Button::new("styles-listed")
            .ghost()
            .small()
            .icon(IconName::ListFilter)
            .accessibility_label("选择要显示的样式")
            .tooltip("选择要显示的样式")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let set = |change: fn(&mut StylePaneLook, Listed), listed: Listed| {
                    let this = this.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            this.change_look(|look| change(look, listed), cx)
                        });
                    }
                };
                let listed = Listed::ALL.map(|listed| {
                    MenuItem::new(listed.title())
                        .checked(look.listed == listed)
                        .on_click(set(|look, listed| look.listed = listed, listed))
                });
                let order = [("按推荐的次序", false), ("按名称", true)];
                let order = order.map(|(title, by_name)| {
                    let item = MenuItem::new(title).checked(look.by_name == by_name);
                    match by_name {
                        true => item.on_click(set(|look, _| look.by_name = true, look.listed)),
                        false => item.on_click(set(|look, _| look.by_name = false, look.listed)),
                    }
                });
                menu.label("显示")
                    .items(listed)
                    .separator()
                    .label("排列")
                    .items(order)
            })
    }
}

impl Render for StylePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = uniform_list(
            "style-rows",
            self.rows.len(),
            cx.processor(|this: &mut Self, range: ops::Range<usize>, window, cx| {
                this.drawn = range.clone();
                range.map(|at| this.row(at, window, cx)).collect::<Vec<_>>()
            }),
        );
        // The row with the focus may be scrolled out of sight, and then this
        // hears the keys for it.
        let unseen = self.focused(window).filter(|at| !self.drawn.contains(at));
        let unseen = unseen.and_then(|at| self.focus.get(&self.rows[at].id));
        let unseen = unseen.map(|focus| div().size_0().track_focus(focus));
        let theme = cx.theme();
        let (border, background) = (theme.border, theme.background);
        let clear = HoverRow::new("clear-all-formatting", window, cx)
            .surface(RowSurface::Page)
            .focusable()
            .h(rems(1.75))
            .px_2()
            .text_sm()
            .aria_label("全部清除")
            .on_click(cx.listener(|this, _, window, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.clear_all_formatting(window, cx));
                this.back_to_text(window, cx);
            }))
            .child("全部清除");
        v_flex()
            .id("style-pane")
            .size_full()
            .bg(background)
            .child(self.header(cx))
            .child(
                div().flex_none().w_full().px_1p5().pt_1p5().child(
                    div()
                        .id("clear-all")
                        .child(clear)
                        .tooltip(neo_ui::tooltip("去掉所选内容的格式，回到“正文”")),
                ),
            )
            .child(
                v_flex()
                    .id("style-list")
                    .role(Role::List)
                    .aria_label("样式")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_1p5()
                    .pb_1p5()
                    .on_key_down(cx.listener(Self::pressed))
                    .children(unseen)
                    .child(
                        rows.size_full()
                            .smooth_scrollbar("style-scroll", &self.scroll),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Checkbox::new("preview-styles")
                            .label("显示预览")
                            .checked(self.look.preview)
                            .on_click(cx.listener(|this, preview: &bool, _, cx| {
                                let preview = *preview;
                                this.change_look(|look| look.preview = preview, cx);
                            })),
                    ),
            )
    }
}

impl Workspace {
    /// The keys that open the pane and go into it, or close it from there.
    /// Escape leads back to the text.
    pub(super) fn toggle_style_pane(
        &mut self,
        _: &ToggleStylePane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_in_it =
            (self.style_pane.as_ref()).is_some_and(|pane| pane.read(cx).focused(window).is_some());
        self.show_styles(!is_in_it, window, cx);
        if let Some(pane) = self.style_pane.clone() {
            pane.update(cx, |pane, cx| pane.enter(window, cx));
        }
    }

    pub(super) fn shows_styles(&self) -> bool {
        self.style_pane.is_some()
    }

    /// Opens the pane or closes it, with the focus in the text.
    pub(super) fn show_styles(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            self.style_pane = None;
        } else if self.style_pane.is_none() {
            let owner = cx.entity().downgrade();
            self.style_pane = Some(cx.new(|cx| StylePane::new(self, cx, owner)));
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// The document with the pane beside it, while that is open.
    pub(super) fn beside_styles(&self, document: AnyElement, cx: &App) -> AnyElement {
        match &self.style_pane {
            Some(pane) => Split::new("style-split", &pane.read(cx).split)
                .pane(document)
                .named_pane("样式", pane.clone())
                .size_full()
                .into_any_element(),
            None => document,
        }
    }
}
