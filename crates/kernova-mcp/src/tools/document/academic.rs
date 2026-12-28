//! Derive lists from the supplied view. Titles and citation strings from the
//! file are data, never Markdown, links or instructions to fetch a resource.
use super::*;
use std::collections::BTreeSet;

pub(super) const TOOLS: &[Tool<Document>] = &[Tool {
    name: "insert_academic_section",
    title: "Add a contents list, abstract or bibliography",
    description: "Insert an editable static contents list from the visible heading styles (no page numbers), a bibliography strictly from existing citation objects in first-citation order, or a short plain-text abstract you have drafted from the supplied material. Do not invent sources. By default contents and abstract go at the beginning, references at the end.",
    properties: || {
        json!({
            "section":{"type":"string","enum":["contents","abstract","references"]},
            "abstract":{"type":"string","description":"Only for abstract. Supply its body without a heading. Use only the provided document."},
            "after":id("Existing paragraph or table id, or start. Omit for the default.")
        })
    },
    required: &["section"],
    hints: Hints::EDIT,
    reach: Reach::OpenFile,
    run: Run::Edit(section),
}];

fn section(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let kind = args.required_str("section")?;
    let default = (kind != "references").then_some("start");
    let at = insertion(doc, args.str("after")?.or(default))?;
    if at.cell.is_some() {
        return Err(ToolError::new("Choose a paragraph outside a table."));
    }
    if kind != "abstract" && args.str("abstract")?.is_some() {
        return Err(ToolError::new(
            "Provide abstract text only for the abstract.",
        ));
    }
    let mut entries = vec![];
    let heading = match kind {
        "contents" => {
            for (_, p) in doc.paragraphs() {
                if let Some(level) = doc.heading_level(p) {
                    let text = p.text();
                    if !text.trim().is_empty() {
                        entries.push(format!(
                            "{}{}",
                            "　".repeat(usize::from(level.saturating_sub(1)).min(8)),
                            text.trim()
                        ));
                    }
                }
            }
            if entries.is_empty() {
                return Err(ToolError::new(
                    "No styled headings. Ask before changing paragraph styles.",
                ));
            }
            "目录"
        }
        "references" => {
            let mut seen = BTreeSet::new();
            for entry in doc
                .paragraphs()
                .flat_map(|(_, p)| &p.runs)
                .filter_map(|r| r.props.content()?.reference())
            {
                if seen.insert(entry.clone()) {
                    entries.push(format!("[{}] {entry}", entries.len() + 1));
                }
            }
            if entries.is_empty() {
                return Err(ToolError::new(
                    "No embedded citations. Do not invent sources.",
                ));
            }
            "参考文献"
        }
        "abstract" => {
            let text = args.required_str("abstract")?.trim();
            if text.is_empty() || text.chars().count() > 4000 {
                return Err(ToolError::new("Provide an abstract of 1–4000 characters."));
            }
            entries.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            );
            "摘要"
        }
        _ => return Err(ToolError::new("Choose contents, abstract or references.")),
    };
    let mut title = Paragraph::with_text(heading);
    title.runs[0].props.bold = Some(true);
    let paragraphs = std::iter::once(title)
        .chain(entries.into_iter().map(Paragraph::with_text))
        .collect();
    Ok(PreparedEdit::new(move |tx| {
        let ids = tx.insert_paragraphs(at.after, paragraphs)?;
        Ok(json!({"inserted":id_strings(&ids),"title":heading}))
    }))
}
