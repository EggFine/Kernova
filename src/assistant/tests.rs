//! 设置 → AI 助手, driven as a person drives it, against a server on this
//! computer: no test goes on the internet or has a real key.

use super::keys::{self, Keys};
use super::{ServiceForm, prefs};
use crate::settings::{SettingsPage, SettingsWindow};
use crate::state::StateStore;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, SharedString, TestAppContext};
use kernova_ai::Service;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

const KEY: &str = "sk-test-0123456789abcdef";

pub(crate) fn init(keys: Keys, cx: &mut TestAppContext) -> PathBuf {
    // Counted, since tests that start together can read the same time.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tag = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kernova-ai-{}-{tag}", std::process::id()));
    // What an earlier process with the same number left.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| {
        cx.set_global(store);
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(
            neo_look::Look::default().with_motion(neo_look::Motion::Off),
            cx,
        );
        crate::settings::init(cx);
        super::init(keys, cx);
    });
    dir
}

pub(super) fn settle(cx: &mut TestAppContext) {
    for _ in 0..6 {
        for window in cx.windows() {
            let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
        }
        cx.run_until_parked();
    }
}

fn open(cx: &mut TestAppContext) -> AnyWindowHandle {
    open_at(SettingsPage::Assistant, cx)
}

pub(super) fn open_at(page: SettingsPage, cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(|cx| crate::settings::open_settings(Some(page), cx));
    settle(cx);
    let window = cx.windows().pop().expect("the settings window");
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1200.)),
    );
    settle(cx);
    window
}

/// The settings in their window.
pub(super) fn settings(window: AnyWindowHandle, cx: &mut TestAppContext) -> Entity<SettingsWindow> {
    let root = window
        .downcast::<gpui_kit::base::Root>()
        .and_then(|root| root.root(cx).ok())
        .expect("the window's root");
    let view = cx.update(|cx| root.read(cx).view().clone());
    view.downcast::<SettingsWindow>().expect("the settings")
}

fn form(window: AnyWindowHandle, cx: &mut TestAppContext) -> Entity<ServiceForm> {
    let settings = settings(window, cx);
    cx.update(|cx| settings.read(cx).assistant().expect("the form"))
}

pub(super) fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .expect("window is open");
    settle(cx);
}

pub(super) fn has(
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
    cx: &mut TestAppContext,
) -> bool {
    let id = id.into();
    cx.update_window(window, |_, window, _| window.try_find(id).is_some())
        .expect("window is open")
}

fn choose(window: AnyWindowHandle, service: Service, cx: &mut TestAppContext) {
    let index = Service::ALL
        .iter()
        .position(|each| *each == service)
        .expect("a service of the form");
    let place = SharedString::from(index.to_string());
    click(
        window,
        ElementId::from((ElementId::from("ai-service"), place)),
        cx,
    );
}

/// Pastes `text` into the key or the address field.
fn paste(window: AnyWindowHandle, address: bool, text: &str, cx: &mut TestAppContext) {
    let form = form(window, cx);
    let text = text.to_owned();
    cx.update_window(window, |_, window, cx| {
        let field = form.read(cx).field(address);
        field.update(cx, |input, cx| input.focus(window, cx));
        window.render_frame(cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input(&text, cx);
    })
    .expect("window is open");
    settle(cx);
}

fn said(window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
    cx.update_window(window, |_, window, _| {
        window
            .try_find("ai-said")
            .and_then(|said| said.label().map(|label| label.to_string()))
            .unwrap_or_default()
    })
    .expect("window is open")
}

/// A server that answers each request with the next of `answers`, a status
/// and a body, and gives back the head of each request.
fn serve(answers: Vec<(&'static str, String)>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let address = format!("http://{}/v1", listener.local_addr().expect("address"));
    let (tell, got) = mpsc::channel();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let (mut stream, _) = listener.accept().expect("a request");
            let head: String = BufReader::new(&stream)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .map(|line| line + "\n")
                .collect();
            let _ = tell.send(head);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            );
        }
    });
    (address, got)
}

fn models(ids: &[&str]) -> String {
    let data: Vec<_> = ids.iter().map(|id| serde_json::json!({"id": id})).collect();
    serde_json::json!({"data": data}).to_string()
}

/// Everything under `dir`, as text.
pub(super) fn files_in(dir: &std::path::Path) -> String {
    std::fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .filter_map(|file| std::fs::read(file.path()).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

#[gpui_kit::test]
async fn a_checked_key_goes_to_the_system_store_and_nowhere_else(cx: &mut TestAppContext) {
    let (address, got) = serve(vec![("200 OK", models(&["qwen3", "gemma4"]))]);
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    choose(window, Service::Custom, cx);
    paste(window, true, &address, cx);
    paste(window, false, KEY, cx);
    click(window, "ai-check", cx);

    assert_eq!(said(window, cx), "连上了，有 2 个模型可以选。");
    assert!(
        got.recv()
            .expect("asked")
            .contains(&format!("Bearer {KEY}"))
    );
    let entry = entries.borrow().get("kernova://ai/custom").cloned();
    assert_eq!(entry, Some((address.clone(), KEY.as_bytes().to_vec())));
    // The field is empty again, and the line says which key is kept.
    let form = form(window, cx);
    cx.update(|cx| assert!(form.read(cx).field(false).read(cx).value().is_empty()));
    assert!(has(window, "ai-key-kept", cx));
    let kept = files_in(&dir);
    assert!(kept.contains("qwen3") && kept.contains(&address), "{kept}");
    assert!(!kept.contains(KEY) && !kept.contains("sk-test"), "{kept}");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_key_is_not_kept_when_the_service_does_not_know_it(cx: &mut TestAppContext) {
    let refusal = serde_json::json!({"error": {
        "type": "invalid_request_error", "code": "invalid_api_key",
        "message": format!("Incorrect API key provided: {KEY}"),
    }});
    let (address, _got) = serve(vec![("401 Unauthorized", refusal.to_string())]);
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    choose(window, Service::Custom, cx);
    paste(window, true, &address, cx);
    paste(window, false, KEY, cx);
    click(window, "ai-check", cx);

    let text = said(window, cx);
    assert!(text.contains("不认这个密钥"), "{text}");
    assert!(entries.borrow().is_empty());
    // What was typed is still there to correct, and nothing shows it.
    let form = form(window, cx);
    cx.update(|cx| {
        let form = form.read(cx);
        assert_eq!(form.field(false).read(cx).value().as_ref(), KEY);
        assert!(!format!("{:?}", form.said_now()).contains(KEY));
    });
    assert!(!has(window, "ai-keep-unproven", cx));
    // Typing again takes the message away.
    paste(window, false, "sk-another-0123456789", cx);
    assert_eq!(said(window, cx), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_key_goes_to_no_other_address_than_its_own(cx: &mut TestAppContext) {
    let (first, _) = serve(vec![("200 OK", models(&["one"]))]);
    let (second, got) = serve(vec![("200 OK", models(&["two"]))]);
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    choose(window, Service::Custom, cx);
    paste(window, true, &first, cx);
    paste(window, false, KEY, cx);
    click(window, "ai-check", cx);
    cx.update(|cx| assert!(keys::key(Service::Custom, cx).is_some()));

    paste(window, true, &second, cx);
    click(window, "ai-check", cx);
    let head = got.recv().expect("asked");
    assert!(!head.to_lowercase().contains("authorization"), "{head}");
    cx.update(|cx| {
        assert_eq!(keys::key(Service::Custom, cx), None);
        let prefs = prefs::current(cx);
        assert_eq!(prefs.address().map(|to| to.to_string()), Some(second));
        assert_eq!(prefs.model(Service::Custom), Some("two"));
    });
    assert!(entries.borrow().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_key_typed_for_one_service_goes_to_no_other(cx: &mut TestAppContext) {
    let (address, got) = serve(vec![("200 OK", models(&["one"]))]);
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    paste(window, false, KEY, cx);
    // Another service is chosen beside a file meanwhile.
    cx.update(|cx| {
        prefs::update(cx, |prefs| prefs.choose_service(Service::Custom));
    });
    settle(cx);
    paste(window, true, &address, cx);
    click(window, "ai-check", cx);
    let head = got.recv().expect("asked");
    assert!(!head.contains(KEY), "{head}");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn offline_a_key_can_be_kept_unchecked_and_deleted_again(cx: &mut TestAppContext) {
    // Bound and let go of, so that nothing listens there.
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a port")
        .port();
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    choose(window, Service::Custom, cx);
    paste(window, true, &format!("http://127.0.0.1:{port}/v1"), cx);
    paste(window, false, KEY, cx);
    click(window, "ai-check", cx);
    assert!(said(window, cx).contains("连不上"), "{}", said(window, cx));
    assert!(entries.borrow().is_empty());
    click(window, "ai-keep-unproven", cx);
    assert!(said(window, cx).contains("还没有检查过"));
    assert_eq!(entries.borrow().len(), 1);

    // 删除 asks first, and Cancel is what it starts on.
    click(window, "ai-key-forget", cx);
    assert_eq!(entries.borrow().len(), 1);
    click(window, "confirm-yes", cx);
    assert!(entries.borrow().is_empty());
    cx.update(|cx| assert_eq!(keys::key(Service::Custom, cx), None));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn without_a_system_store_a_key_lasts_for_the_run_and_the_form_says_so(
    cx: &mut TestAppContext,
) {
    let (address, _got) = serve(vec![("200 OK", models(&["qwen3"]))]);
    let dir = init(Keys::without_store(), cx);
    let window = open(cx);
    choose(window, Service::Custom, cx);
    paste(window, true, &address, cx);
    paste(window, false, KEY, cx);
    click(window, "ai-check", cx);
    cx.update(|cx| {
        assert!(keys::key(Service::Custom, cx).is_some());
        assert!(keys::only_this_run(Service::Custom, cx));
    });
    let line = cx
        .update_window(window, |_, window, _| {
            window
                .find("ai-key-kept")
                .label()
                .map(|label| label.to_string())
        })
        .expect("window is open")
        .unwrap_or_default();
    assert!(line.contains("只在这次运行里有效"), "{line}");
    assert!(!files_in(&dir).contains(KEY));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn what_is_typed_wrong_is_said_before_anything_is_sent(cx: &mut TestAppContext) {
    let (store, entries) = Keys::in_memory();
    let dir = init(store, cx);
    let window = open(cx);
    // Claude, until another is chosen.
    click(window, "ai-check", cx);
    assert!(said(window, cx).contains("先把密钥粘贴"));
    paste(window, false, "我的 密钥", cx);
    click(window, "ai-check", cx);
    assert!(said(window, cx).contains("不像一个密钥"));
    choose(window, Service::Custom, cx);
    assert_eq!(said(window, cx), "");
    for (address, problem) in [
        ("", "填上服务的地址"),
        ("http://api.example.com/v1", "没有加密"),
        ("localhost", "不像一个地址"),
    ] {
        paste(window, true, address, cx);
        click(window, "ai-check", cx);
        let text = said(window, cx);
        assert!(text.contains(problem), "{address}: {text}");
    }
    assert!(entries.borrow().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_key_kept_is_there_in_the_next_run(cx: &mut TestAppContext) {
    let (store, entries) = Keys::in_memory();
    entries.borrow_mut().insert(
        "kernova://ai/claude".into(),
        ("Kernova".into(), KEY.as_bytes().to_vec()),
    );
    let dir = init(store, cx);
    // Nothing is read until something needs it.
    cx.update(|cx| assert_eq!(keys::key(Service::Claude, cx), None));
    let window = open(cx);
    cx.update(|cx| {
        let key = keys::key(Service::Claude, cx);
        assert_eq!(key.as_ref().map(|key| key.expose()), Some(KEY));
        assert_eq!(keys::key(Service::OpenAi, cx), None);
        assert_eq!(
            prefs::current(cx).model(Service::Claude),
            Some("claude-opus-5-6")
        );
    });
    assert!(has(window, "ai-key-kept", cx));
    let _ = std::fs::remove_dir_all(dir);
}
