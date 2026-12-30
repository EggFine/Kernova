//! Source editing. The source is authoritative, including constructs the
//! paginated document format cannot represent. All ranges are UTF-8 bytes.
use crate::{front_matter, import};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::{collections::HashMap, ops::Range, sync::Arc};

/// The editor uses LF. Remember the convention of each original line so
/// that saving an untouched, even mixed-ending, file is byte-exact.
#[derive(Clone, Debug)]
pub struct Source {
    pub text: Arc<str>,
    pub bom: bool,
    endings: Arc<[Ending]>,
    usual: Ending,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ending {
    Lf,
    CrLf,
    Cr,
}

impl Source {
    pub fn new(value: &str) -> Self {
        let body = value.strip_prefix('\u{feff}').unwrap_or(value);
        let bom = body.len() != value.len();
        // A uniform file only needs its convention, not one entry per
        // line. LF already has the editor's representation.
        if !body.contains('\r') {
            return Self {
                text: body.into(),
                bom,
                endings: Arc::default(),
                usual: Ending::Lf,
            };
        }
        let mut lines = Vec::new();
        let mut text = String::with_capacity(body.len());
        let mut rest = body;
        while let Some(at) = rest.find(['\r', '\n']) {
            text.push_str(&rest[..at]);
            text.push('\n');
            rest = &rest[at..];
            let (ending, len) = if rest.starts_with("\r\n") {
                (Ending::CrLf, 2)
            } else if rest.starts_with('\r') {
                (Ending::Cr, 1)
            } else {
                (Ending::Lf, 1)
            };
            lines.push(ending);
            rest = &rest[len..];
        }
        text.push_str(rest);
        let usual = lines[0];
        let endings = if lines.iter().all(|e| *e == usual) {
            Arc::default()
        } else {
            lines.into()
        };
        Self {
            text: text.into(),
            bom,
            endings,
            usual,
        }
    }

    pub fn line_ending(&self) -> &'static str {
        match self.usual {
            Ending::Lf => "LF",
            Ending::CrLf => "CRLF",
            Ending::Cr => "CR",
        }
    }

    /// Reuse the editor's flattened buffer when it already has disk form.
    pub fn encode_owned(&self, text: String) -> String {
        if !self.bom && self.endings.is_empty() && self.usual == Ending::Lf {
            text
        } else {
            self.encode(&text)
        }
    }

    pub fn encode(&self, text: &str) -> String {
        if self.endings.is_empty() {
            let mut out = match self.usual {
                Ending::Lf => text.to_owned(),
                Ending::CrLf => text.replace('\n', "\r\n"),
                Ending::Cr => text.replace('\n', "\r"),
            };
            if self.bom {
                out.insert(0, '\u{feff}');
            }
            return out;
        }
        let mut out = String::with_capacity(text.len());
        if self.bom {
            out.push('\u{feff}');
        }
        let n = text.bytes().filter(|b| *b == b'\n').count();
        let old = self.endings.len();
        // When adding or removing lines, realign the unchanged suffix.
        let suffix = if n == old {
            0
        } else {
            self.text
                .rsplit('\n')
                .zip(text.rsplit('\n'))
                .take_while(|(a, b)| a == b)
                .count()
                .saturating_sub(1)
        };
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                let ending = if i > n - suffix {
                    self.endings[old - (n - i) - 1]
                } else if i <= old - suffix {
                    self.endings[i - 1]
                } else {
                    self.usual
                };
                out.push_str(match ending {
                    Ending::CrLf => "\r\n",
                    Ending::Lf => "\n",
                    Ending::Cr => "\r",
                });
            }
            out.push_str(line);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub title: String,
    pub anchor: String,
    pub depth: u8,
    pub offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Heading,
    Code,
    Strong,
    Emphasis,
    Strike,
    Link,
    Task,
    Quote,
    Metadata,
}

/// One parse feeds the outline, source highlighting and status line.
/// Ignore headings and task markers inside code or front matter.
#[derive(Debug, Default)]
pub struct Index {
    pub body: usize,
    pub headings: Vec<Heading>,
    pub spans: Vec<(Range<usize>, Ink)>,
    pub tasks: usize,
    pub checked: usize,
    pub characters: usize,
    pub lines: usize,
    pub images: Vec<String>,
}

/// Byte offset of the body without building the outline and syntax index.
pub fn body_start(text: &str) -> usize {
    text.len() - front_matter::split(text).1.len()
}

impl Index {
    /// A marker here is an example or metadata, not a list to continue.
    pub fn literal_at(&self, offset: usize) -> bool {
        self.spans
            .iter()
            .any(|(range, ink)| matches!(ink, Ink::Code | Ink::Metadata) && range.contains(&offset))
    }

    /// A keypress can arrive before the background index catches up.
    /// Consult the same parser, without building headings, anchors,
    /// statistics or highlights just to decide whether to continue a list.
    pub fn source_literal_at(text: &str, offset: usize) -> bool {
        let (_, body) = front_matter::split(text);
        let Some(at) = offset.checked_sub(text.len() - body.len()) else {
            return true;
        };
        Parser::new_ext(body, import::options())
            .into_offset_iter()
            .filter(|(event, _)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))))
            .take_while(|(_, range)| range.start <= at)
            .any(|(_, range)| range.contains(&at))
    }

    pub fn parse(text: &str) -> Self {
        let (_, body) = front_matter::split(text);
        let skip = text.len() - body.len();
        let mut index = Self {
            body: skip,
            characters: text.chars().count(),
            lines: 1 + text.bytes().filter(|b| *b == b'\n').count(),
            ..Default::default()
        };
        if skip != 0 {
            index.spans.push((0..skip, Ink::Metadata));
        }
        let mut active = None;
        // Each allocated anchor is also a possible base for later duplicates.
        let mut anchors = HashMap::<String, usize>::new();
        for (event, range) in Parser::new_ext(body, import::options()).into_offset_iter() {
            let range = range.start + skip..range.end + skip;
            let ink = match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    active = Some(Heading {
                        depth: level as u8,
                        title: String::new(),
                        offset: range.start,
                        anchor: String::new(),
                    });
                    Ink::Heading
                }
                Event::End(TagEnd::Heading(_)) => {
                    if let Some(mut h) = active.take() {
                        let slug = h
                            .title
                            .trim()
                            .to_lowercase()
                            .chars()
                            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
                            .map(|c| if c == ' ' { '-' } else { c })
                            .collect::<String>();
                        h.anchor = if let Some(&last) = anchors.get(&slug) {
                            let mut n = last;
                            loop {
                                n += 1;
                                let candidate = format!("{slug}-{n}");
                                if !anchors.contains_key(&candidate) {
                                    anchors.insert(slug, n);
                                    break candidate;
                                }
                            }
                        } else {
                            slug
                        };
                        anchors.insert(h.anchor.clone(), 0);
                        index.headings.push(h);
                    }
                    continue;
                }
                Event::Text(s) => {
                    if let Some(h) = &mut active {
                        h.title.push_str(&s);
                    }
                    continue;
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some(h) = &mut active {
                        h.title.push(' ');
                    }
                    continue;
                }
                Event::Code(s) => {
                    if let Some(h) = &mut active {
                        h.title.push_str(&s);
                    }
                    Ink::Code
                }
                Event::Start(Tag::CodeBlock(_)) => Ink::Code,
                Event::Start(Tag::BlockQuote(_)) => Ink::Quote,
                Event::Start(Tag::Image { dest_url, .. }) => {
                    index.images.push(dest_url.into_string());
                    Ink::Link
                }
                Event::Start(Tag::Link { .. }) | Event::FootnoteReference(_) => Ink::Link,
                Event::Start(Tag::Strong) => Ink::Strong,
                Event::Start(Tag::Emphasis) => Ink::Emphasis,
                Event::Start(Tag::Strikethrough) => Ink::Strike,
                Event::TaskListMarker(done) => {
                    index.tasks += 1;
                    index.checked += usize::from(done);
                    Ink::Task
                }
                _ => continue,
            };
            index.spans.push((range, ink));
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_preserves_source_including_a_bom_and_mixed_newlines() {
        for raw in [
            "",
            "\u{feff}",
            "## 标题\r\n\r\n```js\r\n// ok\r\n```",
            "a\nb\rc\r\n",
            "a\r\nb\r\n",
        ] {
            let file = Source::new(raw);
            assert!(!file.text.contains('\r'));
            assert_eq!(file.encode(&file.text), raw);
        }
        let file = Source::new("\u{feff}一\r\n二\n三\r\n");
        assert_eq!(
            file.encode("一\n甲\n二\n三\n"),
            "\u{feff}一\r\n甲\r\n二\n三\r\n"
        );
        assert_eq!(file.encode("二\n三\n"), "\u{feff}二\n三\r\n");
    }

    #[test]
    fn uniform_endings_apply_to_new_lines_with_or_without_bom() {
        for bom in ["", "\u{feff}"] {
            for ending in ["\n", "\r\n", "\r"] {
                let source = Source::new(&format!("{bom}一{ending}二{ending}"));
                assert_eq!(&*source.text, "一\n二\n");
                for edit in ["", "一", "新\n\n行\n", "\n一\n二\n三"] {
                    let expected = format!("{bom}{}", edit.replace('\n', ending));
                    assert_eq!(source.encode_owned(edit.to_owned()), expected);
                    assert_eq!(source.encode(edit), expected);
                }
            }
        }
    }

    #[test]
    fn pending_index_agrees_with_highlights_at_every_offset() {
        for text in [
            "---\n- 例子\n...\n\n- [x] 文本\n\n`- code`\n",
            "> ~~~rust\n> - 示例\n> ~~~\n\n    - 缩进\n\n- 结束",
            "# 标题 `code`\n\n[`链接`](url)\n\n```\n- unfinished",
            "---\n\n> `a` and `b`\n\n- `hello`\n\n  `c`",
        ] {
            let index = Index::parse(text);
            for at in 0..=text.len() {
                assert_eq!(
                    Index::source_literal_at(text, at),
                    index.literal_at(at),
                    "{text} at {at}"
                );
            }
        }
    }

    #[test]
    fn explicit_numbered_anchors_and_generated_ones_share_the_namespace() {
        let index = Index::parse("# A\n# A-1\n# A\n# A\n# A-2\n# A-1\n# A-1-1");
        let anchors: Vec<_> = index.headings.iter().map(|h| h.anchor.as_str()).collect();
        assert_eq!(
            anchors,
            ["a", "a-1", "a-2", "a-3", "a-2-1", "a-1-1", "a-1-1-1"]
        );
    }

    #[test]
    fn markdown_locations_and_anchors_follow_the_parser() {
        let text = "---\ntitle: test\n# no\n---\n\n# **Hello** 世界!\n\n## Hello 世界\n\n标题 `1`\n======\n\n~~~\n# example\n- [x] no\n~~~\n\n- [X] a\n- [ ] b\n\n![猫](a.png)";
        let index = Index::parse(text);
        assert_eq!((index.tasks, index.checked), (2, 1));
        assert_eq!(index.images, ["a.png"]);
        assert_eq!(
            index
                .headings
                .iter()
                .map(|h| (h.anchor.as_str(), h.depth))
                .collect::<Vec<_>>(),
            [("hello-世界", 1), ("hello-世界-1", 2), ("标题-1", 1)]
        );
        assert!(text[index.headings[2].offset..].starts_with("标题"));
        assert!(
            index
                .spans
                .iter()
                .all(|(r, _)| text.get(r.clone()).is_some())
        );
    }
}
