//! Paragraphs written and read as Markdown, through `kernova-markdown`.

use kernova_document::{
    BlockId, Document, EditError, ImageData, ImageId, ListDef, ListId, ListRef, Paragraph, StyleId,
    StyleKind, Styles, TableDef, TableId, Tx,
};
use kernova_format::Card;
use kernova_markdown::ImageLink;
use std::collections::BTreeMap;

/// Paragraphs parsed from Markdown, still referring to the lists of the
/// scratch document they were parsed into.
pub(crate) struct Parsed {
    paragraphs: Vec<Paragraph>,
    lists: BTreeMap<ListId, ListDef>,
    images: BTreeMap<ImageId, ImageData>,
    tables: BTreeMap<TableId, TableDef>,
    pub(crate) warnings: Vec<String>,
}

impl Parsed {
    /// Whether the Markdown holds a table.
    pub(crate) fn has_table(&self) -> bool {
        self.paragraphs.iter().any(|p| p.cell.is_some())
    }

    /// Whether the Markdown starts with a table.
    pub(crate) fn starts_with_table(&self) -> bool {
        self.paragraphs.first().is_some_and(|p| p.cell.is_some())
    }

    fn list_kind(&self, list: ListId) -> Option<kernova_document::ListKind> {
        self.lists.get(&list).map(|def| def.kind)
    }
}

/// The link an image of the document is written with, and read back from:
/// `kernova:img3`.
fn image_link(image: ImageId) -> String {
    format!("kernova:{image}")
}

/// What a picture that Kernova drew stands for, such as a chart of a Word
/// file, for whoever cannot see it. Of any other picture nothing is known.
pub(crate) fn stands_for(doc: &Document, image: ImageId) -> &'static str {
    let card = doc.image(image).and_then(|image| Card::of(&image.bytes));
    card.map_or("", Card::name)
}

/// Parses Markdown written for `doc`, whose images it may name by their
/// `kernova:` links; `data:` URLs bring new pictures.
pub(crate) fn parse(markdown: &str, doc: &Document) -> Parsed {
    let load = |destination: &str| {
        let id: ImageId = destination.strip_prefix("kernova:")?.parse().ok()?;
        Some(doc.image(id)?.bytes.to_vec())
    };
    let imported = kernova_markdown::import_with(markdown, &load);
    let doc = imported.document;
    let mut paragraphs: Vec<Paragraph> = doc.paragraphs().map(|(_, p)| p.clone()).collect();
    // The paragraph the scratch document added after a table that ends it
    // is not part of the Markdown.
    let len = paragraphs.len();
    if len > 1 && paragraphs[len - 2].cell.is_some() && paragraphs[len - 1].is_empty() {
        paragraphs.pop();
    }
    Parsed {
        paragraphs,
        lists: doc.lists().clone(),
        images: doc.images().clone(),
        tables: doc.tables().clone(),
        warnings: imported.warnings,
    }
}

/// One paragraph as Markdown, with its heading, quote or list marker.
pub(crate) fn to_markdown(doc: &Document, paragraph: &Paragraph) -> String {
    let mut builder = Document::builder();
    builder.styles = doc.styles().clone();
    if let Some(list) = paragraph.list
        && let Some(def) = doc.list(list.list)
    {
        builder.lists.insert(list.list, def.clone());
    }
    builder.images = doc.images().clone();
    builder.push(paragraph.clone());
    let markdown = kernova_markdown::export_with(&builder.build(), &|image| ImageLink {
        text: stands_for(doc, image.image).to_owned(),
        to: image_link(image.image),
    });
    markdown.trim_end().to_owned()
}

/// Brings parsed paragraphs into the document: adds the built-in styles they
/// use that the document lacks, and defines their lists and tables. The
/// first list joins `join`, the list the paragraphs go next to, if both are
/// the same kind. Tables, whose Markdown gives no widths, are as wide as the
/// text between the margins of the page `beside` is on. Returns the paragraphs as the document can
/// hold them.
pub(crate) fn adopt(
    tx: &mut Tx<'_>,
    parsed: Parsed,
    join: Option<ListRef>,
    beside: Option<BlockId>,
) -> Result<Vec<Paragraph>, EditError> {
    let builtin = Styles::builtin();
    let mut lists: BTreeMap<ListId, ListId> = BTreeMap::new();
    if let Some(join) = join
        && let Some(first) = parsed.paragraphs.iter().find_map(|p| p.list)
        && tx.doc().list(join.list).map(|def| def.kind) == parsed.list_kind(first.list)
    {
        lists.insert(first.list, join.list);
    }
    // A picture the document has already is shown again, not copied.
    let mut images: BTreeMap<ImageId, ImageId> = BTreeMap::new();
    for (id, data) in parsed.images {
        let known = tx
            .doc()
            .images()
            .iter()
            .find(|(_, existing)| existing.bytes[..] == data.bytes[..])
            .map(|(known, _)| *known);
        let target = match known {
            Some(known) => known,
            None => tx.add_image(data)?,
        };
        images.insert(id, target);
    }
    let page = beside.map_or(tx.doc().page(), |id| tx.doc().page_of(id));
    let width = page.content_width();
    let mut tables: BTreeMap<TableId, TableId> = BTreeMap::new();
    for (id, mut table) in parsed.tables {
        let scale = width / table.width();
        for column in &mut table.columns {
            column.width *= scale;
        }
        tables.insert(id, tx.add_table(table)?);
    }
    let mut adopted = Vec::with_capacity(parsed.paragraphs.len());
    for mut paragraph in parsed.paragraphs {
        paragraph.cell = paragraph.cell.and_then(|mut cell| {
            cell.table = *tables.get(&cell.table)?;
            Some(cell)
        });
        for run in &mut paragraph.runs {
            if let Some(image) = &mut run.props.image
                && let Some(target) = images.get(&image.image)
            {
                image.image = *target;
            }
        }
        paragraph.style = adopt_style(tx, &builtin, &paragraph.style, StyleKind::Paragraph)?
            .unwrap_or(StyleId::NORMAL);
        for run in &mut paragraph.runs {
            if let Some(style) = run.props.style.take() {
                run.props.style = adopt_style(tx, &builtin, &style, StyleKind::Character)?;
            }
        }
        if let Some(list) = &mut paragraph.list {
            list.list = match lists.get(&list.list) {
                Some(id) => *id,
                None => {
                    let def = parsed
                        .lists
                        .get(&list.list)
                        .cloned()
                        .unwrap_or_else(ListDef::bullet);
                    let id = tx.define_list(def)?;
                    lists.insert(list.list, id);
                    id
                }
            };
        }
        adopted.push(paragraph);
    }
    Ok(adopted)
}

/// The style to use for `id`: the document's own, or the built-in one added
/// to the document, or `None` if neither is of the right kind.
fn adopt_style(
    tx: &mut Tx<'_>,
    builtin: &Styles,
    id: &StyleId,
    kind: StyleKind,
) -> Result<Option<StyleId>, EditError> {
    if let Some(style) = tx.doc().styles().get(id) {
        return Ok((style.kind == kind).then(|| id.clone()));
    }
    let Some(style) = builtin.get(id).filter(|style| style.kind == kind) else {
        return Ok(None);
    };
    let mut style = style.clone();
    let styles = tx.doc().styles();
    style.based_on = style.based_on.filter(|base| styles.contains(base));
    style.next = style.next.filter(|next| styles.contains(next));
    tx.set_style(style)?;
    Ok(Some(id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Origin, Style};

    #[test]
    fn paragraphs_read_as_markdown() {
        let doc = kernova_markdown::import("# 标题\n\n有 **加粗** 的正文\n\n- 一项\n").document;
        let markdown: Vec<String> = doc
            .paragraphs()
            .map(|(_, paragraph)| to_markdown(&doc, paragraph))
            .collect();
        assert_eq!(markdown, ["# 标题", "有 **加粗** 的正文", "- 一项"]);
    }

    #[test]
    fn adopting_adds_missing_styles_and_joins_the_neighbouring_list() {
        let mut builder = Document::builder();
        builder.styles = Styles::from(vec![Style::paragraph(StyleId::NORMAL, "Normal")]);
        let list = builder.add_list(ListDef::bullet());
        builder.push(Paragraph::with_text("existing").with_list(ListRef { list, level: 0 }));
        let mut doc = builder.build();
        let join = doc.paragraphs().next().and_then(|(_, p)| p.list);

        let parsed = parse("- joined\n\n## Heading\n\n1. new list\n", &doc);
        let (paragraphs, _) = doc
            .edit(Origin::Mcp, |tx| adopt(tx, parsed, join, None))
            .unwrap();
        assert_eq!(paragraphs[0].list, Some(ListRef { list, level: 0 }));
        assert_eq!(paragraphs[1].style, StyleId::heading(2));
        assert!(doc.styles().contains(&StyleId::heading(2)));
        let numbered = paragraphs[2].list.unwrap().list;
        assert_ne!(numbered, list);
        assert_eq!(
            doc.list(numbered).map(|def| def.kind),
            Some(kernova_document::ListKind::Ordered)
        );
    }
}
