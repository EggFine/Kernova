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
    match chord.as_str() {
        "f5" => return Err("F5 已用于演示文稿的从头放映和工作簿的定位。".into()),
        "shift-f5" => return Err("Shift+F5 已用于从当前幻灯片放映。".into()),
        _ => {}
    }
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

struct Active([String; 3]);
impl gpui_kit::Global for Active {}

fn validate(values: &[String], cx: &App) -> Result<[String; 3], String> {
    let chords = checked(values)?;
    let active = cx.try_global::<Active>();
    for value in chords.iter().filter(|v| !v.is_empty()) {
        let key = KeyBinding::load(
            value,
            Box::new(crate::start::StartNewDocument),
            None,
            false,
            None,
            cx,
        )
        .map_err(|_| format!("无法识别 {value}"))?;
        if !defaults().contains(&value.as_str())
            && !active.is_some_and(|a| a.0.contains(value))
            && cx
                .key_bindings()
                .borrow()
                .bindings()
                .any(|b| b.keystrokes().starts_with(key.keystrokes()))
        {
            return Err(format!(
                "{} 已用于其他操作，请换一个快捷键。",
                display(value)
            ));
        }
    }
    Ok(chords)
}

// All editor-specific bindings must be registered before checking shared
// shortcuts. Keep the effective values until restart, including in tooltips.
pub fn register(cx: &mut App, bind: fn(&mut App)) {
    cx.defer(move |cx| {
        if !cx.has_global::<Active>() {
            let shortcuts = validate(&state::current(cx).shortcuts, cx).unwrap_or_default();
            cx.set_global(Active(shortcuts));
        }
        bind(cx);
    });
}
fn display(chord: &str) -> String {
    chord
        .split('-')
        .map(|key| match key {
            "ctrl" => "Ctrl".into(),
            "cmd" => "Cmd".into(),
            "alt" => "Alt".into(),
            "shift" => "Shift".into(),
            other => other.to_ascii_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}
pub fn tip(index: usize, title: &str, cx: &App) -> String {
    let active = cx
        .try_global::<Active>()
        .map(|s| s.0[index].as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(defaults()[index]);
    format!("{title} ({})", display(active))
}
pub fn binding<A: Action + Clone>(index: usize, action: A, context: &str, cx: &App) -> KeyBinding {
    let fallback = KeyBinding::new(defaults()[index], action.clone(), Some(context));
    let Some(Active(custom)) = cx.try_global::<Active>() else {
        return fallback;
    };
    if custom[index].is_empty() {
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
        "快捷键（留空恢复默认，重启后生效）",
        values,
        w,
        cx,
        |values, _, cx| {
            let next = validate(values, cx)?;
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
    assert!(checked(&["".into(), "F5".into(), "".into()]).is_err());
    assert_eq!(display("ctrl-alt-g"), "Ctrl+Alt+G");
    assert!(checked(&["ctrl-alt-g".into(), "Alt+Ctrl+G".into(), "".into()]).is_err());
    assert!(checked(&["".into(), "".into(), "".into()]).is_ok());
}

#[gpui_kit::test]
async fn conflicts_are_checked_against_the_keymap_and_tips_use_active_settings(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        let mut state = state::StateStore::at(None);
        state.update(|s| s.shortcuts[1] = "ctrl-alt-g".into());
        cx.set_global(state);
        cx.bind_keys([KeyBinding::new(
            "ctrl-b",
            crate::start::StartNewDocument,
            None,
        )]);
        register(cx, |_| {});
    });
    cx.update(|cx| {
        assert!(validate(&["".into(), "ctrl-b".into(), "".into()], cx).is_err());
        assert_eq!(tip(1, "保存", cx), "保存 (Ctrl+Alt+G)");
        state::update(cx, |s| s.shortcuts[1] = String::new());
        assert_eq!(tip(1, "保存", cx), "保存 (Ctrl+Alt+G)");
    });
}
