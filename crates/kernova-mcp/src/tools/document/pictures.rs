//! Pictures.

use super::*;
use kernova_document::{
    IMAGE_CHAR, ImageData, ImageId, InlineImage, Paragraph, Run as TextRun, RunProps,
};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[Tool {
    name: "insert_image",
    title: "Insert a picture",
    description: "Inserts a picture from a file as a paragraph of its own. It is shown at its natural size, made smaller to fit between the margins or in its table cell, or at `width_cm` wide. Returns the new paragraph's id and the picture's id, such as img3, which Markdown can show again as ![](kernova:img3).",
    properties: || {
        json!({
            "path": { "type": "string", "description": "The picture file: PNG, JPEG, GIF, BMP or WebP. A relative path is taken from the directory kernova mcp runs in." },
            "after": id("Id of the paragraph to insert after, which puts the picture in its table cell if it is in one; a table id to insert after that table; or \"start\". Omit to add at the end."),
            "width_cm": { "type": "number", "description": "Width to show it at, in centimetres; the height follows." },
        })
    },
    required: &["path"],
    hints: Hints::EDIT,
    reach: Reach::ReadsFile,
    run: Run::Edit(insert_image),
}];

fn insert_image(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let data = args
        .str("data")?
        .ok_or_else(|| ToolError::new("`path` is required: the picture file to insert."))?;
    let bytes = kernova_document::base64::decode(data)
        .ok_or_else(|| ToolError::new("The picture data is not base64."))?;
    let picture = ImageData::from_bytes(bytes).ok_or_else(|| {
        ToolError::new("The file is not a picture Kernova knows; use PNG, JPEG, GIF, BMP or WebP.")
    })?;
    let place = insertion(doc, args.str("after")?)?;
    let (after, cell) = (place.after, place.cell);
    let width = match args.number("width_cm")? {
        Some(cm) if (0.1..=100.0).contains(&cm) => Some(cm as f32 * POINTS_PER_CM),
        Some(_) => return Err(ToolError::new("`width_cm` must be from 0.1 to 100.")),
        None => None,
    };
    // In a table cell, the picture fits the cell.
    let max_width = cell
        .and_then(|cell| {
            let table = doc.table(cell.table)?;
            let (_, column) = table.cell_index(cell)?;
            Some(table.columns[column].width - 10.8)
        })
        .unwrap_or_else(|| {
            let page = after.map_or(doc.page(), |after| doc.page_of(after));
            page.content_width()
        })
        .max(10.0);
    Ok(PreparedEdit::new(move |tx| {
        let mut shown = InlineImage::fitting(ImageId(0), &picture, max_width);
        if let Some(width) = width {
            shown.height *= width / shown.width;
            shown.width = width;
        }
        shown.image = tx.add_image(picture)?;
        let mut paragraph = Paragraph::new().with_run(TextRun::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(shown)),
                ..Default::default()
            },
        ));
        paragraph.cell = cell;
        let ids = tx.insert_paragraphs(after, vec![paragraph])?;
        Ok(json!({
            "inserted": id_strings(&ids),
            "image": shown.image.to_string(),
            "width_cm": cm(shown.width),
            "height_cm": cm(shown.height),
        }))
    }))
}
