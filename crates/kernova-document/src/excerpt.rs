//! A part of a document by itself, for whoever may see only that part.

use crate::step::Part;
use crate::{Block, BlockId, Document, Section, SectionId, StoryId, TableId};
use std::collections::BTreeSet;

impl Document {
    /// The document with only the paragraphs of the body `kept` picks, which keep their
    /// ids, their order and their formatting, and with nothing the rest of
    /// it says: no title, author, header, footer or other text beside the
    /// body, but the comments on nothing but them, nor a picture none of
    /// them shows. `None` when none is picked.
    ///
    /// A table with a cell among them keeps its grid, and the paragraphs of
    /// its other cells stay without their text.
    pub fn excerpt(&self, kept: impl Fn(BlockId) -> bool) -> Option<Document> {
        let tables: BTreeSet<TableId> = self
            .paragraphs()
            .filter(|(id, _)| kept(*id))
            .filter_map(|(_, paragraph)| Some(paragraph.cell?.table))
            .collect();
        let comments = self.comments_only_on(&kept);
        let mut picked = Vec::new();
        for block in self.blocks() {
            let mut block = block.clone();
            if !kept(block.id) {
                let Some(paragraph) = block.as_paragraph_mut().filter(|paragraph| {
                    paragraph
                        .cell
                        .is_some_and(|cell| tables.contains(&cell.table))
                }) else {
                    continue;
                };
                paragraph.runs.clear();
            }
            if let Some(paragraph) = block.as_paragraph_mut() {
                paragraph.retain_comments(|id| comments.contains(&id));
            }
            picked.push(block);
        }
        if !picked.iter().any(|block| kept(block.id)) {
            return None;
        }
        // Not a clone of the whole, whose paragraphs may be many.
        let mut excerpt = Document::new();
        if let Some(last) = excerpt.section_mut(SectionId::LAST) {
            last.page = *picked
                .first()
                .map_or(self.page(), |first| self.page_of(first.id));
        }
        // The sections that end among them, without their headers.
        let ends = |block: &Block| block.as_paragraph()?.section;
        for id in picked.iter().filter_map(ends) {
            if let Some(section) = self.sections().get(&id) {
                let section = Section {
                    headers: Default::default(),
                    footers: Default::default(),
                    ..section.clone()
                };
                excerpt.put_part(Part::Section(id, section));
            }
        }
        *excerpt.styles_mut() = self.styles().clone();
        for (id, list) in self.lists() {
            excerpt.put_part(Part::List(*id, list.clone()));
        }
        for id in tables {
            if let Some(table) = self.table(id) {
                excerpt.put_part(Part::Table(id, table.clone()));
            }
        }
        excerpt.remove_blocks(0..excerpt.blocks().len());
        excerpt.add_blocks(0, picked);
        for id in comments {
            let (Some(comment), Some(head)) = (self.comment(id), self.place_of(id.0)) else {
                continue;
            };
            let texts = self.all_blocks()[head..self.story_end(head + 1)].to_vec();
            excerpt.add_blocks(excerpt.all_blocks().len(), texts);
            excerpt.put_part(Part::Comment(id, comment.clone()));
        }
        for id in excerpt.referenced_images() {
            if let Some(image) = self.image(id) {
                excerpt.put_part(Part::Image(id, image.clone()));
            }
        }
        Some(excerpt)
    }

    /// The comments, with their replies, that are on some of the paragraphs
    /// `kept` picks and on no other.
    pub fn comments_only_on(&self, kept: impl Fn(BlockId) -> bool) -> BTreeSet<StoryId> {
        if self.comments().is_empty() {
            return BTreeSet::new();
        }
        let others: BTreeSet<StoryId> = self
            .paragraphs()
            .filter(|(id, _)| !kept(*id))
            .flat_map(|(_, paragraph)| paragraph.comment_ranges())
            .map(|(id, _)| id)
            .collect();
        let threads = self.comment_threads().into_iter();
        let own = threads.filter(|thread| !others.contains(&thread.id));
        own.flat_map(|thread| thread.comments().collect::<Vec<_>>())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Block, BlockId, Document, Metadata, Origin, Paragraph, Position, TableDef};

    fn letter() -> Document {
        let mut builder = Document::builder();
        for text in ["一", "二", "三", "四"] {
            builder.push(Paragraph::with_text(text));
        }
        let mut doc = builder.build();
        doc.edit(Origin::User, |tx| {
            tx.set_meta(Metadata {
                title: Some("机密".into()),
                ..Metadata::default()
            })
        })
        .unwrap();
        doc
    }

    fn texts(doc: &Document) -> Vec<String> {
        doc.paragraphs().map(|(_, p)| p.text()).collect()
    }

    #[test]
    fn an_excerpt_has_only_what_was_picked_under_the_same_ids() {
        let doc = letter();
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        let excerpt = doc.excerpt(|id| id == ids[1] || id == ids[2]).unwrap();
        assert_eq!(texts(&excerpt), ["二", "三"]);
        assert_eq!(excerpt.blocks(), &doc.blocks()[1..3]);
        assert!(!serde_json::to_string(&excerpt).unwrap().contains("机密"));
        assert!(doc.excerpt(|_| false).is_none());
    }

    #[test]
    fn a_table_keeps_its_grid_without_what_its_other_cells_say() {
        let mut doc = letter();
        let after = Position::new(doc.blocks()[1].id, "二".len());
        doc.edit(Origin::User, |tx| {
            let (table, _) = tx.insert_table(after, TableDef::new(2, 2, 300.))?;
            let cells: Vec<BlockId> = tx
                .doc()
                .table_blocks(table)
                .map(|range| tx.doc().blocks()[range].iter().map(|b| b.id).collect())
                .unwrap_or_default();
            for (index, id) in cells.into_iter().enumerate() {
                tx.insert_text(Position::new(id, 0), &format!("格{index}"))?;
            }
            Ok(())
        })
        .unwrap();
        let cell = |doc: &Document, text: &str| {
            doc.paragraphs()
                .find(|(_, p)| p.text() == text)
                .map(|(id, _)| id)
        };
        let picked = cell(&doc, "格2").unwrap();
        let mut excerpt = doc.excerpt(|id| id == picked).unwrap();
        assert_eq!(texts(&excerpt), ["", "", "格2", ""]);
        let ids = |blocks: &[Block]| blocks.iter().map(|b| b.id).collect::<Vec<_>>();
        assert_eq!(ids(excerpt.blocks()), ids(&doc.blocks()[2..6]));
        // It is a document like any other: it can be edited.
        excerpt
            .edit(Origin::Ai, |tx| {
                tx.insert_text(Position::new(picked, 0), "新")
            })
            .unwrap();
        assert_eq!(cell(&excerpt, "新格2"), Some(picked));
    }
}
