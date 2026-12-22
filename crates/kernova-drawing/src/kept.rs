//! Pictures made of shapes, kept for as long as what they show does not
//! change: blurs, patterns and gradients take too long to make for every
//! frame.

use crate::canvas::Bitmap;
use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How many dots are kept, four bytes to each.
const KEPT_DOTS: usize = 48_000_000;

/// Pictures already made, each under a number that is the same as long as
/// it looks the same ([`crate::look_key`]). Those not used for the longest
/// time are let go of first.
#[derive(Default)]
pub struct PictureCache {
    made: Mutex<Made>,
}

#[derive(Default)]
struct Made {
    things: HashMap<u64, Thing>,
    clock: u64,
    dots: usize,
}

struct Thing {
    what: Arc<dyn Any + Send + Sync>,
    dots: usize,
    used: u64,
}

impl PictureCache {
    /// The picture under `key`, made if it is not here.
    pub fn bitmap(&self, key: u64, make: impl FnOnce() -> Option<Bitmap>) -> Option<Arc<Bitmap>> {
        let dots = |made: &Option<Arc<Bitmap>>| {
            made.as_ref()
                .map_or(0, |bitmap| (bitmap.width() * bitmap.height()) as usize)
        };
        self.get(key, dots, || make().map(Arc::new))
            .as_ref()
            .clone()
    }

    /// What is under `key`, made if it is not here; `dots` says how large
    /// it is.
    pub(crate) fn get<T: Any + Send + Sync>(
        &self,
        key: u64,
        dots: impl FnOnce(&T) -> usize,
        make: impl FnOnce() -> T,
    ) -> Arc<T> {
        if let Ok(mut made) = self.made.lock() {
            made.clock += 1;
            let now = made.clock;
            if let Some(thing) = made.things.get_mut(&key)
                && let Ok(what) = thing.what.clone().downcast::<T>()
            {
                thing.used = now;
                return what;
            }
        }
        // Made without the lock, so that other shapes need not wait.
        let what = Arc::new(make());
        if let Ok(mut made) = self.made.lock() {
            let dots = dots(&what);
            let used = made.clock;
            made.dots += dots;
            let thing = Thing {
                what: what.clone(),
                dots,
                used,
            };
            if let Some(before) = made.things.insert(key, thing) {
                made.dots -= before.dots;
            }
            while made.dots > KEPT_DOTS && made.things.len() > 1 {
                let things = made.things.iter();
                let oldest = things
                    .min_by_key(|(_, thing)| thing.used)
                    .map(|(key, _)| *key);
                if let Some(thing) = oldest.and_then(|key| made.things.remove(&key)) {
                    made.dots -= thing.dots;
                }
            }
        }
        what
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(side: u32) -> Option<Bitmap> {
        Bitmap::new(side, side, vec![0; (side * side * 4) as usize])
    }

    #[test]
    fn a_picture_is_made_once_until_it_must_go() {
        let cache = PictureCache::default();
        let first = cache.bitmap(1, || square(4)).unwrap();
        let again = cache.bitmap(1, || panic!("made twice")).unwrap();
        assert_eq!(first.id(), again.id());
        // Two that do not fit together: the older one goes.
        cache.bitmap(2, || square(6000));
        cache.bitmap(3, || square(6000));
        let third = cache.bitmap(3, || panic!("made twice"));
        assert!(third.is_some());
        let mut made = false;
        cache.bitmap(2, || {
            made = true;
            square(4)
        });
        assert!(made);
        assert_ne!(cache.bitmap(1, || square(4)).unwrap().id(), first.id());
    }
}
