//! Headers and footers, and the fields they show, such as page numbers.

use super::page::{section_index, section_input, sections_info};
use super::*;
use kernova_document::{
    Block, Field, FieldKind, FieldNames, PageEdge, PageKind, PageText, Paragraph, Position,
    RunProps, SectionSpan, StoryId,
};
use serde_json::Map;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "set_header_footer",
        title: "Set the header and footer",
        description: "Sets the text at the top (header) or bottom (footer) of the pages. In the text, {page} stands for the page number, {pages} for the number of pages, {section_pages} for that of the section and {section} for the section's number, as in \"第 {page} 页，共 {pages} 页\"; a \"\\n\" starts another line. The text keeps the look of the one it replaces. For another look, use the tools for paragraphs and characters with the ids get_document lists under `header_footer`. Give only what changes.",
        properties: || {
            json!({
                "section": section_input("Defaults to 1. A section shows the headers and footers of the section before until it gets its own, so setting those of section 1 is setting them for the document."),
                "pages": {
                    "type": "string",
                    "enum": KINDS.map(|(_, name)| name),
                    "description": "Which of the section's pages: \"usual\" (the default) for all that have none of their own, \"first\" for the first page, \"even\" for pages with an even number. Giving text for \"first\" or \"even\" makes those pages different.",
                },
                "header": { "type": "string", "description": "The header text, or \"\" for none." },
                "footer": { "type": "string", "description": "The footer text, or \"\" for none." },
                "header_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new header." },
                "footer_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new footer." },
                "same_as_previous": { "type": "boolean", "description": "true shows the header and footer of the section before again, in place of the section's own." },
                "different_first_page": { "type": "boolean", "description": "Whether the section's first page, such as a cover, has a header and footer of its own; it shows none until they are set with `pages` \"first\"." },
                "different_even_pages": { "type": "boolean", "description": "Whether pages with an even number have headers and footers of their own, in all sections, as in a book printed on both sides." },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_header_footer),
    },
    Tool {
        name: "insert_field",
        title: "Insert a page number",
        description: "Puts a page number, or another number the document works out, in a paragraph of the text or of a header or footer. It is shown in the formatting of the text before it and stays right as the document changes. In a paragraph's text it is the character U+FFFC, which read_paragraphs lists under `fields`.",
        properties: || {
            json!({
                "id": id("Id of the paragraph."),
                "after": { "type": "string", "description": "The text in the paragraph to put it right after; it must occur exactly once. \"\" puts it at the start. Omit to put it at the end." },
                "shows": {
                    "type": "string",
                    "enum": FieldKind::ALL.map(field_name),
                    "description": "The number of the page it is on, of pages in the document or in its section, or the number of its section.",
                },
            })
        },
        required: &["id", "shows"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(insert_field),
    },
];

/// The kinds of pages, by the names agents write.
const KINDS: [(PageKind, &str); 3] = [
    (PageKind::Usual, "usual"),
    (PageKind::First, "first"),
    (PageKind::Even, "even"),
];

const EDGES: [(PageEdge, &str, &str); 2] = [
    (PageEdge::Header, "header", "header_alignment"),
    (PageEdge::Footer, "footer", "footer_alignment"),
];

/// How agents name a field: as a template does, without its braces.
pub(super) fn field_name(field: FieldKind) -> &'static str {
    FieldNames::English
        .of(field)
        .trim_matches(|c| matches!(c, '{' | '}'))
}

fn set_header_footer(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let spans = doc.section_spans();
    let index = section_index(args, &spans)?.unwrap_or(0);
    let section = spans[index].id;
    let kind = match args.str("pages")? {
        None => PageKind::Usual,
        Some(written) => {
            let found = KINDS.iter().find(|(_, name)| *name == written);
            let found = found.ok_or_else(|| {
                ToolError::new(format!(
                    "Unknown pages `{written}`; use \"usual\", \"first\" or \"even\"."
                ))
            });
            found?.0
        }
    };
    let linked = args.bool("same_as_previous")?;
    if linked.is_some() && index == 0 {
        return Err(ToolError::new(
            "Section 1 has no section before it; `same_as_previous` is for the ones after it.",
        ));
    }
    if linked == Some(false) {
        return Err(ToolError::new(
            "Give the section a header or footer of its own by setting its text, not `same_as_previous`.",
        ));
    }
    let mut new = Vec::new();
    for (edge, text_name, alignment_name) in EDGES {
        let shown = doc.page_story(&spans, index, edge, kind);
        let own = doc.section(section).and_then(|s| s.stories(edge).get(kind));
        let alignment = args.str(alignment_name)?.map(alignment).transpose()?;
        let paragraphs = match args.str(text_name)? {
            Some(text) => paragraphs(doc, edge, shown, text, alignment),
            None if alignment.is_some() => match shown {
                Some(story) => aligned(doc, story, alignment),
                None => continue,
            },
            None => continue,
        };
        new.push((edge, own, paragraphs));
    }
    if linked.is_some() && !new.is_empty() {
        return Err(ToolError::new(
            "Give either `same_as_previous` or a text and its alignment, not both.",
        ));
    }
    let different = |name: &str, is: PageKind| -> Result<Option<bool>, ToolError> {
        let given = args.bool(name)?;
        Ok(given.or((kind == is && !new.is_empty()).then_some(true)))
    };
    let first = different("different_first_page", PageKind::First)?;
    let even = different("different_even_pages", PageKind::Even)?;
    if new.is_empty() && linked.is_none() && first.is_none() && even.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give header, footer, an alignment, same_as_previous, different_first_page or different_even_pages.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        for (edge, own, paragraphs) in new {
            // What the first section shows nothing of needs no header.
            let nothing = paragraphs.iter().all(Paragraph::is_empty);
            if nothing && index == 0 {
                tx.update_section(section, |section| {
                    *section.stories_mut(edge).get_mut(kind) = None;
                })?;
                continue;
            }
            match own {
                Some(story) => replace_story(tx, story, paragraphs)?,
                None => {
                    tx.add_page_story(section, edge, kind, paragraphs)?;
                }
            }
        }
        if linked.is_some() {
            tx.update_section(section, |section| {
                for (edge, ..) in EDGES {
                    *section.stories_mut(edge).get_mut(kind) = None;
                }
            })?;
        }
        if let Some(first) = first {
            tx.update_section(section, |section| section.different_first_page = first)?;
        }
        if let Some(even) = even {
            tx.update_settings(|settings| settings.different_even_pages = even)?;
        }
        Ok(json!({
            "different_even_pages": tx.doc().settings().different_even_pages,
            "sections": sections_info(tx.doc()),
        }))
    }))
}

/// The paragraphs of a header or footer that says `text`, one for each line,
/// looking like the one that is there.
fn paragraphs(
    doc: &Document,
    edge: PageEdge,
    shown: Option<StoryId>,
    text: &str,
    alignment: Option<Alignment>,
) -> Vec<Paragraph> {
    let first = shown
        .and_then(|story| doc.story(story)?.first()?.as_paragraph())
        // A table's text would come without its table.
        .filter(|paragraph| paragraph.cell.is_none());
    let props = first.map_or_else(RunProps::default, |p| RunProps {
        field: None,
        image: None,
        link: None,
        ..p.runs
            .first()
            .map(|run| run.props.clone())
            .unwrap_or_default()
    });
    let lines = text.replace("\r\n", "\n");
    lines
        .split('\n')
        .map(|line| {
            let line = PageText::from_template(line, Alignment::Center);
            let style = kernova_document::Styles::page_text(edge).id;
            let mut paragraph = line.to_paragraph(style);
            if let Some(first) = first {
                paragraph.style = first.style.clone();
                paragraph.props = first.props.clone();
            }
            if alignment.is_some() {
                paragraph.props.alignment = alignment;
            }
            for run in &mut paragraph.runs {
                let field = run.props.field;
                run.props = RunProps {
                    field,
                    ..props.clone()
                };
            }
            paragraph
        })
        .collect()
}

/// The paragraphs of a header or footer with another alignment.
fn aligned(doc: &Document, story: StoryId, alignment: Option<Alignment>) -> Vec<Paragraph> {
    let blocks = doc.story(story).unwrap_or_default().iter();
    blocks
        .filter_map(Block::as_paragraph)
        .map(|paragraph| {
            let mut paragraph = paragraph.clone();
            paragraph.props.alignment = alignment;
            paragraph
        })
        .collect()
}

/// Puts other paragraphs in a header or footer, whose first keeps its id.
fn replace_story(
    tx: &mut Tx<'_>,
    story: StoryId,
    paragraphs: Vec<Paragraph>,
) -> Result<(), EditError> {
    let old: Vec<BlockId> = {
        let blocks = tx.doc().story(story).unwrap_or_default();
        blocks.iter().map(|block| block.id).collect()
    };
    let mut new = paragraphs.into_iter();
    let keep = old.first().copied();
    let same_kind = keep
        .and_then(|id| tx.doc().paragraph(id))
        .is_some_and(|paragraph| paragraph.cell.is_none());
    if let Some(keep) = keep.filter(|_| same_kind) {
        if let Some(first) = new.next() {
            tx.update_paragraph(keep, |paragraph| *paragraph = first)?;
        }
        tx.insert_paragraphs(Some(keep), new.collect())?;
        for id in &old[1..] {
            tx.remove_block(*id)?;
        }
    } else {
        tx.insert_paragraphs(old.last().copied(), new.collect())?;
        for id in &old {
            tx.remove_block(*id)?;
        }
    }
    Ok(())
}

/// The headers and footers a section shows, by the kind of page and then
/// `header` or `footer`, as `get_document` describes them.
pub(super) fn page_texts_info(
    doc: &Document,
    spans: &[SectionSpan],
    index: usize,
) -> Map<String, Value> {
    let mut texts = Map::new();
    let Some(section) = doc.section(spans[index].id) else {
        return texts;
    };
    for (kind, name) in KINDS {
        let used = match kind {
            PageKind::Usual => true,
            PageKind::First => section.different_first_page,
            PageKind::Even => doc.settings().different_even_pages,
        };
        if !used {
            continue;
        }
        let mut shown = Map::new();
        for (edge, edge_name, _) in EDGES {
            let Some(story) = doc.page_story(spans, index, edge, kind) else {
                continue;
            };
            let own = section.stories(edge).get(kind).is_some();
            if let Some(mut info) = page_text_info(doc, story) {
                if !own {
                    info["same_as_previous"] = json!(true);
                }
                shown.insert(edge_name.into(), info);
            }
        }
        // A page that is different but shows nothing is worth telling.
        if !shown.is_empty() || kind != PageKind::Usual {
            texts.insert(name.into(), Value::Object(shown));
        }
    }
    texts
}

fn page_text_info(doc: &Document, story: StoryId) -> Option<Value> {
    let blocks = doc.story(story)?.iter();
    let paragraphs: Vec<(BlockId, &Paragraph)> = blocks
        .filter_map(|block| Some((block.id, block.as_paragraph()?)))
        .collect();
    let texts = paragraphs
        .iter()
        .map(|(_, paragraph)| PageText::of_paragraph(doc, paragraph));
    let lines: Vec<String> = texts
        .clone()
        .map(|text| text.template(FieldNames::English))
        .collect();
    let alignment = match texts.into_iter().next()?.alignment {
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
        Alignment::Justify => "justify",
    };
    let ids: Vec<BlockId> = paragraphs.iter().map(|(id, _)| *id).collect();
    Some(json!({
        "text": lines.join("\n"),
        "alignment": alignment,
        "paragraphs": id_strings(&ids),
    }))
}

fn insert_field(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let id = paragraph_id(doc, args.required_str("id")?)?;
    let shows = args.required_str("shows")?;
    let kind = FieldKind::ALL
        .into_iter()
        .find(|kind| field_name(*kind) == shows)
        .ok_or_else(|| {
            let names = FieldKind::ALL.map(field_name).join(", ");
            ToolError::new(format!("Unknown field `{shows}`; use one of {names}."))
        })?;
    let offset = match args.str("after")? {
        None => doc.paragraph(id).map_or(0, Paragraph::len),
        Some("") => 0,
        Some(after) => find_exact(doc, Some(id), after, false)?[0].1[0].end,
    };
    Ok(PreparedEdit::new(move |tx| {
        tx.insert_field(Position::new(id, offset), Field::from(kind))?;
        let paragraph = tx.doc().paragraph(id).cloned().unwrap_or_default();
        let text = PageText::of_paragraph(tx.doc(), &paragraph);
        Ok(json!({
            "id": id.to_string(),
            "text": text.template(FieldNames::English),
        }))
    }))
}
