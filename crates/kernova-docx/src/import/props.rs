//! Reading `w:pPr` and `w:rPr`.

use crate::theme::{FILL_COLOR, TEXT_COLOR, Themed};
use crate::units::{parse_length, parse_number};
use crate::vocab::HIGHLIGHT_COLORS;
use crate::xml::Element;
use kernova_document::{Alignment, Color, LineSpacing, ParagraphProps, RunProps, VerticalAlign};

/// Spacing Word calls "auto", used for HTML-style paragraph spacing.
const AUTO_SPACING: f32 = 14.0;

/// The value of an on/off property such as `<w:b/>` or `<w:b w:val="0"/>`.
pub(crate) fn on_off(element: &Element) -> Option<bool> {
    let Some(value) = element.attr("w:val") else {
        return Some(true);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "true" | "1" | "on" => Some(true),
        "false" | "0" | "off" => Some(false),
        _ => None,
    }
}

/// A `w:numPr`: list membership, either half of which may be missing and
/// then comes from the paragraph style.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NumPr {
    pub num_id: Option<i64>,
    pub level: Option<u8>,
}

impl NumPr {
    fn parse(element: &Element) -> Self {
        let value = |name: &str| {
            element
                .child(name)?
                .attr("w:val")?
                .trim()
                .parse::<i64>()
                .ok()
        };
        NumPr {
            num_id: value("w:numId"),
            level: value("w:ilvl").map(|level| level.clamp(0, 8) as u8),
        }
    }
}

/// Paragraph properties as written, before the lengths given in characters
/// or lines can be turned into points.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RawParagraph {
    pub props: ParagraphProps,
    pub style: Option<String>,
    pub num: Option<NumPr>,
    pub outline_level: Option<u8>,
    /// Indents in characters (negative first line for hanging).
    pub left_chars: Option<f32>,
    pub right_chars: Option<f32>,
    pub first_line_chars: Option<f32>,
    /// Spacing in lines, which supersedes a length in points.
    pub before_lines: Option<f32>,
    pub after_lines: Option<f32>,
}

impl RawParagraph {
    pub fn parse(ppr: &Element) -> Self {
        let mut raw = RawParagraph::default();
        for child in ppr.elements() {
            match child.name.as_str() {
                "w:pStyle" => raw.style = child.attr("w:val").map(|id| id.trim().to_owned()),
                "w:keepNext" => raw.props.keep_with_next = on_off(child),
                "w:keepLines" => raw.props.keep_lines = on_off(child),
                "w:widowControl" => raw.props.widow_control = on_off(child),
                "w:pageBreakBefore" => raw.props.page_break_before = on_off(child),
                "w:numPr" => raw.num = Some(NumPr::parse(child)),
                "w:spacing" => raw.spacing(child),
                "w:ind" => raw.indent(child),
                "w:jc" => raw.props.alignment = child.attr("w:val").and_then(alignment),
                "w:outlineLvl" => {
                    raw.outline_level = child
                        .attr("w:val")
                        .and_then(|level| level.trim().parse::<u8>().ok())
                        .filter(|level| *level < 9);
                }
                _ => {}
            }
        }
        raw
    }

    fn spacing(&mut self, spacing: &Element) {
        let twips = |name: &str| spacing.attr(name).and_then(|v| parse_length(v, 20.0));
        let lines = |name: &str| spacing.attr(name).and_then(parse_number);
        let auto = |name: &str| attr_on(spacing, name);
        self.props.space_before = if auto("w:beforeAutospacing") {
            Some(AUTO_SPACING)
        } else {
            twips("w:before").map(|v| v.max(0.0))
        };
        self.props.space_after = if auto("w:afterAutospacing") {
            Some(AUTO_SPACING)
        } else {
            twips("w:after").map(|v| v.max(0.0))
        };
        // Spacing in lines supersedes the length in points, and automatic
        // spacing both. Word writes 0 lines beside a length to say "not in
        // lines", as with indents in characters.
        let in_lines = |lines: Option<f32>, auto: bool, points: Option<f32>| {
            lines.filter(|lines| !auto && (*lines != 0.0 || points.is_none()))
        };
        self.before_lines = in_lines(
            lines("w:beforeLines"),
            auto("w:beforeAutospacing"),
            self.props.space_before,
        );
        self.after_lines = in_lines(
            lines("w:afterLines"),
            auto("w:afterAutospacing"),
            self.props.space_after,
        );
        if self.before_lines.is_some() {
            self.props.space_before = None;
        }
        if self.after_lines.is_some() {
            self.props.space_after = None;
        }
        if let Some(line) = spacing.attr("w:line") {
            let rule = spacing.attr("w:lineRule").unwrap_or("auto");
            self.props.line_spacing = match rule.trim() {
                "exact" => parse_length(line, 20.0).map(|v| LineSpacing::Exact(v.abs())),
                "atLeast" => parse_length(line, 20.0).map(|v| LineSpacing::AtLeast(v.abs())),
                _ => {
                    let multiple = match line.trim().strip_suffix('%') {
                        Some(percent) => parse_number(percent).map(|v| v / 100.0),
                        None => parse_number(line).map(|v| v / 240.0),
                    };
                    multiple.filter(|m| *m > 0.0).map(LineSpacing::Multiple)
                }
            };
        }
    }

    fn indent(&mut self, ind: &Element) {
        let twips = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| ind.attr(name).and_then(|v| parse_length(v, 20.0)))
        };
        // Hundredths of a character. Word writes 0 to say "not in
        // characters", alongside the length it means.
        let chars = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| ind.attr(name).and_then(parse_number))
                .filter(|v| *v != 0.0)
                .map(|v| v / 100.0)
        };
        if let Some(left) = twips(&["w:left", "w:start"]) {
            self.props.indent_left = Some(left);
        }
        if let Some(right) = twips(&["w:right", "w:end"]) {
            self.props.indent_right = Some(right);
        }
        self.left_chars = chars(&["w:leftChars", "w:startChars"]);
        self.right_chars = chars(&["w:rightChars", "w:endChars"]);
        // A hanging indent wins over a first-line one.
        if let Some(hanging) = twips(&["w:hanging"]) {
            // `+ 0.0` turns the -0.0 of a zero hanging indent into 0.0.
            self.props.first_line_indent = Some(-hanging.abs() + 0.0);
        } else if let Some(first) = twips(&["w:firstLine"]) {
            self.props.first_line_indent = Some(first);
        }
        self.first_line_chars = chars(&["w:hangingChars"])
            .map(|v| -v.abs() + 0.0)
            .or_else(|| chars(&["w:firstLineChars"]));
    }

    /// The properties in points. `font_size` (in points) is the width of
    /// one character and `line_pitch` the height of one line.
    pub fn resolve(&self, font_size: f32, line_pitch: f32) -> ParagraphProps {
        let mut props = self.props.clone();
        if let Some(chars) = self.left_chars {
            props.indent_left = Some(chars * font_size);
        }
        if let Some(chars) = self.right_chars {
            props.indent_right = Some(chars * font_size);
        }
        if let Some(chars) = self.first_line_chars {
            props.first_line_indent = Some(chars * font_size);
        }
        if let Some(lines) = self.before_lines {
            props.space_before = Some(lines.max(0.0) / 100.0 * line_pitch);
        }
        if let Some(lines) = self.after_lines {
            props.space_after = Some(lines.max(0.0) / 100.0 * line_pitch);
        }
        props
    }

    /// Whether it sets any length in characters or lines.
    pub fn has_relative_lengths(&self) -> bool {
        self.left_chars.is_some()
            || self.right_chars.is_some()
            || self.first_line_chars.is_some()
            || self.before_lines.is_some()
            || self.after_lines.is_some()
    }

    /// Takes from `base` the lengths in characters and lines that it gives
    /// where this one gives no length at all, as a style takes them from
    /// the document defaults.
    pub fn inherit_relative(&mut self, base: &RawParagraph) {
        let props = &self.props;
        if self.left_chars.is_none() && props.indent_left.is_none() {
            self.left_chars = base.left_chars;
        }
        if self.right_chars.is_none() && props.indent_right.is_none() {
            self.right_chars = base.right_chars;
        }
        if self.first_line_chars.is_none() && props.first_line_indent.is_none() {
            self.first_line_chars = base.first_line_chars;
        }
        if self.before_lines.is_none() && props.space_before.is_none() {
            self.before_lines = base.before_lines;
        }
        if self.after_lines.is_none() && props.space_after.is_none() {
            self.after_lines = base.after_lines;
        }
    }
}

/// Whether an on/off attribute is set to on.
fn attr_on(element: &Element, attr: &str) -> bool {
    element.attr(attr).is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on"
        )
    })
}

fn alignment(value: &str) -> Option<Alignment> {
    Some(match value.trim() {
        "left" | "start" => Alignment::Left,
        "center" => Alignment::Center,
        "right" | "end" => Alignment::Right,
        "both" | "distribute" | "thaiDistribute" | "highKashida" | "mediumKashida"
        | "lowKashida" | "justify" => Alignment::Justify,
        _ => return None,
    })
}

/// Run properties as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RawRun {
    /// Character formatting; `style` and `link` are left unset.
    pub props: RunProps,
    /// The `w:rStyle` id as written.
    pub style: Option<String>,
    pub hidden: bool,
}

impl RawRun {
    /// Reads a `w:rPr` of a file with this theme.
    pub fn parse(rpr: &Element, theme: &Themed) -> Self {
        let mut raw = RawRun::default();
        let mut highlight = None;
        let mut shading = None;
        for child in rpr.elements() {
            let props = &mut raw.props;
            match child.name.as_str() {
                "w:rStyle" => raw.style = child.attr("w:val").map(|id| id.trim().to_owned()),
                "w:rFonts" => {
                    // A theme font supersedes the typeface written beside
                    // it, which stands in where the theme gives none.
                    let font = |theme_font: &str, name: &str| {
                        let themed = child.attr(theme_font).and_then(|font| theme.font(font));
                        let named = child.attr(name).map(str::trim);
                        let named = named.filter(|font| !font.is_empty());
                        match themed {
                            Some((font, true)) => Some(font.to_owned()),
                            themed => (named.or(themed.map(|(font, _)| font))).map(str::to_owned),
                        }
                    };
                    if let Some(latin) =
                        font("w:asciiTheme", "w:ascii").or_else(|| font("w:hAnsiTheme", "w:hAnsi"))
                    {
                        props.font_family = Some(latin);
                    }
                    if let Some(east_asia) = font("w:eastAsiaTheme", "w:eastAsia") {
                        props.font_family_east_asia = Some(east_asia);
                    }
                }
                "w:b" => props.bold = on_off(child),
                "w:i" => props.italic = on_off(child),
                "w:strike" | "w:dstrike" => {
                    if let Some(on) = on_off(child) {
                        props.strikethrough = Some(on || props.strikethrough == Some(true));
                    }
                }
                "w:u" => {
                    props.underline = match child.attr("w:val").map(str::trim) {
                        Some("none") => Some(false),
                        _ => Some(true),
                    };
                }
                "w:color" => {
                    let themed = theme.color(child, TEXT_COLOR);
                    props.color = themed.or_else(|| child.attr("w:val").and_then(parse_color));
                }
                "w:spacing" | "w:position" | "w:w" => {
                    if let Some(n) = child
                        .attr("w:val")
                        .and_then(|v| v.trim_end_matches('%').parse::<i16>().ok())
                    {
                        match child.name.as_str() {
                            "w:spacing" if n != 0 => {
                                props.typography_mut().spacing_twips = n.clamp(-2000, 2000)
                            }
                            "w:position" if n != 0 => {
                                props.typography_mut().rise_half_points = n.clamp(-3168, 3168)
                            }
                            "w:w" if n > 0 && n != 100 => {
                                props.typography_mut().width = Some(n.min(600) as u16)
                            }
                            _ => {}
                        }
                    }
                }
                "w:sz" => {
                    props.font_size = child
                        .attr("w:val")
                        .and_then(|v| parse_length(v, 2.0))
                        .filter(|size| *size > 0.0);
                }
                "w:highlight" => {
                    highlight = child.attr("w:val").map(|name| {
                        HIGHLIGHT_COLORS
                            .iter()
                            .find(|(known, _)| known.eq_ignore_ascii_case(name.trim()))
                            .map(|(_, color)| *color)
                    });
                }
                "w:shd" => {
                    let themed = theme.color(child, FILL_COLOR);
                    shading = themed
                        .or_else(|| child.attr("w:fill").and_then(parse_color))
                        .filter(|_| child.attr("w:val").map(str::trim) != Some("nil"));
                }
                "w:vertAlign" => {
                    props.vertical_align = match child.attr("w:val").map(str::trim) {
                        Some("superscript") => Some(VerticalAlign::Superscript),
                        Some("subscript") => Some(VerticalAlign::Subscript),
                        Some("baseline") => Some(VerticalAlign::Baseline),
                        _ => None,
                    };
                }
                "w:vanish" => raw.hidden = on_off(child) == Some(true),
                _ => {}
            }
        }
        // Highlighting is drawn over shading. `w:highlight w:val="none"`
        // lets shading show through.
        raw.props.highlight = highlight.flatten().or(shading);
        raw
    }
}

/// Parses `RRGGBB`; `auto` and anything else yield `None`.
pub(crate) fn parse_color(value: &str) -> Option<Color> {
    Color::from_hex(value.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn element(xml: &str) -> Element {
        let wrapped = format!(
            "<w:x xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{xml}</w:x>"
        );
        parse(wrapped.as_bytes())
            .unwrap()
            .elements()
            .next()
            .unwrap()
            .clone()
    }

    #[test]
    fn on_off_values() {
        for (xml, expected) in [
            ("<w:b/>", Some(true)),
            ("<w:b w:val=\"true\"/>", Some(true)),
            ("<w:b w:val=\"1\"/>", Some(true)),
            ("<w:b w:val=\"on\"/>", Some(true)),
            ("<w:b w:val=\"false\"/>", Some(false)),
            ("<w:b w:val=\"0\"/>", Some(false)),
            ("<w:b w:val=\"off\"/>", Some(false)),
            ("<w:b w:val=\"maybe\"/>", None),
        ] {
            assert_eq!(on_off(&element(xml)), expected, "{xml}");
        }
    }

    #[test]
    fn run_properties() {
        let raw = RawRun::parse(
            &element(
                "<w:rPr><w:rStyle w:val=\"a7\"/>\
             <w:rFonts w:ascii=\"Arial\" w:eastAsia=\"黑体\" w:hAnsi=\"Arial\"/>\
             <w:b w:val=\"0\"/><w:i/><w:dstrike/><w:color w:val=\"auto\"/><w:sz w:val=\"28\"/>\
             <w:highlight w:val=\"yellow\"/><w:u w:val=\"none\"/><w:vertAlign w:val=\"subscript\"/>\
             <w:vanish/></w:rPr>",
            ),
            &Themed::default(),
        );
        assert_eq!(raw.style.as_deref(), Some("a7"));
        assert!(raw.hidden);
        let p = raw.props;
        assert_eq!(p.font_family.as_deref(), Some("Arial"));
        assert_eq!(p.font_family_east_asia.as_deref(), Some("黑体"));
        assert_eq!(p.bold, Some(false));
        assert_eq!(p.italic, Some(true));
        assert_eq!(p.strikethrough, Some(true));
        assert_eq!(p.color, None);
        assert_eq!(p.font_size, Some(14.0));
        assert_eq!(p.highlight, Some(Color::rgb(0xFF, 0xFF, 0)));
        assert_eq!(p.underline, Some(false));
        assert_eq!(p.vertical_align, Some(VerticalAlign::Subscript));
    }

    #[test]
    fn theme_fonts_and_shading() {
        let rpr = element(
            "<w:rPr><w:rFonts w:asciiTheme=\"minorHAnsi\" w:ascii=\"Calibri\" \
             w:eastAsiaTheme=\"minorEastAsia\" w:eastAsia=\"等线\" w:hAnsiTheme=\"minorHAnsi\"/>\
             <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"D9D9D9\"/></w:rPr>",
        );
        // The theme's fonts supersede those written beside them, where it has
        // them...
        let theme = parse(
            "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
                 <a:themeElements><a:fontScheme><a:minorFont><a:latin typeface=\"Aptos\"/>\
                 <a:ea typeface=\"\"/><a:font script=\"Hans\" typeface=\"等线\"/></a:minorFont>\
                 </a:fontScheme></a:themeElements></a:theme>"
                .as_bytes(),
        );
        let theme = Themed::new(Some(&theme.unwrap()), None);
        let p = RawRun::parse(&rpr, &theme).props;
        assert_eq!(p.font_family.as_deref(), Some("+mn-lt"));
        assert_eq!(p.font_family_east_asia.as_deref(), Some("+mn-ea"));
        let heading =
            element("<w:rPr><w:rFonts w:asciiTheme=\"majorHAnsi\" w:ascii=\"Cambria\"/></w:rPr>");
        let p = RawRun::parse(&heading, &theme).props;
        assert_eq!(p.font_family.as_deref(), Some("Cambria"));
        let p = RawRun::parse(&rpr, &theme).props;
        assert_eq!(p.highlight, Some(Color::rgb(0xD9, 0xD9, 0xD9)));
        // ...which stand in where there is no theme.
        let p = RawRun::parse(&rpr, &Themed::default()).props;
        assert_eq!(p.font_family.as_deref(), Some("Calibri"));
        assert_eq!(p.font_family_east_asia.as_deref(), Some("等线"));
        let auto = RawRun::parse(
            &element("<w:rPr><w:shd w:val=\"clear\" w:fill=\"auto\"/></w:rPr>"),
            &Themed::default(),
        );
        assert_eq!(auto.props.highlight, None);
    }

    #[test]
    fn paragraph_properties_in_characters_and_lines() {
        let raw = RawParagraph::parse(&element(
            "<w:pPr><w:pStyle w:val=\"a3\"/><w:keepNext/><w:numPr><w:ilvl w:val=\"12\"/>\
             <w:numId w:val=\"4\"/></w:numPr>\
             <w:spacing w:beforeLines=\"50\" w:after=\"156\" w:line=\"360\" w:lineRule=\"auto\"/>\
             <w:ind w:firstLineChars=\"200\" w:firstLine=\"420\" w:leftChars=\"0\" w:left=\"210\"/>\
             <w:jc w:val=\"distribute\"/><w:outlineLvl w:val=\"9\"/></w:pPr>",
        ));
        assert_eq!(raw.style.as_deref(), Some("a3"));
        assert_eq!(
            raw.num,
            Some(NumPr {
                num_id: Some(4),
                level: Some(8)
            })
        );
        assert_eq!(raw.outline_level, None);
        assert!(raw.has_relative_lengths());
        let props = raw.resolve(12.0, 15.6);
        assert_eq!(props.first_line_indent, Some(24.0));
        assert_eq!(props.indent_left, Some(10.5));
        assert_eq!(props.space_before, Some(7.8));
        assert_eq!(props.space_after, Some(7.8));
        assert_eq!(props.line_spacing, Some(LineSpacing::Multiple(1.5)));
        assert_eq!(props.alignment, Some(Alignment::Justify));
        assert_eq!(props.keep_with_next, Some(true));
    }

    #[test]
    fn spacing_in_lines_supersedes_points() {
        let props = RawParagraph::parse(&element(
            "<w:pPr><w:spacing w:before=\"0\" w:beforeLines=\"100\" \
             w:after=\"240\" w:afterLines=\"50\"/></w:pPr>",
        ))
        .resolve(10.5, 15.6);
        assert_eq!(props.space_before, Some(15.6));
        assert_eq!(props.space_after, Some(7.8));
        // Zero lines beside a length means the length; automatic spacing
        // wins over both.
        let props = RawParagraph::parse(&element(
            "<w:pPr><w:spacing w:before=\"240\" w:beforeLines=\"0\" \
             w:afterLines=\"50\" w:afterAutospacing=\"1\"/></w:pPr>",
        ))
        .resolve(10.5, 15.6);
        assert_eq!(props.space_before, Some(12.0));
        assert_eq!(props.space_after, Some(14.0));
    }

    #[test]
    fn hanging_wins_and_exact_spacing() {
        let props = RawParagraph::parse(&element(
            "<w:pPr><w:ind w:start=\"720\" w:end=\"20\" w:firstLine=\"100\" w:hanging=\"360\"/>\
             <w:spacing w:line=\"400\" w:lineRule=\"exact\" w:beforeAutospacing=\"1\"/></w:pPr>",
        ))
        .resolve(10.0, 12.0);
        assert_eq!(props.indent_left, Some(36.0));
        assert_eq!(props.indent_right, Some(1.0));
        assert_eq!(props.first_line_indent, Some(-18.0));
        assert_eq!(props.line_spacing, Some(LineSpacing::Exact(20.0)));
        assert_eq!(props.space_before, Some(14.0));
    }
}
