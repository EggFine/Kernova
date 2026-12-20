//! The “连接 AI 智能体” dialog: how to add Kernova to an agent, with the
//! path of this program filled in, and who is connected now.

use super::{ConnectAgents, Workspace};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::*;
use kernova_mcp::setup::Agent;
use std::path::PathBuf;

const UNDO: &str = if cfg!(target_os = "macos") {
    "Cmd+Z"
} else {
    "Ctrl+Z"
};

impl Workspace {
    pub(super) fn connect_agents(
        &mut self,
        _: &ConnectAgents,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let program = std::env::current_exe().unwrap_or_else(|_| {
            PathBuf::from(if cfg!(windows) {
                "Kernova.exe"
            } else {
                "kernova"
            })
        });
        let configs: Vec<(Agent, SharedString)> = Agent::ALL
            .into_iter()
            .map(|agent| (agent, agent.config(&program).into()))
            .collect();
        let workspace = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            // Built on every render, so the status follows agents as they
            // connect and leave.
            let status = workspace
                .upgrade()
                .map(|workspace| connection_status(workspace.read(cx)))
                .unwrap_or_default();
            dialog
                .title("连接 AI 智能体")
                .w(px(560.))
                .child(content(status, &configs, cx))
        });
    }
}

fn connection_status(workspace: &Workspace) -> String {
    if !workspace.mcp.is_listening() {
        return "这个窗口没能开启 MCP，通常是因为另一个 Kernova 窗口已经开启了它；智能体会连接到那个窗口。"
            .into();
    }
    let names = workspace.mcp.client_names();
    if names.is_empty() {
        "目前没有 AI 智能体连接。".into()
    } else {
        format!("已连接：{}", names.join("、"))
    }
}

fn content(status: String, configs: &[(Agent, SharedString)], cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child("Claude Code、Codex 等 AI 智能体可以通过 MCP 读写这个窗口中打开的文档。按下面的方法添加后，在智能体的新会话里就能使用。")
                .child(div().text_color(muted).child(status)),
        )
        .children(
            configs
                .iter()
                .map(|(agent, config)| agent_section(*agent, config.clone(), cx)),
        )
        .child(
            v_flex()
                .gap_1()
                .text_sm()
                .text_color(muted)
                .child(format!(
                    "智能体的每次修改都会立即显示在窗口里，可以用 {UNDO} 逐次撤销；文件仍由你来保存。"
                ))
                .child("没有打开 Kernova 窗口时，智能体会改用无头模式：自己打开、编辑和保存 .kn、.docx、.md 文件。在服务器等没有界面的地方，可以在命令最后加上 --headless，始终用无头模式。"),
        )
}

fn agent_section(agent: Agent, config: SharedString, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .gap_1p5()
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(
                    v_flex()
                        .child(div().font_medium().child(agent.name()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(instruction(agent)),
                        ),
                )
                .child(
                    Clipboard::new(ElementId::Name(format!("copy-{}", agent.id()).into()))
                        .label("复制")
                        .accessibility_label(format!("复制 {} 的配置", agent.name()))
                        .value(config.clone())
                        .small(),
                ),
        )
        .child(
            div()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .bg(theme.muted)
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size)
                .child(config),
        )
}

/// Where the configuration goes.
fn instruction(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "在终端中运行：",
        Agent::Codex => "添加到 ~/.codex/config.toml：",
        Agent::Antigravity => "添加到 ~/.gemini/config/mcp_config.json 的 mcpServers 中：",
    }
}
