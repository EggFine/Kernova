//! Optional editing properties that Word 97 cannot represent exactly, such
//! as theme links, original style ids and sub-twip sizes. There is no second
//! text or image payload: references point into the standard Word streams.
//! Ignore stale metadata if another editor has changed any of those streams.
use super::binary::ImageLocation;
use super::{Document, File, Writer};
use kernova_document::IMAGE_CHAR;
use serde_json::{Value, json};
use std::io::{Cursor, Read};

pub(super) const NAME: &str = "KernovaLayout1";
const MAX_LAYOUT: usize = 16 * 1024 * 1024;

fn walk(
    model: &mut Value,
    mut visit: impl FnMut(u64, usize, &mut Value) -> Option<()>,
) -> Option<()> {
    let mut story = |part: &mut Value| -> Option<()> {
        for block in part.get_mut("blocks")?.as_array_mut()? {
            let id = block.get("id")?.as_u64()?;
            if let Some(runs) = block.get_mut("runs") {
                for (index, run) in runs.as_array_mut()?.iter_mut().enumerate() {
                    visit(id, index, run.get_mut("text")?)?;
                }
            }
        }
        Some(())
    };
    story(model)?;
    if let Some(stories) = model.get_mut("stories") {
        for s in stories.as_array_mut()? {
            story(s)?;
        }
    }
    Some(())
}

pub(super) fn encode(doc: &Document, file: &File) -> Vec<u8> {
    let Some(mut model) = serde_json::to_value(doc).ok() else {
        return Vec::new();
    };
    if walk(&mut model, |id, index, text| {
        let &(start, end) = file.spans.get(&id)?.get(index)?;
        if unpack(file.word.get(start..end)?)? != text.as_str()? {
            return None;
        }
        *text = json!([start, end]);
        Some(())
    })
    .is_none()
    {
        return Vec::new();
    }
    let data = serde_json::to_vec(&(model, &file.images)).unwrap_or_default();
    if data.len() > MAX_LAYOUT {
        Vec::new()
    } else {
        data
    }
}

fn unpack(bytes: &[u8]) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut text = String::new();
    let mut field = false;
    for c in char::decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes),
    ) {
        let c = c.ok()?;
        match c {
            '\x13' => field = true,
            '\x14' if field => {
                field = false;
                if text.trim_start().starts_with("HYPERLINK ") {
                    text.clear();
                } else {
                    return Some(
                        IMAGE_CHAR.to_string().repeat(
                            bytes
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .filter(|b| **b == [19, 0])
                                .count(),
                        ),
                    );
                }
            }
            '\x15' => {}
            '\x01' | '\x08' => text.push(IMAGE_CHAR),
            '\x0b' => text.push('\n'),
            c => text.push(c),
        }
    }
    Some(text)
}

pub(in crate::legacy_word) fn restore(bytes: &[u8]) -> Option<Document> {
    let mut ole = cfb::CompoundFile::open(Cursor::new(bytes)).ok()?;
    if !ole.is_stream(NAME)
        || ole
            .walk()
            .any(|e| !e.is_root() && !matches!(e.name(), "WordDocument" | "Data" | "1Table" | NAME))
    {
        return None;
    }
    let mut read = |name: &str, limit: usize| -> Option<Vec<u8>> {
        let mut stream = ole.open_stream(name).ok()?;
        if stream.len() > bytes.len().min(limit) as u64 {
            return None;
        }
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).ok()?;
        Some(buf)
    };
    let layout = read(NAME, MAX_LAYOUT)?;
    let word = read("WordDocument", bytes.len())?;
    let table = read("1Table", bytes.len())?;
    let data = read("Data", bytes.len()).unwrap_or_default();
    let (mut model, images): (
        Value,
        std::collections::BTreeMap<kernova_document::ImageId, ImageLocation>,
    ) = serde_json::from_slice(&layout).ok()?;
    let mut room = word.len();
    walk(&mut model, |_, _, text| {
        let (start, end): (usize, usize) = serde_json::from_value(text.take()).ok()?;
        let span = word.get(start..end)?;
        room = room.checked_sub(span.len())?;
        *text = Value::String(unpack(span)?);
        Some(())
    })?;
    let mut doc: Document = serde_json::from_value(model).ok()?;
    if images.len() != doc.images().len() {
        return None;
    }
    let mut room = data.len() + word.len();
    for (id, location) in images {
        let (stream, at, len) = match location {
            ImageLocation::Data(at, len) => (&data, at, len),
            ImageLocation::Word { at, len } => (&word, at, len),
        };
        room = room.checked_sub(len)?;
        doc.image(id)?;
        doc.set_image_bytes(id, stream.get(at..)?.get(..len)?);
    }
    // A stale side stream must never mask an external edit, even one
    // changing only the formatting or the headers.
    let generated = Writer::build(&doc, &[]).ok()?;
    (generated.word == word && generated.table == table && generated.data == data).then_some(doc)
}
