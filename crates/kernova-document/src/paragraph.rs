use crate::{
    CellRef, CommentMarks, Field, IMAGE_CHAR, ListRef, ParagraphProps, Rare, RunProps, SectionId,
    StyleId, TrackedParagraph, View,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// A stretch of text with one set of character formatting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default, skip_serializing_if = "RunProps::is_empty")]
    pub props: RunProps,
}

impl Run {
    pub fn new(text: impl Into<String>) -> Self {
        Run {
            text: text.into(),
            props: RunProps::default(),
        }
    }

    pub fn styled(text: impl Into<String>, props: RunProps) -> Self {
        Run {
            text: text.into(),
            props,
        }
    }

    /// A field, in the formatting `props`.
    pub fn field(field: impl Into<Field>, props: RunProps) -> Self {
        let props = RunProps {
            field: Some(field.into()),
            ..props
        };
        Run::styled(IMAGE_CHAR.to_string(), props)
    }
}

/// A paragraph: runs of text with a paragraph style, direct paragraph
/// formatting, for list items a list membership and, in a table, its cell.
///
/// The text-editing methods take byte offsets into [`Paragraph::text`] and
/// panic if one is past the end or not on a character boundary. Transactions
/// check offsets before calling them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paragraph {
    pub style: StyleId,
    #[serde(default, skip_serializing_if = "ParagraphProps::is_empty")]
    pub props: ParagraphProps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListRef>,
    /// The table cell the paragraph is in, if it is in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<CellRef>,
    /// The section that ends with this paragraph. The one the document ends
    /// with is named by none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionId>,
    /// The comments on the paragraph as a whole, for one without text to be
    /// on. Those on its text are with the text.
    #[serde(default, skip_serializing_if = "CommentMarks::is_empty")]
    pub comments: CommentMarks,
    /// Who put the mark that ends it in, took it out or formatted the
    /// paragraph anew while changes were tracked.
    #[serde(default, skip_serializing_if = "Rare::is_empty")]
    pub tracked: Rare<TrackedParagraph>,
    #[serde(default)]
    pub runs: Vec<Run>,
}

impl Default for Paragraph {
    fn default() -> Self {
        Paragraph {
            style: StyleId::NORMAL,
            props: ParagraphProps::default(),
            list: None,
            cell: None,
            section: None,
            comments: CommentMarks::default(),
            tracked: Rare::default(),
            runs: Vec::new(),
        }
    }
}

impl Paragraph {
    /// An empty paragraph in the `Normal` style.
    pub fn new() -> Self {
        Paragraph::default()
    }

    /// A `Normal` paragraph holding unformatted text.
    pub fn with_text(text: impl Into<String>) -> Self {
        Paragraph::new().with_run(Run::new(text))
    }

    pub fn with_style(mut self, style: StyleId) -> Self {
        self.style = style;
        self
    }

    pub fn with_list(mut self, list: ListRef) -> Self {
        self.list = Some(list);
        self
    }

    pub fn with_cell(mut self, cell: CellRef) -> Self {
        self.cell = Some(cell);
        self
    }

    pub fn with_run(mut self, run: Run) -> Self {
        self.push(run);
        self
    }

    /// Appends a run, joining it to the last one if their formatting is the
    /// same. In a run that shows an image or a field, characters other than
    /// [`IMAGE_CHAR`] lose it.
    pub fn push(&mut self, run: Run) {
        if run.text.is_empty() {
            return;
        }
        if run.props.is_object() && run.text.chars().any(|ch| ch != IMAGE_CHAR) {
            let plain = run.props.clone().without_object();
            let mut start = 0;
            let mut pieces = Vec::new();
            let mut last_is_object = None;
            for (at, ch) in run.text.char_indices() {
                let is_object = ch == IMAGE_CHAR;
                if last_is_object.is_some_and(|last| last != is_object) {
                    pieces.push((start..at, last_is_object == Some(true)));
                    start = at;
                }
                last_is_object = Some(is_object);
            }
            pieces.push((start..run.text.len(), last_is_object == Some(true)));
            for (range, is_object) in pieces {
                let props = if is_object { &run.props } else { &plain };
                self.push_plain(Run::styled(&run.text[range], props.clone()));
            }
            return;
        }
        self.push_plain(run);
    }

    fn push_plain(&mut self, run: Run) {
        match self.runs.last_mut() {
            // Adjacent equations and notes are distinct even if the labels match.
            Some(last) if run.props.content().is_none() && last.props == run.props => {
                last.text.push_str(&run.text)
            }
            _ => self.runs.push(run),
        }
    }

    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Length of the text in bytes.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|run| run.text.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.is_empty())
    }

    /// Whether `offset` is a valid position in the text.
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.len();
            if offset <= end {
                return run.text.is_char_boundary(offset - start);
            }
            start = end;
        }
        offset == start
    }

    /// The formatting text typed at `offset` takes: that of the character
    /// before it, or of the first character at the start, without an image or
    /// a field. A comment takes such text in if it goes on after it. Text
    /// that was taken out does not count, and what is tracked of the rest is
    /// of that alone.
    pub fn props_at(&self, offset: usize) -> RunProps {
        if self.has_tracked() {
            let shown = self.shown(View::Final);
            return shown.paragraph.props_at(shown.shown_offset(offset));
        }
        let mut start = 0;
        for (index, run) in self.runs.iter().enumerate() {
            let end = start + run.text.len();
            if offset <= end && (offset > start || start == 0) && !run.text.is_empty() {
                let mut props = run.props.clone().without_object();
                if let Some(t) = props.typography.as_deref()
                    && (t.content.is_some() || t.drop_cap || t.ruby.is_some())
                {
                    let t = props.typography_mut();
                    t.content = None;
                    t.drop_cap = false;
                    t.ruby = None;
                    if t == &Default::default() {
                        props.typography = None
                    }
                }
                if offset == end {
                    let next = self.runs[index + 1..]
                        .iter()
                        .find(|run| !run.text.is_empty());
                    let next = next.map(|run| run.props.comments.clone());
                    props.comments.keep(&next.unwrap_or_default());
                } else if offset == 0 {
                    props.comments = CommentMarks::default();
                }
                return props;
            }
            start = end;
        }
        RunProps::default()
    }

    /// The images the paragraph shows, with the byte offset of each.
    pub fn images(&self) -> impl Iterator<Item = (usize, crate::InlineImage)> + '_ {
        let mut start = 0;
        self.runs.iter().flat_map(move |run| {
            let run_start = start;
            start += run.text.len();
            run.props.picture().into_iter().flat_map(move |image| {
                run.text
                    .char_indices()
                    .map(move |(at, _)| (run_start + at, image))
            })
        })
    }

    /// The fields the paragraph shows, with the byte offset of each.
    pub fn fields(&self) -> impl Iterator<Item = (usize, Field)> + '_ {
        let mut start = 0;
        self.runs.iter().flat_map(move |run| {
            let run_start = start;
            start += run.text.len();
            run.props.field.into_iter().flat_map(move |field| {
                run.text
                    .char_indices()
                    .map(move |(at, _)| (run_start + at, field))
            })
        })
    }

    /// Inserts `text` at `offset` with the given formatting.
    pub fn insert(&mut self, offset: usize, text: &str, props: RunProps) {
        if text.is_empty() {
            return;
        }
        let index = self.split_at(offset);
        self.runs.insert(index, Run::styled(text, props));
        self.normalize();
    }

    /// Removes the text in `range`.
    pub fn delete(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let start = self.split_at(range.start);
        let end = self.split_at(range.end);
        self.runs.drain(start..end);
        self.normalize();
    }

    /// Changes the formatting of the text in `range`.
    pub fn format(&mut self, range: Range<usize>, f: impl FnMut(&mut RunProps)) {
        if range.is_empty() {
            return;
        }
        self.format_pieces(range, f);
        self.normalize();
    }

    /// Like [`Paragraph::format`], leaving neighbours that end up with the
    /// same formatting apart.
    pub(crate) fn format_pieces(&mut self, range: Range<usize>, mut f: impl FnMut(&mut RunProps)) {
        let start = self.split_at(range.start);
        let end = self.split_at(range.end);
        for run in &mut self.runs[start..end] {
            f(&mut run.props);
        }
    }

    /// Cuts the paragraph at `offset` and returns the runs after it.
    pub fn split_off(&mut self, offset: usize) -> Vec<Run> {
        let index = self.split_at(offset);
        let tail = self.runs.split_off(index);
        self.normalize();
        tail
    }

    /// Appends runs at the end.
    pub fn append(&mut self, runs: impl IntoIterator<Item = Run>) {
        for run in runs {
            self.push(run);
        }
    }

    /// Copies the runs of the text in `range`.
    pub fn slice(&self, range: Range<usize>) -> Vec<Run> {
        let mut copy = self.clone();
        let start = copy.split_at(range.start);
        let end = copy.split_at(range.end);
        copy.runs.drain(start..end).collect()
    }

    /// Drops empty runs and joins neighbours with the same formatting.
    pub fn normalize(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        for run in runs {
            self.push(run);
        }
    }

    /// Splits the run containing `offset` so that a run starts there, and
    /// returns that run's index.
    fn split_at(&mut self, offset: usize) -> usize {
        let mut start = 0;
        for index in 0..self.runs.len() {
            if offset == start {
                return index;
            }
            let len = self.runs[index].text.len();
            if offset < start + len {
                let tail = self.runs[index].text.split_off(offset - start);
                let props = self.runs[index].props.clone();
                self.runs.insert(index + 1, Run::styled(tail, props));
                return index + 1;
            }
            start += len;
        }
        assert!(
            offset == start,
            "offset {offset} is past the end of a paragraph of {start} bytes"
        );
        self.runs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> RunProps {
        RunProps {
            bold: Some(true),
            ..Default::default()
        }
    }

    fn sample() -> Paragraph {
        Paragraph::new()
            .with_run(Run::new("Hello "))
            .with_run(Run::styled("big", bold()))
            .with_run(Run::new(" world"))
    }

    #[test]
    fn push_joins_matching_runs() {
        let p = Paragraph::new()
            .with_run(Run::new("a"))
            .with_run(Run::new("b"))
            .with_run(Run::new(""));
        assert_eq!(p.runs, vec![Run::new("ab")]);
    }

    #[test]
    fn insert_in_the_middle_of_a_run() {
        let mut p = sample();
        p.insert(7, "XX", bold());
        assert_eq!(p.text(), "Hello bXXig world");
        assert_eq!(p.runs.len(), 3);
        assert_eq!(p.runs[1], Run::styled("bXXig", bold()));
    }

    #[test]
    fn props_at_follows_the_previous_character() {
        let p = sample();
        assert_eq!(p.props_at(0), RunProps::default());
        assert_eq!(p.props_at(6), RunProps::default());
        assert_eq!(p.props_at(7), bold());
        assert_eq!(p.props_at(9), bold());
        assert_eq!(p.props_at(10), RunProps::default());
        assert_eq!(Paragraph::new().props_at(0), RunProps::default());

        let starts_bold = Paragraph::new().with_run(Run::styled("x", bold()));
        assert_eq!(starts_bold.props_at(0), bold());
    }

    #[test]
    fn delete_across_runs_rejoins_neighbours() {
        let mut p = sample();
        p.delete(5..13);
        assert_eq!(p.text(), "Hellold");
        assert_eq!(p.runs, vec![Run::new("Hellold")]);
    }

    #[test]
    fn format_splits_and_rejoins_runs() {
        let mut p = Paragraph::with_text("one two three");
        p.format(4..7, |props| props.italic = Some(true));
        assert_eq!(p.runs.len(), 3);
        assert_eq!(p.runs[1].text, "two");
        p.format(4..7, |props| props.italic = None);
        assert_eq!(p.runs, vec![Run::new("one two three")]);
    }

    #[test]
    fn split_off_and_append() {
        let mut p = sample();
        let tail = p.split_off(8);
        assert_eq!(p.text(), "Hello bi");
        assert_eq!(tail, vec![Run::styled("g", bold()), Run::new(" world")]);
        p.append(tail);
        assert_eq!(p, sample());
    }

    #[test]
    fn slice_copies_formatting() {
        let p = sample();
        assert_eq!(
            p.slice(4..8),
            vec![Run::new("o "), Run::styled("bi", bold())]
        );
        assert_eq!(p.slice(3..3), Vec::<Run>::new());
    }

    #[test]
    fn char_boundaries_in_multibyte_text() {
        let p = Paragraph::with_text("中文");
        assert_eq!(p.len(), 6);
        assert!(p.is_char_boundary(0));
        assert!(!p.is_char_boundary(1));
        assert!(p.is_char_boundary(3));
        assert!(p.is_char_boundary(6));
        assert!(!p.is_char_boundary(7));
        assert!(Paragraph::new().is_char_boundary(0));
        assert!(!Paragraph::new().is_char_boundary(1));
    }

    #[test]
    #[should_panic(expected = "past the end")]
    fn split_past_the_end_panics() {
        Paragraph::with_text("abc").split_off(4);
    }
}
