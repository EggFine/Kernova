use crate::StyleId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// An sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b }
    }

    /// Parses `RRGGBB`, with or without a leading `#`.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Color::rgb(channel(0)?, channel(2)?, channel(4)?))
    }

    /// Formats as `RRGGBB` in upper case, without `#`, as DOCX writes colors.
    pub fn to_hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{}", self.to_hex()))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let hex = String::deserialize(deserializer)?;
        Color::from_hex(&hex)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid color {hex:?}")))
    }
}

/// Horizontal alignment of a paragraph's lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Superscript and subscript.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Superscript,
    Subscript,
}

/// Distance between the lines of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "rule", content = "value", rename_all = "camelCase")]
pub enum LineSpacing {
    /// A multiple of the font's natural line height, such as 1.5.
    Multiple(f32),
    /// Exactly this many points.
    Exact(f32),
    /// At least this many points.
    AtLeast(f32),
}

/// Character formatting. `None` inherits the value from the styles below it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunProps {
    /// A character style, such as [`StyleId::INLINE_CODE`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<StyleId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strikethrough: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_align: Option<VerticalAlign>,
    /// Font for Latin and other non-East-Asian text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Font for Chinese, Japanese and Korean text. DOCX sets it apart from
    /// the Latin font, so a Chinese document can use 宋体 with Times New Roman.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family_east_asia: Option<String>,
    /// Font size in points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Background color behind the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Color>,
    /// Hyperlink target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The picture this run shows. Such a run's text is
    /// [`IMAGE_CHAR`](crate::IMAGE_CHAR)s only, one per image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::InlineImage>,
    /// What this run works out to show. Such a run's text is
    /// [`IMAGE_CHAR`](crate::IMAGE_CHAR)s only, one per field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<crate::Field>,
}

impl RunProps {
    pub fn is_empty(&self) -> bool {
        *self == RunProps::default()
    }

    /// Whether each character of the run is an image or a field.
    pub fn is_object(&self) -> bool {
        self.image.is_some() || self.field.is_some()
    }

    /// The formatting alone: without an image or a field.
    pub fn without_object(mut self) -> Self {
        self.image = None;
        self.field = None;
        self
    }

    /// Overrides each field that `over` sets.
    pub fn merge(&mut self, over: &RunProps) {
        merge_field(&mut self.style, &over.style);
        merge_field(&mut self.bold, &over.bold);
        merge_field(&mut self.italic, &over.italic);
        merge_field(&mut self.underline, &over.underline);
        merge_field(&mut self.strikethrough, &over.strikethrough);
        merge_field(&mut self.vertical_align, &over.vertical_align);
        merge_field(&mut self.font_family, &over.font_family);
        merge_field(&mut self.font_family_east_asia, &over.font_family_east_asia);
        merge_field(&mut self.font_size, &over.font_size);
        merge_field(&mut self.color, &over.color);
        merge_field(&mut self.highlight, &over.highlight);
        merge_field(&mut self.link, &over.link);
        merge_field(&mut self.image, &over.image);
        merge_field(&mut self.field, &over.field);
    }
}

/// Paragraph formatting. `None` inherits the value from the paragraph style.
/// Lengths are in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ParagraphProps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indent_left: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indent_right: Option<f32>,
    /// Indent of the first line relative to the others; negative for a
    /// hanging indent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_line_indent: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_before: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_after: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<LineSpacing>,
    /// Start the paragraph on a new page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_break_before: Option<bool>,
    /// Keep the paragraph on the same page as the next one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_with_next: Option<bool>,
    /// Keep the paragraph's lines on one page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_lines: Option<bool>,
    /// Leave neither the paragraph's first line alone at the bottom of a
    /// page nor its last one alone at the top.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widow_control: Option<bool>,
}

impl ParagraphProps {
    pub fn is_empty(&self) -> bool {
        *self == ParagraphProps::default()
    }

    /// Overrides each field that `over` sets.
    pub fn merge(&mut self, over: &ParagraphProps) {
        merge_field(&mut self.alignment, &over.alignment);
        merge_field(&mut self.indent_left, &over.indent_left);
        merge_field(&mut self.indent_right, &over.indent_right);
        merge_field(&mut self.first_line_indent, &over.first_line_indent);
        merge_field(&mut self.space_before, &over.space_before);
        merge_field(&mut self.space_after, &over.space_after);
        merge_field(&mut self.line_spacing, &over.line_spacing);
        merge_field(&mut self.page_break_before, &over.page_break_before);
        merge_field(&mut self.keep_with_next, &over.keep_with_next);
        merge_field(&mut self.keep_lines, &over.keep_lines);
        merge_field(&mut self.widow_control, &over.widow_control);
    }
}

fn merge_field<T: Clone>(base: &mut Option<T>, over: &Option<T>) {
    if over.is_some() {
        base.clone_from(over);
    }
}

/// Whether a style applies to whole paragraphs or to runs of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StyleKind {
    #[default]
    Paragraph,
    Character,
}

/// A named set of formatting, such as "Heading 1".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    pub id: StyleId,
    /// Name shown to the user.
    pub name: String,
    #[serde(default)]
    pub kind: StyleKind,
    /// The style this one inherits unset fields from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<StyleId>,
    /// Style of the paragraph that follows when Enter is pressed at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<StyleId>,
    /// Outline level of headings: 0 for Heading 1, 1 for Heading 2, and so on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_level: Option<u8>,
    #[serde(default, skip_serializing_if = "ParagraphProps::is_empty")]
    pub paragraph: ParagraphProps,
    #[serde(default, skip_serializing_if = "RunProps::is_empty")]
    pub run: RunProps,
}

impl Style {
    pub fn paragraph(id: StyleId, name: impl Into<String>) -> Self {
        Style {
            id,
            name: name.into(),
            kind: StyleKind::Paragraph,
            based_on: Some(StyleId::NORMAL),
            next: None,
            outline_level: None,
            paragraph: ParagraphProps::default(),
            run: RunProps::default(),
        }
    }

    pub fn character(id: StyleId, name: impl Into<String>) -> Self {
        Style {
            kind: StyleKind::Character,
            based_on: None,
            ..Style::paragraph(id, name)
        }
    }
}

/// The formatting a paragraph style resolves to after inheritance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedParagraphStyle {
    pub paragraph: ParagraphProps,
    pub run: RunProps,
    pub outline_level: Option<u8>,
}

/// The document's style sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Style>", into = "Vec<Style>")]
pub struct Styles {
    styles: BTreeMap<StyleId, Style>,
}

/// Inheritance chains longer than this are treated as cycles and cut.
const MAX_STYLE_DEPTH: usize = 16;

impl Styles {
    /// A style sheet with no styles at all.
    pub fn empty() -> Self {
        Styles {
            styles: BTreeMap::new(),
        }
    }

    pub fn get(&self, id: &StyleId) -> Option<&Style> {
        self.styles.get(id)
    }

    /// A style, to change its settings. Its id must stay.
    pub(crate) fn get_mut(&mut self, id: &StyleId) -> Option<&mut Style> {
        self.styles.get_mut(id)
    }

    pub fn contains(&self, id: &StyleId) -> bool {
        self.styles.contains_key(id)
    }

    /// Adds a style, or replaces the one with the same id, returning it.
    pub fn insert(&mut self, style: Style) -> Option<Style> {
        self.styles.insert(style.id.clone(), style)
    }

    pub fn remove(&mut self, id: &StyleId) -> Option<Style> {
        self.styles.remove(id)
    }

    /// Clears each `next` that names no paragraph style of the sheet, so
    /// that pressing Enter never makes a paragraph in a missing style.
    pub fn drop_dangling_next(&mut self) {
        let paragraph_styles: std::collections::BTreeSet<StyleId> = self
            .styles
            .values()
            .filter(|style| style.kind == StyleKind::Paragraph)
            .map(|style| style.id.clone())
            .collect();
        for style in self.styles.values_mut() {
            if style
                .next
                .as_ref()
                .is_some_and(|next| !paragraph_styles.contains(next))
            {
                style.next = None;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Style> {
        self.styles.values()
    }

    pub fn len(&self) -> usize {
        self.styles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }

    /// The chain from `id` up through `based_on`, ending with `id` itself.
    fn chain(&self, id: &StyleId) -> Vec<&Style> {
        let mut chain = Vec::new();
        let mut current = self.styles.get(id);
        while let Some(style) = current {
            if chain.len() == MAX_STYLE_DEPTH || chain.iter().any(|s: &&Style| s.id == style.id) {
                break;
            }
            chain.push(style);
            current = style.based_on.as_ref().and_then(|id| self.styles.get(id));
        }
        chain.reverse();
        chain
    }

    /// Resolves a paragraph style through its `based_on` chain. An unknown
    /// id resolves to nothing set.
    pub fn resolve_paragraph(&self, id: &StyleId) -> ResolvedParagraphStyle {
        let mut resolved = ResolvedParagraphStyle::default();
        for style in self.chain(id) {
            resolved.paragraph.merge(&style.paragraph);
            resolved.run.merge(&style.run);
            if style.outline_level.is_some() {
                resolved.outline_level = style.outline_level;
            }
        }
        resolved
    }

    /// Resolves a character style through its `based_on` chain.
    pub fn resolve_character(&self, id: &StyleId) -> RunProps {
        let mut run = RunProps::default();
        for style in self.chain(id) {
            run.merge(&style.run);
        }
        run
    }

    /// The style of the text in headers or footers, which a document gets
    /// with its first of them: 小五 as in Chinese Word, and in headers
    /// centered.
    pub fn page_text(edge: crate::PageEdge) -> Style {
        let header = edge == crate::PageEdge::Header;
        let mut style = match header {
            true => Style::paragraph(StyleId::HEADER, "Header"),
            false => Style::paragraph(StyleId::FOOTER, "Footer"),
        };
        style.run.font_size = Some(9.0);
        style.paragraph = ParagraphProps {
            alignment: Some(match header {
                true => Alignment::Center,
                false => Alignment::Left,
            }),
            indent_left: Some(0.0),
            indent_right: Some(0.0),
            first_line_indent: Some(0.0),
            space_before: Some(0.0),
            space_after: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            ..ParagraphProps::default()
        };
        style
    }

    /// The built-in styles every new document starts with.
    pub fn builtin() -> Self {
        let mut styles = Styles::empty();

        let mut normal = Style::paragraph(StyleId::NORMAL, "Normal");
        normal.based_on = None;
        normal.run.font_size = Some(10.5);
        normal.paragraph.space_after = Some(6.0);
        normal.paragraph.line_spacing = Some(LineSpacing::Multiple(1.15));
        styles.insert(normal);

        let mut title = Style::paragraph(StyleId::TITLE, "Title");
        title.next = Some(StyleId::NORMAL);
        title.run.font_size = Some(22.0);
        title.run.bold = Some(true);
        title.paragraph.alignment = Some(Alignment::Center);
        title.paragraph.space_after = Some(12.0);
        styles.insert(title);

        const HEADING_SIZES: [f32; 6] = [18.0, 16.0, 14.0, 12.0, 11.0, 10.5];
        for (level, size) in (1..=6).zip(HEADING_SIZES) {
            let mut heading = Style::paragraph(StyleId::heading(level), format!("Heading {level}"));
            heading.next = Some(StyleId::NORMAL);
            heading.outline_level = Some(level - 1);
            heading.run.font_size = Some(size);
            heading.run.bold = Some(true);
            heading.paragraph.space_before = Some(if level <= 2 { 12.0 } else { 8.0 });
            heading.paragraph.space_after = Some(6.0);
            heading.paragraph.keep_with_next = Some(true);
            styles.insert(heading);
        }

        let mut quote = Style::paragraph(StyleId::QUOTE, "Quote");
        quote.run.italic = Some(true);
        quote.run.color = Some(Color::rgb(0x59, 0x59, 0x59));
        quote.paragraph.indent_left = Some(24.0);
        quote.paragraph.indent_right = Some(24.0);
        styles.insert(quote);

        let mut code_block = Style::paragraph(StyleId::CODE_BLOCK, "Code Block");
        code_block.run.font_family = Some("Consolas".into());
        code_block.run.font_size = Some(9.5);
        code_block.paragraph.line_spacing = Some(LineSpacing::Multiple(1.0));
        styles.insert(code_block);

        let mut rule = Style::paragraph(StyleId::HORIZONTAL_RULE, "Horizontal Rule");
        rule.next = Some(StyleId::NORMAL);
        styles.insert(rule);

        let mut inline_code = Style::character(StyleId::INLINE_CODE, "Inline Code");
        inline_code.run.font_family = Some("Consolas".into());
        inline_code.run.highlight = Some(Color::rgb(0xF2, 0xF2, 0xF2));
        styles.insert(inline_code);

        let mut hyperlink = Style::character(StyleId::HYPERLINK, "Hyperlink");
        hyperlink.run.color = Some(Color::rgb(0x05, 0x63, 0xC1));
        hyperlink.run.underline = Some(true);
        styles.insert(hyperlink);

        styles
    }
}

impl Default for Styles {
    fn default() -> Self {
        Styles::builtin()
    }
}

impl From<Vec<Style>> for Styles {
    fn from(list: Vec<Style>) -> Self {
        let mut styles = Styles::empty();
        for style in list {
            styles.insert(style);
        }
        styles
    }
}

impl From<Styles> for Vec<Style> {
    fn from(styles: Styles) -> Self {
        styles.styles.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_hex_round_trip() {
        let color = Color::from_hex("#0563c1").unwrap();
        assert_eq!(color, Color::rgb(0x05, 0x63, 0xC1));
        assert_eq!(color.to_hex(), "0563C1");
        assert_eq!(Color::from_hex("12345"), None);
        assert_eq!(Color::from_hex("zz0000"), None);
        assert_eq!(Color::from_hex("é0000"), None);
    }

    #[test]
    fn heading_inherits_from_normal() {
        let styles = Styles::builtin();
        let heading = styles.resolve_paragraph(&StyleId::heading(1));
        assert_eq!(heading.run.font_size, Some(18.0));
        assert_eq!(heading.run.bold, Some(true));
        assert_eq!(heading.outline_level, Some(0));
        // From Normal.
        assert_eq!(
            heading.paragraph.line_spacing,
            Some(LineSpacing::Multiple(1.15))
        );
        assert_eq!(
            styles.resolve_paragraph(&StyleId::NORMAL).outline_level,
            None
        );
    }

    #[test]
    fn style_cycles_terminate() {
        let mut styles = Styles::empty();
        let mut a = Style::paragraph(StyleId::new("A"), "A");
        a.based_on = Some(StyleId::new("B"));
        a.run.bold = Some(true);
        let mut b = Style::paragraph(StyleId::new("B"), "B");
        b.based_on = Some(StyleId::new("A"));
        b.run.italic = Some(true);
        styles.insert(a);
        styles.insert(b);
        let resolved = styles.resolve_paragraph(&StyleId::new("A"));
        assert_eq!(resolved.run.bold, Some(true));
        assert_eq!(resolved.run.italic, Some(true));
    }

    #[test]
    fn unset_fields_do_not_override() {
        let mut base = RunProps {
            bold: Some(true),
            font_size: Some(12.0),
            ..Default::default()
        };
        base.merge(&RunProps {
            bold: Some(false),
            ..Default::default()
        });
        assert_eq!(base.bold, Some(false));
        assert_eq!(base.font_size, Some(12.0));
    }
}
