//! Sections: `w:sectPr`, and the headers and footers that each names.

use super::base::{BaseSection, BaseText, shown};
use super::props::{WORD, made, order_in};
use super::{NewText, Patch};
use crate::DocxError;
use crate::export::sections::write_section_settings;
use crate::export::settings_part;
use crate::units::parse_length;
use crate::vocab::{REL_FOOTER, REL_HEADER, REL_SETTINGS};
use kernova_document::{PageEdge, PageKind, Section, SectionId, Settings, StoryId};
use kernova_ooxml::tree::{Elem, Scope};
use std::sync::Arc;

impl Patch<'_, '_> {
    /// Whether the document has other sections than the file, or they are
    /// otherwise.
    pub(super) fn has_new_sections(&self) -> bool {
        let spans = self.now.section_spans();
        let body = self.base.texts.first();
        let ends = |id: SectionId| {
            let known = body.into_iter().flat_map(|body| &body.paragraphs);
            let mut known = known.filter(|p| p.paragraph.section.is_some());
            known
                .find(|p| p.paragraph.section == Some(id))
                .map(|p| p.id)
        };
        spans.len() != self.base.sections.len()
            || spans.iter().zip(&self.base.sections).any(|(span, was)| {
                let now = self.now.section(span.id);
                span.id != was.id
                    || !now.is_some_and(|now| is_same(was, now))
                    || (span.id != SectionId::LAST && self.now.section_end(span.id) != ends(was.id))
            })
    }

    /// Puts the settings of the sections into the paragraphs that end them.
    pub(super) fn sections(
        &mut self,
        text: &BaseText<'_>,
        new: &mut NewText<'_>,
    ) -> Result<(), DocxError> {
        let count = new.paragraphs.len();
        for n in 0..count {
            let now = new.paragraphs[n].1.section;
            let Some(woven) = &new.woven[n] else {
                continue;
            };
            let old = woven.was.map(|b| &text.paragraphs[b]);
            let was = old.and_then(|old| old.paragraph.section);
            let own = |id: SectionId| self.base.sections.iter().find(|known| known.id == id);
            let def = now.and_then(|id| Some((id, self.now.section(id)?)));
            let is_known = |(id, def): (SectionId, &Section)| {
                was == Some(id) && own(id).is_some_and(|own| is_same(own, def))
            };
            // The last section can stand in the last paragraph.
            let last = own(SectionId::LAST).filter(|last| last.is_inside);
            let is_last = last.is_some()
                && old.is_some_and(|old| {
                    text.paragraphs.last().is_some_and(|last| last.id == old.id)
                });
            if now.is_none() && was.is_none() && !is_last {
                continue;
            }
            if def.is_some_and(is_known) {
                continue;
            }
            if is_last && now.is_none() {
                let stays = n + 1 == count
                    && last
                        .zip(self.now.section(SectionId::LAST))
                        .is_some_and(|(last, now)| is_same(last, now));
                if stays {
                    continue;
                }
            }
            let elem = match def {
                Some((id, def)) => Some(self.section(text.scope(), id, def)?),
                None => None,
            };
            let Some(woven) = &mut new.woven[n] else {
                continue;
            };
            woven.is_same = false;
            let scope = woven.elem.scope().clone();
            if woven.elem.child("w:pPr").is_none() {
                let props = Elem::new(&scope, "w:pPr");
                woven.elem.items_mut().insert(0, props.into());
            }
            if let Some(props) = woven.elem.child_mut("w:pPr") {
                props.remove("w:sectPr");
                if let Some(elem) = elem {
                    props.insert_ordered(elem, order_in("w:pPr"));
                }
                if props.items().is_empty() {
                    woven.elem.remove("w:pPr");
                }
            }
        }
        Ok(())
    }

    /// Puts the settings of the last section at the end of the body.
    pub(super) fn last_section(&mut self, body: &mut Elem) -> Result<(), DocxError> {
        let own = self
            .base
            .sections
            .iter()
            .find(|known| known.id == SectionId::LAST);
        let Some(now) = self.now.section(SectionId::LAST) else {
            return Ok(());
        };
        let has_own = body.elements().any(|elem| elem.is("w:sectPr"));
        let paragraph = body.elements().rev().find(|elem| elem.is("w:p"));
        let is_inside = own.is_some_and(|own| own.is_inside)
            && paragraph.is_some_and(|last| last.at(&["w:pPr", "w:sectPr"]).is_some());
        if own.is_some_and(|own| is_same(own, now))
            && (has_own || is_inside || own.is_none_or(|own| own.elem.is_none()))
        {
            return Ok(());
        }
        let elem = self.section(&body.scope().clone(), SectionId::LAST, now)?;
        body.items_mut().retain(|item| !item.is("w:sectPr"));
        body.push(elem);
        Ok(())
    }

    /// The `w:sectPr` of a section.
    fn section(
        &mut self,
        scope: &Arc<Scope>,
        id: SectionId,
        now: &Section,
    ) -> Result<Elem, DocxError> {
        let sections = &self.base.sections;
        let spans = self.now.section_spans();
        // A new one was cut off the one after it.
        let like = sections.iter().find(|known| known.id == id).or_else(|| {
            let at = spans.iter().position(|span| span.id == id)?;
            let known = |id: SectionId| sections.iter().find(|known| known.id == id);
            let mut after = spans[at..].iter();
            let mut before = spans[..at].iter().rev();
            (after.find_map(|span| known(span.id))).or_else(|| before.find_map(|s| known(s.id)))
        });
        let mut elem = like
            .and_then(|like| like.elem.cloned())
            .unwrap_or_else(|| Elem::new(scope, "w:sectPr"));
        if like.is_none_or(|like| like.id != id) {
            elem.remove("w:sectPrChange");
        }
        let has_settings = elem
            .elements()
            .any(|elem| !elem.name().ends_with("Reference"));
        let was = like.filter(|_| has_settings).map(|like| &like.def);
        let gutter = (elem.at(&["w:pgMar"]))
            .and_then(|margins| margins.attr("w:gutter"))
            .and_then(|gutter| parse_length(gutter, 20.0))
            .filter(|gutter| *gutter > 0.0);
        // The gutter is part of the left margin here.
        let fits = gutter.is_some_and(|gutter| now.page.margins.left >= gutter);
        let written = |section: &Section| {
            let mut section = section.clone();
            if let Some(gutter) = gutter.filter(|_| fits) {
                section.page.margins.left = (section.page.margins.left - gutter).max(0.0);
            }
            made(scope, "w:sectPr", |w| {
                w.open("w:sectPr", &[]);
                write_section_settings(w, &section);
                w.close("w:sectPr");
            })
        };
        let new = written(now);
        let old = was.map_or_else(|| Elem::new(scope, "w:sectPr"), written);
        WORD.merge(&mut elem, &old, &new, order_in("w:sectPr"));
        if gutter.is_some()
            && !fits
            && let Some(margins) = elem.child_mut("w:pgMar")
        {
            margins.set_attr("w:gutter", "0");
        }

        let was: Vec<(PageEdge, PageKind, Option<StoryId>)> =
            like.map(|like| like.stories.clone()).unwrap_or_default();
        for edge in [PageEdge::Header, PageEdge::Footer] {
            for kind in [PageKind::Even, PageKind::Usual, PageKind::First] {
                let story = now.stories(edge).get(kind);
                let old = was.iter().find(|(e, k, _)| (*e, *k) == (edge, kind));
                if old.map(|(_, _, story)| *story) == story.map(Some) {
                    continue;
                }
                self.name_text(&mut elem, edge, kind, story)?;
            }
        }
        Ok(elem)
    }

    /// Names a header or a footer in a `w:sectPr`, or takes its name out.
    fn name_text(
        &mut self,
        elem: &mut Elem,
        edge: PageEdge,
        kind: PageKind,
        story: Option<StoryId>,
    ) -> Result<(), DocxError> {
        let (name, rel) = match edge {
            PageEdge::Header => ("w:headerReference", REL_HEADER),
            PageEdge::Footer => ("w:footerReference", REL_FOOTER),
        };
        let which = match kind {
            PageKind::Even => "even",
            PageKind::Usual => "default",
            PageKind::First => "first",
        };
        elem.items_mut().retain(|item| {
            let own = item.as_elem().filter(|elem| elem.is(name));
            own.is_none_or(|own| {
                let own = own.attr("w:type").map(str::trim);
                let own = own.filter(|own| matches!(*own, "even" | "first"));
                own.unwrap_or("default") != which
            })
        });
        let known = |story: StoryId| {
            let mut texts = self.base.texts.iter();
            let own = texts.find(|text| text.story == Some(story));
            let own = own.map(|own| own.part.to_owned());
            own.or_else(|| self.texts.get(&story).cloned())
        };
        if let Some(part) = story.and_then(known) {
            let main = &self.base.read.main;
            let rel = self.shared.kind(rel);
            let id = self.shared.editor.relate(main, &rel, &part, false)?;
            let scope = elem.scope().clone();
            let own = Elem::new(&scope, name)
                .with("w:type", which)
                .with("r:id", id);
            elem.insert_ordered(own, order_in("w:sectPr"));
        }
        Ok(())
    }

    /// Says what holds for all of the document.
    pub(super) fn settings(&mut self, was: &Settings, now: &Settings) -> Result<(), DocxError> {
        let main = self.base.read.main.clone();
        let editor = &mut self.shared.editor;
        let known = (editor.related(&main, "/settings")?).filter(|part| editor.has_part(part));
        let tree = match &known {
            Some(part) => editor.tree(part, &[]).ok().flatten(),
            None => None,
        };
        let Some((part, mut tree)) = known.zip(tree) else {
            let bytes = settings_part(self.now).into_bytes();
            let part = editor.add(
                "word/settings.xml",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
                bytes,
            )?;
            let kind = self.shared.kind(REL_SETTINGS);
            self.shared.editor.relate(&main, &kind, &part, false)?;
            return Ok(());
        };
        let unnamed = |settings: &Settings| settings.remove_personal_information;
        let changes = [
            ("w:removePersonalInformation", [was, now].map(unnamed)),
            // Without people there is no saying when they did something.
            ("w:removeDateAndTime", [was, now].map(unnamed)),
            (
                "w:trackRevisions",
                [was, now].map(|settings| settings.track_changes),
            ),
            (
                "w:evenAndOddHeaders",
                [was, now].map(|settings| settings.different_even_pages),
            ),
        ];
        let root = &mut tree.root;
        for (name, [was, now]) in changes {
            if was == now {
                continue;
            }
            root.remove(name);
            if !now {
                continue;
            }
            // Behind all that the schema wants before it.
            let first = SETTINGS.iter().position(|known| *known == name);
            let before = &SETTINGS[..first.unwrap_or(SETTINGS.len())];
            let place = root.items().iter().rposition(|item| {
                item.as_elem()
                    .is_some_and(|elem| before.contains(&elem.name()))
            });
            let elem = Elem::new(&root.scope().clone(), name);
            let place = place.map_or(0, |place| place + 1);
            root.items_mut().insert(place, elem.into());
        }
        self.shared.editor.put_tree(&part, &tree)?;
        Ok(())
    }
}

/// The settings in the order the schema wants them, up to the last that
/// Kernova knows.
const SETTINGS: [&str; 48] = [
    "w:writeProtection",
    "w:view",
    "w:zoom",
    "w:removePersonalInformation",
    "w:removeDateAndTime",
    "w:doNotDisplayPageBoundaries",
    "w:displayBackgroundShape",
    "w:printPostScriptOverText",
    "w:printFractionalCharacterWidth",
    "w:printFormsData",
    "w:embedTrueTypeFonts",
    "w:embedSystemFonts",
    "w:saveSubsetFonts",
    "w:saveFormsData",
    "w:mirrorMargins",
    "w:alignBordersAndEdges",
    "w:bordersDoNotSurroundHeader",
    "w:bordersDoNotSurroundFooter",
    "w:gutterAtTop",
    "w:hideSpellingErrors",
    "w:hideGrammaticalErrors",
    "w:activeWritingStyle",
    "w:proofState",
    "w:formsDesign",
    "w:attachedTemplate",
    "w:linkStyles",
    "w:stylePaneFormatFilter",
    "w:stylePaneSortMethod",
    "w:documentType",
    "w:mailMerge",
    "w:revisionView",
    "w:trackRevisions",
    "w:doNotTrackMoves",
    "w:doNotTrackFormatting",
    "w:documentProtection",
    "w:autoFormatOverride",
    "w:styleLockTheme",
    "w:styleLockQFSet",
    "w:defaultTabStop",
    "w:autoHyphenation",
    "w:consecutiveHyphenLimit",
    "w:hyphenationZone",
    "w:doNotHyphenateCaps",
    "w:showEnvelope",
    "w:summaryLength",
    "w:clickAndTypeStyle",
    "w:defaultTableStyle",
    "w:evenAndOddHeaders",
];

/// Whether a section is as the file has it.
fn is_same(was: &BaseSection<'_>, now: &Section) -> bool {
    let mut settings = now.clone();
    settings.headers = Default::default();
    settings.footers = Default::default();
    let stories: Vec<_> = (shown(now))
        .map(|(edge, kind, story)| (edge, kind, Some(story)))
        .collect();
    was.def == settings && was.stories == stories
}

// Page decoration is document-wide. Apply it after normal section and
// header edits, so a new mark cannot overwrite a header edited at the same time.
impl Patch<'_, '_> {
    pub(super) fn paper_design(&mut self) -> Result<(), DocxError> {
        use crate::export::sections::{write_border, write_watermark};
        use kernova_ooxml::tree::Tree;
        let old = self.base.read.document.settings().paper;
        let paper = self.now.settings().paper;
        if old == paper {
            return Ok(());
        }
        let kind = self.shared.kind(REL_HEADER);
        let editor = &mut self.shared.editor;
        let main = &self.shared.main;
        let Some(mut tree) = editor.tree(main, &[])? else {
            return Ok(());
        };
        if old.background != paper.background {
            tree.root.remove("w:background");
            if let Some(color) = paper.background {
                let mut bg = Elem::new(tree.root.scope(), "w:background");
                bg.set_attr("w:color", format!("{:06X}", color & 0xffffff));
                tree.root.items_mut().insert(0, bg.into());
            }
        }
        let Some(body) = tree.root.child_mut("w:body") else {
            return Ok(());
        };
        if body.child("w:sectPr").is_none()
            && !body
                .elements()
                .next_back()
                .is_some_and(|e| e.at(&["w:pPr", "w:sectPr"]).is_some())
        {
            body.push(Elem::new(body.scope(), "w:sectPr"));
        }
        let mut sections: Vec<_> = body
            .elements_mut()
            .filter_map(|node| {
                if node.is("w:sectPr") {
                    Some(node)
                } else if node.is("w:p") {
                    node.at_mut(&["w:pPr", "w:sectPr"])
                } else {
                    None
                }
            })
            .collect();
        if old.border != paper.border {
            for sect in &mut sections {
                sect.remove("w:pgBorders");
                if let Some(color) = paper.border {
                    let elem = made(sect.scope(), "w:pgBorders", |w| write_border(w, color));
                    sect.insert_ordered(elem, order_in("w:sectPr"));
                }
            }
        }
        if old.watermark != paper.watermark {
            let mut empty = std::collections::HashSet::new();
            for rel in editor
                .relationships(main)?
                .into_iter()
                .filter(|rel| !rel.external && rel.kind.ends_with("/header"))
            {
                let Some(mut header) = editor.tree(&rel.target, &[])? else {
                    continue;
                };
                let root = &mut header.root;
                if !root.is("w:hdr") {
                    continue;
                }
                let was = root.elements().next().is_some_and(|p| {
                    p.is("w:p")
                        && p.elements().count() == 1
                        && p.child("w:r").is_some_and(|r| r.elements().count() == 1)
                        && p.at(&["w:r", "w:pict", "v:shape"])
                            .is_some_and(|s| s.attr("id") == Some("KernovaWatermark"))
                });
                if was && let Some(i) = root.items().iter().position(|item| item.is("w:p")) {
                    root.items_mut().remove(i);
                }
                if let Some(mark) = paper.watermark {
                    let p = made(root.scope(), "w:p", |w| write_watermark(w, mark));
                    root.items_mut().insert(0, p.into());
                } else if was && root.elements().next().is_none() {
                    empty.insert(rel.id);
                    continue;
                } else if !was {
                    continue;
                }
                editor.put_tree(&rel.target, &header)?;
            }
            if !empty.is_empty() {
                for sect in &mut sections {
                    sect.items_mut().retain(|item| {
                        !item.as_elem().is_some_and(|e| {
                            e.is("w:headerReference")
                                && e.attr("r:id").is_some_and(|id| empty.contains(id))
                        })
                    });
                }
                editor.unrelate(main, |r| empty.contains(&r.id))?;
            }
            // Missing headers inherit from the preceding section. A single
            // fallback on the first one keeps that inheritance intact.
            if let Some(mark) = paper.watermark
                && let Some(sect) = sections.first_mut()
                && !sect
                    .children_named("w:headerReference")
                    .any(|e| e.attr("w:type").unwrap_or("default") == "default")
            {
                let scope = if self.shared.strict {
                    sect.scope().clone()
                } else {
                    Scope::of(&["w", "r"])
                };
                let mut root = Elem::new(&scope, "w:hdr");
                root.push(made(&scope, "w:p", |w| write_watermark(w, mark)));
                let content =
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";
                let path = editor.add(
                    "word/header1.xml",
                    content,
                    Tree::new(root).write().into_bytes(),
                )?;
                let id = editor.relate(main, &kind, &path, false)?;
                let mut reference = Elem::new(sect.scope(), "w:headerReference");
                reference.set_attr("w:type", "default");
                reference.set_attr("r:id", id);
                sect.insert_ordered(reference, order_in("w:sectPr"));
            }
        }
        editor.put_tree(main, &tree)?;
        Ok(())
    }
}
