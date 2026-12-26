//! Word 97 comment references, range bookmarks, annotation text and
//! revision authors. All character positions are relative to their story.
use super::{
    BlockId, COMPLEX, Document, File, Result, Writer,
    binary::{Bytes, LIMIT, put32},
};
use kernova_document::{RunProps, Stamp, StoryId};
use std::collections::BTreeMap;

type Point = (u64, usize);
#[derive(Default)]
pub(super) struct Review {
    starts: BTreeMap<Point, Vec<StoryId>>,
    ends: BTreeMap<Point, Vec<StoryId>>,
    opened: BTreeMap<StoryId, u32>,
    notes: Vec<(StoryId, u32, u32)>,
    authors: Vec<String>,
}

fn name(table: &mut Vec<String>, stamp: &Stamp) -> Result<u16> {
    let author = stamp.author.name();
    let author = if author.is_empty() { "Unknown" } else { author };
    if author.encode_utf16().count() > 255 {
        return Err(LIMIT);
    }
    let i = table.iter().position(|s| s == author).unwrap_or_else(|| {
        table.push(author.into());
        table.len() - 1
    });
    u16::try_from(i).map_err(|_| LIMIT)
}

fn names(buf: &mut Vec<u8>, authors: Vec<String>) {
    for author in authors {
        buf.word(author.encode_utf16().count() as u16);
        buf.utf16(&author);
    }
}

fn date(stamp: &Stamp) -> u32 {
    let Some(at) = stamp.at else { return 0 };
    let (year, month, day) = at.date();
    let (hour, minute, _) = at.time();
    ((year - 1900).clamp(0, 511) as u32) << 20
        | u32::from(month) << 16
        | u32::from(day) << 11
        | u32::from(hour) << 6
        | u32::from(minute)
}

impl Review {
    pub(super) fn new(doc: &Document) -> Result<Self> {
        let mut result = Self::default();
        let mut marks = BTreeMap::new();
        for (id, p) in doc.paragraphs() {
            for (comment, range) in p.comment_ranges() {
                let start = (id.0, range.start);
                let end = (id.0, range.end);
                marks.entry(comment).or_insert((start, end)).1 = end;
            }
        }
        for (id, (start, end)) in marks {
            result.starts.entry(start).or_default().push(id);
            result.ends.entry(end).or_default().push(id);
        }
        if result.ends.values().map(Vec::len).sum::<usize>() != doc.comments().len() {
            return Err(COMPLEX);
        }
        Ok(result)
    }

    pub(super) fn revisions(&mut self, props: &RunProps, out: &mut Vec<u8>) -> Result<()> {
        if props.formatted().is_some() {
            return Err(COMPLEX);
        }
        for (change, flag, who, when) in [
            (props.inserted(), 0x0801, 0x4804, 0x6805),
            (props.deleted(), 0x0800, 0x4863, 0x6864),
        ] {
            if let Some(edit) = change {
                if self.authors.is_empty() {
                    self.authors.push("Unknown".into());
                }
                out.property(flag, [1]);
                out.property(who, name(&mut self.authors, &edit.by)?.to_le_bytes());
                out.property(when, date(&edit.by).to_le_bytes());
            }
        }
        Ok(())
    }

    pub(super) fn write_authors(self, file: &mut File) {
        if self.authors.is_empty() {
            return;
        }
        let mut table = Vec::new();
        table.word(0xffff);
        table.word(self.authors.len() as u16);
        table.word(0);
        names(&mut table, self.authors);
        file.part(51, &table);
    }
}

impl Writer<'_> {
    /// A reference is a special character immediately after the marked text.
    pub(super) fn note_boundary(&mut self, id: BlockId, offset: usize) -> Result<()> {
        let point = (id.0, offset);
        if let Some(starts) = self.review.starts.remove(&point) {
            for note in starts {
                self.review.opened.insert(note, self.file.cp());
            }
        }
        if let Some(ends) = self.review.ends.remove(&point) {
            for note in ends {
                let start = self.review.opened.remove(&note).ok_or(COMPLEX)?;
                self.review.notes.push((note, start, self.file.cp()));
                self.reference();
            }
        }
        Ok(())
    }

    fn reference(&mut self) {
        self.file.word.word(5);
        self.chpx.push(self.file.word.len(), vec![0x55, 0x08, 1]);
    }

    pub(super) fn annotations(&mut self, main: u32) -> Result<()> {
        if self.review.notes.len() != self.doc.comments().len() {
            return Err(COMPLEX);
        }
        let notes = std::mem::take(&mut self.review.notes);
        if notes.is_empty() {
            return Ok(());
        }
        let count = u16::try_from(notes.len()).map_err(|_| LIMIT)?;
        let start = self.file.cp();
        let mut authors = Vec::new();
        let mut refs = Vec::new();
        let mut descriptors = Vec::new();
        let mut texts = Vec::new();
        let mut bookmarks = Vec::new();
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        bookmarks.word(0xffff);
        bookmarks.word(count);
        bookmarks.word(10);
        for (i, (id, from, to)) in notes.into_iter().enumerate() {
            let note = self.doc.comment(id).ok_or(COMPLEX)?;
            refs.long(to);
            starts.push((from, i));
            ends.long(to);
            let mut initials = [0; 20];
            for (index, unit) in note.initials.encode_utf16().take(9).enumerate() {
                initials[0] += 1;
                super::binary::put16(&mut initials, 2 + 2 * index, unit);
            }
            descriptors.extend(initials);
            descriptors.word(name(&mut authors, &note.by)?);
            descriptors.long(0);
            descriptors.long(i as u32);
            texts.long(self.file.cp() - start);
            self.reference();
            self.blocks(self.doc.story(id).ok_or(COMPLEX)?, false)?;
        }
        refs.long(main + 1);
        ends.long(main + 1);
        refs.extend(descriptors);
        let mut ranges = Vec::new();
        starts.sort_unstable();
        for &(cp, _) in &starts {
            ranges.long(cp);
        }
        ranges.long(main + 1);
        for &(_, i) in &starts {
            ranges.long(i as u32);
            bookmarks.word(0);
            bookmarks.word(0x100);
            bookmarks.long(i as u32);
            bookmarks.long(u32::MAX);
        }
        texts.long(self.file.cp() - start);
        self.mark('\r', vec![0, 0]);
        let len = self.file.cp() - start;
        texts.long(len);
        put32(&mut self.file.word, 92, len);
        let mut owners = Vec::new();
        names(&mut owners, authors);
        for (idx, bytes) in [
            (4, refs),
            (5, texts),
            (36, owners),
            (37, bookmarks),
            (42, ranges),
            (43, ends),
        ] {
            self.file.part(idx, &bytes);
        }
        Ok(())
    }
}
