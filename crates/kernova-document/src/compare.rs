//! Compare text by Unicode scalar value, translating back to UTF-8 offsets.
//! Work from the end, so that a paragraph split cannot invalidate a later
//! position. Drawings and table structure are never replaced as plain text.
use crate::{Document, EditError, IMAGE_CHAR, Position, Range, Tx, View};
use similar::{DiffTag, TextDiff};
#[derive(Debug)]
pub struct Comparison {
    changes: Vec<(Range, String)>,
    pub protected: usize,
}
impl Comparison {
    pub fn between(base: &Document, other: &Document) -> Result<Self, String> {
        if base.has_tracked_changes() {
            return Err("当前文档含未处理的修订，请先接受或拒绝后再比较。".into());
        }
        let before = base.plain_text();
        let after = if other.has_tracked_changes() {
            other.shown(View::Final).plain_text()
        } else {
            other.plain_text()
        };
        let mut offsets = Vec::new();
        for (id, p) in base.paragraphs() {
            let text = p.text();
            offsets.extend(
                text.char_indices()
                    .map(|(offset, _)| Position::new(id, offset)),
            );
            offsets.push(Position::new(id, text.len()));
        }
        let bytes = |text: &str| {
            text.char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect::<Vec<_>>()
        };
        let old = bytes(&before);
        let new = bytes(&after);
        let mut changes = vec![];
        let mut protected = 0;
        let diff = TextDiff::configure()
            .timeout(std::time::Duration::from_secs(2))
            .diff_chars(&before, &after);
        for op in diff.ops() {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let a = op.old_range();
            let b = op.new_range();
            let removed = &before[old[a.start]..old[a.end]];
            let added = &after[new[b.start]..new[b.end]];
            let (start, end) = (offsets[a.start], offsets[a.end]);
            let cell = |pos: Position| base.paragraph(pos.block).and_then(|p| p.cell);
            if removed.contains(IMAGE_CHAR)
                || added.contains(IMAGE_CHAR)
                || (start.block != end.block
                    && (cell(start).is_some()
                        || cell(end).is_some()
                        || base.blocks()[base.place_of(start.block).unwrap()
                            ..=base.place_of(end.block).unwrap()]
                            .iter()
                            .any(|b| {
                                b.as_paragraph()
                                    .is_some_and(|p| p.cell.is_some() || p.section.is_some())
                            })))
                || (cell(start).is_some() && added.contains('\n'))
            {
                protected += 1;
                continue;
            }
            changes.push((Range::new(start, end), added.to_owned()));
        }
        Ok(Self { changes, protected })
    }
    pub fn count(&self) -> usize {
        self.changes.len()
    }
    pub fn apply(&self, tx: &mut Tx<'_>) -> Result<(), EditError> {
        for (range, text) in self.changes.iter().rev() {
            let mut at = tx.delete(*range)?;
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    at = tx.split_block(at)?
                }
                if !line.is_empty() {
                    at = tx.insert_text(at, line)?
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Moment, Origin, Paragraph, Stamp};
    fn doc(s: &str) -> Document {
        let mut doc = Document::new();
        let at = doc.start();
        doc.edit(Origin::User, |tx| {
            let mut lines = s.split('\n');
            tx.insert_text(at, lines.next().unwrap())?;
            tx.insert_paragraphs(Some(at.block), lines.map(Paragraph::with_text).collect())
        })
        .unwrap();
        doc
    }
    #[test]
    fn accepting_and_rejecting_recover_both_documents() {
        for (a, b) in [
            ("待审核：一号", "已审核：二号"),
            ("甲\n丙", "甲\n新的内容\n丙"),
            ("甲\n乙\n丙", "甲\n丙"),
            ("old", "new"),
            ("实验", "实验"),
        ] {
            let mut source = doc(a);
            let plan = Comparison::between(&source, &doc(b)).unwrap();
            source
                .edit_tracked(Origin::User, Stamp::new("校对", Moment::new(9, 0)), |tx| {
                    plan.apply(tx)
                })
                .unwrap();
            assert_eq!(source.shown(View::Original).plain_text(), a);
            assert_eq!(source.shown(View::Final).plain_text(), b);
        }
    }
}
