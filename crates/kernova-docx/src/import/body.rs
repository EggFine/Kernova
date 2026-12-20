//! Reading the paragraphs of `w:body`.

use super::numbering::{ListKey, Numbering};
use super::props::{RawParagraph, RawRun};
use super::styles::StyleSheet;
use super::{Warning, Warnings};
use crate::package::Relationships;
use crate::xml::{Element, Node};
use kernova_document::{
    DocumentBuilder, IMAGE_CHAR, ImageData, ImageId, InlineImage, ListId, ListRef, Paragraph, Run,
    RunProps, StyleId,
};
use std::collections::HashMap;

/// Where a complex field (`w:fldChar`) is: in its instruction, whose text is
/// not shown, or in its result, which is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Instruction,
    Result,
}

#[derive(Debug)]
struct Field {
    phase: Phase,
    instruction: String,
    link: Option<String>,
}

/// Walks the body, adding paragraphs and lists to the builder.
pub(crate) struct BodyReader<'a> {
    pub builder: &'a mut DocumentBuilder,
    pub styles: &'a StyleSheet,
    pub numbering: Option<&'a Numbering>,
    pub rels: &'a Relationships,
    /// The pictures the main part relates to, by relationship id.
    pub pictures: &'a HashMap<String, ImageData>,
    /// The pictures added to the document so far, by relationship id.
    picture_ids: HashMap<String, ImageId>,
    pub warnings: &'a mut Warnings,
    /// Height of a line, for spacing given in lines.
    pub line_pitch: f32,
    lists: HashMap<ListKey, ListId>,
    fields: Vec<Field>,
    /// The number of paragraphs before each section break.
    section_ends: Vec<usize>,
    /// The `w:type` of each section, in order.
    section_types: Vec<Option<String>>,
}

impl<'a> BodyReader<'a> {
    pub fn new(
        builder: &'a mut DocumentBuilder,
        styles: &'a StyleSheet,
        numbering: Option<&'a Numbering>,
        rels: &'a Relationships,
        pictures: &'a HashMap<String, ImageData>,
        warnings: &'a mut Warnings,
        line_pitch: f32,
    ) -> Self {
        BodyReader {
            builder,
            styles,
            numbering,
            rels,
            pictures,
            picture_ids: HashMap::new(),
            warnings,
            line_pitch,
            lists: HashMap::new(),
            fields: Vec::new(),
            section_ends: Vec::new(),
            section_types: Vec::new(),
        }
    }

    /// Reads the body. `final_section` is its last `w:sectPr`, which holds
    /// the page setup of the last section.
    pub fn read(mut self, body: &Element, final_section: Option<&Element>) {
        self.blocks(body);
        if let Some(section) = final_section {
            self.section(section);
        }
        if !self.section_ends.is_empty() {
            self.warnings.add(Warning::Sections);
        }
        // A section that starts on a new page becomes a page break before
        // its first paragraph.
        for (index, end) in self.section_ends.iter().enumerate() {
            let next_type = self.section_types.get(index + 1).cloned().flatten();
            let new_page = !matches!(next_type.as_deref(), Some("continuous" | "nextColumn"));
            if new_page && let Some(paragraph) = self.builder.paragraphs.get_mut(*end) {
                paragraph.props.page_break_before = Some(true);
            }
        }
    }

    fn section(&mut self, section: &Element) {
        if section.child("w:headerReference").is_some()
            || section.child("w:footerReference").is_some()
        {
            self.warnings.add(Warning::HeadersFooters);
        }
        let kind = section
            .child("w:type")
            .and_then(|kind| kind.attr("w:val"))
            .map(|kind| kind.trim().to_owned());
        self.section_types.push(kind);
    }

    /// Block-level content: paragraphs, tables and their wrappers.
    fn blocks(&mut self, parent: &Element) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:p" => self.paragraph(child),
                "w:tbl" => {
                    self.warnings.add(Warning::Tables);
                    self.table(child);
                }
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.blocks(content);
                    }
                }
                "w:customXml" | "w:smartTag" => self.blocks(child),
                "w:ins" | "w:moveTo" => {
                    self.warnings.add(Warning::TrackedChanges);
                    self.blocks(child);
                }
                "w:del" | "w:moveFrom" => self.warnings.add(Warning::TrackedChanges),
                "w:altChunk" => self.warnings.add(Warning::Objects),
                "mc:AlternateContent" => {
                    if let Some(content) = alternate(child) {
                        self.blocks(content);
                    }
                }
                _ => {}
            }
        }
    }

    /// The cells of a table, in reading order, as plain paragraphs.
    fn table(&mut self, element: &Element) {
        for child in element.elements() {
            match child.name.as_str() {
                "w:tr" | "w:sdtContent" | "w:customXml" => self.table(child),
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.table(content);
                    }
                }
                "w:tc" => self.blocks(child),
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, p: &Element) {
        let ppr = p.child("w:pPr");
        let raw = ppr.map(RawParagraph::parse).unwrap_or_default();
        let style = self.styles.paragraph_style(raw.style.as_deref());
        let props = raw.resolve(self.styles.font_size(&style), self.line_pitch);
        let list = self.list(&raw, &style);
        let mut paragraph = Paragraph {
            style,
            props,
            list,
            runs: Vec::new(),
        };
        let base = RunProps::default();
        self.inline(p, &mut paragraph, &base, None);
        // Results may run over several paragraphs (a table of contents
        // does), instructions do not: one still open is a field that never
        // ends, which must not hide the rest of the document.
        self.fields.retain(|field| field.phase == Phase::Result);
        self.builder.paragraphs.push(paragraph);
        if let Some(section) = ppr.and_then(|ppr| ppr.child("w:sectPr")) {
            self.section_ends.push(self.builder.paragraphs.len());
            self.section(section);
        }
    }

    /// The list a paragraph belongs to, from its own `w:numPr` or its
    /// style's.
    fn list(&mut self, raw: &RawParagraph, style: &StyleId) -> Option<ListRef> {
        let numbering = self.numbering?;
        let from_style = self.styles.numbering(style);
        let direct = raw.num;
        let num_id = direct
            .and_then(|num| num.num_id)
            .or_else(|| from_style.and_then(|num| num.num_id))?;
        let (key, def) = numbering.list(num_id)?;
        let level = direct
            .and_then(|num| num.level)
            .or_else(|| {
                let styles = self.styles;
                numbering.level_for_style(num_id, |id| styles.mapped(id) == Some(style))
            })
            .or_else(|| from_style.and_then(|num| num.level))
            .unwrap_or(0);
        let builder = &mut *self.builder;
        let list = *self
            .lists
            .entry(key)
            .or_insert_with(|| builder.add_list(def));
        Some(ListRef { list, level })
    }

    fn in_instruction(&self) -> bool {
        self.fields
            .iter()
            .any(|field| field.phase == Phase::Instruction)
    }

    /// The link of the innermost field result that is a hyperlink.
    fn field_link(&self) -> Option<&str> {
        self.fields
            .iter()
            .rev()
            .filter(|field| field.phase == Phase::Result)
            .find_map(|field| field.link.as_deref())
    }

    /// Adds text with the run's formatting, unless a field instruction
    /// hides it.
    fn emit(&self, out: &mut Paragraph, text: &str, props: &RunProps, link: Option<&str>) {
        if text.is_empty() || self.in_instruction() {
            return;
        }
        let mut props = props.clone();
        props.link = link.or_else(|| self.field_link()).map(str::to_owned);
        out.push(Run::styled(text, props));
    }

    /// A DrawingML drawing: a picture becomes an image; charts, shapes and
    /// text boxes are left out.
    fn drawing(
        &mut self,
        drawing: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        for frame in drawing.elements() {
            let floating = frame.is("wp:anchor");
            if !floating && !frame.is("wp:inline") {
                continue;
            }
            let size = frame.child("wp:extent").and_then(|extent| {
                let emu = |name: &str| extent.attr(name)?.trim().parse::<f64>().ok();
                Some((emu("cx")? / EMU_PER_POINT, emu("cy")? / EMU_PER_POINT))
            });
            let picture = descendant(frame, "a:blip")
                .and_then(|blip| blip.attr("r:embed").or_else(|| blip.attr("r:link")));
            match picture.and_then(|id| self.show_picture(id, size, out, props, link)) {
                Some(()) if floating => self.warnings.add(Warning::FloatingImages),
                Some(()) => {}
                None => self.warnings.add(Warning::Images),
            }
        }
    }

    /// A VML picture, as older Word versions write: `v:imagedata` in a
    /// `v:shape` whose style gives its size.
    fn vml_picture(
        &mut self,
        pict: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) {
        let shape = descendant(pict, "v:shape");
        let data = shape.and_then(|shape| descendant(shape, "v:imagedata"));
        let size = shape.and_then(|shape| vml_size(shape.attr("style")?));
        let shown = data
            .and_then(|data| data.attr("r:id"))
            .and_then(|id| self.show_picture(id, size, out, props, link));
        if shown.is_none() {
            self.warnings.add(Warning::Images);
        }
    }

    /// Adds an image of the picture related as `id` at `size` in points, or
    /// its natural size. `None` if there is no such picture.
    fn show_picture(
        &mut self,
        id: &str,
        size: Option<(f64, f64)>,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
    ) -> Option<()> {
        let data = self.pictures.get(id)?;
        let image = match self.picture_ids.get(id) {
            Some(image) => *image,
            None => {
                let image = self.builder.add_image(data.clone());
                self.picture_ids.insert(id.to_owned(), image);
                image
            }
        };
        let (width, height) = size
            .filter(|(width, height)| *width > 0.0 && *height > 0.0)
            .map_or_else(|| data.natural_size(), |(w, h)| (w as f32, h as f32));
        let mut props = props.clone();
        props.image = Some(InlineImage {
            image,
            width,
            height,
        });
        self.emit(out, &IMAGE_CHAR.to_string(), &props, link);
        Some(())
    }

    /// Run-level content of a paragraph or of a wrapper inside one.
    fn inline(
        &mut self,
        parent: &Element,
        out: &mut Paragraph,
        base: &RunProps,
        link: Option<&str>,
    ) {
        for child in parent.elements() {
            match child.name.as_str() {
                "w:r" => self.run(child, out, link),
                "w:hyperlink" => {
                    let target = self.hyperlink(child);
                    self.inline(child, out, base, target.as_deref().or(link));
                }
                "w:ins" | "w:moveTo" => {
                    self.warnings.add(Warning::TrackedChanges);
                    self.inline(child, out, base, link);
                }
                "w:del" | "w:moveFrom" => self.warnings.add(Warning::TrackedChanges),
                "w:smartTag" | "w:customXml" | "w:dir" | "w:bdo" => {
                    self.inline(child, out, base, link)
                }
                "w:sdt" => {
                    if let Some(content) = child.child("w:sdtContent") {
                        self.inline(content, out, base, link);
                    }
                }
                "w:fldSimple" => {
                    let field_link = child.attr("w:instr").and_then(hyperlink_instruction);
                    self.fields.push(Field {
                        phase: Phase::Result,
                        instruction: String::new(),
                        link: field_link,
                    });
                    self.inline(child, out, base, link);
                    self.fields.pop();
                }
                "mc:AlternateContent" => {
                    if let Some(content) = alternate(child) {
                        self.inline(content, out, base, link);
                    }
                }
                "m:oMath" | "m:oMathPara" => {
                    self.warnings.add(Warning::Equations);
                    let mut text = String::new();
                    math_text(child, &mut text);
                    self.emit(out, &text, base, link);
                }
                "w:commentRangeStart" => self.warnings.add(Warning::Comments),
                _ => {}
            }
        }
    }

    fn hyperlink(&self, element: &Element) -> Option<String> {
        let anchor = element
            .attr("w:anchor")
            .map(str::trim)
            .filter(|anchor| !anchor.is_empty());
        let target = element
            .attr("r:id")
            .and_then(|id| self.rels.by_id(id.trim()))
            .map(|rel| rel.target.as_str())
            .filter(|target| !target.is_empty());
        match (target, anchor) {
            (Some(target), Some(anchor)) => Some(format!("{target}#{anchor}")),
            (Some(target), None) => Some(target.to_owned()),
            (None, Some(anchor)) => Some(format!("#{anchor}")),
            (None, None) => None,
        }
    }

    fn run(&mut self, r: &Element, out: &mut Paragraph, link: Option<&str>) {
        let raw = r.child("w:rPr").map(RawRun::parse).unwrap_or_default();
        let mut props = raw.props;
        props.style = raw
            .style
            .as_deref()
            .and_then(|id| self.styles.character_style(id));
        let hidden = raw.hidden;
        self.run_content(r, out, &props, link, hidden);
    }

    fn run_content(
        &mut self,
        r: &Element,
        out: &mut Paragraph,
        props: &RunProps,
        link: Option<&str>,
        hidden: bool,
    ) {
        for child in r.elements() {
            match child.name.as_str() {
                "w:t" => {
                    let text = clean_text(&child.text());
                    if hidden && !text.is_empty() && !self.in_instruction() {
                        self.warnings.add(Warning::HiddenText);
                    }
                    self.emit(out, &text, props, link);
                }
                "w:tab" | "w:ptab" => self.emit(out, "\t", props, link),
                "w:br" => {
                    let text = match child.attr("w:type").map(str::trim) {
                        Some("page") => "\u{c}",
                        _ => "\n",
                    };
                    self.emit(out, text, props, link);
                }
                "w:cr" => self.emit(out, "\n", props, link),
                "w:noBreakHyphen" => self.emit(out, "-", props, link),
                "w:sym" => {
                    let symbol = child
                        .attr("w:char")
                        .and_then(|code| u32::from_str_radix(code.trim(), 16).ok())
                        .and_then(char::from_u32)
                        .filter(|ch| !ch.is_control());
                    if let Some(symbol) = symbol {
                        let mut props = props.clone();
                        if let Some(font) = child
                            .attr("w:font")
                            .map(str::trim)
                            .filter(|f| !f.is_empty())
                        {
                            props.font_family = Some(font.to_owned());
                        }
                        self.emit(out, symbol.encode_utf8(&mut [0; 4]), &props, link);
                    }
                }
                "w:fldChar" => match child.attr("w:fldCharType").map(str::trim) {
                    Some("begin") => self.fields.push(Field {
                        phase: Phase::Instruction,
                        instruction: String::new(),
                        link: None,
                    }),
                    Some("separate") => {
                        if let Some(field) = self.fields.last_mut()
                            && field.phase == Phase::Instruction
                        {
                            field.phase = Phase::Result;
                            field.link = hyperlink_instruction(&field.instruction);
                        }
                    }
                    Some("end") => {
                        self.fields.pop();
                    }
                    _ => {}
                },
                "w:instrText" => {
                    if let Some(field) = self.fields.last_mut()
                        && field.phase == Phase::Instruction
                    {
                        field.instruction.push_str(&child.text());
                    }
                }
                "w:drawing" => self.drawing(child, out, props, link),
                "w:pict" => self.vml_picture(child, out, props, link),
                "w:object" | "w:contentPart" => self.warnings.add(Warning::Objects),
                "w:footnoteReference" | "w:endnoteReference" => self.warnings.add(Warning::Notes),
                "w:commentReference" => self.warnings.add(Warning::Comments),
                "w:ruby" => {
                    if let Some(base) = child.child("w:rubyBase") {
                        self.inline(base, out, props, link);
                    }
                }
                "mc:AlternateContent" => {
                    if let Some(content) = alternate(child) {
                        self.run_content(content, out, props, link, hidden);
                    }
                }
                _ => {}
            }
        }
    }
}

/// English Metric Units, DrawingML's length, per point.
const EMU_PER_POINT: f64 = 12_700.0;

/// The first element named `name` in `element`'s subtree, in document
/// order.
fn descendant<'e>(element: &'e Element, name: &str) -> Option<&'e Element> {
    element.elements().find_map(|child| {
        if child.is(name) {
            Some(child)
        } else {
            descendant(child, name)
        }
    })
}

/// The width and height in points a VML `style` gives, such as
/// `width:120pt;height:80pt`.
fn vml_size(style: &str) -> Option<(f64, f64)> {
    let length = |name: &str| {
        let value = style.split(';').find_map(|part| {
            let (key, value) = part.split_once(':')?;
            (key.trim() == name).then(|| value.trim())
        })?;
        let number = |unit: &str| value.strip_suffix(unit)?.trim().parse::<f64>().ok();
        number("pt")
            .or_else(|| number("in").map(|v| v * 72.0))
            .or_else(|| number("cm").map(|v| v * 72.0 / 2.54))
            .or_else(|| number("mm").map(|v| v * 72.0 / 25.4))
            .or_else(|| number("px").map(|v| v * 0.75))
    };
    Some((length("width")?, length("height")?))
}

/// The branch of `mc:AlternateContent` to read: the fallback, meant for
/// programs that know none of the alternatives, or else the first choice.
fn alternate(element: &Element) -> Option<&Element> {
    element
        .child("mc:Fallback")
        .or_else(|| element.child("mc:Choice"))
}

/// Text of `w:t`: line breaks and other control characters in the XML text
/// are not breaks in Word.
fn clean_text(text: &str) -> String {
    text.chars()
        .filter_map(|ch| match ch {
            '\t' => Some('\t'),
            '\n' | '\r' => Some(' '),
            ch if ch.is_control() => None,
            ch => Some(ch),
        })
        .collect()
}

/// The text of an equation, in reading order.
fn math_text(element: &Element, out: &mut String) {
    for node in &element.children {
        if let Node::Element(child) = node {
            if child.is("m:t") || child.is("w:t") {
                out.push_str(&clean_text(&child.text()));
            } else {
                math_text(child, out);
            }
        }
    }
}

/// The target of a `HYPERLINK` field instruction such as
/// `HYPERLINK "https://example.com" \o "tip"` or `HYPERLINK \l "_Toc1"`.
fn hyperlink_instruction(instruction: &str) -> Option<String> {
    let tokens = field_tokens(instruction);
    let (keyword, args) = tokens.split_first()?;
    if !keyword.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let mut url = None;
    let mut anchor = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "\\l" => anchor = args.next().cloned(),
            "\\o" | "\\t" => {
                args.next();
            }
            switch if switch.starts_with('\\') => {}
            value if url.is_none() => url = Some(value.to_owned()),
            _ => {}
        }
    }
    match (
        url.filter(|u| !u.is_empty()),
        anchor.filter(|a| !a.is_empty()),
    ) {
        (Some(url), Some(anchor)) => Some(format!("{url}#{anchor}")),
        (Some(url), None) => Some(url),
        (None, Some(anchor)) => Some(format!("#{anchor}")),
        (None, None) => None,
    }
}

/// Splits a field instruction into words, keeping quoted text together.
fn field_tokens(instruction: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut had_quotes = false;
    for ch in instruction.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                had_quotes = true;
            }
            ch if ch.is_whitespace() && !quoted => {
                if !current.is_empty() || had_quotes {
                    tokens.push(std::mem::take(&mut current));
                }
                had_quotes = false;
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() || had_quotes {
        tokens.push(current);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hyperlink_fields() {
        assert_eq!(
            hyperlink_instruction(" HYPERLINK \"https://example.com/a b\" \\o \"tip\" "),
            Some("https://example.com/a b".into())
        );
        assert_eq!(
            hyperlink_instruction("HYPERLINK \\l \"_Toc123\" \\h"),
            Some("#_Toc123".into())
        );
        assert_eq!(
            hyperlink_instruction("hyperlink https://x.org \\l top"),
            Some("https://x.org#top".into())
        );
        assert_eq!(hyperlink_instruction("PAGE \\* MERGEFORMAT"), None);
        assert_eq!(hyperlink_instruction(""), None);
    }

    #[test]
    fn cleans_text() {
        assert_eq!(clean_text("a\nb\tc\u{1}d"), "a b\tcd");
    }
}
