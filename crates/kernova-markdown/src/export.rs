//! Document to Markdown.

use crate::ImageLink;
use crate::front_matter;
use crate::import::LIST_INDENT;
use crate::inline::{Context, Inline};
use kernova_document::{
    Alignment, Document, IMAGE_CHAR, InlineImage, ListId, ListKind, PAGE_BREAK, Paragraph, StyleId,
    TableDef,
};
use std::collections::BTreeMap;

pub(crate) fn export(doc: &Document, link: &dyn Fn(&InlineImage) -> ImageLink) -> String {
    let mut writer = Writer {
        doc,
        link,
        lines: Vec::new(),
        started: false,
        previous_quoted: false,
        previous_paragraph: false,
        items: Vec::new(),
        items_quoted: false,
        numbers: BTreeMap::new(),
    };
    let mut front = String::new();
    if front_matter::write(doc.meta(), &mut front) {
        writer.lines.extend(front.lines().map(str::to_owned));
        writer.started = true;
    }
    let paragraphs: Vec<&Paragraph> = doc.paragraphs().map(|(_, p)| p).collect();
    let mut index = 0;
    while index < paragraphs.len() {
        let table = paragraphs[index]
            .cell
            .and_then(|cell| Some((cell.table, doc.table(cell.table)?)));
        let Some((id, table)) = table else {
            writer.paragraph(paragraphs[index]);
            index += 1;
            continue;
        };
        let end = paragraphs[index..]
            .iter()
            .position(|p| p.cell.is_none_or(|cell| cell.table != id))
            .map_or(paragraphs.len(), |len| index + len);
        writer.table(table, &paragraphs[index..end]);
        index = end;
    }
    if writer.lines.is_empty() {
        return String::new();
    }
    let mut out = writer.lines.join("\n");
    out.push('\n');
    out
}

/// A paragraph's Markdown before it is placed in lists and quotes.
struct Block {
    /// The content lines; empty for a thematic break, whose characters
    /// depend on where it goes.
    lines: Vec<String>,
    rule: bool,
    quoted: bool,
    /// Paragraph text, as opposed to a heading, code block or rule.
    paragraph: bool,
}

/// An open list item, outermost first.
struct Item {
    list: ListId,
    level: u8,
    kind: ListKind,
    /// Uses the second marker (`*`, `1)`), to keep apart two lists that
    /// would otherwise run together.
    alternate: bool,
    marker_indent: usize,
    content_indent: usize,
    number: u32,
    /// Whether the item holds anything. An empty item cannot take a
    /// continuation paragraph: a blank line after it ends it.
    has_content: bool,
}

struct Writer<'a> {
    doc: &'a Document,
    /// How to write an image.
    link: &'a dyn Fn(&InlineImage) -> ImageLink,
    lines: Vec<String>,
    /// Whether anything, front matter included, has been written.
    started: bool,
    /// Whether the last block was inside a block quote (`> `).
    previous_quoted: bool,
    /// Whether the last block ended with paragraph text, which a following
    /// line can continue.
    previous_paragraph: bool,
    /// The list items the next block can continue or nest in.
    items: Vec<Item>,
    /// Whether `items` are inside a block quote.
    items_quoted: bool,
    /// The next number of each list level.
    numbers: BTreeMap<(ListId, u8), u32>,
}

impl Writer<'_> {
    fn paragraph(&mut self, paragraph: &Paragraph) {
        let Some(mut block) = self.block(paragraph) else {
            return;
        };
        let mut images = self.images(paragraph).into_iter();
        for line in &mut block.lines {
            *line = with_images(line, &mut images);
        }
        let indent = paragraph.props.indent_left.unwrap_or(0.0);
        if let Some(list) = paragraph.list {
            self.item(list.list, list.level, block);
        } else if let Some(index) = self.continued_item(indent, &block) {
            self.continuation(index, block);
        } else {
            self.items.clear();
            let rule = if self.started { "---" } else { "***" };
            let (quoted, paragraph) = (block.quoted, block.paragraph);
            let lines = block.into_lines(rule);
            self.emit(lines, quoted, false, paragraph);
        }
    }

    /// The Markdown of a paragraph's images, in order. They were written as
    /// image characters, which Markdown reads like the `!` that starts an
    /// image, so the formatting around them was checked the same; each
    /// becomes its image with [`with_images`].
    fn images(&self, paragraph: &Paragraph) -> Vec<String> {
        paragraph
            .images()
            .map(|(_, image)| {
                let ImageLink { text, to } = (self.link)(&image);
                if to.is_empty() {
                    String::new()
                } else if to.contains(|c: char| c.is_whitespace() || "()<>".contains(c)) {
                    format!("![{text}](<{to}>)")
                } else {
                    format!("![{text}]({to})")
                }
            })
            .collect()
    }

    /// Writes a table as a GFM table. Its first row is the header row, as
    /// Markdown tables must have one; the paragraphs of a cell are joined
    /// with `<br>`, and a column whose cells are all centered or all right
    /// aligned is aligned so.
    fn table(&mut self, table: &TableDef, paragraphs: &[&Paragraph]) {
        self.items.clear();
        let mut rest = paragraphs;
        let mut rows: Vec<Vec<String>> = Vec::with_capacity(table.rows.len());
        // The alignment of every paragraph of each column.
        let mut aligned: Vec<Vec<Alignment>> = vec![Vec::new(); table.columns.len()];
        for row in &table.rows {
            let mut cells = Vec::with_capacity(table.columns.len());
            for (column_index, column) in table.columns.iter().enumerate() {
                let count = rest
                    .iter()
                    .take_while(|p| {
                        p.cell
                            .is_some_and(|cell| cell.row == row.id && cell.column == column.id)
                    })
                    .count();
                let texts: Vec<String> = rest[..count].iter().map(|p| self.cell_text(p)).collect();
                aligned[column_index].extend(rest[..count].iter().map(|paragraph| {
                    self.doc
                        .effective_paragraph_props(paragraph)
                        .alignment
                        .unwrap_or_default()
                }));
                cells.push(texts.join("<br>"));
                rest = &rest[count..];
            }
            rows.push(cells);
        }
        let line = |cells: &[String]| format!("| {} |", cells.join(" | "));
        let delimiter: Vec<String> = aligned
            .iter()
            .map(|column| {
                let all = |alignment| !column.is_empty() && column.iter().all(|a| *a == alignment);
                if all(Alignment::Center) {
                    ":-:"
                } else if all(Alignment::Right) {
                    "--:"
                } else {
                    "---"
                }
            })
            .map(str::to_owned)
            .collect();
        let mut lines = Vec::with_capacity(rows.len() + 1);
        lines.push(line(&rows[0]));
        lines.push(line(&delimiter));
        lines.extend(rows[1..].iter().map(|cells| line(cells)));
        self.emit(lines, false, false, false);
    }

    /// The Markdown of a paragraph in a table cell, on one line.
    fn cell_text(&self, paragraph: &Paragraph) -> String {
        let inline = Inline::new(&paragraph.runs, true);
        if inline.is_empty() {
            return String::new();
        }
        let text = inline.render(Context::Atx);
        escape_pipes(&with_images(&text, &mut self.images(paragraph).into_iter()))
    }

    /// Renders a paragraph's content, or `None` if it has nothing to show.
    fn block(&self, paragraph: &Paragraph) -> Option<Block> {
        let styles = self.doc.styles();
        let is = |target: &StyleId| {
            // The style or one it is based on.
            let mut current = Some(&paragraph.style);
            for _ in 0..16 {
                let Some(id) = current else { break };
                if id == target {
                    return true;
                }
                current = styles.get(id).and_then(|style| style.based_on.as_ref());
            }
            false
        };
        let heading = self
            .doc
            .heading_level(paragraph)
            .or((paragraph.style == StyleId::TITLE).then_some(1))
            .map(|level| level.clamp(1, 6));
        let is_item = paragraph.list.is_some();
        let block = |lines: Vec<String>| Block {
            lines,
            rule: false,
            quoted: false,
            paragraph: false,
        };
        if let Some(level) = heading {
            let mut inline = Inline::new(&paragraph.runs, false);
            if inline.is_empty() && !is_item {
                return None;
            }
            if level <= 2 && inline.has_line_break() {
                let mut lines = split_lines(&inline.render(Context::Setext(level)));
                lines.push(if level == 1 { "===" } else { "---" }.to_owned());
                return Some(block(lines));
            }
            if inline.has_line_break() {
                inline = Inline::new(&paragraph.runs, true);
            }
            let hashes = "#".repeat(usize::from(level));
            let text = inline.render(Context::Atx);
            let line = if text.is_empty() {
                hashes
            } else {
                format!("{hashes} {text}")
            };
            return Some(block(vec![line]));
        }
        if is(&StyleId::CODE_BLOCK) {
            let text: String = paragraph
                .text()
                .chars()
                .filter(|&c| {
                    c != PAGE_BREAK
                        && c != IMAGE_CHAR
                        && (!c.is_control() || c == '\n' || c == '\t')
                })
                .collect();
            if text.is_empty() && !is_item {
                return None;
            }
            return Some(block(code_block(&text)));
        }
        let mut inline = Inline::new(&paragraph.runs, false);
        if is(&StyleId::HORIZONTAL_RULE) && inline.is_empty() {
            return Some(Block {
                lines: Vec::new(),
                rule: true,
                quoted: false,
                paragraph: false,
            });
        }
        let task = if is_item {
            inline.take_task_marker()
        } else {
            None
        };
        if inline.is_empty() && !is_item {
            return None;
        }
        let mut lines = split_lines(&inline.render(Context::Paragraph));
        if let Some(checked) = task {
            let marker = if checked { "[x] " } else { "[ ] " };
            lines[0].insert_str(0, marker);
        }
        Some(Block {
            paragraph: !inline.is_empty(),
            lines,
            rule: false,
            quoted: is(&StyleId::QUOTE),
        })
    }

    fn item(&mut self, list: ListId, level: u8, block: Block) {
        let quoted = block.quoted;
        if quoted != self.items_quoted {
            self.items.clear();
            self.items_quoted = quoted;
        }
        let in_list = !self.items.is_empty();
        // Close the deeper items. The shallowest of them was at the place
        // the new item takes, unless the new item is a sibling of an open one.
        let mut popped = None;
        while self.items.last().is_some_and(|item| item.level > level) {
            popped = self.items.pop();
        }
        let (previous, marker_indent) = if self.items.last().is_some_and(|item| item.level == level)
        {
            let previous = self.items.pop();
            let indent = previous.as_ref().map_or(0, |item| item.marker_indent);
            (previous, indent)
        } else {
            let parent = self.items.last_mut();
            let indent = parent.map_or(0, |parent| {
                parent.has_content = true;
                parent.content_indent
            });
            (popped, indent)
        };

        let def = self.doc.list(list);
        let kind = def.map_or(ListKind::Bullet, |def| def.kind);
        let start = def.map_or(1, |def| def.start);
        // Markdown joins adjacent items with the same marker into one list,
        // so a different list right after another switches markers.
        let same_list = previous
            .as_ref()
            .is_some_and(|item| item.list == list && item.kind == kind);
        // Numbers count per list and level; a shallower item restarts the
        // levels below it. Within one Markdown list they always count on, as
        // a reader would renumber them (when levels are skipped, items of
        // two levels can share a Markdown list).
        let number = match &previous {
            Some(item) if same_list => item.number.saturating_add(1),
            _ => *self.numbers.get(&(list, level)).unwrap_or(&start),
        };
        self.numbers.insert((list, level), number.saturating_add(1));
        self.numbers.retain(|&(id, l), _| id != list || l <= level);
        let alternate = match &previous {
            Some(item) if same_list => item.alternate,
            Some(item) if item.kind == kind => !item.alternate,
            _ => false,
        };
        let marker = match (kind, alternate) {
            (ListKind::Bullet, false) => "-".to_owned(),
            (ListKind::Bullet, true) => "*".to_owned(),
            (ListKind::Ordered, alternate) => {
                // List markers have at most nine digits.
                format!(
                    "{}{}",
                    number.min(999_999_999),
                    if alternate { ')' } else { '.' }
                )
            }
        };
        let content_indent = marker_indent + marker.len() + 1;
        let empty = block.lines.iter().all(String::is_empty) && !block.rule;
        self.items.push(Item {
            list,
            level,
            kind,
            alternate,
            marker_indent,
            content_indent,
            number,
            has_content: !empty,
        });

        // Items of one list follow each other directly, and so does the
        // first item of a nested list, unless it would continue the
        // paragraph before it: the first item of a list can only interrupt
        // a paragraph if it is not empty and, when numbered, starts at 1.
        // (After an empty item there must be no blank line: an empty item
        // cannot hold anything after one.) A list after a different list at
        // the same depth is set apart by a blank line.
        let interrupts = empty || (kind == ListKind::Ordered && number != 1);
        let tight = in_list
            && (same_list || (previous.is_none() && (!interrupts || !self.previous_paragraph)));
        let paragraph = block.paragraph;

        // `- ---` and `* ***` are thematic breaks rather than items holding
        // one, and a `---` line followed by more text reads as front matter
        // to pulldown-cmark.
        let rule = if marker == "*" { "___" } else { "***" };
        let content = block.into_lines(rule);
        let pad = " ".repeat(marker_indent);
        let continuation = " ".repeat(content_indent);
        let mut lines = Vec::with_capacity(content.len().max(1));
        match content.first() {
            Some(first) if !first.is_empty() => lines.push(format!("{pad}{marker} {first}")),
            _ => lines.push(format!("{pad}{marker}")),
        }
        lines.extend(
            content
                .iter()
                .skip(1)
                .map(|line| indent(&continuation, line)),
        );
        self.emit(lines, quoted, tight, paragraph);
    }

    /// The open item that an indented paragraph after a list continues, as
    /// the importer reads the later paragraphs of an item: the deepest one
    /// whose text the indent reaches.
    fn continued_item(&self, indent_left: f32, block: &Block) -> Option<usize> {
        // A paragraph outside a quote cannot continue a quoted list.
        if indent_left < LIST_INDENT - 0.5 || (self.items_quoted && !block.quoted) {
            return None;
        }
        let reaches =
            |item: &Item| LIST_INDENT * (f32::from(item.level) + 1.0) <= indent_left + 0.5;
        let items = &self.items;
        items
            .iter()
            .rposition(|item| item.has_content && reaches(item))
            .or_else(|| items.iter().position(|item| item.has_content))
    }

    fn continuation(&mut self, index: usize, block: Block) {
        self.items.truncate(index + 1);
        let padding = " ".repeat(self.items[index].content_indent);
        let inner_quote = block.quoted && !self.items_quoted;
        let paragraph = block.paragraph;
        let lines = block
            .into_lines("***")
            .into_iter()
            .map(|line| {
                let line = if inner_quote { quote(&line) } else { line };
                indent(&padding, &line)
            })
            .collect();
        let quoted = self.items_quoted;
        self.emit(lines, quoted, false, paragraph);
    }

    /// Appends a block's lines, after a blank line unless `tight`.
    fn emit(&mut self, lines: Vec<String>, quoted: bool, tight: bool, paragraph: bool) {
        if self.started && !tight {
            let blank = if quoted && self.previous_quoted {
                ">"
            } else {
                ""
            };
            self.lines.push(blank.to_owned());
        }
        for line in lines {
            self.lines.push(if quoted { quote(&line) } else { line });
        }
        self.started = true;
        self.previous_quoted = quoted;
        self.previous_paragraph = paragraph;
    }
}

impl Block {
    fn into_lines(self, rule: &str) -> Vec<String> {
        if self.rule {
            vec![rule.to_owned()]
        } else {
            self.lines
        }
    }
}

/// A line with each image character replaced by the next image's Markdown.
fn with_images(line: &str, images: &mut impl Iterator<Item = String>) -> String {
    if !line.contains(IMAGE_CHAR) {
        return line.to_owned();
    }
    line.split(IMAGE_CHAR)
        .enumerate()
        .map(|(ix, piece)| {
            if ix == 0 {
                piece.to_owned()
            } else {
                format!("{}{piece}", images.next().unwrap_or_default())
            }
        })
        .collect()
}

/// Escapes the pipes of a table cell's Markdown, which would end the cell,
/// leaving those already escaped.
fn escape_pipes(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut chars = markdown.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                out.push(ch);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '|' => out.push_str("\\|"),
            ch => out.push(ch),
        }
    }
    out
}

fn split_lines(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

fn indent(padding: &str, line: &str) -> String {
    if line.is_empty() {
        String::new()
    } else {
        format!("{padding}{line}")
    }
}

fn quote(line: &str) -> String {
    if line.is_empty() {
        ">".to_owned()
    } else {
        format!("> {line}")
    }
}

/// A fenced code block, with a fence longer than any backtick run inside.
fn code_block(text: &str) -> Vec<String> {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    let mut lines = vec![fence.clone()];
    lines.extend(text.split('\n').map(str::to_owned));
    lines.push(fence);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export;
    use kernova_document::{ListDef, ListRef, Metadata, ParagraphProps, Run, RunProps};

    fn build(f: impl FnOnce(&mut kernova_document::DocumentBuilder)) -> Document {
        let mut builder = Document::builder();
        f(&mut builder);
        builder.build()
    }

    fn styled(text: &str, style: StyleId) -> Paragraph {
        Paragraph::with_text(text).with_style(style)
    }

    fn item(text: &str, list: ListId, level: u8) -> Paragraph {
        Paragraph::with_text(text).with_list(ListRef { list, level })
    }

    #[test]
    fn headings_and_title() {
        let doc = build(|b| {
            b.push(styled("Title", StyleId::TITLE))
                .push(styled("One", StyleId::heading(1)))
                .push(styled("Three", StyleId::heading(3)))
                .push(styled("Six", StyleId::heading(6)))
                .push(styled("", StyleId::heading(2)));
        });
        assert_eq!(
            export(&doc),
            "# Title\n\n# One\n\n### Three\n\n###### Six\n"
        );
    }

    #[test]
    fn any_style_with_an_outline_level_is_a_heading() {
        let mut builder = Document::builder();
        let mut style = kernova_document::Style::paragraph(StyleId::new("Chapter"), "Chapter");
        style.outline_level = Some(1);
        builder.styles.insert(style);
        builder.push(styled("Chapter", StyleId::new("Chapter")));
        assert_eq!(export(&builder.build()), "## Chapter\n");
    }

    #[test]
    fn heading_line_breaks() {
        let doc = build(|b| {
            b.push(styled("关于印发\n通知", StyleId::heading(1)))
                .push(styled("a\nb", StyleId::heading(3)));
        });
        assert_eq!(export(&doc), "关于印发\\\n通知\n===\n\n### a b\n");
    }

    #[test]
    fn heading_formatting_is_direct_formatting_only() {
        // Headings are bold through their style, which is not written.
        let doc = build(|b| {
            b.push(
                Paragraph::new()
                    .with_style(StyleId::heading(2))
                    .with_run(Run::new("plain "))
                    .with_run(Run::styled(
                        "em",
                        RunProps {
                            italic: Some(true),
                            ..Default::default()
                        },
                    )),
            );
        });
        assert_eq!(export(&doc), "## plain *em*\n");
    }

    #[test]
    fn quotes_code_and_rules() {
        let doc = build(|b| {
            b.push(styled("first", StyleId::QUOTE))
                .push(styled("second", StyleId::QUOTE))
                .push(styled("---", StyleId::HORIZONTAL_RULE).with_run(Run::new("")))
                .push(Paragraph::new().with_style(StyleId::HORIZONTAL_RULE))
                .push(styled("fn main() {\n    ```\n}", StyleId::CODE_BLOCK))
                .push(styled("after", StyleId::NORMAL));
        });
        assert_eq!(
            export(&doc),
            "> first\n>\n> second\n\n\\---\n\n---\n\n````\nfn main() {\n    ```\n}\n````\n\nafter\n"
        );
    }

    #[test]
    fn a_rule_at_the_top_is_not_front_matter() {
        let doc = build(|b| {
            b.push(Paragraph::new().with_style(StyleId::HORIZONTAL_RULE))
                .push(Paragraph::with_text("x"));
        });
        assert_eq!(export(&doc), "***\n\nx\n");
    }

    #[test]
    fn empty_paragraphs_are_dropped() {
        let doc = build(|b| {
            b.push(Paragraph::with_text("a"))
                .push(Paragraph::new())
                .push(Paragraph::with_text("  \u{c}"))
                .push(styled("", StyleId::CODE_BLOCK))
                .push(Paragraph::with_text("b"));
        });
        assert_eq!(export(&doc), "a\n\nb\n");
        assert_eq!(export(&Document::new()), "");
    }

    #[test]
    fn nested_and_mixed_lists_with_numbering() {
        let doc = build(|b| {
            let outer = b.add_list(ListDef::ordered(1));
            let bullets = b.add_list(ListDef::bullet());
            b.push(item("one", outer, 0))
                .push(item("one.a", outer, 1))
                .push(item("one.b", outer, 1))
                .push(item("two", outer, 0))
                .push(item("two.a", outer, 1))
                .push(item("dot", bullets, 2))
                .push(item("three", outer, 0));
        });
        assert_eq!(
            export(&doc),
            "1. one\n   1. one.a\n   2. one.b\n2. two\n   1. two.a\n      - dot\n3. three\n"
        );
    }

    #[test]
    fn ordered_lists_start_at_their_start_and_new_lists_restart() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::ordered(5));
            let c = b.add_list(ListDef::ordered(1));
            b.push(item("five", a, 0))
                .push(item("six", a, 0))
                .push(Paragraph::with_text("between"))
                .push(item("seven", a, 0))
                .push(Paragraph::with_text("between"))
                .push(item("one", c, 0));
        });
        assert_eq!(
            export(&doc),
            "5. five\n6. six\n\nbetween\n\n7. seven\n\nbetween\n\n1. one\n"
        );
    }

    #[test]
    fn adjacent_lists_get_different_markers() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::bullet());
            let c = b.add_list(ListDef::bullet());
            let d = b.add_list(ListDef::ordered(1));
            let e = b.add_list(ListDef::ordered(1));
            b.push(item("a", a, 0))
                .push(item("c", c, 0))
                .push(item("d", d, 0))
                .push(item("e", e, 0));
        });
        assert_eq!(export(&doc), "- a\n\n* c\n\n1. d\n\n1) e\n");
    }

    #[test]
    fn items_that_cannot_interrupt_a_paragraph_get_a_blank_line() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::bullet());
            let c = b.add_list(ListDef::ordered(3));
            b.push(item("a", a, 0))
                .push(item("", a, 1))
                .push(item("c", c, 1));
        });
        assert_eq!(export(&doc), "- a\n\n  -\n\n  3. c\n");
        let doc = build(|b| {
            let a = b.add_list(ListDef::bullet());
            b.push(item("", a, 0))
                .push(item("", a, 1))
                .push(item("x", a, 2));
        });
        assert_eq!(export(&doc), "-\n  -\n    - x\n");
    }

    #[test]
    fn continuation_paragraphs_are_indented_into_their_item() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::ordered(1));
            let props = |indent| ParagraphProps {
                indent_left: Some(indent),
                ..Default::default()
            };
            let mut more = Paragraph::with_text("more");
            more.props = props(21.0);
            let mut code = styled("code", StyleId::CODE_BLOCK);
            code.props = props(42.0);
            let mut quoted = styled("quoted", StyleId::QUOTE);
            quoted.props = props(21.0);
            b.push(item("one", a, 0))
                .push(more)
                .push(item("nested", a, 1))
                .push(code)
                .push(quoted)
                .push(item("two", a, 0));
        });
        assert_eq!(
            export(&doc),
            "1. one\n\n   more\n   1. nested\n\n      ```\n      code\n      ```\n\n   > quoted\n2. two\n"
        );
    }

    #[test]
    fn lists_in_quotes() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::bullet());
            b.push(styled("intro", StyleId::QUOTE))
                .push(item("x", a, 0).with_style(StyleId::QUOTE))
                .push(item("y", a, 1).with_style(StyleId::QUOTE))
                .push(item("z", a, 0));
        });
        assert_eq!(export(&doc), "> intro\n>\n> - x\n>   - y\n\n- z\n");
    }

    #[test]
    fn task_items_and_other_blocks_in_items() {
        let doc = build(|b| {
            let a = b.add_list(ListDef::bullet());
            b.push(item("☐ todo", a, 0))
                .push(item("☑ done", a, 0))
                .push(item("☐", a, 0))
                .push(item("Heading", a, 0).with_style(StyleId::heading(2)))
                .push(
                    Paragraph::new()
                        .with_style(StyleId::HORIZONTAL_RULE)
                        .with_list(ListRef { list: a, level: 0 }),
                )
                .push(item("x = 1", a, 0).with_style(StyleId::CODE_BLOCK));
        });
        assert_eq!(
            export(&doc),
            "- [ ] todo\n- [x] done\n- ☐\n- ## Heading\n- ***\n- ```\n  x = 1\n  ```\n"
        );
    }

    #[test]
    fn front_matter_only_when_metadata_is_set() {
        let mut builder = Document::builder();
        builder.meta = Metadata {
            title: Some("标题".into()),
            author: Some("Ann".into()),
            ..Default::default()
        };
        builder.push(Paragraph::new().with_style(StyleId::HORIZONTAL_RULE));
        assert_eq!(
            export(&builder.build()),
            "---\ntitle: 标题\nauthor: Ann\n---\n\n---\n"
        );
    }

    #[test]
    fn paragraph_formatting_is_dropped() {
        let doc = build(|b| {
            let mut p = Paragraph::with_text("centered").with_run(Run::styled(
                " red",
                RunProps {
                    color: Some(kernova_document::Color::rgb(255, 0, 0)),
                    underline: Some(true),
                    ..Default::default()
                },
            ));
            p.props.alignment = Some(kernova_document::Alignment::Center);
            b.push(p);
        });
        assert_eq!(export(&doc), "centered red\n");
    }
}
