//! Inline Markdown for export: escaping, emphasis delimiters, code spans and
//! links.
//!
//! CommonMark decides whether `*` and `~` delimiters open or close emphasis
//! from the characters around them, so some formatting cannot be written as
//! it is. `**注意：**这是` is not bold, for example: the closing `**` follows
//! punctuation and precedes a letter. The exporter therefore
//!
//! 1. normalizes the text: whitespace at the ends of lines is dropped (the
//!    parser would drop it), and the ends of bold, italic and strikethrough
//!    spans move inwards past whitespace, and past punctuation where a
//!    delimiter could not stand (`**注意**：这是`);
//! 2. writes the Markdown and parses it again;
//! 3. if the result differs, tries again with `_` for italic, and with
//!    every ASCII punctuation character escaped;
//! 4. if all of those differ, starts from the text with its inline code and
//!    adds the other spans back one by one (then, for spans that cross
//!    others, piece by piece), keeping each only if the paragraph still
//!    parses back the same.
//!
//! The text itself always survives; formatting the parser cannot read back
//! is dropped, which in practice means spans that cross each other with no
//! room for delimiters between them. Since what is written is what reads
//! back, exporting the imported result gives the same Markdown again.

use crate::chars::{is_punctuation, is_word};
use crate::import::parse_paragraphs;
use kernova_document::{IMAGE_CHAR, PAGE_BREAK, Run, RunProps, StyleId};
use std::cmp::Reverse;
use std::collections::BTreeSet;

/// Formatting Markdown can express, per character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Attr {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    /// Index into [`Inline::links`].
    link: Option<usize>,
}

impl Attr {
    fn from_props(props: &RunProps, links: &mut Vec<String>) -> Self {
        let link = props.link.as_ref().map(|url| {
            // Link destinations cannot span lines.
            let url: String = url.chars().filter(|c| !c.is_control()).collect();
            match links.iter().position(|known| *known == url) {
                Some(index) => index,
                None => {
                    links.push(url);
                    links.len() - 1
                }
            }
        });
        Attr {
            bold: props.bold == Some(true),
            italic: props.italic == Some(true),
            strike: props.strikethrough == Some(true),
            code: props.style.as_ref() == Some(&StyleId::INLINE_CODE),
            link,
        }
    }

    fn get(&self, flag: Flag) -> bool {
        match flag {
            Flag::Bold => self.bold,
            Flag::Italic => self.italic,
            Flag::Strike => self.strike,
        }
    }

    fn set(&mut self, flag: Flag, value: bool) {
        match flag {
            Flag::Bold => self.bold = value,
            Flag::Italic => self.italic = value,
            Flag::Strike => self.strike = value,
        }
    }

    fn has(&self, mark: Mark) -> bool {
        match mark {
            Mark::Link(index) => self.link == Some(index),
            Mark::Bold => self.bold,
            Mark::Italic => self.italic,
            Mark::Strike => self.strike,
            Mark::Code => self.code,
        }
    }

    fn add(&mut self, mark: Mark) {
        match mark {
            Mark::Link(index) => self.link = Some(index),
            Mark::Bold => self.bold = true,
            Mark::Italic => self.italic = true,
            Mark::Strike => self.strike = true,
            Mark::Code => self.code = true,
        }
    }

    /// The delimited marks, outermost first when they start together.
    fn marks(&self) -> Vec<Mark> {
        let mut marks = Vec::new();
        if let Some(index) = self.link {
            marks.push(Mark::Link(index));
        }
        for (on, mark) in [
            (self.bold, Mark::Bold),
            (self.italic, Mark::Italic),
            (self.strike, Mark::Strike),
        ] {
            if on {
                marks.push(mark);
            }
        }
        marks
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    Bold,
    Italic,
    Strike,
}

const FLAGS: [Flag; 3] = [Flag::Bold, Flag::Italic, Flag::Strike];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Link(usize),
    Bold,
    Italic,
    Strike,
    Code,
}

impl Mark {
    fn rank(self) -> u8 {
        match self {
            Mark::Link(_) => 0,
            Mark::Bold => 1,
            Mark::Italic => 2,
            Mark::Strike => 3,
            Mark::Code => 4,
        }
    }

    fn delimiter(self) -> &'static str {
        match self {
            Mark::Bold => "**",
            Mark::Italic => "*",
            Mark::Strike => "~~",
            Mark::Link(_) | Mark::Code => "",
        }
    }
}

/// A stretch of characters with one mark.
#[derive(Clone, Copy, Debug)]
struct Span {
    mark: Mark,
    start: usize,
    end: usize,
}

/// Where inline content goes, which decides what must be escaped and how
/// the result is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Context {
    /// A paragraph or list item, whose lines are block starts.
    Paragraph,
    /// The text of an ATX heading, after `# `, on one line.
    Atx,
    /// The lines of a setext heading of this level.
    Setext(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Escaping {
    /// Escape what could be read as Markdown here.
    Smart,
    /// Escape every ASCII punctuation character.
    All,
}

/// How to write the Markdown, in the order the exporter tries them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Syntax {
    escaping: Escaping,
    /// Write italic as `_italic_`. `*` delimiters next to punctuation can
    /// pair with the `**` of bold text around them; `_` ones cannot, but
    /// they do not work inside words.
    underscore: bool,
}

const SYNTAXES: [Syntax; 4] = [
    Syntax {
        escaping: Escaping::Smart,
        underscore: false,
    },
    Syntax {
        escaping: Escaping::Smart,
        underscore: true,
    },
    Syntax {
        escaping: Escaping::All,
        underscore: false,
    },
    Syntax {
        escaping: Escaping::All,
        underscore: true,
    },
];

/// A paragraph's text with the formatting Markdown can express.
pub(crate) struct Inline {
    chars: Vec<char>,
    attrs: Vec<Attr>,
    links: Vec<String>,
}

impl Inline {
    /// Reads runs, normalized as described in the module docs. With
    /// `single_line`, line breaks become spaces.
    pub(crate) fn new(runs: &[Run], single_line: bool) -> Self {
        let mut inline = Inline {
            chars: Vec::new(),
            attrs: Vec::new(),
            links: Vec::new(),
        };
        for run in runs {
            let attr = Attr::from_props(&run.props, &mut inline.links);
            for c in run.text.chars() {
                // Markdown has no pages, so page breaks are dropped. Other
                // control characters have no meaning in run text and would
                // break the Markdown (a carriage return ends a line).
                if c == PAGE_BREAK || (c.is_control() && c != '\n' && c != '\t') {
                    continue;
                }
                // An image character stands in for its image until the
                // export writes it; one that shows no image means nothing.
                let image = c == IMAGE_CHAR;
                if image && run.props.image.is_none() {
                    continue;
                }
                let mut attr = attr;
                // Code spans cannot hold line breaks or images.
                attr.code &= c != '\n' && !image;
                inline.chars.push(c);
                inline.attrs.push(attr);
            }
        }
        inline.trim_lines();
        if single_line {
            for c in &mut inline.chars {
                if *c == '\n' {
                    *c = ' ';
                }
            }
        }
        inline.trim_spans();
        inline
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub(crate) fn has_line_break(&self) -> bool {
        self.chars.contains(&'\n')
    }

    /// Removes a leading task list checkbox (`☐ ` or `☑ `) and returns
    /// whether it was checked. The rest must not be empty: an item holding
    /// only `[ ]` is not a task list item.
    pub(crate) fn take_task_marker(&mut self) -> Option<bool> {
        let checked = match self.chars.as_slice() {
            [crate::import::UNCHECKED, ' ', _, ..] => false,
            [crate::import::CHECKED, ' ', _, ..] => true,
            _ => return None,
        };
        self.chars.drain(..2);
        self.attrs.drain(..2);
        self.trim_lines();
        self.trim_spans();
        Some(checked)
    }

    /// Drops spaces and tabs at the ends of lines and line breaks at the
    /// ends of the text. Markdown cannot express them: the parser strips
    /// them, and leading spaces would make an indented code block. Spaces
    /// in inline code stay; the code span keeps them.
    fn trim_lines(&mut self) {
        let n = self.chars.len();
        let is_blank = |i: usize| matches!(self.chars[i], ' ' | '\t') && !self.attrs[i].code;
        let mut keep = vec![true; n];
        let mut i = 0;
        while i < n {
            if !is_blank(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && is_blank(i) {
                i += 1;
            }
            let at_line_start = start == 0 || self.chars[start - 1] == '\n';
            let at_line_end = i == n || self.chars[i] == '\n';
            if at_line_start || at_line_end {
                keep[start..i].fill(false);
            }
        }
        self.retain(&keep);
        let leading = self.chars.iter().take_while(|&&c| c == '\n').count();
        let trailing = self.chars.iter().rev().take_while(|&&c| c == '\n').count();
        let mut keep = vec![true; self.chars.len()];
        let len = keep.len();
        keep[..leading].fill(false);
        keep[len.saturating_sub(trailing)..].fill(false);
        self.retain(&keep);
    }

    fn retain(&mut self, keep: &[bool]) {
        let mut flags = keep.iter();
        self.chars.retain(|_| *flags.next().unwrap_or(&true));
        let mut flags = keep.iter();
        self.attrs.retain(|_| *flags.next().unwrap_or(&true));
    }

    /// Shrinks bold, italic and strikethrough spans so that their delimiters
    /// can open and close, and keeps line breaks out of the ends of links.
    fn trim_spans(&mut self) {
        let n = self.chars.len();
        for flag in FLAGS {
            let mut i = 0;
            while i < n {
                if !self.attrs[i].get(flag) {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < n && self.attrs[i].get(flag) {
                    i += 1;
                }
                let (s, e) = self.flanking_range(start, i);
                for attr in &mut self.attrs[start..s] {
                    attr.set(flag, false);
                }
                for attr in &mut self.attrs[e..i] {
                    attr.set(flag, false);
                }
            }
        }
        let mut i = 0;
        while i < n {
            let Some(link) = self.attrs[i].link else {
                i += 1;
                continue;
            };
            let start = i;
            while i < n && self.attrs[i].link == Some(link) {
                i += 1;
            }
            let (mut s, mut e) = (start, i);
            while s < e && self.chars[s] == '\n' {
                s += 1;
            }
            while e > s && self.chars[e - 1] == '\n' {
                e -= 1;
            }
            for k in (start..s).chain(e..i) {
                self.attrs[k].link = None;
            }
        }
    }

    /// The part of the span `start..end` whose delimiters can stand: not
    /// next to whitespace inside, and not between a letter outside and
    /// punctuation inside.
    fn flanking_range(&self, start: usize, end: usize) -> (usize, usize) {
        let n = self.chars.len();
        let (mut s, mut e) = (start, end);
        loop {
            let before = (s, e);
            while s < e && self.chars[s].is_whitespace() {
                s += 1;
            }
            while e > s && self.chars[e - 1].is_whitespace() {
                e -= 1;
            }
            if s < e && s > 0 && self.punctuation_like(s) && self.word_outside(s - 1, s) {
                while s < e && self.punctuation_like(s) {
                    s += 1;
                }
            }
            if s < e && e < n && self.punctuation_like(e - 1) && self.word_outside(e, e - 1) {
                while e > s && self.punctuation_like(e - 1) {
                    e -= 1;
                }
            }
            if (s, e) == before {
                return (s, e);
            }
        }
    }

    /// Whether the delimiter next to character `i` would see punctuation:
    /// a punctuation character, or the backtick of a code span.
    fn punctuation_like(&self, i: usize) -> bool {
        self.attrs[i].code || is_punctuation(self.chars[i])
    }

    /// Whether character `outside`, next to `inside`, reads as a letter to
    /// the delimiter between them (no backtick or bracket in between).
    fn word_outside(&self, outside: usize, inside: usize) -> bool {
        let (o, i) = (self.attrs[outside], self.attrs[inside]);
        !o.code && o.link == i.link && is_word(self.chars[outside])
    }

    /// The spans of each mark, in the order the fallback adds them back:
    /// code and links first, as they are hard to misread, then emphasis.
    fn spans(&self) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut collect = |mark_of: &dyn Fn(&Attr) -> Option<Mark>| {
            let mut i = 0;
            while i < self.attrs.len() {
                let Some(mark) = mark_of(&self.attrs[i]) else {
                    i += 1;
                    continue;
                };
                let start = i;
                while i < self.attrs.len() && mark_of(&self.attrs[i]) == Some(mark) {
                    i += 1;
                }
                spans.push(Span {
                    mark,
                    start,
                    end: i,
                });
            }
        };
        collect(&|a| a.code.then_some(Mark::Code));
        collect(&|a| a.link.map(Mark::Link));
        collect(&|a| a.bold.then_some(Mark::Bold));
        collect(&|a| a.italic.then_some(Mark::Italic));
        collect(&|a| a.strike.then_some(Mark::Strike));
        spans
    }

    fn attrs_with(&self, spans: &[Span]) -> Vec<Attr> {
        let mut attrs = vec![Attr::default(); self.chars.len()];
        for span in spans {
            for attr in &mut attrs[span.start..span.end] {
                attr.add(span.mark);
            }
        }
        attrs
    }

    /// The Markdown for this text, with `"\\\n"` at line breaks.
    pub(crate) fn render(&self, context: Context) -> String {
        if self.is_empty() {
            return String::new();
        }
        for syntax in SYNTAXES {
            let markdown = self.write(&self.attrs, context, syntax);
            if self.reads_back(&self.attrs, &markdown, context) {
                return markdown;
            }
        }
        // Keep what the best syntax can keep, by the number of formatted
        // characters, and write that with the first syntax that reads back,
        // as exporting the result again would.
        let score = |spans: &[Span]| {
            spans
                .iter()
                .map(|span| span.end - span.start)
                .sum::<usize>()
        };
        let mut best: Option<Vec<Span>> = None;
        for syntaxes in [&SYNTAXES[..2], &SYNTAXES[2..]] {
            for &syntax in syntaxes {
                if let Some(kept) = self.simplify(context, syntax)
                    && best.as_ref().is_none_or(|best| score(&kept) > score(best))
                {
                    best = Some(kept);
                }
            }
            if let Some(kept) = &best {
                let attrs = self.attrs_with(kept);
                for syntax in SYNTAXES {
                    let markdown = self.write(&attrs, context, syntax);
                    if self.reads_back(&attrs, &markdown, context) {
                        return markdown;
                    }
                }
            }
        }
        // Not reached in practice. Plain text always reads back once the
        // whitespace that inline code kept at line ends is trimmed.
        if self.attrs.iter().all(|attr| *attr == Attr::default()) {
            return self.write(&self.attrs, context, SYNTAXES[2]);
        }
        let text: String = self.chars.iter().collect();
        Inline::new(&[Run::new(text)], false).render(context)
    }

    /// The largest set of spans found that reads back: all inline code,
    /// then the other spans one by one, links first. Spans that fail are
    /// retried once the others are in, and then in pieces. `None` if no set
    /// reads back.
    fn simplify(&self, context: Context, syntax: Syntax) -> Option<Vec<Span>> {
        let works = |spans: &[Span]| {
            let attrs = self.attrs_with(spans);
            self.reads_back(&attrs, &self.write(&attrs, context, syntax), context)
        };
        let spans = self.spans();
        let boundaries: BTreeSet<usize> = spans
            .iter()
            .flat_map(|span| [span.start, span.end])
            .collect();
        // Plain text can fail to read back where inline code keeps
        // whitespace at the ends of lines, so all code goes in first.
        let (code, mut remaining): (Vec<Span>, Vec<Span>) =
            spans.into_iter().partition(|span| span.mark == Mark::Code);
        let mut kept = Vec::new();
        let mut found = works(&code);
        if found {
            kept = code;
        } else {
            found = works(&kept);
            remaining.splice(0..0, code);
        }
        loop {
            let before = remaining.len();
            remaining.retain(|&span| {
                kept.push(span);
                if works(&kept) {
                    found = true;
                    false
                } else {
                    kept.pop();
                    true
                }
            });
            if remaining.len() == before {
                break;
            }
        }
        // A span that crosses another may still work in the pieces between
        // the other spans' ends.
        for span in remaining {
            let mut start = span.start;
            for end in boundaries
                .range(span.start + 1..span.end)
                .copied()
                .chain([span.end])
            {
                let (s, e) = match span.mark {
                    Mark::Bold | Mark::Italic | Mark::Strike => self.flanking_range(start, end),
                    Mark::Link(_) | Mark::Code => (start, end),
                };
                start = end;
                if s == e || (s, e) == (span.start, span.end) {
                    continue;
                }
                kept.push(Span {
                    mark: span.mark,
                    start: s,
                    end: e,
                });
                if works(&kept) {
                    found = true;
                } else {
                    kept.pop();
                }
            }
        }
        found.then_some(kept)
    }

    /// Whether `markdown` parses back to this text with `attrs`.
    fn reads_back(&self, attrs: &[Attr], markdown: &str, context: Context) -> bool {
        let (source, style) = match context {
            Context::Paragraph => (markdown.to_owned(), StyleId::NORMAL),
            Context::Atx => (format!("# {markdown}"), StyleId::heading(1)),
            Context::Setext(level) => {
                let underline = if level == 1 { "===" } else { "---" };
                (format!("{markdown}\n{underline}"), StyleId::heading(level))
            }
        };
        let paragraphs = parse_paragraphs(&source);
        let [paragraph] = paragraphs.as_slice() else {
            return false;
        };
        if paragraph.style != style || paragraph.list.is_some() {
            return false;
        }
        let mut expected = self.chars.iter().zip(attrs);
        for run in &paragraph.runs {
            let props = &run.props;
            for c in run.text.chars() {
                let Some((&want, attr)) = expected.next() else {
                    return false;
                };
                let same = want == c
                    && attr.bold == (props.bold == Some(true))
                    && attr.italic == (props.italic == Some(true))
                    && attr.strike == (props.strikethrough == Some(true))
                    && attr.code == (props.style.as_ref() == Some(&StyleId::INLINE_CODE))
                    && attr.link.map(|i| self.links[i].as_str()) == props.link.as_deref();
                if !same {
                    return false;
                }
            }
        }
        expected.next().is_none()
    }

    fn write(&self, attrs: &[Attr], context: Context, syntax: Syntax) -> String {
        let mut writer = Writer {
            out: String::new(),
            line_start: context != Context::Atx,
            escaping: syntax.escaping,
            underscore: syntax.underscore,
            // A table needs a second line, so one-line text can keep its pipes.
            escape_pipes: self.has_line_break(),
        };
        let mut open: Vec<Mark> = Vec::new();
        let mut i = 0;
        while i < self.chars.len() {
            let attr = attrs[i];
            let mut end = i + 1;
            if self.chars[i] != '\n' {
                while end < self.chars.len() && attrs[end] == attr && self.chars[end] != '\n' {
                    end += 1;
                }
            }
            if let Some(first_closed) = open.iter().position(|&mark| !attr.has(mark)) {
                while open.len() > first_closed {
                    if let Some(mark) = open.pop() {
                        writer.close(mark, &self.links);
                    }
                }
            }
            let mut opening: Vec<Mark> = attr
                .marks()
                .into_iter()
                .filter(|m| !open.contains(m))
                .collect();
            // Marks that last longer go outside; links outside emphasis
            // that ends with them.
            opening.sort_by_key(|&mark| (Reverse(self.extent(attrs, i, mark)), mark.rank()));
            let segment = &self.chars[i..end];
            if let [Mark::Link(index)] = opening.as_slice()
                && syntax.escaping == Escaping::Smart
                && attr
                    == (Attr {
                        link: Some(*index),
                        ..Attr::default()
                    })
                && self.extent(attrs, i, Mark::Link(*index)) == segment.len()
                && writer.autolink(segment, &self.links[*index])
            {
                i = end;
                continue;
            }
            for mark in opening {
                writer.open(mark);
                open.push(mark);
            }
            if segment == ['\n'] {
                writer.out.push_str("\\\n");
                writer.line_start = true;
            } else if attr.code {
                writer.code(segment);
            } else {
                writer.text(segment);
            }
            i = end;
        }
        while let Some(mark) = open.pop() {
            writer.close(mark, &self.links);
        }
        if context == Context::Atx {
            protect_closing_hashes(&mut writer.out);
        }
        writer.out
    }

    /// How many characters from `start` on have `mark`.
    fn extent(&self, attrs: &[Attr], start: usize, mark: Mark) -> usize {
        attrs[start..]
            .iter()
            .take_while(|attr| attr.has(mark))
            .count()
    }
}

struct Writer {
    out: String,
    /// Nothing has been written on the current line yet.
    line_start: bool,
    escaping: Escaping,
    underscore: bool,
    escape_pipes: bool,
}

impl Writer {
    fn open(&mut self, mark: Mark) {
        if let Mark::Link(_) = mark {
            // `![` would start an image.
            if self.out.ends_with('!') {
                self.out.pop();
                self.out.push_str("\\!");
            }
            self.out.push('[');
        } else {
            self.out.push_str(self.delimiter(mark));
        }
        self.line_start = false;
    }

    fn delimiter(&self, mark: Mark) -> &'static str {
        match mark {
            Mark::Italic if self.underscore => "_",
            mark => mark.delimiter(),
        }
    }

    fn close(&mut self, mark: Mark, links: &[String]) {
        if let Mark::Link(index) = mark {
            self.out.push_str("](");
            write_destination(&links[index], &mut self.out);
            self.out.push(')');
        } else {
            self.out.push_str(self.delimiter(mark));
        }
        self.line_start = false;
    }

    /// Writes `<url>` if the link's text is its URL and that form reads
    /// back.
    fn autolink(&mut self, text: &[char], url: &str) -> bool {
        if !text.iter().copied().eq(url.chars()) || !is_autolink(url) {
            return false;
        }
        self.out.push('<');
        self.out.push_str(url);
        self.out.push('>');
        self.line_start = false;
        true
    }

    fn code(&mut self, content: &[char]) {
        // The fence is the shortest backtick run that does not occur inside.
        let mut runs = Vec::new();
        let mut run = 0;
        for &c in content.iter().chain([' '].iter()) {
            if c == '`' {
                run += 1;
            } else if run > 0 {
                runs.push(run);
                run = 0;
            }
        }
        let fence = "`".repeat((1..).find(|n| !runs.contains(n)).unwrap_or(1));
        // The parser strips one space from each end when both have one, and
        // a backtick at an end would join the fence.
        let all_spaces = content.iter().all(|&c| c == ' ');
        let pad = matches!(content.first(), Some('`'))
            || matches!(content.last(), Some('`'))
            || (!all_spaces && content.first() == Some(&' ') && content.last() == Some(&' '));
        self.out.push_str(&fence);
        if pad {
            self.out.push(' ');
        }
        self.out.extend(content);
        if pad {
            self.out.push(' ');
        }
        self.out.push_str(&fence);
        self.line_start = false;
    }

    fn text(&mut self, text: &[char]) {
        let line_start = if self.line_start && self.escaping == Escaping::Smart {
            line_start_escape(text)
        } else {
            None
        };
        for (i, &c) in text.iter().enumerate() {
            let escape = match self.escaping {
                Escaping::All => c.is_ascii_punctuation(),
                Escaping::Smart => line_start == Some(i) || self.smart_escape(text, i),
            };
            if escape {
                self.out.push('\\');
            }
            self.out.push(c);
        }
        self.line_start = false;
    }

    fn smart_escape(&self, text: &[char], i: usize) -> bool {
        match text[i] {
            '\\' | '*' | '`' | '[' | ']' | '<' | '~' => true,
            '_' => !is_intraword_underscore(text, i),
            '&' => is_entity(&text[i..]),
            '|' => self.escape_pipes,
            // `[^` starts a footnote reference; a segment can follow `[`.
            '^' => i == 0,
            _ => false,
        }
    }
}

/// Which character, if any, must be escaped so that a line starting with
/// `text` is not a block start: an ATX heading, block quote, list item,
/// thematic break or setext underline.
fn line_start_escape(text: &[char]) -> Option<usize> {
    let ends_marker = |i: usize| matches!(text.get(i), None | Some(' ' | '\t'));
    match text.first()? {
        '#' => {
            let hashes = text.iter().take_while(|&&c| c == '#').count();
            (hashes <= 6 && ends_marker(hashes)).then_some(0)
        }
        '>' | '-' | '=' => Some(0),
        '+' => ends_marker(1).then_some(0),
        c if c.is_ascii_digit() => {
            let digits = text.iter().take_while(|c| c.is_ascii_digit()).count();
            matches!(text.get(digits), Some('.' | ')')).then_some(digits)
        }
        _ => None,
    }
}

/// An underscore between two letters cannot delimit emphasis.
fn is_intraword_underscore(text: &[char], i: usize) -> bool {
    let start = text[..i]
        .iter()
        .rposition(|&c| c != '_')
        .map_or(0, |p| p + 1);
    let end = text[i..]
        .iter()
        .position(|&c| c != '_')
        .map_or(text.len(), |p| p + i);
    start > 0 && end < text.len() && is_word(text[start - 1]) && is_word(text[end])
}

/// Whether `text` starts with something the parser reads as an entity or
/// numeric character reference, such as `&amp;` or `&#32;`.
fn is_entity(text: &[char]) -> bool {
    let body = &text[1..];
    let (digits, hex): (usize, bool) = match body {
        ['#', 'x' | 'X', ..] => (2, true),
        ['#', ..] => (1, false),
        _ => (0, false),
    };
    let valid = |c: &&char| match (digits, hex) {
        (0, _) => c.is_ascii_alphanumeric(),
        (_, true) => c.is_ascii_hexdigit(),
        (_, false) => c.is_ascii_digit(),
    };
    let name_len = body[digits..].iter().take_while(valid).count();
    name_len > 0 && body.get(digits + name_len) == Some(&';')
}

/// Escapes a trailing run of `#` that an ATX heading would read as its
/// closing sequence.
fn protect_closing_hashes(out: &mut String) {
    let trimmed = out.trim_end_matches('#');
    if trimmed.len() == out.len() || !(trimmed.is_empty() || trimmed.ends_with([' ', '\t'])) {
        return;
    }
    let at = trimmed.len();
    out.insert(at, '\\');
}

/// Writes a link destination that reads back as `url`.
fn write_destination(url: &str, out: &mut String) {
    let mut depth = 0i32;
    let mut balanced = true;
    for c in url.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                balanced &= depth >= 0;
            }
            _ => {}
        }
    }
    balanced &= depth == 0;
    let pointy = url.starts_with('<') || url.chars().any(|c| c == ' ' || c.is_control());
    let chars: Vec<char> = url.chars().collect();
    if pointy {
        out.push('<');
    }
    for (i, &c) in chars.iter().enumerate() {
        let escape = match c {
            '\\' => true,
            '<' | '>' => pointy,
            '(' | ')' => !pointy && !balanced,
            '&' => is_entity(&chars[i..]),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    if pointy {
        out.push('>');
    }
}

/// Whether `<url>` is an autolink to `url`: an absolute URI or an email
/// address, without characters that would need escaping.
fn is_autolink(url: &str) -> bool {
    if url
        .chars()
        .any(|c| c.is_control() || matches!(c, ' ' | '<' | '>' | '\\' | '&' | '*' | '_' | '`'))
    {
        return false;
    }
    if let Some((scheme, rest)) = url.split_once(':') {
        let mut chars = scheme.chars();
        let valid_scheme = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            && (2..=32).contains(&scheme.len());
        if valid_scheme && !rest.is_empty() {
            return true;
        }
    }
    let Some((local, domain)) = url.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%'+/=?^{|}~-".contains(c));
    let domain_ok = domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    });
    local_ok && domain_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(f: impl FnOnce(&mut RunProps)) -> RunProps {
        let mut props = RunProps::default();
        f(&mut props);
        props
    }

    fn bold() -> RunProps {
        props(|p| p.bold = Some(true))
    }

    fn italic() -> RunProps {
        props(|p| p.italic = Some(true))
    }

    fn strike() -> RunProps {
        props(|p| p.strikethrough = Some(true))
    }

    fn code() -> RunProps {
        props(|p| p.style = Some(StyleId::INLINE_CODE))
    }

    fn link(url: &str) -> RunProps {
        props(|p| {
            p.style = Some(StyleId::HYPERLINK);
            p.link = Some(url.into());
        })
    }

    fn md(runs: &[Run]) -> String {
        Inline::new(runs, false).render(Context::Paragraph)
    }

    fn plain(text: &str) -> String {
        md(&[Run::new(text)])
    }

    #[test]
    fn plain_text_is_left_alone() {
        assert_eq!(plain("Hello, world."), "Hello, world.");
        assert_eq!(
            plain("中文，没有转义。（括号）“引号”"),
            "中文，没有转义。（括号）“引号”"
        );
        assert_eq!(
            plain("snake_case_name and 中_文"),
            "snake_case_name and 中_文"
        );
        assert_eq!(
            plain("AT&T, a | b, 1 + 1 = 2, x > y"),
            "AT&T, a | b, 1 + 1 = 2, x > y"
        );
    }

    #[test]
    fn markdown_characters_are_escaped() {
        assert_eq!(
            plain(r"a*b*c _d_ `e` [f](g) <h> \i ~j~"),
            r"a\*b\*c \_d\_ \`e\` \[f\](g) \<h> \\i \~j\~"
        );
        assert_eq!(
            plain("&amp; &#32; &#x41; &copy;"),
            r"\&amp; \&#32; \&#x41; \&copy;"
        );
        assert_eq!(plain("[^1]"), r"\[^1\]");
    }

    #[test]
    fn block_starts_are_escaped_at_line_starts() {
        assert_eq!(plain("# not a heading"), r"\# not a heading");
        assert_eq!(plain("#hashtag"), "#hashtag");
        assert_eq!(plain("> not a quote"), r"\> not a quote");
        assert_eq!(plain("- not a list"), r"\- not a list");
        assert_eq!(plain("+ not a list"), r"\+ not a list");
        assert_eq!(plain("1. not a list"), r"1\. not a list");
        assert_eq!(plain("2024) year"), r"2024\) year");
        assert_eq!(plain("==="), r"\===");
        assert_eq!(plain("a\n- b\n# c\n---"), "a\\\n\\- b\\\n\\# c\\\n\\---");
        assert_eq!(plain("a\n|b|c|\n|-|-|"), "a\\\n\\|b\\|c\\|\\\n\\|-\\|-\\|");
    }

    #[test]
    fn whitespace_at_line_ends_is_dropped() {
        assert_eq!(plain("  \tindented  "), "indented");
        assert_eq!(plain("\n\na  \n  b\n"), "a\\\nb");
        assert_eq!(plain("tab\tinside"), "tab\tinside");
        assert_eq!(plain("page\u{c}break"), "pagebreak");
    }

    #[test]
    fn emphasis_strong_and_strikethrough() {
        let runs = [
            Run::styled("bold", bold()),
            Run::new(" "),
            Run::styled("italic", italic()),
            Run::new(" "),
            Run::styled("struck", strike()),
        ];
        assert_eq!(md(&runs), "**bold** *italic* ~~struck~~");
    }

    #[test]
    fn spaces_move_outside_delimiters() {
        let runs = [Run::new("a"), Run::styled(" bold ", bold()), Run::new("b")];
        assert_eq!(md(&runs), "a **bold** b");
        let runs = [Run::styled("　　缩进", bold())];
        assert_eq!(md(&runs), "　　**缩进**");
        assert_eq!(
            md(&[Run::new("x"), Run::styled("  ", italic()), Run::new("y")]),
            "x  y"
        );
    }

    #[test]
    fn adjacent_formatting_nests() {
        let bold_italic = props(|p| {
            p.bold = Some(true);
            p.italic = Some(true);
        });
        assert_eq!(
            md(&[Run::styled("a", bold()), Run::styled("b", italic())]),
            "**a***b*"
        );
        assert_eq!(
            md(&[Run::styled("a", italic()), Run::styled("b", bold())]),
            "*a***b**"
        );
        let runs = [
            Run::styled("a ", bold()),
            Run::styled("b", bold_italic.clone()),
            Run::styled(" c", italic()),
        ];
        assert_eq!(md(&runs), "**a *b*** *c*");
        // Crossing spans with nothing between them cannot be written with
        // `*` alone; the part that cannot is dropped, not the whole span.
        let runs = [
            Run::styled("a", bold()),
            Run::styled("b", bold_italic),
            Run::styled("c", italic()),
        ];
        assert_eq!(md(&runs), "**a*b***c");
    }

    #[test]
    fn punctuation_moves_outside_delimiters_in_cjk_text() {
        let runs = [Run::styled("注意：", bold()), Run::new("这是重点")];
        assert_eq!(md(&runs), "**注意**：这是重点");
        let runs = [
            Run::new("这是"),
            Run::styled("“引用”", bold()),
            Run::new("文字"),
        ];
        assert_eq!(md(&runs), "这是“**引用**”文字");
        // With a space or punctuation outside, the punctuation stays inside.
        let runs = [Run::styled("注意：", bold()), Run::new(" next")];
        assert_eq!(md(&runs), "**注意：** next");
    }

    #[test]
    fn formatting_that_cannot_be_written_is_dropped() {
        let both = props(|p| {
            p.bold = Some(true);
            p.strikethrough = Some(true);
        });
        let runs = [Run::new("a"), Run::styled("b", both), Run::new("c")];
        let out = md(&runs);
        let back = &parse_paragraphs(&out)[0];
        assert_eq!(back.text(), "abc");
        assert!(back.runs.len() > 1, "{out}");
    }

    #[test]
    fn inline_code() {
        assert_eq!(md(&[Run::styled("x", code())]), "`x`");
        assert_eq!(md(&[Run::styled("a`b", code())]), "``a`b``");
        assert_eq!(md(&[Run::styled("`tick", code())]), "`` `tick ``");
        assert_eq!(md(&[Run::styled("``", code())]), "` `` `");
        assert_eq!(md(&[Run::styled(" padded ", code())]), "`  padded  `");
        assert_eq!(
            md(&[Run::new("a"), Run::styled(" ", code()), Run::new("b")]),
            "a` `b"
        );
        assert_eq!(md(&[Run::styled("*not em*", code())]), "`*not em*`");
        assert_eq!(md(&[Run::new("a\\"), Run::styled("c", code())]), "a\\\\`c`");
        assert_eq!(
            md(&[
                Run::new("使用"),
                Run::styled("cargo", code()),
                Run::new("构建")
            ]),
            "使用`cargo`构建"
        );
    }

    #[test]
    fn links() {
        assert_eq!(
            md(&[Run::styled("text", link("http://x.com"))]),
            "[text](http://x.com)"
        );
        assert_eq!(
            md(&[Run::styled("http://x.com", link("http://x.com"))]),
            "<http://x.com>"
        );
        assert_eq!(md(&[Run::styled("a@b.org", link("a@b.org"))]), "<a@b.org>");
        assert_eq!(
            md(&[Run::styled("a", link("has space"))]),
            "[a](<has space>)"
        );
        assert_eq!(md(&[Run::styled("a", link("w(x)y"))]), "[a](w(x)y)");
        assert_eq!(md(&[Run::styled("a", link("w(x"))]), r"[a](w\(x)");
        assert_eq!(md(&[Run::styled("a", link(r"c:\path"))]), r"[a](c:\\path)");
        assert_eq!(md(&[Run::styled("a", link(""))]), "[a]()");
        assert_eq!(
            md(&[Run::new("!"), Run::styled("a", link("u"))]),
            r"\![a](u)"
        );
        assert_eq!(md(&[Run::styled("[x]", link("u"))]), r"[\[x\]](u)");
    }

    #[test]
    fn adjacent_runs_with_one_link_make_one_link() {
        let mut bold_link = link("u");
        bold_link.bold = Some(true);
        let mut code_link = link("u");
        code_link.style = Some(StyleId::INLINE_CODE);
        let runs = [
            Run::styled("see ", link("u")),
            Run::styled("this", bold_link),
            Run::styled("fn", code_link),
        ];
        assert_eq!(md(&runs), "[see **this**`fn`](u)");
    }

    #[test]
    fn emphasis_around_links() {
        let mut bold_link = link("u");
        bold_link.bold = Some(true);
        let runs = [
            Run::new("a "),
            Run::styled("link", bold_link),
            Run::new(" b"),
        ];
        assert_eq!(md(&runs), "a [**link**](u) b");
        let runs = [
            Run::styled("bold ", bold()),
            Run::styled("link", {
                let mut p = link("u");
                p.bold = Some(true);
                p
            }),
        ];
        assert_eq!(md(&runs), "**bold [link](u)**");
    }

    #[test]
    fn line_breaks() {
        let runs = [Run::styled("a\nb", bold())];
        assert_eq!(md(&runs), "**a\\\nb**");
        let runs = [Run::styled("a\n", bold()), Run::new("b")];
        assert_eq!(md(&runs), "**a**\\\nb");
        assert_eq!(md(&[Run::styled("a\nb", code())]), "`a`\\\n`b`");
    }

    #[test]
    fn atx_headings_keep_trailing_hashes() {
        let atx = |text: &str| Inline::new(&[Run::new(text)], true).render(Context::Atx);
        assert_eq!(atx("C#"), "C#");
        assert_eq!(atx("Issue #"), r"Issue \#");
        assert_eq!(atx("#"), r"\#");
        assert_eq!(atx("# not closing ##"), r"# not closing \##");
        assert_eq!(atx("two\nlines"), "two lines");
        assert_eq!(atx("- dash"), "- dash");
    }

    #[test]
    fn task_markers() {
        let mut inline = Inline::new(&[Run::new("☐ todo")], false);
        assert_eq!(inline.take_task_marker(), Some(false));
        assert_eq!(inline.render(Context::Paragraph), "todo");
        let mut inline = Inline::new(&[Run::new("☑ done")], false);
        assert_eq!(inline.take_task_marker(), Some(true));
        let mut inline = Inline::new(&[Run::new("☐")], false);
        assert_eq!(inline.take_task_marker(), None);
    }
}
