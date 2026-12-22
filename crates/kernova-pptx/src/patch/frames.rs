//! Where a shape is, as its element says it: within its groups.

use crate::import::shapes::{GroupTransform, RawFrame, xfrm_frame};
use kernova_ooxml::tree::Elem;
use kernova_slides::Frame;
use std::collections::HashSet;

/// The element down a path of places among elements.
pub(super) fn at<'e>(tree: &'e Elem, path: &[usize]) -> Option<&'e Elem> {
    path.iter()
        .try_fold(tree, |elem, place| elem.elements().nth(*place))
}

pub(super) fn at_mut<'e>(tree: &'e mut Elem, path: &[usize]) -> Option<&'e mut Elem> {
    path.iter()
        .try_fold(tree, |elem, place| elem.elements_mut().nth(*place))
}

/// The transforms of the groups around the element at `path`, outermost
/// first.
pub(super) fn groups(tree: &Elem, path: &[usize]) -> Vec<GroupTransform> {
    let mut found = Vec::new();
    let mut elem = tree;
    for place in path {
        let Some(inner) = elem.elements().nth(*place) else {
            break;
        };
        if inner.is("p:grpSp") {
            let xfrm = inner.at(&["p:grpSpPr", "a:xfrm"]);
            found.extend(xfrm.and_then(|xfrm| GroupTransform::parse(&xfrm.to_xml())));
        }
        elem = inner;
    }
    found
}

/// The frame within `groups` that is `frame` on the slide.
pub(super) fn within(frame: &Frame, groups: &[GroupTransform]) -> Frame {
    let raw = RawFrame {
        x: frame.x as f64,
        y: frame.y as f64,
        width: frame.width as f64,
        height: frame.height as f64,
        rotation: frame.rotation,
        flip_h: frame.flip_h,
        flip_v: frame.flip_v,
    };
    let inner = groups.iter().fold(raw, |raw, group| group.undo(raw));
    inner.to_frame()
}

/// How far apart two frames are at most, in EMU, for frames that are turned
/// and mirrored alike.
pub(super) fn distance(a: &Frame, b: &Frame) -> Option<i64> {
    let turned = (a.rotation - b.rotation).rem_euclid(360.0);
    if a.flip_h != b.flip_h || a.flip_v != b.flip_v || turned.min(360.0 - turned) > 0.001 {
        return None;
    }
    let sides = [
        a.x - b.x,
        a.y - b.y,
        a.width - b.width,
        a.height - b.height,
    ];
    sides.iter().map(|side| side.abs()).max()
}

/// Writes a frame into an `a:xfrm` or its like.
pub(super) fn write(xfrm: &mut Elem, frame: &Frame) {
    let was = xfrm_frame(&xfrm.to_xml()).map(RawFrame::to_frame);
    if was.as_ref() == Some(frame) {
        return;
    }
    let was = was.unwrap_or_default();
    if was.rotation != frame.rotation {
        let turn = (frame.rotation * 60_000.0).round() as i64 % 21_600_000;
        let turn = (turn != 0).then(|| turn.to_string());
        xfrm.put_attr("rot", turn.as_deref());
    }
    if was.flip_h != frame.flip_h {
        xfrm.put_attr("flipH", frame.flip_h.then_some("1"));
    }
    if was.flip_v != frame.flip_v {
        xfrm.put_attr("flipV", frame.flip_v.then_some("1"));
    }
    const ORDER: &[&str] = &["a:off", "a:ext", "a:chOff", "a:chExt"];
    let off = xfrm.child_or_insert("a:off", ORDER);
    off.set_attr("x", frame.x.to_string());
    off.set_attr("y", frame.y.to_string());
    let ext = xfrm.child_or_insert("a:ext", ORDER);
    ext.set_attr("cx", frame.width.to_string());
    ext.set_attr("cy", frame.height.to_string());
}

/// The places of the children of `p:spPr`.
pub(super) const PROPS_ORDER: &[&str] = &[
    "a:xfrm",
    "a:custGeom",
    "a:prstGeom",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:ln",
    "a:effectLst",
    "a:effectDag",
    "a:scene3d",
    "a:sp3d",
    "a:extLst",
];

/// Puts a shape's element at a frame, given within its groups.
pub(super) fn place(elem: &mut Elem, frame: &Frame) {
    match elem.name() {
        "p:graphicFrame" => {
            const ORDER: &[&str] = &["p:nvGraphicFramePr", "p:xfrm", "a:graphic", "p:extLst"];
            write(elem.child_or_insert("p:xfrm", ORDER), frame);
            // The picture of an embedded object is where the object is.
            if let Some(graphic) = elem.child_mut("a:graphic") {
                graphic.walk_mut(&mut |inner| {
                    if inner.is("p:pic")
                        && let Some(xfrm) = inner.at_mut(&["p:spPr", "a:xfrm"])
                    {
                        write(xfrm, frame);
                    }
                });
            }
        }
        "p:contentPart" => {
            const ORDER: &[&str] = &["p14:nvContentPartPr", "p14:xfrm", "p14:extLst"];
            write(elem.child_or_insert("p14:xfrm", ORDER), frame);
        }
        _ => {
            const ORDER: &[&str] = &[
                "p:nvSpPr",
                "p:nvCxnSpPr",
                "p:nvPicPr",
                "p:blipFill",
                "p:spPr",
                "p:style",
                "p:txBody",
                "p:extLst",
            ];
            let props = elem.child_or_insert("p:spPr", ORDER);
            write(props.child_or_insert("a:xfrm", PROPS_ORDER), frame);
        }
    }
}

/// The box around an element in its group, turned and all, as left, top,
/// right and bottom.
fn bounds(elem: &Elem) -> Option<[f64; 4]> {
    let xfrm = match elem.name() {
        "p:sp" | "p:pic" | "p:cxnSp" => elem.at(&["p:spPr", "a:xfrm"]),
        "p:grpSp" => elem.at(&["p:grpSpPr", "a:xfrm"]),
        "p:graphicFrame" => elem.child("p:xfrm"),
        "p:contentPart" => elem.child("p14:xfrm"),
        "mc:AlternateContent" => {
            return elem.elements().find_map(|branch| branch.elements().find_map(bounds));
        }
        _ => None,
    }?;
    let raw = xfrm_frame(&xfrm.to_xml())?;
    let (sin, cos) = raw.rotation.to_radians().sin_cos();
    let half_width = (raw.width * cos.abs() + raw.height * sin.abs()) / 2.0;
    let half_height = (raw.width * sin.abs() + raw.height * cos.abs()) / 2.0;
    let (x, y) = (raw.x + raw.width / 2.0, raw.y + raw.height / 2.0);
    Some([
        x - half_width,
        y - half_height,
        x + half_width,
        y + half_height,
    ])
}

/// Makes the groups with these numbers, and those around them, as large as
/// what is in them again, which stays where it is. Tells whether any group
/// in `elem` was one.
pub(super) fn refit(elem: &mut Elem, changed: &HashSet<u32>) -> bool {
    let mut any = false;
    for group in elem.elements_mut().filter(|child| child.is("p:grpSp")) {
        let inside = refit(group, changed);
        if !inside && !super::shape::id_of(group).is_some_and(|id| changed.contains(&id)) {
            continue;
        }
        any = true;
        let union = group.elements().filter_map(bounds).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let Some(xfrm) = group.at_mut(&["p:grpSpPr", "a:xfrm"]) else {
            continue;
        };
        let (Some(inner), Some(transform)) = (union, GroupTransform::parse(&xfrm.to_xml())) else {
            continue;
        };
        let inner = RawFrame {
            x: inner[0].round(),
            y: inner[1].round(),
            width: (inner[2] - inner[0]).round(),
            height: (inner[3] - inner[1]).round(),
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
        };
        let outer = transform.apply(inner);
        const ORDER: &[&str] = &["a:off", "a:ext", "a:chOff", "a:chExt"];
        for (name, attrs, values) in [
            ("a:off", ["x", "y"], [outer.x, outer.y]),
            ("a:ext", ["cx", "cy"], [outer.width, outer.height]),
            ("a:chOff", ["x", "y"], [inner.x, inner.y]),
            ("a:chExt", ["cx", "cy"], [inner.width, inner.height]),
        ] {
            let elem = xfrm.child_or_insert(name, ORDER);
            for (attr, value) in attrs.into_iter().zip(values) {
                elem.set_attr(attr, (value.round() as i64).to_string());
            }
        }
    }
    any
}
