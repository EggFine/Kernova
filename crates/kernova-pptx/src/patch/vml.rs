//! Drawings that slides show from another part, in the old way (VML):
//! objects embedded by PowerPoint 2007, and the diagrams of older versions.
//!
//! A slide names them by numbers such as `_x0000_s1026`, which no two
//! drawings in a file share: each part has blocks of 1024 of them.

use super::Patch;
use crate::PptxError;
use crate::vocab::REL_VML;
use kernova_ooxml::tree::{Elem, Tree};
use std::collections::{BTreeMap, HashMap};

const CT_VML: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";

/// Finds the numbers in a value such as `#_s2057` or `_x0000_s1026`: what
/// comes before one, the number and what comes after it.
fn number(value: &str) -> Option<(&str, u32, &str)> {
    let start = ["_x0000_s", "_s"]
        .iter()
        .find_map(|mark| Some(value.find(mark)? + mark.len()))?;
    let digits = value[start..]
        .find(|c: char| !c.is_ascii_digit())
        .map_or(value.len(), |end| start + end);
    let number = value[start..digits].parse().ok()?;
    Some((&value[..start], number, &value[digits..]))
}

/// Whether an element is the drawing with this number.
fn is_drawing(elem: &Elem, wanted: u32) -> bool {
    ["o:spid", "id"]
        .iter()
        .find_map(|name| number(elem.attr(name)?))
        .is_some_and(|(_, number, _)| number == wanted)
}

/// The blocks of numbers a part has.
fn blocks(root: &Elem) -> Vec<u32> {
    let map = root.at(&["o:shapelayout", "o:idmap"]);
    map.and_then(|map| map.attr("data"))
        .into_iter()
        .flat_map(|data| data.split(','))
        .filter_map(|block| block.trim().parse().ok())
        .collect()
}

impl Patch<'_, '_> {
    /// Copies the drawing `spid` of a slide of a file to the slide `to`,
    /// and gives its new number. `None` if there is no such drawing.
    pub(super) fn copy_drawing(
        &mut self,
        origin: usize,
        slide: &str,
        spid: &str,
        to: &str,
        shared: &mut BTreeMap<String, String>,
    ) -> Result<Option<String>, PptxError> {
        let Some((_, wanted, _)) = number(spid) else {
            return Ok(None);
        };
        let from = self.origins.editor(origin);
        let mut found = None;
        for rel in from.relationships(slide)? {
            if !rel.kind.ends_with("/vmlDrawing") {
                continue;
            }
            // These are not always well formed.
            let Ok(Some(tree)) = from.tree(&rel.target, &[]) else {
                continue;
            };
            let place = tree.root.elements().position(|e| is_drawing(e, wanted));
            if let Some(place) = place {
                found = Some((rel.target, tree, place));
                break;
            }
        }
        let Some((part, source, place)) = found else {
            return Ok(None);
        };
        let Some(mut copy) = source.root.elements().nth(place).cloned() else {
            return Ok(None);
        };

        let (here, mut tree) = self.drawings(to)?;
        let block = blocks(&tree.root).first().copied().unwrap_or(1);
        let mut next = block * 1024 + 1;
        tree.root.walk(&mut |elem| {
            for (_, value) in elem.attrs() {
                if let Some((_, number, _)) = number(value)
                    && number / 1024 == block
                {
                    next = next.max(number + 1);
                }
            }
        });
        let mut numbers: HashMap<u32, u32> = HashMap::new();
        copy.walk(&mut |elem| {
            for name in ["o:spid", "id"] {
                if let Some((_, old, _)) = elem.attr(name).and_then(number) {
                    numbers.entry(old).or_insert_with(|| {
                        next += 1;
                        next - 1
                    });
                }
            }
        });
        let renumber = |elem: &mut Elem| {
            let changed: Vec<(String, String)> = elem
                .attrs()
                .filter_map(|(name, value)| {
                    let (before, old, after) = number(value)?;
                    Some((
                        name.to_owned(),
                        format!("{before}{}{after}", numbers.get(&old)?),
                    ))
                })
                .collect();
            for (name, value) in changed {
                elem.set_attr(&name, value);
            }
        };
        copy.walk_mut(&mut |elem| renumber(elem));

        // Its pictures.
        let from = self.origins.editor(origin);
        let rels = from.relationships(&part)?;
        let mut ids: HashMap<String, String> = HashMap::new();
        copy.walk(&mut |elem| {
            for (name, value) in elem.attrs() {
                if name == "o:relid" || name.starts_with("r:") {
                    ids.insert(value.to_owned(), String::new());
                }
            }
        });
        for (id, new) in &mut ids {
            let Some(rel) = rels.iter().find(|rel| rel.id == *id) else {
                continue;
            };
            let target = if rel.external {
                Some(rel.target.clone())
            } else {
                let from = self.origins.editor(origin);
                self.editor.transplant(from, &rel.target, shared)?
            };
            if let Some(target) = target {
                *new = self
                    .editor
                    .relate(&here, &rel.kind, &target, rel.external)?;
            }
        }
        copy.walk_mut(&mut |elem| {
            let changed: Vec<(String, String)> = elem
                .attrs()
                .filter(|(name, _)| *name == "o:relid" || name.starts_with("r:"))
                .filter_map(|(name, value)| Some((name.to_owned(), ids.get(value)?.clone())))
                .collect();
            for (name, value) in changed {
                elem.set_attr(&name, value);
            }
        });

        // The kinds of shape it is of, and what holds connectors to it.
        let mut kinds: Vec<String> = Vec::new();
        copy.walk(&mut |elem| {
            if let Some(kind) = elem.attr("type").and_then(|kind| kind.strip_prefix('#')) {
                kinds.push(kind.to_owned());
            }
        });
        let is_kind =
            |elem: &Elem, kind: &str| elem.is("v:shapetype") && elem.attr("id") == Some(kind);
        for kind in kinds {
            let known = tree.root.any(&|elem| is_kind(elem, &kind))
                || copy.any(&|elem| is_kind(elem, &kind));
            if known {
                continue;
            }
            let mut found = None;
            source.root.walk(&mut |elem| {
                if found.is_none() && is_kind(elem, &kind) {
                    found = Some(elem.clone());
                }
            });
            if let Some(kind) = found {
                let kind = kind.portable(tree.root.scope());
                tree.root.push(kind);
            }
        }
        let rules: Vec<Elem> = source
            .root
            .at(&["o:shapelayout", "o:rules"])
            .into_iter()
            .flat_map(|rules| rules.elements())
            .filter(|rule| {
                rule.attr("idref")
                    .and_then(number)
                    .is_some_and(|(_, number, _)| numbers.contains_key(&number))
            })
            .cloned()
            .collect();
        if !rules.is_empty()
            && let Some(layout) = tree.root.child_mut("o:shapelayout")
        {
            let there =
                layout.child_or_insert("o:rules", &["o:idmap", "o:regrouptable", "o:rules"]);
            there.put_attr("v:ext", Some("edit"));
            let mut count = there.elements().count();
            for mut rule in rules {
                count += 1;
                rule.walk_mut(&mut |elem| renumber(elem));
                rule.set_attr("id", format!("V:Rule{}", 100 + count));
                let rule = rule.portable(there.scope());
                there.push(rule);
            }
        }
        let copy = copy.portable(tree.root.scope());
        tree.root.push(copy);
        self.editor.put_tree(&here, &tree)?;
        Ok(numbers.get(&wanted).map(|new| format!("_x0000_s{new}")))
    }

    /// The part a slide has its drawings in, a new one if it has none.
    fn drawings(&mut self, slide: &str) -> Result<(String, Tree), PptxError> {
        if let Some(part) = self.editor.related(slide, "/vmlDrawing")?
            && let Ok(Some(tree)) = self.editor.tree(&part, &[])
        {
            return Ok((part, tree));
        }
        let mut block = 1;
        for part in self.editor.parts() {
            if part.to_ascii_lowercase().ends_with(".vml")
                && let Ok(Some(tree)) = self.editor.tree(&part, &[])
            {
                block = blocks(&tree.root)
                    .into_iter()
                    .fold(block, |block, known| block.max(known + 1));
            }
        }
        let markup = format!(
            "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:p=\"urn:schemas-microsoft-com:office:powerpoint\" xmlns:oa=\"urn:schemas-microsoft-com:office:activation\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{block}\"/></o:shapelayout></xml>"
        );
        let part = self.editor.add(
            "ppt/drawings/vmlDrawing1.vml",
            CT_VML,
            markup.clone().into_bytes(),
        )?;
        let kind = self.kind(REL_VML);
        self.editor.relate(slide, &kind, &part, false)?;
        let tree = Tree::parse(markup.as_bytes(), &[])
            .map_err(|message| PptxError::Check(format!("{part}: {message}")))?;
        Ok((part, tree))
    }
}

/// The drawings an element shows from another part.
pub(super) fn drawings_in(elem: &Elem) -> Vec<String> {
    let mut found = Vec::new();
    elem.walk(&mut |inner| found.extend(inner.attr("spid").map(str::to_owned)));
    found
}

/// Whether an element is nothing without its drawing.
pub(super) fn is_only_drawing(elem: &Elem) -> bool {
    elem.any(&|inner| inner.name().ends_with("}legacyDrawing"))
}

/// Gives the drawings of an element their new numbers; one that has none is
/// not named any more.
pub(super) fn rename(elem: &mut Elem, numbers: &HashMap<String, String>) {
    elem.walk_mut(&mut |inner| {
        if let Some(old) = inner.attr("spid").map(str::to_owned) {
            inner.put_attr("spid", numbers.get(&old).map(String::as_str));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_have_numbers() {
        assert_eq!(number("_x0000_s1026"), Some(("_x0000_s", 1026, "")));
        assert_eq!(number("#_s2057"), Some(("#_s", 2057, "")));
        assert_eq!(number("#_x0000_t75"), None);
        assert_eq!(number("rId1"), None);
    }
}
