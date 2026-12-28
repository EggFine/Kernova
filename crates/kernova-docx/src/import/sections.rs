//! Reading the settings of sections.

use super::props::on_off;
use super::{Warning, Warnings};
use crate::units::parse_length;
use crate::vocab::number_format;
use crate::xml::Element;
use kernova_document::{PageEdge, PageKind, PageSetup, Section, SectionStart, TextColumns};

/// What a `w:sectPr` says, but for the headers and footers it names.
pub(crate) fn section(element: &Element, warnings: &mut Warnings) -> Section {
    let value = |element: &Element| element.attr("w:val").map(|value| value.trim().to_owned());
    let numbers = element.child("w:pgNumType");
    if has_unknown_layout(element) {
        warnings.add(Warning::PageLayout);
    }
    let page = page_setup(element);
    let columns = element.child("w:cols").and_then(|cols| {
        if matches!(cols.attr("w:equalWidth"), Some("false" | "off" | "0")) {
            warnings.add(Warning::PageLayout);
            return None;
        }
        let count = cols.attr("w:num")?.trim().parse().unwrap_or(0);
        if count == 1 {
            return None;
        }
        let gap = cols
            .attr("w:space")
            .and_then(|v| parse_length(v, 20.0))
            .unwrap_or(36.0);
        let columns = TextColumns { count, gap };
        if columns.width(&page).is_none() {
            warnings.add(Warning::PageLayout);
            return None;
        }
        Some(columns)
    });
    Section {
        page,
        columns,
        start: match element.child("w:type").and_then(value).as_deref() {
            Some("continuous" | "nextColumn") => SectionStart::Continuous,
            Some("evenPage") => SectionStart::EvenPage,
            Some("oddPage") => SectionStart::OddPage,
            _ => SectionStart::NextPage,
        },
        first_page_number: numbers
            .and_then(|numbers| numbers.attr("w:start"))
            .and_then(|start| start.trim().parse().ok()),
        page_number_format: numbers
            .and_then(|numbers| numbers.attr("w:fmt"))
            .map(|format| number_format(format.trim()))
            .unwrap_or_default(),
        different_first_page: element.child("w:titlePg").and_then(on_off) == Some(true),
        ..Section::default()
    }
}

/// The headers and footers a `w:sectPr` names: where each shows, and the id
/// of the relationship to its part.
pub(crate) fn page_texts(
    element: &Element,
) -> impl Iterator<Item = (PageEdge, PageKind, &str)> + '_ {
    element.elements().filter_map(|reference| {
        let edge = match reference.name.as_str() {
            "w:headerReference" => PageEdge::Header,
            "w:footerReference" => PageEdge::Footer,
            _ => return None,
        };
        let kind = match reference.attr("w:type").map(str::trim) {
            Some("first") => PageKind::First,
            Some("even") => PageKind::Even,
            _ => PageKind::Usual,
        };
        Some((edge, kind, reference.attr("r:id")?.trim()))
    })
}

/// A thin, uniform single-line frame can be rendered without approximation.
pub(super) fn uniform_border(borders: &Element) -> Option<u32> {
    if borders.attr("w:offsetFrom").is_some_and(|s| s != "page")
        || borders.attr("w:display").is_some_and(|s| s != "allPages")
    {
        return None;
    }
    let color = borders.child("w:top")?.attr("w:color")?;
    for edge in ["w:top", "w:left", "w:bottom", "w:right"] {
        let line = borders.child(edge)?;
        if line.attr("w:val") != Some("single")
            || line.attr("w:color") != Some(color)
            || line.attr("w:space").is_some_and(|s| s != "18")
            || line.attr("w:sz").is_some_and(|s| s != "8")
        {
            return None;
        }
    }
    u32::from_str_radix(color, 16)
        .ok()
        .filter(|v| *v <= 0xffffff)
}

/// Whether the pages have more to them than Kernova shows.
fn has_unknown_layout(element: &Element) -> bool {
    let separator = element
        .child("w:cols")
        .is_some_and(|cols| matches!(cols.attr("w:sep"), Some("true" | "on" | "1")));
    let turned = element
        .child("w:textDirection")
        .and_then(|direction| direction.attr("w:val"))
        .is_some_and(|direction| !matches!(direction.trim(), "lrTb" | "tb"));
    let borders = element.child("w:pgBorders").is_some_and(|borders| {
        super::styles::borders_drawn(borders).unwrap_or(false) && uniform_border(borders).is_none()
    });
    separator || turned || borders || element.child("w:lnNumType").is_some()
}

/// Page size and margins from a `w:sectPr`; what it leaves out stays as in
/// the default A4 page.
fn page_setup(section: &Element) -> PageSetup {
    let mut page = PageSetup::default();
    let length = |element: &Element, name: &str| {
        element
            .attr(name)
            .and_then(|value| parse_length(value, 20.0))
    };
    if let Some(size) = section.child("w:pgSz") {
        if let Some(width) = length(size, "w:w").filter(|w| *w > 0.0) {
            page.width = width;
        }
        if let Some(height) = length(size, "w:h").filter(|h| *h > 0.0) {
            page.height = height;
        }
    }
    if let Some(margins) = section.child("w:pgMar") {
        let m = &mut page.margins;
        // Negative top and bottom margins only say that text may not move
        // the margin; their size is what counts.
        for (name, field) in [
            ("w:top", &mut m.top),
            ("w:right", &mut m.right),
            ("w:bottom", &mut m.bottom),
            ("w:left", &mut m.left),
            ("w:header", &mut m.header),
            ("w:footer", &mut m.footer),
        ] {
            if let Some(value) = length(margins, name) {
                *field = value.abs();
            }
        }
        if let Some(gutter) = length(margins, "w:gutter").filter(|g| *g > 0.0) {
            m.left += gutter;
        }
    }
    page
}
