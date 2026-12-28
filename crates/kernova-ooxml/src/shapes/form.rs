//! What a shape is drawn as: a preset (`a:prstGeom`), or paths and formulas
//! of its own (`a:custGeom`).

use crate::xml::Writer;
use kernova_drawing::custom::{
    CustomGeometry, CustomHandle, CustomPath, CustomSite, Guide, Step, Value,
};
use kernova_drawing::geometry::Shade;

/// Writes a preset's `a:prstGeom`, with its adjustments by name.
pub fn preset<'a>(
    w: &mut Writer,
    name: &str,
    adjustments: impl IntoIterator<Item = (&'a str, i32)>,
) {
    w.open("a:prstGeom", &[("prst", name)]);
    let mut adjustments = adjustments.into_iter().peekable();
    if adjustments.peek().is_none() {
        w.empty("a:avLst", &[]);
    } else {
        w.open("a:avLst", &[]);
        for (name, value) in adjustments {
            let formula = format!("val {value}");
            w.empty("a:gd", &[("name", name), ("fmla", &formula)]);
        }
        w.close("a:avLst");
    }
    w.close("a:prstGeom");
}

/// Writes an `a:custGeom`.
pub fn custom(w: &mut Writer, custom: &CustomGeometry) {
    let CustomGeometry {
        adjustments: values,
        guides: formulas,
        handles,
        sites,
        text,
        paths,
    } = custom;
    w.open("a:custGeom", &[]);
    adjustments(w, values);
    guides(w, "a:gdLst", formulas);
    list(w, "a:ahLst", handles, handle);
    list(w, "a:cxnLst", sites, |w, site| {
        let CustomSite { angle, x, y } = site;
        w.open("a:cxn", &[("ang", &angle.to_string())]);
        place(w, "a:pos", x, y);
        w.close("a:cxn");
    });
    if let Some(text) = text {
        let [l, t, r, b] = text.each_ref().map(Value::to_string);
        w.empty("a:rect", &[("l", &l), ("t", &t), ("r", &r), ("b", &b)]);
    }
    list(w, "a:pathLst", paths, path);
    w.close("a:custGeom");
}

/// Writes the `a:avLst` of an `a:custGeom`.
pub fn adjustments(w: &mut Writer, values: &[Guide]) {
    guides(w, "a:avLst", values);
}

fn guides(w: &mut Writer, name: &str, guides: &[Guide]) {
    list(w, name, guides, |w, guide| {
        w.empty("a:gd", &[("name", &guide.name), ("fmla", &guide.formula)]);
    });
}

fn list<T>(w: &mut Writer, name: &str, items: &[T], write: impl Fn(&mut Writer, &T)) {
    if items.is_empty() {
        return w.empty(name, &[]);
    }
    w.open(name, &[]);
    for item in items {
        write(w, item);
    }
    w.close(name);
}

fn place(w: &mut Writer, name: &str, x: &Value, y: &Value) {
    w.empty(name, &[("x", &x.to_string()), ("y", &y.to_string())]);
}

fn handle(w: &mut Writer, handle: &CustomHandle) {
    let CustomHandle {
        polar,
        first,
        second,
        x,
        y,
    } = handle;
    let (name, names) = match polar {
        false => (
            "a:ahXY",
            [["gdRefX", "minX", "maxX"], ["gdRefY", "minY", "maxY"]],
        ),
        true => (
            "a:ahPolar",
            [["gdRefR", "minR", "maxR"], ["gdRefAng", "minAng", "maxAng"]],
        ),
    };
    let mut attributes = Vec::new();
    for (travel, [guide, low, high]) in [first, second].into_iter().zip(names) {
        if let Some(travel) = travel {
            attributes.push((guide, travel.adjustment.clone()));
            attributes.push((low, travel.low.to_string()));
            attributes.push((high, travel.high.to_string()));
        }
    }
    let attributes: Vec<_> = attributes
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    w.open(name, &attributes);
    place(w, "a:pos", x, y);
    w.close(name);
}

/// How a path is filled, as files say it. The sides of bodies, which are
/// lighter or darker by any share, get the nearest there is.
fn shade(shade: Shade) -> &'static str {
    match shade {
        Shade::None => "none",
        Shade::Normal | Shade::Percent(0) => "norm",
        Shade::Lighten | Shade::Percent(30..) => "lighten",
        Shade::LightenLess | Shade::Percent(1..) => "lightenLess",
        Shade::Darken | Shade::Percent(..=-30) => "darken",
        Shade::DarkenLess | Shade::Percent(_) => "darkenLess",
    }
}

fn path(w: &mut Writer, path: &CustomPath) {
    let CustomPath {
        width,
        height,
        fill,
        outlined,
        steps,
    } = path;
    let (width, height) = (width.to_string(), height.to_string());
    let mut attributes = Vec::new();
    if (path.width, path.height) != (0, 0) {
        attributes.extend([("w", width.as_str()), ("h", height.as_str())]);
    }
    if *fill != Shade::Normal {
        attributes.push(("fill", shade(*fill)));
    }
    if !outlined {
        attributes.push(("stroke", "0"));
    }
    w.open("a:path", &attributes);
    for step in steps {
        let mut points = |name: &str, points: &[Value]| {
            w.open(name, &[]);
            for [x, y] in points.as_chunks().0 {
                place(w, "a:pt", x, y);
            }
            w.close(name);
        };
        match step {
            Step::MoveTo(to) => points("a:moveTo", to),
            Step::LineTo(to) => points("a:lnTo", to),
            Step::QuadTo(to) => points("a:quadBezTo", to),
            Step::CubicTo(to) => points("a:cubicBezTo", to),
            Step::ArcTo(arc) => {
                let [wide, high, start, sweep] = arc.each_ref().map(Value::to_string);
                w.empty(
                    "a:arcTo",
                    &[
                        ("wR", &wide),
                        ("hR", &high),
                        ("stAng", &start),
                        ("swAng", &sweep),
                    ],
                );
            }
            Step::Close => w.empty("a:close", &[]),
        }
    }
    w.close("a:path");
}

/// Read a DrawingML freeform, validating all guide references and dimensions
/// through the same bounded compiler as the drawing engine.
pub fn read_custom(root: &crate::xml::Element) -> Option<kernova_drawing::custom::Freeform> {
    use crate::xml::Element;
    use kernova_drawing::custom::{Freeform, Travel};
    fn v(e: &Element, k: &str) -> Option<Value> {
        Some(Value::parse(e.attr(k)?))
    }
    fn points<const N: usize>(e: &Element) -> Option<[Value; N]> {
        let mut items = vec![];
        for p in e.children_named("a:pt") {
            if items.len() >= N {
                return None;
            }
            items.extend([v(p, "x")?, v(p, "y")?]);
        }
        items.try_into().ok()
    }
    let read_guides = |name: &str| {
        root.child(name)
            .into_iter()
            .flat_map(|list| list.children_named("a:gd"))
            .map(|e| {
                Some(Guide {
                    name: e.attr("name")?.into(),
                    formula: e.attr("fmla")?.into(),
                })
            })
            .collect::<Option<Vec<_>>>()
    };
    let mut result = CustomGeometry {
        adjustments: read_guides("a:avLst")?,
        guides: read_guides("a:gdLst")?,
        ..Default::default()
    };
    if let Some(rect) = root.child("a:rect") {
        result.text = Some([v(rect, "l")?, v(rect, "t")?, v(rect, "r")?, v(rect, "b")?]);
    }
    if let Some(list) = root.child("a:cxnLst") {
        for site in list.children_named("a:cxn") {
            let p = site.child("a:pos")?;
            result.sites.push(CustomSite {
                angle: v(site, "ang")?,
                x: v(p, "x")?,
                y: v(p, "y")?,
            });
        }
    }
    if let Some(list) = root.child("a:ahLst") {
        for h in list.elements() {
            let pos = h.child("a:pos")?;
            let polar = h.is("a:ahPolar");
            let travel = |a, b, c| {
                Some(Travel {
                    adjustment: h.attr(a)?.into(),
                    low: v(h, b)?,
                    high: v(h, c)?,
                })
            };
            let (first, second) = if polar {
                (
                    travel("gdRefR", "minR", "maxR"),
                    travel("gdRefAng", "minAng", "maxAng"),
                )
            } else {
                (
                    travel("gdRefX", "minX", "maxX"),
                    travel("gdRefY", "minY", "maxY"),
                )
            };
            result.handles.push(CustomHandle {
                polar,
                first,
                second,
                x: v(pos, "x")?,
                y: v(pos, "y")?,
            });
        }
    }
    let mut left = 60_000usize;
    for p in root.child("a:pathLst")?.children_named("a:path") {
        left = left.checked_sub(1)?;
        let mut steps = vec![];
        for step in p.elements() {
            left = left.checked_sub(1)?;
            steps.push(match step.name.as_str() {
                "a:moveTo" => Step::MoveTo(points(step)?),
                "a:lnTo" => Step::LineTo(points(step)?),
                "a:quadBezTo" => Step::QuadTo(points(step)?),
                "a:cubicBezTo" => Step::CubicTo(points(step)?),
                "a:arcTo" => Step::ArcTo([
                    v(step, "wR")?,
                    v(step, "hR")?,
                    v(step, "stAng")?,
                    v(step, "swAng")?,
                ]),
                "a:close" => Step::Close,
                _ => return None,
            });
        }
        let fill = match p.attr("fill").unwrap_or("norm") {
            "none" => Shade::None,
            "norm" => Shade::Normal,
            "lighten" => Shade::Lighten,
            "darken" => Shade::Darken,
            "lightenLess" => Shade::LightenLess,
            "darkenLess" => Shade::DarkenLess,
            _ => return None,
        };
        result.paths.push(CustomPath {
            width: p.attr("w").unwrap_or("0").parse().ok()?,
            height: p.attr("h").unwrap_or("0").parse().ok()?,
            fill,
            outlined: !matches!(p.attr("stroke"), Some("0" | "false" | "off")),
            steps,
        });
    }
    if result.paths.is_empty() {
        return None;
    }
    Freeform::new(result).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_drawing::custom::Travel;

    fn guide(name: &str, formula: &str) -> Guide {
        Guide {
            name: name.into(),
            formula: formula.into(),
        }
    }

    #[test]
    fn a_shape_of_its_own_is_written_in_the_order_files_have_it() {
        let shape = CustomGeometry {
            adjustments: vec![guide("adj", "val 25000")],
            guides: vec![guide("cut", "*/ ss adj 100000")],
            handles: vec![CustomHandle {
                polar: true,
                first: None,
                second: Some(Travel {
                    adjustment: "adj".into(),
                    low: Value::Number(0),
                    high: Value::parse("cd4"),
                }),
                x: Value::parse("cut"),
                y: Value::parse("t"),
            }],
            sites: vec![CustomSite {
                angle: Value::parse("3cd4"),
                x: Value::parse("hc"),
                y: Value::parse("t"),
            }],
            text: Some(["l", "cut", "r", "b"].map(Value::parse)),
            paths: vec![
                CustomPath {
                    width: 20,
                    height: 10,
                    steps: vec![
                        Step::MoveTo([0, 0].map(Value::Number)),
                        Step::CubicTo([1, 2, 3, 4, 5, 6].map(Value::Number)),
                        Step::Close,
                    ],
                    ..CustomPath::default()
                },
                CustomPath {
                    fill: Shade::Percent(-40),
                    outlined: false,
                    steps: vec![
                        Step::MoveTo(["l", "t"].map(Value::parse)),
                        Step::ArcTo(["wd2", "hd2", "cd2", "cd4"].map(Value::parse)),
                    ],
                    ..CustomPath::default()
                },
            ],
        };
        let mut w = Writer::fragment();
        custom(&mut w, &shape);
        assert_eq!(
            w.finish(),
            "<a:custGeom>\
             <a:avLst><a:gd name=\"adj\" fmla=\"val 25000\"/></a:avLst>\
             <a:gdLst><a:gd name=\"cut\" fmla=\"*/ ss adj 100000\"/></a:gdLst>\
             <a:ahLst><a:ahPolar gdRefAng=\"adj\" minAng=\"0\" maxAng=\"cd4\">\
             <a:pos x=\"cut\" y=\"t\"/></a:ahPolar></a:ahLst>\
             <a:cxnLst><a:cxn ang=\"3cd4\"><a:pos x=\"hc\" y=\"t\"/></a:cxn></a:cxnLst>\
             <a:rect l=\"l\" t=\"cut\" r=\"r\" b=\"b\"/>\
             <a:pathLst><a:path w=\"20\" h=\"10\"><a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo>\
             <a:cubicBezTo><a:pt x=\"1\" y=\"2\"/><a:pt x=\"3\" y=\"4\"/><a:pt x=\"5\" y=\"6\"/>\
             </a:cubicBezTo><a:close/></a:path>\
             <a:path fill=\"darken\" stroke=\"0\"><a:moveTo><a:pt x=\"l\" y=\"t\"/></a:moveTo>\
             <a:arcTo wR=\"wd2\" hR=\"hd2\" stAng=\"cd2\" swAng=\"cd4\"/></a:path></a:pathLst>\
             </a:custGeom>"
        );
    }

    #[test]
    fn a_preset_is_written_with_its_adjustments() {
        let mut w = Writer::fragment();
        preset(&mut w, "roundRect", [("adj", 5_000)]);
        preset(&mut w, "rect", []);
        assert_eq!(
            w.finish(),
            "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 5000\"/>\
             </a:avLst></a:prstGeom><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>"
        );
    }
}
