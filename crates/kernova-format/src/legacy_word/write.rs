//! A Word 97 binary writer. No installed office suite or conversion process.
//! All visible content is in WordDocument, 1Table and Data.
mod binary;
mod floating;
mod formatting;
mod layout;
mod notes;
mod pictures;
mod review;
pub(super) use layout::restore;

use super::MAX_FILE_SIZE;
use crate::FormatError as Error;
use binary::{Bytes, File, LIMIT, Runs};
use kernova_document::{
    Block, BlockId, Document, FieldKind, ImageId, ListId, Paragraph, Section, SectionId, StoryKind,
};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
};

type Result<T> = std::result::Result<T, Error>;
const COMPLEX: Error = Error::WriteDoc("文档含有暂时无法完整写入的内容，请另存为 .docx 或 .knd。");

pub(crate) fn export(doc: &Document) -> Result<Vec<u8>> {
    // Even things we cannot interpret survive an open/save or an undo back
    // to the original. Never return the old file if content has changed.
    if let Some(source) = doc.source()
        && let Some(original) = source.binary_word()
        && !doc.settings().remove_personal_information
        && let Ok(before) = kernova_docx::import(source.bytes())
    {
        if before.document == *doc {
            return Ok(original.to_vec());
        }
        if before.document.blocks().len() == doc.blocks().len() {
            let changes: Vec<_> = before
                .document
                .paragraphs()
                .zip(doc.paragraphs())
                .filter(|((_, old), (_, new))| old != new)
                .map(|((_, old), (_, new))| (old.text(), new.text()))
                .collect();
            // Only keep a surgical edit if the independent reader recovers
            // the entire edited document, including all formatting.
            if !changes.is_empty()
                && let Some(bytes) = super::records::replace_text(original, &changes)
                && super::import(&bytes).is_ok_and(|read| read.document == *doc)
            {
                return Ok(bytes);
            }
        }
    }
    // Section and structural revisions are carried by the source package
    // only. Writing the current appearance would silently accept them.
    if kernova_docx::kept_changes(doc) != 0 {
        return Err(COMPLEX);
    }
    let mut doc = doc.for_file().without_unused();
    doc.transcode_images(pictures::compatible)?;
    let notes = notes::read(&doc)?;
    let file = Writer::build(&doc, &notes)?;
    // Like DOCX, notes use numbered placeholders with their text kept in
    // the source. Recreate these from the standard note stories on open.
    let layout = if notes.is_empty() {
        layout::encode(&doc, &file)
    } else {
        Vec::new()
    };
    if notes.is_empty() && layout.is_empty() {
        return Err(Error::WriteDoc(
            "无法完整保留编辑信息，请另存为 .docx 或 .knd。",
        ));
    }
    let mut ole =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))?;
    ole.set_storage_clsid(
        "/",
        uuid::Uuid::from_u128(0x00020906_0000_0000_c000_000000000046),
    )?;
    for (name, bytes) in [
        ("WordDocument", &file.word),
        ("1Table", &file.table),
        ("Data", &file.data),
        (layout::NAME, &layout),
    ] {
        if !bytes.is_empty() {
            ole.create_stream(name)?.write_all(bytes)?;
        }
    }
    ole.flush()?;
    let content = ole.into_inner().into_inner();
    if content.len() as u64 > MAX_FILE_SIZE {
        return Err(LIMIT);
    }
    if !notes.is_empty() {
        let read = super::import(&content)?;
        let actual = read.document;
        let floating = |doc: &Document| {
            doc.paragraphs()
                .flat_map(|(_, p)| {
                    p.images()
                        .filter_map(|(_, image)| Some(image.placement?.wrap))
                })
                .collect::<Vec<_>>()
        };
        if !read.warnings.is_empty()
            || doc.plain_text() != actual.plain_text()
            || notes::read(&actual)? != notes
            || floating(&actual) != floating(&doc)
        {
            return Err(COMPLEX);
        }
    }
    Ok(content)
}

struct Writer<'a> {
    doc: &'a Document,
    file: File,
    chpx: Runs,
    papx: Runs,
    faces: Vec<String>,
    lists: Vec<ListId>,
    fields: Vec<(u32, [u8; 2])>,
    picture_count: u32,
    drawings: Vec<floating::Drawing>,
    review: review::Review,
    note_marks: Vec<u32>,
}

impl<'a> Writer<'a> {
    fn build(doc: &'a Document, notes: &[notes::Note]) -> Result<File> {
        if doc
            .tables()
            .values()
            .any(|t| t.rows.iter().any(|r| !r.tracked.is_empty()))
            || doc.stories().any(|(_, kind)| {
                !matches!(
                    kind,
                    StoryKind::Header | StoryKind::Footer | StoryKind::Comment
                )
            })
        {
            return Err(COMPLEX);
        }
        let mut out = Self {
            doc,
            file: File::new(),
            chpx: Runs::default(),
            papx: Runs::default(),
            faces: vec!["Times New Roman".into(), "SimSun".into()],
            lists: Vec::new(),
            fields: Vec::new(),
            picture_count: 0,
            drawings: Vec::new(),
            review: review::Review::new(doc)?,
            note_marks: Vec::new(),
        };
        let mut sections = Vec::new();
        for span in doc.section_spans() {
            let section = doc.section(span.id).ok_or(COMPLEX)?;
            let blocks = &doc.blocks()[span.blocks];
            out.blocks(blocks, span.id != SectionId::LAST)?;
            sections.push((out.file.cp(), section));
        }
        let main = out.file.cp();
        let drawing_count = out.drawings.len();
        out.field_table(16, 0);
        if out.note_marks.len() != notes.len() {
            return Err(COMPLEX);
        }
        let foot = out.note_story(notes, false)?;
        if out.drawings.len() != drawing_count {
            return Err(COMPLEX);
        }
        let header_start = out.file.cp();
        out.headers(&sections)?;
        let headers = out.file.cp() - header_start;
        let with_headers = out.drawings.len();
        out.field_table(17, header_start);
        let annotation_start = out.file.cp();
        out.annotations(main)?;
        out.field_table(19, annotation_start);
        let end = out.note_story(notes, true)?;
        if out.note_marks.len() != notes.len() {
            return Err(COMPLEX);
        }
        if out.file.cp() > main {
            out.mark('\r', vec![0, 0]);
        }
        let limit = out.file.cp();
        for (part, table) in [(2, foot), (46, end)] {
            if let Some((mut refs, numbers)) = table {
                refs.long(limit);
                refs.extend(numbers);
                out.file.part(part, &refs);
            }
        }
        out.file.finish_text(main, headers);
        let styles = binary::styles();
        out.file.part(1, &styles);
        out.file.part(15, &binary::fonts(&out.faces)?);
        let mut dop = vec![0; 500];
        dop[0] = u8::from(doc.settings().different_even_pages);
        binary::put16(&mut dop, 10, 720);
        out.file.part(31, &dop);
        out.numbering()?;
        out.review.write_authors(&mut out.file);
        out.chpx.write(&mut out.file, false)?;
        out.papx.write(&mut out.file, true)?;

        let mut plc = Vec::new();
        plc.long(0);
        for (i, (cp, _)) in sections.iter().enumerate() {
            plc.long(if i + 1 == sections.len() { limit } else { *cp });
        }
        for (_, section) in sections {
            let props = formatting::section(section);
            plc.word(4);
            plc.long(out.file.word.len() as u32);
            plc.word(0);
            plc.long(u32::MAX);
            out.file.word.word(props.len() as u16);
            out.file.word.extend(props);
        }
        out.file.part(6, &plc);
        if out.drawings.len() != with_headers {
            return Err(COMPLEX);
        }
        floating::write(
            &mut out.file,
            doc,
            &out.drawings,
            drawing_count,
            header_start,
            limit,
        )?;
        out.file.finish()?;
        Ok(out.file)
    }

    fn mark(&mut self, ch: char, mut props: Vec<u8>) {
        if props.len() > 480 {
            // sprmPHugePapx stores the row's grpprl in Data.
            let at = self.file.data.len() as u32;
            self.file.data.word((props.len() - 2) as u16);
            self.file.data.extend_from_slice(&props[2..]);
            props.truncate(2);
            props.property(0x6646, at.to_le_bytes());
        }
        self.file.word.word(ch as u16);
        let end = self.file.word.len();
        self.chpx.push(end, Vec::new());
        self.papx.push(end, props);
    }

    fn blocks(&mut self, blocks: &[Block], ends_section: bool) -> Result<()> {
        let mut cursor = 0;
        while let Some(block) = blocks.get(cursor) {
            let p = block.as_paragraph().ok_or(COMPLEX)?;
            if let Some(cell) = p.cell {
                let table = self.doc.table(cell.table).ok_or(COMPLEX)?;
                let areas = table.area_grid();
                let first = cursor;
                for row in 0..table.rows.len() {
                    for col in 0..table.columns.len() {
                        let current = table.cell_at(cell.table, row, col).ok_or(COMPLEX)?;
                        let start = cursor;
                        while let Some(para) = blocks.get(cursor).and_then(Block::as_paragraph)
                            && para.cell == Some(current)
                        {
                            cursor += 1;
                            let next = blocks
                                .get(cursor)
                                .and_then(Block::as_paragraph)
                                .and_then(|p| p.cell);
                            self.paragraph(
                                blocks[cursor - 1].id,
                                para,
                                if next == Some(current) { '\r' } else { '\x07' },
                            )?;
                        }
                        if start == cursor {
                            if !areas.is_covered(row, col) {
                                return Err(COMPLEX);
                            }
                            self.mark('\x07', vec![0, 0, 0x16, 0x24, 1]);
                        }
                    }
                    self.mark('\x07', formatting::row_props(table, row)?);
                }
                if cursor == first {
                    return Err(COMPLEX);
                }
                if cursor == blocks.len()
                    || blocks
                        .get(cursor)
                        .and_then(Block::as_paragraph)
                        .is_some_and(|p| p.cell.is_some())
                {
                    self.mark(
                        if ends_section && cursor == blocks.len() {
                            '\x0c'
                        } else {
                            '\r'
                        },
                        vec![0, 0],
                    );
                }
            } else {
                cursor += 1;
                let mark = if ends_section && cursor == blocks.len() {
                    '\x0c'
                } else {
                    '\r'
                };
                self.paragraph(block.id, p, mark)?;
            }
        }
        if blocks.is_empty() {
            self.mark('\r', vec![0, 0]);
        }
        Ok(())
    }

    fn paragraph(&mut self, id: BlockId, p: &Paragraph, mark: char) -> Result<()> {
        if !p.tracked.is_empty() {
            return Err(COMPLEX);
        }
        let props = self.paragraph_props(p)?;
        let mut spans = Vec::new();
        let mut offset = 0;
        self.note_boundary(id, offset)?;
        for run in &p.runs {
            let start = self.file.word.len();
            let style = self.doc.effective_run_props(p, &run.props);
            let mut chp = self.character(&style)?;
            self.review.revisions(&run.props, &mut chp)?;
            if let Some(pic) = style.picture() {
                let data = self.doc.image(pic.image).ok_or(COMPLEX)?;
                use kernova_ooxml::cards::Card;
                let card = Card::of(&data.bytes);
                for _ in run.text.chars() {
                    if card == Some(Card::Note) {
                        self.note_marks.push(self.file.cp());
                        self.note_reference(chp.clone());
                        continue;
                    }
                    if card.is_some() {
                        return Err(COMPLEX);
                    }
                    let mut chp = chp.clone();
                    if let Some(pos) = pic.placement {
                        self.drawings.push(floating::Drawing {
                            cp: self.file.cp(),
                            pic,
                            pos,
                            outline: style.wrap_polygon.clone(),
                        });
                        chp.property(0x6a03, 0u32.to_le_bytes());
                        chp.property(0x0855, [1]);
                        self.file.word.word(8);
                        self.chpx.push(self.file.word.len(), chp);
                        continue;
                    }
                    chp.property(0x6a03, (self.file.data.len() as u32).to_le_bytes());
                    chp.property(0x0855, [1]);
                    self.picture_count += 1;
                    let pos =
                        pictures::picture(&mut self.file.data, self.picture_count, data, pic)?;
                    self.file.images.insert(
                        pic.image,
                        binary::ImageLocation::Data(pos, data.bytes.len()),
                    );
                    self.file.word.word(1);
                    self.chpx.push(self.file.word.len(), chp);
                }
            } else if let Some(field) = style.field {
                let (kind, name) = match field.kind {
                    FieldKind::PageNumber => (33, "PAGE"),
                    FieldKind::PageCount => (26, "NUMPAGES"),
                    FieldKind::SectionNumber => (65, "SECTION"),
                    FieldKind::SectionPageCount => (66, "SECTIONPAGES"),
                };
                for _ in run.text.chars() {
                    self.field(kind, name, "1", &chp);
                }
            } else if let Some(link) = &style.link {
                if link.contains(['"', '\r', '\n', '\x13', '\x14', '\x15']) {
                    return Err(COMPLEX);
                }
                let code = format!("HYPERLINK \"{link}\"");
                self.field(88, &code, &run.text, &chp);
            } else if !run.text.is_empty() {
                self.text(&run.text, &chp);
            }
            spans.push((start, self.file.word.len()));
            offset += run.text.len();
            self.note_boundary(id, offset)?;
        }
        self.file.spans.insert(id.0, spans);
        self.mark(mark, props);
        if self.file.word.len() > MAX_FILE_SIZE as usize {
            return Err(LIMIT);
        }
        Ok(())
    }

    fn text(&mut self, s: &str, props: &[u8]) {
        for ch in s.encode_utf16() {
            self.file.word.word(match ch {
                10 => 11,
                9 | 12 | 14 => ch,
                0..=31 => 0xfffd,
                _ => ch,
            });
        }
        self.chpx.push(self.file.word.len(), props.to_vec());
    }

    fn field(&mut self, kind: u8, instruction: &str, display: &str, chp: &[u8]) {
        let mut special = chp.to_vec();
        special.property(0x0855, [1]);
        for (c, code) in [(19, kind), (20, 0xff), (21, 0x80)] {
            self.fields.push((self.file.cp(), [c, code]));
            self.file.word.word(u16::from(c));
            self.chpx.push(self.file.word.len(), special.clone());
            if c == 19 {
                self.text(&format!(" {instruction} "), chp);
            }
            if c == 20 && !display.is_empty() {
                self.text(display, chp);
            }
        }
    }

    fn field_table(&mut self, index: usize, start: u32) {
        if self.fields.is_empty() {
            return;
        }
        let mut plc = Vec::new();
        for (cp, _) in &self.fields {
            plc.long(cp - start);
        }
        plc.long(self.file.cp() - start + 1);
        for (_, bytes) in self.fields.drain(..) {
            plc.extend(bytes);
        }
        self.file.part(index, &plc);
    }

    fn headers(&mut self, sections: &[(u32, &Section)]) -> Result<()> {
        if !self
            .doc
            .stories()
            .any(|(_, k)| matches!(k, StoryKind::Header | StoryKind::Footer))
        {
            return Ok(());
        }
        let start = self.file.cp();
        let mut plc = vec![0; 24]; // six separator stories
        for (_, section) in sections {
            let h = section.headers;
            let f = section.footers;
            for id in [h.even, h.usual, f.even, f.usual, h.first, f.first] {
                plc.long(self.file.cp() - start);
                if let Some(id) = id {
                    self.blocks(self.doc.story(id).ok_or(COMPLEX)?, false)?;
                    self.mark('\r', vec![0, 0]);
                }
            }
        }
        plc.long(self.file.cp() - start);
        self.mark('\r', vec![0, 0]);
        plc.long(self.file.cp() - start + 1);
        self.file.part(11, &plc);
        Ok(())
    }
}
