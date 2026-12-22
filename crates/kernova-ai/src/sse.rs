//! Server-sent events, as every one of the services streams its answer.

use std::io::{self, BufRead, BufReader, Read};

/// The longest line taken. A whole tool call can come in one, but not much
/// more than this.
const MAX_LINE: u64 = 16 * 1024 * 1024;

/// One event: its name, empty when the server gave none, and its data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Event {
    pub(crate) name: String,
    pub(crate) data: String,
}

/// Reads events from a stream as they come.
pub(crate) struct Events<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
}

impl<R: Read> Events<R> {
    pub(crate) fn new(reader: R) -> Self {
        Events {
            reader: BufReader::new(reader),
            line: Vec::new(),
        }
    }

    /// The next event with data, or `None` once the stream has ended. An
    /// event the stream ended in the middle of is left out, as the format
    /// asks.
    pub(crate) fn next(&mut self) -> io::Result<Option<Event>> {
        let mut event = Event::default();
        let mut has_data = false;
        loop {
            self.line.clear();
            let read = (&mut self.reader)
                .take(MAX_LINE)
                .read_until(b'\n', &mut self.line)?;
            if read == 0 {
                return Ok(None);
            }
            if read as u64 == MAX_LINE && !self.line.ends_with(b"\n") {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a line too long",
                ));
            }
            while matches!(self.line.last(), Some(b'\n' | b'\r')) {
                self.line.pop();
            }
            if self.line.is_empty() {
                if has_data {
                    return Ok(Some(event));
                }
                event = Event::default();
                continue;
            }
            let line = String::from_utf8_lossy(&self.line);
            let line = line.strip_prefix('\u{feff}').unwrap_or(&line);
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => event.name = value.to_owned(),
                "data" => {
                    if has_data {
                        event.data.push('\n');
                    }
                    event.data.push_str(value);
                    has_data = true;
                }
                // A comment (an empty field), which keeps the connection
                // alive, or `id` and `retry`, which only matter to a client
                // that connects again.
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Vec<(String, String)> {
        let mut events = Events::new(text.as_bytes());
        let mut all = Vec::new();
        while let Some(event) = events.next().unwrap() {
            all.push((event.name, event.data));
        }
        all
    }

    fn pair(name: &str, data: &str) -> (String, String) {
        (name.to_owned(), data.to_owned())
    }

    #[test]
    fn events_come_with_their_names() {
        assert_eq!(
            events("event: a\ndata: {\"x\":1}\n\ndata: two\n\n"),
            [pair("a", "{\"x\":1}"), pair("", "two")]
        );
    }

    #[test]
    fn line_ends_comments_and_split_data_are_read() {
        assert_eq!(
            events("\u{feff}: keep-alive\r\n\r\nevent:b\r\ndata:one\r\ndata: 二\r\nid: 3\r\n\r\n"),
            [pair("b", "one\n二")]
        );
    }

    #[test]
    fn an_event_cut_off_is_left_out() {
        assert_eq!(events("data: whole\n\ndata: half"), [pair("", "whole")]);
    }

    /// Gives one byte at a time, as a slow network may.
    struct Slowly<'a>(&'a [u8]);

    impl Read for Slowly<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some((&first, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            buffer[0] = first;
            self.0 = rest;
            Ok(1)
        }
    }

    #[test]
    fn characters_split_across_reads_stay_whole() {
        let mut events = Events::new(Slowly("data: 中文字\n\n".as_bytes()));
        assert_eq!(events.next().unwrap().unwrap().data, "中文字");
    }
}
