//! A document `kernova mcp` keeps itself, for agents that work where no
//! Kernova window is open: on a server, in CI, or in a background task.
//!
//! The same tools read and edit it as edit the window's document; on top of
//! them, `open_document`, `new_document` and `save_document` handle files,
//! which in the window the person does.

use crate::tools::{self, DocumentContext, Prepared};
use kernova_document::{Document, History, Origin, Range};
use kernova_format::Format;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The document a headless session works on, and the file it belongs to.
pub(crate) struct HeadlessDocument {
    doc: Document,
    history: History,
    file: Option<(PathBuf, Format)>,
    modified: bool,
    /// What could not be imported from the file, which saving over it
    /// would lose.
    dropped: Vec<String>,
}

impl HeadlessDocument {
    pub(crate) fn new() -> Self {
        HeadlessDocument {
            doc: Document::new(),
            history: History::default(),
            file: None,
            modified: false,
            dropped: Vec::new(),
        }
    }

    /// Answers a tool call. Also returns whether the call changed the
    /// session's document or file, so a session that did not choose between
    /// the window and headless work knows it now works headless.
    pub(crate) fn call(&mut self, tool: &str, arguments: &Value) -> (Result<Value, String>, bool) {
        let args = arguments.as_object();
        let str_arg = |name: &str| args.and_then(|args| args.get(name)).and_then(Value::as_str);
        let flag = |name: &str| {
            args.and_then(|args| args.get(name))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        match tool {
            "open_document" => {
                let Some(path) = str_arg("path") else {
                    return (Err("`path` is required.".into()), false);
                };
                self.open(path, flag("discard_changes"))
            }
            "new_document" => match self.check_discard(flag("discard_changes")) {
                Err(error) => (Err(error), false),
                Ok(()) => {
                    *self = HeadlessDocument::new();
                    (Ok(json!({ "created": true })), true)
                }
            },
            "save_document" => self.save(str_arg("path"), flag("overwrite")),
            _ => self.document_tool(tool, arguments),
        }
    }

    fn document_tool(&mut self, tool: &str, arguments: &Value) -> (Result<Value, String>, bool) {
        let file_name = self.file.as_ref().and_then(|(path, _)| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
        let prepared = {
            let context = DocumentContext::new(&self.doc, Range::collapsed(self.doc.start()))
                .file_name(file_name)
                .modified(self.modified)
                .headless(true);
            tools::prepare(tool, arguments, &context)
        };
        match prepared {
            Err(error) => (Err(error.message().to_owned()), false),
            Ok(Prepared::Read(answer)) => (Ok(answer), false),
            Ok(Prepared::Edit(edit)) => match self.doc.edit(Origin::Mcp, |tx| edit.apply(tx)) {
                Ok((answer, transaction)) => {
                    if !transaction.is_empty() {
                        self.history.record(transaction);
                        self.modified = true;
                    }
                    (Ok(answer), true)
                }
                Err(error) => (
                    Err(format!("The change could not be made: {error}.")),
                    false,
                ),
            },
            Ok(Prepared::ExportPdf { path }) => (self.export_pdf(&path), false),
            Ok(Prepared::Undo) => match self.history.undo(&mut self.doc) {
                Ok(Some(_)) => {
                    self.modified = true;
                    (Ok(json!({ "undone": true })), true)
                }
                Ok(None) => (Err("There is nothing to undo.".into()), false),
                Err(error) => (
                    Err(format!("The change could not be undone: {error}.")),
                    false,
                ),
            },
        }
    }

    /// Writes the document as PDF with `kernova export-pdf`, since laying
    /// it out takes the text system of a window process.
    fn export_pdf(&self, path: &std::path::Path) -> Result<Value, String> {
        let program = std::env::current_exe()
            .map_err(|error| format!("Could not find Kernova to write the PDF: {error}"))?;
        let scratch = std::env::temp_dir().join(format!(
            "kernova-export-{}-{}.kn",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos())
        ));
        kernova_format::save(&scratch, kernova_format::Format::Native, &self.doc)
            .map_err(|error| format!("Could not prepare the PDF: {error}"))?;
        let output = std::process::Command::new(program)
            .arg("export-pdf")
            .arg(&scratch)
            .arg(path)
            .stdin(std::process::Stdio::null())
            .output();
        let _ = std::fs::remove_file(&scratch);
        let output = output.map_err(|error| format!("Could not write the PDF: {error}"))?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(format!("Could not write the PDF: {reason}"));
        }
        let pages = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("pages: ")?.trim().parse().ok());
        Ok(tools::pdf_exported(path, pages))
    }

    fn check_discard(&self, discard: bool) -> Result<(), String> {
        if self.modified && !discard {
            return Err("The document has unsaved changes. Save it with save_document first, or pass discard_changes: true to drop them.".into());
        }
        Ok(())
    }

    fn open(&mut self, path: &str, discard: bool) -> (Result<Value, String>, bool) {
        if let Err(error) = self.check_discard(discard) {
            return (Err(error), false);
        }
        let path = match resolve(path) {
            Ok(path) => path,
            Err(error) => return (Err(error), false),
        };
        match kernova_format::open(&path) {
            Err(error) => (
                Err(format!("Could not open {}: {error}", path.display())),
                false,
            ),
            Ok((format, imported)) => {
                self.doc = imported.document;
                self.history.clear();
                self.modified = false;
                self.dropped = imported.warnings.clone();
                let answer = json!({
                    "opened": path.display().to_string(),
                    "format": format_name(format),
                    "paragraphs": self.doc.blocks().len(),
                    "warnings": imported.warnings,
                });
                self.file = Some((path, format));
                (Ok(answer), true)
            }
        }
    }

    fn save(&mut self, path: Option<&str>, overwrite: bool) -> (Result<Value, String>, bool) {
        let (path, format) = match path {
            Some(path) => {
                let path = match resolve(path) {
                    Ok(path) => path,
                    Err(error) => return (Err(error), false),
                };
                let Some(format) = Format::from_path(&path) else {
                    return (
                        Err("Name the file with .kn, .docx or .md, so Kernova knows which format to save in.".into()),
                        false,
                    );
                };
                let own = self.is_own_file(&path);
                if !own && path.exists() && !overwrite {
                    return (
                        Err(format!(
                            "{} already exists. Pass overwrite: true to replace it, or choose another path.",
                            path.display()
                        )),
                        false,
                    );
                }
                (path, format)
            }
            None => {
                match &self.file {
                    Some(file) => file.clone(),
                    None => {
                        return (
                        Err("The document has no file yet; give `path`, such as \"report.docx\".".into()),
                        false,
                    );
                    }
                }
            }
        };
        if self.is_own_file(&path) && !self.dropped.is_empty() && !overwrite {
            return (
                Err(format!(
                    "Saving over {} would lose what Kernova could not import when it opened it: {} Save to another path, or pass overwrite: true to replace it anyway.",
                    path.display(),
                    self.dropped.join(" ")
                )),
                false,
            );
        }
        if let Err(error) = kernova_format::save(&path, format, &self.doc) {
            return (
                Err(format!("Could not save {}: {error}", path.display())),
                false,
            );
        }
        let mut answer = json!({
            "saved": path.display().to_string(),
            "format": format_name(format),
        });
        if !format.is_lossless() {
            answer["note"] = json!(
                "This format cannot hold all of Kernova's formatting; save as .kn to keep everything."
            );
        }
        self.file = Some((path, format));
        self.modified = false;
        self.dropped.clear();
        (Ok(answer), true)
    }

    fn is_own_file(&self, path: &Path) -> bool {
        self.file
            .as_ref()
            .is_some_and(|(current, _)| same_file(current, path))
    }
}

/// An absolute path for one an agent gave, taking a relative one from the
/// directory `kernova mcp` runs in.
fn resolve(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("`path` must not be empty.".into());
    }
    std::path::absolute(path).map_err(|error| format!("`{path}` is not a usable path: {error}"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Native => "kn",
        Format::Docx => "docx",
        Format::Markdown => "md",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kernova-headless-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ok(result: (Result<Value, String>, bool)) -> Value {
        result.0.unwrap_or_else(|error| panic!("refused: {error}"))
    }

    fn refused(result: (Result<Value, String>, bool)) -> String {
        result.0.expect_err("should have been refused")
    }

    #[test]
    fn a_session_opens_edits_and_saves_files() {
        let dir = dir("files");
        let source = dir.join("草稿.md");
        std::fs::write(&source, "# 标题\n\n第一段。\n").unwrap();
        let mut session = HeadlessDocument::new();

        let opened = ok(session.call("open_document", &json!({ "path": source.to_str() })));
        assert_eq!(opened["format"], "md");
        let overview = ok(session.call("get_document", &json!({})));
        assert_eq!(overview["mode"], "headless");
        assert_eq!(overview["file"], "草稿.md");
        assert_eq!(overview["modified"], false);

        let (answer, changed) = session.call(
            "replace_text",
            &json!({ "find": "第一段", "replace": "**第一部分**" }),
        );
        assert!(answer.is_ok() && changed);
        // Unsaved changes keep another file from replacing them.
        assert!(refused(session.call("new_document", &json!({}))).contains("unsaved"));

        let target = dir.join("报告.docx");
        let saved = ok(session.call("save_document", &json!({ "path": target.to_str() })));
        assert_eq!(saved["format"], "docx");
        assert!(saved["note"].is_string());
        // Saving again goes to the same file, which is now the document's own.
        ok(session.call("save_document", &json!({})));
        ok(session.call("save_document", &json!({ "path": target.to_str() })));
        // Another existing file is not replaced without asking.
        assert!(
            refused(session.call("save_document", &json!({ "path": source.to_str() })))
                .contains("already exists")
        );

        let mut reader = HeadlessDocument::new();
        ok(reader.call("open_document", &json!({ "path": target.to_str() })));
        let text = ok(reader.call("read_paragraphs", &json!({})));
        assert_eq!(text["paragraphs"][1]["text"], "**第一部分**。");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_over_a_file_that_lost_content_must_be_asked_for() {
        let dir = dir("lossy");
        let source = dir.join("有脚注.md");
        std::fs::write(&source, "正文[^1]\n\n[^1]: 脚注内容\n").unwrap();
        let mut session = HeadlessDocument::new();
        let opened = ok(session.call("open_document", &json!({ "path": source.to_str() })));
        assert!(!opened["warnings"].as_array().unwrap().is_empty());

        let refusal = refused(session.call("save_document", &json!({})));
        assert!(refusal.contains("would lose"), "{refusal}");
        ok(session.call("save_document", &json!({ "overwrite": true })));
        // Once written, the file holds what Kernova wrote.
        ok(session.call("save_document", &json!({})));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edits_undo_and_new_documents_start_empty() {
        let mut session = HeadlessDocument::new();
        assert!(refused(session.call("undo", &json!({}))).contains("nothing to undo"));
        ok(session.call("insert_paragraphs", &json!({ "markdown": "一\n\n二" })));
        ok(session.call("undo", &json!({})));
        let overview = ok(session.call("get_document", &json!({})));
        assert_eq!(overview["characters"], 0);

        ok(session.call("insert_paragraphs", &json!({ "markdown": "改过" })));
        assert!(refused(session.call("save_document", &json!({}))).contains("no file yet"));
        assert!(
            refused(session.call("save_document", &json!({ "path": "报告.txt" })))
                .contains(".kn, .docx or .md")
        );
        ok(session.call("new_document", &json!({ "discard_changes": true })));
        let overview = ok(session.call("get_document", &json!({})));
        assert_eq!(overview["paragraphs"], 1);
        assert_eq!(overview["modified"], false);
    }

    #[test]
    fn reads_do_not_count_as_changes() {
        let mut session = HeadlessDocument::new();
        let (_, changed) = session.call("get_document", &json!({}));
        assert!(!changed);
        let (answer, changed) =
            session.call("open_document", &json!({ "path": "no-such-file.kn" }));
        assert!(answer.is_err() && !changed);
    }
}
