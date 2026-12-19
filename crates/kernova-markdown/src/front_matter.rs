//! YAML front matter: the `---` block at the top of a Markdown file.
//!
//! Only the fields [`Metadata`] has are read, with a small line-based reader
//! that understands what front matter uses in practice (plain, quoted and
//! block scalars, and lists of strings). Anything else is skipped.

use kernova_document::Metadata;

/// Splits `text` into its front matter, without the `---` lines, and the
/// Markdown after it.
///
/// Front matter starts with a `---` line at the very top, ends with a `---`
/// or `...` line, and its first line is not blank, so that a document
/// starting with a thematic break is not mistaken for front matter. This is
/// the rule pulldown-cmark uses for metadata blocks, applied only at the top
/// of the file: pulldown-cmark also recognises such blocks further down,
/// where they are thematic breaks and setext headings for every other
/// Markdown reader.
pub(crate) fn split(text: &str) -> (Option<&str>, &str) {
    let mut lines = LineSpans::new(text);
    let Some((_, first)) = lines.next() else {
        return (None, text);
    };
    if first.trim_end_matches([' ', '\t']) != "---" {
        return (None, text);
    }
    let body_start = first.len() + 1;
    let mut is_first_line = true;
    for (start, line) in lines {
        let fence = line.trim_end_matches([' ', '\t']);
        let closes = fence == "---" || fence == "...";
        if is_first_line && (closes || line.trim().is_empty()) {
            return (None, text);
        }
        is_first_line = false;
        if closes {
            let rest = (start + line.len() + 1).min(text.len());
            return (Some(&text[body_start.min(start)..start]), &text[rest..]);
        }
    }
    (None, text)
}

/// Lines of `text` with their byte offsets, without the `'\n'`.
struct LineSpans<'a> {
    text: &'a str,
    offset: usize,
}

impl<'a> LineSpans<'a> {
    fn new(text: &'a str) -> Self {
        LineSpans { text, offset: 0 }
    }
}

impl<'a> Iterator for LineSpans<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        if self.offset >= self.text.len() {
            return None;
        }
        let start = self.offset;
        let rest = &self.text[start..];
        let line = rest.split('\n').next().unwrap_or(rest);
        self.offset += line.len() + 1;
        Some((start, line))
    }
}

/// Reads the fields of `yaml` into `meta`. Returns whether there were other
/// fields, which are dropped.
pub(crate) fn parse(yaml: &str, meta: &mut Metadata) -> bool {
    let lines: Vec<&str> = yaml.lines().collect();
    let mut dropped = false;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        index += 1;
        if line.trim().is_empty() || line.starts_with('#') || line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((key, value)) = split_key(line) else {
            dropped = true;
            continue;
        };
        // The indented (and blank) lines that belong to this key.
        let block_start = index;
        while index < lines.len()
            && (lines[index].starts_with([' ', '\t']) || lines[index].trim().is_empty())
        {
            index += 1;
        }
        let mut block = &lines[block_start..index];
        while let Some((last, rest)) = block.split_last() {
            if !last.trim().is_empty() {
                break;
            }
            block = rest;
        }
        let field = match key.to_ascii_lowercase().as_str() {
            "title" => &mut meta.title,
            "author" => &mut meta.author,
            "subject" => &mut meta.subject,
            "description" => &mut meta.description,
            "keywords" => &mut meta.keywords,
            _ => {
                dropped = true;
                continue;
            }
        };
        let value = scalar(value, block);
        if !value.is_empty() {
            *field = Some(value);
        }
    }
    dropped
}

/// Splits `key: value`, with an optionally quoted key.
fn split_key(line: &str) -> Option<(&str, &str)> {
    let colon = line
        .char_indices()
        .find(|&(i, c)| {
            c == ':'
                && line[i + 1..]
                    .chars()
                    .next()
                    .is_none_or(|c| c == ' ' || c == '\t')
        })?
        .0;
    let key = line[..colon].trim();
    let key = key
        .strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
        .unwrap_or(key);
    Some((key, line[colon + 1..].trim()))
}

/// The string value of a field whose first line holds `value` and whose
/// indented continuation lines are `block`. Lists are joined with ", ".
fn scalar(value: &str, block: &[&str]) -> String {
    if value.starts_with(['|', '>']) {
        // A block scalar. Its chomping and indentation indicators are
        // ignored: the final newline is always dropped.
        return block_scalar(value.starts_with('|'), block);
    }
    let continued = || {
        let mut text = value.to_owned();
        for line in block {
            text.push(' ');
            text.push_str(line.trim());
        }
        text
    };
    if value.is_empty() {
        let items: Vec<&str> = block
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect();
        if !items.is_empty()
            && items
                .iter()
                .all(|item| *item == "-" || item.starts_with("- "))
        {
            let items: Vec<String> = items
                .iter()
                .map(|item| unquote(item.trim_start_matches('-').trim()))
                .filter(|item| !item.is_empty())
                .collect();
            return items.join(", ");
        }
        return items.join(" ");
    }
    if value.starts_with('[') {
        let text = continued();
        let inner = text.trim().trim_start_matches('[');
        let inner = inner.rsplit_once(']').map_or(inner, |(inner, _)| inner);
        let items: Vec<String> = split_flow(inner)
            .into_iter()
            .map(|item| unquote(item.trim()))
            .filter(|item| !item.is_empty())
            .collect();
        return items.join(", ");
    }
    if value.starts_with(['"', '\'']) {
        return unquote(&continued());
    }
    let plain = strip_comment(value);
    let mut text = plain.to_owned();
    for line in block {
        let line = strip_comment(line.trim());
        if !line.is_empty() {
            text.push(' ');
            text.push_str(line);
        }
    }
    text.trim().to_owned()
}

/// A literal (`|`) or folded (`>`) block scalar.
fn block_scalar(literal: bool, block: &[&str]) -> String {
    let indent = block
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = block
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end())
        .collect();
    if literal {
        return lines.join("\n");
    }
    let mut text = String::new();
    let mut after_break = true;
    for line in lines {
        if line.is_empty() {
            text.push('\n');
            after_break = true;
        } else {
            if !after_break {
                text.push(' ');
            }
            text.push_str(line);
            after_break = false;
        }
    }
    text
}

/// Splits the inside of a flow sequence at commas outside quotes.
fn split_flow(text: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut quote = None;
    let mut start = 0;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ',' => {
                items.push(&text[start..i]);
                start = i + 1;
            }
            None => {}
        }
    }
    items.push(&text[start..]);
    items
}

/// Drops a ` # comment` from a plain scalar.
fn strip_comment(text: &str) -> &str {
    let cut = text
        .char_indices()
        .find(|&(i, c)| c == '#' && (i == 0 || text[..i].ends_with([' ', '\t'])))
        .map_or(text.len(), |(i, _)| i);
    text[..cut].trim_end()
}

/// The value of a plain, single-quoted or double-quoted scalar.
fn unquote(text: &str) -> String {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('\'') {
        let inner = inner.strip_suffix('\'').unwrap_or(inner);
        return inner.replace("''", "'");
    }
    let Some(inner) = text.strip_prefix('"') else {
        return strip_comment(text).to_owned();
    };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('x') => push_code_point(&mut out, &mut chars, 2),
                Some('u') => push_code_point(&mut out, &mut chars, 4),
                Some('U') => push_code_point(&mut out, &mut chars, 8),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

fn push_code_point(out: &mut String, chars: &mut std::str::Chars<'_>, digits: usize) {
    let hex: String = chars.by_ref().take(digits).collect();
    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
        out.push(c);
    }
}

/// Writes `meta` as front matter, followed by a newline, if any field is
/// set. Returns whether it wrote anything.
pub(crate) fn write(meta: &Metadata, out: &mut String) -> bool {
    let fields = [
        ("title", &meta.title),
        ("author", &meta.author),
        ("subject", &meta.subject),
        ("description", &meta.description),
        ("keywords", &meta.keywords),
    ];
    let fields: Vec<(&str, &str)> = fields
        .iter()
        .filter_map(|(key, value)| Some((*key, value.as_deref().filter(|v| !v.trim().is_empty())?)))
        .collect();
    if fields.is_empty() {
        return false;
    }
    out.push_str("---\n");
    for (key, value) in fields {
        out.push_str(key);
        out.push_str(": ");
        write_scalar(value, out);
        out.push('\n');
    }
    out.push_str("---\n");
    true
}

/// Writes a string as a YAML scalar, quoting it when a plain scalar would
/// read differently.
fn write_scalar(value: &str, out: &mut String) {
    if !needs_quotes(value) {
        out.push_str(value);
        return;
    }
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn needs_quotes(value: &str) -> bool {
    const INDICATORS: &[char] = &[
        '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@',
        '`', '.',
    ];
    let lower = value.to_ascii_lowercase();
    value.is_empty()
        || value != value.trim()
        || value.chars().any(char::is_control)
        || value.starts_with(INDICATORS)
        || value.contains(": ")
        || value.contains(" #")
        || value.ends_with(':')
        || matches!(
            lower.as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n" | "null" | "~"
        )
        || value.parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(yaml: &str) -> (Metadata, bool) {
        let mut meta = Metadata::default();
        let dropped = parse(yaml, &mut meta);
        (meta, dropped)
    }

    #[test]
    fn splits_front_matter_from_the_body() {
        assert_eq!(
            split("---\ntitle: x\n---\nbody"),
            (Some("title: x\n"), "body")
        );
        assert_eq!(split("---\ntitle: x\n...\n"), (Some("title: x\n"), ""));
        assert_eq!(split("---  \na: b\n---"), (Some("a: b\n"), ""));
    }

    #[test]
    fn thematic_breaks_are_not_front_matter() {
        for text in [
            "---\n\ntext\n\n---\n",
            "---\n---\n",
            "text\n---\na: b\n---\n",
            "---\na: b\n",
        ] {
            assert_eq!(split(text), (None, text), "{text:?}");
        }
    }

    #[test]
    fn reads_the_known_fields() {
        let (meta, dropped) = read(
            "title: \"Hello: world\"\nauthor: 'Ann O''Neil'\nsubject: Plain # comment\n\
             description: |\n  line one\n  line two\nkeywords: [a, \"b, c\", d]\n",
        );
        assert!(!dropped);
        assert_eq!(meta.title.as_deref(), Some("Hello: world"));
        assert_eq!(meta.author.as_deref(), Some("Ann O'Neil"));
        assert_eq!(meta.subject.as_deref(), Some("Plain"));
        assert_eq!(meta.description.as_deref(), Some("line one\nline two"));
        assert_eq!(meta.keywords.as_deref(), Some("a, b, c, d"));
    }

    #[test]
    fn reads_block_lists_and_folded_text() {
        let (meta, dropped) = read(
            "keywords:\n  - 中文\n  - \"x\"\ndescription: >\n  folded\n  text\n\n  next\nlayout: post\ntags:\n  - t\n",
        );
        assert!(dropped);
        assert_eq!(meta.keywords.as_deref(), Some("中文, x"));
        assert_eq!(meta.description.as_deref(), Some("folded text\nnext"));
        assert_eq!(meta.title, None);
    }

    #[test]
    fn empty_values_are_unset() {
        let (meta, _) = read("title:\nauthor: \"\"\n");
        assert_eq!(meta, Metadata::default());
    }

    #[test]
    fn written_values_read_back() {
        let values = [
            "Plain title",
            "标题：副标题",
            "Hello: world",
            "#hash",
            "- dash",
            "yes",
            "2024",
            " padded ",
            "quote \" and \\ backslash",
            "two\nlines\tand tab",
            "[not a list]",
            "...",
        ];
        for value in values {
            let meta = Metadata {
                title: Some(value.to_owned()),
                ..Default::default()
            };
            let mut out = String::new();
            assert!(write(&meta, &mut out));
            let (yaml, body) = split(&out);
            assert_eq!(body, "");
            let (back, dropped) = read(yaml.unwrap());
            assert!(!dropped);
            assert_eq!(back.title.as_deref(), Some(value), "{out}");
        }
    }

    #[test]
    fn writes_nothing_without_metadata() {
        let mut out = String::new();
        assert!(!write(&Metadata::default(), &mut out));
        let blank = Metadata {
            title: Some("  ".into()),
            ..Default::default()
        };
        assert!(!write(&blank, &mut out));
        assert_eq!(out, "");
    }
}
