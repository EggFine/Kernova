//! An MCP server for the tests, which start it as the program of a user's.
//! Its first argument says how it behaves, in words with a comma between
//! them; it is not part of what is given to people.

use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ways = args.first().cloned().unwrap_or_default();
    let does = |way: &str| ways.split(',').any(|it| it == way);
    if does("child") {
        return stay();
    }
    if does("greets") {
        println!("Welcome to the server!");
        println!("{{\"level\":\"info\"}}");
    }
    if does("dies") {
        eprintln!("Error: Cannot find module 'left-pad' {}", key());
        std::process::exit(1);
    }
    if does("late") {
        std::thread::sleep(Duration::from_secs(6));
    }
    let is_modern = does("modern");
    let mut has_shaken = false;
    let mut waiting = None;
    let mut lines = std::io::stdin().lines();
    while let Some(Ok(line)) = lines.next() {
        let asked: Value = serde_json::from_str(&line).expect("a message a line");
        let id = asked["id"].clone();
        let answer = |result: Value| {
            say(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        };
        let refuse = |code: i64, message: &str| {
            let error = json!({ "code": code, "message": message });
            say(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        };
        let meta = &asked["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
        match asked["method"].as_str().unwrap_or_default() {
            "server/discover" if is_modern => answer(json!({
                "resultType": "complete",
                "supportedVersions": ["2026-07-28"],
                "capabilities": { "tools": {} },
            })),
            // Some of those from before say nothing to what they do not know.
            "server/discover" if does("silent") => {}
            "initialize" if !is_modern => {
                has_shaken = true;
                answer(json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "stand-in", "version": "1" },
                }));
            }
            "notifications/cancelled"
                if waiting.as_ref() == Some(&asked["params"]["requestId"]) =>
            {
                eprintln!("{line}");
                std::process::exit(3);
            }
            _ if id.is_null() => {}
            _ if is_modern != (*meta == "2026-07-28") || !is_modern && !has_shaken => {
                refuse(
                    -32602,
                    "Received request before initialization was complete",
                );
            }
            "tools/list" => {
                // On two pages.
                let second = asked["params"]["cursor"] == "2";
                let names = match second {
                    true => vec!["wait", "ask_back", "die"],
                    false => vec!["args", "env", "child"],
                };
                let tool = |name: &str| {
                    json!({ "name": name, "description": format!("Does {name}."),
                            "inputSchema": { "type": "object" } })
                };
                let tools: Vec<Value> = names.into_iter().map(tool).collect();
                answer(match second {
                    true => json!({ "resultType": "complete", "tools": tools }),
                    false => json!({ "tools": tools, "nextCursor": "2" }),
                });
            }
            "tools/call" => {
                let text = |text: String| json!({ "content": [{ "type": "text", "text": text }] });
                match asked["params"]["name"].as_str().unwrap_or_default() {
                    "args" => answer(text(json!(args[1..]).to_string())),
                    "env" => {
                        let env: Vec<String> = std::env::vars().map(|(name, _)| name).collect();
                        answer(text(format!("{} {}", key(), json!(env))));
                    }
                    "child" => answer(text(child().to_string())),
                    // Other calls can arrive before this one is cancelled.
                    // Keep answering them until its own notification arrives.
                    "wait" => waiting = Some(id.clone()),
                    "ask_back" => {
                        for method in ["ping", "sampling/createMessage"] {
                            say(&json!({ "jsonrpc": "2.0", "id": method, "method": method }));
                        }
                        let mut replies = || lines.next().and_then(Result::ok).unwrap_or_default();
                        answer(text(format!("{}\n{}", replies(), replies())));
                    }
                    _ => std::process::exit(2),
                }
            }
            _ => refuse(-32601, "Method not found"),
        }
    }
    if does("stays") {
        stay();
    }
}

fn say(message: &Value) {
    println!("{message}");
    let _ = std::io::stdout().flush();
}

fn key() -> String {
    std::env::var("STAND_IN_KEY").unwrap_or_default()
}

/// Starts a program of its own, which can be reached for as long as it is
/// there, and gives its port.
#[expect(
    clippy::zombie_processes,
    reason = "whether it stays is what is tested"
)]
fn child() -> u16 {
    let itself = std::env::current_exe().expect("its own file");
    let mut child = Command::new(itself)
        .arg("child")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("a child");
    let mut port = String::new();
    let output = child.stdout.take().expect("its output");
    BufReader::new(output).read_line(&mut port).expect("a port");
    port.trim().parse().expect("a port")
}

fn stay() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    println!("{}", listener.local_addr().expect("its address").port());
    loop {
        let _ = listener.accept();
    }
}
