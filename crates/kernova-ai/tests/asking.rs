//! Asks a server on this computer that says what the real ones do, and what
//! they do when something is wrong.

use kernova_ai::{
    Address, Asking, Conversation, Endpoint, ErrorKind, Heard, Key, Piece, Reply, Service, Stop,
    ToolResult, ToolSpec, ask, models,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const KEY: &str = "sk-test-0123456789abcdef";

/// What the server got: the request line and headers in lower case, and the
/// body.
struct Got {
    head: String,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

/// A server that hands each connection to the next of `answers`, and gives
/// back what it was asked.
struct Server {
    address: String,
    got: mpsc::Receiver<Got>,
}

type Answer = Box<dyn FnOnce(&mut TcpStream) + Send>;

fn serve(answers: Vec<Answer>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tell, got) = mpsc::channel();
    std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = tell.send(read_request(&stream));
            answer(&mut stream);
        }
    });
    Server { address, got }
}

fn read_request(stream: &TcpStream) -> Got {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        head.push_str(&line.to_lowercase());
    }
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Got {
        head,
        body: String::from_utf8(body).unwrap(),
    }
}

/// An answer with `status`, further `headers` and `body`.
fn answer(status: &str, headers: &str, body: impl Into<String>) -> Answer {
    let (status, headers, body) = (status.to_owned(), headers.to_owned(), body.into());
    Box::new(move |stream| {
        let length = body.len();
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n{headers}\r\n{body}"
        );
    })
}

/// A stream of `events`, sent one at a time as chunks, with its proper end
/// if `whole`.
fn stream(events: Vec<String>, whole: bool) -> Answer {
    Box::new(move |stream| {
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n"
        );
        for event in events {
            let _ = write!(stream, "{:x}\r\n{event}\r\n", event.len());
            let _ = stream.flush();
        }
        if whole {
            let _ = write!(stream, "0\r\n\r\n");
        }
    })
}

/// One of Claude's events.
fn claude(data: Value) -> String {
    let name = data["type"].as_str().unwrap();
    format!("event: {name}\ndata: {data}\n\n")
}

fn claude_says(text: &[&str]) -> Vec<String> {
    let mut events = vec![
        claude(json!({"type": "message_start", "message": {"id": "msg_1", "content": []}})),
        claude(json!({"type": "ping"})),
        claude(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        ),
    ];
    for text in text {
        events.push(claude(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})));
    }
    events.push(claude(json!({"type": "content_block_stop", "index": 0})));
    events.push(claude(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 5}})));
    events.push(claude(json!({"type": "message_stop"})));
    events
}

fn endpoint(service: Service, server: &Server, path: &str) -> Endpoint {
    let address = Address::parse(&format!("{}{path}", server.address)).unwrap();
    Endpoint::stand_in(service, address, Key::parse(KEY))
}

fn asked(text: &str) -> Conversation {
    let mut conversation = Conversation::new("You are Kernova's assistant.", Vec::new());
    conversation.ask(text, None);
    conversation
}

/// Everything heard until the end, and the last of it.
fn all(asking: &Asking) -> (Vec<Heard>, Heard) {
    let mut heard = Vec::new();
    while let Some(next) = asking.next_blocking() {
        heard.push(next);
    }
    let last = heard.pop().expect("something is always heard last");
    (heard, last)
}

fn reply(heard: Heard) -> Reply {
    match heard {
        Heard::Answer(reply) => reply,
        other => panic!("not an answer: {other:?}"),
    }
}

fn failure(heard: Heard) -> kernova_ai::AiError {
    match heard {
        Heard::Failed(error) => error,
        other => panic!("not a failure: {other:?}"),
    }
}

fn ask_claude(server: &Server) -> (Vec<Heard>, Heard) {
    all(&ask(
        &endpoint(Service::Claude, server, "/v1"),
        "claude-opus-5-6",
        None,
        &asked("你好"),
    ))
}

#[test]
fn claude_answers_piece_by_piece() {
    let server = serve(vec![stream(claude_says(&["你", "好！"]), true)]);
    let (pieces, last) = ask_claude(&server);
    let text: Vec<_> = pieces
        .iter()
        .filter_map(|heard| match heard {
            Heard::Piece(Piece::Text(text)) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, ["你", "好！"]);
    let reply = reply(last);
    assert_eq!((reply.text.as_str(), reply.stop), ("你好！", Stop::Done));

    let got = server.got.recv().unwrap();
    assert!(
        got.head.starts_with("post /v1/messages http/1.1"),
        "{}",
        got.head
    );
    assert!(got.head.contains(&format!("x-api-key: {KEY}")));
    assert!(got.head.contains("anthropic-version: 2026-10-21"));
    assert!(!got.head.contains("authorization"));
    assert!(
        got.head
            .contains(concat!("user-agent: kernova/", env!("CARGO_PKG_VERSION")))
    );
    let body = got.json();
    assert_eq!(body["model"], "claude-opus-5-6");
    assert_eq!(body["stream"], true);
    assert!(!got.body.contains(KEY));
}

#[test]
fn a_tool_is_called_and_its_result_goes_back() {
    let call = vec![
        claude(json!({"type": "message_start", "message": {"id": "msg_1", "content": []}})),
        claude(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "read_document", "input": {}}}),
        ),
        claude(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"from\":"}}),
        ),
        claude(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "1}"}}),
        ),
        claude(json!({"type": "content_block_stop", "index": 0})),
        claude(
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 5}}),
        ),
        claude(json!({"type": "message_stop"})),
    ];
    let server = serve(vec![
        stream(call, true),
        stream(claude_says(&["读完了"]), true),
    ]);
    let endpoint = endpoint(Service::Claude, &server, "/v1");
    let mut conversation = Conversation::new(
        "Help.",
        vec![ToolSpec {
            name: "read_document".into(),
            description: "Reads it.".into(),
            schema: json!({"type": "object", "properties": {"from": {"type": "integer"}}}),
        }],
    );
    conversation.ask("总结一下", None);
    let (_, last) = all(&ask(&endpoint, "claude-opus-5-6", None, &conversation));
    let calls = conversation.answered(reply(last));
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].arguments, Ok(json!({"from": 1})));
    conversation.ran(vec![ToolResult {
        id: calls[0].id.clone(),
        outcome: Ok("第一段".into()),
    }]);
    let (_, last) = all(&ask(&endpoint, "claude-opus-5-6", None, &conversation));
    assert_eq!(reply(last).text, "读完了");

    let first = server.got.recv().unwrap().json();
    assert_eq!(first["tools"][0]["name"], "read_document");
    let second = server.got.recv().unwrap().json();
    let messages = second["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"][0]["input"], json!({"from": 1}));
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_1");
}

#[test]
fn a_server_of_ones_own_needs_no_key() {
    let events = vec![
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"在\"}}]}\n\n".into(),
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"的\"},\"finish_reason\":\"stop\"}]}\n\n".into(),
        "data: [DONE]\n\n".into(),
    ];
    let server = serve(vec![stream(events, true)]);
    let endpoint = Endpoint::custom(
        Address::parse(&format!("{}/v1", server.address)).unwrap(),
        None,
    );
    let (_, last) = all(&ask(&endpoint, "qwen3", None, &asked("在吗")));
    assert_eq!(reply(last).text, "在的");
    let got = server.got.recv().unwrap();
    assert!(got.head.starts_with("post /v1/chat/completions "));
    assert!(!got.head.contains("authorization"));
}

#[test]
fn without_a_key_nothing_is_sent() {
    let server = serve(vec![answer("200 OK", "", "")]);
    let address = Address::parse(&server.address).unwrap();
    for service in [Service::Claude, Service::OpenAi] {
        let endpoint = Endpoint::stand_in(service, address.clone(), None);
        let (_, last) = all(&ask(&endpoint, "any", None, &asked("你好")));
        assert_eq!(failure(last).kind, ErrorKind::NoKey);
        assert_eq!(models(&endpoint).unwrap_err().kind, ErrorKind::NoKey);
    }
    assert!(server.got.try_recv().is_err());
}

#[test]
fn a_wrong_key_is_said_and_not_shown() {
    let body = json!({"type": "error", "error": {"type": "authentication_error", "message": format!("invalid x-api-key {KEY}")}});
    let server = serve(vec![answer("401 Unauthorized", "", body.to_string())]);
    let (heard, last) = ask_claude(&server);
    assert!(heard.is_empty());
    let error = failure(last);
    assert_eq!(error.kind, ErrorKind::BadKey);
    assert!(!format!("{error:?}{}", error.said(Service::Claude)).contains(KEY));
}

#[test]
fn a_busy_service_is_asked_again() {
    let busy =
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}});
    let server = serve(vec![
        answer(
            "429 Too Many Requests",
            "retry-after: 1\r\n",
            busy.to_string(),
        ),
        answer("529 Overloaded", "retry-after: 0\r\n", busy.to_string()),
        stream(claude_says(&["好"]), true),
    ]);
    let (heard, last) = ask_claude(&server);
    let waits = heard
        .iter()
        .filter(|heard| matches!(heard, Heard::Waiting(1)))
        .count();
    assert_eq!(waits, 2, "{heard:?}");
    assert_eq!(reply(last).text, "好");
}

#[test]
fn a_long_wait_is_left_to_the_user() {
    let limited =
        json!({"type": "error", "error": {"type": "rate_limit_error", "message": "Slow down"}});
    let server = serve(vec![answer(
        "429 Too Many Requests",
        "retry-after: 600\r\n",
        limited.to_string(),
    )]);
    let (heard, last) = ask_claude(&server);
    assert!(heard.is_empty());
    let error = failure(last);
    assert_eq!(
        (error.kind, error.retry_after),
        (ErrorKind::Limited, Some(600))
    );
}

#[test]
fn an_answer_cut_off_is_not_taken_for_a_whole_one() {
    let mut events = claude_says(&["说到一", "半"]);
    events.truncate(5);
    let server = serve(vec![stream(events, false)]);
    let (heard, last) = ask_claude(&server);
    assert!(heard.contains(&Heard::Piece(Piece::Text("半".into()))));
    assert_eq!(failure(last).kind, ErrorKind::Cut);
}

#[test]
fn what_is_no_answer_is_told_apart() {
    let page = "<html>welcome</html>";
    let elsewhere = "location: https://example.com/v1/messages\r\n";
    for (given, kind) in [
        (answer("200 OK", "", page), ErrorKind::Garbled),
        (answer("302 Found", elsewhere, ""), ErrorKind::Redirected),
        (answer("404 Not Found", "", page), ErrorKind::NotFound),
        (answer("400 Bad Request", "", page), ErrorKind::BadRequest),
        (
            answer("413 Payload Too Large", "", page),
            ErrorKind::TooLong,
        ),
        (
            Box::new(|_: &mut TcpStream| {}) as Answer,
            ErrorKind::Offline,
        ),
    ] {
        let server = serve(vec![given]);
        let (_, last) = ask_claude(&server);
        assert_eq!(failure(last).kind, kind);
    }
}

#[test]
fn nobody_there_is_said_soon() {
    // This end of a connection has a port where nothing listens. While it is
    // held, no server of the tests beside this one is given that port.
    let other_end = TcpListener::bind("127.0.0.1:0").unwrap();
    let held = TcpStream::connect(other_end.local_addr().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    let address = Address::parse(&format!("http://127.0.0.1:{port}/v1")).unwrap();
    let (_, last) = all(&ask(
        &Endpoint::custom(address, None),
        "any",
        None,
        &asked("在吗"),
    ));
    assert_eq!(failure(last).kind, ErrorKind::Offline);
}

#[test]
fn stopping_closes_the_connection_at_once() {
    let (tell, closed) = mpsc::channel();
    let quiet: Answer = Box::new(move |stream| {
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
            claude_says(&["想"])[..4].concat()
        );
        // Says nothing more, and waits for the other end to go.
        let started = Instant::now();
        let mut byte = [0];
        let _ = stream.read(&mut byte);
        let _ = tell.send(started.elapsed());
    });
    let server = serve(vec![quiet]);
    let asking = ask(
        &endpoint(Service::Claude, &server, "/v1"),
        "claude-opus-5-6",
        None,
        &asked("你好"),
    );
    while asking.next_blocking() != Some(Heard::Piece(Piece::Text("想".into()))) {}
    drop(asking);
    let waited = closed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(waited < Duration::from_secs(3), "{waited:?}");
}

#[test]
fn models_are_listed_with_only_the_key() {
    let list = json!({"data": [
        {"type": "model", "id": "claude-opus-5-6", "display_name": "Claude Opus 5.6", "max_tokens": 128000},
        {"type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5", "max_tokens": 64000},
    ]});
    let server = serve(vec![answer("200 OK", "", list.to_string())]);
    let found = models(&endpoint(Service::Claude, &server, "/v1")).unwrap();
    let names: Vec<_> = found
        .models
        .iter()
        .map(|model| model.name.as_str())
        .collect();
    assert_eq!(names, ["Claude Opus 5.6", "Claude Haiku 5.5"]);
    assert_eq!(found.models[0].longest, Some(128_000));
    let got = server.got.recv().unwrap();
    assert!(got.head.starts_with("get /v1/models?limit=100 "));
    assert!(got.head.contains(&format!("x-api-key: {KEY}")));
    assert!(got.body.is_empty());
}

#[test]
fn openais_models_are_the_newest_first_and_only_those_that_talk() {
    let list = json!({"data": [
        {"id": "gpt-5.6-terra", "created": 1},
        {"id": "gpt-image-2", "created": 5},
        {"id": "gpt-6.3-astra", "created": 9},
    ]});
    let server = serve(vec![answer("200 OK", "", list.to_string())]);
    let found = models(&endpoint(Service::OpenAi, &server, "/v1")).unwrap();
    let ids: Vec<_> = found.models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["gpt-6.3-astra", "gpt-5.6-terra"]);
    let got = server.got.recv().unwrap();
    assert!(got.head.contains(&format!("authorization: bearer {KEY}")));
}

#[test]
fn a_bare_server_is_found_under_v1() {
    let server = serve(vec![
        answer("404 Not Found", "", "404 page not found"),
        answer("200 OK", "", json!({"data": [{"id": "qwen3"}]}).to_string()),
    ]);
    let endpoint = Endpoint::custom(Address::parse(&server.address).unwrap(), None);
    let found = models(&endpoint).unwrap();
    assert_eq!(found.address.as_str(), format!("{}/v1", server.address));
    assert_eq!(found.models[0].id, "qwen3");
    assert!(server.got.recv().unwrap().head.starts_with("get /models "));
    assert!(
        server
            .got
            .recv()
            .unwrap()
            .head
            .starts_with("get /v1/models ")
    );
}
