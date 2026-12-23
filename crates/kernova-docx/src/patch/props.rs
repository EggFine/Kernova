//! Changing what the file says of formatting: `w:rPr`, `w:pPr` and the
//! like.
//!
//! What was read and what is wanted are both written as Kernova writes
//! them, and only where these differ the file's own changes. So a length in
//! characters stays one until it is set anew, and what Kernova does not
//! know stays in any case.

use super::base::BaseParagraph;
use crate::export::{ParagraphExtras, write_paragraph_props, write_run_props};
use crate::xml::Writer;
use kernova_document::{ListId, ListRef, Paragraph, ParagraphProps, RunProps, StyleId};
use kernova_ooxml::merge::Rules;
use kernova_ooxml::tree::{Elem, Item, Scope};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const WORD: Rules = Rules {
    order: order_in,
    // Both give text a background, and Kernova reads either.
    either: &[&["w:highlight", "w:shd"]],
    whole: |_, _| false,
    rivals,
};

/// The children of an element in the order the schema wants them.
pub(super) fn order_in(name: &str) -> &'static [&'static str] {
    match name {
        "w:rPr" => &[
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
        let table = |paragraph: &Paragraph| paragraph.cell.map(|cell| cell.table);
        was.is_spaced_by_table()
            && (table(&was.paragraph) != table(now)
                || was.paragraph.style != now.style
                || self.respaced.contains(&now.style))
    }

    pub fn is_changed(&self, list: Option<ListRef>) -> bool {
        list.is_some_and(|list| self.changed_lists.contains(&list.list))
    }
}

/// The formatting of text alone, without what is said around the text.
pub(super) fn look(props: &RunProps) -> RunProps {
    let mut look = props.clone().without_object();
    look.link = None;
    look.comments = Default::default();
    look
}

/// Changes the `w:rPr` in `holder` from what `was` says to what `now` does.
pub(super) fn restyle(holder: &mut Elem, was: &RunProps, now: &RunProps, ids: &FileIds) {
    let (was, now) = (look(was), look(now));
    if was == now {
        return;
    }
    let scope = holder.scope().clone();
    let written = |props: &RunProps| {
        let mut elem = made(&scope, "w:rPr", |w| write_run_props(w, props, false));
        if let Some(style) = &props.style {
            let style = Elem::new(&scope, "w:rStyle").with("w:val", ids.style(style));
            elem.items_mut().insert(0, style.into());
        }
        elem
    };
    let (was, now) = (written(&was), written(&now));
    if holder.child("w:rPr").is_none() {
        if now.items().is_empty() {
            return;
        }
        holder
            .items_mut()
            .insert(0, Elem::new(&scope, "w:rPr").into());
    }
    if let Some(own) = holder.child_mut("w:rPr") {
        WORD.merge(own, &was, &now, order_in("w:rPr"));
        if own.items().is_empty() {
            holder.remove("w:rPr");
        }
    }
}

/// What a paragraph says of itself.
#[derive(Clone, Copy)]
pub(super) struct Said<'p> {
    pub style: &'p StyleId,
    pub props: &'p ParagraphProps,
    /// `w:numId` and level; a number of 0 takes a paragraph out of the list
    /// that its style puts it in.
    pub list: Option<(i64, u8)>,
}

/// Changes the `w:pPr` of a paragraph.
pub(super) fn respace(holder: &mut Elem, was: Said<'_>, now: Said<'_>, ids: &FileIds) {
    let scope = holder.scope().clone();
    let written = |said: Said<'_>| {
        made(&scope, "w:pPr", |w| {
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
    let (was, now) = (written(was), written(now));
    if was.to_xml() == now.to_xml() {
        return;
    }
    if holder.child("w:pPr").is_none() {
        holder
            .items_mut()
            .insert(0, Elem::new(&scope, "w:pPr").into());
    }
    if let Some(own) = holder.child_mut("w:pPr") {
        WORD.merge(own, &was, &now, order_in("w:pPr"));
        if own.items().is_empty() {
            holder.remove("w:pPr");
        }
    }
}
