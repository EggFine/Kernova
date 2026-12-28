//! Common file commands use the same configured primary key in all editors.
//! Platform defaults are still used when a setting is absent or invalid.
use crate::state;
use gpui_kit::{Action, App, KeyBinding, Window};
const LABELS: [&str; 3] = ["新建", "保存", "另存为"];
fn defaults() -> [&'static str; 3] {
    if cfg!(target_os = "macos") {
        ["cmd-n", "cmd-s", "cmd-shift-s"]
    } else {
        ["ctrl-n", "ctrl-s", "f12"]
    }
}

fn normalized(input: &str) -> Result<String, String> {
    let input = input.trim().to_ascii_lowercase().replace('+', "-");
    if input.is_empty() {
        return Ok(input);
    }
    let mut parts = input.split('-').collect::<Vec<_>>();
    let key = parts.pop().unwrap_or_default();
    let function = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n) && key == format!("f{n}"));
    let letter = key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric();
    let mods = ["ctrl", "cmd", "alt", "shift"]
        .into_iter()
        .filter(|m| parts.contains(m))
        .collect::<Vec<_>>();
    if mods.len() != parts.len() || (!function && (!letter || !mods.iter().any(|m| *m != "shift")))
    {
        return Err("请输入带 Ctrl、Alt 或 Cmd 的字母、数字组合，或 F1 到 F24。".into());
    }
    let chord = mods.into_iter().chain([key]).collect::<Vec<_>>().join("-");
    if matches!(
        chord.as_str(),
        "alt-f4"
            | "ctrl-f4"
            | "ctrl-w"
            | "cmd-w"
            | "cmd-q"
            | "ctrl-c"
            | "ctrl-v"
            | "ctrl-x"
            | "ctrl-z"
            | "ctrl-y"
            | "ctrl-a"
            | "ctrl-f"
            | "ctrl-p"
            | "ctrl-o"
            | "ctrl-f12"
            | "shift-f12"
    ) {
        return Err(format!("{chord} 已用于常用操作。"));
    }
    Ok(chord)
}
fn checked(values: &[String]) -> Result<[String; 3], String> {
    let mut result = [String::new(), String::new(), String::new()];
    let mut used = std::collections::HashSet::new();
    for (i, value) in values.iter().enumerate() {
        let chord = normalized(value)?;
        let effective = if chord.is_empty() {
            defaults()[i]
        } else {
            chord.as_str()
        };
        if !used.insert(effective.to_owned()) {
            return Err(format!("快捷键重复，{}。", effective));
        }
        result[i] = chord;
    }
    Ok(result)
}

pub fn binding<A: Action + Clone>(index: usize, action: A, context: &str, cx: &App) -> KeyBinding {
    let fallback = KeyBinding::new(defaults()[index], action.clone(), Some(context));
    let custom = state::current(cx).shortcuts;
    if custom[index].is_empty() || checked(&custom).is_err() {
        return fallback;
    }
    KeyBinding::load(
        &custom[index],
        Box::new(action),
        fallback.predicate(),
        false,
        None,
        cx,
    )
    .unwrap_or(fallback)
}

pub fn edit(w: &mut Window, cx: &mut App) {
    let current = state::current(cx).shortcuts;
    let values: [_; 3] = std::array::from_fn(|i| (LABELS[i], current[i].clone()));
    crate::entry::open(
        "快捷键 · 留空恢复默认，重启生效",
        values,
        w,
        cx,
        |values, _, cx| {
            let next = checked(values)?;
            for value in next.iter().filter(|s| !s.is_empty()) {
                KeyBinding::load(
                    value,
                    Box::new(crate::start::StartNewDocument),
                    None,
                    false,
                    None,
                    cx,
                )
                .map_err(|_| format!("无法识别 {value}"))?;
            }
            state::update(cx, |s| s.shortcuts = next);
            cx.refresh_windows();
            Ok(())
        },
    )
}

#[test]
fn invalid_chords_and_collisions_are_refused() {
    assert_eq!(normalized("Alt+CTRL+G").unwrap(), "ctrl-alt-g");
    assert!(normalized("x").is_err());
    assert!(normalized("ctrl-ctrl-a").is_err());
    assert!(normalized("f27").is_err());
    assert!(checked(&["ctrl-alt-g".into(), "Alt+Ctrl+G".into(), "".into()]).is_err());
    assert!(checked(&["".into(), "".into(), "".into()]).is_ok());
}
