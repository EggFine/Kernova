//! Map the flat editor's picture runs to DrawingML groups. Only combine
//! adjacent members on the same anchor, so we never move intervening text,
//! change a link/comment boundary, or change the z-order of other objects.
//! Transform in EMU, rounding only when reading a scaled group.
use crate::vocab::NS_PIC;
use kernova_document::{PictureOffset, PicturePlacement};
use kernova_ooxml::tree::{Elem, Item, Tree};

const GROUP: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const FRAME: &[&str] = &["w:drawing", "wp:anchor"];
const DATA: &[&str] = &["a:graphic", "a:graphicData"];
const MAX: i64 = 27_273_042_316_900;
const LIMIT: usize = 256;

fn pair(element: &Elem, keys: [&str; 2]) -> Option<[i64; 2]> {
    let value = |key| {
        element
            .attr(key)?
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|x| (-MAX..=MAX).contains(x))
    };
    Some([value(keys[0])?, value(keys[1])?])
}

fn size(el: &Elem) -> Option<[i64; 2]> {
    let s = pair(el, ["cx", "cy"])?;
    s.iter().all(|n| *n > 0).then_some(s)
}

fn put(el: &mut Elem, keys: [&str; 2], values: [i64; 2]) {
    for (key, v) in keys.into_iter().zip(values) {
        el.set_attr(key, v.to_string())
    }
}

fn simple(run: &Elem) -> Option<&Elem> {
    if !run.is("w:r") || run.elements().filter(|e| !e.is("w:rPr")).count() != 1 {
        return None;
    }
    let frame = run.at(FRAME)?;
    if frame.child("wp:wrapTight").is_some()
        || frame.child("wp:wrapThrough").is_some()
        || !matches!(frame.attr("simplePos"), None | Some("0" | "off" | "false"))
    {
        return None;
    }
    Some(frame)
}

fn offsets(frame: &Elem) -> Option<[i64; 2]> {
    let read = |axis| {
        frame
            .at(&[axis, "wp:posOffset"])?
            .text()
            .trim()
            .parse::<i32>()
            .ok()
            .map(i64::from)
    };
    Some([read("wp:positionH")?, read("wp:positionV")?])
}

fn position(frame: &mut Elem, xy: [i64; 2], wh: [i64; 2]) -> Option<()> {
    for (axis, value) in ["wp:positionH", "wp:positionV"].into_iter().zip(xy) {
        frame
            .at_mut(&[axis, "wp:posOffset"])?
            .set_text(&i32::try_from(value).ok()?.to_string());
    }
    if wh.iter().any(|v| !(1..=MAX).contains(v)) {
        return None;
    }
    put(frame.child_mut("wp:extent")?, ["cx", "cy"], wh);
    Some(())
}

fn plain_xfrm(t: &Elem) -> bool {
    // Rotation changes the axis aligned bounds. Keep those drawings separate.
    matches!(t.attr("rot"), None | Some("0"))
}

struct Member<'a> {
    reference: PicturePlacement,
    xy: [i64; 2],
    wh: [i64; 2],
    id: &'a str,
    pic: &'a Elem,
    props: Option<String>,
}

fn member(item: &Item) -> Option<Member<'_>> {
    let run = item.as_elem()?;
    let f = simple(run)?;
    let descr = f.child("wp:docPr")?;
    if !descr.attr("name")?.contains(" [Kernova-group-") {
        return None;
    }
    let mut reference = crate::anchor::read(&f.to_xml())?;
    if reference.group == 0 {
        return None;
    }
    reference.horizontal.1 = PictureOffset::Points(0.);
    reference.vertical.1 = PictureOffset::Points(0.);
    let pic = f.at(DATA)?.child("pic:pic")?;
    if !plain_xfrm(pic.at(&["pic:spPr", "a:xfrm"])?) {
        return None;
    }
    Some(Member {
        reference,
        xy: offsets(f)?,
        wh: size(f.child("wp:extent")?)?,
        id: descr.attr("id")?,
        pic,
        props: run.child("w:rPr").map(Elem::to_markup),
    })
}

fn combine(first: &Elem, members: &[Member<'_>]) -> Option<Elem> {
    let mut run = first.clone();
    let frame = run.at_mut(FRAME)?;
    let mut xy = members[0].xy;
    let mut far = xy;
    for m in members {
        for i in 0..2 {
            xy[i] = xy[i].min(m.xy[i]);
            far[i] = far[i].max(m.xy[i] + m.wh[i]);
        }
    }
    let wh = [far[0] - xy[0], far[1] - xy[1]];
    position(frame, xy, wh)?;
    let data = frame.at_mut(DATA)?;
    data.set_attr("uri", GROUP);
    data.remove("pic:pic");
    let mut group = Elem::new(data.scope(), "wpg:wgp");
    let scope = group.scope().clone();
    group.push(Elem::new(&scope, "wpg:cNvGrpSpPr"));
    let mut t = Elem::new(&scope, "a:xfrm");
    for key in ["", "ch"] {
        let off = if key.is_empty() { "a:off" } else { "a:chOff" };
        let ext = if key.is_empty() { "a:ext" } else { "a:chExt" };
        t.push(Elem::new(&scope, off).with("x", "0").with("y", "0"));
        t.push(
            Elem::new(&scope, ext)
                .with("cx", wh[0].to_string())
                .with("cy", wh[1].to_string()),
        );
    }
    group.push(Elem::new(&scope, "wpg:grpSpPr").holding(t));
    for m in members {
        let mut pic = m.pic.portable(&scope);
        pic.at_mut(&["pic:nvPicPr", "pic:cNvPr"])?
            .set_attr("id", m.id);
        let t = pic.at_mut(&["pic:spPr", "a:xfrm"])?;
        put(
            t.child_mut("a:off")?,
            ["x", "y"],
            [m.xy[0] - xy[0], m.xy[1] - xy[1]],
        );
        put(t.child_mut("a:ext")?, ["cx", "cy"], m.wh);
        group.push(pic);
    }
    data.push(group);
    Some(run)
}

pub(crate) fn join(root: &mut Elem) {
    root.walk_mut(&mut |p| {
        if !p.is("w:p") || !p.elements().any(|r| r.at(FRAME).is_some()) {
            return;
        }
        let items = p.items();
        let mut changes = vec![];
        let mut i = 0;
        while i < items.len() {
            let Some(first) = member(&items[i]) else {
                i += 1;
                continue;
            };
            let mut members = vec![first];
            for item in items[i + 1..].iter().take(LIMIT - 1) {
                let Some(m) = member(item) else { break };
                if m.reference != members[0].reference || m.props != members[0].props {
                    break;
                }
                members.push(m);
            }
            if members.len() > 1
                && let Some(run) = combine(items[i].as_elem().unwrap(), &members)
            {
                changes.push((i..i + members.len(), run));
            }
            i += members.len();
        }
        for (range, run) in changes.into_iter().rev() {
            p.items_mut().splice(range, [run.into()]);
        }
    });
}

pub(crate) fn fresh(source: String) -> String {
    if source.contains(" [Kernova-group-")
        && let Ok(mut tree) = Tree::parse(source.as_bytes(), &[])
    {
        join(&mut tree.root);
        return tree.write();
    }
    source
}

fn split(run: &Elem, last_id: &mut u32, budget: &mut usize) -> Option<Vec<Item>> {
    let frame = simple(run)?;
    let group = frame.at(DATA)?.child("wpg:wgp")?;
    if group
        .elements()
        .any(|n| !matches!(n.name(), "pic:pic" | "wpg:grpSpPr" | "wpg:cNvGrpSpPr"))
    {
        return None;
    }
    let count = group.children_named("pic:pic").count();
    if !(2..=LIMIT).contains(&count) {
        return None;
    }
    let props = group.child("wpg:grpSpPr")?;
    let transform = props.child("a:xfrm")?;
    if !plain_xfrm(transform)
        || transform.attr("flipH").is_some()
        || transform.attr("flipV").is_some()
        || props.elements().count() != 1
    {
        return None;
    }
    let base = pair(transform.child("a:chOff")?, ["x", "y"])?;
    let unit = size(transform.child("a:chExt")?)?;
    let wh = size(frame.child("wp:extent")?)?;
    let xy = offsets(frame)?;
    let placement = crate::anchor::read(&frame.to_xml())?;
    let desc = frame.child("wp:docPr")?;
    let id = desc.attr("id")?.parse::<u32>().ok()?;
    let name = desc.attr("name").unwrap_or("组合");
    let name = if placement.group == 0 {
        format!("{name} [Kernova-group-{}]", (1u64 << 32) + u64::from(id))
    } else {
        name.to_owned()
    };
    let mut template = run.clone();
    let data = template.at_mut(FRAME)?.at_mut(DATA)?;
    data.remove("wpg:wgp");
    data.set_attr("uri", NS_PIC);
    *budget = budget.checked_sub(template.to_markup().len().checked_mul(count)?)?;
    let mut result = vec![];
    for (j, pic) in group.children_named("pic:pic").enumerate() {
        let t = pic.at(&["pic:spPr", "a:xfrm"])?;
        if !plain_xfrm(t)
            || pic
                .at(&["pic:blipFill", "a:blip"])?
                .attr("r:embed")
                .is_none()
        {
            return None;
        }
        let at = pair(t.child("a:off")?, ["x", "y"])?;
        let dim = size(t.child("a:ext")?)?;
        let scale = |n: i64, i: usize| (n as f64 * wh[i] as f64 / unit[i] as f64).round() as i64;
        let mut child = template.clone();
        let f = child.at_mut(FRAME)?;
        let pos = [
            xy[0].checked_add(scale(at[0] - base[0], 0))?,
            xy[1].checked_add(scale(at[1] - base[1], 1))?,
        ];
        let extent = [scale(dim[0], 0), scale(dim[1], 1)];
        position(f, pos, extent)?;
        let descr = f.child_mut("wp:docPr")?;
        if j > 0 {
            *last_id = last_id.checked_add(1)?;
            descr.set_attr("id", last_id.to_string());
            f.remove_attr("wp14:anchorId");
            f.remove_attr("wp14:editId");
        }
        f.child_mut("wp:docPr")?.set_attr("name", &name);
        let data = f.at_mut(DATA)?;
        let mut p = pic.portable(data.scope());
        let t = p.at_mut(&["pic:spPr", "a:xfrm"])?;
        put(t.child_mut("a:off")?, ["x", "y"], [0, 0]);
        put(t.child_mut("a:ext")?, ["cx", "cy"], extent);
        data.push(p);
        result.push(child.into());
    }
    Some(result)
}

/// Expand before assigning source positions, so the normal preservation
/// writer can edit one member without applying that edit to every picture.
pub(crate) fn expand(bytes: Vec<u8>) -> Vec<u8> {
    if !bytes.windows(4).any(|w| w == b":wgp") {
        return bytes;
    }
    let Ok(mut tree) = Tree::parse(&bytes, &[]) else {
        return bytes;
    };
    let mut last_id = 0u32;
    tree.root.walk(&mut |e| {
        if e.is("wp:docPr")
            && let Some(id) = e.attr("id").and_then(|s| s.parse::<u32>().ok())
        {
            last_id = last_id.max(id);
        }
    });
    let mut changed = false;
    let mut budget = 16 * 1024 * 1024;
    tree.root.walk_mut(&mut |p| {
        if !p.is("w:p") || !p.elements().any(|r| r.at(FRAME).is_some()) {
            return;
        }
        let mut items = vec![];
        for item in std::mem::take(p.items_mut()) {
            if let Some(children) = item
                .as_elem()
                .and_then(|r| split(r, &mut last_id, &mut budget))
            {
                items.extend(children);
                changed = true;
            } else {
                items.push(item);
            }
        }
        *p.items_mut() = items;
    });
    if changed {
        tree.write().into_bytes()
    } else {
        bytes
    }
}
