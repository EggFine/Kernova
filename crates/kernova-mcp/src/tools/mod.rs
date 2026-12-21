//! The document tools: their MCP definitions, and checking a call against
//! the open document.
//!
//! A call is answered in two parts. [`prepare`] reads the document, checks
//! the arguments and works out what to do; it never changes anything, so a
//! bad call is refused with a [`ToolError`] the agent can act on. A reading
//! tool is then done. An editing tool returns a [`PreparedEdit`], which the
//! window applies in one transaction right away, so the positions it worked
//! out still hold.
//!
//! Paragraphs are addressed by their stable [`BlockId`], written `b12`.
//! Offsets shown to agents count characters, not bytes.

mod edit;
mod markdown;
mod read;
mod text;

use kernova_document::{BlockId, CellRef, Document, EditError, Range, TableId, Tx};
use serde_json::{Map, Value, json};
use std::fmt;

/// The open document as the tools see it: its content, the person's
/// selection and the file it belongs to.
pub struct DocumentContext<'a> {
    document: &'a Document,
    selection: Range,
    file_name: Option<String>,
    modified: bool,
    headless: bool,
}

impl<'a> DocumentContext<'a> {
    /// A document with the given selection, not saved to a file.
    pub fn new(document: &'a Document, selection: Range) -> Self {
        DocumentContext {
            document,
            selection,
            file_name: None,
            modified: false,
            headless: false,
        }
    }

    /// Whether the document is the headless one of `kernova mcp`, which no
    /// window shows, rather than the one open in the Kernova window.
    pub fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// The name of the file the document was opened from or saved to.
    pub fn file_name(mut self, file_name: Option<String>) -> Self {
        self.file_name = file_name;
        self
    }

    /// Whether the document has changes that are not saved yet.
    pub fn modified(mut self, modified: bool) -> Self {
        self.modified = modified;
        self
    }
}

/// A tool call checked against the document.
pub enum Prepared {
    /// The answer of a tool that only reads.
    Read(Value),
    /// The change an editing tool makes.
    Edit(PreparedEdit),
    /// Undo the last change, if an agent made it.
    Undo,
    /// Write the document as PDF to `path`, which is absolute and free to
    /// write: [`check_pdf_target`] passed.
    ExportPdf { path: std::path::PathBuf },
}

/// Refuses a PDF path that is not absolute, does not end in .pdf, or names a
/// file already there when `overwrite` is false.
pub fn check_pdf_target(path: &std::path::Path, overwrite: bool) -> Result<(), ToolError> {
    let is_pdf = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        return Err(ToolError::new("`path` must end in .pdf."));
    }
    if !path.is_absolute() {
        return Err(ToolError::new(format!(
            "{} is not an absolute path.",
            path.display()
        )));
    }
    if path.exists() && !overwrite {
        return Err(ToolError::new(format!(
            "{} already exists. Pass overwrite: true to replace it.",
            path.display()
        )));
    }
    Ok(())
}

/// The answer of `export_pdf` once the file is written.
pub fn pdf_exported(path: &std::path::Path, pages: Option<usize>) -> Value {
    match pages {
        Some(pages) => json!({ "exported": path.display().to_string(), "pages": pages }),
        None => json!({ "exported": path.display().to_string() }),
    }
}

type Apply = Box<dyn FnOnce(&mut Tx<'_>) -> Result<Value, EditError>>;

/// An edit worked out by [`prepare`], waiting to be applied.
pub struct PreparedEdit(Apply);

impl PreparedEdit {
    fn new(apply: impl FnOnce(&mut Tx<'_>) -> Result<Value, EditError> + 'static) -> Self {
        PreparedEdit(Box::new(apply))
    }

    /// Makes the edit and returns the tool's answer. Apply it to the
    /// document it was prepared against before anything else changes it.
    pub fn apply(self, tx: &mut Tx<'_>) -> Result<Value, EditError> {
        (self.0)(tx)
    }
}

/// Why a tool call was refused. The message is written for the agent that
/// made the call, saying what to do instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError(String);

impl ToolError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        ToolError(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ToolError {}

/// Checks a call to `tool` against the document and works out its answer
/// or its edit. Changes nothing.
pub fn prepare(
    tool: &str,
    arguments: &Value,
    context: &DocumentContext<'_>,
) -> Result<Prepared, ToolError> {
    let args = Args::new(arguments)?;
    let answer = |answer: Result<Value, ToolError>| answer.map(Prepared::Read);
    let change = |edit: Result<PreparedEdit, ToolError>| edit.map(Prepared::Edit);
    match tool {
        "get_document" => answer(read::get_document(&args, context)),
        "read_paragraphs" => answer(read::read_paragraphs(&args, context)),
        "search" => answer(read::search(&args, context)),
        "read_table" => answer(read::read_table(&args, context)),
        "get_selection" => answer(read::get_selection(&args, context)),
        "insert_paragraphs" => change(edit::insert_paragraphs(&args, context)),
        "replace_paragraph" => change(edit::replace_paragraph(&args, context)),
        "replace_text" => change(edit::replace_text(&args, context)),
        "delete_paragraphs" => change(edit::delete_paragraphs(&args, context)),
        "set_paragraph_format" => change(edit::set_paragraph_format(&args, context)),
        "format_text" => change(edit::format_text(&args, context)),
        "set_page_setup" => change(edit::set_page_setup(&args, context)),
        "set_header_footer" => change(edit::set_header_footer(&args, context)),
        "insert_image" => change(edit::insert_image(&args, context)),
        "edit_table" => change(edit::edit_table(&args, context)),
        "undo" => {
            args.allow(&[])?;
            Ok(Prepared::Undo)
        }
        "export_pdf" => {
            args.allow(&["path", "overwrite"])?;
            let path = std::path::PathBuf::from(args.required_str("path")?.trim());
            check_pdf_target(&path, args.bool("overwrite")?.unwrap_or(false))?;
            Ok(Prepared::ExportPdf { path })
        }
        // The headless document answers these itself; in the window the
        // person opens and saves files.
        "open_document" | "new_document" | "save_document" => Err(ToolError::new(IN_WINDOW)),
        _ => Err(ToolError::new(format!("There is no tool named `{tool}`."))),
    }
}

const IN_WINDOW: &str = "In the Kernova window the user opens and saves files; ask them to. To work on files without the window, start `kernova mcp --headless`.";

/// Whether `tool` is one of the tools in [`definitions`].
pub fn is_tool(tool: &str) -> bool {
    definitions()
        .iter()
        .any(|definition| definition["name"] == tool)
}

/// Whether `tool` only reads the document, so that its answer shows what
/// the document holds.
pub fn is_read(tool: &str) -> bool {
    definitions().iter().any(|definition| {
        definition["name"] == tool && definition["annotations"]["readOnlyHint"] == true
    })
}

/// The tools in the form of MCP's `tools/list` answer.
pub fn definitions() -> Vec<Value> {
    let id = |description: &str| json!({ "type": "string", "description": description });
    let ids = |description: &str| {
        json!({
            "type": "array",
            "items": { "type": "string" },
            "minItems": 1,
            "description": description,
        })
    };
    let markdown_input = json!({
        "type": "string",
        "description": "Markdown: # to ###### headings, - and 1. list items, > quotes, ``` code blocks, --- rules, **bold**, *italic*, ~~strikethrough~~, `code`, [links](url), images: ![](kernova:img3) shows a picture the document has, ![](data:image/png;base64,...) a new one, and GitHub tables (| a | b |, then | --- | --- |), whose first row becomes a heading row and where <br> starts a new paragraph within a cell. Each other block becomes one paragraph.",
    });
    let all = json!({
        "type": "boolean",
        "description": "Act on every occurrence instead of requiring exactly one. Defaults to false.",
    });
    vec![
        tool(
            "get_document",
            "Get document overview",
            "Describes the document open in Kernova: its file name, whether it has unsaved changes, the page setup (paper, orientation, size and margins in centimetres), its header and footer, how many paragraphs it has, the outline of its headings with their paragraph ids, its tables with their size and first paragraph, and the paragraph styles it defines. Call this first.",
            json!({}),
            &[],
            Hints::READ,
        ),
        tool(
            "read_paragraphs",
            "Read paragraphs",
            "Reads paragraphs in document order with their ids, styles and list membership: the list's kind, the item's nesting level and, in a numbered list, its number. A picture in text is the character U+FFFC, and the paragraph lists its pictures under `images`. A paragraph in a table names its `cell`: the table id, and the row and column from 0; read_table shows a table as a grid. Text is plain by default; with format \"markdown\" each paragraph is given as Markdown on its own, which shows bold, italic, links and inline code, and list items without their nesting. The answer's `next` is the id to continue reading from.",
            json!({
                "from": id("Id of the first paragraph to read, such as \"b12\". Omit to start at the beginning."),
                "count": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": read::MAX_READ,
                    "description": format!("How many paragraphs to read. Defaults to {}.", read::DEFAULT_READ),
                },
                "format": {
                    "type": "string",
                    "enum": ["text", "markdown"],
                    "description": "\"text\" (the default) or \"markdown\".",
                },
            }),
            &[],
            Hints::READ,
        ),
        tool(
            "search",
            "Search the document",
            "Finds text in the document and lists the paragraphs that contain it, each with the text around the match.",
            json!({
                "query": { "type": "string", "description": "The text to find." },
                "case_sensitive": {
                    "type": "boolean",
                    "description": "Match upper and lower case exactly. Defaults to false.",
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": read::MAX_MATCHES,
                    "description": format!("The most matches to list. Defaults to {}.", read::DEFAULT_MATCHES),
                },
            }),
            &["query"],
            Hints::READ,
        ),
        tool(
            "read_table",
            "Read a table",
            "Reads a table as a grid: for each row whether it is a heading row, and for each cell its text and the ids of its paragraphs, which the paragraph tools change. A merged cell gives its row_span and column_span, and the cells it covers name it as merged_into. Also gives the table's size, borders and column widths in centimetres.",
            json!({
                "table": id("Id of the table, such as \"t1\", from get_document or a paragraph's `cell`."),
                "from_row": { "type": "integer", "minimum": 0, "description": "The first row to read, from 0. Defaults to 0." },
                "rows": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": read::MAX_TABLE_ROWS,
                    "description": "How many rows to read. Defaults to all, up to 200.",
                },
            }),
            &["table"],
            Hints::READ,
        ),
        tool(
            "get_selection",
            "Get the user's selection",
            "Returns the text the user has selected in Kernova, or where the cursor is if nothing is selected, together with the whole paragraphs it touches. Use it when the user speaks of \"this\", \"the selection\" or \"here\".",
            json!({}),
            &[],
            Hints::READ,
        ),
        tool(
            "insert_paragraphs",
            "Insert paragraphs",
            "Inserts new paragraphs written in Markdown, which may hold tables. List items join a list of the same kind just before them. After a paragraph in a table cell, the new paragraphs go into that cell. Returns the ids of the new paragraphs.",
            json!({
                "markdown": markdown_input.clone(),
                "after": id("Id of the paragraph to insert after, a table id such as \"t1\" to insert after that table, or \"start\" to insert at the beginning. Omit to add at the end."),
            }),
            &["markdown"],
            Hints::EDIT,
        ),
        tool(
            "replace_paragraph",
            "Replace a paragraph",
            "Replaces one paragraph with content written in Markdown, which may be several paragraphs, or a table outside tables. In a table cell, the content stays in the cell. The first paragraph keeps the paragraph's id, and its alignment and spacing if its style stays the same. Fonts, colors and sizes not expressible in Markdown are lost; for a change inside a paragraph use replace_text, which keeps them.",
            json!({
                "id": id("Id of the paragraph to replace, such as \"b12\"."),
                "markdown": markdown_input,
            }),
            &["id", "markdown"],
            Hints::DESTRUCTIVE,
        ),
        tool(
            "replace_text",
            "Replace text",
            "Replaces exact text, keeping the formatting of the text it replaces. The text must occur exactly once in the paragraph given by `id`, or in the whole document without one, unless `all` is true. A \"\\n\" in `replace` is a line break inside the paragraph; use replace_paragraph to make new paragraphs.",
            json!({
                "find": { "type": "string", "description": "The exact text to replace, within one paragraph." },
                "replace": { "type": "string", "description": "The new text. Empty to delete." },
                "id": id("Id of the one paragraph to search. Omit to search the whole document."),
                "all": all.clone(),
            }),
            &["find", "replace"],
            Hints::EDIT,
        ),
        tool(
            "delete_paragraphs",
            "Delete paragraphs",
            "Deletes whole paragraphs. A document keeps at least one paragraph. Deleting every paragraph of a table deletes the table; a table cell keeps one paragraph, so deleting all of a cell's paragraphs empties its first one.",
            json!({ "ids": ids("Ids of the paragraphs to delete.") }),
            &["ids"],
            Hints::DESTRUCTIVE,
        ),
        tool(
            "set_paragraph_format",
            "Format paragraphs",
            "Changes the style, alignment, indents, spacing or list membership of whole paragraphs. Give only what changes. read_paragraphs shows a paragraph's own formatting under `paragraph_format`, with the same names. Indents are counted in characters of the paragraph's style, as Chinese Word counts them: a first-line indent of 2 is the usual one for Chinese body text.",
            json!({
                "ids": ids("Ids of the paragraphs to change."),
                "style": {
                    "type": "string",
                    "description": "A paragraph style id from get_document, such as \"Normal\", \"Title\", \"Heading1\" to \"Heading6\", \"Quote\" or \"CodeBlock\".",
                },
                "alignment": { "type": "string", "enum": ["left", "center", "right", "justify"] },
                "list": {
                    "type": "string",
                    "enum": ["bullet", "numbered", "none"],
                    "description": "Make the paragraphs items of a bulleted or numbered list, joining such a list just before them, or take them out of their list.",
                },
                "list_level": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": kernova_document::MAX_LIST_LEVEL,
                    "description": "Nesting level of list items, from 0.",
                },
                "indent_left_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "Where the paragraph's lines start, after the first, in characters from the margin.",
                },
                "indent_right_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "How far the lines end before the right margin, in characters.",
                },
                "first_line_indent_chars": {
                    "type": "number",
                    "minimum": -100,
                    "maximum": 100,
                    "description": "How far the first line starts right of the others, in characters; negative for a hanging indent, 0 for none.",
                },
                "space_before_pt": { "type": "number", "minimum": 0, "maximum": 1584, "description": "Space above the paragraph, in points." },
                "space_after_pt": { "type": "number", "minimum": 0, "maximum": 1584, "description": "Space below the paragraph, in points." },
                "line_spacing": {
                    "type": "number",
                    "minimum": 0.25,
                    "maximum": 10,
                    "description": "Line spacing as a multiple of single spacing, such as 1, 1.5 or 2. Give at most one of line_spacing, exact_line_spacing_pt and min_line_spacing_pt.",
                },
                "exact_line_spacing_pt": { "type": "number", "minimum": 1, "maximum": 1584, "description": "Each line exactly this tall, in points (Word's 固定值)." },
                "min_line_spacing_pt": { "type": "number", "minimum": 1, "maximum": 1584, "description": "Each line at least this tall, in points (Word's 最小值)." },
                "page_break_before": { "type": "boolean", "description": "Start the paragraph on a new page." },
                "keep_with_next": { "type": "boolean", "description": "Keep the paragraph on the same page as the next one." },
            }),
            &["ids"],
            Hints::IDEMPOTENT,
        ),
        tool(
            "format_text",
            "Format text",
            "Changes character formatting in one paragraph: of `text` within it, which must occur once unless `all` is true, or of the whole paragraph when `text` is omitted. Set only the properties to change.",
            json!({
                "id": id("Id of the paragraph."),
                "text": { "type": "string", "description": "The exact text to format. Omit to format the whole paragraph." },
                "all": all,
                "bold": { "type": "boolean" },
                "italic": { "type": "boolean" },
                "underline": { "type": "boolean" },
                "strikethrough": { "type": "boolean" },
                "vertical_align": {
                    "type": "string",
                    "enum": ["superscript", "subscript", "baseline"],
                    "description": "Superscript or subscript, or \"baseline\" for neither.",
                },
                "color": {
                    "type": "string",
                    "description": "Text color as \"#RRGGBB\", or \"\" to use the style's color.",
                },
                "font_size": {
                    "type": "number",
                    "description": "Font size in points, or 0 to use the style's size.",
                },
                "link": {
                    "type": "string",
                    "description": "Make the text a hyperlink to this full address, such as \"https://example.com\" or \"mailto:ada@example.com\", or \"\" to make it plain text again.",
                },
            }),
            &["id"],
            Hints::IDEMPOTENT,
        ),
        tool(
            "set_page_setup",
            "Set up the page",
            "Changes the paper size, orientation or margins of the whole document. Give only what changes. Turning the page also turns its margins with it, as Word does.",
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
            }),
            &[],
            Hints::IDEMPOTENT,
        ),
        tool(
            "set_header_footer",
            "Set the header and footer",
            "Sets the one line of text at the top (header) or bottom (footer) of every page. In the text, {page} stands for the page number and {pages} for the number of pages, as in \"第 {page} 页，共 {pages} 页\". Give \"\" to remove one. Give only what changes.",
            json!({
                "header": { "type": "string", "description": "The header text, or \"\" for none." },
                "footer": { "type": "string", "description": "The footer text, or \"\" for none." },
                "header_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new header." },
                "footer_alignment": { "type": "string", "enum": ["left", "center", "right"], "description": "Defaults to center for a new footer." },
                "different_first_page": { "type": "boolean", "description": "Show neither on the first page, such as a cover." },
            }),
            &[],
            Hints::IDEMPOTENT,
        ),
        tool(
            "insert_image",
            "Insert a picture",
            "Inserts a picture from a file as a paragraph of its own. It is shown at its natural size, made smaller to fit between the margins or in its table cell, or at `width_cm` wide. Returns the new paragraph's id and the picture's id, such as img3, which Markdown can show again as ![](kernova:img3).",
            json!({
                "path": { "type": "string", "description": "The picture file: PNG, JPEG, GIF, BMP or WebP. A relative path is taken from the directory kernova mcp runs in." },
                "after": id("Id of the paragraph to insert after, which puts the picture in its table cell if it is in one; a table id to insert after that table; or \"start\". Omit to add at the end."),
                "width_cm": { "type": "number", "description": "Width to show it at, in centimetres; the height follows." },
            }),
            &["path"],
            Hints::EDIT,
        ),
        tool(
            "edit_table",
            "Change a table",
            "Changes a table's rows and columns, merges cells or splits a merged cell, sets heading rows, borders or column widths, or deletes it. Merging puts the cells' text in the merged cell. New rows and columns are empty, and the answer gives the paragraph id of each new cell, row by row, to fill with replace_paragraph. To make a new table, insert Markdown with insert_paragraphs.",
            json!({
                "table": id("Id of the table, such as \"t1\"."),
                "action": {
                    "type": "string",
                    "enum": [
                        "insert_rows",
                        "insert_columns",
                        "delete_rows",
                        "delete_columns",
                        "merge_cells",
                        "split_cell",
                        "set_header_rows",
                        "set_borders",
                        "set_column_widths",
                        "delete",
                    ],
                },
                "at": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "insert_rows and insert_columns: where the new ones go, as the index, from 0, of the row or column they go before. Defaults to after the last.",
                },
                "count": { "type": "integer", "minimum": 1, "maximum": 100, "description": "insert_rows and insert_columns: how many. Defaults to 1." },
                "indices": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "minItems": 1,
                    "description": "delete_rows and delete_columns: the indices of the rows or columns to delete, from 0. Deleting all of them deletes the table.",
                },
                "rows": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "description": "merge_cells: the first and last row of the cells to merge, from 0, such as [0, 1].",
                },
                "columns": {
                    "type": "array",
                    "items": { "type": "integer", "minimum": 0 },
                    "description": "merge_cells: the first and last column of the cells to merge, from 0.",
                },
                "row": { "type": "integer", "minimum": 0, "description": "split_cell: the row of a cell of the merged cell to split, from 0." },
                "column": { "type": "integer", "minimum": 0, "description": "split_cell: its column, from 0." },
                "header_rows": { "type": "integer", "minimum": 0, "description": "set_header_rows: how many rows at the top are heading rows, which repeat on each page in Word." },
                "borders": { "type": "boolean", "description": "set_borders: whether lines are drawn around the cells." },
                "widths_cm": {
                    "type": "array",
                    "items": { "type": "number" },
                    "description": "set_column_widths: the width of every column, in centimetres.",
                },
            }),
            &["table", "action"],
            Hints::DESTRUCTIVE,
        ),
        tool(
            "export_pdf",
            "Export as PDF",
            "Writes the document as a PDF file, with its pages, header, footer, tables and pictures as Kernova lays them out. The document itself does not change. Refuses to replace an existing file unless overwrite is true. Returns the file's path and page count.",
            json!({
                "path": { "type": "string", "description": "The PDF file to write, ending in .pdf. A relative path is taken from the directory kernova mcp runs in." },
                "overwrite": { "type": "boolean", "description": "Replace the file if it exists. Defaults to false." },
            }),
            &["path"],
            Hints::IDEMPOTENT,
        ),
        tool(
            "undo",
            "Undo",
            "Undoes the last change made through these tools. In the Kernova window it only undoes a change an agent made, never the user's own typing.",
            json!({}),
            &[],
            Hints::DESTRUCTIVE,
        ),
        tool(
            "open_document",
            "Open a file",
            "Headless only: opens a .knd, .docx or .md file as the document these tools work on. A .pdf is read as text into a new, unsaved document, to save under a new name. Fails if the current document has unsaved changes, unless discard_changes is true. In the Kernova window the user opens files.",
            json!({
                "path": { "type": "string", "description": "The file to open. A relative path is taken from the directory kernova mcp runs in." },
                "discard_changes": { "type": "boolean", "description": "Drop unsaved changes to the current document. Defaults to false." },
            }),
            &["path"],
            Hints::EDIT,
        ),
        tool(
            "new_document",
            "New document",
            "Headless only: starts a new, empty document. Fails if the current one has unsaved changes, unless discard_changes is true.",
            json!({
                "discard_changes": { "type": "boolean", "description": "Drop unsaved changes to the current document. Defaults to false." },
            }),
            &[],
            Hints::EDIT,
        ),
        tool(
            "save_document",
            "Save the document",
            "Headless only: saves the document, to its file or to `path`. The format follows the extension: .knd keeps everything, .docx and .md may drop some formatting. Unless overwrite is true, refuses to replace another existing file, or the document's own file when opening it lost content Kernova could not import. In the Kernova window the user saves.",
            json!({
                "path": { "type": "string", "description": "Where to save. Omit to save to the file the document came from." },
                "overwrite": { "type": "boolean", "description": "Replace an existing file other than the document's own. Defaults to false." },
            }),
            &[],
            Hints::DESTRUCTIVE,
        ),
    ]
}

/// MCP's hints about what a tool does to the document.
#[derive(Clone, Copy)]
struct Hints {
    read_only: bool,
    destructive: bool,
    idempotent: bool,
}

impl Hints {
    const READ: Hints = Hints {
        read_only: true,
        destructive: false,
        idempotent: true,
    };
    const EDIT: Hints = Hints {
        read_only: false,
        destructive: false,
        idempotent: false,
    };
    const IDEMPOTENT: Hints = Hints {
        read_only: false,
        destructive: false,
        idempotent: true,
    };
    const DESTRUCTIVE: Hints = Hints {
        read_only: false,
        destructive: true,
        idempotent: false,
    };
}

fn tool(
    name: &str,
    title: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    hints: Hints,
) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": {
            "title": title,
            "readOnlyHint": hints.read_only,
            "destructiveHint": hints.destructive,
            "idempotentHint": hints.idempotent,
            "openWorldHint": false,
        },
    })
}

/// A call's arguments, read with checks that explain what is wrong.
pub(crate) struct Args<'a> {
    map: Option<&'a Map<String, Value>>,
}

impl<'a> Args<'a> {
    pub(crate) fn new(arguments: &'a Value) -> Result<Self, ToolError> {
        match arguments {
            Value::Null => Ok(Args { map: None }),
            Value::Object(map) => Ok(Args { map: Some(map) }),
            _ => Err(ToolError::new("The arguments must be a JSON object.")),
        }
    }

    /// Refuses arguments the tool does not take, which are usually typos.
    pub(crate) fn allow(&self, names: &[&str]) -> Result<(), ToolError> {
        let Some(map) = self.map else {
            return Ok(());
        };
        if let Some(unknown) = map.keys().find(|key| !names.contains(&key.as_str())) {
            let accepted = if names.is_empty() {
                "no arguments".to_owned()
            } else {
                names.join(", ")
            };
            return Err(ToolError::new(format!(
                "Unknown argument `{unknown}`. This tool takes {accepted}."
            )));
        }
        Ok(())
    }

    fn get(&self, name: &str) -> Option<&'a Value> {
        self.map?.get(name).filter(|value| !value.is_null())
    }

    pub(crate) fn str(&self, name: &str) -> Result<Option<&'a str>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(ToolError::new(format!("`{name}` must be a string."))),
        }
    }

    pub(crate) fn required_str(&self, name: &str) -> Result<&'a str, ToolError> {
        self.str(name)?
            .ok_or_else(|| ToolError::new(format!("`{name}` is required.")))
    }

    pub(crate) fn bool(&self, name: &str) -> Result<Option<bool>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(ToolError::new(format!("`{name}` must be true or false."))),
        }
    }

    pub(crate) fn number(&self, name: &str) -> Result<Option<f64>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Number(value)) => Ok(value.as_f64()),
            Some(_) => Err(ToolError::new(format!("`{name}` must be a number."))),
        }
    }

    /// A whole number from `min` to `max`.
    pub(crate) fn integer(&self, name: &str, min: u64, max: u64) -> Result<Option<u64>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        match value.as_u64() {
            Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
            _ => Err(ToolError::new(format!(
                "`{name}` must be a whole number from {min} to {max}."
            ))),
        }
    }

    /// An array of whole numbers from `min` to `max`.
    pub(crate) fn integer_list(
        &self,
        name: &str,
        min: u64,
        max: u64,
    ) -> Result<Option<Vec<u64>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let error = || {
            ToolError::new(format!(
                "`{name}` must be an array of whole numbers from {min} to {max}."
            ))
        };
        let items = value.as_array().ok_or_else(error)?;
        items
            .iter()
            .map(|item| {
                item.as_u64()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(error)
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    /// An array of numbers.
    pub(crate) fn number_list(&self, name: &str) -> Result<Option<Vec<f64>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let error = || ToolError::new(format!("`{name}` must be an array of numbers."));
        let items = value.as_array().ok_or_else(error)?;
        items
            .iter()
            .map(|item| item.as_f64().ok_or_else(error))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    pub(crate) fn str_list(&self, name: &str) -> Result<Option<Vec<&'a str>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let items = value
            .as_array()
            .ok_or_else(|| ToolError::new(format!("`{name}` must be an array of strings.")))?;
        items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| ToolError::new(format!("`{name}` must be an array of strings.")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }
}

/// The paragraph with the id an agent wrote, such as `b12`.
pub(crate) fn paragraph_id(doc: &Document, written: &str) -> Result<BlockId, ToolError> {
    let id = written.trim().parse::<BlockId>().map_err(|_| {
        ToolError::new(format!(
            "`{written}` is not a paragraph id; ids look like \"b12\"."
        ))
    })?;
    if doc.paragraph(id).is_none() {
        return Err(ToolError::new(format!(
            "There is no paragraph {id}. The document may have changed: read it again to get current ids."
        )));
    }
    Ok(id)
}

/// The paragraphs with the ids an agent wrote, in document order and each
/// once.
pub(crate) fn paragraph_ids(doc: &Document, written: &[&str]) -> Result<Vec<BlockId>, ToolError> {
    let mut ids = written
        .iter()
        .map(|id| paragraph_id(doc, id))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_by_key(|id| doc.index_of(*id));
    ids.dedup();
    if ids.is_empty() {
        return Err(ToolError::new("Give at least one paragraph id."));
    }
    Ok(ids)
}

/// The table with the id an agent wrote, such as `t1`.
pub(crate) fn table_id(doc: &Document, written: &str) -> Result<TableId, ToolError> {
    let written = written.trim();
    let id = written
        .strip_prefix('t')
        .and_then(|number| number.parse::<u32>().ok())
        .map(TableId)
        .ok_or_else(|| {
            ToolError::new(format!(
                "`{written}` is not a table id; ids look like \"t1\"."
            ))
        })?;
    if doc.table_blocks(id).is_none() {
        return Err(ToolError::new(format!(
            "There is no table {id}. The document may have changed: call get_document for the current tables."
        )));
    }
    Ok(id)
}

/// Where new paragraphs go, from an `after` argument: after a paragraph,
/// into its cell if it is in a table; after a table, given its id; at the
/// start with "start"; or at the end without one.
pub(crate) struct Insertion {
    pub after: Option<BlockId>,
    pub cell: Option<CellRef>,
}

pub(crate) fn insertion(doc: &Document, after: Option<&str>) -> Result<Insertion, ToolError> {
    Ok(match after.map(str::trim) {
        Some("start") => Insertion {
            after: None,
            cell: None,
        },
        Some(written) if written.starts_with('t') => {
            let table = table_id(doc, written)?;
            let range = doc.table_blocks(table).expect("table_id checks it");
            Insertion {
                after: Some(doc.blocks()[range.end - 1].id),
                cell: None,
            }
        }
        Some(written) => {
            let id = paragraph_id(doc, written)?;
            Insertion {
                after: Some(id),
                cell: doc.paragraph(id).and_then(|p| p.cell),
            }
        }
        None => Insertion {
            after: doc.blocks().last().map(|block| block.id),
            cell: None,
        },
    })
}

/// The refusal of a table where one cannot go.
pub(crate) const NO_TABLE_IN_CELL: &str = "A table cannot go inside a table cell. To put a table after this one, give `after` its table id, such as \"t1\".";

/// Points in a centimetre.
pub(crate) const POINTS_PER_CM: f32 = 72.0 / 2.54;

/// A length in points as centimetres, to two decimals.
pub(crate) fn cm(points: f32) -> f64 {
    round2(points / POINTS_PER_CM)
}

/// A number to two decimals.
pub(crate) fn round2(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

/// One character of `paragraph` in points, the unit indents are counted in
/// as Chinese Word counts them: the font size of the paragraph's style.
pub(crate) fn character_width(doc: &Document, paragraph: &kernova_document::Paragraph) -> f32 {
    doc.effective_run_props(paragraph, &kernova_document::RunProps::default())
        .font_size
        .unwrap_or(10.5)
}

/// The header and footer as `get_document` and `set_header_footer`
/// describe them.
pub(crate) fn header_footer_info(header_footer: &kernova_document::HeaderFooter) -> Value {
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
pub(crate) fn page_info(page: &kernova_document::PageSetup) -> Value {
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

fn id_strings(ids: &[BlockId]) -> Vec<String> {
    ids.iter().map(BlockId::to_string).collect()
}

#[cfg(test)]
mod tests;
