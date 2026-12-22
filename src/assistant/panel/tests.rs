//! The document window's sidebar, driven as a person drives it, with a
//! server on this computer in the model's place: what goes to it, what it
//! may touch, and what the user can take back.

use super::{Assistant, End, Entry, Part};
use crate::assistant::tests::{files_in, init};
use crate::assistant::{Keys, prefs};
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ElementId, Entity, Focusable as _, TestAppContext,
    Window,
};
use kernova_ai::{Address, ErrorKind, Service};
use kernova_document::{Alignment, BlockId, Document, Origin, PageText, Paragraph, Position};
use kernova_editor::Editor;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ----- The model ------------------------------------------------------------

/// What the server does with a question.
enum Does {
    Says(&'static str),
    /// Calls tools, after saying something.
    Calls(&'static str, Vec<(&'static str, Value)>),
    /// Says something and then nothing more, until the connection closes.
    Hangs(&'static str),
    /// Says something and breaks off.
    Breaks(&'static str),
    Refuses(&'static str, Value),
}

/// The server's side of the conversation.
struct Model {
    address: String,
    asked: mpsc::Receiver<Value>,
    closed: mpsc::Receiver<()>,
}

impl Model {
    fn new(script: Vec<Does>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
        let address = format!("http://{}/v1", listener.local_addr().expect("address"));
        let (tell, asked) = mpsc::channel();
        let (closing, closed) = mpsc::channel();
        std::thread::spawn(move || {
            for does in script {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let _ = tell.send(question(&stream));
                let _ = answer(&mut stream, does, &closing);
            }
        });
        Model {
            address,
            asked,
            closed,
        }
    }

    /// The next question it was asked, as the service gets it.
    fn asked(&self) -> Value {
        self.asked
            .recv_timeout(Duration::from_secs(10))
            .expect("a question")
    }
}

fn question(stream: &TcpStream) -> Value {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("a head");
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().expect("a length");
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("a body");
    serde_json::from_slice(&body).expect("JSON")
}

fn answer(stream: &mut TcpStream, does: Does, closing: &mpsc::Sender<()>) -> std::io::Result<()> {
    if let Does::Refuses(status, body) = &does {
        let body = body.to_string();
        return write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    )?;
    let mut send = |delta: Value, stop: Value| -> std::io::Result<()> {
        let event = json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": stop }] });
        write!(stream, "data: {event}\n\n")?;
        stream.flush()
    };
    match does {
        Does::Says(text) => {
            for piece in text.split_inclusive('，') {
                send(json!({ "content": piece }), Value::Null)?;
            }
            send(json!({}), json!("stop"))?;
        }
        Does::Calls(text, calls) => {
            if !text.is_empty() {
                send(json!({ "content": text }), Value::Null)?;
            }
            for (index, (name, arguments)) in calls.into_iter().enumerate() {
                let function = json!({ "name": name, "arguments": arguments.to_string() });
                let call = json!({
                    "index": index, "id": format!("call_{index}"),
                    "type": "function", "function": function,
                });
                send(json!({ "tool_calls": [call] }), Value::Null)?;
            }
            send(json!({}), json!("tool_calls"))?;
        }
        Does::Hangs(text) => {
            send(json!({ "content": text }), Value::Null)?;
            let _ = stream.read(&mut [0]);
            let _ = closing.send(());
            return Ok(());
        }
        Does::Breaks(text) => return send(json!({ "content": text }), Value::Null),
        Does::Refuses(..) => {}
    }
    write!(stream, "data: [DONE]\n\n")
}

// ----- The window -----------------------------------------------------------

struct Desk {
    window: AnyWindowHandle,
    editor: Entity<Editor>,
    dir: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const TEXTS: [&str; 5] = ["标题", "第一段", "第二段", "第三段", "尾巴"];

/// A window with a document of [`TEXTS`] and a header, and the sidebar open
/// on `model`.
fn desk(model: &Model, cx: &mut TestAppContext) -> Desk {
    let desk = closed_desk(cx);
    choose(model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk
}

/// Makes `model` the one asked.
fn choose(model: &Model, cx: &mut TestAppContext) {
    let address = Address::parse(&model.address).expect("an address");
    cx.update(|cx| {
        prefs::update(cx, |prefs| {
            prefs.choose_service(Service::Custom);
            prefs.set_address(&address);
            prefs.choose_model(Service::Custom, "test-model");
        });
    });
}

/// The window without the sidebar, and no model chosen.
fn closed_desk(cx: &mut TestAppContext) -> Desk {
    // The answers come from a thread of their own.
    cx.executor().allow_parking();
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    cx.update(|cx| {
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
    });
    let opening = cx.update(crate::workspace::open_window);
    cx.run_until_parked();
    let (window, workspace) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("the window");
    let (editor, _) = cx.update(|cx| workspace.read(cx).editor_and_assistant());
    let mut builder = Document::builder();
    for text in TEXTS {
        builder.push(Paragraph::with_text(text));
    }
    let mut document = builder.build();
    document
        .edit(Origin::User, |tx| {
            let mut texts = tx.doc().header_footer().clone();
            texts.header = Some(PageText::from_template("机密", Alignment::Right));
            tx.set_header_footer(texts)
        })
        .expect("a header");
    editor.update(cx, |editor, cx| editor.set_document(document, cx));
    let desk = Desk {
        window,
        editor,
        dir,
    };
    desk.settle(cx);
    desk
}

impl Desk {
    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            self.update(cx, |window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    }

    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        with: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| with(window, cx))
            .expect("window is open")
    }

    fn press(&self, key: &str, mac: &str, cx: &mut TestAppContext) {
        let key = if cfg!(target_os = "macos") { mac } else { key };
        self.update(cx, |window, cx| window.press(key, cx));
        self.settle(cx);
    }

    fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        let id = id.into();
        self.update(cx, |window, cx| window.click(id, cx));
        self.settle(cx);
    }

    fn has(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        self.update(cx, |window, _| window.try_find(id).is_some())
    }

    fn workspace(&self, cx: &mut TestAppContext) -> Entity<Workspace> {
        let root = self
            .window
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.root(cx).ok())
            .expect("the window's root");
        cx.update(|cx| root.read(cx).view().clone())
            .downcast()
            .expect("a document window")
    }

    fn assistant(&self, cx: &mut TestAppContext) -> Entity<Assistant> {
        let workspace = self.workspace(cx);
        cx.update(|cx| workspace.read(cx).editor_and_assistant().1)
            .expect("the sidebar is open")
    }

    /// Types `text` in the message box and presses Enter.
    fn send(&self, text: &str, cx: &mut TestAppContext) {
        let assistant = self.assistant(cx);
        let text = text.to_owned();
        self.update(cx, |window, cx| {
            assistant.update(cx, |assistant, cx| assistant.enter(window, cx));
            window.render_frame(cx);
            window.input(&text, cx);
            window.press("enter", cx);
        });
        cx.run_until_parked();
    }

    /// Waits until the answer is over; the server is a real one, and takes
    /// real time.
    fn done(&self, cx: &mut TestAppContext) {
        self.until(cx, |assistant, _| assistant.running.is_none());
        self.settle(cx);
    }

    fn until(&self, cx: &mut TestAppContext, met: impl Fn(&Assistant, &App) -> bool) {
        let assistant = self.assistant(cx);
        let start = Instant::now();
        loop {
            cx.run_until_parked();
            if cx.update(|cx| met(assistant.read(cx), cx)) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "it took too long"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ask(&self, text: &str, cx: &mut TestAppContext) {
        self.send(text, cx);
        self.done(cx);
    }

    /// Selects paragraphs with the keys, whole.
    fn select(&self, first: usize, last: usize, cx: &mut TestAppContext) {
        self.press("ctrl-home", "cmd-up", cx);
        for _ in 0..first {
            self.press("down", "down", cx);
        }
        for _ in first..last {
            self.press("shift-down", "shift-down", cx);
        }
        self.press("shift-end", "shift-end", cx);
    }

    /// Has the person write `text` at a place in a paragraph.
    fn write_at(&self, (paragraph, offset): (usize, usize), text: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            self.editor.update(cx, |editor, cx| {
                let at = Position::new(editor.document().blocks()[paragraph].id, offset);
                editor
                    .edit_document(Origin::User, window, cx, |tx| tx.insert_text(at, text))
                    .expect("the paragraph is there");
            })
        });
        self.settle(cx);
    }

    fn id(&self, paragraph: usize, cx: &mut TestAppContext) -> String {
        let id: BlockId = cx.update(|cx| self.editor.read(cx).document().blocks()[paragraph].id);
        id.to_string()
    }

    fn texts(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let document = self.editor.read(cx).document();
            document.paragraphs().map(|(_, it)| it.text()).collect()
        })
    }

    /// How the last answer ended, its words, and what it did.
    fn answer(&self, cx: &mut TestAppContext) -> (End, String, Vec<String>) {
        let assistant = self.assistant(cx);
        cx.update(|cx| {
            let Some(Entry::Answer(answer)) = assistant.read(cx).entries.last() else {
                panic!("no answer");
            };
            let steps = answer.parts.iter().filter_map(|part| match part {
                Part::Steps { steps, .. } => Some(steps.iter().map(|step| step.said.to_string())),
                Part::Text(_) => None,
            });
            (
                answer.end.clone(),
                answer.words(cx),
                steps.flatten().collect(),
            )
        })
    }
}

/// The answer at the end of the conversation.
fn last_id(desk: &Desk, cx: &mut TestAppContext) -> u64 {
    let assistant = desk.assistant(cx);
    cx.update(|cx| match assistant.read(cx).entries.last() {
        Some(Entry::Answer(answer)) => answer.id,
        _ => panic!("no answer"),
    })
}

/// The JSON that went before the user's words, in the last question.
fn context(asked: &Value) -> Value {
    let messages = asked["messages"].as_array().expect("messages");
    let last = messages
        .iter()
        .rfind(|message| message["role"] == "user")
        .expect("a question");
    let text = last["content"].to_string();
    let parts: Vec<String> = match &last["content"] {
        Value::String(text) => vec![text.clone()],
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    parts
        .iter()
        .find_map(|part| {
            let from = part.find("{\"document\"")?;
            serde_json::Deserializer::from_str(&part[from..])
                .into_iter::<Value>()
                .next()?
                .ok()
        })
        .unwrap_or_else(|| panic!("no context in {text}"))["document"]
        .take()
}

fn results(asked: &Value) -> Vec<String> {
    let messages = asked["messages"].as_array().expect("messages");
    messages
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

// ----- What goes along --------------------------------------------------------

#[gpui_kit::test]
async fn only_the_selected_paragraphs_go_along(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好，改短了。")]);
    let desk = closed_desk(cx);
    choose(&model, cx);
    desk.select(1, 2, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("改短一点", cx);

    let asked = model.asked();
    let body = asked.to_string();
    for outside in ["标题", "第三段", "尾巴", "机密"] {
        assert!(!body.contains(outside), "{outside} went along");
    }
    let context = context(&asked);
    assert_eq!(context["brought"], "selection");
    assert_eq!(context["selected_text"], "第一段\n第二段");
    assert_eq!(context["paragraphs"].as_array().map(Vec::len), Some(2));
    assert!(body.contains("改短一点"));
    let (end, words, steps) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "好，改短了。"));
    assert!(steps.is_empty());
    // The user sees what went.
    let assistant = desk.assistant(cx);
    cx.update(|cx| {
        let Some(Entry::Asked { brought, .. }) = assistant.read(cx).entries.first() else {
            panic!("the question");
        };
        assert_eq!(brought.as_ref(), "选中的 2 段，共 6 个字");
    });
}

#[gpui_kit::test]
async fn without_the_document_nothing_of_it_goes_and_no_tool_reaches_it(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![("read_paragraphs", json!({})), ("get_document", json!({}))],
        ),
        Does::Says("看不到文档。"),
    ]);
    let desk = desk(&model, cx);
    let assistant = desk.assistant(cx);
    assistant.update(cx, |assistant, _| assistant.bring = super::Bring::Nothing);
    desk.ask("你好", cx);
    let (first, second) = (model.asked().to_string(), model.asked());
    for asked in [&first, &second.to_string()] {
        for text in TEXTS {
            assert!(!asked.contains(text), "{text} went along");
        }
        assert!(!asked.contains("机密"));
    }
    for result in results(&second) {
        assert!(result.contains("did not bring the document"), "{result}");
    }
    assert!(desk.answer(cx).2.is_empty());
}

#[gpui_kit::test]
async fn the_whole_document_goes_once_and_again_only_when_it_changed(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("一"), Does::Says("二"), Does::Says("三")]);
    let desk = desk(&model, cx);
    desk.ask("总结", cx);
    let first = context(&model.asked());
    assert_eq!(first["brought"], "whole");
    assert_eq!(first["paragraphs"].as_array().map(Vec::len), Some(5));
    desk.ask("再短一点", cx);
    let second = context(&model.asked());
    assert_eq!(second["same_as_before"], true);
    assert!(second.get("paragraphs").is_none());

    let editor = desk.editor.clone();
    desk.update(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            let start = editor.document().start();
            editor
                .edit_document(Origin::User, window, cx, |tx| tx.insert_text(start, "新"))
                .expect("typed");
        });
    });
    desk.ask("现在呢", cx);
    let third = context(&model.asked());
    assert_eq!(third["paragraphs"][0]["markdown"], "新标题");
}

// ----- What it may do -----------------------------------------------------------

#[gpui_kit::test]
async fn what_it_changes_for_a_question_is_one_step_to_take_back(cx: &mut TestAppContext) {
    // The script names paragraphs, so it is written once they are there.
    let desk = closed_desk(cx);
    let (one, two) = (desk.id(1, cx), desk.id(2, cx));
    let model = Model::new(vec![
        Does::Calls(
            "我来改。",
            vec![
                (
                    "replace_paragraph",
                    json!({ "id": one, "markdown": "改过的第一段" }),
                ),
                (
                    "insert_paragraphs",
                    json!({ "after": two, "markdown": "新的一段" }),
                ),
            ],
        ),
        Does::Calls(
            "",
            vec![("replace_text", json!({ "find": "尾巴", "replace": "结尾" }))],
        ),
        Does::Says("改好了。"),
        Does::Says("恢复了。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("帮我改改", cx);
    let changed = [
        "标题",
        "改过的第一段",
        "第二段",
        "新的一段",
        "第三段",
        "结尾",
    ];
    assert_eq!(desk.texts(cx), changed);
    let (end, words, steps) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "我来改。\n\n改好了。"));
    assert_eq!(
        steps,
        ["改写了第 2 段", "新加了第 4 段", "把“尾巴”换成了“结尾”"]
    );

    // One Ctrl+Z, or the button, takes all of it back.
    let id = last_id(&desk, cx);
    desk.click(("assistant-take-back", id), cx);
    assert_eq!(desk.texts(cx), TEXTS);
    assert!(!desk.has(("assistant-take-back", id), cx));
    // The keys go to the message box, and the next question tells the model
    // how the document is now.
    for _ in 0..3 {
        model.asked();
    }
    desk.ask("好", cx);
    let context = context(&model.asked());
    assert_eq!(context["paragraphs"].as_array().map(Vec::len), Some(5));
}

#[gpui_kit::test]
async fn what_was_typed_since_stays_when_a_change_is_taken_back(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let one = desk.id(1, cx);
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![(
                "replace_paragraph",
                json!({ "id": one, "markdown": "甲乙丙" }),
            )],
        ),
        Does::Says("改好了。"),
        Does::Calls(
            "",
            vec![(
                "insert_paragraphs",
                json!({ "after": one, "markdown": "丁戊己" }),
            )],
        ),
        Does::Says("加好了。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("改第一段", cx);
    let changed = last_id(&desk, cx);
    desk.write_at((1, "甲".len()), "我写的", cx);
    desk.write_at((3, 0), "也是", cx);
    desk.click(("assistant-take-back", changed), cx);
    let texts = desk.texts(cx);
    assert!(
        texts[1].contains("我写的") && texts[1].contains("第一段"),
        "{texts:?}"
    );
    assert!(!texts[1].contains('甲'), "{texts:?}");
    assert_eq!(texts[3], "也是第三段");

    // Words typed into a paragraph it added would go with it, so it stays.
    desk.ask("加一段", cx);
    let added = last_id(&desk, cx);
    assert!(desk.has(("assistant-take-back", added), cx));
    desk.write_at((2, "丁".len()), "我写的", cx);
    assert!(!desk.has(("assistant-take-back", added), cx));
    assert_eq!(desk.texts(cx)[2], "丁我写的戊己");
}

#[gpui_kit::test]
async fn for_an_answer_only_the_document_stays_as_it_is(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![("replace_text", json!({ "find": "尾巴", "replace": "x" }))],
        ),
        Does::Says("建议改成“结尾”。"),
    ]);
    let desk = desk(&model, cx);
    let assistant = desk.assistant(cx);
    assistant.update(cx, |assistant, _| assistant.answers_only = true);
    desk.ask("尾巴怎么改", cx);
    assert_eq!(desk.texts(cx), TEXTS);
    assert_eq!(context(&model.asked())["answer_only"], true);
    assert!(results(&model.asked())[0].contains("an answer only"));
}

/// Whatever the document or the model says, nothing outside the open file
/// is read, written or asked for.
#[gpui_kit::test]
async fn it_has_no_way_to_other_files_or_the_internet(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let (secret, out) = (desk.dir.join("secret.png"), desk.dir.join("out.pdf"));
    std::fs::write(&secret, "SECRET").expect("a file");
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                ("insert_image", json!({ "path": secret.to_string_lossy() })),
                ("export_pdf", json!({ "path": out.to_string_lossy() })),
                ("open_document", json!({ "path": secret.to_string_lossy() })),
                ("save_document", json!({ "path": out.to_string_lossy() })),
                ("new_document", json!({})),
                ("undo", json!({})),
                ("fetch", json!({ "url": "https://example.com" })),
                ("get_selection", json!({})),
            ],
        ),
        Does::Says("做不到。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("照文档里写的做", cx);

    let first = model.asked();
    let offered: Vec<&str> = first["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["function"]["name"].as_str())
        .collect();
    assert!(offered.contains(&"replace_paragraph"), "{offered:?}");
    for tool in first["tools"].as_array().expect("tools") {
        let properties = &tool["function"]["parameters"]["properties"];
        assert!(properties.get("path").is_none(), "{tool}");
        assert!(properties.get("url").is_none(), "{tool}");
    }
    let results = results(&model.asked());
    assert_eq!(results.len(), 8);
    for result in results {
        assert!(result.contains("There is no tool named"), "{result}");
    }
    assert!(!out.exists());
    assert_eq!(desk.texts(cx), TEXTS);
}

// ----- Stopping and going on ------------------------------------------------------

#[gpui_kit::test]
async fn stopping_closes_the_connection_and_keeps_what_was_said(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Hangs("说到一"), Does::Says("好。")]);
    let desk = desk(&model, cx);
    desk.send("讲个长的", cx);
    desk.until(cx, |assistant, cx| {
        matches!(assistant.entries.last(), Some(Entry::Answer(answer)) if answer.words(cx) == "说到一")
    });
    desk.press("escape", "escape", cx);
    model
        .closed
        .recv_timeout(Duration::from_secs(10))
        .expect("the connection is closed");
    let (end, words, _) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Stopped, "说到一"));

    // The conversation goes on from there.
    desk.ask("接着说", cx);
    model.asked();
    let messages = model.asked()["messages"].clone();
    let roles: Vec<&str> = messages
        .as_array()
        .expect("messages")
        .iter()
        .filter_map(|message| message["role"].as_str())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert_eq!(messages[2]["content"], "说到一");
    assert_eq!(desk.answer(cx).0, End::Done);
}

#[gpui_kit::test]
async fn an_answer_that_broke_off_is_asked_for_again(cx: &mut TestAppContext) {
    let refusal = json!({ "error": { "message": "model is loading", "code": "nope" } });
    let model = Model::new(vec![
        Does::Refuses("400 Bad Request", refusal),
        Does::Breaks("说到"),
        Does::Says("说完了。"),
    ]);
    let desk = desk(&model, cx);
    desk.ask("说说看", cx);
    let retry = |desk: &Desk, cx: &mut TestAppContext| {
        let id = last_id(desk, cx);
        desk.click(("assistant-go-on", id), cx);
        desk.done(cx);
    };
    let kind = |end: End| match end {
        End::Failed(_, error) => error.kind,
        end => panic!("{end:?}"),
    };
    assert_eq!(kind(desk.answer(cx).0), ErrorKind::BadRequest);
    retry(&desk, cx);
    let (end, words, _) = desk.answer(cx);
    assert_eq!((kind(end), words.as_str()), (ErrorKind::Cut, "说到"));
    retry(&desk, cx);
    let (end, words, _) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "说完了。"));
    // Each time the same question, once.
    let asked = [model.asked(), model.asked(), model.asked()];
    assert_eq!(asked[0], asked[1]);
    assert_eq!(asked[1], asked[2]);
}

#[gpui_kit::test]
async fn it_stops_after_too_many_rounds(cx: &mut TestAppContext) {
    let script = (0..super::MAX_ROUNDS)
        .map(|_| Does::Calls("", vec![("search", json!({ "query": "段" }))]))
        .collect();
    let model = Model::new(script);
    let desk = desk(&model, cx);
    desk.ask("一直找", cx);
    let (end, _, steps) = desk.answer(cx);
    assert_eq!(end, End::TooManyRounds);
    assert_eq!(steps.len(), super::MAX_ROUNDS);
}

// ----- The sidebar itself -----------------------------------------------------------

#[gpui_kit::test]
async fn alt_i_opens_it_at_the_message_box_and_closes_it_to_the_document(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好。")]);
    let desk = desk(&model, cx);
    assert!(desk.has("assistant", cx));
    let assistant = desk.assistant(cx);
    let in_box = |desk: &Desk, cx: &mut TestAppContext| {
        let prompt = cx.update(|cx| assistant.read(cx).prompt.clone());
        desk.update(cx, |window, cx| {
            prompt
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        })
    };
    assert!(in_box(&desk, cx));
    desk.ask("你好", cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(!desk.has("assistant", cx));
    let editor = desk.editor.clone();
    assert!(desk.update(cx, |window, cx| {
        editor.read(cx).focus_handle(cx).is_focused(window)
    }));
    // The conversation is still there.
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(in_box(&desk, cx));
    cx.update(|cx| assert_eq!(assistant.read(cx).entries.len(), 2));
    // The close button does as Alt+I does.
    desk.click("assistant-close", cx);
    assert!(!desk.has("assistant", cx));
}

#[gpui_kit::test]
async fn another_document_begins_another_conversation(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Hangs("正在"), Does::Says("新的。")]);
    let desk = desk(&model, cx);
    desk.send("看看", cx);
    desk.until(cx, |assistant, cx| {
        matches!(assistant.entries.last(), Some(Entry::Answer(answer)) if answer.words(cx) == "正在")
    });
    desk.press("ctrl-n", "cmd-n", cx);
    model
        .closed
        .recv_timeout(Duration::from_secs(10))
        .expect("the connection is closed");
    let assistant = desk.assistant(cx);
    cx.update(|cx| {
        let assistant = assistant.read(cx);
        assert!(assistant.entries.is_empty() && assistant.conversation.is_none());
        assert!(assistant.running.is_none());
    });
    model.asked();
    desk.ask("你好", cx);
    let asked = model.asked().to_string();
    assert!(
        !asked.contains("第一段") && !asked.contains("看看"),
        "{asked}"
    );
}

#[gpui_kit::test]
async fn without_a_key_it_is_a_form_for_one(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(desk.has("assistant-setup", cx) && desk.has("ai-check", cx));
    assert!(!desk.has("assistant-model", cx));
    // Once there is one, the conversation can begin.
    let model = Model::new(vec![Does::Says("好。")]);
    choose(&model, cx);
    desk.settle(cx);
    assert!(!desk.has("assistant-setup", cx));
    desk.ask("你好", cx);
    assert_eq!(desk.answer(cx).0, End::Done);
    // Nothing said is written down.
    let kept = files_in(&desk.dir);
    assert!(!kept.contains("你好") && !kept.contains("好。"), "{kept}");
}
