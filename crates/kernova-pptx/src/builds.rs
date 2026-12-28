//! Kernova's on-click entrance sequence uses standard PowerPoint timing
//! nodes. An extension identifies our editable preset and layout source.
//! Foreign timelines remain opaque unless the user chooses a new preset.
use crate::xml::{Element, Writer};
use kernova_ooxml::tree::Elem;
use kernova_slides::{Entrance, Slide};

const TIMELINE: &str = "urn:kernova:timeline:1:";
const MASTER: &str = "urn:kernova:layout-source:1";
const PRESETS: [(Entrance, &str); 3] = [
    (Entrance::Appear, "urn:kernova:appear:1"),
    (Entrance::Fade, "urn:kernova:fade:1"),
    (Entrance::Wipe, "urn:kernova:wipe:1"),
];
const ORDER: &[&str] = &[
    "p:cSld",
    "p:clrMapOvr",
    "p:transition",
    "p:timing",
    "p:extLst",
];

pub fn read(root: &Element, slide: &mut Slide) {
    if let Some(list) = root.child("p:extLst") {
        for uri in list.children_named("p:ext").filter_map(|e| e.attr("uri")) {
            if let Some(settings) = uri.strip_prefix(TIMELINE) {
                let mut it = settings.split(':');
                if let (Some(p), Some(r), Some(d)) = (it.next(), it.next(), it.next())
                    && let Ok(ms) = d.parse::<u16>()
                {
                    slide.timeline = kernova_slides::Timeline {
                        paragraphs: p == "true",
                        reverse: r == "true",
                        duration_ms: ms.clamp(50, 30000),
                    };
                }
            }
            if uri == MASTER {
                slide.layout_master = true;
            }
            if let Some((effect, _)) = PRESETS.iter().find(|(_, name)| *name == uri) {
                slide.entrance = Some(*effect);
            }
        }
    }
}
fn markers(slide: &Slide) -> impl Iterator<Item = String> {
    let t = slide.timeline;
    slide
        .layout_master
        .then_some(MASTER)
        .into_iter()
        .chain(
            PRESETS
                .into_iter()
                .filter_map(|(effect, uri)| (slide.entrance == Some(effect)).then_some(uri)),
        )
        .map(str::to_owned)
        .chain(
            (!t.is_default() && slide.entrance.is_some())
                .then(|| format!("{TIMELINE}{}:{}:{}", t.paragraphs, t.reverse, t.duration())),
        )
}
pub fn write(w: &mut Writer, slide: &Slide) {
    let ids = slide
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(n, s)| s.builds().then_some(n as u32 + 2))
        .collect::<Vec<_>>();
    if let Some(effect) = slide.entrance
        && !ids.is_empty()
    {
        timeline(w, effect, &ids, slide);
    }
    if slide.entrance.is_some() || slide.layout_master {
        w.open("p:extLst", &[]);
        for uri in markers(slide) {
            w.empty("p:ext", &[("uri", &uri)]);
        }
        w.close("p:extLst");
    }
}
pub fn patch(root: &mut Elem, was: &Slide, now: &Slide, ids: &[u32], changed_shapes: bool) {
    if was.timeline != now.timeline
        || was.entrance != now.entrance
        || (now.entrance.is_some() && changed_shapes)
    {
        root.remove("p:timing");
        if let Some(effect) = now.entrance
            && !ids.is_empty()
        {
            let mut w = Writer::fragment();
            timeline(&mut w, effect, ids, now);
            let fragment = root.fragment(&w.finish(), "");
            if let Some(node) = fragment.first().and_then(|i| i.as_elem()) {
                root.insert_ordered(node.clone(), ORDER);
            }
        }
    }
    if was.timeline == now.timeline
        && was.layout_master == now.layout_master
        && was.entrance == now.entrance
    {
        return;
    }
    let list = root.child_or_insert("p:extLst", ORDER);
    list.items_mut().retain(|i| {
        i.as_elem().and_then(|e| e.attr("uri")).is_none_or(|uri| {
            uri != MASTER
                && !uri.starts_with(TIMELINE)
                && !PRESETS.iter().any(|(_, name)| *name == uri)
        })
    });
    for uri in markers(now) {
        let mut node = Elem::new(list.scope(), "p:ext");
        node.set_attr("uri", uri);
        list.push(node);
    }
    if list.elements().next().is_none() {
        root.remove("p:extLst");
    }
}
fn timeline(w: &mut Writer, effect: Entrance, ids: &[u32], slide: &Slide) {
    let mut groups = slide
        .shapes
        .iter()
        .filter(|s| s.builds())
        .zip(ids.iter().copied())
        .map(|(s, id)| (id, slide.timeline.count(s)))
        .collect::<Vec<_>>();
    if slide.timeline.reverse {
        groups.reverse();
    }
    let duration = slide.timeline.duration().to_string();
    let (preset, subtype, filter) = match effect {
        Entrance::Appear => ("1", "0", None),
        Entrance::Fade => ("10", "0", Some("fade")),
        Entrance::Wipe => ("22", "2", Some("wipe(right)")),
    };
    let delay = |w: &mut Writer, value: &str| {
        w.open("p:stCondLst", &[]);
        w.empty("p:cond", &[("delay", value)]);
        w.close("p:stCondLst");
    };
    w.open("p:timing", &[]);
    w.open("p:tnLst", &[]);
    w.open("p:par", &[]);
    w.open(
        "p:cTn",
        &[
            ("id", "1"),
            ("dur", "indefinite"),
            ("restart", "never"),
            ("nodeType", "tmRoot"),
        ],
    );
    w.open("p:childTnLst", &[]);
    w.open("p:seq", &[("concurrent", "1"), ("nextAc", "seek")]);
    w.open(
        "p:cTn",
        &[("id", "2"), ("dur", "indefinite"), ("nodeType", "mainSeq")],
    );
    w.open("p:childTnLst", &[]);
    let mut next = 2usize;
    let mut id = || {
        next += 1;
        next.to_string()
    };
    for &(shape, count) in &groups {
        for paragraph in 0..count {
            let target = |w: &mut Writer| {
                w.open("p:tgtEl", &[]);
                w.open("p:spTgt", &[("spid", &shape.to_string())]);
                if count > 1 {
                    let pos = paragraph.to_string();
                    w.open("p:txEl", &[]);
                    w.empty("p:pRg", &[("st", &pos), ("end", &pos)]);
                    w.close("p:txEl");
                }
                w.close("p:spTgt");
                w.close("p:tgtEl");
            };
            for wait in ["indefinite", "0"] {
                w.open("p:par", &[]);
                w.open("p:cTn", &[("id", &id()), ("fill", "hold")]);
                delay(w, wait);
                w.open("p:childTnLst", &[]);
            }
            w.open("p:par", &[]);
            w.open(
                "p:cTn",
                &[
                    ("id", &id()),
                    ("presetID", preset),
                    ("presetClass", "entr"),
                    ("presetSubtype", subtype),
                    ("fill", "hold"),
                    ("nodeType", "clickEffect"),
                ],
            );
            delay(w, "0");
            w.open("p:childTnLst", &[]);
            w.open("p:set", &[]);
            w.open("p:cBhvr", &[]);
            w.open("p:cTn", &[("id", &id()), ("dur", "1"), ("fill", "hold")]);
            delay(w, "0");
            w.close("p:cTn");
            target(w);
            w.open("p:attrNameLst", &[]);
            w.text_element("p:attrName", &[], "style.visibility");
            w.close("p:attrNameLst");
            w.close("p:cBhvr");
            w.open("p:to", &[]);
            w.empty("p:strVal", &[("val", "visible")]);
            w.close("p:to");
            w.close("p:set");
            if let Some(filter) = filter {
                w.open("p:animEffect", &[("transition", "in"), ("filter", filter)]);
                w.open("p:cBhvr", &[]);
                w.empty("p:cTn", &[("id", &id()), ("dur", &duration)]);
                target(w);
                w.close("p:cBhvr");
                w.close("p:animEffect");
            }
            for _ in 0..3 {
                w.close("p:childTnLst");
                w.close("p:cTn");
                w.close("p:par");
            }
        }
    }
    w.close("p:childTnLst");
    w.close("p:cTn");
    for (list, evt) in [("p:prevCondLst", "onPrev"), ("p:nextCondLst", "onNext")] {
        w.open(list, &[]);
        w.open("p:cond", &[("evt", evt), ("delay", "0")]);
        w.open("p:tgtEl", &[]);
        w.empty("p:sldTgt", &[]);
        w.close("p:tgtEl");
        w.close("p:cond");
        w.close(list);
    }
    w.close("p:seq");
    w.close("p:childTnLst");
    w.close("p:cTn");
    w.close("p:par");
    w.close("p:tnLst");
    if groups.iter().any(|(_, n)| *n > 1) {
        w.open("p:bldLst", &[]);
        for (id, count) in groups {
            if count > 1 {
                w.empty(
                    "p:bldP",
                    &[
                        ("spid", &id.to_string()),
                        ("grpId", "0"),
                        ("build", "p"),
                        ("bldLvl", "1"),
                    ],
                );
            }
        }
        w.close("p:bldLst");
    }
    w.close("p:timing");
}
