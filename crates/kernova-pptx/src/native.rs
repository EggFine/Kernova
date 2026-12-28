//! Project the user-selected layout source onto its native slide layout.
//! Keep the master's theme, text defaults, graphics and unrelated layouts.
use crate::{PptxError, export::template, xml::Writer};
use kernova_ooxml::edit::Editor;
use kernova_ooxml::tree::Elem;
use kernova_slides::{Binding, Presentation, Slide};
pub(crate) fn needed(book: &Presentation) -> bool {
    book.slides()
        .iter()
        .any(|s| s.layout_master || s.shapes.iter().any(|o| o.binding.is_some()))
}

pub(crate) fn write(editor: &mut Editor, book: &Presentation, main: &str) -> Result<(), PptxError> {
    if !needed(book) {
        return Ok(());
    }
    let Some(pres) = editor.read_xml(main)? else {
        return Ok(());
    };
    let rels = editor.relationships(main)?;
    let Some(ids) = pres.child("p:sldIdLst") else {
        return Ok(());
    };
    for (entry, slide) in ids.children_named("p:sldId").zip(book.slides()) {
        let Some(rel) = rels
            .iter()
            .find(|r| !r.external && Some(r.id.as_str()) == entry.attr("r:id"))
        else {
            continue;
        };
        if slide.shapes.iter().any(|s| s.binding.is_some()) {
            objects(editor, slide, &rel.target)?;
        }
        if slide.layout_master
            && let Some(layout) = editor.related(&rel.target, "/slideLayout")?
        {
            apply_layout(editor, slide, &rel.target, &layout)?;
        }
    }
    Ok(())
}
fn apply_layout(
    editor: &mut Editor,
    slide: &Slide,
    part: &str,
    layout: &str,
) -> Result<(), PptxError> {
    let Some(mut tree) = editor.tree(layout, &[])? else {
        return Ok(());
    };
    let Some(common) = tree.root.child_mut("p:cSld") else {
        return Ok(());
    };
    if let Some(placeholders) = common.child_mut("p:spTree") {
        for node in placeholders.elements_mut().filter(|n| n.is("p:sp")) {
            let Some(ph) = node.at(&["p:nvSpPr", "p:nvPr", "p:ph"]) else {
                continue;
            };
            let index = ph
                .attr("idx")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let Some(source) = slide
                .shapes
                .iter()
                .find(|s| s.placeholder.is_some_and(|p| p.index == index))
            else {
                continue;
            };
            let props = node.child_or_insert(
                "p:spPr",
                &["p:nvSpPr", "p:spPr", "p:style", "p:txBody", "p:extLst"],
            );
            let mut w = Writer::fragment();
            template::xfrm(&mut w, "a:xfrm", &source.frame);
            if let Some(xfrm) = props
                .fragment(&w.finish(), "")
                .first()
                .and_then(|n| n.as_elem())
            {
                props.remove("a:xfrm");
                props.items_mut().insert(0, xfrm.clone().into());
            }
        }
    }
    if slide.background.is_some()
        && let Some(source) = editor.tree(part, &[])?
        && let Some(mut bg) = source.root.at(&["p:cSld", "p:bg"]).cloned()
    {
        if let Some(blip) = bg.at_mut(&["p:bgPr", "a:blipFill", "a:blip"]) {
            let Some(r) = editor
                .relationships(part)?
                .into_iter()
                .find(|r| !r.external && Some(r.id.as_str()) == blip.attr("r:embed"))
            else {
                editor.put_tree(layout, &tree)?;
                return Ok(());
            };
            let id = editor.relate(layout, &r.kind, &r.target, false)?;
            blip.set_attr("r:embed", id);
        }
        common.remove("p:bg");
        common.insert_ordered(
            bg,
            &[
                "p:bg",
                "p:spTree",
                "p:custDataLst",
                "p:controls",
                "p:extLst",
            ],
        );
    }
    editor.put_tree(layout, &tree)?;
    Ok(())
}

fn props(n: &Elem) -> Option<&Elem> {
    n.elements().find_map(|e| e.child("p:cNvPr"))
}

// Match in draw order, including duplicate object names. Leave objects
// owned by foreign groups/alternatives untouched.
fn objects(editor: &mut Editor, slide: &Slide, part: &str) -> Result<(), PptxError> {
    use std::collections::{HashMap, VecDeque};
    let Some(mut doc) = editor.tree(part, &[])? else {
        return Ok(());
    };
    let Some(tree) = doc.root.at_mut(&["p:cSld", "p:spTree"]) else {
        return Ok(());
    };
    let mut by_name = HashMap::new();
    for (i, node) in tree.elements().enumerate() {
        if let Some(c) = props(node)
            && let (Some(name), Some(id)) = (c.attr("name"), c.attr("id"))
        {
            by_name
                .entry(name.to_owned())
                .or_insert_with(VecDeque::new)
                .push_back((i, id.to_owned()));
        }
    }
    let ids: HashMap<_, _> = slide
        .shapes
        .iter()
        .filter_map(|s| Some((s.id, by_name.get_mut(&s.name)?.pop_front()?)))
        .collect();
    let mut nodes = tree.elements_mut().collect::<Vec<_>>();
    for s in &slide.shapes {
        let Some(binding) = &s.binding else {
            continue;
        };
        let Some((index, id)) = ids.get(&s.id) else {
            continue;
        };
        let n = &mut *nodes[*index];
        match binding {
            Binding::Connector { from, to } => {
                let Some(props) = n.at_mut(&["p:nvCxnSpPr", "p:cNvCxnSpPr"]) else {
                    continue;
                };
                let (Some((_, start)), Some((_, end))) = (ids.get(from), ids.get(to)) else {
                    continue;
                };
                props.remove("a:stCxn");
                props.remove("a:endCxn");
                for (tag, id, right) in [
                    ("a:stCxn", start, !s.frame.flip_h),
                    ("a:endCxn", end, s.frame.flip_h),
                ] {
                    props.insert_ordered(
                        Elem::new(props.scope(), tag)
                            .with("id", id)
                            .with("idx", if right { "3" } else { "1" }),
                        &["a:cxnSpLocks", "a:stCxn", "a:endCxn", "a:extLst"],
                    );
                }
            }
            Binding::Clip { .. } => {
                if let Some((ext, kind, bytes)) = s.clip()
                    && let Some(nv) = n.child_mut("p:nvPicPr")
                {
                    let video = kind.starts_with("video/");
                    let tag = if video { "a:videoFile" } else { "a:audioFile" };
                    let old = nv.at(&["p:nvPr", tag]).and_then(|e| e.attr("r:link"));
                    if let Some(old) = old
                        && let Some(r) = editor
                            .relationships(part)?
                            .into_iter()
                            .find(|r| !r.external && r.id == old)
                        && editor.read(&r.target)?.as_deref() == Some(bytes.as_ref())
                    {
                        continue;
                    }
                    let path =
                        editor.add(&format!("ppt/media/clip1.{ext}"), kind, bytes.to_vec())?;
                    let rel = editor.relate(
                        part,
                        &format!(
                            "{}/{}",
                            crate::vocab::NS_R,
                            if video { "video" } else { "audio" }
                        ),
                        &path,
                        false,
                    )?;
                    let media = editor.relate(
                        part,
                        "http://schemas.microsoft.com/office/2007/relationships/media",
                        &path,
                        false,
                    )?;
                    let v = nv.child_or_insert("p:nvPr", &["p:cNvPr", "p:cNvPicPr", "p:nvPr"]);
                    for k in ["a:audioFile", "a:wavAudioFile", "a:videoFile"] {
                        v.remove(k);
                    }
                    v.insert_ordered(
                        Elem::new(v.scope(), tag).with("r:link", rel),
                        &[
                            "p:ph",
                            "a:videoFile",
                            "a:audioFile",
                            "p:custDataLst",
                            "p:extLst",
                        ],
                    );
                    let list =
                        v.child_or_insert("p:extLst", &["p:ph", "p:custDataLst", "p:extLst"]);
                    list.items_mut()
                        .retain(|i| i.as_elem().is_none_or(|e| e.child("p14:media").is_none()));
                    let mut ex = Elem::new(list.scope(), "p:ext")
                        .with("uri", "{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}");
                    ex.push(Elem::new(ex.scope(), "p14:media").with("r:embed", media));
                    list.push(ex);
                    if let Some(c) = nv.child_mut("p:cNvPr") {
                        c.remove("a:hlinkClick");
                        c.insert_ordered(
                            Elem::new(c.scope(), "a:hlinkClick")
                                .with("r:id", "")
                                .with("action", "ppaction://media"),
                            &["a:hlinkClick", "a:hlinkHover", "a:extLst"],
                        );
                    }
                }
            }
            Binding::Process => crate::diagrams::write(editor, part, n, s, id)?,
        }
    }
    editor.put_tree(part, &doc)?;
    Ok(())
}
