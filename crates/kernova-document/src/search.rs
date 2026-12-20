//! Finding text: the one matching rule for the find bar and for MCP tools.

use crate::{Document, Position, Range};

/// Byte ranges of the places `query` occurs in `text`, in order and without
/// overlaps. Unless `case_sensitive`, letters match in either case.
pub fn find_in_text(text: &str, query: &str, case_sensitive: bool) -> Vec<std::ops::Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return text
            .match_indices(query)
            .map(|(start, found)| start..start + found.len())
            .collect();
    }
    let query: Vec<char> = query.chars().map(fold).collect();
    let mut found = Vec::new();
    let mut from = 0;
    while from < text.len() {
        match match_at(&text[from..], &query) {
            Some(len) => {
                found.push(from..from + len);
                from += len;
            }
            None => from += text[from..].chars().next().map_or(1, char::len_utf8),
        }
    }
    found
}

/// The byte length of the start of `text` if it matches the folded `query`.
fn match_at(text: &str, query: &[char]) -> Option<usize> {
    let mut len = 0;
    let mut chars = text.chars();
    for &want in query {
        let have = chars.next()?;
        if fold(have) != want {
            return None;
        }
        len += have.len_utf8();
    }
    Some(len)
}

/// A character's lower case, as one character.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Document {
    /// Where `query` occurs in the document, in reading order. A match lies
    /// within one paragraph and may cross formatting changes. Unless
    /// `case_sensitive`, letters match in either case.
    pub fn find(&self, query: &str, case_sensitive: bool) -> Vec<Range> {
        self.paragraphs()
            .flat_map(|(id, paragraph)| {
                find_in_text(&paragraph.text(), query, case_sensitive)
                    .into_iter()
                    .map(move |found| {
                        Range::new(Position::new(id, found.start), Position::new(id, found.end))
                    })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paragraph, Run, RunProps};

    #[test]
    fn finds_without_overlaps_and_ignores_case() {
        assert_eq!(find_in_text("aaaa", "aa", true), vec![0..2, 2..4]);
        assert_eq!(
            find_in_text("Rust rust RUST", "rust", false),
            vec![0..4, 5..9, 10..14]
        );
        assert_eq!(find_in_text("Rust rust", "rust", true), vec![5..9]);
        assert_eq!(find_in_text("中文和中文", "中文", false), vec![0..6, 9..15]);
        assert!(find_in_text("text", "", false).is_empty());
    }

    #[test]
    fn document_matches_cross_formatting_but_not_paragraphs() {
        let bold = RunProps {
            bold: Some(true),
            ..Default::default()
        };
        let mut builder = Document::builder();
        builder
            .push(
                Paragraph::new()
                    .with_run(Run::new("查找"))
                    .with_run(Run::styled("文字", bold)),
            )
            .push(Paragraph::with_text("文字在这里"));
        let doc = builder.build();
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        assert_eq!(
            doc.find("找文", true),
            vec![Range::new(
                Position::new(ids[0], "查".len()),
                Position::new(ids[0], "查找文".len())
            )]
        );
        assert_eq!(doc.find("文字", true).len(), 2);
        assert!(doc.find("文字文字", true).is_empty());
    }
}
