//! Reading how shapes look.

use super::{CORNERS, DASHES, LINE_ENDS};
use crate::values::{is_true, parse_number, percentage};
use crate::xml::{Element, Node};
use kernova_drawing::Color;
use kernova_drawing::style::{
    Cap, Compound, Corner, Dash, Effects, EndSize, Fill, Glow, Gradient, GradientShape,
    InnerShadow, Insets, Join, LineEnd, MAX_STOPS, Mirror, Outline, Pattern, PatternFill,
    PictureColors, PictureFill, PictureId, PictureMode, Recolor, Reflection, Shadow, Stop,
};

/// The longest length read, in EMU: more than any page has.
const MAX_LENGTH: f64 = 1e13;

/// The width of a line that does not say its own, in EMU.
const USUAL_WIDTH: i64 = 9525;

/// Reads how the shapes of a part look.
pub struct Reader<'a> {
    /// The colour an element holds, such as `a:solidFill`.
    pub color: &'a dyn Fn(&Element) -> Option<Color>,
    /// The picture that a relationship of the part leads to.
    pub picture: &'a mut dyn FnMut(&str) -> Option<PictureId>,
    /// Set when something is shown only nearly as the file has it.
    pub nearly: bool,
}

/// What a line says of itself; the rest is for what it takes after to say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub ink: Option<Fill>,
    pub width: Option<i64>,
    pub cap: Option<Cap>,
    pub compound: Option<Compound>,
    pub dash: Option<Dash>,
    pub join: Option<Join>,
    pub head: Option<LineEnd>,
    pub tail: Option<LineEnd>,
}

impl Line {
    /// The line that has from `base` what it does not say itself.
    pub fn over(self, base: Line) -> Line {
        Line {
            ink: self.ink.or(base.ink),
            width: self.width.or(base.width),
            cap: self.cap.or(base.cap),
            compound: self.compound.or(base.compound),
            dash: self.dash.or(base.dash),
            join: self.join.or(base.join),
            head: self.head.or(base.head),
            tail: self.tail.or(base.tail),
        }
    }

    /// The line itself, `None` for one that nothing gives a colour.
    pub fn outline(self) -> Option<Outline> {
        let ink = self.ink.filter(|ink| !ink.is_none())?;
        let mut outline = Outline {
            ink,
            width: self.width.unwrap_or(USUAL_WIDTH),
            dash: self.dash.unwrap_or_default(),
            compound: self.compound.unwrap_or_default(),
            cap: self.cap.unwrap_or_default(),
            join: self.join.unwrap_or(Join::Round),
            head: self.head.unwrap_or_default(),
            tail: self.tail.unwrap_or_default(),
        };
        outline.repair();
        Some(outline)
    }
}

/// Whether an element is a fill. `a:grpFill`, which is the fill of the
/// group the shape is in, is none that can be read by itself.
pub fn is_fill(name: &str) -> bool {
    matches!(
        name,
        "a:noFill" | "a:solidFill" | "a:gradFill" | "a:blipFill" | "a:pattFill"
    )
}

fn length(element: &Element, name: &str) -> Option<i64> {
    let value = element.attr(name).and_then(parse_number)?;
    Some(value.clamp(-MAX_LENGTH, MAX_LENGTH).round() as i64)
}

fn share(element: &Element, name: &str) -> Option<f32> {
    element
        .attr(name)
        .and_then(percentage)
        .map(|value| value as f32)
}

/// An angle in degrees.
fn angle(element: &Element, name: &str) -> Option<f32> {
    let value = element.attr(name).and_then(parse_number)?;
    Some((value / 60_000.0) as f32)
}

fn direction(element: &Element, name: &str) -> f32 {
    angle(element, name).unwrap_or(0.0).rem_euclid(360.0)
}

fn insets(rect: Option<&Element>) -> Insets {
    let side = |name| rect.and_then(|rect| share(rect, name)).unwrap_or(0.0);
    Insets {
        left: side("l"),
        top: side("t"),
        right: side("r"),
        bottom: side("b"),
    }
}

fn corner(element: &Element, usual: Corner) -> Corner {
    let name = element.attr("algn");
    let mut corners = CORNERS.iter();
    corners
        .find(|(_, known)| Some(*known) == name)
        .map_or(usual, |(corner, _)| *corner)
}

impl Reader<'_> {
    /// The fill that `parent` says it has.
    pub fn fill_of(&mut self, parent: &Element) -> Option<Fill> {
        let fill = parent.elements().find(|elem| is_fill(&elem.name))?;
        Some(self.fill(fill))
    }

    /// A fill by its element. What cannot be found, a colour or a picture,
    /// makes it none.
    pub fn fill(&mut self, element: &Element) -> Fill {
        let fill = match element.name.as_str() {
            "a:solidFill" => (self.color)(element).map(Fill::Solid),
            "a:gradFill" => self.gradient(element).map(Fill::Gradient),
            "a:pattFill" => Some(Fill::Pattern(self.pattern(element))),
            "a:blipFill" => self.picture_fill(element).map(Fill::Picture),
            _ => None,
        };
        let mut fill = fill.unwrap_or_default();
        if !fill.is_sound() {
            self.nearly = true;
            fill.repair();
        }
        fill
    }

    fn gradient(&mut self, element: &Element) -> Option<Gradient> {
        let mut stops: Vec<Stop> = element
            .child("a:gsLst")?
            .children_named("a:gs")
            .filter_map(|stop| {
                Some(Stop {
                    at: share(stop, "pos").unwrap_or(0.0).clamp(0.0, 1.0),
                    color: (self.color)(stop)?,
                })
            })
            .collect();
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        let only = *stops.first()?;
        if stops.len() == 1 {
            stops.push(only);
        }
        if stops.len() > MAX_STOPS {
            self.nearly = true;
            stops = thinned(&stops);
        }
        let shape = match (element.child("a:lin"), element.child("a:path")) {
            (Some(line), _) => GradientShape::Linear {
                angle: direction(line, "ang"),
                scaled: line.attr("scaled").is_some_and(is_true),
            },
            (None, Some(path)) => {
                let focus = insets(path.child("a:fillToRect"));
                match path.attr("path") {
                    Some("circle") => GradientShape::Circle { focus },
                    Some("rect") => GradientShape::Rectangle { focus },
                    _ => GradientShape::Path { focus },
                }
            }
            (None, None) => GradientShape::Linear {
                angle: 0.0,
                scaled: false,
            },
        };
        if !insets(element.child("a:tileRect")).is_none() {
            self.nearly = true;
        }
        Some(Gradient {
            stops,
            shape,
            turns: element.attr("rotWithShape").is_none_or(is_true),
        })
    }

    fn pattern(&mut self, element: &Element) -> PatternFill {
        let color = |name: &str| element.child(name).and_then(|color| (self.color)(color));
        let known = element.attr("prst").and_then(Pattern::from_name);
        let pattern = PatternFill {
            pattern: known.unwrap_or(Pattern::Percent5),
            ink: color("a:fgClr").unwrap_or(Color::BLACK),
            paper: color("a:bgClr").unwrap_or(Color::WHITE),
        };
        self.nearly |= known.is_none();
        pattern
    }

    fn picture_fill(&mut self, element: &Element) -> Option<PictureFill> {
        let blip = element.child("a:blip")?;
        let Some(picture) = blip.attr("r:embed").and_then(|id| (self.picture)(id)) else {
            // It is elsewhere, or no picture that can be shown.
            self.nearly = true;
            return None;
        };
        let (colors, alpha) = self.blip(blip);
        let mode = match element.child("a:tile") {
            Some(tile) => PictureMode::Tile {
                x: length(tile, "tx").unwrap_or(0),
                y: length(tile, "ty").unwrap_or(0),
                scale_x: share(tile, "sx").unwrap_or(1.0),
                scale_y: share(tile, "sy").unwrap_or(1.0),
                mirror: match tile.attr("flip") {
                    Some("x") => Mirror::Horizontal,
                    Some("y") => Mirror::Vertical,
                    Some("xy") => Mirror::Both,
                    _ => Mirror::None,
                },
                align: corner(tile, Corner::TopLeft),
            },
            None => PictureMode::Stretch {
                into: insets(
                    element
                        .child("a:stretch")
                        .and_then(|stretch| stretch.child("a:fillRect")),
                ),
            },
        };
        Some(PictureFill {
            crop: insets(element.child("a:srcRect")),
            mode,
            alpha,
            colors,
            turns: element.attr("rotWithShape").is_none_or(is_true),
            ..picture.into()
        })
    }

    /// How a picture, `a:blip`, has its colours changed as it is shown, and
    /// how opaque it is.
    pub fn blip(&mut self, blip: &Element) -> (PictureColors, f32) {
        let mut colors = PictureColors::default();
        let mut alpha = 1.0;
        for change in blip.elements() {
            match change.name.as_str() {
                "a:alphaModFix" => {
                    alpha = share(change, "amt").unwrap_or(1.0).clamp(0.0, 1.0);
                }
                "a:lum" => {
                    let by = |name| share(change, name).unwrap_or(0.0).clamp(-1.0, 1.0);
                    (colors.brightness, colors.contrast) = (by("bright"), by("contrast"));
                }
                "a:grayscl" => colors.recolor = Some(Recolor::Grayscale),
                "a:biLevel" => {
                    let threshold = share(change, "thresh").unwrap_or(0.5).clamp(0.0, 1.0);
                    colors.recolor = Some(Recolor::BlackAndWhite { threshold });
                }
                "a:duotone" => {
                    // Each colour is read as what holds it alone.
                    let mut ends = change.elements().map(|end| {
                        let alone = Element {
                            name: "a:solidFill".into(),
                            children: vec![Node::Element(end.clone())],
                            ..Element::default()
                        };
                        (self.color)(&alone)
                    });
                    match (ends.next().flatten(), ends.next().flatten()) {
                        (Some(dark), Some(light)) => {
                            colors.recolor = Some(Recolor::Duotone { dark, light });
                        }
                        _ => self.nearly = true,
                    }
                }
                "a:extLst" => {}
                _ => self.nearly = true,
            }
        }
        (colors, alpha)
    }

    /// What a line, `a:ln`, says of itself.
    pub fn line(&mut self, element: &Element) -> Line {
        let cap = match element.attr("cap") {
            Some("flat") => Some(Cap::Flat),
            Some("sq") => Some(Cap::Square),
            Some("rnd") => Some(Cap::Round),
            _ => None,
        };
        let compound = match element.attr("cmpd") {
            Some("sng") => Some(Compound::Single),
            Some("dbl") => Some(Compound::Double),
            Some("thickThin") => Some(Compound::ThickThin),
            Some("thinThick") => Some(Compound::ThinThick),
            Some("tri") => Some(Compound::Triple),
            _ => None,
        };
        let mut line = Line {
            ink: self.fill_of(element),
            width: length(element, "w").map(|width| width.max(0)),
            cap,
            compound,
            ..Line::default()
        };
        for elem in element.elements() {
            match elem.name.as_str() {
                "a:prstDash" => {
                    let name = elem.attr("val");
                    let known = DASHES.iter().find(|(_, known)| Some(*known) == name);
                    line.dash = Some(known.map_or(Dash::Solid, |(dash, _)| dash.clone()));
                }
                "a:custDash" => {
                    let dashes = elem.children_named("a:ds").map(|dash| {
                        let length = |name| share(dash, name).unwrap_or(1.0).max(0.0);
                        (length("d"), length("sp"))
                    });
                    let dashes: Vec<_> = dashes.collect();
                    line.dash = Some(if dashes.is_empty() {
                        Dash::Solid
                    } else {
                        Dash::Custom(dashes)
                    });
                }
                "a:round" => line.join = Some(Join::Round),
                "a:bevel" => line.join = Some(Join::Bevel),
                "a:miter" => {
                    line.join = Some(share(elem, "lim").map_or(Join::default(), Join::Miter));
                }
                "a:headEnd" => line.head = Some(line_end(elem)),
                "a:tailEnd" => line.tail = Some(line_end(elem)),
                _ => {}
            }
        }
        line
    }

    /// The effects in an `a:effectLst`.
    pub fn effects(&mut self, element: &Element) -> Effects {
        let mut effects = Effects::default();
        for elem in element.elements() {
            let color = (self.color)(elem).unwrap_or(Color::BLACK);
            let far = |name| length(elem, name).unwrap_or(0).max(0);
            match elem.name.as_str() {
                "a:outerShdw" => {
                    effects.shadow = Some(Shadow {
                        color,
                        blur: far("blurRad"),
                        distance: far("dist"),
                        direction: direction(elem, "dir"),
                        scale_x: share(elem, "sx").unwrap_or(1.0),
                        scale_y: share(elem, "sy").unwrap_or(1.0),
                        skew_x: angle(elem, "kx").unwrap_or(0.0),
                        skew_y: angle(elem, "ky").unwrap_or(0.0),
                        align: corner(elem, Corner::Bottom),
                        turns: elem.attr("rotWithShape").is_none_or(is_true),
                    });
                }
                "a:innerShdw" => {
                    effects.inner_shadow = Some(InnerShadow {
                        color,
                        blur: far("blurRad"),
                        distance: far("dist"),
                        direction: direction(elem, "dir"),
                    });
                }
                "a:glow" => {
                    effects.glow = Some(Glow {
                        color,
                        radius: far("rad"),
                    });
                }
                "a:softEdge" => effects.soft_edge = Some(far("rad")),
                "a:reflection" => {
                    let straight = direction(elem, "dir") == 90.0
                        && share(elem, "sy") == Some(-1.0)
                        && share(elem, "stPos").unwrap_or(0.0) == 0.0;
                    self.nearly |= !straight;
                    let alpha = |name, usual| share(elem, name).unwrap_or(usual).clamp(0.0, 1.0);
                    effects.reflection = Some(Reflection {
                        blur: far("blurRad"),
                        distance: far("dist"),
                        start_alpha: alpha("stA", 1.0),
                        end_alpha: alpha("endA", 0.0),
                        end: alpha("endPos", 1.0),
                    });
                }
                _ => self.nearly = true,
            }
        }
        if !effects.is_sound() {
            self.nearly = true;
            effects.repair();
        }
        effects
    }
}

fn line_end(element: &Element) -> LineEnd {
    let kind = element.attr("type");
    let kind = LINE_ENDS.iter().find(|(_, known)| Some(*known) == kind);
    let size = |name| match element.attr(name) {
        Some("sm") => EndSize::Small,
        Some("lg") => EndSize::Large,
        _ => EndSize::Medium,
    };
    LineEnd {
        width: size("w"),
        length: size("len"),
        ..kind.map(|(kind, _)| *kind).unwrap_or_default().into()
    }
}

/// As many stops as a gradient may have, the first and the last among them,
/// the others spread evenly over those there are.
fn thinned(stops: &[Stop]) -> Vec<Stop> {
    let last = stops.len() - 1;
    (0..MAX_STOPS)
        .map(|at| stops[at * last / (MAX_STOPS - 1)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Spelled, effects, fill, outline};
    use super::*;
    use crate::xml::{Writer, parse};

    const NS: &str = concat!(
        "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" ",
        "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\""
    );

    fn with_reader<T>(markup: &str, read: impl FnOnce(&mut Reader, &Element) -> T) -> (T, bool) {
        let root = parse(format!("<x {NS}>{markup}</x>").as_bytes()).unwrap();
        let color = |elem: &Element| {
            let color = elem.child("a:srgbClr")?;
            let alpha = color.child("a:alpha").and_then(|a| a.attr("val"));
            let fixed = Color::from_hex(color.attr("val")?)?;
            Some(match alpha.and_then(|a| a.parse().ok()) {
                Some(alpha) => fixed.with_alpha(kernova_drawing::Share(alpha)),
                None => fixed,
            })
        };
        let mut picture = |id: &str| (id == "rId9").then_some(PictureId(7));
        let mut reader = Reader {
            color: &color,
            picture: &mut picture,
            nearly: false,
        };
        let element = root.elements().next().unwrap();
        let read = read(&mut reader, element);
        (read, reader.nearly)
    }

    fn written(write: impl FnOnce(&mut Writer)) -> String {
        let mut w = Writer::fragment();
        write(&mut w);
        w.finish()
    }

    const BLUE: Color = Color::rgb(0x44, 0x72, 0xC4);

    #[test]
    fn what_is_written_reads_back() {
        let mut rels = |_: PictureId| Some("rId9".to_owned());
        let gradient = |shape| Gradient {
            shape,
            turns: false,
            ..Gradient::linear(BLUE, Color::WHITE, 30.0)
        };
        let focus = Insets::point(0.25, 1.0);
        let picture = PictureFill::from(PictureId(7));
        let fills: Vec<Fill> = vec![
            Fill::None,
            BLUE.with_alpha(kernova_drawing::Share(25_000)).into(),
            Gradient::linear(BLUE, Color::WHITE, 90.0).into(),
            gradient(GradientShape::Circle { focus }).into(),
            gradient(GradientShape::Rectangle { focus }).into(),
            gradient(GradientShape::Path { focus }).into(),
            PatternFill {
                pattern: Pattern::Weave,
                ink: BLUE,
                paper: Color::BLACK,
            }
            .into(),
            PictureFill {
                alpha: 0.35,
                crop: Insets {
                    left: 0.1,
                    ..Insets::default()
                },
                ..picture.clone()
            }
            .into(),
            PictureFill {
                colors: PictureColors {
                    brightness: 0.4,
                    contrast: -0.2,
                    recolor: Some(Recolor::Duotone {
                        dark: Color::BLACK,
                        light: BLUE,
                    }),
                },
                ..picture.clone()
            }
            .into(),
            PictureFill {
                colors: PictureColors {
                    recolor: Some(Recolor::BlackAndWhite { threshold: 0.25 }),
                    ..PictureColors::default()
                },
                ..picture.clone()
            }
            .into(),
            PictureFill {
                colors: PictureColors {
                    recolor: Some(Recolor::Grayscale),
                    ..PictureColors::default()
                },
                ..picture.clone()
            }
            .into(),
            PictureFill {
                mode: PictureMode::Tile {
                    x: -12_700,
                    y: 5,
                    scale_x: 0.5,
                    scale_y: 2.0,
                    mirror: Mirror::Both,
                    align: Corner::Center,
                },
                turns: false,
                ..picture
            }
            .into(),
        ];
        for filled in &fills {
            let markup = written(|w| fill(w, filled, &Spelled::of, &mut rels));
            let read = with_reader(&markup, |reader, elem| reader.fill(elem));
            assert_eq!(read, (filled.clone(), false), "{markup}");
        }
        let line = Outline {
            ink: fills[2].clone(),
            width: 38_100,
            dash: Dash::Custom(vec![(3.0, 1.0), (1.0, 0.5)]),
            compound: Compound::ThinThick,
            cap: Cap::Square,
            join: Join::Miter(4.0),
            head: LineEnd {
                kind: kernova_drawing::style::LineEndKind::Oval,
                width: EndSize::Small,
                length: EndSize::Large,
            },
            tail: LineEnd::default(),
        };
        for line in [line, Outline::new(BLUE, 12_700)] {
            let markup = written(|w| outline(w, &line, &Spelled::of, &mut rels));
            let (read, nearly) = with_reader(&markup, |reader, elem| reader.line(elem));
            assert_eq!((read.outline(), nearly), (Some(line), false), "{markup}");
        }
        let all = Effects {
            shadow: Some(Shadow {
                scale_x: 1.02,
                skew_x: -12.5,
                turns: true,
                ..Shadow::default()
            }),
            inner_shadow: Some(InnerShadow::default()),
            glow: Some(Glow {
                color: BLUE,
                radius: 63_500,
            }),
            soft_edge: Some(12_700),
            reflection: Some(Reflection::default()),
        };
        let markup = written(|w| effects(w, &all, &Spelled::of));
        let read = with_reader(&markup, |reader, elem| reader.effects(elem));
        assert_eq!(read, (all, false), "{markup}");
    }

    #[test]
    fn a_line_has_from_another_what_it_does_not_say() {
        let (line, _) = with_reader("<a:ln w=\"25400\" cap=\"rnd\"/>", |reader, elem| {
            reader.line(elem)
        });
        assert_eq!(line.clone().outline(), None);
        let base = Line {
            ink: Some(BLUE.into()),
            width: Some(1),
            join: Some(Join::Bevel),
            ..Line::default()
        };
        let outline = line.over(base).outline().unwrap();
        assert_eq!(
            (outline.width, outline.cap, outline.join, outline.color()),
            (25_400, Cap::Round, Join::Bevel, Some(BLUE))
        );
    }

    #[test]
    fn what_is_only_nearly_shown_is_told() {
        let stops: String = (0..40)
            .map(|at| {
                format!(
                    "<a:gs pos=\"{}\"><a:srgbClr val=\"4472C4\"/></a:gs>",
                    at * 2_500
                )
            })
            .collect();
        for markup in [
            &*format!("<a:gradFill><a:gsLst>{stops}</a:gsLst><a:lin ang=\"0\"/></a:gradFill>"),
            "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"4472C4\"/></a:gs></a:gsLst><a:path path=\"circle\"/><a:tileRect r=\"-100000\"/></a:gradFill>",
            "<a:pattFill prst=\"new\"/>",
            "<a:blipFill><a:blip r:embed=\"rId9\"><a:hsl hue=\"60000\"/></a:blip></a:blipFill>",
            "<a:blipFill><a:blip r:embed=\"rId1\"/></a:blipFill>",
            "<a:blipFill><a:blip r:embed=\"rId9\"/><a:srcRect l=\"90000\" r=\"90000\"/></a:blipFill>",
        ] {
            let (fill, nearly) = with_reader(markup, |reader, elem| reader.fill(elem));
            assert!(nearly && fill.is_sound(), "{markup}");
        }
        for markup in [
            "<a:effectLst><a:blur rad=\"5\"/></a:effectLst>",
            "<a:effectLst><a:glow rad=\"9999999999999\"/></a:effectLst>",
            "<a:effectLst><a:reflection dir=\"0\"/></a:effectLst>",
        ] {
            let (effects, nearly) = with_reader(markup, |reader, elem| reader.effects(elem));
            assert!(nearly && effects.is_sound(), "{markup}");
        }
        assert!(!with_reader("<a:effectLst/>", |reader, elem| reader.effects(elem)).1);
    }
}
