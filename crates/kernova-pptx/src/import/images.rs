//! The pictures slides show, each part read once.

use super::{Warning, Warnings};
use crate::package::Parts;
use kernova_ooxml::cards::{self, Card};
use kernova_slides::{ImageData, ImageId};
use std::collections::{BTreeMap, HashMap};

/// The most picture data read from one file, unpacked: more is refused, so
/// a small malicious file cannot exhaust memory.
pub(crate) const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// The pictures read so far, by part name.
#[derive(Default)]
pub(crate) struct Images {
    by_part: HashMap<String, Option<ImageId>>,
    /// The names of the parts they were read from, as the file has them.
    names: HashMap<ImageId, String>,
    cards: HashMap<(Card, (u32, u32)), ImageId>,
    total: u64,
    pub data: BTreeMap<ImageId, ImageData>,
}

impl Images {
    /// The id of the picture in `part`, reading it the first time; `None`
    /// for a part that is missing, too large or not a picture Kernova
    /// knows.
    pub fn get(
        &mut self,
        package: &mut dyn Parts,
        part: &str,
        warnings: &mut Warnings,
    ) -> Option<ImageId> {
        let key = part.to_ascii_lowercase();
        if let Some(id) = self.by_part.get(&key) {
            return *id;
        }
        let id = self.read(package, part, warnings);
        self.by_part.insert(key, id);
        if let Some(id) = id {
            self.names.insert(id, part.to_owned());
        }
        id
    }

    fn read(
        &mut self,
        package: &mut dyn Parts,
        part: &str,
        warnings: &mut Warnings,
    ) -> Option<ImageId> {
        if self.total >= MAX_IMAGE_BYTES {
            warnings.add(Warning::TooManyPictures);
            return None;
        }
        let bytes = match package.read(part) {
            Ok(Some(bytes)) => bytes,
            Ok(None) | Err(_) => return None,
        };
        self.total += bytes.len() as u64;
        if self.total > MAX_IMAGE_BYTES {
            warnings.add(Warning::TooManyPictures);
            return None;
        }
        let data = ImageData::from_bytes(bytes)?;
        Some(self.add(data))
    }

    fn add(&mut self, data: ImageData) -> ImageId {
        let id = ImageId(self.data.keys().next_back().map_or(1, |id| id.0 + 1));
        self.data.insert(id, data);
        id
    }

    /// The picture of a card for a frame of this size in EMU.
    pub fn card(&mut self, card: Card, width: i64, height: i64) -> Option<ImageId> {
        let size = cards::size(width, height);
        if let Some(id) = self.cards.get(&(card, size)) {
            return Some(*id);
        }
        let id = self.add(ImageData::from_bytes(cards::draw(card, size, ""))?);
        self.cards.insert((card, size), id);
        Some(id)
    }

    /// The part each picture was read from.
    pub fn parts(&self) -> &HashMap<ImageId, String> {
        &self.names
    }
}
