//! For tests: a server in the place of one the user would add.

use super::server::{ChosenTool, OutsideServer, Place};
use gpui_kit::TestAppContext;
use kernova_connect::{Server, Web, connect};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A server on this computer, which keeps all it is sent.
pub(crate) struct Outsider {
    pub address: String,
    /// All that comes, and the head of each request.
    pub got: mpsc::Receiver<Value>,
    pub heads: mpsc::Receiver<String>,
    /// What it says its tools are.
    pub tools: Arc<Mutex<Value>>,
}

/// One with `tools`, which answers a call with `says`, or never if that is
/// empty.
pub(crate) fn outsider(tools: Value, says: &'static str) -> Outsider {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let address = format!("http://{}/mcp", listener.local_addr().expect("address"));
    let (tell, got) = mpsc::channel();
    let (tell_head, heads) = mpsc::channel();
    let tools = Arc::new(Mutex::new(tools));
    let listed = tools.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.expect("a connection");
            let (head, asked) = read(&stream);
            let _ = tell_head.send(head);
            let _ = tell.send(asked.clone());
            let result = match asked["method"].as_str() {
                Some("server/discover") => json!({ "supportedVersions": ["2026-07-28"] }),
                Some("tools/list") => json!({ "tools": *listed.lock().expect("tools") }),
                Some("tools/call") if says.is_empty() => {
                    // It never answers.
                    std::thread::spawn(move || (&stream).read(&mut [0; 1]));
                    continue;
                }
                _ => json!({ "content": [{ "type": "text", "text": says }] }),
            };
            answer(&stream, &asked["id"], result);
        }
    });
    Outsider {
        address,
        got,
        heads,
        tools,
    }
}

fn read(stream: &TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("a head");
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().expect("a length");
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("a body");
    (head, serde_json::from_slice(&body).unwrap_or_default())
}

fn answer(mut stream: &TcpStream, id: &Value, mut result: Value) {
    result["resultType"] = json!("complete");
    let body = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
}

pub(crate) fn tool(name: &str, destroys: bool) -> Value {
    json!({
        "name": name,
        "description": "Finds things.",
        "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } },
        "annotations": { "destructiveHint": destroys },
    })
}

impl Outsider {
    /// Adds it, with all its tools chosen, as the settings do.
    pub fn add(&self, id: &str, name: &str, cx: &mut TestAppContext) {
        let web = Web {
            address: kernova_ai::Address::parse_whole(&self.address).expect("an address"),
            key: None,
            key_header: None,
        };
        let connected = connect(Server::Web(web)).done_blocking();
        let tools = connected
            .unwrap_or_else(|problem| panic!("{problem:?}"))
            .tools;
        let server = OutsideServer {
            id: id.into(),
            name: name.into(),
            place: Place::Web {
                address: self.address.clone(),
                key_header: None,
                has_key: false,
            },
            tools: tools.iter().map(ChosenTool::from).collect(),
            ..OutsideServer::default()
        };
        cx.update(|cx| super::change(cx, |servers| servers.push(server)));
        while self.got.recv_timeout(Duration::from_millis(50)).is_ok() {}
    }

    /// The arguments of the next call it gets.
    pub fn called(&self) -> Value {
        loop {
            let got = self.got.recv_timeout(Duration::from_secs(10));
            let got = got.expect("a call");
            if got["method"] == "tools/call" {
                return got["params"]["arguments"].clone();
            }
        }
    }

    /// Nothing at all has come to it.
    pub fn heard_nothing(&self) {
        let got = self.got.recv_timeout(Duration::from_millis(80));
        assert!(got.is_err(), "{got:?}");
    }
}
