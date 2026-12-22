//! 让别的 AI 工具连进来, in 设置 → AI 助手: the switch, who is connected or
//! why nobody can be, and what to add to a tool so that it finds Kernova.

use super::{Listening, allow, allowed, hub};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_mcp::setup::Agent;
use neo_look::{BODY, CAPTION};
use neo_ui::settings::SettingRow;
use neo_ui::{CopyButton, Segmented, Switch, separator};
use std::path::PathBuf;

pub(crate) struct AgentSettings {
    /// The tool whose set-up shows.
    tool: Agent,
    /// This program, which the tools start.
    program: PathBuf,
}

/// How the line under the switch looks.
enum Tone {
    Good,
    Quiet,
    Problem,
}

impl AgentSettings {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        if let Some(hub) = hub(cx) {
            super::listen(&hub, cx);
            cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        }
        let fallback = if cfg!(windows) {
            "Kernova.exe"
        } else {
            "kernova"
        };
        AgentSettings {
            tool: Agent::ClaudeCode,
            program: std::env::current_exe().unwrap_or_else(|_| fallback.into()),
        }
    }

    /// Who is connected, or why nobody can be and what to do about it.
    fn status(&self, cx: &App) -> (Tone, SharedString) {
        let Some(hub) = hub(cx) else {
            return (Tone::Quiet, "现在没有工具连着。".into());
        };
        let hub = hub.read(cx);
        let names = hub.names();
        match &hub.listening {
            Listening::Elsewhere => (
                Tone::Problem,
                "电脑上还开着另一个 Kernova，工具连的是那一个。关掉它，再回到这个窗口就能连。"
                    .into(),
            ),
            Listening::Failed(why) => (
                Tone::Problem,
                format!("工具现在连不进来，重新打开 Kernova 试试。系统给的原因：{why}").into(),
            ),
            _ if names.is_empty() => (Tone::Quiet, "现在没有工具连着。".into()),
            _ => (Tone::Good, format!("{} 已连接", names.join("、")).into()),
        }
    }

    fn status_line(&self, cx: &App) -> impl IntoElement {
        let (tone, said) = self.status(cx);
        let theme = cx.theme();
        let (icon, colour) = match tone {
            Tone::Good => (IconName::CircleCheck, theme.success),
            Tone::Quiet => (IconName::Plug, theme.muted_foreground),
            Tone::Problem => (IconName::TriangleAlert, theme.warning),
        };
        let quiet = matches!(tone, Tone::Quiet);
        h_flex()
            .items_start()
            .gap_2()
            .text_size(BODY)
            .child(
                Icon::new(icon)
                    .size_4()
                    .mt(rems(0.125))
                    .flex_shrink_0()
                    .text_color(colour),
            )
            .child(
                div()
                    .id("agents-status")
                    .min_w_0()
                    .when(quiet, |line| line.text_color(theme.muted_foreground))
                    .child(said.clone())
                    .aria_label(said)
                    .test_support(),
            )
    }

    /// What to add to the tool chosen, and where.
    fn set_up(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let chosen = Agent::ALL.iter().position(|each| *each == self.tool);
        let tools = Agent::ALL
            .into_iter()
            .fold(Segmented::new("agents-tool"), |tools, tool| {
                tools.child(tool.name())
            })
            .selected_index(chosen.unwrap_or(0))
            .on_click(move |index: &usize, _, cx| {
                if let Some(tool) = Agent::ALL.get(*index).copied() {
                    let _ = this.update(cx, |this, cx| {
                        this.tool = tool;
                        cx.notify();
                    });
                }
            });
        let config: SharedString = self.tool.config(&self.program).into();
        let theme = cx.theme();
        let name = self.tool.name();
        v_flex()
            .w_full()
            .gap_3()
            .child(
                SettingRow::new("第一次用，先在工具里加上 Kernova")
                    .note("加好以后，在它的新对话里就能用。")
                    .control(tools)
                    .stacked(),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_size(CAPTION)
                            .text_color(theme.muted_foreground)
                            .child(where_to(self.tool)),
                    )
                    .child(
                        CopyButton::new("agents-copy", config.clone())
                            .label("复制")
                            .accessibility_label(format!("复制 {name} 的设置")),
                    ),
            )
            .child(
                div()
                    .id("agents-config")
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(neo_look::radius_md(cx))
                    .bg(theme.muted)
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .child(config)
                    .test_support(),
            )
    }
}

/// Where the text goes.
fn where_to(tool: Agent) -> &'static str {
    match tool {
        Agent::ClaudeCode => "在终端里运行：",
        Agent::Codex => "加到 ~/.codex/config.toml 里：",
        Agent::Antigravity => "加到 ~/.gemini/config/mcp_config.json 的 mcpServers 里：",
    }
}

impl Render for AgentSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = allowed(cx);
        let wide = window.viewport_size().width >= window.rem_size() * 46.;
        v_flex()
            .id("agents")
            .w_full()
            .gap_6()
            .child(separator(cx))
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        SettingRow::new("让别的 AI 工具连进来")
                            .note(
                                "Claude Code、Codex 这类工具能读写你在 Kernova 里打开的文件，\
                                 每次修改都能撤销。",
                            )
                            .control(
                                Switch::new("agents-allowed")
                                    .checked(on)
                                    .accessibility_label("让别的 AI 工具连进来")
                                    .on_click(|on: &bool, _, cx| allow(*on, cx)),
                            )
                            .wide(wide),
                    )
                    .when(on, |row| row.child(self.status_line(cx))),
            )
            .when(on, |page| page.child(self.set_up(cx)))
    }
}
