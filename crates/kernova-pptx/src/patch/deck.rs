//! The presentation part and what else is about the slides as a whole:
//! their order, their sections, custom shows, links between them, and the
//! file's properties.

use super::copies::{fall_back, is_link, is_zoom};
use super::slides::Home;
use super::{Patch, Pictures, is_same_slide};
use crate::PptxError;
use crate::vocab::REL_SLIDE;
use kernova_ooxml::edit::key;
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Metadata, Slide};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// The children of `p:presentation`.
pub(super) const PRESENTATION: &[&str] = &[
    "p:sldMasterIdLst",
    "p:notesMasterIdLst",
    "p:handoutMasterIdLst",
    "p:sldIdLst",
    "p:sldSz",
    "p:notesSz",
    "p:smartTags",
    "p:embeddedFontLst",
    "p:custShowLst",
    "p:photoAlbum",
    "p:custDataLst",
    "p:kinsoku",
    "p:defaultTextStyle",
    "p:modifyVerifier",
    "p:extLst",
];

/// An entry of the list of slides.
struct Entry {
    elem: Elem,
    /// The slide of the file it is for, as far as Kernova could read it.
    slide: Option<usize>,
}

/// Custom shows by their number, with their names.
pub(super) type Shows = BTreeMap<String, String>;

fn id_of(entry: &Elem) -> Option<u32> {
    entry.attr("id")?.trim().parse().ok()
}

impl Patch<'_, '_> {
    /// Lists the slides as they are now, each in its part. Gives the custom
    /// shows that are no more because their slides are gone.
    pub(super) fn deck(&mut self, homes: &[Home], parts: &[String]) -> Result<Shows, PptxError> {
        let known = self.origins.own().read.slides.len();
        let is_same = homes.len() == known
            && homes
                .iter()
                .enumerate()
                .all(|(at, home)| *home == Home::Own(at));
        if is_same {
            return Ok(Shows::new());
        }
        let main = self.origins.main().to_owned();
        let Some(mut tree) = self.editor.tree(&main, &[])? else {
            return Ok(Shows::new());
        };
        let rels = self.editor.relationships(&main)?;
        let slide_of: HashMap<String, usize> = self
            .origins
            .own()
            .read
            .slides
            .iter()
            .enumerate()
            .map(|(at, slide)| (key(&slide.part), at))
            .collect();
        let target = |entry: &Elem| {
            let id = entry.attr("r:id")?;
            rels.iter()
                .find(|rel| rel.id == id)
                .map(|rel| key(&rel.target))
        };
        let list = tree.root.child_or_insert("p:sldIdLst", PRESENTATION);
        let old: Vec<Entry> = list
            .children_named("p:sldId")
            .map(|entry| Entry {
                elem: entry.clone(),
                slide: target(entry).and_then(|part| slide_of.get(&part).copied()),
            })
            .collect();
        let scope = list.scope().clone();
        let mut next = old
            .iter()
            .filter_map(|entry| id_of(&entry.elem))
            .max()
            .unwrap_or(255)
            .max(255)
            + 1;
        let mut new: Vec<Entry> = Vec::new();
        let kind = self.kind(REL_SLIDE);
        for (home, part) in homes.iter().zip(parts) {
            let slide = match home {
                Home::Own(slide) => Some(*slide),
                _ => None,
            };
            let kept = slide.and_then(|slide| old.iter().find(|entry| entry.slide == Some(slide)));
            let elem = match kept {
                Some(kept) => kept.elem.clone(),
                None => {
                    let rel = self.editor.relate(&main, &kind, part, false)?;
                    next += 1;
                    Elem::new(&scope, "p:sldId")
                        .with("id", (next - 1).to_string())
                        .with("r:id", rel)
                }
            };
            new.push(Entry { elem, slide });
        }
        // Slides Kernova could not read stay after the one they were after.
        let mut after: Option<usize> = None;
        for entry in &old {
            if entry.slide.is_some() {
                let place = new.iter().position(|known| known.slide == entry.slide);
                after = place.or(after);
            } else if entry.elem.is("p:sldId") {
                let place = after.map_or(0, |after| after + 1);
                new.insert(
                    place,
                    Entry {
                        elem: entry.elem.clone(),
                        slide: None,
                    },
                );
                after = Some(place);
            }
        }
        list.remove("p:sldId");
        let entries: Vec<Item> = new.iter().map(|entry| entry.elem.clone().into()).collect();
        list.items_mut().splice(0..0, entries);

        let gone: Vec<usize> = (0..known)
            .filter(|slide| !homes.contains(&Home::Own(*slide)))
            .collect();
        let gone_parts: HashSet<String> = gone
            .iter()
            .map(|slide| key(&self.origins.own().read.slides[*slide].part))
            .collect();
        let gone_ids: HashSet<u32> = old
            .iter()
            .filter(|entry| entry.slide.is_some_and(|slide| gone.contains(&slide)))
            .filter_map(|entry| id_of(&entry.elem))
            .collect();
        let gone_rels: HashSet<String> = rels
            .iter()
            .filter(|rel| !rel.external && gone_parts.contains(&key(&rel.target)))
            .map(|rel| rel.id.clone())
            .collect();
        let order: Vec<u32> = new.iter().filter_map(|entry| id_of(&entry.elem)).collect();
        sections(&mut tree.root, &order);
        let shows = drop_from_shows(&mut tree.root, &gone_rels);
        self.editor.put_tree(&main, &tree)?;
        if !gone.is_empty() {
            self.editor
                .unrelate(&main, |rel| gone_rels.contains(&rel.id))?;
            self.unlink(&main, &gone_parts, &gone_ids, &shows)?;
        }
        self.shows(&main, &shows, new.len())?;
        Ok(shows)
    }

    /// Takes out what leads to slides that are gone.
    fn unlink(
        &mut self,
        main: &str,
        parts: &HashSet<String>,
        ids: &HashSet<u32>,
        shows: &Shows,
    ) -> Result<(), PptxError> {
        let leads_to_show = |elem: &Elem| {
            elem.attr("action")
                .and_then(|action| action.strip_prefix("ppaction://customshow?id="))
                .is_some_and(|id| shows.contains_key(id.split('&').next().unwrap_or(id)))
        };
        for part in self.editor.parts() {
            if part.ends_with(".rels") || parts.contains(&key(&part)) || key(&part) == key(main) {
                continue;
            }
            let is_xml = part.to_ascii_lowercase().ends_with(".xml");
            if !is_xml {
                continue;
            }
            let dead: HashSet<String> = self
                .editor
                .relationships(&part)?
                .into_iter()
                .filter(|rel| !rel.external && parts.contains(&key(&rel.target)))
                .map(|rel| rel.id)
                .collect();
            let is_slide = self
                .editor
                .content_type(&part)
                .is_some_and(|kind| kind.ends_with("presentationml.slide+xml"));
            let has = |bytes: &[u8], mark: &[u8]| bytes.windows(mark.len()).any(|at| at == mark);
            let leads = is_slide
                && self.editor.read(&part)?.is_some_and(|bytes| {
                    has(&bytes, b"sldId=") || (!shows.is_empty() && has(&bytes, b"//customshow?"))
                });
            if dead.is_empty() && !leads {
                continue;
            }
            if let Some(mut tree) = self.editor.tree(&part, &[])? {
                let is_dead = |elem: &Elem| elem.attr("r:id").is_some_and(|id| dead.contains(id));
                tree.root.prune(&mut |elem| {
                    let is_link = is_link(elem.name());
                    ((is_link || elem.is("p:sld")) && is_dead(elem))
                        || (is_link && leads_to_show(elem))
                });
                // A preview of a slide that is gone is a picture.
                fall_back(&mut tree.root, &|elem| {
                    is_zoom(elem)
                        && elem.any(&|inner| {
                            let id = inner.attr("sldId").and_then(|id| id.trim().parse().ok());
                            id.is_some_and(|id: u32| ids.contains(&id))
                        })
                });
                self.editor.put_tree(&part, &tree)?;
            }
            self.editor.unrelate(&part, |rel| dead.contains(&rel.id))?;
        }
        Ok(())
    }

    /// Lets the settings of the slide show follow: `gone` are the numbers
    /// of custom shows that are no more, and there are `count` slides.
    fn shows(&mut self, main: &str, gone: &Shows, count: usize) -> Result<(), PptxError> {
        let Some(part) = self.editor.related(main, "/presProps")? else {
            return Ok(());
        };
        let Some(mut tree) = self.editor.tree(&part, &[])? else {
            return Ok(());
        };
        let Some(show) = tree.root.child_mut("p:showPr") else {
            return Ok(());
        };
        let place = |elem: &Elem, name: &str| elem.attr(name)?.trim().parse::<usize>().ok();
        let is_gone = show
            .child("p:custShow")
            .and_then(|show| show.attr("id"))
            .is_some_and(|id| gone.contains_key(id))
            || show
                .child("p:sldRg")
                .is_some_and(|range| place(range, "st").is_none_or(|start| start > count.max(1)));
        if is_gone {
            let all = Elem::new(show.scope(), "p:sldAll");
            for item in show.items_mut() {
                if item.is("p:custShow") || item.is("p:sldRg") {
                    *item = all.clone().into();
                }
            }
        } else if let Some(range) = show.child_mut("p:sldRg")
            && place(range, "end").is_some_and(|end| end > count)
        {
            range.set_attr("end", count.to_string());
        }
        self.editor.put_tree(&part, &tree)?;
        Ok(())
    }

    /// The file's properties.
    pub(super) fn properties(&mut self, homes: &[Home], shows: &Shows) -> Result<(), PptxError> {
        let now = self.now;
        let own = self.origins.own();
        let changes = changed(own.read.presentation.meta(), now.meta());
        let first_changed = {
            let was = own.read.presentation.slides().first();
            let pictures = Pictures::new(own.read.presentation.images(), now.images());
            match (was, now.slides().first()) {
                (Some(was), Some(first)) => !is_same_slide(was, first, own.source(), &pictures),
                (was, now) => was.is_some() != now.is_some(),
            }
        } || own.read.presentation.theme() != now.theme()
            || own.read.presentation.slide_size() != now.slide_size();
        let was: Vec<Slide> = own.read.presentation.slides().to_vec();
        self.editor.set_core_properties(&changes)?;
        if let Some(part) = self.editor.related("", "/extended-properties")?
            && let Some(mut tree) = self.editor.tree(&part, &[])?
        {
            app(&mut tree.root, &was, now.slides(), homes, shows);
            self.editor.put_tree(&part, &tree)?;
        }
        if first_changed {
            // A picture of how the first slide looked.
            self.editor
                .unrelate("", |rel| rel.kind.ends_with("/metadata/thumbnail"))?;
        }
        Ok(())
    }
}

/// The properties that were changed.
fn changed<'n>(was: &Metadata, now: &'n Metadata) -> Vec<(&'static str, Option<&'n str>)> {
    [
        ("dc:title", &was.title, &now.title),
        ("dc:creator", &was.author, &now.author),
        ("dc:subject", &was.subject, &now.subject),
        ("cp:keywords", &was.keywords, &now.keywords),
        ("dc:description", &was.description, &now.description),
    ]
    .into_iter()
    .filter(|(_, was, now)| was != now)
    .map(|(name, _, now)| (name, now.as_deref()))
    .collect()
}

/// Counts and lists the slides for the file's properties.
fn app(root: &mut Elem, was: &[Slide], now: &[Slide], homes: &[Home], shows: &Shows) {
    let count = |slides: &[Slide], f: fn(&Slide) -> bool| slides.iter().filter(|s| f(s)).count();
    for (name, f) in [
        ("ap:Slides", (|_| true) as fn(&Slide) -> bool),
        ("ap:Notes", |slide| !slide.notes.is_empty()),
        ("ap:HiddenSlides", |slide| slide.hidden),
    ] {
        let (was, now) = (count(was, f), count(now, f));
        if was != now
            && let Some(elem) = root.child_mut(name)
        {
            elem.set_text(&now.to_string());
        }
    }
    let titles =
        |slides: &[Slide]| -> Vec<Option<String>> { slides.iter().map(Slide::title).collect() };
    let (was_titles, now_titles) = (titles(was), titles(now));
    if was_titles == now_titles && homes.len() == was.len() {
        return;
    }
    if list_titles(root, &was_titles, &now_titles, homes, shows).is_none() {
        // It is only a hint, and better none than a wrong one.
        root.remove("ap:HeadingPairs");
        root.remove("ap:TitlesOfParts");
    }
}

/// What Office calls the slides in the list of a file's parts.
const SLIDE_TITLES: &[&str] = &[
    "Slide Titles",
    "幻灯片标题",
    "投影片標題",
    "スライド タイトル",
    "슬라이드 제목",
    "Folientitel",
    "Titres des diapositives",
    "Títulos de diapositiva",
    "Títulos de Slides",
    "Titoli diapositive",
    "Заголовки слайдов",
];

fn list_titles(
    root: &mut Elem,
    was: &[Option<String>],
    now: &[Option<String>],
    homes: &[Home],
    shows: &Shows,
) -> Option<()> {
    // What the parts are, and how many of them.
    let pairs: Vec<String> = root
        .at(&["ap:HeadingPairs", "vt:vector"])?
        .elements()
        .map(|variant| variant.elements().next().map(Elem::text))
        .collect::<Option<_>>()?;
    let mut groups: Vec<(&str, usize)> = Vec::new();
    for pair in pairs.chunks(2) {
        groups.push((pair[0].trim(), pair.get(1)?.trim().parse().ok()?));
    }
    let fits = |group: &(&str, usize)| group.1 == was.len();
    let slides = groups
        .iter()
        .position(|group| fits(group) && SLIDE_TITLES.contains(&group.0))
        // In a language that is not listed there may be only one it can be.
        .or_else(|| {
            let slides = groups.iter().position(fits)?;
            (!groups[slides + 1..].iter().any(fits)).then_some(slides)
        })?;
    let is_chinese = groups[slides].0.starts_with('幻');

    let list = root.at_mut(&["ap:TitlesOfParts", "vt:vector"])?;
    let scope = list.scope().clone();
    let mut old: VecDeque<Elem> = list.elements().cloned().collect();
    if old.len() != groups.iter().map(|group| group.1).sum::<usize>() {
        return None;
    }
    let mut new: Vec<Item> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for (n, (_, count)) in groups.iter().enumerate() {
        let mut group: Vec<Elem> = old.drain(..*count).collect();
        if n == slides {
            group = now
                .iter()
                .zip(homes)
                .map(|(title, home)| {
                    if let Home::Own(slide) = home
                        && was.get(*slide) == Some(title)
                    {
                        return group[*slide].clone();
                    }
                    let mut elem = Elem::new(&scope, "vt:lpstr");
                    elem.set_text(title.as_deref().unwrap_or(if is_chinese {
                        "PowerPoint 演示文稿"
                    } else {
                        "PowerPoint Presentation"
                    }));
                    elem
                })
                .collect();
        } else if n > slides {
            // Custom shows come after the slides.
            for name in shows.values() {
                if let Some(at) = group.iter().position(|elem| elem.text() == *name) {
                    group.remove(at);
                }
            }
        }
        counts.push(group.len());
        new.extend(group.into_iter().map(Item::from));
    }
    list.set_attr("size", new.len().to_string());
    *list.items_mut() = new;

    let list = root.at_mut(&["ap:HeadingPairs", "vt:vector"])?;
    let mut variants: VecDeque<Elem> = list.elements().cloned().collect();
    let mut new: Vec<Item> = Vec::new();
    for (n, count) in counts.into_iter().enumerate() {
        let (name, mut number) = (variants.pop_front()?, variants.pop_front()?);
        if count > 0 || n == slides {
            number.child_mut("vt:i4")?.set_text(&count.to_string());
            new.extend([name.into(), number.into()]);
        }
    }
    list.set_attr("size", new.len().to_string());
    *list.items_mut() = new;
    Some(())
}

/// Takes slides out of custom shows, and shows without any out of the list.
/// Gives those.
fn drop_from_shows(root: &mut Elem, gone: &HashSet<String>) -> Shows {
    let mut empty = Shows::new();
    let Some(list) = root.child_mut("p:custShowLst") else {
        return empty;
    };
    list.items_mut().retain_mut(|item| {
        let Some(show) = item.as_elem_mut().filter(|elem| elem.is("p:custShow")) else {
            return true;
        };
        let [id, name] = ["id", "name"].map(|name| show.attr(name).unwrap_or_default().to_owned());
        let Some(slides) = show.child_mut("p:sldLst") else {
            return true;
        };
        let before = slides.elements().count();
        slides.prune(&mut |slide| slide.attr("r:id").is_some_and(|id| gone.contains(id)));
        if before > 0 && slides.elements().next().is_none() {
            empty.insert(id, name);
            return false;
        }
        true
    });
    if list.elements().next().is_none() {
        root.remove("p:custShowLst");
    }
    empty
}

/// Which of `sections`, in the order the slides are in now, stay where they
/// are: as many as can so that the sections are one after another.
fn stay(sections: &[Option<usize>]) -> Vec<bool> {
    let mut stay = vec![false; sections.len()];
    // The end of the best run so far for each length, and what came before
    // each.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![None; sections.len()];
    for (at, section) in sections.iter().enumerate() {
        let Some(section) = section else { continue };
        let length = ends.partition_point(|end| sections[*end].is_some_and(|s| s <= *section));
        before[at] = length.checked_sub(1).map(|last| ends[last]);
        if length == ends.len() {
            ends.push(at);
        } else {
            ends[length] = at;
        }
    }
    let mut at = ends.last().copied();
    while let Some(here) = at {
        stay[here] = true;
        at = before[here];
    }
    stay
}

/// Puts the slides, by their ids in order, into the sections of the deck.
/// One that was moved or is new is in the section of the one before it.
fn sections(root: &mut Elem, order: &[u32]) {
    let list = root.child_mut("p:extLst").and_then(|list| {
        list.elements_mut()
            .find_map(|ext| ext.child_mut("p14:sectionLst"))
    });
    let Some(list) = list else { return };
    let mut was: HashMap<u32, usize> = HashMap::new();
    for (section, elem) in list.children_named("p14:section").enumerate() {
        for slide in elem
            .child("p14:sldIdLst")
            .into_iter()
            .flat_map(Elem::elements)
        {
            if let Some(id) = id_of(slide) {
                was.insert(id, section);
            }
        }
    }
    let known: Vec<Option<usize>> = order.iter().map(|id| was.get(id).copied()).collect();
    let stays = stay(&known);
    let first = known
        .iter()
        .zip(&stays)
        .find_map(|(section, stays)| section.filter(|_| *stays));
    let mut section = first.unwrap_or(0);
    let mut slides: HashMap<usize, Vec<u32>> = HashMap::new();
    for ((id, known), stays) in order.iter().zip(&known).zip(&stays) {
        if let Some(known) = known.filter(|_| *stays) {
            section = known;
        }
        slides.entry(section).or_default().push(*id);
    }
    let sections = list
        .elements_mut()
        .filter(|elem| elem.is("p14:section"))
        .enumerate();
    for (section, elem) in sections {
        let ids = slides.remove(&section).unwrap_or_default();
        let list = elem.child_or_insert("p14:sldIdLst", &["p14:sldIdLst", "p14:extLst"]);
        let same = list.elements().filter_map(id_of).eq(ids.iter().copied());
        if same {
            continue;
        }
        let scope = list.scope().clone();
        *list.items_mut() = ids
            .iter()
            .map(|id| {
                Elem::new(&scope, "p14:sldId")
                    .with("id", id.to_string())
                    .into()
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_ooxml::tree::Tree;

    fn sorted(from: &[&[u32]], order: &[u32]) -> Vec<Vec<u32>> {
        let mut xml = String::from(
            "<p:presentation xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:extLst><p:ext uri=\"x\"><p14:sectionLst xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\">",
        );
        for section in from {
            xml.push_str("<p14:section name=\"s\"><p14:sldIdLst>");
            for id in *section {
                xml.push_str(&format!("<p14:sldId id=\"{id}\"/>"));
            }
            xml.push_str("</p14:sldIdLst></p14:section>");
        }
        xml.push_str("</p14:sectionLst></p:ext></p:extLst></p:presentation>");
        let mut tree = Tree::parse(xml.as_bytes(), &[]).unwrap();
        sections(&mut tree.root, order);
        let list = tree
            .root
            .at(&["p:extLst", "p:ext", "p14:sectionLst"])
            .unwrap();
        list.elements()
            .map(|section| {
                let slides = section.child("p14:sldIdLst").unwrap();
                slides.elements().filter_map(id_of).collect()
            })
            .collect()
    }

    #[test]
    fn slides_are_in_the_section_they_are_moved_to() {
        let from: &[&[u32]] = &[&[1, 2], &[3, 4], &[], &[5]];
        assert_eq!(sorted(from, &[1, 2, 3, 4, 5]), from);
        assert_eq!(
            sorted(from, &[1, 9, 2, 3, 5]),
            [vec![1, 9, 2], vec![3], vec![], vec![5]]
        );
        // The last one to the front, the first to the end.
        assert_eq!(
            sorted(from, &[5, 1, 2, 3, 4]),
            [vec![5, 1, 2], vec![3, 4], vec![], vec![]]
        );
        assert_eq!(
            sorted(from, &[2, 3, 4, 5, 1]),
            [vec![2], vec![3, 4], vec![], vec![5, 1]]
        );
        assert_eq!(
            sorted(from, &[]),
            [vec![], vec![], vec![], Vec::<u32>::new()]
        );
    }
}
