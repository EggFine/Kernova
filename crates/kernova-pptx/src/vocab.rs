//! Names shared by import and export.

pub(crate) const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub(crate) const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const NS_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(crate) const NS_CONTENT_TYPES: &str =
    "http://schemas.openxmlformats.org/package/2006/content-types";
pub(crate) const NS_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
pub(crate) const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
pub(crate) const NS_DCTERMS: &str = "http://purl.org/dc/terms/";
pub(crate) const NS_XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
pub(crate) const NS_EXTENDED: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";

pub(crate) const REL_OFFICE_DOCUMENT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
pub(crate) const REL_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
pub(crate) const REL_EXTENDED: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
pub(crate) const REL_SLIDE_MASTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
pub(crate) const REL_SLIDE_LAYOUT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
pub(crate) const REL_SLIDE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
pub(crate) const REL_NOTES_MASTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster";
pub(crate) const REL_NOTES_SLIDE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide";
pub(crate) const REL_THEME: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
pub(crate) const REL_PRES_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
pub(crate) const REL_VIEW_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
pub(crate) const REL_TABLE_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";
pub(crate) const REL_IMAGE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
pub(crate) const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

pub(crate) const REL_VML: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing";

/// Relationship type suffixes the importer looks for, beyond the ones
/// `kernova_ooxml::package::rel_type` names. Transitional and Strict files
/// share them.
pub(crate) const REL_SUFFIX_HYPERLINK: &str = "/hyperlink";
pub(crate) const REL_SUFFIX_COMMENTS: &str = "/comments";

pub(crate) const CT_PRESENTATION: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
pub(crate) const CT_SLIDE_MASTER: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
pub(crate) const CT_SLIDE_LAYOUT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
pub(crate) const CT_SLIDE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
pub(crate) const CT_NOTES_MASTER: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml";
pub(crate) const CT_NOTES_SLIDE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
pub(crate) const CT_PRES_PROPS: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";
pub(crate) const CT_VIEW_PROPS: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml";
pub(crate) const CT_TABLE_STYLES: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";
pub(crate) const CT_THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
pub(crate) const CT_CORE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
pub(crate) const CT_EXTENDED: &str =
    "application/vnd.openxmlformats-officedocument.extended-properties+xml";
pub(crate) const CT_RELS: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// The `uri` of a table's `a:graphicData`.
pub(crate) const URI_TABLE: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";
/// The `uri` of a chart's.
pub(crate) const URI_CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// The `uri` of a chart of one of the newer kinds, such as a waterfall.
pub(crate) const URI_CHARTEX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
/// The `uri` of a SmartArt diagram's.
pub(crate) const URI_DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

use kernova_slides::{Dash, LineEnd, PlaceholderKind};

/// `p:ph`'s `type` for each placeholder kind; `None` for `obj`, the
/// default, which is left out.
pub(crate) fn placeholder_type(kind: PlaceholderKind) -> Option<&'static str> {
    use PlaceholderKind::*;
    Some(match kind {
        Title => "title",
        CenterTitle => "ctrTitle",
        Subtitle => "subTitle",
        Body => "body",
        Object => return None,
        Picture => "pic",
        Table => "tbl",
        Chart => "chart",
        Diagram => "dgm",
        Media => "media",
        ClipArt => "clipArt",
        Date => "dt",
        Footer => "ftr",
        SlideNumber => "sldNum",
        Header => "hdr",
        SlideImage => "sldImg",
    })
}

/// The placeholder kind of a `p:ph`'s `type`; unknown types are content.
pub(crate) fn placeholder_kind(value: Option<&str>) -> PlaceholderKind {
    use PlaceholderKind::*;
    match value.unwrap_or("obj") {
        "title" => Title,
        "ctrTitle" => CenterTitle,
        "subTitle" => Subtitle,
        "body" => Body,
        "pic" => Picture,
        "tbl" => Table,
        "chart" => Chart,
        "dgm" => Diagram,
        "media" => Media,
        "clipArt" => ClipArt,
        "dt" => Date,
        "ftr" => Footer,
        "sldNum" => SlideNumber,
        "hdr" => Header,
        "sldImg" => SlideImage,
        _ => Object,
    }
}

pub(crate) const DASHES: &[(Dash, &str)] = &[
    (Dash::Solid, "solid"),
    (Dash::Dot, "dot"),
    (Dash::Dash, "dash"),
    (Dash::LongDash, "lgDash"),
    (Dash::DashDot, "dashDot"),
    (Dash::LongDashDot, "lgDashDot"),
    (Dash::LongDashDotDot, "lgDashDotDot"),
    (Dash::SystemDash, "sysDash"),
    (Dash::SystemDot, "sysDot"),
    (Dash::SystemDashDot, "sysDashDot"),
    (Dash::SystemDashDotDot, "sysDashDotDot"),
];

pub(crate) const LINE_ENDS: &[(LineEnd, &str)] = &[
    (LineEnd::None, "none"),
    (LineEnd::Triangle, "triangle"),
    (LineEnd::Stealth, "stealth"),
    (LineEnd::Diamond, "diamond"),
    (LineEnd::Oval, "oval"),
    (LineEnd::Arrow, "arrow"),
];
