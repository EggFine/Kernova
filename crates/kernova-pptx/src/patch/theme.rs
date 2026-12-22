//! The theme and the size of the slides, which their masters have.
//!
//! These are changed before anything on a slide is looked at. What is
//! coloured by the theme follows it by itself then, and does not get a
//! colour of its own.

use super::{Patch, Pictures, is_same_background};
use crate::PptxError;
use crate::export::slide::{SlideRels, background_fill};
use crate::xml::Writer;
use kernova_ooxml::shapes::Spelled;
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Color, FontPair, SlideSize};

/// The children of `a:majorFont` and `a:minorFont`.
const FONTS: &[&str] = &["a:latin", "a:ea", "a:cs", "a:font", "a:extLst"];

impl Patch<'_, '_> {
    /// Changes the theme and the slide size. Tells whether either did.
    pub(super) fn restyle(&mut self) -> Result<bool, PptxError> {
        let own = &self.origins.own().read.presentation;
        let (was_size, was) = (own.slide_size(), own.theme().clone());
        let pictures = Pictures::new(own.images(), self.now.images());
        let now = self.now.theme();
        let same_background =
            is_same_background(was.background.as_ref(), now.background.as_ref(), &pictures);
        let same_theme = was.name == now.name
            && was.colors == now.colors
            && was.fonts == now.fonts
            && was.dark == now.dark;
        let size = self.now.slide_size();
        if was_size != size {
            self.resize(was_size, size)?;
        }
        if same_theme && same_background {
            return Ok(was_size != size);
        }
        let Some(master) = self.first_master()? else {
            return Ok(was_size != size);
        };
        if let Some(part) = self.editor.related(&master, "/theme")?
            && let Some(mut tree) = self.editor.tree(&part, &[])?
        {
            let root = &mut tree.root;
            if was.name != now.name {
                root.set_attr("name", &now.name);
            }
            if let Some(scheme) = root.at_mut(&["a:themeElements", "a:clrScheme"]) {
                let slots = was.colors.slots().into_iter().zip(now.colors.slots());
                let mut changed = false;
                for ((slot, was), (_, now)) in slots {
                    if was != now {
                        changed = true;
                        set_color(scheme, slot, now);
                    }
                }
                if changed {
                    scheme.set_attr("name", &now.name);
                }
            }
            if let Some(scheme) = root.at_mut(&["a:themeElements", "a:fontScheme"])
                && was.fonts != now.fonts
            {
                scheme.set_attr("name", &now.name);
                for (name, was, now) in [
                    ("a:majorFont", &was.fonts.heading, &now.fonts.heading),
                    ("a:minorFont", &was.fonts.body, &now.fonts.body),
                ] {
                    if let Some(fonts) = scheme.child_mut(name) {
                        set_fonts(fonts, was, now);
                    }
                }
            }
            self.editor.put_tree(&part, &tree)?;
        }
        if let Some(mut tree) = self.editor.tree(&master, &[])? {
            // A master can have the second dark colour as its first one.
            if (was.dark != now.dark || now.background.is_none())
                && let Some(map) = tree.root.child_mut("p:clrMap")
            {
                let slots = if now.dark {
                    ["dk1", "lt1", "dk2", "lt2"]
                } else {
                    ["lt1", "dk1", "lt2", "dk2"]
                };
                for (name, slot) in ["bg1", "tx1", "bg2", "tx2"].into_iter().zip(slots) {
                    if map.attr(name) != Some(slot) {
                        map.set_attr(name, slot);
                    }
                }
            }
            // One that is the theme's own colour can be so by chance.
            let follows = now.background.is_some()
                || was.background_color() == now.background_color()
                || tree
                    .root
                    .at(&["p:cSld", "p:bg"])
                    .is_none_or(|background| background.any(&|e| is_plain_background(e)));
            if !(same_background && follows)
                && let Some(data) = tree.root.child_mut("p:cSld")
            {
                data.remove("p:bg");
                let mut rels = SlideRels::from(1_000_000_000);
                let markup = match &now.background {
                    Some(background) => {
                        let mut w = Writer::fragment();
                        background_fill(&mut w, self.now, background, &mut rels, &Spelled::of);
                        w.finish()
                    }
                    None => {
                        "<p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>"
                            .to_owned()
                    }
                };
                if let Some(Item::Elem(mut background)) =
                    data.fragment(&markup, "").into_iter().next()
                {
                    self.out(&master).settle(&mut background, &rels)?;
                    data.insert_ordered(background, &["p:bg", "p:spTree"]);
                }
            }
            self.editor.put_tree(&master, &tree)?;
        }
        Ok(true)
    }

    /// Gives the slides another size. What is on the masters and layouts
    /// grows with them, as new slides of Kernova's do.
    fn resize(&mut self, was: SlideSize, now: SlideSize) -> Result<(), PptxError> {
        let main = self.origins.main().to_owned();
        if let Some(mut tree) = self.editor.tree(&main, &[])? {
            let size = tree
                .root
                .child_or_insert("p:sldSz", super::deck::PRESENTATION);
            size.set_attr("cx", now.width.to_string());
            size.set_attr("cy", now.height.to_string());
            // The name of the old size, such as `screen16x9`.
            size.remove_attr("type");
            self.editor.put_tree(&main, &tree)?;
        }
        let scale = |value: &str, now: i64, was: i64| -> Option<String> {
            let value = value.trim().parse::<f64>().ok()?;
            Some(((value * now as f64 / was as f64).round() as i64).to_string())
        };
        for part in self.editor.parts() {
            let is_master = self.editor.content_type(&part).is_some_and(|kind| {
                kind.ends_with("presentationml.slideMaster+xml")
                    || kind.ends_with("presentationml.slideLayout+xml")
            });
            if !is_master {
                continue;
            }
            let Some(mut tree) = self.editor.tree(&part, &[])? else {
                continue;
            };
            let Some(shapes) = tree.root.at_mut(&["p:cSld", "p:spTree"]) else {
                continue;
            };
            each_shape(shapes, &mut |xfrm| {
                for (name, attrs) in [("a:off", ["x", "y"]), ("a:ext", ["cx", "cy"])] {
                    let Some(elem) = xfrm.child_mut(name) else {
                        continue;
                    };
                    for (attr, (now, was)) in attrs
                        .into_iter()
                        .zip([(now.width, was.width), (now.height, was.height)])
                    {
                        if let Some(value) = elem.attr(attr).and_then(|v| scale(v, now, was)) {
                            elem.set_attr(attr, value);
                        }
                    }
                }
            });
            self.editor.put_tree(&part, &tree)?;
        }
        Ok(())
    }
}

/// Whether a colour is "background 1" as it is.
fn is_plain_background(color: &Elem) -> bool {
    color.is("a:schemeClr") && color.attr("val") == Some("bg1") && color.elements().next().is_none()
}

/// Does something to the frames of the shapes that are on a page, a group
/// as one.
fn each_shape(tree: &mut Elem, f: &mut dyn FnMut(&mut Elem)) {
    for shape in tree.elements_mut() {
        let xfrm = match shape.name() {
            "p:sp" | "p:pic" | "p:cxnSp" => shape.at_mut(&["p:spPr", "a:xfrm"]),
            "p:grpSp" => shape.at_mut(&["p:grpSpPr", "a:xfrm"]),
            "p:graphicFrame" => shape.child_mut("p:xfrm"),
            "mc:AlternateContent" | "mc:Choice" | "mc:Fallback" => {
                each_shape(shape, f);
                None
            }
            _ => None,
        };
        if let Some(xfrm) = xfrm {
            f(xfrm);
        }
    }
}

fn set_color(scheme: &mut Elem, slot: &str, color: Color) {
    let name = format!("a:{slot}");
    const ORDER: &[&str] = &[
        "a:dk1",
        "a:lt1",
        "a:dk2",
        "a:lt2",
        "a:accent1",
        "a:accent2",
        "a:accent3",
        "a:accent4",
        "a:accent5",
        "a:accent6",
        "a:hlink",
        "a:folHlink",
        "a:extLst",
    ];
    let slot = scheme.child_or_insert(&name, ORDER);
    let color = Elem::new(slot.scope(), "a:srgbClr").with("val", color.to_hex());
    *slot.items_mut() = vec![color.into()];
}

fn set_fonts(fonts: &mut Elem, was: &FontPair, now: &FontPair) {
    if was.latin != now.latin {
        let latin = Elem::new(fonts.scope(), "a:latin").with("typeface", &now.latin);
        fonts.put(latin, FONTS);
    }
    if was.east_asian != now.east_asian {
        let font = Elem::new(fonts.scope(), "a:ea").with("typeface", &now.east_asian);
        fonts.put(font, FONTS);
        // Office takes the font for the language of the text first where
        // the one for all of East Asia is not named.
        for font in fonts.elements_mut() {
            if font.is("a:font") && font.attr("script") == Some("Hans") {
                font.set_attr("typeface", &now.east_asian);
            }
        }
    }
}
