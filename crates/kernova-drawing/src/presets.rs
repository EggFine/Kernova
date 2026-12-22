//! DrawingML's 187 preset shapes (`a:prstGeom`), in Kernova's own notation:
//! see the `.geom` files beside this one, and [`crate::geometry`] for how
//! they are read.
//!
//! The shapes' and adjustments' names, the adjustments' defaults and
//! ranges, and the order of the connection sites are the file format's;
//! how the shapes are worked out is written here from their geometry.

use crate::geometry::{Definition, read};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

const FILES: [(&str, &str); 9] = [
    ("lines", include_str!("presets/lines.geom")),
    ("rectangles", include_str!("presets/rectangles.geom")),
    ("basic", include_str!("presets/basic.geom")),
    ("arrows", include_str!("presets/arrows.geom")),
    ("math", include_str!("presets/math.geom")),
    ("flowchart", include_str!("presets/flowchart.geom")),
    ("stars", include_str!("presets/stars.geom")),
    ("callouts", include_str!("presets/callouts.geom")),
    ("buttons", include_str!("presets/buttons.geom")),
];

static PRESETS: LazyLock<HashMap<String, Arc<Definition>>> = LazyLock::new(|| {
    let mut presets = HashMap::new();
    for (file, text) in FILES {
        // The tests read every file, so a mistake in one never ships.
        match read(text) {
            Ok(shapes) => {
                for (names, definition) in shapes {
                    let definition = Arc::new(definition);
                    for name in names {
                        presets.insert(name, definition.clone());
                    }
                }
            }
            Err(error) => debug_assert!(false, "{file}.geom, {error}"),
        }
    }
    presets
});

/// The definition of the preset shape `name`, such as `roundRect`.
pub fn preset(name: &str) -> Option<Arc<Definition>> {
    PRESETS.get(name).cloned()
}

/// The names of all preset shapes, in no order.
pub fn preset_names() -> impl Iterator<Item = &'static str> {
    PRESETS.keys().map(String::as_str)
}
