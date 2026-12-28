//! Pictures, charts and other things that stand in text as one letter.

use super::props::{FileIds, made, restyle};
use crate::export::{is_cut, write_field};
use kernova_document::{Field, InlineImage, RunProps};
use kernova_ooxml::tree::{Elem, Scope};
use std::collections::HashMap;
use std::sync::Arc;

const EMU_PER_POINT: f64 = 12_700.0;
/// The largest extent DrawingML allows, in EMU.
const MAX_EXTENT: f64 = 27_273_042_316_900.0;

fn emu(points: f32) -> f64 {
    let emu = (f64::from(points) * EMU_PER_POINT).round();
    if emu.is_nan() {
        0.0
    } else {
        emu.clamp(0.0, MAX_EXTENT)
    }
}

/// Change only the positioning of the existing drawing. Keep its original
/// graphic, relationship, crop, alternative text, effects and extension data.
pub(super) fn reframe(
    elem: &mut Elem,
    now: &InlineImage,
    outline: Option<&kernova_document::WrapPolygon>,
    doc: &kernova_document::Document,
) {
    elem.walk_mut(&mut |frame| {
        if !(frame.is("wp:anchor") || frame.is("wp:inline")) {
            return;
        }
        let name = if now.placement.is_some() {
            "wp:anchor"
        } else {
            "wp:inline"
        };
        let template = made(frame.scope(), name, |w| {
            let name = crate::anchor::open(
                w,
                now.placement,
                doc.image(now.image).map(|data| &data.bytes),
                outline,
                "0",
                "0",
            );
            w.close(name);
        });
        frame.rename(name);
        if let Some(descr) = frame.child_mut("wp:docPr") {
            let name = descr.attr("name").unwrap_or("图片");
            let base = name
                .rsplit_once(" [Kernova-group-")
                .filter(|(_, suffix)| {
                    suffix
                        .strip_suffix(']')
                        .is_some_and(|s| s.parse::<u64>().is_ok())
                })
                .map_or(name, |(prefix, _)| prefix);
            let group = now.placement.map_or(0, |p| p.group);
            if base != name || group != 0 {
                let label = if group == 0 {
                    base.to_owned()
                } else {
                    format!("{base} [Kernova-group-{group}]")
                };
                descr.set_attr("name", label);
            }
        }
        if now.placement.is_none() {
            for attr in [
                "simplePos",
                "relativeHeight",
                "behindDoc",
                "locked",
                "layoutInCell",
                "allowOverlap",
                "hidden",
            ] {
                frame.remove_attr(attr);
            }
        }
        for (key, value) in template.attrs() {
            frame.set_attr(key, value);
        }
        for child in [
            "wp:simplePos",
            "wp:positionH",
            "wp:positionV",
            "wp:wrapSquare",
            "wp:wrapTopAndBottom",
            "wp:wrapNone",
            "wp:wrapTight",
            "wp:wrapThrough",
        ] {
            frame.remove(child);
            if let Some(value) = template.child(child) {
                frame.insert_ordered(
                    value.clone(),
                    &[
                        "wp:simplePos",
                        "wp:positionH",
                        "wp:positionV",
                        "wp:extent",
                        "wp:effectExtent",
                        "wp:wrapSquare",
                        "wp:wrapTight",
                        "wp:wrapThrough",
                        "wp:wrapTopAndBottom",
                        "wp:wrapNone",
                        "wp:docPr",
                        "wp:cNvGraphicFramePr",
                        "a:graphic",
                    ],
                );
            }
        }
    });
}

/// Makes the element that shows a picture or an object as large as `now`,
/// where it was as large as `was`.
pub(super) fn resize(elem: &mut Elem, was: &InlineImage, now: &InlineImage) {
    let by = |was: f32, now: f32| f64::from(now) / f64::from(was).max(1e-6);
    let (across, down) = (by(was.width, now.width), by(was.height, now.height));
    let (width, height) = (emu(now.width), emu(now.height));
    // Something beside the text shows as a small card, which has not the
    // size of what it stands for.
    let mut is_real = true;
    elem.walk(&mut |inner| {
        if inner.is("wp:extent") {
            let side = |name: &str| inner.attr(name)?.trim().parse::<f64>().ok();
            let near = |side: Option<f64>, was: f32| {
                side.is_none_or(|side| (side - emu(was)).abs() <= EMU_PER_POINT / 2.0)
            };
            is_real &= near(side("cx"), was.width) && near(side("cy"), was.height);
        }
    });
    if !is_real {
        return;
    }
    let mut old: Option<(String, String)> = None;
    // A size relative to the page would overrule the one that is set.
    elem.prune(&mut |inner| matches!(inner.name(), "wp14:sizeRelH" | "wp14:sizeRelV"));
    elem.walk_mut(&mut |inner| match inner.name() {
        "wp:extent" => {
            let side = |name: &str| inner.attr(name).unwrap_or_default().to_owned();
            old.get_or_insert((side("cx"), side("cy")));
            inner.set_attr("cx", format!("{width}"));
            inner.set_attr("cy", format!("{height}"));
        }
        // What is as large as the whole follows it.
        "a:ext" if inner.attr("cx").is_some() => {
            let side = |name: &str| inner.attr(name).unwrap_or_default().to_owned();
            if old.as_ref() == Some(&(side("cx"), side("cy"))) {
                inner.set_attr("cx", format!("{width}"));
                inner.set_attr("cy", format!("{height}"));
            }
        }
        "v:shape" | "v:rect" | "v:group" | "v:oval" | "v:line" | "v:roundrect" => {
            if let Some(style) = inner.attr("style") {
                let sized: Vec<String> = style
                    .split(';')
                    .map(|rule| match rule.split_once(':') {
                        Some((name, _)) if name.trim() == "width" => {
                            format!("{name}:{}pt", round(now.width))
                        }
                        Some((name, _)) if name.trim() == "height" => {
                            format!("{name}:{}pt", round(now.height))
                        }
                        _ => rule.to_owned(),
                    })
                    .collect();
                // Only the outermost: what is in a group counts in its units.
                if old.is_none() {
                    inner.set_attr("style", sized.join(";"));
                    old = Some((String::new(), String::new()));
                }
            }
        }
        "w:object" => {
            for (name, by) in [("w:dxaOrig", across), ("w:dyaOrig", down)] {
                let size = inner
                    .attr(name)
                    .and_then(|size| size.trim().parse::<f64>().ok());
                if let Some(size) = size {
                    inner.set_attr(name, format!("{}", (size * by).round()));
                }
            }
        }
        _ => {}
    });
}

fn round(points: f32) -> f64 {
    (f64::from(points) * 100.0).round() / 100.0
}

/// Gives a copy numbers of its own.
pub(super) fn renumber(elem: &mut Elem, next: &mut dyn FnMut() -> u32) {
    let mut shapes: HashMap<String, String> = HashMap::new();
    elem.walk_mut(&mut |inner| {
        if inner.is("wp:docPr") {
            inner.set_attr("id", next().to_string());
        }
        // What an embedded object looks like goes by the name of its shape.
        if inner.name().starts_with("v:")
            && !inner.is("v:shapetype")
            && let Some(old) = inner.attr("id").filter(|id| shape_number(id).is_some())
        {
            let old = old.to_owned();
            let kind = if old.starts_with("_x0000_i") {
                'i'
            } else {
                's'
            };
            let new = format!("_x0000_{kind}{}", next());
            inner.set_attr("id", &new);
            shapes.insert(old, new);
        }
        let own: Vec<String> = (inner.attrs())
            .map(|(name, _)| name)
            .filter(|name| {
                matches!(
                    *name,
                    "wp14:anchorId" | "wp14:editId" | "w14:anchorId" | "w14:paraId" | "w14:textId"
                )
            })
            .map(str::to_owned)
            .collect();
        for name in own {
            inner.remove_attr(&name);
        }
    });
    if shapes.is_empty() {
        return;
    }
    elem.walk_mut(&mut |inner| {
        if inner.is("o:OLEObject") {
            let shape = inner.attr("ShapeID").and_then(|id| shapes.get(id)).cloned();
            if let Some(shape) = shape {
                inner.set_attr("ShapeID", shape);
                inner.set_attr("ObjectID", format!("_{}", 1_500_000_000 + next()));
            }
        }
    });
}

/// The number in the name that Word gives a shape.
pub(super) fn shape_number(id: &str) -> Option<u32> {
    let number = id.strip_prefix("_x0000_")?;
    number.strip_prefix(['i', 's'])?.parse().ok()
}

/// The runs of a field.
pub(super) fn field(
    scope: &Arc<Scope>,
    field: Field,
    props: &RunProps,
    ids: &FileIds,
) -> Vec<Elem> {
    let holder = made(scope, "w:p", |w| {
        w.open("w:p", &[]);
        write_field(w, field, is_cut(props), &|_| {});
        w.close("w:p");
    });
    let mut runs: Vec<Elem> = holder.elements().cloned().collect();
    for run in &mut runs {
        restyle(run, &RunProps::default(), props, ids);
    }
    runs
}
