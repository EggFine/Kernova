//! How shapes look, as DrawingML has it: fills, lines and effects, and in
//! [`form`] what they are drawn as.
//! Presentations read and write their shapes with it, and what all three
//! kinds of file hold alike, such as charts, can too.
//!
//! How a colour is written is up to a [`Spelling`]. A part that shows
//! pictures names them by relationships of its own, so what fills with one
//! asks for its id.

pub mod form;
mod merge;
mod read;
mod spelled;

pub use merge::merge;
pub use read::{Line, Reader, is_fill};
pub use spelled::{Spelled, Spelling};

use crate::xml::Writer;
use kernova_drawing::style::{
    Cap, Compound, Corner, Dash, Effects, EndSize, Fill, Gradient, GradientShape, Insets, Join,
    LineEnd, LineEndKind, Mirror, Outline, PictureColors, PictureFill, PictureId, PictureMode,
    Recolor, Shadow,
};

/// The names of DrawingML's preset dashes (`a:prstDash`).
pub const DASHES: &[(Dash, &str)] = &[
    (Dash::Solid, "solid"),
    (Dash::Dot, "dot"),
    (Dash::Dash, "dash"),
    (Dash::LongDash, "lgDash"),
    (Dash::DashDot, "dashDot"),
    (Dash::LongDashDot, "lgDashDot"),
    (Dash::LongDashDotDot, "lgDashDotDot"),
    (Dash::SystemDash, "sysDash"),
    (Dash::SystemDot, "sysDot"),
    (Dash::SystemDashDot, "sysDashDot"),
    (Dash::SystemDashDotDot, "sysDashDotDot"),
];

/// The names of what a line's end looks like (`a:headEnd` and `a:tailEnd`).
pub const LINE_ENDS: &[(LineEndKind, &str)] = &[
    (LineEndKind::None, "none"),
    (LineEndKind::Triangle, "triangle"),
    (LineEndKind::Stealth, "stealth"),
    (LineEndKind::Diamond, "diamond"),
    (LineEndKind::Oval, "oval"),
    (LineEndKind::Arrow, "arrow"),
];

/// Gives the relationship id of a picture; `None` for one there is not.
pub type PictureRels<'a> = &'a mut dyn FnMut(PictureId) -> Option<String>;

/// A share as DrawingML counts it, in hundred thousandths.
fn share(value: f32) -> String {
    ((f64::from(value) * 100_000.0).round() as i64).to_string()
}

/// An angle as DrawingML counts it, in 60 000ths of a degree.
fn angle(degrees: f32) -> String {
    ((f64::from(degrees) * 60_000.0).round() as i64).to_string()
}

/// A direction, from 0 up to a whole turn.
fn direction(degrees: f32) -> String {
    angle(degrees.rem_euclid(360.0) % 360.0)
}

fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

/// The fill's element, such as `a:solidFill`; `a:noFill` for none, and for
/// a picture there is not.
pub fn fill(w: &mut Writer, fill: &Fill, spell: Spelling, pictures: PictureRels) {
    match fill {
        Fill::None => w.empty("a:noFill", &[]),
        Fill::Solid(solid) => {
            w.open("a:solidFill", &[]);
            spell(*solid).write(w);
            w.close("a:solidFill");
        }
        Fill::Gradient(gradient) => gradient_fill(w, gradient, spell),
        Fill::Pattern(pattern) => {
            w.open("a:pattFill", &[("prst", pattern.pattern.name())]);
            for (name, shade) in [("a:fgClr", pattern.ink), ("a:bgClr", pattern.paper)] {
                w.open(name, &[]);
                spell(shade).write(w);
                w.close(name);
            }
            w.close("a:pattFill");
        }
        Fill::Picture(picture) => match pictures(picture.picture) {
            Some(id) => picture_fill(w, picture, &id, spell),
            None => w.empty("a:noFill", &[]),
        },
    }
}

fn gradient_fill(w: &mut Writer, gradient: &Gradient, spell: Spelling) {
    w.open("a:gradFill", &[("rotWithShape", flag(gradient.turns))]);
    w.open("a:gsLst", &[]);
    for stop in &gradient.stops {
        w.open("a:gs", &[("pos", &share(stop.at.clamp(0.0, 1.0)))]);
        spell(stop.color).write(w);
        w.close("a:gs");
    }
    w.close("a:gsLst");
    let (path, focus) = match gradient.shape {
        GradientShape::Linear { angle, scaled } => {
            let attrs = [("ang", &*direction(angle)), ("scaled", flag(scaled))];
            w.empty("a:lin", &attrs);
            w.close("a:gradFill");
            return;
        }
        GradientShape::Circle { focus } => ("circle", focus),
        GradientShape::Rectangle { focus } => ("rect", focus),
        GradientShape::Path { focus } => ("shape", focus),
    };
    w.open("a:path", &[("path", path)]);
    insets(w, "a:fillToRect", &focus);
    w.close("a:path");
    w.close("a:gradFill");
}

/// A relative rectangle, its sides that are not 0.
fn insets(w: &mut Writer, name: &str, insets: &Insets) {
    let sides = [
        ("l", insets.left),
        ("t", insets.top),
        ("r", insets.right),
        ("b", insets.bottom),
    ];
    let written = sides.map(|(name, side)| (name, share(side)));
    let attrs = written.iter().filter(|(_, side)| side != "0");
    let attrs: Vec<(&str, &str)> = attrs.map(|(name, side)| (*name, side.as_str())).collect();
    w.empty(name, &attrs);
}

/// The picture itself, `a:blip`: which it is, and how its colours and its
/// opacity are changed as it is shown.
pub fn blip(w: &mut Writer, id: &str, colors: &PictureColors, alpha: f32, spell: Spelling) {
    if colors.is_none() && alpha >= 1.0 {
        w.empty("a:blip", &[("r:embed", id)]);
        return;
    }
    w.open("a:blip", &[("r:embed", id)]);
    let (bright, contrast) = (share(colors.brightness), share(colors.contrast));
    let tones = [("bright", bright.as_str()), ("contrast", contrast.as_str())];
    let changed: Vec<_> = tones.into_iter().filter(|(_, by)| *by != "0").collect();
    if !changed.is_empty() {
        w.empty("a:lum", &changed);
    }
    match colors.recolor {
        None => {}
        Some(Recolor::Grayscale) => w.empty("a:grayscl", &[]),
        Some(Recolor::BlackAndWhite { threshold }) => {
            w.empty("a:biLevel", &[("thresh", &share(threshold))]);
        }
        Some(Recolor::Duotone { dark, light }) => {
            w.open("a:duotone", &[]);
            spell(dark).write(w);
            spell(light).write(w);
            w.close("a:duotone");
        }
    }
    if alpha < 1.0 {
        w.empty("a:alphaModFix", &[("amt", &share(alpha))]);
    }
    w.close("a:blip");
}

fn picture_fill(w: &mut Writer, picture: &PictureFill, id: &str, spell: Spelling) {
    let turns = flag(picture.turns);
    w.open("a:blipFill", &[("dpi", "0"), ("rotWithShape", turns)]);
    blip(w, id, &picture.colors, picture.alpha, spell);
    insets(w, "a:srcRect", &picture.crop);
    match picture.mode {
        PictureMode::Stretch { into } => {
            w.open("a:stretch", &[]);
            insets(w, "a:fillRect", &into);
            w.close("a:stretch");
        }
        PictureMode::Tile {
            x,
            y,
            scale_x,
            scale_y,
            mirror,
            align,
        } => {
            let flip = match mirror {
                Mirror::None => "none",
                Mirror::Horizontal => "x",
                Mirror::Vertical => "y",
                Mirror::Both => "xy",
            };
            let attrs = [
                ("tx", x.to_string()),
                ("ty", y.to_string()),
                ("sx", share(scale_x)),
                ("sy", share(scale_y)),
                ("flip", flip.into()),
                ("algn", corner(align).into()),
            ];
            w.empty("a:tile", &borrowed(&attrs));
        }
    }
    w.close("a:blipFill");
}

fn borrowed<'a>(attrs: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a str)> {
    attrs.iter().map(|(name, v)| (*name, v.as_str())).collect()
}

const CORNERS: &[(Corner, &str)] = &[
    (Corner::TopLeft, "tl"),
    (Corner::Top, "t"),
    (Corner::TopRight, "tr"),
    (Corner::Left, "l"),
    (Corner::Center, "ctr"),
    (Corner::Right, "r"),
    (Corner::BottomLeft, "bl"),
    (Corner::Bottom, "b"),
    (Corner::BottomRight, "br"),
];

fn corner(corner: Corner) -> &'static str {
    let mut names = CORNERS.iter();
    names
        .find(|(known, _)| *known == corner)
        .map_or("tl", |(_, name)| name)
}

/// The line's element, `a:ln`; what is as usual goes without saying.
pub fn outline(w: &mut Writer, outline: &Outline, spell: Spelling, pictures: PictureRels) {
    write_outline(w, outline, false, spell, pictures);
}

/// The line's element with all there is to say of it, for a place where
/// something else says how the rest is, such as the shape's style.
pub fn whole_outline(w: &mut Writer, outline: &Outline, spell: Spelling, pictures: PictureRels) {
    write_outline(w, outline, true, spell, pictures);
}

fn write_outline(
    w: &mut Writer,
    outline: &Outline,
    whole: bool,
    spell: Spelling,
    pictures: PictureRels,
) {
    let width = outline.width.to_string();
    let mut attrs = vec![("w", width.as_str())];
    match outline.cap {
        Cap::Flat if whole => attrs.push(("cap", "flat")),
        Cap::Flat => {}
        Cap::Square => attrs.push(("cap", "sq")),
        Cap::Round => attrs.push(("cap", "rnd")),
    }
    match outline.compound {
        Compound::Single if whole => attrs.push(("cmpd", "sng")),
        Compound::Single => {}
        Compound::Double => attrs.push(("cmpd", "dbl")),
        Compound::ThickThin => attrs.push(("cmpd", "thickThin")),
        Compound::ThinThick => attrs.push(("cmpd", "thinThick")),
        Compound::Triple => attrs.push(("cmpd", "tri")),
    }
    w.open("a:ln", &attrs);
    fill(w, &outline.ink, spell, pictures);
    match &outline.dash {
        Dash::Custom(dashes) => {
            w.open("a:custDash", &[]);
            for (dash, gap) in dashes {
                w.empty("a:ds", &[("d", &share(*dash)), ("sp", &share(*gap))]);
            }
            w.close("a:custDash");
        }
        preset => {
            let mut names = DASHES.iter();
            let name = names.find(|(dash, _)| dash == preset);
            let name = name.map_or("solid", |(_, name)| name);
            w.empty("a:prstDash", &[("val", name)]);
        }
    }
    match outline.join {
        Join::Round => w.empty("a:round", &[]),
        Join::Bevel => w.empty("a:bevel", &[]),
        Join::Miter(limit) => w.empty("a:miter", &[("lim", &share(limit))]),
    }
    line_end(w, "a:headEnd", outline.head, whole);
    line_end(w, "a:tailEnd", outline.tail, whole);
    w.close("a:ln");
}

fn line_end(w: &mut Writer, name: &str, end: LineEnd, whole: bool) {
    if end.kind == LineEndKind::None && !whole {
        return;
    }
    let size = |size: EndSize| match size {
        EndSize::Small => "sm",
        EndSize::Medium => "med",
        EndSize::Large => "lg",
    };
    let mut kinds = LINE_ENDS.iter();
    let kind = kinds.find(|(kind, _)| *kind == end.kind);
    let mut attrs = vec![("type", kind.map_or("none", |(_, name)| name))];
    if !end.is_plain() || (whole && end.kind != LineEndKind::None) {
        attrs.extend([("w", size(end.width)), ("len", size(end.length))]);
    }
    w.empty(name, &attrs);
}

/// The effects' element, `a:effectLst`; nothing where there are none.
pub fn effects(w: &mut Writer, effects: &Effects, spell: Spelling) {
    if !effects.is_none() {
        whole_effects(w, effects, spell);
    }
}

/// The effects' element also where there are none, for a place where
/// something else gives the shape its effects.
pub fn whole_effects(w: &mut Writer, effects: &Effects, spell: Spelling) {
    w.open("a:effectLst", &[]);
    if let Some(glow) = &effects.glow {
        w.open("a:glow", &[("rad", &glow.radius.to_string())]);
        spell(glow.color).write(w);
        w.close("a:glow");
    }
    if let Some(shadow) = &effects.inner_shadow {
        let attrs = [
            ("blurRad", shadow.blur.to_string()),
            ("dist", shadow.distance.to_string()),
            ("dir", direction(shadow.direction)),
        ];
        w.open("a:innerShdw", &borrowed(&attrs));
        spell(shadow.color).write(w);
        w.close("a:innerShdw");
    }
    if let Some(shadow) = &effects.shadow {
        outer_shadow(w, shadow, spell);
    }
    if let Some(reflection) = &effects.reflection {
        let attrs = [
            ("blurRad", reflection.blur.to_string()),
            ("stA", share(reflection.start_alpha)),
            ("endA", share(reflection.end_alpha)),
            ("endPos", share(reflection.end)),
            ("dist", reflection.distance.to_string()),
            // Straight down, turned over, from the shape's bottom edge.
            ("dir", angle(90.0)),
            ("sy", share(-1.0)),
            ("algn", "bl".into()),
            ("rotWithShape", "0".into()),
        ];
        w.empty("a:reflection", &borrowed(&attrs));
    }
    if let Some(radius) = effects.soft_edge {
        w.empty("a:softEdge", &[("rad", &radius.to_string())]);
    }
    w.close("a:effectLst");
}

fn outer_shadow(w: &mut Writer, shadow: &Shadow, spell: Spelling) {
    let mut attrs = vec![
        ("blurRad", shadow.blur.to_string()),
        ("dist", shadow.distance.to_string()),
        ("dir", direction(shadow.direction)),
    ];
    for (name, scale) in [("sx", shadow.scale_x), ("sy", shadow.scale_y)] {
        if scale != 1.0 {
            attrs.push((name, share(scale)));
        }
    }
    for (name, skew) in [("kx", shadow.skew_x), ("ky", shadow.skew_y)] {
        if skew != 0.0 {
            attrs.push((name, angle(skew)));
        }
    }
    attrs.push(("algn", corner(shadow.align).into()));
    attrs.push(("rotWithShape", flag(shadow.turns).into()));
    w.open("a:outerShdw", &borrowed(&attrs));
    spell(shadow.color).write(w);
    w.close("a:outerShdw");
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_drawing::style::{Glow, Pattern, PatternFill, Reflection};
    use kernova_drawing::{Color, Share};

    fn written(write: impl FnOnce(&mut Writer)) -> String {
        let mut w = Writer::fragment();
        write(&mut w);
        w.finish()
    }

    const BLUE: Color = Color::rgb(0x44, 0x72, 0xC4);

    #[test]
    fn fills_are_written_as_office_writes_them() {
        let mut rels = |picture: PictureId| (picture.0 == 7).then(|| "rId9".to_owned());
        let mut fill = |filled: Fill| written(|w| fill(w, &filled, &Spelled::of, &mut rels));
        assert_eq!(
            fill(BLUE.with_alpha(Share(40_000)).into()),
            r#"<a:solidFill><a:srgbClr val="4472C4"><a:alpha val="40000"/></a:srgbClr></a:solidFill>"#
        );
        assert_eq!(fill(Fill::None), "<a:noFill/>");
        let gradient = Gradient::linear(BLUE, Color::WHITE, -90.0);
        assert_eq!(
            fill(gradient.clone().into()),
            concat!(
                r#"<a:gradFill rotWithShape="1"><a:gsLst>"#,
                r#"<a:gs pos="0"><a:srgbClr val="4472C4"/></a:gs>"#,
                r#"<a:gs pos="100000"><a:srgbClr val="FFFFFF"/></a:gs></a:gsLst>"#,
                r#"<a:lin ang="16200000" scaled="0"/></a:gradFill>"#
            )
        );
        let round = Gradient {
            shape: GradientShape::Circle {
                focus: Insets::point(0.5, 0.5),
            },
            ..gradient
        };
        assert!(fill(round.into()).ends_with(concat!(
            r#"<a:path path="circle">"#,
            r#"<a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path></a:gradFill>"#
        )));
        let pattern = PatternFill {
            pattern: Pattern::Percent5,
            ink: BLUE,
            paper: Color::WHITE,
        };
        assert_eq!(
            fill(pattern.into()),
            concat!(
                r#"<a:pattFill prst="pct5"><a:fgClr><a:srgbClr val="4472C4"/></a:fgClr>"#,
                r#"<a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#
            )
        );
        let picture = PictureFill {
            alpha: 0.5,
            ..PictureId(7).into()
        };
        assert_eq!(
            fill(picture.into()),
            concat!(
                r#"<a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="rId9">"#,
                r#"<a:alphaModFix amt="50000"/></a:blip><a:srcRect/>"#,
                r#"<a:stretch><a:fillRect/></a:stretch></a:blipFill>"#
            )
        );
        let tiled = PictureFill {
            mode: PictureMode::tiled(),
            ..PictureId(7).into()
        };
        assert!(
            fill(tiled.into()).contains(
                r#"<a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/>"#
            )
        );
        let missing = PictureFill::from(PictureId(8));
        assert_eq!(fill(missing.into()), "<a:noFill/>");
    }

    #[test]
    fn lines_and_effects_keep_the_order_the_schema_wants() {
        let line = Outline {
            compound: Compound::Double,
            cap: Cap::Round,
            dash: Dash::Custom(vec![(3.0, 1.0)]),
            join: Join::Bevel,
            tail: LineEnd {
                kind: LineEndKind::Triangle,
                width: EndSize::Large,
                length: EndSize::Small,
            },
            ..Outline::new(BLUE, 38_100)
        };
        assert_eq!(
            written(|w| outline(w, &line, &Spelled::of, &mut |_| None)),
            concat!(
                r#"<a:ln w="38100" cap="rnd" cmpd="dbl"><a:solidFill><a:srgbClr val="4472C4"/>"#,
                r#"</a:solidFill><a:custDash><a:ds d="300000" sp="100000"/></a:custDash>"#,
                r#"<a:bevel/><a:tailEnd type="triangle" w="lg" len="sm"/></a:ln>"#
            )
        );
        let all = Effects {
            shadow: Some(Shadow::default()),
            glow: Some(Glow {
                color: BLUE,
                radius: 63_500,
            }),
            soft_edge: Some(12_700),
            reflection: Some(Reflection::default()),
            ..Effects::default()
        };
        assert_eq!(
            written(|w| effects(w, &all, &Spelled::of)),
            concat!(
                r#"<a:effectLst><a:glow rad="63500"><a:srgbClr val="4472C4"/></a:glow>"#,
                r#"<a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl" "#,
                r#"rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="40000"/></a:srgbClr>"#,
                r#"</a:outerShdw><a:reflection blurRad="6350" stA="50000" endA="300" "#,
                r#"endPos="55000" dist="0" dir="5400000" sy="-100000" algn="bl" "#,
                r#"rotWithShape="0"/><a:softEdge rad="12700"/></a:effectLst>"#
            )
        );
        assert_eq!(
            written(|w| effects(w, &Effects::default(), &Spelled::of)),
            ""
        );
    }
}
