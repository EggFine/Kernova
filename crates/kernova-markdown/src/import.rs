//! Markdown to document.

use crate::{chars, front_matter};
use kernova_document::{
    Alignment, CellRef, Document, DocumentBuilder, IMAGE_CHAR, ImageData, Imported, InlineImage,
    LineSpacing, ListDef, ListId, ListRef, MAX_LIST_LEVEL, MAX_TABLE_SIZE, PageSetup, Paragraph,
    ParagraphProps, Run, RunProps, StyleId, TableDef,
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;

/// Left indent, in points, per list level. A paragraph that continues a list
/// item at level `n` is indented by `LIST_INDENT * (n + 1)`, so it lines up
/// with the item's text.
pub(crate) const LIST_INDENT: f32 = 21.0;

/// The checkbox text a task list item starts with.
pub(crate) const UNCHECKED: char = '☐';
pub(crate) const CHECKED: char = '☑';

/// The Markdown extensions Kernova reads. YAML front matter is split off
/// before parsing (see [`front_matter::split`]) rather than with
/// `ENABLE_YAML_STYLE_METADATA_BLOCKS`, which also matches `---` blocks in
/// the middle of a document.
pub(crate) fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

pub(crate) fn import(text: &str, load: &dyn Fn(&str) -> Option<Vec<u8>>) -> Imported {
    let text = normalize_line_endings(text);
    let (yaml, body) = front_matter::split(&text);
    let mut importer = Importer::new(load);
    if let Some(yaml) = yaml
        && front_matter::parse(yaml, &mut importer.builder.meta)
    {
        importer.warn(Warning::FrontMatter);
    }
    importer.run(body);
    let Importer {
        builder, warnings, ..
    } = importer;
    Imported {
        document: builder.build(),
        warnings: warnings
            .into_iter()
            .map(|w| w.message().to_owned())
            .collect(),
        kept: Vec::new(),
    }
}

/// Parses a Markdown fragment into paragraphs, without building a document.
/// The exporter uses it to check what it wrote.
pub(crate) fn parse_paragraphs(text: &str) -> Vec<Paragraph> {
    let mut importer = Importer::new(&|_| None);
    importer.run(text);
    importer.builder.paragraphs
}

/// Drops a byte order mark and turns `\r\n` and `\r` into `\n`, so that code
/// blocks and HTML blocks carry no carriage returns.
fn normalize_line_endings(text: &str) -> Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Something the document cannot represent, reported once per import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warning {
    Image,
    Html,
    Footnote,
    FrontMatter,
    DeepList,
    CodeLanguage,
}

impl Warning {
    fn message(self) -> &'static str {
        match self {
            Warning::Image => {
                "有图片没能读取（找不到图片文件，或不是 Kernova 能识别的格式），已换成它的说明文字。"
            }
            Warning::Html => "HTML 代码已作为普通文字保留。",
            Warning::Footnote => "脚注已转换为普通文字。",
            Warning::FrontMatter => {
                "文件开头的 YAML 信息中，只导入了标题、作者、主题、描述和关键词。"
            }
            Warning::DeepList => "超过九层的嵌套列表已并入第九层。",
            Warning::CodeLanguage => "代码块标明的语言（如 ```rust 中的 rust）没有保留。",
        }
    }
}

/// A Markdown list being read.
struct ListFrame {
    id: ListId,
    level: u8,
    /// Between the start and end of one of its items.
    in_item: bool,
    /// Whether the current item's first paragraph, which carries the list
    /// membership, has been created.
    has_paragraph: bool,
}

/// A soft line break whose replacement depends on the next character.
struct SoftBreak {
    props: RunProps,
    before: Option<char>,
}

/// A GFM table being read.
struct Table {
    /// The alignment of each column.
    alignments: Vec<pulldown_cmark::Alignment>,
    /// Whether the table has a header row, which is its first.
    head: bool,
    /// The rows read so far: the paragraphs of each of their cells.
    rows: Vec<Vec<Vec<Paragraph>>>,
    /// Between the start and end of a cell.
    in_cell: bool,
}

impl Table {
    /// A new paragraph of the cell being read.
    fn paragraph(&self) -> Paragraph {
        let column = self
            .rows
            .last()
            .map_or(0, |row| row.len().saturating_sub(1));
        cell_paragraph(&self.alignments, column)
    }
}

/// An empty paragraph of a cell in `column`: single-spaced without space
/// after, as table text is, aligned as its column.
fn cell_paragraph(alignments: &[pulldown_cmark::Alignment], column: usize) -> Paragraph {
    let alignment = match alignments.get(column) {
        Some(pulldown_cmark::Alignment::Center) => Some(Alignment::Center),
        Some(pulldown_cmark::Alignment::Right) => Some(Alignment::Right),
        _ => None,
    };
    Paragraph {
        props: ParagraphProps {
            alignment,
            space_after: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            ..ParagraphProps::default()
        },
        ..Paragraph::new()
    }
}

/// Whether inline HTML is a line break tag: `<br>`, `<br/>` or `<br />`.
fn is_br(html: &str) -> bool {
    let tag: String = html
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(tag.as_str(), "<br>" | "<br/>")
}

struct Importer<'a> {
    builder: DocumentBuilder,
    /// Finds the bytes of images that are not `data:` URLs.
    load: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    warnings: Vec<Warning>,
    /// The paragraph being filled. Tight list items and table rows have no
    /// paragraph events, so one is also opened on demand for their text.
    current: Option<Paragraph>,
    quote_depth: usize,
    lists: Vec<ListFrame>,
    strong: usize,
    emphasis: usize,
    strikethrough: usize,
    links: Vec<String>,
    /// The formatting outside each open image, which its alt text keeps,
    /// and whether the image shows its picture, which leaves out the alt
    /// text.
    images: Vec<(RunProps, bool)>,
    soft_break: Option<SoftBreak>,
    code: Option<String>,
    html: Option<String>,
    table: Option<Table>,
    /// Text the next paragraph starts with: a footnote definition's label.
    prefix: Option<String>,
}

impl<'a> Importer<'a> {
    fn new(load: &'a dyn Fn(&str) -> Option<Vec<u8>>) -> Self {
        Importer {
            builder: Document::builder(),
            load,
            warnings: Vec::new(),
            current: None,
            quote_depth: 0,
            lists: Vec::new(),
            strong: 0,
            emphasis: 0,
            strikethrough: 0,
            links: Vec::new(),
            images: Vec::new(),
            soft_break: None,
            code: None,
            html: None,
            table: None,
            prefix: None,
        }
    }

    fn warn(&mut self, warning: Warning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn run(&mut self, text: &str) {
        for event in Parser::new_ext(text, options()) {
            self.event(event);
        }
        self.close_paragraph();
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(_) | Event::Code(_) if self.in_picture() => {}
            Event::Text(text) => {
                if let Some(code) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.text(&text, self.props());
                }
            }
            Event::Code(code) => {
                let mut props = self.props();
                if self.images.is_empty() {
                    // Inside a link the code keeps its style and gains the link.
                    props.style = Some(StyleId::INLINE_CODE);
                }
                self.text(&code, props);
            }
            Event::Html(html) => match &mut self.html {
                Some(block) => block.push_str(&html),
                None => {
                    self.warn(Warning::Html);
                    self.text(&html, self.props());
                }
            },
            // A table cell holds one line; `<br>` is how its text breaks
            // into paragraphs.
            Event::InlineHtml(html) if self.in_cell() && is_br(&html) => {
                self.close_paragraph();
                let paragraph = self.new_paragraph(StyleId::NORMAL);
                self.current = Some(paragraph);
            }
            Event::InlineHtml(html) => {
                self.warn(Warning::Html);
                self.text(&html, self.props());
            }
            Event::FootnoteReference(label) => {
                self.warn(Warning::Footnote);
                self.text(&format!("[^{label}]"), self.props());
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => self.text(&math, self.props()),
            Event::SoftBreak => {
                let before = self
                    .current
                    .as_ref()
                    .and_then(|p| p.runs.last())
                    .and_then(|run| run.text.chars().next_back());
                self.soft_break = Some(SoftBreak {
                    props: self.props(),
                    before,
                });
            }
            Event::HardBreak => self.text("\n", self.props()),
            Event::Rule => {
                self.close_paragraph();
                let rule = self.new_paragraph(StyleId::HORIZONTAL_RULE);
                self.builder.push(rule);
            }
            Event::TaskListMarker(checked) => {
                let marker = if checked { CHECKED } else { UNCHECKED };
                self.text(&format!("{marker} "), RunProps::default());
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.open_paragraph(StyleId::NORMAL),
            Tag::Heading { level, .. } => self.open_paragraph(StyleId::heading(level as u8)),
            Tag::BlockQuote(_) => {
                self.close_paragraph();
                self.quote_depth += 1;
            }
            // The info string (the language) has no place in the model.
            Tag::CodeBlock(kind) => {
                if let CodeBlockKind::Fenced(info) = kind
                    && !info.trim().is_empty()
                {
                    self.warn(Warning::CodeLanguage);
                }
                self.close_paragraph();
                self.code = Some(String::new());
            }
            Tag::HtmlBlock => {
                self.close_paragraph();
                self.warn(Warning::Html);
                self.html = Some(String::new());
            }
            Tag::List(start) => {
                self.close_paragraph();
                // An item whose first block is a nested list still gets a
                // paragraph of its own, so the nesting survives.
                if self
                    .lists
                    .last()
                    .is_some_and(|f| f.in_item && !f.has_paragraph)
                {
                    let empty = self.new_paragraph(StyleId::NORMAL);
                    self.builder.push(empty);
                }
                let def = match start {
                    Some(start) => ListDef::ordered(u32::try_from(start).unwrap_or(u32::MAX)),
                    None => ListDef::bullet(),
                };
                let id = self.builder.add_list(def);
                let depth = self.lists.len();
                if depth > usize::from(MAX_LIST_LEVEL) {
                    self.warn(Warning::DeepList);
                }
                self.lists.push(ListFrame {
                    id,
                    level: u8::try_from(depth).unwrap_or(u8::MAX).min(MAX_LIST_LEVEL),
                    in_item: false,
                    has_paragraph: false,
                });
            }
            Tag::Item => {
                self.close_paragraph();
                if let Some(frame) = self.lists.last_mut() {
                    frame.in_item = true;
                    frame.has_paragraph = false;
                }
            }
            Tag::FootnoteDefinition(label) => {
                self.close_paragraph();
                self.warn(Warning::Footnote);
                self.prefix = Some(format!("[^{label}]: "));
            }
            Tag::Table(alignments) => {
                self.close_paragraph();
                self.table = Some(Table {
                    alignments,
                    head: false,
                    rows: Vec::new(),
                    in_cell: false,
                });
            }
            Tag::TableHead | Tag::TableRow => {
                self.close_paragraph();
                if let Some(table) = &mut self.table {
                    table.head |= matches!(tag, Tag::TableHead);
                    table.rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                self.close_paragraph();
                if let Some(table) = &mut self.table {
                    if let Some(row) = table.rows.last_mut() {
                        row.push(Vec::new());
                    }
                    table.in_cell = true;
                }
                let paragraph = self.new_paragraph(StyleId::NORMAL);
                self.current = Some(paragraph);
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strikethrough += 1,
            Tag::Link { dest_url, .. } => self.links.push(dest_url.into_string()),
            Tag::Image { dest_url, .. } => {
                let outside = self.props();
                let picture = self.picture(&dest_url);
                if let Some(picture) = &picture {
                    let max_width = self.builder.last_section.page.content_width();
                    let id = self.builder.add_image(picture.clone());
                    let mut props = outside.clone();
                    props.image = Some(Box::new(InlineImage::fitting(id, picture, max_width)));
                    self.text(&IMAGE_CHAR.to_string(), props);
                } else {
                    self.warn(Warning::Image);
                }
                self.images.push((outside, picture.is_some()));
            }
            // Not enabled; their content reads as ordinary text.
            Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript
            | Tag::MetadataBlock(_) => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.close_paragraph(),
            TagEnd::BlockQuote(_) => {
                self.close_paragraph();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let mut text = self.code.take().unwrap_or_default();
                if text.ends_with('\n') {
                    text.pop();
                }
                let mut code = self.new_paragraph(StyleId::CODE_BLOCK);
                code.push(Run::new(text));
                self.builder.push(code);
            }
            TagEnd::HtmlBlock => {
                let html = self.html.take().unwrap_or_default();
                let mut paragraph = self.new_paragraph(StyleId::NORMAL);
                paragraph.push(Run::new(html.trim_end_matches('\n')));
                self.builder.push(paragraph);
            }
            TagEnd::List(_) => {
                self.close_paragraph();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.close_paragraph();
                if self.lists.last().is_some_and(|f| !f.has_paragraph) {
                    let empty = self.new_paragraph(StyleId::NORMAL);
                    self.builder.push(empty);
                }
                if let Some(frame) = self.lists.last_mut() {
                    frame.in_item = false;
                }
            }
            TagEnd::FootnoteDefinition => {
                self.close_paragraph();
                if let Some(prefix) = self.prefix.take() {
                    self.builder.push(Paragraph::with_text(prefix.trim_end()));
                }
            }
            TagEnd::Table => {
                self.close_paragraph();
                if let Some(table) = self.table.take() {
                    self.add_table(table);
                }
            }
            TagEnd::TableCell => {
                self.close_paragraph();
                if let Some(table) = &mut self.table {
                    table.in_cell = false;
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => self.close_paragraph(),
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strikethrough = self.strikethrough.saturating_sub(1),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                self.images.pop();
            }
            TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::MetadataBlock(_) => {}
        }
    }

    /// Whether the innermost open image shows its picture, so its alt text
    /// is left out.
    fn in_picture(&self) -> bool {
        self.images.last().is_some_and(|(_, shown)| *shown)
    }

    /// The picture an image's destination gives: a `data:` URL's, or what
    /// the loader finds.
    fn picture(&self, destination: &str) -> Option<ImageData> {
        let bytes = match destination.trim().strip_prefix("data:") {
            Some(data) => {
                let (meta, payload) = data.split_once(',')?;
                if !meta.ends_with(";base64") {
                    return None;
                }
                kernova_document::base64::decode(payload)?
            }
            None => (self.load)(destination.trim())?,
        };
        ImageData::from_bytes(bytes)
    }

    /// The character formatting text gets at this point.
    fn props(&self) -> RunProps {
        if let Some((outside, _)) = self.images.last() {
            // Alt text is plain text: formatting inside the image is ignored.
            return outside.clone();
        }
        let link = self.links.last().cloned();
        RunProps {
            style: link.is_some().then_some(StyleId::HYPERLINK),
            bold: (self.strong > 0).then_some(true),
            italic: (self.emphasis > 0).then_some(true),
            strikethrough: (self.strikethrough > 0).then_some(true),
            link,
            ..RunProps::default()
        }
    }

    fn text(&mut self, text: &str, props: RunProps) {
        if text.is_empty() {
            return;
        }
        let soft_break = self.soft_break.take();
        let paragraph = self.paragraph();
        if let Some(soft_break) = soft_break
            && !chars::joins_without_space(soft_break.before, text.chars().next())
        {
            paragraph.push(Run::styled(" ", soft_break.props));
        }
        paragraph.push(Run::styled(text, props));
    }

    /// The open paragraph, opening a `Normal` one if there is none.
    fn paragraph(&mut self) -> &mut Paragraph {
        if self.current.is_none() {
            let paragraph = self.new_paragraph(StyleId::NORMAL);
            return self.current.insert(paragraph);
        }
        self.current.get_or_insert_with(Paragraph::new)
    }

    fn open_paragraph(&mut self, style: StyleId) {
        self.close_paragraph();
        self.current = Some(self.new_paragraph(style));
    }

    fn close_paragraph(&mut self) {
        // A soft break at the end of a paragraph (before an image without
        // alt text, say) has nothing to separate.
        self.soft_break = None;
        if let Some(paragraph) = self.current.take() {
            let cell = self
                .table
                .as_mut()
                .filter(|table| table.in_cell)
                .and_then(|table| table.rows.last_mut()?.last_mut());
            match cell {
                Some(cell) => cell.push(paragraph),
                None => {
                    self.builder.push(paragraph);
                }
            }
        }
    }

    fn in_cell(&self) -> bool {
        self.table.as_ref().is_some_and(|table| table.in_cell)
    }

    /// Adds a table that has been read, as wide as the text of a default
    /// page, its header row a heading row. Cells a row lacks are empty.
    fn add_table(&mut self, table: Table) {
        let rows: Vec<Vec<Vec<Paragraph>>> = table
            .rows
            .into_iter()
            .filter(|row| !row.is_empty())
            .take(MAX_TABLE_SIZE)
            .collect();
        let columns = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(table.alignments.len())
            .min(MAX_TABLE_SIZE);
        if rows.is_empty() || columns == 0 {
            return;
        }
        let mut def = TableDef::new(rows.len(), columns, PageSetup::default().content_width());
        def.rows[0].header = table.head;
        let id = self.builder.add_table(def);
        for (row_index, mut row) in rows.into_iter().enumerate() {
            row.resize_with(columns, Vec::new);
            for (column, paragraphs) in row.into_iter().take(columns).enumerate() {
                let cell = CellRef {
                    table: id,
                    row: row_index as u64,
                    column: column as u64,
                };
                if paragraphs.is_empty() {
                    let blank = cell_paragraph(&table.alignments, column);
                    self.builder.push(blank.with_cell(cell));
                    continue;
                }
                for paragraph in paragraphs {
                    self.builder.push(paragraph.with_cell(cell));
                }
            }
        }
    }

    /// A new paragraph in its surroundings: quoted, and the first paragraph
    /// of a list item or a continuation of one.
    fn new_paragraph(&mut self, style: StyleId) -> Paragraph {
        if let Some(table) = self.table.as_ref().filter(|table| table.in_cell) {
            return table.paragraph();
        }
        // Inside a block quote, paragraphs and headings take the Quote style:
        // a heading quoted from elsewhere is not part of this document's
        // outline. List items in a quote keep their list membership as well.
        // Code blocks and rules keep their own styles, as their look matters
        // more than the quote around them; they come out of the quote.
        let quoted = style != StyleId::CODE_BLOCK && style != StyleId::HORIZONTAL_RULE;
        let style = if self.quote_depth > 0 && quoted {
            StyleId::QUOTE
        } else {
            style
        };
        let mut paragraph = Paragraph::new().with_style(style);
        if let Some(frame) = self.lists.last_mut().filter(|frame| frame.in_item) {
            if frame.has_paragraph {
                paragraph.props.indent_left = Some(LIST_INDENT * (f32::from(frame.level) + 1.0));
            } else {
                paragraph.list = Some(ListRef {
                    list: frame.id,
                    level: frame.level,
                });
                frame.has_paragraph = true;
            }
        }
        if let Some(prefix) = self.prefix.take() {
            paragraph.push(Run::new(prefix));
        }
        paragraph
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import;
    use kernova_document::{ListKind, Metadata};

    fn doc(md: &str) -> Document {
        import(md).document
    }

    fn paragraphs(md: &str) -> Vec<Paragraph> {
        doc(md).paragraphs().map(|(_, p)| p.clone()).collect()
    }

    fn texts(md: &str) -> Vec<String> {
        paragraphs(md).iter().map(Paragraph::text).collect()
    }

    fn props(f: impl FnOnce(&mut RunProps)) -> RunProps {
        let mut props = RunProps::default();
        f(&mut props);
        props
    }

    fn bold() -> RunProps {
        props(|p| p.bold = Some(true))
    }

    fn link(url: &str) -> RunProps {
        props(|p| {
            p.style = Some(StyleId::HYPERLINK);
            p.link = Some(url.into());
        })
    }

    #[test]
    fn headings() {
        let ps = paragraphs("# One\n\n### Three ###\n\nSetext\n======\n\nTwo\n---\n\n###### Six");
        let styles: Vec<_> = ps.iter().map(|p| p.style.clone()).collect();
        assert_eq!(styles, [1, 3, 1, 2, 6].map(StyleId::heading).to_vec(),);
        assert_eq!(ps[1].text(), "Three");
        assert_eq!(ps[2].text(), "Setext");
    }

    #[test]
    fn paragraphs_are_normal_and_soft_breaks_are_spaces() {
        let ps = paragraphs("one\ntwo\n\nthree");
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].style, StyleId::NORMAL);
        assert_eq!(ps[0].text(), "one two");
        assert_eq!(ps[1].text(), "three");
    }

    #[test]
    fn soft_breaks_between_cjk_characters_disappear() {
        assert_eq!(texts("中文换行\n不加空格。"), ["中文换行不加空格。"]);
        assert_eq!(texts("句号。\n下一句"), ["句号。下一句"]);
        assert_eq!(texts("他说：“\n你好”"), ["他说：“你好”"]);
        assert_eq!(texts("日本語の\nテキスト"), ["日本語のテキスト"]);
        assert_eq!(texts("中文\nEnglish"), ["中文 English"]);
        assert_eq!(texts("English\n中文"), ["English 中文"]);
        assert_eq!(texts("“Quoted”\n“again”"), ["“Quoted” “again”"]);
        assert_eq!(texts("한국어\n문장"), ["한국어 문장"]);
        // The characters may be in different runs.
        let ps = paragraphs("**加粗**\n文字");
        assert_eq!(ps[0].text(), "加粗文字");
        assert_eq!(ps[0].runs[0], Run::styled("加粗", bold()));
    }

    #[test]
    fn soft_break_space_takes_the_formatting_before_it() {
        let ps = paragraphs("*a\nb*\nc");
        assert_eq!(ps[0].text(), "a b c");
        let italic = props(|p| p.italic = Some(true));
        assert_eq!(ps[0].runs, [Run::styled("a b", italic), Run::new(" c")]);
    }

    #[test]
    fn hard_breaks_are_line_breaks() {
        assert_eq!(texts("a\\\nb  \nc"), ["a\nb\nc"]);
    }

    #[test]
    fn block_quotes_flatten() {
        let ps = paragraphs("> quoted\n>\n> > nested\n>\n> # heading\n\nafter");
        let styles: Vec<_> = ps.iter().map(|p| p.style.clone()).collect();
        assert_eq!(
            styles,
            [
                StyleId::QUOTE,
                StyleId::QUOTE,
                StyleId::QUOTE,
                StyleId::NORMAL
            ]
        );
        assert_eq!(ps[2].text(), "heading");
    }

    #[test]
    fn code_blocks_are_one_paragraph() {
        let ps = paragraphs("```rust\nfn main() {\n\n    x\n}\n```\n\n    indented\n    code\n");
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].style, StyleId::CODE_BLOCK);
        assert_eq!(ps[0].text(), "fn main() {\n\n    x\n}");
        assert_eq!(ps[0].runs.len(), 1);
        assert_eq!(ps[1].text(), "indented\ncode");
        // Code in a quote stays code.
        assert_eq!(
            paragraphs("> ```\n> x\n> ```")[0].style,
            StyleId::CODE_BLOCK
        );
    }

    #[test]
    fn thematic_breaks_are_empty_rule_paragraphs() {
        let ps = paragraphs("a\n\n---\n\n***\n\nb");
        assert_eq!(ps.len(), 4);
        assert_eq!(ps[1].style, StyleId::HORIZONTAL_RULE);
        assert!(ps[1].is_empty());
        assert_eq!(ps[2].style, StyleId::HORIZONTAL_RULE);
    }

    #[test]
    fn every_list_gets_its_own_id_and_level() {
        let document = doc("- a\n  1. b\n  2. c\n- d\n  - e\n\n3. f\n");
        let ps: Vec<_> = document.paragraphs().map(|(_, p)| p.clone()).collect();
        let refs: Vec<_> = ps.iter().map(|p| p.list.unwrap()).collect();
        assert_eq!(
            refs.iter().map(|r| r.level).collect::<Vec<_>>(),
            [0, 1, 1, 0, 1, 0]
        );
        let ids: Vec<_> = refs.iter().map(|r| r.list.0).collect();
        assert_eq!(ids, [1, 2, 2, 1, 3, 4]);
        assert_eq!(document.list(ListId(1)).unwrap().kind, ListKind::Bullet);
        assert_eq!(document.list(ListId(2)).unwrap(), &ListDef::ordered(1));
        assert_eq!(document.list(ListId(4)).unwrap(), &ListDef::ordered(3));
    }

    #[test]
    fn continuation_paragraphs_are_indented() {
        let ps = paragraphs("1. first\n\n   more\n\n   - nested\n\n     deeper\n2. second\n");
        assert_eq!(ps.len(), 5);
        assert!(ps[0].list.is_some());
        assert_eq!(ps[1].list, None);
        assert_eq!(ps[1].props.indent_left, Some(21.0));
        assert_eq!(ps[2].list.unwrap().level, 1);
        assert_eq!(ps[3].props.indent_left, Some(42.0));
        assert_eq!(ps[4].list.unwrap().level, 0);
        assert_eq!(ps[4].text(), "second");
    }

    #[test]
    fn empty_items_and_items_starting_with_a_list_keep_a_paragraph() {
        let ps = paragraphs("- a\n-\n- - nested\n");
        assert_eq!(ps.len(), 4);
        assert_eq!(ps[1].text(), "");
        assert_eq!(ps[1].list.unwrap().level, 0);
        assert_eq!(ps[2].text(), "");
        assert_eq!(ps[2].list.unwrap().level, 0);
        assert_eq!(ps[3].text(), "nested");
        assert_eq!(ps[3].list.unwrap().level, 1);
    }

    #[test]
    fn deep_lists_are_capped() {
        let mut md = String::new();
        for depth in 0..11 {
            md.push_str(&" ".repeat(depth * 2));
            md.push_str("- x\n");
        }
        let imported = import(&md);
        let levels: Vec<u8> = imported
            .document
            .paragraphs()
            .map(|(_, p)| p.list.unwrap().level)
            .collect();
        assert_eq!(levels, [0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8]);
        assert_eq!(imported.warnings.len(), 1);
    }

    #[test]
    fn task_list_markers_stay_as_text() {
        assert_eq!(texts("- [ ] todo\n- [x] done\n"), ["☐ todo", "☑ done"]);
        assert_eq!(texts("- [ ] loose\n\n- [X] list\n"), ["☐ loose", "☑ list"]);
    }

    #[test]
    fn inline_formatting() {
        let ps = paragraphs("*i* **b** ~~s~~ `c` ***bi***");
        let italic = props(|p| p.italic = Some(true));
        let strike = props(|p| p.strikethrough = Some(true));
        let code = props(|p| p.style = Some(StyleId::INLINE_CODE));
        let both = props(|p| {
            p.bold = Some(true);
            p.italic = Some(true);
        });
        assert_eq!(
            ps[0].runs,
            [
                Run::styled("i", italic),
                Run::new(" "),
                Run::styled("b", bold()),
                Run::new(" "),
                Run::styled("s", strike),
                Run::new(" "),
                Run::styled("c", code),
                Run::new(" "),
                Run::styled("bi", both),
            ]
        );
    }

    #[test]
    fn links_and_code_inside_links() {
        let ps = paragraphs("[a **b**](http://x.com) [`c`](/y) <https://z.org>");
        let mut bold_link = link("http://x.com");
        bold_link.bold = Some(true);
        let mut code_link = link("/y");
        code_link.style = Some(StyleId::INLINE_CODE);
        assert_eq!(
            ps[0].runs,
            [
                Run::styled("a ", link("http://x.com")),
                Run::styled("b", bold_link),
                Run::new(" "),
                Run::styled("c", code_link),
                Run::new(" "),
                Run::styled("https://z.org", link("https://z.org")),
            ]
        );
    }

    #[test]
    fn tables_become_tables() {
        let imported = import("before\n\n| A | B |\n|---|:-:|\n| 1 | *2*<br>two |\n| 3 |\n\nafter");
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let doc = imported.document;
        let (_, table) = doc.tables().iter().next().unwrap();
        assert_eq!((table.rows.len(), table.columns.len()), (3, 2));
        assert!(table.rows[0].header && !table.rows[1].header);
        let found: Vec<(String, Option<(usize, usize)>)> = doc
            .paragraphs()
            .map(|(_, p)| {
                let cell = p
                    .cell
                    .and_then(|cell| doc.table(cell.table)?.cell_index(cell));
                (p.text(), cell)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("before".into(), None),
                ("A".into(), Some((0, 0))),
                ("B".into(), Some((0, 1))),
                ("1".into(), Some((1, 0))),
                ("2".into(), Some((1, 1))),
                ("two".into(), Some((1, 1))),
                ("3".into(), Some((2, 0))),
                (String::new(), Some((2, 1))),
                ("after".into(), None),
            ]
        );
        let cells: Vec<&Paragraph> = doc.paragraphs().map(|(_, p)| p).collect();
        assert_eq!(
            cells[4].runs[0],
            Run::styled("2", props(|p| p.italic = Some(true)))
        );
        // The centered column's cells are centered, the empty one too.
        assert_eq!(cells[4].props.alignment, Some(Alignment::Center));
        assert_eq!(cells[7].props.alignment, Some(Alignment::Center));
        assert_eq!(cells[3].props.alignment, None);
        assert_eq!(cells[3].props.space_after, Some(0.0));
    }

    #[test]
    fn images_become_alt_text() {
        let imported = import("![an *image*](a.png) and [![linked](b.png)](http://l) ![](c.png)");
        let (_, p) = imported.document.paragraphs().next().unwrap();
        assert_eq!(p.text(), "an image and linked ");
        assert_eq!(p.runs[0], Run::new("an image and "));
        assert_eq!(p.runs[1], Run::styled("linked", link("http://l")));
        assert_eq!(imported.warnings.len(), 1);
        assert!(imported.warnings[0].contains("图片"));
    }

    #[test]
    fn raw_html_is_literal_text() {
        let imported = import("<div>\n<b>x</b>\n</div>\n\na <span>b</span> c");
        assert_eq!(
            imported.document.plain_text(),
            "<div>\n<b>x</b>\n</div>\na <span>b</span> c"
        );
        assert_eq!(imported.warnings, [Warning::Html.message()]);
    }

    #[test]
    fn code_languages_are_reported_as_lost() {
        let imported = import("```rust\nfn main() {}\n```\n");
        assert_eq!(imported.document.plain_text(), "fn main() {}");
        assert_eq!(imported.warnings, [Warning::CodeLanguage.message()]);
        // A fence without a language, or an indented block, loses nothing.
        let imported = import("```\nplain\n```\n\n    indented\n");
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    }

    #[test]
    fn footnotes_become_text() {
        let imported = import("Text[^1] here.\n\n[^1]: The *note*.\n");
        assert_eq!(
            imported.document.plain_text(),
            "Text[^1] here.\n[^1]: The note."
        );
        assert_eq!(imported.warnings, [Warning::Footnote.message()]);
    }

    #[test]
    fn warnings_are_reported_once_each() {
        let imported = import("![a](x) ![b](y)\n\n<i>x</i> <b>y</b>\n\n`<i>`<i>z</i>");
        assert_eq!(
            imported.warnings,
            [Warning::Image.message(), Warning::Html.message()]
        );
    }

    #[test]
    fn front_matter_goes_into_metadata() {
        let imported = import(
            "---\ntitle: 我的文档\nauthor: Ann\ndescription: About it\nkeywords: [a, b]\ndate: 2024-01-01\n---\n# Body\n",
        );
        assert_eq!(
            imported.document.meta(),
            &Metadata {
                title: Some("我的文档".into()),
                author: Some("Ann".into()),
                subject: None,
                keywords: Some("a, b".into()),
                description: Some("About it".into()),
            }
        );
        assert_eq!(imported.document.plain_text(), "Body");
        assert_eq!(imported.warnings, [Warning::FrontMatter.message()]);
    }

    #[test]
    fn rules_in_the_middle_are_not_metadata() {
        let ps = paragraphs("para\n\n---\nkey: value\n---\n");
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[1].style, StyleId::HORIZONTAL_RULE);
        assert_eq!(ps[2].style, StyleId::heading(2));
    }

    #[test]
    fn line_endings_and_bom() {
        assert_eq!(
            texts("\u{feff}a\r\nb\r\n\r\n```\r\nx\r\n```\r\n"),
            ["a b", "x"]
        );
    }

    #[test]
    fn an_empty_document_has_one_paragraph() {
        let imported = import("");
        assert_eq!(imported.document.blocks().len(), 1);
        assert!(imported.warnings.is_empty());
    }
}
