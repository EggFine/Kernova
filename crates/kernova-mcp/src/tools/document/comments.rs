//! Comments on the text: reading them, and writing, changing and removing
//! them.

use super::text::char_offset;
use super::*;
use kernova_document::{Comment, CommentThread, Moment, Paragraph, Position, Stamp, StoryId};
use serde_json::Map;

/// Whose name the comments an agent writes have.
const AGENT: &str = "AI 助手";

const NO_COMMENT: &str = "The document may have changed: call get_comments for the current ones.";

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Document>] = &[
    Tool {
        name: "get_comments",
        title: "Read comments",
        description: "Lists the comments on the document's text, in the order of the text they are on. Each has its id, such as \"s12\"; who wrote it and when; what it says; the paragraph it starts in and the text it is on; whether it is resolved; and its replies.",
        properties: || {
            json!({
                "include_resolved": {
                    "type": "boolean",
                    "description": "Whether to list resolved comments too. Defaults to true.",
                },
            })
        },
        required: &[],
        hints: Hints::READ,
        reach: Reach::OpenFile,
        run: Run::Read(get_comments),
    },
    Tool {
        name: "add_comment",
        title: "Comment on text",
        description: "Writes a comment for the user to read beside the text, which stays as it is: on `text` within a paragraph, which must occur in it once, or on the whole paragraph without `text`. Or answers a comment, with `reply_to`. Use it to ask or point something out; to change the text use the editing tools.",
        properties: || {
            json!({
                "comment": { "type": "string", "description": "What the comment says, as plain text. A line break starts a new paragraph." },
                "id": id("Id of the paragraph to comment on. Leave out with `reply_to`."),
                "text": { "type": "string", "description": "The exact text in that paragraph the comment is on. Omit to comment on the whole paragraph." },
                "reply_to": id("Id of the comment to answer, such as \"s12\", in place of `id` and `text`."),
            })
        },
        required: &["comment"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(add_comment),
    },
    Tool {
        name: "update_comment",
        title: "Resolve or change a comment",
        description: "Marks a comment as resolved, with its replies, or as open again; or changes what a comment or a reply says. Change only comments you wrote, unless the user asks you to.",
        properties: || {
            json!({
                "id": id("Id of the comment, such as \"s12\"."),
                "resolved": { "type": "boolean", "description": "true to resolve it, false to open it again. Only for a comment that is not a reply." },
                "comment": { "type": "string", "description": "What it is to say instead, as plain text." },
            })
        },
        required: &["id"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(update_comment),
    },
    Tool {
        name: "delete_comment",
        title: "Delete a comment",
        description: "Removes a comment with all its replies, or one reply. The text it is on stays. To say that a comment is dealt with, resolve it with update_comment instead.",
        properties: || json!({ "id": id("Id of the comment or reply, such as \"s12\".") }),
        required: &["id"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(delete_comment),
    },
];

/// The comment with the id an agent wrote, such as `s12`.
fn comment_id(doc: &Document, written: &str) -> Result<StoryId, ToolError> {
    let written = written.trim();
    let mut ids = doc.comments().keys().copied();
    ids.find(|id| id.to_string() == written)
        .ok_or_else(|| ToolError::new(format!("There is no comment {written}. {NO_COMMENT}")))
}

/// What a comment says.
fn comment_text(doc: &Document, id: StoryId) -> String {
    let blocks = doc.story(id).unwrap_or_default().iter();
    let texts: Vec<String> = blocks
        .filter_map(|block| Some(block.as_paragraph()?.text()))
        .collect();
    texts.join("\n")
}

/// Who wrote a comment, when, and what it says.
fn describe(doc: &Document, id: StoryId, comment: &Comment) -> Map<String, Value> {
    let mut entry = Map::new();
    entry.insert("id".into(), json!(id.to_string()));
    entry.insert("author".into(), json!(comment.by.author.name()));
    if let Some(at) = comment.by.at {
        entry.insert("time".into(), json!(at.to_string()));
    }
    entry.insert("comment".into(), json!(comment_text(doc, id)));
    entry
}

/// The text a thread is on, the start of it if it is long.
fn text_on(doc: &Document, thread: &CommentThread) -> String {
    const MOST: usize = 200;
    let on = doc.copy_fragment(thread.on).unwrap_or_default();
    let texts: Vec<String> = on.iter().map(Paragraph::text).collect();
    let text = texts.join("\n");
    match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn get_comments(args: &Args, open: &OpenDocument) -> Result<Value, ToolError> {
    let doc = open.content;
    let with_resolved = args.bool("include_resolved")?.unwrap_or(true);
    let mut listed = Vec::new();
    for thread in doc.comment_threads() {
        let Some(first) = doc.comment(thread.id) else {
            continue;
        };
        if first.done && !with_resolved {
            continue;
        }
        let start = thread.on.start;
        let mut entry = describe(doc, thread.id, first);
        entry.insert("resolved".into(), json!(first.done));
        entry.insert("paragraph".into(), json!(start.block.to_string()));
        let before = doc.paragraph(start.block).map(Paragraph::text);
        let offset = before.map_or(0, |text| char_offset(&text, start.offset));
        entry.insert("offset".into(), json!(offset));
        entry.insert("on".into(), json!(text_on(doc, &thread)));
        let replies = thread.replies.iter();
        let replies = replies.filter_map(|id| Some(describe(doc, *id, doc.comment(*id)?)));
        let replies: Vec<Value> = replies.map(Value::Object).collect();
        if !replies.is_empty() {
            entry.insert("replies".into(), Value::Array(replies));
        }
        listed.push(Value::Object(entry));
    }
    Ok(json!({ "comments": listed }))
}

/// A comment by an agent, written now.
fn new_comment() -> Comment {
    let now = jiff::ZonedDateTime::now();
    let offset = now.offset().seconds() / 60;
    let now = Moment::new(now.timestamp().as_second(), offset as i16);
    Comment::new(Stamp::new(AGENT, now))
}

/// What a comment is to say.
fn said(args: &Args) -> Result<Option<String>, ToolError> {
    let Some(said) = args.str("comment")? else {
        return Ok(None);
    };
    let said = said.replace("\r\n", "\n").trim().to_owned();
    if said.is_empty() {
        return Err(ToolError::new("`comment` must say something."));
    }
    Ok(Some(said))
}

fn paragraphs(said: &str) -> Vec<Paragraph> {
    let style = kernova_document::StyleId::COMMENT_TEXT;
    said.lines()
        .map(|line| Paragraph::with_text(line).with_style(style.clone()))
        .collect()
}

fn add_comment(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let said = said(args)?.ok_or_else(|| ToolError::new("`comment` is required."))?;
    let (id, text) = (args.str("id")?, args.str("text")?);
    if let Some(written) = args.str("reply_to")? {
        if id.is_some() || text.is_some() {
            return Err(ToolError::new(
                "A reply is on what the comment it answers is on: leave out `id` and `text`.",
            ));
        }
        let to = comment_id(doc, written)?;
        // An answer to a reply joins its thread.
        let to = doc.comment(to).and_then(|to| to.reply_to).unwrap_or(to);
        return Ok(PreparedEdit::new(move |tx| {
            let id = tx.reply_to_comment(to, new_comment(), paragraphs(&said))?;
            Ok(json!({ "id": id.to_string(), "reply_to": to.to_string() }))
        }));
    }
    let written = id.ok_or_else(|| {
        ToolError::new("Say what to comment on: a paragraph's `id`, or a comment in `reply_to`.")
    })?;
    let block = paragraph_id(doc, written)?;
    if doc.index_of(block).is_none() {
        return Err(ToolError::new(
            "Only the document's own text can have comments, not a header, a footer or a comment.",
        ));
    }
    let range = match text {
        Some(text) => {
            let found = find_exact(doc, Some(block), text, false)?;
            found[0].1[0].clone()
        }
        None => 0..doc.paragraph(block).map_or(0, Paragraph::len),
    };
    let at = |offset| Position::new(block, offset);
    let on = Range::new(at(range.start), at(range.end));
    Ok(PreparedEdit::new(move |tx| {
        let id = tx.add_comment(on, new_comment(), paragraphs(&said))?;
        Ok(json!({ "id": id.to_string(), "paragraph": block.to_string() }))
    }))
}

fn update_comment(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let doc = open.content;
    let id = comment_id(doc, args.required_str("id")?)?;
    let resolved = args.bool("resolved")?;
    let said = said(args)?;
    if resolved.is_none() && said.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give `resolved` or `comment`.",
        ));
    }
    if resolved.is_some()
        && let Some(first) = doc.comment(id).and_then(|comment| comment.reply_to)
    {
        return Err(ToolError::new(format!(
            "{id} is a reply; a thread is resolved by its first comment, {first}."
        )));
    }
    Ok(PreparedEdit::new(move |tx| {
        if let Some(said) = said {
            tx.rewrite_story(id, &said)?;
        }
        if let Some(resolved) = resolved {
            tx.update_comment(id, |comment| comment.done = resolved)?;
        }
        Ok(json!({ "id": id.to_string() }))
    }))
}

fn delete_comment(args: &Args, open: &OpenDocument) -> Result<PreparedEdit, ToolError> {
    let id = comment_id(open.content, args.required_str("id")?)?;
    Ok(PreparedEdit::new(move |tx| {
        tx.remove_comment(id)?;
        Ok(json!({ "deleted": id.to_string() }))
    }))
}
