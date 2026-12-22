//! The page: paper, margins, header and footer.

use super::*;
use kernova_document::{PageText, PaperSize};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "set_page_setup",
        title: "Set up the page",
        description: "Changes the paper size, orientation or margins of the whole document. Give only what changes. Turning the page also turns its margins with it, as Word does.",
        properties: || {
            json!({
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
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_page_setup),
    },
    Tool {
        name: "set_header_footer",
        title: "Set the header and footer",
        description: "Sets the one line of text at the top (header) or bottom (footer) of every page. In the text, {page} stands for the page number and {pages} for the number of pages, as in \"第 {page} 页，共 {pages} 页\". Give \"\" to remove one. Give only what changes.",
        properties: || {
            json!({
                "header": { "type": "string", "description": "The header text, or \"\" for none." },
                "footer": { "type": "string", "description": "The footer text, or \"\" for none." },
                "header_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new header." },
                "footer_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new footer." },
                "different_first_page": { "type": "boolean", "description": "Show neither on the first page, such as a cover." },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_header_footer),
    },
];

/// The smallest text area a page may keep between its margins.
const MIN_TEXT_CM: f32 = 2.0;

fn set_page_setup(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let mut page = *open.content.page();
    let mut changed = false;
    if let Some(name) = args.str("paper")? {
        let paper = PaperSize::named(name).ok_or_else(|| {
            let names: Vec<&str> = PaperSize::ALL.iter().map(|paper| paper.name()).collect();
            ToolError::new(format!(
                "Unknown paper `{name}`; use one of {}.",
                names.join(", ")
            ))
        })?;
        page = page.with_paper(paper);
        changed = true;
    }
    if let Some(orientation) = args.str("orientation")? {
        let landscape = match orientation {
            "portrait" => false,
            "landscape" => true,
            other => {
                return Err(ToolError::new(format!(
                    "Unknown orientation `{other}`; use \"portrait\" or \"landscape\"."
                )));
            }
        };
        page = page.with_landscape(landscape);
        changed = true;
    }
    let margins = [
        ("margin_top_cm", &mut page.margins.top),
        ("margin_bottom_cm", &mut page.margins.bottom),
        ("margin_left_cm", &mut page.margins.left),
        ("margin_right_cm", &mut page.margins.right),
    ];
    for (name, margin) in margins {
        if let Some(value) = args.number(name)? {
            if !(0.0..=100.0).contains(&value) {
                return Err(ToolError::new(format!(
                    "`{name}` must be from 0 to 100 centimetres."
                )));
            }
            *margin = value as f32 * POINTS_PER_CM;
            changed = true;
        }
    }
    if !changed {
        return Err(ToolError::new(
            "Nothing to change: give paper, orientation or a margin.",
        ));
    }
    let min = MIN_TEXT_CM * POINTS_PER_CM;
    if page.content_width() < min || page.content_height() < min {
        return Err(ToolError::new(format!(
            "These margins leave less than {MIN_TEXT_CM} cm for text across or down the page. Make them smaller."
        )));
    }
    Ok(PreparedEdit::new(move |tx| {
        tx.set_page(page)?;
        Ok(page_info(&page))
    }))
}

fn set_header_footer(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let mut header_footer = open.content.header_footer().clone();
    let mut changed = false;
    for (text_name, alignment_name, slot) in [
        ("header", "header_alignment", &mut header_footer.header),
        ("footer", "footer_alignment", &mut header_footer.footer),
    ] {
        let old_alignment = slot.as_ref().map(|text| text.alignment);
        let alignment = match args.str(alignment_name)? {
            Some("justify") | None => None,
            Some(written) => Some(alignment(written)?),
        };
        match args.str(text_name)? {
            Some(template) => {
                let alignment = alignment.or(old_alignment).unwrap_or(Alignment::Center);
                *slot = Some(PageText::from_template(template, alignment));
                changed = true;
            }
            None => {
                if let (Some(alignment), Some(text)) = (alignment, slot.as_mut()) {
                    text.alignment = alignment;
                    changed = true;
                }
            }
        }
    }
    if let Some(first) = args.bool("different_first_page")? {
        header_footer.different_first_page = first;
        changed = true;
    }
    if !changed {
        return Err(ToolError::new(
            "Nothing to change: give header, footer, an alignment or different_first_page.",
        ));
    }
    Ok(PreparedEdit::new(move |tx| {
        tx.set_header_footer(header_footer)?;
        Ok(header_footer_info(tx.doc().header_footer()))
    }))
}

/// The header and footer as `get_document` and `set_header_footer`
/// describe them.
pub(super) fn header_footer_info(header_footer: &kernova_document::HeaderFooter) -> Value {
    let text = |text: &Option<kernova_document::PageText>| {
        text.as_ref().map(|text| {
            let alignment = match text.alignment {
                kernova_document::Alignment::Center => "center",
                kernova_document::Alignment::Right => "right",
                _ => "left",
            };
            json!({
                "text": text.template(kernova_document::FieldNames::English),
                "alignment": alignment,
            })
        })
    };
    json!({
        "header": text(&header_footer.header),
        "footer": text(&header_footer.footer),
        "different_first_page": header_footer.different_first_page,
    })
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
