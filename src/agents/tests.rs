//! AI tools from outside, connected as `kernova mcp` connects: which window
//! their calls go to, and what the user can keep them from.

use super::{CLOSED, KEPT_OUT, NOT_AN_AGENT_CHANGE, TYPING, allow, allowed, hub, init_at, product};
use crate::assistant::Keys;
use crate::assistant::tests::init as init_app;
use crate::file_window::FileWindow as _;
use crate::state::StateStore;
use crate::workbook::WorkbookWindow;
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, TestAppContext, Window};
use kernova_document::{Document, Origin, Paragraph};
use kernova_mcp::relay::RelayClient;
use kernova_mcp::tools::Kind;
use kernova_sheet::CellRef;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type Answer = Result<Value, String>;

/// A tool, on a thread of its own as it is a process of its own.
struct Tool {
    calls: mpsc::Sender<(String, Value)>,
    answers: mpsc::Receiver<Answer>,
}

impl Tool {
    fn connect(address: &str, name: &str, cx: &mut TestAppContext) -> Self {
        let (calls, asked) = mpsc::channel::<(String, Value)>();
        let (told, answers) = mpsc::channel();
        let (address, name) = (address.to_owned(), name.to_owned());
        std::thread::spawn(move || {
            let mut relay = RelayClient::connect(&address, &name).expect("Kernova listens");
            while let Ok((tool, arguments)) = asked.recv() {
                let answer = relay
                    .call(&tool, &arguments, Duration::from_secs(10))
                    .expect("an answer");
                if told.send(answer).is_err() {
                    break;
                }
            }
        });
        let tool = Tool { calls, answers };
        // The first call waits for the connection.
        let _ = tool.call("no_such_tool", json!({}), cx);
        tool
    }

    fn call(&self, tool: &str, arguments: Value, cx: &mut TestAppContext) -> Answer {
        self.calls
            .send((tool.to_owned(), arguments))
            .expect("connected");
        let start = Instant::now();
        loop {
            cx.run_until_parked();
            if let Ok(answer) = self.answers.try_recv() {
                return answer;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Office {
    address: String,
    dir: PathBuf,
}

impl Drop for Office {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Kernova, listening at an address of the test's own once a file is open.
fn office(tag: &str, cx: &mut TestAppContext) -> Office {
    cx.executor().allow_parking();
    let (store, _) = Keys::in_memory();
    let dir = init_app(store, cx);
    let name = format!("kernova-agents-{}-{tag}", std::process::id());
    let address = if cfg!(windows) {
        name
    } else {
        let socket = std::env::temp_dir().join(format!("{name}.sock"));
        socket.to_string_lossy().into_owned()
    };
    cx.update(|cx| {
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
        crate::workbook::bind_keys(cx);
        init_at(address.clone(), cx);
    });
    Office { address, dir }
}

fn opened<W: 'static>(
    opening: gpui_kit::Task<anyhow::Result<(AnyWindowHandle, Entity<W>)>>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<W>) {
    cx.run_until_parked();
    let opened = cx.foreground_executor().block_test(opening);
    cx.run_until_parked();
    opened.expect("the window")
}

fn document(text: &str, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    let opening = cx.update(crate::workspace::open_window);
    let (window, workspace) = opened(opening, cx);
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text(text));
    let document = builder.build();
    let editor = cx.update(|cx| workspace.read(cx).editor().clone());
    editor.update(cx, |editor, cx| editor.set_document(document, cx));
    (window, workspace)
}

fn workbook(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<WorkbookWindow>) {
    let opening = cx.update(crate::workbook::open_window);
    opened(opening, cx)
}

fn text(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| workspace.read(cx).open_file(cx).content().plain_text())
}

fn cell(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let open = book.read(cx).open_file(cx);
        let workbook = open.content();
        workbook.display(workbook.sheets()[0].id(), CellRef::new(0, 0))
    })
}

fn turn_to(window: AnyWindowHandle, cx: &mut TestAppContext) {
    in_window(window, cx, |window, _| window.activate_window());
    cx.run_until_parked();
}

fn in_window<R>(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .expect("the window is open")
}

#[gpui_kit::test]
async fn each_tool_works_on_the_kind_of_file_it_is_for(cx: &mut TestAppContext) {
    let office = office("kinds", cx);
    let (_, doc) = document("第一段", cx);
    let (_, book) = workbook(cx);
    let tool = Tool::connect(&office.address, "claude-code", cx);

    let set = json!({ "cell": "A1", "rows": [["=1+1"]] });
    tool.call("set_cells", set, cx).expect("set");
    assert_eq!(cell(&book, cx), "2");
    let find = json!({ "find": "第一", "replace": "头一" });
    tool.call("replace_text", find, cx).expect("replaced");
    assert_eq!(text(&doc, cx).trim(), "头一段");

    // What both kinds have goes to the file worked on last.
    tool.call("undo", json!({}), cx).expect("undone");
    assert_eq!(text(&doc, cx).trim(), "第一段");
    assert_eq!(cell(&book, cx), "2");

    // There is no presentation, and it says what there is instead.
    let refused = tool.call("read_slides", json!({}), cx).expect_err("none");
    assert!(refused.contains("no presentation open"), "{refused}");
    assert!(refused.contains("get_workbook") && refused.contains("get_document"));
}

#[gpui_kit::test]
async fn it_stays_with_its_file_until_it_asks_what_is_open(cx: &mut TestAppContext) {
    let office = office("sticky", cx);
    let (first_window, first) = document("甲", cx);
    let (second_window, second) = document("乙", cx);
    let tool = Tool::connect(&office.address, "codex", cx);
    turn_to(first_window, cx);
    tool.call("get_document", json!({}), cx).expect("read");
    turn_to(second_window, cx);
    let add = |text: &str| json!({ "markdown": text });
    tool.call("insert_paragraphs", add("一"), cx)
        .expect("added");
    assert!(text(&first, cx).contains('一'));
    assert!(!text(&second, cx).contains('一'));
    tool.call("get_document", json!({}), cx).expect("read");
    tool.call("insert_paragraphs", add("二"), cx)
        .expect("added");
    assert!(text(&second, cx).contains('二'));

    // Closed, its file is not swapped for another behind its back.
    in_window(second_window, cx, |window, _| window.remove_window());
    drop(second);
    cx.run_until_parked();
    let refused = tool.call("insert_paragraphs", add("三"), cx);
    assert_eq!(refused, Err(CLOSED.to_owned()));
    tool.call("read_paragraphs", json!({}), cx).expect("read");
    tool.call("insert_paragraphs", add("三"), cx)
        .expect("added");
    assert!(text(&first, cx).contains('三'));
}

#[gpui_kit::test]
async fn it_reads_a_file_opened_since_before_it_changes_it(cx: &mut TestAppContext) {
    let office = office("replaced", cx);
    let (_, doc) = document("甲", cx);
    let tool = Tool::connect(&office.address, "codex", cx);
    tool.call("get_document", json!({}), cx).expect("read");
    doc.update(cx, |_, cx| super::file_replaced(cx));
    let add = json!({ "markdown": "新" });
    // Refused as often as it tries.
    for _ in 0..2 {
        let refused = tool.call("insert_paragraphs", add.clone(), cx);
        assert_eq!(refused, Err(super::REPLACED.to_owned()));
        let _ = tool.call("read_paragraphs", json!({ "count": 0 }), cx);
        let path = office.dir.join("out.pdf");
        let refused = tool.call("export_pdf", json!({ "path": path }), cx);
        assert_eq!(refused, Err(super::REPLACED.to_owned()));
        assert!(!path.exists());
    }
    tool.call("read_paragraphs", json!({}), cx).expect("read");
    tool.call("insert_paragraphs", add, cx).expect("added");
    assert!(text(&doc, cx).contains('新'));
}

#[gpui_kit::test]
async fn what_the_user_does_is_theirs(cx: &mut TestAppContext) {
    let office = office("theirs", cx);
    let (window, book) = workbook(cx);
    let tool = Tool::connect(&office.address, "codex", cx);
    // They are typing in a cell.
    in_window(window, cx, |window, cx| {
        window.render_frame(cx);
        window.input("7", cx);
        window.render_frame(cx);
    });
    let set = json!({ "cell": "B1", "rows": [["x"]] });
    assert_eq!(tool.call("set_cells", set.clone(), cx), Err(TYPING.into()));
    tool.call("get_workbook", json!({}), cx)
        .expect("reading is fine");
    in_window(window, cx, |window, cx| window.press("enter", cx));
    cx.run_until_parked();
    assert_eq!(cell(&book, cx), "7");
    // And what they typed is not undone.
    let undone = tool.call("undo", json!({}), cx);
    assert_eq!(undone, Err(NOT_AN_AGENT_CHANGE.into()));
    tool.call("set_cells", set, cx).expect("set");
    tool.call("undo", json!({}), cx).expect("undone");
    assert_eq!(cell(&book, cx), "7");
    let origin = cx.update(|cx| book.read(cx).undo_origin(cx));
    assert_eq!(origin, Some(Origin::User));
}

#[gpui_kit::test]
async fn disconnecting_keeps_them_out_until_they_are_let_in_again(cx: &mut TestAppContext) {
    let office = office("out", cx);
    let (window, doc) = document("甲", cx);
    let tool = Tool::connect(&office.address, "claude-code", cx);
    let shown = |cx: &mut TestAppContext| {
        for _ in 0..3 {
            in_window(window, cx, |window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
        in_window(window, cx, |window, _| {
            window.try_find("agents-connected").is_some()
        })
    };
    assert!(shown(cx));
    in_window(window, cx, super::disconnect);
    assert!(!shown(cx) && !cx.update(|cx| allowed(cx)));
    let add = json!({ "markdown": "新" });
    for (name, arguments) in [
        ("get_document", json!({})),
        ("insert_paragraphs", add.clone()),
    ] {
        assert_eq!(tool.call(name, arguments, cx), Err(KEPT_OUT.into()));
    }
    assert_eq!(text(&doc, cx).trim(), "甲");
    // A new connection is no way round it.
    let other = Tool::connect(&office.address, "claude-code", cx);
    assert_eq!(other.call("undo", json!({}), cx), Err(KEPT_OUT.into()));
    assert!(!shown(cx));

    cx.update(|cx| allow(true, cx));
    assert!(shown(cx));
    tool.call("insert_paragraphs", add, cx).expect("added");
    drop((tool, other));
    let start = Instant::now();
    while shown(cx) {
        assert!(start.elapsed() < Duration::from_secs(10), "still there");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
async fn switched_off_in_another_kernova_they_are_kept_out_of_this_one(cx: &mut TestAppContext) {
    let office = office("both", cx);
    document("甲", cx);
    let tool = Tool::connect(&office.address, "claude-code", cx);
    tool.call("get_document", json!({}), cx).expect("read");
    let mut other = StateStore::at(Some(office.dir.join("state.json")));
    other.update(|state| state.agents.allowed = false);
    let refused = tool.call("get_document", json!({}), cx);
    assert_eq!(refused, Err(KEPT_OUT.into()));
    // And what this one writes does not let them in again.
    cx.update(|cx| crate::state::update(cx, |state| state.recent.add("一.knd".as_ref())));
    let written = StateStore::at(Some(office.dir.join("state.json")));
    assert!(!written.state().agents.allowed);
}

#[gpui_kit::test]
async fn another_kernova_that_has_them_is_said_and_taken_over_from(cx: &mut TestAppContext) {
    let office = office("elsewhere", cx);
    let other = kernova_mcp::relay::listen(&office.address).expect("the other Kernova");
    let (window, _) = document("甲", cx);
    let listening = |cx: &mut TestAppContext| {
        cx.update(|cx| hub(cx).expect("the hub").read(cx).listening.clone())
    };
    assert_eq!(listening(cx), super::Listening::Elsewhere);
    // It closes. Its thread ends with the next connection.
    drop(other);
    let _ = RelayClient::connect(&office.address, "last");
    if !cfg!(windows) {
        let _ = std::fs::remove_file(&office.address);
    }
    workbook(cx);
    turn_to(window, cx);
    assert_eq!(listening(cx), super::Listening::Yes);
}

#[test]
fn tools_go_by_the_names_people_know() {
    assert_eq!(product("claude-code"), "Claude Code");
    assert_eq!(product("codex-mcp-client"), "Codex");
    assert_eq!(product("Zed"), "Zed");
    assert_eq!(product(""), "一个 AI 工具");
    // Every kind of file has a tool that tells what is open.
    for kind in Kind::ALL {
        assert!(kind.has(kind.overview()));
    }
}
