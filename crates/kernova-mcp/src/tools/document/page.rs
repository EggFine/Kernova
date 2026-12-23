//! Sections and their pages: paper, margins, page numbers and where one
//! section ends and the next starts.

use super::headers::page_texts_info;
use super::*;
use kernova_document::{
    NumberFormat, PageSetup, PaperSize, Position, Section, SectionId, SectionSpan, SectionStart,
};
use serde_json::Map;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "set_page_setup",
        title: "Set up the page",
        description: "Changes the paper size, orientation or margins of the whole document, or of one section. Give only what changes. Turning the page also turns its margins with it, as Word does.",
        properties: || {
            json!({
                "section": section_input("Omit for the whole document."),
                "paper": {
                    "type": "string",
                    "enum": ["A4", "A3", "A5", "B5", "16开", "32开", "Letter", "Legal"],
                    "description": "Paper size. B5 is the ISO size, 17.6 × 25 cm.",
                },
                "orientation": { "type": "string", "enum": ["portrait", "landscape"] },
                "margin_top_cm": { "type": "number", "minimum": 0 },
                "margin_bottom_cm": { "type": "number", "minimum": 0 },
                "margin_left_cm": { "type": "number", "minimum": 0 },
                "margin_right_cm": { "type": "number", "minimum": 0 },
                "starts": starts_input("Where the section starts. Only with `section`, and not for the first one."),
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_page_setup),
    },
    Tool {
        name: "set_page_numbering",
        title: "Number the pages",
        description: "Sets what the page numbers of a section count from and how they are written, wherever {page} shows them; set_header_footer puts them on the pages. Usual for a report: the front matter in i, ii, iii, and the body from 1 again.",
        properties: || {
            json!({
                "section": section_input("Omit for the whole document, as if it were one section."),
                "first": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": MAX_PAGE_NUMBER,
                    "description": "The number of the section's first page.",
                },
                "continues": { "type": "boolean", "description": "true goes on from the section before instead." },
                "format": {
                    "type": "string",
                    "enum": NumberFormat::ALL.map(format_name),
                    "description": "How the numbers are written: decimal 1, decimalZero 01, decimalFullWidth １, numberInDash - 1 -, decimalEnclosedCircle ①, upperRoman I, lowerRoman i, upperLetter A, lowerLetter a, chineseCountingThousand 一, chineseLegalSimplified 壹, ideographTraditional 甲, ideographZodiac 子. chineseCounting is 一 as well, digit by digit from a hundred: 一○一.",
                },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_page_numbering),
    },
    Tool {
        name: "insert_section_break",
        title: "Start a new section",
        description: "Starts a new section at a paragraph, so that its pages can have their own paper, margins, headers and page numbers: a wide table on landscape pages, or a cover without a header, needs a section of its own. The new section starts out like the one it was in and shows its headers and footers. To make only some paragraphs landscape, start a section at the first of them and another after the last, then use set_page_setup on the one between.",
        properties: || {
            json!({
                "before": id("Id of the paragraph the new section starts with; for a table, that of its first one."),
                "starts": starts_input("Where the new section starts. Defaults to \"next_page\"."),
            })
        },
        required: &["before"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(insert_section_break),
    },
    Tool {
        name: "remove_section_break",
        title: "Join two sections",
        description: "Takes away the end of a section, so that its text joins the section after it and takes on that one's paper, margins, headers and page numbers, as deleting a section break does in Word.",
        properties: || json!({ "section": section_input("Any but the last one.") }),
        required: &["section"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(remove_section_break),
    },
];

/// The smallest text area a page may keep between its margins.
const MIN_TEXT_CM: f32 = 2.0;
/// The highest number a section can start at, as in Word.
const MAX_PAGE_NUMBER: u64 = 32767;

/// Where a section can start, by the names agents write.
const STARTS: [(SectionStart, &str); 4] = [
    (SectionStart::NextPage, "next_page"),
    (SectionStart::Continuous, "same_page"),
    (SectionStart::EvenPage, "even_page"),
    (SectionStart::OddPage, "odd_page"),
];

/// The argument that says which section.
pub(super) fn section_input(more: &str) -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "description": format!("Which section, counted from 1; get_document lists them. {more}"),
    })
}

fn starts_input(description: &str) -> Value {
    json!({
        "type": "string",
        "enum": STARTS.map(|(_, name)| name),
        "description": format!("{description} \"same_page\" starts right below the text before if both have the same paper, \"odd_page\" on the next right-hand page."),
    })
}

/// Where a section is to start, if an agent said.
fn starts(args: &Args) -> Result<Option<SectionStart>, ToolError> {
    let Some(written) = args.str("starts")? else {
        return Ok(None);
    };
    let found = STARTS.iter().find(|(_, name)| *name == written);
    found.map(|(start, _)| Some(*start)).ok_or_else(|| {
        let names = STARTS.map(|(_, name)| format!("\"{name}\"")).join(", ");
        ToolError::new(format!("Unknown start `{written}`; use one of {names}."))
    })
}

/// How Office files, and agents, name a number format.
fn format_name(format: NumberFormat) -> String {
    match json!(format) {
        Value::String(name) => name,
        other => other.to_string(),
    }
}

/// The section an agent named by its number, if it named one, as an index
/// into the document's.
pub(super) fn section_index(
    args: &Args,
    spans: &[SectionSpan],
) -> Result<Option<usize>, ToolError> {
    let Some(number) = args.integer("section", 1, u64::MAX)? else {
        return Ok(None);
    };
    let index = usize::try_from(number - 1).ok();
    let index = index.filter(|index| *index < spans.len()).ok_or_else(|| {
        ToolError::new(match spans.len() {
            1 => format!(
                "There is no section {number}: the document is one section. insert_section_break starts another."
            ),
            count => format!("There is no section {number}; the document has {count}."),
        })
    })?;
    Ok(Some(index))
}

/// The sections a tool acts on: the one an agent named, or all.
fn sections_named(args: &Args, doc: &Document) -> Result<Vec<(usize, SectionId)>, ToolError> {
    let spans = doc.section_spans();
    let named = section_index(args, &spans)?;
    let all = spans
        .iter()
        .enumerate()
        .map(|(index, span)| (index, span.id));
    Ok(all
        .filter(|(index, _)| named.is_none_or(|named| named == *index))
        .collect())
}

fn set_page_setup(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let sections = sections_named(args, doc)?;
    let starts = starts(args)?;
    if starts.is_some() {
        match (args.integer("section", 1, u64::MAX)?, sections[0].0) {
            (None, _) => {
                return Err(ToolError::new(
                    "`starts` needs `section`: say which section.",
                ));
            }
            (Some(_), 0) => {
                return Err(ToolError::new(
                    "The first section starts with the document; `starts` is for the ones after it.",
                ));
            }
            _ => {}
        }
    }
    let change = PageChange::from_args(args)?;
    if change.is_empty() && starts.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give paper, orientation, a margin or starts.",
        ));
    }
    let min = MIN_TEXT_CM * POINTS_PER_CM;
    let mut pages = Vec::with_capacity(sections.len());
    for (_, id) in sections {
        let section = doc.section(id).expect("the document's own");
        let page = change.apply(section.page);
        if page.content_width() < min || page.content_height() < min {
            return Err(ToolError::new(format!(
                "These margins leave less than {MIN_TEXT_CM} cm for text across or down the page. Make them smaller."
            )));
        }
        pages.push((id, page));
    }
    Ok(PreparedEdit::new(move |tx| {
        for (id, page) in pages {
            tx.update_section(id, |section| {
                section.page = page;
                section.start = starts.unwrap_or(section.start);
            })?;
        }
        Ok(json!({ "sections": sections_info(tx.doc()) }))
    }))
}

/// What `set_page_setup` is to change about pages.
#[derive(Default, PartialEq)]
struct PageChange {
    paper: Option<PaperSize>,
    landscape: Option<bool>,
    /// Top, bottom, left and right, in points.
    margins: [Option<f32>; 4],
}

impl PageChange {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let mut change = PageChange::default();
        if let Some(name) = args.str("paper")? {
            change.paper = Some(PaperSize::named(name).ok_or_else(|| {
                let names: Vec<&str> = PaperSize::ALL.iter().map(|paper| paper.name()).collect();
                ToolError::new(format!(
                    "Unknown paper `{name}`; use one of {}.",
                    names.join(", ")
                ))
            })?);
        }
        change.landscape = match args.str("orientation")? {
            None => None,
            Some("portrait") => Some(false),
            Some("landscape") => Some(true),
            Some(other) => {
                return Err(ToolError::new(format!(
                    "Unknown orientation `{other}`; use \"portrait\" or \"landscape\"."
                )));
            }
        };
        let names = [
            "margin_top_cm",
            "margin_bottom_cm",
            "margin_left_cm",
            "margin_right_cm",
        ];
        for (name, margin) in names.into_iter().zip(&mut change.margins) {
            *margin = match args.number(name)? {
                Some(value) if !(0.0..=100.0).contains(&value) => {
                    return Err(ToolError::new(format!(
                        "`{name}` must be from 0 to 100 centimetres."
                    )));
                }
                value => value.map(|value| value as f32 * POINTS_PER_CM),
            };
        }
        Ok(change)
    }

    fn is_empty(&self) -> bool {
        *self == PageChange::default()
    }

    fn apply(&self, mut page: PageSetup) -> PageSetup {
        if let Some(paper) = self.paper {
            page = page.with_paper(paper);
        }
        if let Some(landscape) = self.landscape {
            page = page.with_landscape(landscape);
        }
        let margins = &mut page.margins;
        let sides = [
            &mut margins.top,
            &mut margins.bottom,
            &mut margins.left,
            &mut margins.right,
        ];
        for (side, margin) in sides.into_iter().zip(self.margins) {
            *side = margin.unwrap_or(*side);
        }
        page
    }
}

fn set_page_numbering(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let sections = sections_named(args, doc)?;
    let whole = args.integer("section", 1, u64::MAX)?.is_none();
    let first = args.integer("first", 0, MAX_PAGE_NUMBER)?;
    let continues = args.bool("continues")?.unwrap_or(false);
    if continues && first.is_some() {
        return Err(ToolError::new(
            "Give either `first` or `continues`, not both.",
        ));
    }
    let first = (continues || first.is_some()).then_some(first.map(|first| first as u32));
    let format = match args.str("format")? {
        None => None,
        Some(written) => {
            let mut formats = NumberFormat::ALL.into_iter();
            let format = formats.find(|format| format_name(*format) == written);
            Some(format.ok_or_else(|| {
                let names = NumberFormat::ALL.map(format_name).join(", ");
                ToolError::new(format!("Unknown format `{written}`; use one of {names}."))
            })?)
        }
    };
    if first.is_none() && format.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give first, continues or format.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        for (index, id) in sections {
            tx.update_section(id, |section| {
                if let Some(first) = first {
                    // In a document as a whole, only its first page starts.
                    section.first_page_number = first.filter(|_| !whole || index == 0);
                }
                section.page_number_format = format.unwrap_or(section.page_number_format);
            })?;
        }
        Ok(json!({ "sections": sections_info(tx.doc()) }))
    }))
}

fn insert_section_break(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let before = paragraph_id(doc, args.required_str("before")?)?;
    let start = starts(args)?.unwrap_or_default();
    let Some(index) = doc.index_of(before) else {
        return Err(ToolError::new(format!(
            "{before} is in a header or footer; a section starts in the text of the document."
        )));
    };
    let table = doc.paragraph(before).and_then(|paragraph| paragraph.cell);
    let first = table.and_then(|cell| doc.table_blocks(cell.table));
    if first.is_some_and(|table| table.start != index || index == 0) {
        return Err(ToolError::new(format!(
            "{before} is in a table, where no section can start. Give the table's first paragraph, or the one after the table."
        )));
    }
    if doc
        .section_spans()
        .iter()
        .any(|span| span.blocks.start == index)
    {
        return Err(ToolError::new(format!(
            "A section starts at {before} already. set_page_setup changes where, with `starts`."
        )));
    }
    Ok(PreparedEdit::new(move |tx| {
        let first = tx.insert_section_break(Position::new(before, 0), start)?;
        let index = tx.doc().index_of(first.block).unwrap_or(0);
        let spans = tx.doc().section_spans();
        let section = spans.iter().position(|span| span.blocks.contains(&index));
        Ok(json!({
            "new_section": section.unwrap_or(0) + 1,
            "sections": sections_info(tx.doc()),
        }))
    }))
}

fn remove_section_break(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let spans = open.content.section_spans();
    let index =
        section_index(args, &spans)?.ok_or_else(|| ToolError::new("`section` is required."))?;
    let id = spans[index].id;
    if id == SectionId::LAST {
        return Err(ToolError::new(
            "The last section ends with the document. To join it with the one before, give that one's number.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        tx.remove_section_break(id)?;
        Ok(json!({ "sections": sections_info(tx.doc()) }))
    }))
}

/// The document's sections as `get_document` and the tools that change them
/// describe them.
pub(super) fn sections_info(doc: &Document) -> Value {
    let doc = &*tracked::seen(doc);
    let spans = doc.section_spans();
    let sections = spans.iter().enumerate().filter_map(|(index, span)| {
        let section = doc.section(span.id)?;
        let mut info = section_info(section, index);
        let ends = [span.blocks.start, span.blocks.end - 1];
        let [first, last] = ends.map(|at| json!(doc.blocks()[at].id.to_string()));
        info.insert("section".into(), json!(index + 1));
        info.insert("first_paragraph".into(), first);
        info.insert("last_paragraph".into(), last);
        let texts = page_texts_info(doc, &spans, index);
        if !texts.is_empty() {
            info.insert("header_footer".into(), Value::Object(texts));
        }
        Some(Value::Object(info))
    });
    sections.collect()
}

fn section_info(section: &Section, index: usize) -> Map<String, Value> {
    let mut info = Map::new();
    if index > 0 {
        let name = STARTS.iter().find(|(start, _)| *start == section.start);
        info.insert("starts".into(), json!(name.map(|(_, name)| name)));
    }
    info.insert("page".into(), page_info(&section.page));
    if let Some(first) = section.first_page_number {
        info.insert("first_page_number".into(), json!(first));
    }
    if section.page_number_format != NumberFormat::default() {
        info.insert(
            "page_number_format".into(),
            json!(section.page_number_format),
        );
    }
    info
}

/// The page setup as `get_document` and `set_page_setup` describe it.
pub(super) fn page_info(page: &kernova_document::PageSetup) -> Value {
    let margins = page.margins;
    json!({
        "paper": page.paper_size().map_or("custom", |paper| paper.name()),
        "orientation": if page.is_landscape() { "landscape" } else { "portrait" },
        "width_cm": cm(page.width),
        "height_cm": cm(page.height),
        "margins_cm": {
            "top": cm(margins.top),
            "bottom": cm(margins.bottom),
            "left": cm(margins.left),
            "right": cm(margins.right),
        },
    })
}
