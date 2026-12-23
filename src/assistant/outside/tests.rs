//! 设置 → 外接工具, driven as a person drives it, with servers on this
//! computer.

use super::editor::{ServerForm, starts_the_same};
use super::server::{OutsideServer, Place};
use super::stand_in::{Outsider, outsider, tool};
use crate::assistant::keys::{Keys, server_key};
use crate::assistant::prefs;
use crate::assistant::tests::{click, files_in, has, init, open_at, settings, settle};
use crate::settings::SettingsPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, ClipboardItem, ElementId, Entity, SharedString,
    TestAppContext,
};
use kernova_connect::ProblemKind;
use serde_json::json;
use std::time::{Duration, Instant};

const KEY: &str = "ghp_test_0123456789abcdef";

/// The fields of the form, in its order.
const NAME: usize = 0;
const ADDRESS: usize = 1;
const KEY_FIELD: usize = 2;
const HEADER: usize = 3;
const LINE: usize = 4;

fn open(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.executor().allow_parking();
    open_at(SettingsPage::Outside, cx)
}

fn form(window: AnyWindowHandle, cx: &mut TestAppContext) -> Entity<ServerForm> {
    let settings = settings(window, cx);
    cx.update(|cx| {
        let page = settings.read(cx).outside().expect("the page");
        page.read(cx).form().expect("the form")
    })
}

fn fill(window: AnyWindowHandle, which: usize, text: &str, cx: &mut TestAppContext) {
    let form = form(window, cx);
    let text = text.to_owned();
    cx.update_window(window, |_, window, cx| {
        let field = form.read(cx).fields()[which].clone();
        field.update(cx, |field, cx| field.focus(window, cx));
        window.render_frame(cx);
        let all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        window.press(all, cx);
        window.input(&text, cx);
    })
    .expect("window is open");
    settle(cx);
}

fn value(window: AnyWindowHandle, which: usize, cx: &mut TestAppContext) -> String {
    let form = form(window, cx);
    cx.update(|cx| form.read(cx).fields()[which].read(cx).value().to_string())
}

fn choose_kind(window: AnyWindowHandle, index: usize, cx: &mut TestAppContext) {
    let place = SharedString::from(index.to_string());
    let segment = ElementId::from((ElementId::from("outside-kind"), place));
    click(window, segment, cx);
}

/// Presses 试连 and waits for what comes of it.
fn try_it(window: AnyWindowHandle, cx: &mut TestAppContext) {
    click(window, "outside-try", cx);
    tried(window, cx);
}

fn tried(window: AnyWindowHandle, cx: &mut TestAppContext) {
    let form = form(window, cx);
    let start = Instant::now();
    while cx.update(|cx| form.read(cx).is_trying()) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it takes too long"
        );
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
    settle(cx);
}

fn servers(cx: &mut TestAppContext) -> Vec<OutsideServer> {
    cx.update(|cx| prefs::current(cx).outside().to_vec())
}

/// Whether a request since the last look had the key with it.
fn had_key(outsider: &Outsider) -> bool {
    let heads: Vec<String> = outsider.heads.try_iter().collect();
    assert!(!heads.is_empty(), "nothing came");
    heads.iter().any(|head| head.contains(KEY))
}

fn three_tools() -> serde_json::Value {
    json!([
        tool("search", false),
        tool("read", false),
        tool("delete", true)
    ])
}

#[gpui_kit::test]
async fn a_service_is_tried_and_kept_without_its_key(cx: &mut TestAppContext) {
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let outsider = outsider(three_tools(), "好");
    let window = open(cx);
    click(window, "outside-add", cx);
    fill(window, NAME, "GitHub", cx);
    fill(window, ADDRESS, &outsider.address, cx);
    fill(window, KEY_FIELD, KEY, cx);
    try_it(window, cx);
    assert!(has(window, "outside-found", cx));
    assert!(had_key(&outsider));
    assert!(servers(cx).is_empty(), "nothing is kept before 保存");
    // The one that deletes things is not chosen from the start.
    click(window, ("outside-tool", 1usize), cx);
    click(window, "outside-save", cx);

    let kept = servers(cx).pop().expect("a server");
    let names: Vec<&str> = kept.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(
        (kept.name.as_str(), &names[..]),
        ("GitHub", &["search"][..])
    );
    let entry = entries
        .borrow()
        .get(&format!("kernova://tools/{}", kept.id))
        .cloned();
    assert_eq!(
        entry,
        Some((outsider.address.clone(), KEY.as_bytes().to_vec()))
    );
    let written = files_in(&dir);
    assert!(written.contains(&outsider.address), "{written}");
    assert!(
        !written.contains(KEY) && !written.contains("ghp_"),
        "{written}"
    );

    // Changed to another address, it does not take the key there.
    let other = self::outsider(three_tools(), "好");
    let edit = ElementId::from(format!("outside-edit-{}", kept.id));
    click(window, edit.clone(), cx);
    fill(window, ADDRESS, &other.address, cx);
    try_it(window, cx);
    assert!(!had_key(&other));
    click(window, "outside-cancel", cx);

    // As it was, it has its key still, and the tools chosen are chosen.
    click(window, edit, cx);
    try_it(window, cx);
    assert!(had_key(&outsider));
    click(window, "outside-save", cx);
    assert_eq!(servers(cx), std::slice::from_ref(&kept));

    let remove = ElementId::from(format!("outside-remove-{}", kept.id));
    click(window, remove, cx);
    click(window, "confirm-yes", cx);
    assert!(servers(cx).is_empty());
    assert!(entries.borrow().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_program_starts_only_once_it_is_trusted(cx: &mut TestAppContext) {
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    click(window, "outside-add", cx);
    choose_kind(window, 1, cx);
    fill(
        window,
        LINE,
        "kernova-no-such-program --folder '/两 个字'",
        cx,
    );
    let form = form(window, cx);
    let problem = |cx: &mut TestAppContext| cx.update(|cx| form.read(cx).problem());
    click(window, "outside-try", cx);
    settle(cx);
    assert!(!cx.update(|cx| form.read(cx).is_trying()));
    click(window, "confirm-no", cx);
    assert_eq!(problem(cx), None);
    click(window, "outside-try", cx);
    // Enter is no yes here.
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .expect("window is open");
    settle(cx);
    assert_eq!(problem(cx), None);
    click(window, "outside-try", cx);
    click(window, "confirm-yes", cx);
    tried(window, cx);
    assert_eq!(problem(cx).map(|it| it.kind), Some(ProblemKind::NoProgram));
    assert!(servers(cx).is_empty() && entries.borrow().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn settings_are_filled_in_from_the_clipboard(cx: &mut TestAppContext) {
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    click(window, "outside-add", cx);
    let outsider = outsider(three_tools(), "好");
    let service = json!({ "mcpServers": { "issues": {
        "url": outsider.address, "headers": { "X-Api-Key": KEY },
    } } });
    let put = |text: String, cx: &mut TestAppContext| {
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
        click(window, "outside-paste", cx);
    };
    put(service.to_string(), cx);
    assert_eq!(value(window, NAME, cx), "issues");
    assert_eq!(value(window, ADDRESS, cx), outsider.address);
    assert_eq!(value(window, HEADER, cx), "X-Api-Key");
    outsider.heard_nothing();
    let program = json!({ "mcpServers": { "git": {
        "command": "npx", "args": ["-y", "git-server"], "env": { "GIT_TOKEN": KEY },
    } } });
    put(program.to_string(), cx);
    assert_eq!(value(window, LINE, cx), "npx -y git-server");
    put("别的东西".into(), cx);
    assert_eq!(value(window, LINE, cx), "npx -y git-server");
    // What was typed and not kept is written nowhere.
    let written = files_in(&dir);
    assert!(!written.contains("ghp_"), "{written}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The key of a program is for that command, and no other.
#[gpui_kit::test]
async fn a_key_is_for_the_command_it_was_given_for(cx: &mut TestAppContext) {
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    let mut server = OutsideServer {
        id: "7".into(),
        name: "Git".into(),
        place: Place::Program {
            command: "git-server".into(),
            args: vec!["--safe".into()],
            env: Vec::new(),
            keys: vec!["GIT_TOKEN".into()],
        },
        ..OutsideServer::default()
    };
    let key = kernova_ai::Key::parse(KEY).expect("a key");
    cx.update(|cx| {
        crate::assistant::keys::keep_server(&server, "GIT_TOKEN", key.clone(), cx).detach();
        assert_eq!(server_key(&server, "GIT_TOKEN", cx), Some(key));
        let Place::Program { args, .. } = &mut server.place else {
            return;
        };
        args.push("--everything".into());
        assert_eq!(server_key(&server, "GIT_TOKEN", cx), None);
        assert!(
            server
                .place
                .server(|name| server_key(&server, name, cx))
                .is_none()
        );
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// What a program finds in its environment can have it run something else, so
/// the user is asked about that too.
#[test]
fn a_program_is_trusted_with_what_it_is_given() {
    let program = |env: &[(&str, &str)], keys: &[&str]| Place::Program {
        command: "node".into(),
        args: vec!["server.js".into()],
        env: env
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        keys: keys.iter().map(|name| name.to_string()).collect(),
    };
    let trusted = program(&[("PORT", "1")], &["TOKEN"]);
    assert!(starts_the_same(&trusted, &trusted.clone()));
    for other in [
        program(&[], &["TOKEN"]),
        program(&[("PORT", "1")], &[]),
        program(&[("PORT", "2")], &["TOKEN"]),
        program(&[("PORT", "1"), ("NODE_OPTIONS", "-r x")], &["TOKEN"]),
        Place::default(),
    ] {
        assert!(!starts_the_same(&trusted, &other), "{other:?}");
    }
}
