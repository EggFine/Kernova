//! How a colour is written.

use crate::xml::Writer;
use kernova_ooxml::tree::Elem;
use kernova_slides::{Color, Share};

/// The element of a colour: `a:schemeClr` for one of the theme's, or
/// `a:srgbClr`, and what is done to it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spelled {
    name: &'static str,
    value: String,
    changes: Vec<(&'static str, String)>,
}

impl Spelled {
    pub fn of(color: Color) -> Spelled {
        let mut changes = Vec::new();
        let mut change = |name, value: Share, usual: Share| {
            if value != usual {
                changes.push((name, value.0.to_string()));
            }
        };
        let (name, value) = match color.theme_color() {
            Some(theme) => {
                change("a:tint", theme.tint, Share::ALL);
                change("a:shade", theme.shade, Share::ALL);
                change("a:satMod", theme.sat_mod, Share::ALL);
                change("a:lumMod", theme.lum_mod, Share::ALL);
                change("a:lumOff", theme.lum_off, Share::NONE);
                ("a:schemeClr", theme.slot.name().to_owned())
            }
            None => ("a:srgbClr", color.to_hex()),
        };
        change("a:alpha", color.alpha(), Share::ALL);
        Spelled {
            name,
            value,
            changes,
        }
    }

    pub fn write(&self, w: &mut Writer) {
        let attrs = [("val", self.value.as_str())];
        if self.changes.is_empty() {
            w.empty(self.name, &attrs);
            return;
        }
        w.open(self.name, &attrs);
        for (name, value) in &self.changes {
            w.empty(name, &[("val", value)]);
        }
        w.close(self.name);
    }

    /// The element, to put into `near`.
    pub fn element(&self, near: &Elem) -> Elem {
        let color = Elem::new(near.scope(), self.name).with("val", self.value.as_str());
        self.changes.iter().fold(color, |color, (name, value)| {
            color.holding(Elem::new(near.scope(), name).with("val", value.as_str()))
        })
    }
}
