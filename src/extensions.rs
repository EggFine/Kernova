//! Local, declarative content extensions. Installation copies a bounded
//! manifest into the profile. No code, external resources or startup hooks.
use crate::state;
use gpui_kit::{App, Window};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extension {
    version: u32,
    pub name: String,
    #[serde(default)]
    pub templates: BTreeMap<String, String>,
    #[serde(default)]
    pub snippets: BTreeMap<String, String>,
}

impl Extension {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > 65536 {
            return Err("插件文件不能超过 64 KiB。".into());
        }
        let ext: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("插件清单格式有误。{e}"))?;
        let count = ext.templates.len() + ext.snippets.len();
        let valid = |s: &str| {
            !s.trim().is_empty() && s.chars().count() <= 32 && !s.chars().any(char::is_control)
        };
        if ext.version != 1 || !valid(&ext.name) || !(1..=32).contains(&count) {
            return Err("需要版本 1、插件名称及 1 到 32 条模板或片段。".into());
        }
        for (name, body) in ext.templates.iter().chain(&ext.snippets) {
            if !valid(name)
                || body.trim().is_empty()
                || body.contains('\0')
                || body.matches("{{selection}}").count() > 1
            {
                return Err("请检查名称和内容。每条片段只能引用一次所选文字。".into());
            }
        }
        Ok(ext)
    }
    fn load(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("请选择本地 JSON 文件。".into());
        }
        let mut bytes = vec![];
        std::fs::File::open(path)
            .and_then(|file| file.take(65537).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        Self::parse(&bytes)
    }
}

pub fn install(window: &mut Window, cx: &mut App) {
    crate::entry::open(
        "安装本地内容插件",
        [("JSON 文件路径", String::new())],
        window,
        cx,
        |values, _, cx| {
            let ext = Extension::load(Path::new(values[0].trim().trim_matches('"')))?;
            let installed = state::current(cx).extensions;
            if installed.iter().any(|other| other.name == ext.name) {
                return Err("已安装同名插件。如需更新，请先移除旧版本。".into());
            }
            if installed.len() >= 16 {
                return Err("最多同时启用 16 个内容插件。".into());
            }
            state::update(cx, |s| s.extensions.push(ext));
            cx.refresh_windows();
            Ok(())
        },
    );
}

pub fn expand(body: &str, selection: &str) -> String {
    let date = jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string();
    body.replace("{{date}}", &date)
        .replacen("{{selection}}", selection, 1)
}

#[test]
fn extensions_are_data_only() {
    let ext = Extension::parse(include_bytes!("../examples/project.json")).unwrap();
    assert_eq!(expand(&ext.snippets["标记待办"], "校对"), "□ 校对");
    assert!(Extension::parse(br#"{"name":"x","version":1,"run":"command"}"#).is_err());
    assert!(Extension::parse(&vec![b' '; 65537]).is_err());
    assert!(
        Extension::parse(
            br#"{"name":"x","version":1,"snippets":{"bad":"{{selection}}{{selection}}"}}"#
        )
        .is_err()
    );
}
