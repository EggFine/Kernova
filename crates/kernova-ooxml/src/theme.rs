//! A file's theme part: the colours and fonts that what is in the file can
//! follow. All three kinds of Office file have the same one.

use crate::tree::Elem;
use crate::xml::{Element, Writer};
use kernova_theme::{Color, FontPair, Theme, ThemeColors, ThemeFonts};

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// The children of `a:majorFont` and `a:minorFont`.
const FONTS: &[&str] = &["a:latin", "a:ea", "a:cs", "a:font", "a:extLst"];

/// The slots of `a:clrScheme`, in their order.
const SLOTS: &[&str] = &[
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

/// What a theme part says.
#[derive(Clone, Debug, PartialEq)]
pub struct FileTheme {
    /// The theme, with the Office theme's colours and fonts where the part
    /// names none.
    pub theme: Theme,
    /// The names of the fonts that the part does have, such as `+mn-lt`.
    pub fonts: Vec<&'static str>,
}

impl FileTheme {
    /// Reads an `a:theme` part.
    pub fn read(root: &Element) -> FileTheme {
        let mut theme = Theme::default();
        let mut fonts = Vec::new();
        if let Some(name) = root.attr("name").filter(|name| !name.trim().is_empty()) {
            theme.name = name.to_owned();
        }
        let elements = root.child("a:themeElements");
        if let Some(scheme) = elements.and_then(|elements| elements.child("a:clrScheme")) {
            let color = |slot: &str| scheme.child(&format!("a:{slot}")).and_then(color_in);
            let colors = &mut theme.colors;
            let [a1, a2, a3, a4, a5, a6] = &mut colors.accents;
            for (slot, own) in [
                ("dk1", &mut colors.dark1),
                ("lt1", &mut colors.light1),
                ("dk2", &mut colors.dark2),
                ("lt2", &mut colors.light2),
                ("accent1", a1),
                ("accent2", a2),
                ("accent3", a3),
                ("accent4", a4),
                ("accent5", a5),
                ("accent6", a6),
                ("hlink", &mut colors.link),
                ("folHlink", &mut colors.followed_link),
            ] {
                if let Some(color) = color(slot) {
                    *own = color;
                }
            }
        }
        if let Some(scheme) = elements.and_then(|elements| elements.child("a:fontScheme")) {
            for (element, own, [latin, east_asian]) in [
                (
                    "a:majorFont",
                    &mut theme.fonts.heading,
                    [ThemeFonts::HEADING_LATIN, ThemeFonts::HEADING_EAST_ASIAN],
                ),
                (
                    "a:minorFont",
                    &mut theme.fonts.body,
                    [ThemeFonts::BODY_LATIN, ThemeFonts::BODY_EAST_ASIAN],
                ),
            ] {
                let Some(font) = scheme.child(element) else {
                    continue;
                };
                if let Some(typeface) = typeface(font.child("a:latin")) {
                    own.latin = typeface;
                    fonts.push(latin);
                }
                // Office leaves `a:ea` empty and names a font for each
                // script; Kernova's text is Simplified Chinese.
                let hans = font
                    .children_named("a:font")
                    .find(|font| font.attr("script").map(str::trim) == Some("Hans"));
                if let Some(typeface) = typeface(font.child("a:ea")).or_else(|| typeface(hans)) {
                    own.east_asian = typeface;
                    fonts.push(east_asian);
                }
            }
        }
        FileTheme { theme, fonts }
    }
}

fn typeface(font: Option<&Element>) -> Option<String> {
    let typeface = font?.attr("typeface")?.trim();
    (!typeface.is_empty()).then(|| typeface.to_owned())
}

/// The colour in a slot of the colour scheme.
fn color_in(slot: &Element) -> Option<Color> {
    slot.elements().find_map(|color| match &*color.name {
        "a:srgbClr" => Color::from_hex(color.attr("val")?.trim()),
        "a:sysClr" => color
            .attr("lastClr")
            .and_then(|hex| Color::from_hex(hex.trim()))
            .or_else(|| match color.attr("val")? {
                "window" => Some(Color::WHITE),
                _ => Some(Color::BLACK),
            }),
        _ => None,
    })
}

/// Writes a theme part: the theme's colours and fonts, and the three entries
/// each style list must have.
pub fn write(name: &str, colors: &ThemeColors, fonts: &ThemeFonts) -> String {
    let mut w = Writer::new();
    w.open("a:theme", &[("xmlns:a", NS_A), ("name", name)]);
    w.open("a:themeElements", &[]);
    w.open("a:clrScheme", &[("name", name)]);
    for (slot, color) in colors.slots() {
        let element = format!("a:{slot}");
        w.open(&element, &[]);
        // Black and white are the system's, as in Office's own themes.
        match (slot, color.to_hex().as_str()) {
            ("dk1", "000000") => {
                w.empty("a:sysClr", &[("val", "windowText"), ("lastClr", "000000")]);
            }
            ("lt1", "FFFFFF") => {
                w.empty("a:sysClr", &[("val", "window"), ("lastClr", "FFFFFF")]);
            }
            (_, hex) => w.empty("a:srgbClr", &[("val", hex)]),
        }
        w.close(&element);
    }
    w.close("a:clrScheme");
    w.open("a:fontScheme", &[("name", name)]);
    for (element, fonts) in [
        ("a:majorFont", &fonts.heading),
        ("a:minorFont", &fonts.body),
    ] {
        w.open(element, &[]);
        w.empty("a:latin", &[("typeface", &fonts.latin)]);
        w.empty("a:ea", &[("typeface", &fonts.east_asian)]);
        w.empty("a:cs", &[("typeface", "")]);
        if !fonts.east_asian.is_empty() {
            w.empty(
                "a:font",
                &[("script", "Hans"), ("typeface", &fonts.east_asian)],
            );
        }
        w.close(element);
    }
    w.close("a:fontScheme");
    w.open("a:fmtScheme", &[("name", "Office")]);
    let solid = |w: &mut Writer| {
        w.open("a:solidFill", &[]);
        w.empty("a:schemeClr", &[("val", "phClr")]);
        w.close("a:solidFill");
    };
    w.open("a:fillStyleLst", &[]);
    for _ in 0..3 {
        solid(&mut w);
    }
    w.close("a:fillStyleLst");
    w.open("a:lnStyleLst", &[]);
    for width in ["6350", "12700", "19050"] {
        w.open(
            "a:ln",
            &[
                ("w", width),
                ("cap", "flat"),
                ("cmpd", "sng"),
                ("algn", "ctr"),
            ],
        );
        solid(&mut w);
        w.empty("a:prstDash", &[("val", "solid")]);
        w.empty("a:miter", &[("lim", "800000")]);
        w.close("a:ln");
    }
    w.close("a:lnStyleLst");
    w.open("a:effectStyleLst", &[]);
    for _ in 0..3 {
        w.open("a:effectStyle", &[]);
        w.empty("a:effectLst", &[]);
        w.close("a:effectStyle");
    }
    w.close("a:effectStyleLst");
    w.open("a:bgFillStyleLst", &[]);
    for _ in 0..3 {
        solid(&mut w);
    }
    w.close("a:bgFillStyleLst");
    w.close("a:fmtScheme");
    w.close("a:themeElements");
    w.empty("a:objectDefaults", &[]);
    w.empty("a:extraClrSchemeLst", &[]);
    w.close("a:theme");
    w.finish()
}

/// Changes a theme part, by its root element, where its colours and fonts
/// are not what they `was`. Its effects and what Kernova does not know stay.
pub fn change(
    root: &mut Elem,
    (was_colors, was_fonts): (&ThemeColors, &ThemeFonts),
    (name, colors, fonts): (&str, &ThemeColors, &ThemeFonts),
) {
    if root.attr("name") != Some(name) {
        root.set_attr("name", name);
    }
    if let Some(scheme) = root.at_mut(&["a:themeElements", "a:clrScheme"])
        && was_colors != colors
    {
        scheme.set_attr("name", name);
        for ((slot, was), (_, now)) in was_colors.slots().into_iter().zip(colors.slots()) {
            if was != now {
                set_color(scheme, slot, now);
            }
        }
    }
    if let Some(scheme) = root.at_mut(&["a:themeElements", "a:fontScheme"])
        && was_fonts != fonts
    {
        scheme.set_attr("name", name);
        for (element, was, now) in [
            ("a:majorFont", &was_fonts.heading, &fonts.heading),
            ("a:minorFont", &was_fonts.body, &fonts.body),
        ] {
            if let Some(fonts) = scheme.child_mut(element) {
                set_fonts(fonts, was, now);
            }
        }
    }
}

fn set_color(scheme: &mut Elem, slot: &str, color: Color) {
    let slot = scheme.child_or_insert(&format!("a:{slot}"), SLOTS);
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
