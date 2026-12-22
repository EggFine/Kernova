//! A part of a document by itself, for whoever may see only that part.

use crate::{BlockId, Document, HeaderFooter, Metadata, TableId};
use std::collections::BTreeSet;

impl Document {
    /// The document with only the paragraphs `kept` picks, which keep their
    /// ids, their order and their formatting, and with nothing the rest of
    /// it says: no title, author, header or footer, nor a picture none of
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
            picked.push(block);
        }
        if !picked.iter().any(|block| kept(block.id)) {
            return None;
        }
        // Not a clone of the whole, whose paragraphs may be many.
        let mut excerpt = Document::new();
        excerpt.set_meta_raw(Metadata::default());
        excerpt.set_header_footer_raw(HeaderFooter::default());
        excerpt.set_page_raw(*self.page());
        for style in self.styles().iter() {
            excerpt.set_style_raw(&style.id, Some(style.clone()));
        }
        for (id, list) in self.lists() {
            excerpt.set_list_raw(*id, Some(list.clone()));
        }
        for id in tables {
            excerpt.set_table_raw(id, self.table(id).cloned());
        }
        for block in &picked {
            excerpt.note_block_id(block.id);
        }
        *excerpt.blocks_mut() = picked;
        for id in excerpt.referenced_images() {
            excerpt.set_image_raw(id, self.image(id).cloned());
        }
        Some(excerpt)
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
