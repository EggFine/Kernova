//! Talking to a program over its input and output, a message a line.
//!
//! Three threads serve one program: one writes to it, one reads what it
//! answers and one keeps the last of what it says about itself.

use crate::problem::{Problem, ProblemKind};
use crate::program::{Program, Running};
use crate::protocol::{self, Message, Outcome};
use kernova_ai::Key;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// The longest line taken from a program.
const MAX_LINE: u64 = 32 * 1024 * 1024;
/// How much of what it says about itself is kept, in bytes.
const MAX_SAID: usize = 4000;
/// How long a program has to go once its input is closed.
const PATIENCE: Duration = Duration::from_secs(2);

/// The outcome of a request, with its number.
pub(crate) type Heard = (u64, Outcome);

enum Write {
    Line(Vec<u8>),
    Close,
}

/// Who waits for which outcome; `None` once the program is gone.
type Waiting = Option<HashMap<u64, Sender<Heard>>>;

#[derive(Default)]
struct Shared {
    waiting: Mutex<Waiting>,
    /// The end of what it wrote to its error output.
    said: Mutex<Vec<u8>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A program that runs and is talked to.
pub(crate) struct Pipe {
    shared: Arc<Shared>,
    write: Sender<Write>,
    running: Mutex<Option<Running>>,
    keys: Vec<Key>,
}

impl Pipe {
    pub(crate) fn start(program: &Program) -> Result<Self, Problem> {
        let mut running = program.start()?;
        let shared = Arc::new(Shared::default());
        *locked(&shared.waiting) = Some(HashMap::new());
        let (write, to_write) = channel();
        let child = &mut running.child;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(input), Some(output), Some(errors)) = pipes else {
            return Err(ProblemKind::NotStarted.into());
        };
        let started = spawn("in", move || write_all(input, &to_write))
            .and_then(|()| {
                let (shared, write) = (shared.clone(), write.clone());
                spawn("out", move || read_all(output, &shared, &write))
            })
            .and_then(|()| {
                let shared = shared.clone();
                spawn("errors", move || keep_end(errors, &shared.said))
            });
        let pipe = Pipe {
            shared,
            write,
            running: Mutex::new(Some(running)),
            keys: program.keys.iter().map(|(_, key)| key.clone()).collect(),
        };
        started.map(|()| pipe)
    }

    pub(crate) fn keys(&self) -> &[Key] {
        &self.keys
    }

    /// Sends a request. Its outcome goes to `tell`, which is let go of when
    /// the program ends without one.
    pub(crate) fn ask(
        &self,
        id: u64,
        request: &Value,
        tell: &Sender<Heard>,
    ) -> Result<(), Problem> {
        match &mut *locked(&self.shared.waiting) {
            Some(waiting) => waiting.insert(id, tell.clone()),
            None => return Err(self.ended()),
        };
        self.send(request);
        Ok(())
    }

    /// Sends something that has no answer.
    pub(crate) fn send(&self, message: &Value) {
        let _ = self.write.send(Write::Line(line(message)));
    }

    /// No longer waits for a request, and tells the program.
    pub(crate) fn forget(&self, id: u64) {
        let waited = locked(&self.shared.waiting)
            .as_mut()
            .and_then(|waiting| waiting.remove(&id));
        if waited.is_some() {
            self.send(&protocol::cancelled(id));
        }
    }

    /// Why it does not answer any more, in its own last words.
    pub(crate) fn ended(&self) -> Problem {
        // They may still be on their way.
        thread::sleep(Duration::from_millis(50));
        let said = String::from_utf8_lossy(&locked(&self.shared.said)).into_owned();
        Problem::from(ProblemKind::Ended).saying(&said, &self.keys)
    }

    /// Ends the program and all it started, and waits until it has.
    pub(crate) fn close(&self, patience: Duration) {
        let _ = self.write.send(Write::Close);
        if let Some(mut running) = locked(&self.running).take() {
            running.end(patience);
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.write.send(Write::Close);
        if let Some(mut running) = locked(&self.running).take() {
            // Without keeping anybody waiting. Where there is no thread to
            // be had, it ends at once as it is let go of.
            let _ = thread::Builder::new()
                .name("kernova-connect-end".into())
                .spawn(move || running.end(PATIENCE));
        }
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<(), Problem> {
    let thread = thread::Builder::new().name(format!("kernova-connect-{name}"));
    let started = thread.spawn(run);
    started.map_or(Err(ProblemKind::NotStarted.into()), |_| Ok(()))
}

fn line(message: &Value) -> Vec<u8> {
    // JSON has its line breaks written out.
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    line
}

fn write_all(mut input: impl std::io::Write, to_write: &Receiver<Write>) {
    while let Ok(Write::Line(line)) = to_write.recv() {
        if input.write_all(&line).and_then(|()| input.flush()).is_err() {
            return;
        }
    }
}

fn read_all(output: impl Read, shared: &Shared, write: &Sender<Write>) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut output).take(MAX_LINE).read_until(b'\n', &mut line);
        let is_whole = line.len() < MAX_LINE as usize || line.ends_with(b"\n");
        if !matches!(read, Ok(1..)) || !is_whole {
            break;
        }
        // Some programs greet people there too, which is passed over.
        let Ok(sent) = serde_json::from_slice(&line) else {
            continue;
        };
        for message in protocol::messages(sent) {
            match message {
                Message::Outcome(id, outcome) => {
                    let waited = locked(&shared.waiting)
                        .as_mut()
                        .and_then(|waiting| waiting.remove(&id));
                    if let Some(tell) = waited {
                        let _ = tell.send((id, outcome));
                    }
                }
                Message::Asks { id, method } => {
                    let reply = protocol::reply_to(id, &method);
                    let _ = write.send(Write::Line(self::line(&reply)));
                }
                Message::Other => {}
            }
        }
    }
    // Whoever still waits hears that nothing comes.
    *locked(&shared.waiting) = None;
    let _ = write.send(Write::Close);
}

fn keep_end(mut errors: impl Read, said: &Mutex<Vec<u8>>) {
    let mut some = [0; 1024];
    while let Ok(read @ 1..) = errors.read(&mut some) {
        let mut said = locked(said);
        said.extend_from_slice(&some[..read]);
        let over = said.len().saturating_sub(MAX_SAID);
        said.drain(..over);
    }
}
