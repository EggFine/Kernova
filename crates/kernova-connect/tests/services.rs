//! Services on the web, with a server on this computer in their place: how
//! both kinds are spoken to, where the key goes, and what is wrong.

use kernova_ai::{Address, Key};
use kernova_connect::{Answer, Connected, Problem, ProblemKind, Server, Web, connect};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

const KEY: &str = "ghp_stand_in_0123456789";

/// A request the service got.
struct Got {
    /// Its first line and headers, in lower case.
    head: String,
    body: Value,
}

impl Got {
    fn method(&self) -> &str {
        self.body["method"].as_str().unwrap_or_default()
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines().skip(1);
        lines.find_map(|line| Some(line.strip_prefix(name)?.strip_prefix(':')?.trim()))
    }
}

/// What it gives back: a status, headers and a body.
struct Reply(&'static str, String, String);

fn json_reply(id: &Value, result: Value) -> Reply {
    let body = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
    Reply("200 OK", "content-type: application/json\r\n".into(), body)
}

fn events(messages: &[Value]) -> Reply {
    let body = messages
        .iter()
        .map(|it| format!("event: message\ndata: {it}\n\n"));
    let kind = "content-type: text/event-stream\r\n".into();
    Reply(
        "200 OK",
        kind,
        format!(": hello\n\n{}", body.collect::<String>()),
    )
}

fn plain(status: &'static str, body: &str) -> Reply {
    Reply(status, String::new(), body.into())
}

struct Service {
    address: String,
    got: mpsc::Receiver<Got>,
}

fn serve(reply: impl Fn(&Got) -> Reply + Send + 'static) -> Service {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp/", listener.local_addr().unwrap());
    let (tell, got) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let Some(request) = read_request(&stream) else {
                continue;
            };
            let Reply(status, headers, body) = reply(&request);
            let _ = tell.send(request);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n{headers}\r\n{body}"
            );
        }
    });
    Service { address, got }
}

fn read_request(stream: &TcpStream) -> Option<Got> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line.trim().is_empty() {
            break;
        }
        // Values keep their letters.
        match line.split_once(':') {
            Some((name, value)) => head.push_str(&format!("{}:{value}", name.to_lowercase())),
            None => head.push_str(&line),
        }
    }
    let mut lines = head.lines();
    let length = lines.find_map(|line| line.strip_prefix("content-length:"));
    let mut body = vec![0; length.map_or(0, |length| length.trim().parse().unwrap())];
    reader.read_exact(&mut body).ok()?;
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Some(Got { head, body })
}

impl Service {
    fn web(&self) -> Web {
        Web {
            address: Address::parse_whole(&self.address).unwrap(),
            key: Key::parse(KEY),
            key_header: None,
        }
    }

    fn connect(&self) -> Result<Connected, Problem> {
        connect(Server::Web(self.web())).done_blocking()
    }

    fn next(&self) -> Got {
        self.got.recv_timeout(Duration::from_secs(10)).unwrap()
    }
}

fn call(connected: &Connected, arguments: Value) -> Result<Answer, Problem> {
    let tool = &connected.tools[0];
    connected.connection.call(tool, arguments).done_blocking()
}

fn tools() -> Value {
    json!([{
        "name": "查天气",
        "inputSchema": { "type": "object", "properties": {
            "city": { "type": "string", "x-mcp-header": "City" },
        } },
    }])
}

/// A service without a handshake, which answers as `call` does.
fn modern(call: impl Fn(&Got) -> Reply + Send + 'static) -> Service {
    serve(move |got| match got.method() {
        "server/discover" => json_reply(
            &got.body["id"],
            json!({ "resultType": "complete", "supportedVersions": ["2026-07-28"] }),
        ),
        "tools/list" => json_reply(&got.body["id"], json!({ "tools": tools() })),
        _ => call(got),
    })
}

fn said(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

#[test]
fn a_service_without_a_handshake_is_told_all_with_each_request() {
    let service = modern(|got| json_reply(&got.body["id"], said("晴")));
    let connected = service.connect().unwrap();
    let answer = call(&connected, json!({ "city": "上海" })).unwrap();
    assert_eq!(answer.text, "晴");
    for method in ["server/discover", "tools/list", "tools/call"] {
        let got = service.next();
        assert!(got.head.starts_with("POST /mcp/ HTTP/1.1"), "{}", got.head);
        assert_eq!(got.method(), method);
        assert_eq!(got.header("mcp-method"), Some(method));
        assert_eq!(got.header("mcp-protocol-version"), Some("2026-07-28"));
        assert_eq!(got.header("authorization"), Some(&*format!("Bearer {KEY}")));
        let accept = "application/json, text/event-stream";
        assert_eq!(got.header("accept"), Some(accept));
        let meta = &got.body["params"]["_meta"];
        let version = &meta["io.modelcontextprotocol/protocolVersion"];
        assert_eq!(version, "2026-07-28");
        // It is offered nothing it could ask for.
        let offered = &meta["io.modelcontextprotocol/clientCapabilities"];
        assert_eq!(*offered, json!({}));
        if method == "tools/call" {
            let name = "=?base64?5p+l5aSp5rCU?=";
            assert_eq!(got.header("mcp-name"), Some(name));
            assert_eq!(got.header("mcp-param-city"), Some("=?base64?5LiK5rW3?="));
            assert_eq!(got.body["params"]["arguments"], json!({ "city": "上海" }));
        }
    }
}

#[test]
fn an_answer_may_come_as_a_stream() {
    let service = modern(|got| {
        let id = &got.body["id"];
        events(&[
            json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} }),
            json!({ "jsonrpc": "2.0", "id": 999, "result": said("别人的") }),
            json!({ "jsonrpc": "2.0", "id": id, "result": said("自己的") }),
        ])
    });
    let connected = service.connect().unwrap();
    assert_eq!(call(&connected, json!({})).unwrap().text, "自己的");

    let cut = modern(|_| events(&[json!({ "method": "notifications/progress" })]));
    let connected = cut.connect().unwrap();
    let problem = call(&connected, json!({})).unwrap_err();
    assert_eq!(problem.kind, ProblemKind::Cut);
}

/// A service that wants a handshake, and forgets the first conversation as
/// soon as a tool is called.
fn with_handshake() -> Service {
    let conversations = std::cell::Cell::new(0);
    serve(move |got| {
        let id = &got.body["id"];
        let session = format!("s{}", conversations.get());
        match got.method() {
            "initialize" => {
                conversations.set(conversations.get() + 1);
                let session = format!("mcp-session-id: s{}\r\n", conversations.get());
                let agreed = json!({ "protocolVersion": "2025-06-18", "capabilities": {} });
                let Reply(status, headers, body) = json_reply(id, agreed);
                Reply(status, headers + &session, body)
            }
            _ if got.header("mcp-session-id") != Some(&session) => plain(
                "400 Bad Request",
                "Bad Request: No valid session ID provided",
            ),
            "notifications/initialized" => plain("202 Accepted", ""),
            "tools/list" => json_reply(id, json!({ "tools": tools() })),
            "tools/call" if session == "s1" => plain("404 Not Found", "Session not found"),
            "tools/call" => events(&[
                json!({ "jsonrpc": "2.0", "id": "p", "method": "elicitation/create" }),
                json!({ "jsonrpc": "2.0", "id": id, "result": said("好") }),
            ]),
            _ => plain("202 Accepted", ""),
        }
    })
}

#[test]
fn a_service_with_a_handshake_gets_one() {
    let service = with_handshake();
    let connected = service.connect().unwrap();
    assert_eq!(call(&connected, json!({ "city": "x" })).unwrap().text, "好");
    drop(connected);

    let discover = service.next();
    assert_eq!(discover.method(), "server/discover");
    let first = service.next();
    assert_eq!(first.method(), "initialize");
    assert_eq!(first.body["params"]["capabilities"], json!({}));
    assert_eq!(first.header("mcp-session-id"), None);
    for (method, session) in [
        ("notifications/initialized", "s1"),
        ("tools/list", "s1"),
        ("tools/call", "s1"),
    ] {
        let got = service.next();
        assert_eq!(got.method(), method);
        assert_eq!(got.header("mcp-session-id"), Some(session));
        assert_eq!(got.header("mcp-protocol-version"), Some("2025-06-18"));
        // Nothing of the new way, which it does not know.
        assert_eq!(got.header("mcp-method"), None);
        assert!(got.body["params"]["_meta"].is_null());
    }
    // Forgotten, it is greeted again and asked the same once more.
    for method in ["initialize", "notifications/initialized", "tools/call"] {
        assert_eq!(service.next().method(), method);
    }
    let refused = service.next();
    assert_eq!(refused.body["id"], "p");
    assert_eq!(refused.body["error"]["code"], -32601);
    let end = service.next();
    assert!(end.head.starts_with("DELETE /mcp/"), "{}", end.head);
    assert_eq!(end.header("mcp-session-id"), Some("s2"));
}

#[test]
fn a_key_goes_in_the_header_the_service_wants() {
    let service = modern(|got| json_reply(&got.body["id"], said("")));
    let web = Web {
        key_header: Some("X-Api-Key".into()),
        ..service.web()
    };
    connect(Server::Web(web)).done_blocking().unwrap();
    let got = service.next();
    assert_eq!(got.header("x-api-key"), Some(KEY));
    assert_eq!(got.header("authorization"), None);

    for name in ["X-Api-Key", "authorization", "PRIVATE-TOKEN"] {
        assert!(Web::is_key_header(name), "{name}");
    }
    for name in [
        "",
        "Host",
        "a b",
        "x\r\ny",
        "Mcp-Session-Id",
        "Content-Length",
        "头",
    ] {
        assert!(!Web::is_key_header(name), "{name}");
    }
}

#[test]
fn a_key_does_not_follow_to_another_address() {
    let other = serve(|_| plain("200 OK", ""));
    let to = format!("location: {}\r\n", other.address);
    let service = serve(move |_| Reply("307 Temporary Redirect", to.clone(), String::new()));
    let problem = service.connect().err().unwrap();
    assert_eq!(problem.kind, ProblemKind::Redirected);
    assert!(other.got.try_recv().is_err(), "it went there");
}

#[test]
fn what_is_wrong_is_told_apart() {
    let page = "<!DOCTYPE html><title>Not found</title>";
    for (status, body, wanted) in [
        ("401 Unauthorized", "Bad token", ProblemKind::NeedsKey),
        ("403 Forbidden", "", ProblemKind::NotAllowed),
        ("404 Not Found", page, ProblemKind::NotThere),
        ("405 Method Not Allowed", "", ProblemKind::NotThere),
        ("429 Too Many Requests", "", ProblemKind::Busy),
        ("502 Bad Gateway", page, ProblemKind::Busy),
        ("200 OK", page, ProblemKind::Garbled),
    ] {
        let problem = serve(move |_| plain(status, body)).connect().err().unwrap();
        assert_eq!(problem.kind, wanted, "{status}");
        assert!(!problem.detail.unwrap_or_default().contains("DOCTYPE"));
    }
    let newer = serve(|got| {
        let id = &got.body["id"];
        let data = json!({ "supported": ["2030-01-01"], "requested": "2026-07-28" });
        let error = json!({ "code": -32022, "message": "Unsupported", "data": data });
        let body = json!({ "jsonrpc": "2.0", "id": id, "error": error });
        plain("400 Bad Request", &body.to_string())
    });
    let problem = newer.connect().err().unwrap();
    assert_eq!(problem.kind, ProblemKind::Version);

    // Nothing listens there any more.
    let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let service = Service {
        address: format!("http://{}/mcp", gone.unwrap()),
        got: mpsc::channel().1,
    };
    let problem = service.connect().err().unwrap();
    assert_eq!(problem.kind, ProblemKind::Offline);
}

#[test]
fn a_refused_call_says_why_without_the_key() {
    let service = modern(|got| {
        let message = format!("Unknown city for {KEY}\u{200b}");
        let error = json!({ "code": -32602, "message": message });
        let body = json!({ "jsonrpc": "2.0", "id": got.body["id"], "error": error });
        plain("400 Bad Request", &body.to_string())
    });
    let problem = call(&service.connect().unwrap(), json!({})).unwrap_err();
    assert_eq!(problem.kind, ProblemKind::Refused);
    assert_eq!(problem.detail.as_deref(), Some("Unknown city for （密钥）"));
}

#[test]
fn a_service_that_asks_back_is_not_answered() {
    let service = modern(|got| {
        let wants = json!({ "resultType": "input_required", "inputRequests": {} });
        json_reply(&got.body["id"], wants)
    });
    let problem = call(&service.connect().unwrap(), json!({})).unwrap_err();
    assert_eq!(problem.kind, ProblemKind::AsksBack);
}

#[test]
fn stopping_closes_the_connection() {
    let (tell, closed) = mpsc::channel();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&stream).unwrap();
        tell.send(()).unwrap();
        // Ends with the connection.
        let _ = stream.read(&mut [0; 16]);
        tell.send(()).unwrap();
    });
    let service = Service {
        address,
        got: mpsc::channel().1,
    };
    let waiting = connect(Server::Web(service.web()));
    let soon = Duration::from_secs(10);
    closed.recv_timeout(soon).expect("it is asked");
    drop(waiting);
    closed.recv_timeout(soon).expect("it is let go of");
}
