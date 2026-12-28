//! A server in the model's place, and a window with the sidebar to ask it
//! from.

use crate::assistant::panel::{Assistant, End, Entry, Part};
use crate::assistant::{SidebarHost, prefs};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, ElementId, Entity, TestAppContext, Window};
use kernova_ai::{Address, Service};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ----- The model ------------------------------------------------------------

/// 撤销这次修改 under the answer `id`.
pub(super) fn take_back(id: u64) -> ElementId {
    action("assistant-answer", id, "take-back")
}

/// 重试 in what is said of the answer `id`, which failed.
pub(super) fn retry(id: u64) -> ElementId {
    action("assistant-failed", id, "retry")
}

pub(super) fn action(message: &'static str, id: u64, name: &'static str) -> ElementId {
    ElementId::from((ElementId::from((message, id)), name))
}

/// What the server does with a question.
pub enum Does {
    Says(&'static str),
    /// Calls tools, after saying something.
    Calls(&'static str, Vec<(&'static str, Value)>),
    /// Says something and then nothing more, until the connection closes.
    Hangs(&'static str),
    /// Says something and breaks off.
    Breaks(&'static str),
    Refuses(&'static str, Value),
    /// Does it once it is told to.
    Once(mpsc::Receiver<()>, Box<Does>),
}

/// The server's side of the conversation.
pub struct Model {
    address: String,
    asked: mpsc::Receiver<Value>,
    closed: mpsc::Receiver<()>,
}

impl Model {
    pub fn new(script: Vec<Does>) -> Self {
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
    pub fn asked(&self) -> Value {
        self.asked
            .recv_timeout(Duration::from_secs(10))
            .expect("a question")
    }

    /// Waits until the connection of an answer that hangs is closed.
    pub fn closed(&self) {
        self.closed
            .recv_timeout(Duration::from_secs(10))
            .expect("the connection is closed");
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
    if let Does::Once(told, does) = does {
        let _ = told.recv_timeout(Duration::from_secs(10));
        return answer(stream, *does, closing);
    }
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
        Does::Refuses(..) | Does::Once(..) => {}
    }
    write!(stream, "data: [DONE]\n\n")
}

/// Makes `model` the one asked.
pub fn choose(model: &Model, cx: &mut TestAppContext) {
    let address = Address::parse(&model.address).expect("an address");
    cx.update(|cx| {
        prefs::update(cx, |prefs| {
            prefs.choose_service(Service::Custom);
            prefs.set_address(&address);
            prefs.choose_model(Service::Custom, "test-model");
        });
    });
}

/// The JSON that went before the user's words in the last question, under
/// `kind`.
pub fn context(kind: &str, asked: &Value) -> Value {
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
            let from = part.find(&format!("{{\"{kind}\""))?;
            serde_json::Deserializer::from_str(&part[from..])
                .into_iter::<Value>()
                .next()?
                .ok()
        })
        .unwrap_or_else(|| panic!("no context in {text}"))[kind]
        .take()
}

/// What the tools answered.
pub fn results(asked: &Value) -> Vec<String> {
    let messages = asked["messages"].as_array().expect("messages");
    messages
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

// ----- The window -----------------------------------------------------------

/// Gives the sidebar of a window, while it is open.
type Shown = Box<dyn Fn(&mut App) -> Option<Entity<Assistant>>>;

/// A window with the sidebar.
pub struct Seat {
    window: AnyWindowHandle,
    shown: Shown,
    pub dir: PathBuf,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Seat {
    pub fn new<H: SidebarHost>(
        window: AnyWindowHandle,
        host: Entity<H>,
        dir: PathBuf,
        cx: &mut TestAppContext,
    ) -> Self {
        // The answers come from a thread of their own.
        cx.executor().allow_parking();
        let seat = Seat {
            window,
            shown: Box::new(move |cx| host.update(cx, |host, _| host.sidebar().shown())),
            dir,
        };
        seat.settle(cx);
        seat
    }

    pub fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            self.update(cx, |window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    }

    pub fn update<R>(
        &self,
        cx: &mut TestAppContext,
        with: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| with(window, cx))
            .expect("window is open")
    }

    pub fn press(&self, key: &str, mac: &str, cx: &mut TestAppContext) {
        let key = if cfg!(target_os = "macos") { mac } else { key };
        self.update(cx, |window, cx| window.press(key, cx));
        self.settle(cx);
    }

    pub fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        let id = id.into();
        self.update(cx, |window, cx| window.click(id, cx));
        self.settle(cx);
    }

    pub fn has(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        self.update(cx, |window, _| window.try_find(id).is_some())
    }

    pub fn assistant(&self, cx: &mut TestAppContext) -> Entity<Assistant> {
        cx.update(|cx| (self.shown)(cx))
            .expect("the sidebar is open")
    }

    /// Types `text` in the message box and presses Enter.
    pub fn send(&self, text: &str, cx: &mut TestAppContext) {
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
    pub fn done(&self, cx: &mut TestAppContext) {
        self.until(cx, |assistant, _| assistant.running.is_none());
        self.settle(cx);
    }

    pub fn until(&self, cx: &mut TestAppContext, met: impl Fn(&Assistant, &App) -> bool) {
        let assistant = self.assistant(cx);
        let start = Instant::now();
        loop {
            cx.run_until_parked();
            // Existing scripts expect the person to accept each local edit.
            // Only answer this specific prompt, never an outside-tool request.
            if cx
                .pending_prompt()
                .is_some_and(|(msg, _)| msg == "应用这项修改？")
            {
                cx.simulate_prompt_answer("应用");
                continue;
            }
            if cx.update(|cx| met(assistant.read(cx), cx)) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "it took too long"
            );
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(5));
        }
    }

    pub fn ask(&self, text: &str, cx: &mut TestAppContext) {
        self.send(text, cx);
        self.done(cx);
    }

    /// How the last answer ended, its words, and what it did.
    pub fn answer(&self, cx: &mut TestAppContext) -> (End, String, Vec<String>) {
        let assistant = self.assistant(cx);
        cx.update(|cx| {
            let Some(Entry::Answer(answer)) = assistant.read(cx).entries.last() else {
                panic!("no answer");
            };
            let steps = answer.parts.iter().filter_map(|part| match part {
                Part::Steps { steps, .. } => Some(steps.iter().map(|step| step.said.to_string())),
                Part::Text(_) | Part::Outside(_) => None,
            });
            (
                answer.end.clone(),
                answer.words(cx),
                steps.flatten().collect(),
            )
        })
    }

    /// The answer at the end of the conversation.
    pub fn last_id(&self, cx: &mut TestAppContext) -> u64 {
        let assistant = self.assistant(cx);
        cx.update(|cx| match assistant.read(cx).entries.last() {
            Some(Entry::Answer(answer)) => answer.id,
            _ => panic!("no answer"),
        })
    }

    /// What the user reads of what went along with their last question.
    pub fn brought(&self, cx: &mut TestAppContext) -> String {
        let assistant = self.assistant(cx);
        cx.update(|cx| {
            let mut entries = assistant.read(cx).entries.iter().rev();
            let brought = entries.find_map(|entry| match entry {
                Entry::Asked { brought, .. } => Some(brought.to_string()),
                _ => None,
            });
            brought.expect("a question")
        })
    }
}
