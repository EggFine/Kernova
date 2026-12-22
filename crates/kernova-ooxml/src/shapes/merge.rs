//! Changing how a shape of a file looks without losing what the file says
//! besides.
//!
//! What was read from the file and what is wanted now are both written as
//! Kernova writes them. Where these two differ, the file's own markup is
//! changed; all else in it stays.

use crate::tree::{Elem, Item};

/// Elements of which there is one at a time, in one place.
const EITHER: &[&[&str]] = &[
    &[
        "a:noFill",
        "a:solidFill",
        "a:gradFill",
        "a:blipFill",
        "a:pattFill",
        "a:grpFill",
    ],
    &["a:prstDash", "a:custDash"],
    &["a:round", "a:bevel", "a:miter"],
    &["a:lin", "a:path"],
    &["a:tile", "a:stretch"],
    &["a:effectLst", "a:effectDag"],
    COLORS,
];

const COLORS: &[&str] = &[
    "a:scrgbClr",
    "a:srgbClr",
    "a:hslClr",
    "a:sysClr",
    "a:schemeClr",
    "a:prstClr",
];

/// The children of an element in the order the schema wants them.
fn order_in(name: &str) -> &'static [&'static str] {
    match name {
        "a:ln" | "a:lnL" | "a:lnR" | "a:lnT" | "a:lnB" | "a:lnTlToBr" | "a:lnBlToTr" => &[
            "a:noFill",
            "a:solidFill",
            "a:gradFill",
            "a:pattFill",
            "a:prstDash",
            "a:custDash",
            "a:round",
            "a:bevel",
            "a:miter",
            "a:headEnd",
            "a:tailEnd",
            "a:extLst",
        ],
        "a:gradFill" => &["a:gsLst", "a:lin", "a:path", "a:tileRect"],
        "a:pattFill" => &["a:fgClr", "a:bgClr"],
        "a:blipFill" => &["a:blip", "a:srcRect", "a:tile", "a:stretch"],
        "a:effectLst" => &[
            "a:blur",
            "a:fillOverlay",
            "a:glow",
            "a:innerShdw",
            "a:outerShdw",
            "a:prstShdw",
            "a:reflection",
            "a:softEdge",
        ],
        // What is done to a picture is in no order, but for this.
        "a:blip" => &["a:alphaModFix", "a:extLst"],
        _ => &[],
    }
}

/// The names that stand in one place with this one, itself among them.
fn alternatives<'a>(name: &'a &'a str) -> &'a [&'a str] {
    EITHER
        .iter()
        .find(|names| names.contains(name))
        .map_or(std::slice::from_ref(name), |names| names)
}

/// Whether an element is changed as a whole: a colour, a list, and a picture
/// for another one, to which is not done what was done to the first.
fn is_whole(was: &Elem, now: &Elem) -> bool {
    COLORS.contains(&now.name())
        || matches!(now.name(), "a:gsLst" | "a:custDash")
        || (now.is("a:blip") && was.attr("r:embed") != now.attr("r:embed"))
}

/// Changes the element `file` where `now` differs from `was`. All three are
/// of one name, and hold their children in this `order`.
pub fn merge(file: &mut Elem, was: &Elem, now: &Elem, order: &[&str]) {
    let names = was.attrs().chain(now.attrs()).map(|(name, _)| name);
    for name in names {
        if was.attr(name) != now.attr(name) {
            file.put_attr(name, now.attr(name));
        }
    }
    for old in was.elements() {
        let name = old.name();
        let others = alternatives(&name);
        if !now.elements().any(|elem| others.contains(&elem.name())) {
            others.iter().for_each(|name| file.remove(name));
        }
    }
    for new in now.elements() {
        merge_child(file, was, new, order);
    }
}

/// Changes what `file` holds of the name of `now`, or stands in its place,
/// from what is in `was` to `now`.
fn merge_child(file: &mut Elem, was: &Elem, now: &Elem, order: &[&str]) {
    let name = now.name();
    let old = was.child(name);
    if old.is_some_and(|old| old.to_xml() == now.to_xml()) {
        return;
    }
    if let Some(old) = old.filter(|old| !is_whole(old, now))
        && let Some(own) = file.child_mut(name)
    {
        merge(own, old, now, order_in(name));
        return;
    }
    let others = alternatives(&name);
    let is_other = |item: &Item| matches!(item, Item::Elem(elem) if others.contains(&elem.name()));
    let place = file.items().iter().position(is_other);
    others.iter().for_each(|name| file.remove(name));
    let new = now.portable(file.scope());
    match place {
        Some(place) if place <= file.items().len() => file.items_mut().insert(place, new.into()),
        _ => file.insert_ordered(new, order),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Tree;

    const START: &str = "<x xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">";

    fn tree(markup: &str) -> Tree {
        Tree::parse(format!("{START}{markup}</x>").as_bytes(), &[]).unwrap()
    }

    fn merged(file: &str, was: &str, now: &str) -> String {
        let [mut file, was, now] = [file, was, now].map(tree);
        let first = |tree: &Tree| tree.root.elements().next().unwrap().clone();
        let own = file.root.elements_mut().next().unwrap();
        let order = order_in(first(&now).name());
        merge(own, &first(&was), &first(&now), order);
        let bytes = file.write();
        let inside = bytes.strip_prefix(START).unwrap();
        inside.strip_suffix("</x>").unwrap().to_owned()
    }

    #[test]
    fn only_what_differs_changes() {
        // The file says more of its line than Kernova does.
        let file = concat!(
            "<a:ln w=\"12700\" algn=\"in\"><a:solidFill><a:schemeClr val=\"accent1\">",
            "<a:hueOff val=\"1\"/></a:schemeClr></a:solidFill><a:extLst/></a:ln>"
        );
        let line = |width: &str, rest: &str| {
            format!(
                "<a:ln w=\"{width}\" cap=\"flat\"><a:solidFill><a:srgbClr val=\"010203\"/></a:solidFill>{rest}</a:ln>"
            )
        };
        assert_eq!(merged(file, &line("12700", ""), &line("12700", "")), file);
        assert_eq!(
            merged(file, &line("12700", ""), &line("25400", "")),
            file.replace("12700", "25400")
        );
        assert_eq!(
            merged(
                file,
                &line("12700", ""),
                &line("12700", "<a:prstDash val=\"dot\"/>")
            ),
            file.replace("<a:extLst/>", "<a:prstDash val=\"dot\"/><a:extLst/>")
        );
        let plain = "<a:ln w=\"12700\" cap=\"flat\"><a:noFill/></a:ln>";
        assert_eq!(
            merged(file, &line("12700", ""), plain),
            "<a:ln w=\"12700\" algn=\"in\"><a:noFill/><a:extLst/></a:ln>"
        );
    }

    #[test]
    fn lists_and_colours_change_as_a_whole() {
        let file = concat!(
            "<a:gradFill flip=\"x\"><a:gsLst><a:gs pos=\"0\"><a:prstClr val=\"red\"/></a:gs>",
            "<a:gs pos=\"100000\"><a:prstClr val=\"blue\"/></a:gs></a:gsLst>",
            "<a:lin ang=\"0\"/><a:tileRect r=\"-100000\"/></a:gradFill>"
        );
        let gradient = |first: &str, way: &str| {
            format!(
                "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"{first}\"/></a:gs></a:gsLst>{way}</a:gradFill>"
            )
        };
        let (across, round) = ("<a:lin ang=\"0\"/>", "<a:path path=\"circle\"/>");
        assert_eq!(
            merged(
                file,
                &gradient("FF0000", across),
                &gradient("FF0000", round)
            ),
            file.replace(across, round)
        );
        assert_eq!(
            merged(
                file,
                &gradient("FF0000", across),
                &gradient("00FF00", across)
            ),
            "<a:gradFill flip=\"x\"><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"00FF00\"/></a:gs></a:gsLst><a:lin ang=\"0\"/><a:tileRect r=\"-100000\"/></a:gradFill>"
        );
    }

    #[test]
    fn an_effect_keeps_what_is_not_known_of_it() {
        let file = concat!(
            "<a:effectLst><a:blur rad=\"5\"/><a:outerShdw blurRad=\"1\" dist=\"2\" sx=\"3\">",
            "<a:prstClr val=\"black\"/></a:outerShdw></a:effectLst>"
        );
        let shadow = |blur: &str| {
            format!(
                "<a:outerShdw blurRad=\"{blur}\" dist=\"2\"><a:srgbClr val=\"000000\"/></a:outerShdw>"
            )
        };
        let list = |inside: &str| format!("<a:effectLst>{inside}</a:effectLst>");
        assert_eq!(
            merged(file, &list(&shadow("1")), &list(&shadow("9"))),
            file.replace("blurRad=\"1\"", "blurRad=\"9\"")
        );
        assert_eq!(
            merged(file, &list(&shadow("1")), "<a:effectLst/>"),
            "<a:effectLst><a:blur rad=\"5\"/></a:effectLst>"
        );
        let glow = "<a:glow rad=\"7\"/>";
        assert_eq!(
            merged(
                file,
                &list(&shadow("1")),
                &list(&format!("{glow}{}", shadow("1")))
            ),
            file.replace("<a:outerShdw", &format!("{glow}<a:outerShdw"))
        );
    }
}
