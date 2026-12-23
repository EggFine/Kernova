//! Programs that serve MCP, started for real: how they are spoken to, what
//! they are given, and that nothing of them stays.

use kernova_ai::Key;
use kernova_connect::{Answer, Connected, Problem, ProblemKind, Program, Server, connect};
use serde_json::{Value, json};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const KEY: &str = "sk-stand-in-0123456789";

fn stand_in(ways: &str, args: &[&str]) -> Program {
    let args = std::iter::once(&ways).chain(args);
    Program {
        command: env!("CARGO_BIN_EXE_kernova-connect-stand-in").into(),
        args: args.map(|arg| (*arg).to_owned()).collect(),
        env: vec![("STAND_IN_MODE".into(), "test".into())],
        keys: vec![("STAND_IN_KEY".into(), Key::parse(KEY).unwrap())],
    }
}

fn connected(program: Program) -> Connected {
    let connected = connect(Server::Program(program)).done_blocking();
    connected.unwrap_or_else(|problem| panic!("{problem:?}"))
}

fn call(connected: &Connected, name: &str) -> Result<Answer, Problem> {
    let tool = connected.tools.iter().find(|tool| tool.name == name);
    let waiting = connected.connection.call(tool.expect(name), json!({}));
    waiting.done_blocking()
}

fn is_there(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

fn goes(port: u16) -> bool {
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(10) {
        if !is_there(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn programs_of_both_kinds_are_spoken_to() {
    for ways in ["modern", "handshake", "handshake,greets", "modern,greets"] {
        let connected = connected(stand_in(ways, &["一", "two words"]));
        let names: Vec<_> = connected.tools.iter().map(|tool| &tool.name[..]).collect();
        let all = ["args", "env", "child", "wait", "ask_back", "die"];
        assert_eq!(names, all, "{ways}");
        assert!(connected.left_out.is_empty());
        let answer = call(&connected, "args").unwrap();
        assert_eq!(answer.text, r#"["一","two words"]"#, "{ways}");
    }
}

#[test]
fn a_program_that_says_nothing_to_the_first_question_gets_the_other() {
    let begun = Instant::now();
    let connected = connected(stand_in("handshake,silent", &[]));
    assert_eq!(connected.tools.len(), 6);
    assert!(begun.elapsed() >= Duration::from_secs(5));
}

#[test]
fn a_program_that_takes_its_time_to_start_is_waited_for() {
    for ways in ["modern,late", "handshake,late"] {
        assert_eq!(connected(stand_in(ways, &[])).tools.len(), 6, "{ways}");
    }
}

#[test]
fn a_program_gets_its_own_keys_and_none_of_kernovas() {
    // Set for this process by cargo, as anything may be for Kernova's.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let answer = call(&connected(stand_in("modern", &[])), "env").unwrap();
    for given in ["STAND_IN_KEY", "STAND_IN_MODE", "PATH"] {
        assert!(answer.text.contains(given), "{given}");
    }
    assert!(!answer.text.contains("CARGO_MANIFEST_DIR"));
    // And what it says goes on without them.
    assert!(!answer.text.contains(KEY));
    assert!(answer.text.starts_with("（密钥） "), "{}", answer.text);
}

#[test]
fn a_program_that_asks_back_gets_nothing() {
    let answer = call(&connected(stand_in("handshake", &[])), "ask_back").unwrap();
    let replies: Vec<Value> = answer
        .text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies[0]["result"], json!({}));
    assert_eq!(replies[1]["error"]["code"], -32601);
}

#[test]
fn a_program_that_ends_says_why() {
    let problem = connect(Server::Program(stand_in("dies", &[])))
        .done_blocking()
        .err()
        .expect("it is gone");
    assert_eq!(problem.kind, ProblemKind::Ended);
    let said = problem.detail.unwrap();
    assert_eq!(said, "Error: Cannot find module 'left-pad' （密钥）");

    let connected = connected(stand_in("modern", &[]));
    assert_eq!(
        call(&connected, "die").unwrap_err().kind,
        ProblemKind::Ended
    );
    assert_eq!(
        call(&connected, "args").unwrap_err().kind,
        ProblemKind::Ended
    );
}

#[test]
fn a_call_that_is_stopped_is_called_off() {
    let connected = connected(stand_in("modern", &[]));
    let wait = connected.tools.iter().find(|tool| tool.name == "wait");
    drop(connected.connection.call(wait.unwrap(), json!({})));
    // It ends when told, and says what it was told.
    let begun = Instant::now();
    let problem = loop {
        match call(&connected, "args") {
            Err(problem) => break problem,
            Ok(_) => assert!(begun.elapsed() < Duration::from_secs(10)),
        }
    };
    let said = problem.detail.unwrap_or_default();
    assert!(said.contains("notifications/cancelled"), "{said}");
}

#[test]
fn a_program_goes_with_all_it_started() {
    for ways in ["modern", "modern,stays"] {
        let first = connected(stand_in(ways, &[]));
        let port: u16 = call(&first, "child").unwrap().text.parse().unwrap();
        assert!(is_there(port), "{ways}");
        drop(first);
        assert!(goes(port), "{ways}: its child stayed");

        // At once, as when Kernova itself ends.
        let second = connected(stand_in(ways, &[]));
        let port: u16 = call(&second, "child").unwrap().text.parse().unwrap();
        let begun = Instant::now();
        second.connection.close(Duration::from_millis(300));
        assert!(begun.elapsed() < Duration::from_secs(3), "{ways}");
        assert!(goes(port), "{ways}: its child stayed");
    }
}

#[test]
fn letting_go_while_it_starts_ends_it_too() {
    let begun = Instant::now();
    let waiting = connect(Server::Program(stand_in("handshake,silent", &[])));
    std::thread::sleep(Duration::from_millis(300));
    drop(waiting);
    assert!(begun.elapsed() < Duration::from_secs(2));
}

#[test]
fn what_is_no_program_is_said_to_be_none() {
    for command in [
        "kernova-no-such-program",
        "",
        "./stand-in",
        "/no/such/program",
    ] {
        let program = Program {
            command: command.into(),
            ..Program::default()
        };
        let problem = connect(Server::Program(program)).done_blocking().err();
        let kind = problem.map(|problem| problem.kind);
        assert_eq!(kind, Some(ProblemKind::NoProgram), "{command}");
    }
}

/// Words a shell would take for orders, or lose.
const TRICKY: [&str; 14] = [
    "a&b",
    "c|d",
    "\"quoted\"",
    "100%",
    "%PATH%",
    "^",
    "!x!",
    "two words",
    "",
    "中文 字",
    "back\\",
    "(x) <y> > z",
    "a\"&echo b\"c",
    "$HOME `id` $(id) ; #",
];

#[test]
fn a_program_gets_its_words_as_they_are() {
    let answer = call(&connected(stand_in("modern", &TRICKY)), "args").unwrap();
    assert_eq!(answer.text, json!(TRICKY).to_string());
}

/// `npx` and its like are batch files on Windows, which pass on what they
/// are given to the program that does the work.
#[cfg(windows)]
#[test]
fn a_batch_file_passes_words_on_as_they_are() {
    let folder = std::env::temp_dir().join(format!("kernova connect {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let batch = "@ECHO OFF\r\nSETLOCAL\r\n\"%STAND_IN%\" %*\r\n";
    std::fs::write(folder.join("tool.cmd"), batch).unwrap();
    let mut program = stand_in("modern", &TRICKY);
    let itself = std::mem::take(&mut program.command);
    program.env.push(("STAND_IN".into(), itself));
    // Named without its ending, as people do.
    program.command = folder.join("tool").to_str().unwrap().to_owned();
    let connected = connected(program);
    let answer = call(&connected, "args").unwrap();
    assert_eq!(answer.text, json!(TRICKY).to_string());
    // The one that does the work goes with it.
    let port: u16 = call(&connected, "child").unwrap().text.parse().unwrap();
    drop(connected);
    assert!(goes(port));
    std::fs::remove_dir_all(&folder).unwrap();

    // What cannot be passed on as it is starts nothing.
    let mut program = stand_in("modern", &["two\r\nlines"]);
    program.command = r"C:\Windows\System32\kernova.cmd".into();
    assert!(connect(Server::Program(program)).done_blocking().is_err());
}

/// Where there is a real one, as on the machines that check Kernova.
#[test]
fn npx_starts() {
    let program = Program {
        command: "npx".into(),
        args: vec!["--version".into()],
        ..Program::default()
    };
    let problem = connect(Server::Program(program)).done_blocking().err();
    let kind = problem.expect("it is no server").kind;
    let has_to_be = cfg!(windows) && std::env::var_os("CI").is_some();
    if has_to_be || kind != ProblemKind::NoProgram {
        assert_eq!(kind, ProblemKind::Ended);
    }
}
