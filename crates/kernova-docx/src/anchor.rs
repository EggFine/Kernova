//! WordprocessingDrawing frames. Offsets are signed, unlike picture extents.
use crate::xml::{Element, Writer};
use kernova_document::{
    PictureOffset as Offset, PicturePlacement, PictureReference as Ref, PictureWrap, WrapPolygon,
    WrapSide,
};

const EMU: f64 = 12_700.;

fn points(value: &str) -> Option<f32> {
    Some((value.trim().parse::<i64>().ok()? as f64 / EMU) as f32)
}

fn axis(frame: &Element, name: &str) -> Option<(Ref, Offset)> {
    let axis = frame.child(name)?;
    let origin = match axis.attr("relativeFrom")? {
        "page" => Ref::Page,
        "margin" => Ref::Margin,
        "column" => Ref::Column,
        "character" => Ref::Character,
        "paragraph" => Ref::Paragraph,
        "line" => Ref::Line,
        _ => return None,
    };
    let offset = if let Some(pos) = axis.child("wp:posOffset") {
        Offset::Points(points(&pos.text())?)
    } else {
        match axis.child("wp:align")?.text().trim() {
            "left" | "top" | "inside" => Offset::Start,
            "center" => Offset::Center,
            "right" | "bottom" | "outside" => Offset::End,
            _ => return None,
        }
    };
    Some((origin, offset))
}

pub(crate) fn read(frame: &Element) -> Option<PicturePlacement> {
    let on = |key| matches!(frame.attr(key), Some("true" | "on" | "1"));
    let wrap = if frame.child("wp:wrapTight").is_some() {
        PictureWrap::Tight
    } else if frame.child("wp:wrapThrough").is_some() {
        PictureWrap::Through
    } else if frame.child("wp:wrapTopAndBottom").is_some() {
        PictureWrap::TopBottom
    } else if frame.child("wp:wrapNone").is_some() {
        if on("behindDoc") {
            PictureWrap::Behind
        } else {
            PictureWrap::Front
        }
    } else {
        PictureWrap::Square
    };
    let mut pos = PicturePlacement::on_page(0., 0., wrap);
    if on("simplePos") {
        let simple = frame.child("wp:simplePos")?;
        pos =
            PicturePlacement::on_page(points(simple.attr("x")?)?, points(simple.attr("y")?)?, wrap);
    } else {
        pos.horizontal = axis(frame, "wp:positionH")?;
        pos.vertical = axis(frame, "wp:positionV")?;
    }
    if let Some(layer) = frame.attr("relativeHeight").and_then(|v| v.parse().ok()) {
        pos.layer = layer;
    }
    let rule = frame.elements().find(|e| e.name.starts_with("wp:wrap"));
    pos.side = match rule.and_then(|r| r.attr("wrapText")) {
        Some("left") => WrapSide::Left,
        Some("right") => WrapSide::Right,
        Some("largest") => WrapSide::Largest,
        _ => WrapSide::Both,
    };
    for (distance, key) in pos
        .distances
        .iter_mut()
        .zip(["distL", "distT", "distR", "distB"])
    {
        if let Some(n) = rule
            .and_then(|r| r.attr(key))
            .or_else(|| frame.attr(key))
            .and_then(points)
        {
            *distance = n.max(0.);
        }
    }
    pos.group = frame
        .child("wp:docPr")
        .and_then(|e| e.attr("name"))
        .and_then(|v| v.rsplit_once(" [Kernova-group-"))
        .and_then(|(_, v)| v.strip_suffix(']'))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    Some(pos)
}

/// An automatically generated outline can be rebuilt from the bitmap. A
/// user's edited path can describe a completely different silhouette.
pub(crate) fn edited_outline(frame: &Element) -> Option<WrapPolygon> {
    let polygon = frame
        .child("wp:wrapTight")
        .or_else(|| frame.child("wp:wrapThrough"))?
        .child("wp:wrapPolygon")?;
    if matches!(polygon.attr("edited"), Some("0" | "false" | "off")) {
        return None;
    }
    let point = |node: &Element| {
        Some((
            node.attr("x")?.trim().parse().ok()?,
            node.attr("y")?.trim().parse().ok()?,
        ))
    };
    let mut points = vec![point(polygon.child("wp:start")?)?];
    for line in polygon.children_named("wp:lineTo") {
        if points.len() == WrapPolygon::MAX_POINTS {
            return None;
        }
        points.push(point(line)?);
    }
    WrapPolygon::try_from(points).ok()
}

fn write_axis(w: &mut Writer, name: &str, (origin, offset): (Ref, Offset)) {
    let from = match origin {
        Ref::Page => "page",
        Ref::Margin => "margin",
        Ref::Column => "column",
        Ref::Character => "character",
        Ref::Line => "line",
        Ref::Paragraph => "paragraph",
    };
    w.open(name, &[("relativeFrom", from)]);
    let across = name == "wp:positionH";
    match offset {
        Offset::Points(n) => {
            let emu = (f64::from(n) * EMU).round() as i32;
            w.text_element("wp:posOffset", &[], &emu.to_string());
        }
        align => {
            let value = match align {
                Offset::Start => {
                    if across {
                        "left"
                    } else {
                        "top"
                    }
                }
                Offset::End => {
                    if across {
                        "right"
                    } else {
                        "bottom"
                    }
                }
                _ => "center",
            };
            w.text_element("wp:align", &[], value);
        }
    }
    w.close(name);
}

/// Write the frame down to, but excluding, its non-visual properties.
pub(crate) fn open(
    w: &mut Writer,
    placement: Option<PicturePlacement>,
    bytes: Option<&std::sync::Arc<[u8]>>,
    outline: Option<&WrapPolygon>,
    cx: &str,
    cy: &str,
) -> &'static str {
    let extent = [("cx", cx), ("cy", cy)];
    let Some(pos) = placement else {
        w.open(
            "wp:inline",
            &[
                ("distT", "0"),
                ("distB", "0"),
                ("distL", "0"),
                ("distR", "0"),
            ],
        );
        w.empty("wp:extent", &extent);
        return "wp:inline";
    };
    let [l, t, r, b] = pos
        .distances
        .map(|n| ((f64::from(n) * EMU).round() as u32).to_string());
    let behind = if pos.wrap == PictureWrap::Behind {
        "1"
    } else {
        "0"
    };
    w.open(
        "wp:anchor",
        &[
            ("distL", &l),
            ("distT", &t),
            ("distR", &r),
            ("distB", &b),
            ("simplePos", "0"),
            ("relativeHeight", &pos.layer.to_string()),
            ("behindDoc", behind),
            ("locked", "0"),
            ("layoutInCell", "1"),
            ("allowOverlap", "1"),
        ],
    );
    w.empty("wp:simplePos", &[("x", "0"), ("y", "0")]);
    write_axis(w, "wp:positionH", pos.horizontal);
    write_axis(w, "wp:positionV", pos.vertical);
    w.empty("wp:extent", &extent);
    let side = match pos.side {
        WrapSide::Both => "bothSides",
        WrapSide::Left => "left",
        WrapSide::Right => "right",
        WrapSide::Largest => "largest",
    };
    match pos.wrap {
        PictureWrap::Square => w.empty("wp:wrapSquare", &[("wrapText", side)]),
        PictureWrap::Tight | PictureWrap::Through => {
            let through = pos.wrap == PictureWrap::Through;
            let rule = if through {
                "wp:wrapThrough"
            } else {
                "wp:wrapTight"
            };
            w.open(rule, &[("wrapText", side)]);
            w.open(
                "wp:wrapPolygon",
                &[("edited", if outline.is_some() { "1" } else { "0" })],
            );
            let generated;
            let points = if let Some(poly) = outline {
                poly.points()
            } else {
                generated = kernova_ooxml::wrap::polygon(bytes, through);
                &generated
            };
            for (i, (x, y)) in points.iter().enumerate() {
                let point = if i == 0 { "wp:start" } else { "wp:lineTo" };
                w.empty(point, &[("x", &x.to_string()), ("y", &y.to_string())]);
            }
            w.close("wp:wrapPolygon");
            w.close(rule);
        }
        PictureWrap::TopBottom => w.empty("wp:wrapTopAndBottom", &[]),
        PictureWrap::Front | PictureWrap::Behind => w.empty("wp:wrapNone", &[]),
    }
    "wp:anchor"
}
