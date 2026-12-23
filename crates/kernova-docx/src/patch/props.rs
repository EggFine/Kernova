//! Changing what the file says of formatting: `w:rPr`, `w:pPr` and the
//! like.
//!
//! What was read and what is wanted are both written as Kernova writes
//! them, and only where these differ the file's own changes. So a length in
//! characters stays one until it is set anew, and what Kernova does not
//! know stays in any case.

use super::base::BaseParagraph;
use crate::export::comments::dates;
use crate::export::{ParagraphExtras, write_paragraph_props, write_run_props};
use crate::xml::Writer;
use kernova_document::{
    ListId, ListRef, Paragraph, ParagraphProps, RunProps, Stamp, StyleId, TextWas, TrackedEdit,
};
use kernova_ooxml::merge::Rules;
use kernova_ooxml::tree::{Elem, Item, Scope};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const WORD: Rules = Rules {
    order: order_in,
    // Both give text a background, and Kernova reads either.
    either: &[&["w:highlight", "w:shd"]],
    whole: |_, _| false,
    settings: |name| matches!(name, "w:rPr" | "w:pPr"),
    rivals,
};

/// The children of an element in the order the schema wants them.
pub(super) fn order_in(name: &str) -> &'static [&'static str] {
    match name {
        "w:rPr" => &[
            "w:ins",
            "w:del",
            "w:moveFrom",
            "w:moveTo",
            "w:rStyle",
            "w:rFonts",
            "w:b",
            "w:bCs",
            "w:i",
            "w:iCs",
            "w:caps",
            "w:smallCaps",
            "w:strike",
            "w:dstrike",
            "w:outline",
            "w:shadow",
            "w:emboss",
            "w:imprint",
            "w:noProof",
            "w:snapToGrid",
            "w:vanish",
            "w:webHidden",
            "w:color",
            "w:spacing",
            "w:w",
            "w:kern",
            "w:position",
            "w:sz",
            "w:szCs",
            "w:highlight",
            "w:u",
            "w:effect",
            "w:bdr",
            "w:shd",
            "w:fitText",
            "w:vertAlign",
            "w:rtl",
            "w:cs",
            "w:em",
            "w:lang",
            "w:eastAsianLayout",
            "w:specVanish",
            "w:oMath",
            "w14:glow",
            "w14:shadow",
            "w14:reflection",
            "w14:textOutline",
            "w14:textFill",
            "w14:scene3d",
            "w14:props3d",
            "w14:ligatures",
            "w14:numForm",
            "w14:numSpacing",
            "w14:stylisticSets",
            "w14:cntxtAlts",
            "w:rPrChange",
        ],
        "w:pPr" => &[
            "w:pStyle",
            "w:keepNext",
            "w:keepLines",
            "w:pageBreakBefore",
            "w:framePr",
            "w:widowControl",
            "w:numPr",
            "w:suppressLineNumbers",
            "w:pBdr",
            "w:shd",
            "w:tabs",
            "w:suppressAutoHyphens",
            "w:kinsoku",
            "w:wordWrap",
            "w:overflowPunct",
            "w:topLinePunct",
            "w:autoSpaceDE",
            "w:autoSpaceDN",
            "w:bidi",
            "w:adjustRightInd",
            "w:snapToGrid",
            "w:spacing",
            "w:ind",
            "w:contextualSpacing",
            "w:mirrorIndents",
            "w:suppressOverlap",
            "w:jc",
            "w:textDirection",
            "w:textAlignment",
            "w:textboxTightWrap",
            "w:outlineLvl",
            "w:divId",
            "w:cnfStyle",
            "w:rPr",
            "w:sectPr",
            "w:pPrChange",
        ],
        "w:numPr" => &["w:ilvl", "w:numId", "w:numberingChange", "w:ins"],
        "w:sectPr" => &[
            "w:headerReference",
            "w:footerReference",
            "w:footnotePr",
            "w:endnotePr",
            "w:type",
            "w:pgSz",
            "w:pgMar",
            "w:paperSrc",
            "w:pgBorders",
            "w:lnNumType",
            "w:pgNumType",
            "w:cols",
            "w:formProt",
            "w:vAlign",
            "w:noEndnote",
            "w:titlePg",
            "w:textDirection",
            "w:bidi",
            "w:rtlGutter",
            "w:docGrid",
            "w:printerSettings",
            "w:sectPrChange",
        ],
        "w:style" => &[
            "w:name",
            "w:aliases",
            "w:basedOn",
            "w:next",
            "w:link",
            "w:autoRedefine",
            "w:hidden",
            "w:uiPriority",
            "w:semiHidden",
            "w:unhideWhenUsed",
            "w:qFormat",
            "w:locked",
            "w:personal",
            "w:personalCompose",
            "w:personalReply",
            "w:rsid",
            "w:pPr",
            "w:rPr",
            "w:tblPr",
            "w:trPr",
            "w:tcPr",
            "w:tblStylePr",
        ],
        "w:tblPr" => &[
            "w:tblStyle",
            "w:tblpPr",
            "w:tblOverlap",
            "w:bidiVisual",
            "w:tblStyleRowBandSize",
            "w:tblStyleColBandSize",
            "w:tblW",
            "w:jc",
            "w:tblCellSpacing",
            "w:tblInd",
            "w:tblBorders",
            "w:shd",
            "w:tblLayout",
            "w:tblCellMar",
            "w:tblLook",
            "w:tblCaption",
            "w:tblDescription",
            "w:tblPrChange",
        ],
        "w:tcPr" => &[
            "w:cnfStyle",
            "w:tcW",
            "w:gridSpan",
            "w:hMerge",
            "w:vMerge",
            "w:tcBorders",
            "w:shd",
            "w:noWrap",
            "w:tcMar",
            "w:textDirection",
            "w:tcFitText",
            "w:vAlign",
            "w:hideMark",
            "w:headers",
            "w:cellIns",
            "w:cellDel",
            "w:cellMerge",
            "w:tcPrChange",
        ],
        _ => &[],
    }
}

/// The attributes that overrule one, or are overruled by it, in an element.
fn rivals(element: &str, attribute: &str) -> &'static [&'static str] {
    match (element, attribute) {
        ("w:rFonts", "w:ascii") => &["w:asciiTheme"],
        ("w:rFonts", "w:hAnsi") => &["w:hAnsiTheme"],
        ("w:rFonts", "w:eastAsia") => &["w:eastAsiaTheme"],
        ("w:rFonts", "w:asciiTheme") => &["w:ascii"],
        ("w:rFonts", "w:hAnsiTheme") => &["w:hAnsi"],
        ("w:rFonts", "w:eastAsiaTheme") => &["w:eastAsia"],
        ("w:color", "w:val") => &["w:themeColor", "w:themeTint", "w:themeShade"],
        ("w:shd", "w:fill") => &["w:themeFill", "w:themeFillTint", "w:themeFillShade"],
        ("w:spacing", "w:before") => &["w:beforeLines", "w:beforeAutospacing"],
        ("w:spacing", "w:after") => &["w:afterLines", "w:afterAutospacing"],
        ("w:ind", "w:left") => &["w:start", "w:leftChars", "w:startChars"],
        ("w:ind", "w:right") => &["w:end", "w:rightChars", "w:endChars"],
        ("w:ind", "w:firstLine" | "w:hanging") => &["w:firstLineChars", "w:hangingChars"],
        _ => &[],
    }
}

/// Markup Kernova wrote as an element that can go where `scope` holds.
pub(super) fn made(scope: &Arc<Scope>, name: &str, write: impl FnOnce(&mut Writer)) -> Elem {
    let mut w = Writer::fragment();
    write(&mut w);
    let items = kernova_ooxml::tree::fragment(&w.finish(), "", scope);
    let mut elem = items
        .into_iter()
        .find_map(|item| match item {
            Item::Elem(elem) if elem.is(name) => Some(elem),
            _ => None,
        })
        .unwrap_or_else(|| Elem::new(scope, name));
    if scope.strict() {
        elem.walk_mut(&mut as_strict);
    }
    elem
}

/// Puts an element of Kernova's as the strict kind of file wants it.
pub(super) fn as_strict(elem: &mut Elem) {
    let renamed: &[(&str, &str)] = match elem.name() {
        "w:ind" => &[("w:left", "w:start"), ("w:right", "w:end")],
        _ => &[],
    };
    for (from, to) in renamed {
        if let Some(value) = elem.attr(from).map(str::to_owned) {
            elem.remove_attr(from);
            elem.set_attr(to, value);
        }
    }
    if elem.is("w:jc") {
        match elem.attr("w:val") {
            Some("left") => elem.set_attr("w:val", "start"),
            Some("right") => elem.set_attr("w:val", "end"),
            _ => {}
        }
    }
}

/// The names that styles and lists have in the file as it is to be.
#[derive(Clone, Default)]
pub(super) struct FileIds {
    pub styles: HashMap<StyleId, String>,
    pub lists: HashMap<ListId, i64>,
    /// The lists of the file that have another number now.
    pub changed_lists: HashSet<ListId>,
    /// The styles that space their paragraphs otherwise now.
    pub respaced: HashSet<StyleId>,
}

impl FileIds {
    pub fn style(&self, id: &StyleId) -> String {
        let known = self.styles.get(id);
        known.map_or_else(|| id.as_str().to_owned(), Clone::clone)
    }

    /// Whether what a table said of a paragraph of the file no longer holds,
    /// since it has left that, or is of another style.
    pub fn is_unspaced(&self, was: &BaseParagraph<'_>, now: &Paragraph) -> bool {
        self.is_unspaced_as(was, now, &now.style)
    }

    /// The same, for where a paragraph is now in a style that it has or had.
    pub fn is_unspaced_as(
        &self,
        was: &BaseParagraph<'_>,
        now: &Paragraph,
        style: &StyleId,
    ) -> bool {
        let table = |paragraph: &Paragraph| paragraph.cell.map(|cell| cell.table);
        was.is_spaced_by_table()
            && (table(&was.paragraph) != table(now)
                || was.paragraph.style != *style
                || self.respaced.contains(style))
    }

    pub fn is_changed(&self, list: Option<ListRef>) -> bool {
        list.is_some_and(|list| self.changed_lists.contains(&list.list))
    }
}

/// How text looks, without what is said around it: its formatting, and what
/// that was before, if that is tracked.
pub(super) fn look(props: &RunProps) -> RunProps {
    let mut look = props.formatting();
    if let Some(was) = formatted(props) {
        let was = Box::new(was.clone());
        look.tracked.change(|tracked| tracked.was = Some(was));
    }
    look
}

/// How text was formatted before, unless that is how it is formatted.
pub(super) fn formatted(props: &RunProps) -> Option<&TextWas> {
    let was = props.formatted()?;
    (was.props != props.formatting()).then_some(was)
}

/// Says on an element who made a change, and when.
pub(super) fn sign(elem: &mut Elem, by: &Stamp) {
    let (clock, universal) = dates(by.at);
    elem.set_attr("w:author", by.author.name());
    elem.put_attr("w:date", clock.as_deref());
    elem.put_attr("w16du:dateUtc", universal.as_deref());
}

/// The number of a change that has none yet. See
/// [`finish_changes`](super::changes::finish_changes).
pub(super) const NO_NUMBER: &str = "new";

/// An element that says who made a change.
pub(super) fn change(scope: &Arc<Scope>, name: &str, by: &Stamp) -> Elem {
    let mut elem = Elem::new(scope, name).with("w:id", NO_NUMBER);
    sign(&mut elem, by);
    elem
}

/// Changes the child `name` of an element from what `was` says to what `now`
/// does, both written by Kernova.
fn merge(holder: &mut Elem, name: &str, was: &Elem, now: &Elem) {
    if was.to_xml() == now.to_xml() {
        return;
    }
    put_first(holder, name);
    if let Some(own) = holder.child_mut(name) {
        WORD.merge(own, was, now, order_in(name));
    }
    drop_empty(holder, name);
}

/// Sees to it that an element has a child that says how it is itself.
fn put_first(holder: &mut Elem, name: &str) {
    if holder.child(name).is_none() {
        let new = Elem::new(&holder.scope().clone(), name);
        holder.items_mut().insert(0, new.into());
    }
}

fn drop_empty(holder: &mut Elem, name: &str) {
    if (holder.child(name)).is_some_and(|own| own.items().is_empty() && own.attrs().count() == 0) {
        holder.remove(name);
    }
}

/// Changes the `w:rPr` in `holder` from what `was` says to what `now` does.
pub(super) fn restyle(holder: &mut Elem, was: &RunProps, now: &RunProps, ids: &FileIds) {
    let (was, now) = (look(was), look(now));
    if was == now {
        return;
    }
    const NAME: &str = "w:rPr";
    const CHANGE: &str = "w:rPrChange";
    let scope = holder.scope().clone();
    let written = |props: &RunProps| {
        let mut elem = made(&scope, NAME, |w| write_run_props(w, props, false, None));
        if let Some(style) = &props.style {
            let style = Elem::new(&scope, "w:rStyle").with("w:val", ids.style(style));
            elem.items_mut().insert(0, style.into());
        }
        elem
    };
    let (old, new) = (written(&was.formatting()), written(&now.formatting()));
    let (changed, changes) = (was.formatted(), now.formatted());
    let mut before = Before {
        scope: &scope,
        name: NAME,
        change: CHANGE,
        keeps: &[],
        own: holder.child(NAME).cloned(),
    };
    if let (Some(changed), None) = (changed, changes)
        && changed.props == now.formatting()
        && before.go_back(holder)
    {
        return;
    }
    merge(holder, NAME, &old, &new);
    if changed == changes {
        if changes.is_none() {
            before.forget(holder);
        }
        return;
    }
    let change = changes.map(|was| (&was.by, written(&was.props)));
    let known = changed.map_or(old, |was| written(&was.props));
    before.say(holder, change, &known);
}

/// How something was formatted before a tracked change, as the file says it:
/// in an element that holds all of the settings there were.
struct Before<'s> {
    scope: &'s Arc<Scope>,
    /// The element with the settings, and the one in it with those from
    /// before.
    name: &'static str,
    change: &'static str,
    /// What is in the first and is not a setting.
    keeps: &'static [&'static str],
    /// The settings as they were in the file.
    own: Option<Elem>,
}

impl Before<'_> {
    /// Makes the settings what they were before the change that the file
    /// has. Gives `false` if it has none.
    fn go_back(&mut self, holder: &mut Elem) -> bool {
        let Some(own) = &self.own else {
            return false;
        };
        let Some(was) = own.child(self.change).and_then(|was| was.child(self.name)) else {
            return false;
        };
        let mut back = was.clone();
        for name in self.keeps {
            if let Some(kept) = holder.child(self.name).and_then(|own| own.child(name)) {
                back.insert_ordered(kept.clone(), order_in(self.name));
            }
        }
        if let Some(own) = holder.child_mut(self.name) {
            *own = back;
        }
        drop_empty(holder, self.name);
        true
    }

    /// Leaves out a change that did nothing one could see, once the settings
    /// are others: it would seem to have made that difference.
    fn forget(&mut self, holder: &mut Elem) {
        if let Some(own) = holder.child_mut(self.name) {
            own.remove(self.change);
        }
        drop_empty(holder, self.name);
    }

    /// Says who made a change, and with which settings before; or that there
    /// was none. `known` are the settings that the file is known to give for
    /// before, or to have had.
    fn say(&mut self, holder: &mut Elem, change: Option<(&Stamp, Elem)>, known: &Elem) {
        let Some((by, was)) = change else {
            self.forget(holder);
            return;
        };
        let there = self.own.as_ref().and_then(|own| own.child(self.change));
        let is_new = there.is_none();
        let mut elem = match there {
            Some(there) => there.clone(),
            None => {
                // All the settings there were, also those that Kernova does
                // not know.
                let mut all = (self.own.take()).unwrap_or_else(|| Elem::new(self.scope, self.name));
                self.keeps.iter().for_each(|name| all.remove(name));
                Elem::new(self.scope, self.change)
                    .with("w:id", NO_NUMBER)
                    .holding(all)
            }
        };
        let is_signed = !is_new && {
            let mut same = elem.clone();
            sign(&mut same, by);
            same.attrs().eq(elem.attrs())
        };
        if !is_signed {
            sign(&mut elem, by);
        }
        if elem.child(self.name).is_none() {
            elem.items_mut()
                .push(Elem::new(self.scope, self.name).into());
        }
        if let Some(inner) = elem.child_mut(self.name) {
            WORD.merge(inner, known, &was, order_in(self.name));
        }
        put_first(holder, self.name);
        if let Some(own) = holder.child_mut(self.name) {
            own.put(elem, order_in(self.name));
        }
    }
}

/// What a paragraph says of itself.
#[derive(Clone, Copy)]
pub(super) struct Said<'p> {
    pub format: Format<'p>,
    /// Who put the mark that ends it in, and who took it out.
    pub mark: [Option<&'p TrackedEdit>; 2],
    /// Who formatted it anew, and how it was formatted before.
    pub before: Option<(&'p Stamp, Format<'p>)>,
}

/// The formatting of a paragraph as a file says it.
#[derive(Clone, Copy)]
pub(super) struct Format<'p> {
    pub style: &'p StyleId,
    pub props: &'p ParagraphProps,
    /// `w:numId` and level; a number of 0 takes a paragraph out of the list
    /// that its style puts it in.
    pub list: Option<(i64, u8)>,
}

/// Changes the `w:pPr` of a paragraph.
pub(super) fn respace(holder: &mut Elem, was: Said<'_>, now: Said<'_>, ids: &FileIds) {
    const NAME: &str = "w:pPr";
    const CHANGE: &str = "w:pPrChange";
    let scope = holder.scope().clone();
    let written = |said: Format<'_>| {
        made(&scope, NAME, |w| {
            let style = StyleId::new(ids.style(said.style));
            let is_plain = *said.style == StyleId::NORMAL;
            write_paragraph_props(
                w,
                said.props,
                ParagraphExtras {
                    style: (!is_plain).then_some(&style),
                    list: (said.list).map(|(list, level)| (list.max(0) as usize, level.min(8))),
                    ..ParagraphExtras::default()
                },
            )
        })
    };
    mark(holder, was.mark, now.mark);
    let (old, new) = (written(was.format), written(now.format));
    let of = |said: Said<'_>| {
        said.before
            .map(|(by, format)| (by.clone(), written(format)))
    };
    let (changed, changes) = (of(was), of(now));
    let mut before = Before {
        scope: &scope,
        name: NAME,
        change: CHANGE,
        keeps: &["w:rPr", "w:sectPr"],
        own: holder.child(NAME).cloned(),
    };
    if let (Some((_, changed)), None) = (&changed, &changes)
        && changed.to_xml() == new.to_xml()
        && before.go_back(holder)
    {
        return;
    }
    merge(holder, NAME, &old, &new);
    let is_same = match (&changed, &changes) {
        (Some((a, was)), Some((b, now))) => a == b && was.to_xml() == now.to_xml(),
        (None, None) => true,
        _ => false,
    };
    if !is_same {
        let known = changed.map_or(old, |(_, was)| was);
        let changes = changes.as_ref().map(|(by, was)| (by, was.clone()));
        before.say(holder, changes, &known);
    } else if changes.is_none() && old.to_xml() != new.to_xml() {
        before.forget(holder);
    }
}

/// Says of the mark that ends a paragraph who put it in and who took it out.
fn mark(holder: &mut Elem, was: [Option<&TrackedEdit>; 2], now: [Option<&TrackedEdit>; 2]) {
    let scope = holder.scope().clone();
    for (side, (was, now)) in SIDES.iter().zip(was.into_iter().zip(now)) {
        if was == now {
            continue;
        }
        if let Some(own) = holder
            .child_mut("w:pPr")
            .and_then(|own| own.child_mut("w:rPr"))
        {
            side.iter().for_each(|name| own.remove(name));
        }
        if let Some(edit) = now {
            put_first(holder, "w:pPr");
            let Some(own) = holder.child_mut("w:pPr") else {
                continue;
            };
            let own = own.child_or_insert("w:rPr", order_in("w:pPr"));
            own.insert_ordered(edit_elem(&scope, side, edit), order_in("w:rPr"));
        }
    }
    if let Some(own) = holder.child_mut("w:pPr") {
        drop_empty(own, "w:rPr");
    }
    drop_empty(holder, "w:pPr");
}

/// The elements for what was put in and what was taken out: as such, and if
/// it was moved.
pub(super) const SIDES: [[&str; 2]; 2] = [["w:ins", "w:moveTo"], ["w:del", "w:moveFrom"]];

/// The element that says of what is in it who put it in or took it out.
pub(super) fn edit_elem(scope: &Arc<Scope>, side: &[&str; 2], edit: &TrackedEdit) -> Elem {
    let elem = change(scope, side[usize::from(edit.moved.is_some())], &edit.by);
    match edit.moved {
        Some(id) => elem.with(MOVE, id.0.to_string()),
        None => elem,
    }
}

/// Which move an element that was just made is of. No attribute of a file has
/// this name.
pub(super) const MOVE: &str = "move";
