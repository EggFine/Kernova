//! Footnotes and endnotes are anchored to numbered marks in the main story.
//! The DOCX patcher resolves moves, copies and deletions of those marks.
use super::{
    COMPLEX, Document, Result, Writer,
    binary::{Bytes, LIMIT, put32},
};
use kernova_ooxml::{cards::Card, edit::Editor, tree::Elem};
use std::collections::BTreeMap;

#[derive(PartialEq)]
pub(super) struct Note {
    endnote: bool,
    text: String,
}

/// Leave non-text notes for DOCX rather than silently losing their contents.
fn note_text(note: &Elem) -> Option<String> {
    let mut text = String::new();
    let mut paragraphs = note.elements();
    let p = paragraphs.next()?;
    if !p.is("w:p") || paragraphs.next().is_some() {
        return None;
    }
    for run in p.elements() {
        match run.name() {
            "w:pPr" | "w:proofErr" => continue,
            "w:r" => {}
            _ => return None,
        }
        for item in run.elements() {
            match item.name() {
                "w:t" => text.push_str(&item.text()),
                "w:tab" => text.push('\t'),
                "w:rPr" | "w:footnoteRef" | "w:endnoteRef" => {}
                _ => return None,
            }
        }
    }
    (!text.trim().is_empty()).then_some(text)
}

fn extract(package: &[u8]) -> Option<Vec<Note>> {
    let mut editor = Editor::open(package).ok()?;
    let main = editor.related("", "/officeDocument").ok()??;
    let tree = editor.tree(&main, &[]).ok()??;
    let mut refs = Vec::new();
    tree.root.child("w:body")?.walk(&mut |element| {
        if element.is("w:footnoteReference") || element.is("w:endnoteReference") {
            let custom = element
                .attr("w:customMarkFollows")
                .is_some_and(kernova_ooxml::values::is_true);
            let id = element.attr("w:id").filter(|_| !custom).unwrap_or_default();
            refs.push((element.is("w:endnoteReference"), id.to_owned()));
        }
    });
    if refs.is_empty() || refs.len() > 32767 {
        return None;
    }
    let mut notes = BTreeMap::new();
    for (end, suffix, kind) in [
        (false, "/footnotes", "w:footnote"),
        (true, "/endnotes", "w:endnote"),
    ] {
        let Some(part) = editor.related(&main, suffix).ok()? else {
            continue;
        };
        let tree = editor.tree(&part, &[]).ok()??;
        for note in tree.root.children_named(kind) {
            if note.attr("w:type").is_some_and(|v| v != "normal") {
                continue;
            }
            notes.insert((end, note.attr("w:id")?.to_owned()), note_text(note));
        }
    }
    refs.into_iter()
        .map(|key| {
            Some(Note {
                endnote: key.0,
                text: notes.remove(&key)??,
            })
        })
        .collect()
}

pub(super) fn read(doc: &Document) -> Result<Vec<Note>> {
    if !doc
        .images()
        .values()
        .any(|image| Card::of(&image.bytes) == Some(Card::Note))
    {
        return Ok(Vec::new());
    }
    extract(&kernova_docx::export(doc)?).ok_or(COMPLEX)
}

/// The terminating CP in the reference PLC is the end of all stories.
type References = (Vec<u8>, Vec<u8>);

impl Writer<'_> {
    pub(super) fn note_reference(&mut self, mut chp: Vec<u8>) {
        chp.property(0x0855, [1]);
        chp.property(0x2a48, [1]);
        self.file.word.word(2);
        self.chpx.push(self.file.word.len(), chp);
    }

    pub(super) fn note_story(&mut self, notes: &[Note], end: bool) -> Result<Option<References>> {
        let start = self.file.cp();
        let mut refs = Vec::new();
        let mut numbers = Vec::new();
        let mut offsets = Vec::new();
        for (i, note) in notes.iter().enumerate().filter(|(_, n)| n.endnote == end) {
            refs.long(self.note_marks[i]);
            numbers.word(u16::try_from(refs.len() / 4).map_err(|_| LIMIT)?);
            offsets.long(self.file.cp() - start);
            self.note_reference(Vec::new());
            self.text(&note.text, &[0x43, 0x4a, 20, 0]);
            self.mark('\r', vec![0, 0]);
        }
        if refs.is_empty() {
            return Ok(None);
        }
        offsets.long(self.file.cp() - start);
        self.mark('\r', vec![0, 0]);
        let len = self.file.cp() - start;
        offsets.long(len);
        put32(&mut self.file.word, if end { 96 } else { 80 }, len);
        self.file.part(if end { 47 } else { 3 }, &offsets);
        Ok(Some((refs, numbers)))
    }
}
