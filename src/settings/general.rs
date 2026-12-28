//! 常规: whose name comments and tracked changes made here have, as Word's
//! 选项 has 用户名 and 缩写 on its own 常规, and what typing in a sheet does
//! beside the cell typed into.

use crate::author;
use crate::state;
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::*;
use neo_ui::settings::SettingRow;
use neo_ui::{Input, Switch, separator};

/// The most characters initials have, as in Word.
const INITIALS: usize = 9;

pub(super) struct GeneralForm {
    name: Entity<InputState>,
    initials: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl GeneralForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chosen = state::current(cx).author;
        let input = |value: Option<String>, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.unwrap_or_default()))
        };
        let name = input(chosen.name, window, cx);
        let initials = input(chosen.initials, window, cx);
        let subscriptions = [&name, &initials].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.keep(window, cx);
                }
            })
        });
        let form = GeneralForm {
            name,
            initials,
            _subscriptions: subscriptions,
        };
        form.show_usual(window, cx);
        form
    }

    #[cfg(test)]
    pub(super) fn field(&self, initials: bool) -> Entity<InputState> {
        match initials {
            true => self.initials.clone(),
            false => self.name.clone(),
        }
    }

    /// Keeps what the fields say. An empty one goes back to the usual.
    fn keep(&self, window: &mut Window, cx: &mut Context<Self>) {
        let said = |field: &Entity<InputState>| {
            let said = field.read(cx).value().trim().to_owned();
            (!said.is_empty()).then_some(said)
        };
        let chosen = author::AuthorPrefs {
            name: said(&self.name),
            initials: said(&self.initials).map(|said| said.chars().take(INITIALS).collect()),
        };
        state::update(cx, |state| state.author = chosen);
        self.show_usual(window, cx);
        cx.refresh_windows();
    }

    /// Shows in an empty field what there is without it.
    fn show_usual(&self, window: &mut Window, cx: &mut Context<Self>) {
        let usual = [
            (&self.name, author::account_name()),
            (&self.initials, author::me(cx).initials()),
        ];
        for (field, usual) in usual {
            field.update(cx, |field, cx| field.set_placeholder(usual, window, cx));
        }
    }
}

impl Render for GeneralForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // As the settings' own pages do, a name and its control share a line
        // where there is room.
        let wide = window.viewport_size().width >= window.rem_size() * 46.;
        let field = |field: &Entity<InputState>, said: &'static str| {
            div()
                .w(rems(16.))
                .child(Input::new(field).accessibility_label(said))
        };
        v_flex()
            .id("general-form")
            .w_full()
            .gap_6()
            .child(
                SettingRow::new("用户名")
                    .note("你写的批注和修订会带上这个名字，别人打开文件时看得到。不填就用这台电脑的账户名。")
                    .control(field(&self.name, "用户名"))
                    .wide(wide),
            )
            .child(
                SettingRow::new("缩写")
                    .note("显示在批注的头像里。不填就从用户名里取。")
                    .control(field(&self.initials, "缩写"))
                    .wide(wide),
            )
            .child(separator(cx))
            .child(SettingRow::new("文件快捷键")
                .note("自定义新建、保存和另存为。可填 Ctrl+Alt+S 或 F8，重启后生效。")
                .control(neo_ui::Button::new("custom-keys").outline().label("自定义").on_click(|_,w,cx|crate::shortcuts::edit(w,cx))).wide(wide))
            .child(SettingRow::new("内容插件")
                .note("从本地 JSON 添加文档模板和文字片段。不会运行脚本。")
                .control(neo_ui::Button::new("install-extension").outline().label("安装插件").on_click(|_,w,cx|crate::extensions::install(w,cx))).wide(wide))
            .children(state::current(cx).extensions.into_iter().enumerate().map(|(i,ext)|{
                let name=ext.name.clone();
                SettingRow::new(ext.name).note(format!("{} 个模板，{} 条文字片段",ext.templates.len(),ext.snippets.len()))
                    .control(neo_ui::Button::new(format!("remove-addon-{i}")).ghost().label("移除").on_click(move|_,_,cx|{
                        state::update(cx,|s|s.extensions.retain(|e|e.name!=name));cx.refresh_windows();
                    })).wide(wide)
            }))
            .child(
                SettingRow::new("表格接着往下带格式和公式")
                    .note("在表格下面或右边接着输入时，格式跟前面几格一样；这一行填齐以后，自动补上同一列的公式。")
                    .control(
                        Switch::new("tables-go-on")
                            .checked(state::current(cx).typing.tables_go_on)
                            .accessibility_label("表格接着往下带格式和公式")
                            .on_click(|on: &bool, _, cx| {
                                let on = *on;
                                state::update(cx, |state| state.typing.tables_go_on = on);
                                cx.refresh_windows();
                            }),
                    )
                    .wide(wide),
            )
    }
}
