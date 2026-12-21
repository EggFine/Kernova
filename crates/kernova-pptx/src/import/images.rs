//! The pictures slides show, each part read once.

use super::{Warning, Warnings};
use crate::package::Package;
use kernova_slides::{ImageData, ImageId};
use std::collections::{BTreeMap, HashMap};

/// The most picture data read from one file, unpacked: more is refused, so
/// a small malicious file cannot exhaust memory.
pub(crate) const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// The pictures read so far, by part name.
#[derive(Default)]
pub(crate) struct Images {
    by_part: HashMap<String, Option<ImageId>>,
    total: u64,
    pub data: BTreeMap<ImageId, ImageData>,
}

impl Images {
    /// The id of the picture in `part`, reading it the first time; `None`
    /// for a part that is missing, too large or not a picture Kernova
    /// knows.
    pub fn get(
        &mut self,
        package: &mut Package<'_>,
        part: &str,
        warnings: &mut Warnings,
    ) -> Option<ImageId> {
        let key = part.to_ascii_lowercase();
        if let Some(id) = self.by_part.get(&key) {
            return *id;
        }
        let id = self.read(package, part, warnings);
        self.by_part.insert(key, id);
        id
    }

    fn read(
        &mut self,
        package: &mut Package<'_>,
        part: &str,
        warnings: &mut Warnings,
    ) -> Option<ImageId> {
        if self.total >= MAX_IMAGE_BYTES {
            warnings.add(Warning::TooManyPictures);
            return None;
        }
        let bytes = match package.read(part) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                warnings.add(Warning::MissingPictures);
                return None;
            }
            Err(_) => {
                warnings.add(Warning::MissingPictures);
                return None;
            }
        };
        self.total += bytes.len() as u64;
        if self.total > MAX_IMAGE_BYTES {
            warnings.add(Warning::TooManyPictures);
            return None;
        }
        let Some(data) = ImageData::from_bytes(bytes) else {
            warnings.add(Warning::UnknownPictures);
            return None;
        };
        let id = ImageId(self.data.keys().next_back().map_or(1, |id| id.0 + 1));
        self.data.insert(id, data);
        Some(id)
    }
}
