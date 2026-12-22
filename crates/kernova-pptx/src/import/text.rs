//! Reading DrawingML text (`p:txBody`, `a:txBody`) into a [`TextBody`].

use super::theme::{ColorContext, Theme};
use super::{Kept, Warning, Warnings};
use crate::package::Relationships;
use crate::units::{is_true, parse_number, percentage};
use crate::vocab::REL_SUFFIX_HYPERLINK;
use crate::xml::Element;
use kernova_slides::{
    Alignment, Bullet, Color, MAX_FONT_SIZE, MAX_LEVEL, MAX_NUMBER_START, MIN_FONT_SIZE,
    NUMBER_SCHEMES, RunFormat, Spacing, TextBody, TextParagraph, TextRun, VerticalAlign,
    VerticalAnchor,
};

/// What reading text needs from the slide it is on.
pub(crate) struct TextContext<'a> {
    pub colors: ColorContext<'a>,
    pub theme: &'a Theme,
    /// The relationships of the part the text is in, for hyperlinks.
    pub rels: &'a Relationships,
}

impl TextContext<'_> {
    /// Reads a text body. `font_color` is the colour a shape's style gives
    /// its text, which runs without a colour of their own take.
    pub fn body(
        &self,
        element: &Element,
        font_color: Option<Color>,
        warnings: &mut Warnings,
    ) -> TextBody {
        let mut body = TextBody::default();
        if let Some(props) = element.child("a:bodyPr") {
            body.anchor = match props.attr("anchor") {
                Some("t") => Some(VerticalAnchor::Top),
                Some("ctr") => Some(VerticalAnchor::Middle),
                Some("b") => Some(VerticalAnchor::Bottom),
                _ => None,
            };
            body.wrap = props.attr("wrap") != Some("none");
            if props
                .attr("vert")
                .is_some_and(|vert| vert != "horz" && !vert.is_empty())
            {
                warnings.add(Warning::VerticalText);
            }
            if props
                .child("a:normAutofit")
                .and_then(|fit| fit.attr("fontScale"))
                .and_then(percentage)
                .is_some_and(|scale| scale < 0.999)
            {
                warnings.add(Warning::Autofit);
            }
            if props.attr("numCol").and_then(parse_number).unwrap_or(1.0) > 1.0 {
                warnings.add(Warning::Columns);
            }
        }
        body.paragraphs = element
            .children_named("a:p")
            .map(|p| self.paragraph(p, font_color, warnings))
            .collect();
        body.normalize();
        body
    }

    /// Reads a text body as plain text, paragraphs separated by line
    /// breaks: speaker notes.
    pub fn plain(&self, element: &Element) -> String {
        let mut warnings = Warnings::default();
        self.body(element, None, &mut warnings).plain_text()
    }

    pub fn paragraph(
        &self,
        element: &Element,
        font_color: Option<Color>,
        warnings: &mut Warnings,
    ) -> TextParagraph {
        let mut paragraph = TextParagraph::default();
        if let Some(props) = element.child("a:pPr") {
            paragraph.alignment = match props.attr("algn") {
                Some("l") => Some(Alignment::Left),
                Some("ctr") => Some(Alignment::Center),
                Some("r") => Some(Alignment::Right),
                Some("just" | "dist" | "justLow" | "thaiDist") => Some(Alignment::Justify),
                _ => None,
            };
            paragraph.level = props
                .attr("lvl")
                .and_then(parse_number)
                .map_or(0, |level| level.clamp(0.0, f64::from(MAX_LEVEL)) as u8);
            paragraph.line_spacing = props.child("a:lnSpc").and_then(spacing);
            paragraph.space_before = props.child("a:spcBef").and_then(spacing);
            paragraph.space_after = props.child("a:spcAft").and_then(spacing);
            paragraph.bullet = self.bullet(props);
        }
        let pieces = self.pieces(element, font_color, warnings);
        paragraph.runs = pieces.into_iter().map(|(_, run)| run).collect();
        paragraph.normalize();
        paragraph
    }

    /// The runs, fields and line breaks of a paragraph as they are, each
    /// with its place among the paragraph's elements.
    pub fn pieces(
        &self,
        element: &Element,
        font_color: Option<Color>,
        warnings: &mut Warnings,
    ) -> Vec<(usize, TextRun)> {
        let mut pieces = Vec::new();
        for (index, child) in element.elements().enumerate() {
            let (text, field) = match child.name.as_str() {
                "a:r" => (
                    child.child("a:t").map(Element::text).unwrap_or_default(),
                    None,
                ),
                "a:br" => ("\n".to_owned(), None),
                "a:fld" => {
                    let text = child.child("a:t").map(Element::text).unwrap_or_default();
                    let field = child
                        .attr("type")
                        .filter(|t| {
                            (1..=32).contains(&t.len())
                                && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                        .map(str::to_owned);
                    // A field with no type is only text.
                    (text, field)
                }
                _ => continue,
            };
            let mut format = child
                .child("a:rPr")
                .map(|props| self.run_format(props, warnings))
                .unwrap_or_default();
            if format.color.is_none() {
                format.color = font_color;
            }
            pieces.push((
                index,
                TextRun {
                    text,
                    format,
                    field,
                },
            ));
        }
        pieces
    }

    pub fn bullet(&self, props: &Element) -> Option<Bullet> {
        for child in props.elements() {
            match child.name.as_str() {
                "a:buNone" => return Some(Bullet::None),
                "a:buChar" => {
                    let char: String = child
                        .attr("char")
                        .unwrap_or("•")
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(4)
                        .collect();
                    if char.is_empty() {
                        return None;
                    }
                    let font = props
                        .child("a:buFont")
                        .and_then(|font| font.attr("typeface"))
                        .and_then(|face| self.theme.font(face));
                    return Some(Bullet::Char { char, font });
                }
                "a:buAutoNum" => {
                    let scheme = child
                        .attr("type")
                        .filter(|t| NUMBER_SCHEMES.contains(t))
                        .unwrap_or("arabicPeriod")
                        .to_owned();
                    let start = child
                        .attr("startAt")
                        .and_then(parse_number)
                        .map_or(1, |n| n.clamp(1.0, f64::from(MAX_NUMBER_START)) as u32);
                    return Some(Bullet::Numbered { scheme, start });
                }
                "a:buBlip" => return Some(Bullet::dot()),
                _ => {}
            }
        }
        None
    }

    pub fn run_format(&self, props: &Element, warnings: &mut Warnings) -> RunFormat {
        let flag = |name: &str| props.attr(name).map(is_true);
        let mut format = RunFormat {
            bold: flag("b"),
            italic: flag("i"),
            underline: props.attr("u").map(|u| u != "none"),
            strike: props.attr("strike").map(|s| s != "noStrike"),
            size: props
                .attr("sz")
                .and_then(parse_number)
                .map(|sz| ((sz / 100.0) as f32).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)),
            vertical_align: props.attr("baseline").and_then(percentage).map(|baseline| {
                match baseline {
                    b if b > 0.0 => VerticalAlign::Superscript,
                    b if b < 0.0 => VerticalAlign::Subscript,
                    _ => VerticalAlign::Baseline,
                }
            }),
            ..RunFormat::default()
        };
        for child in props.elements() {
            match child.name.as_str() {
                "a:solidFill" => format.color = self.colors.resolve_in(child),
                "a:gradFill" => {
                    format.color = first_gradient_color(&self.colors, child);
                    warnings.add(Warning::Fills);
                }
                "a:latin" => format.font = child.attr("typeface").and_then(|f| self.colors.font(f)),
                "a:ea" => {
                    format.font_east_asian =
                        child.attr("typeface").and_then(|f| self.colors.font(f));
                }
                "a:hlinkClick" => format.link = self.link(child, warnings),
                "a:highlight" => warnings.add(Warning::Highlight),
                _ => {}
            }
        }
        format
    }

    /// The external target of an `a:hlinkClick`. Jumps to other slides and
    /// other actions are dropped.
    fn link(&self, element: &Element, warnings: &mut Warnings) -> Option<String> {
        let id = element.attr("r:id").filter(|id| !id.is_empty())?;
        let rel = self.rels.by_id(id)?;
        if rel.external && rel.kind.ends_with(REL_SUFFIX_HYPERLINK) && !rel.target.trim().is_empty()
        {
            Some(crate::units::encode_uri(&rel.target))
        } else {
            warnings.keep(Kept::Links, 1);
            None
        }
    }
}

/// `a:spcPct` or `a:spcPts` inside a spacing element.
fn spacing(element: &Element) -> Option<Spacing> {
    if let Some(pct) = element.child("a:spcPct") {
        let lines = percentage(pct.attr("val")?)?;
        return Some(Spacing::Lines(lines.clamp(0.0, 132.0) as f32));
    }
    let points = parse_number(element.child("a:spcPts")?.attr("val")?)? / 100.0;
    Some(Spacing::Points(points.clamp(0.0, 1584.0) as f32))
}

/// The colour of a gradient's first stop, which stands in for the
/// gradient.
pub(crate) fn first_gradient_color(colors: &ColorContext<'_>, gradient: &Element) -> Option<Color> {
    gradient
        .child("a:gsLst")?
        .children_named("a:gs")
        .find_map(|stop| colors.resolve_in(stop))
}
