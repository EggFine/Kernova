//! Text in shapes and table cells: paragraphs of formatted runs.
//!
//! Formatting left as `None` is inherited: from the slide master's text
//! styles for a placeholder (a title's size and font, a body's bullets),
//! and from the presentation's defaults for other text.

use crate::ShapeError;
use kernova_document::{Alignment, Color, VerticalAlign};
use serde::{Deserialize, Serialize};

/// The deepest paragraph level, counted from 0, as PowerPoint's nine
/// outline levels.
pub const MAX_LEVEL: u8 = 8;
/// The smallest font size a run may have, in points.
pub const MIN_FONT_SIZE: f32 = 1.0;
/// The largest font size a run may have, in points.
pub const MAX_FONT_SIZE: f32 = 4000.0;
/// The largest first number of a numbered list.
pub const MAX_NUMBER_START: u32 = 32_767;

/// Automatic numbering schemes, as PresentationML names them: `arabicPeriod`
/// is "1.", `romanUcPeriod` "I.", `ea1ChsPeriod` "一." and so on.
pub const NUMBER_SCHEMES: &[&str] = &[
    "alphaLcParenBoth",
    "alphaUcParenBoth",
    "alphaLcParenR",
    "alphaUcParenR",
    "alphaLcPeriod",
    "alphaUcPeriod",
    "arabicParenBoth",
    "arabicParenR",
    "arabicPeriod",
    "arabicPlain",
    "romanLcParenBoth",
    "romanUcParenBoth",
    "romanLcParenR",
    "romanUcParenR",
    "romanLcPeriod",
    "romanUcPeriod",
    "circleNumDbPlain",
    "circleNumWdBlackPlain",
    "circleNumWdWhitePlain",
    "arabicDbPeriod",
    "arabicDbPlain",
    "ea1ChsPeriod",
    "ea1ChsPlain",
    "ea1ChtPeriod",
    "ea1ChtPlain",
    "ea1JpnChsDbPeriod",
    "ea1JpnKorPlain",
    "ea1JpnKorPeriod",
    "arabic1Minus",
    "arabic2Minus",
    "hebrew2Minus",
    "thaiAlphaPeriod",
    "thaiAlphaParenR",
    "thaiAlphaParenBoth",
    "thaiNumPeriod",
    "thaiNumParenR",
    "thaiNumParenBoth",
    "hindiAlphaPeriod",
    "hindiNumPeriod",
    "hindiNumParenR",
    "hindiAlpha1Period",
];

/// Where a shape's text sits between its top and bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerticalAnchor {
    Top,
    Middle,
    Bottom,
}

/// The text of a shape or a table cell. It always holds at least one
/// paragraph, which may be empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextBody {
    pub paragraphs: Vec<TextParagraph>,
    /// `None` inherits: the top for a text box, the layout's choice for a
    /// placeholder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<VerticalAnchor>,
    /// Whether lines wrap at the shape's width. Text boxes PowerPoint makes
    /// with a click, rather than a drag, do not wrap.
    #[serde(skip_serializing_if = "is_true")]
    pub wrap: bool,
}

fn is_true(value: &bool) -> bool {
    *value
}

impl Default for TextBody {
    fn default() -> Self {
        TextBody {
            paragraphs: vec![TextParagraph::default()],
            anchor: None,
            wrap: true,
        }
    }
}

impl TextBody {
    /// Text from plain text: each line becomes a paragraph with one
    /// unformatted run. `"\r\n"` and `'\r'` end lines too; a vertical tab
    /// (`'\u{b}'`), as PowerPoint puts on the clipboard, is a line break
    /// inside a paragraph.
    pub fn from_text(text: &str) -> Self {
        TextBody {
            paragraphs: paragraphs_from_text(
                text,
                &TextParagraph::default(),
                &RunFormat::default(),
            ),
            ..TextBody::default()
        }
    }

    /// The text, paragraphs separated by `'\n'`.
    pub fn plain_text(&self) -> String {
        let mut text = String::new();
        for (index, paragraph) in self.paragraphs.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(&paragraph.text());
        }
        text
    }

    /// Whether the text has no characters.
    pub fn is_empty(&self) -> bool {
        self.paragraphs.iter().all(|p| p.runs.is_empty())
    }

    /// Every run, in order.
    pub fn runs(&self) -> impl Iterator<Item = &TextRun> {
        self.paragraphs.iter().flat_map(|p| &p.runs)
    }

    /// Puts the text in its canonical form, which edits and the builder
    /// keep it in: see [`TextParagraph::normalize`]. An empty list of
    /// paragraphs gets one empty paragraph.
    pub fn normalize(&mut self) {
        for paragraph in &mut self.paragraphs {
            paragraph.normalize();
        }
        if self.paragraphs.is_empty() {
            self.paragraphs.push(TextParagraph::default());
        }
    }

    /// Goes through every colour its text has of its own.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        let runs = self.paragraphs.iter_mut().flat_map(|p| &mut p.runs);
        runs.filter_map(|run| run.format.color.as_mut()).for_each(f);
    }

    pub fn check(&self) -> Result<(), ShapeError> {
        if self.paragraphs.is_empty() {
            return Err(ShapeError::Invalid("text must have at least one paragraph"));
        }
        self.paragraphs.iter().try_for_each(TextParagraph::check)
    }

    /// Clamps or drops whatever [`TextBody::check`] would refuse.
    pub fn repair(&mut self) {
        self.normalize();
        for paragraph in &mut self.paragraphs {
            paragraph.repair();
        }
    }
}

/// Splits plain text into paragraphs formatted like `like`, with runs in
/// `format`.
pub fn paragraphs_from_text(
    text: &str,
    like: &TextParagraph,
    format: &RunFormat,
) -> Vec<TextParagraph> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n')
        .map(|line| {
            let mut paragraph = TextParagraph {
                runs: Vec::new(),
                ..like.clone()
            };
            if !line.is_empty() {
                paragraph.runs.push(TextRun {
                    text: line.replace('\u{b}', "\n"),
                    format: format.clone(),
                    field: None,
                });
            }
            paragraph.normalize();
            paragraph
        })
        .collect()
}

/// Space between lines or around a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "camelCase")]
pub enum Spacing {
    /// A multiple of the line height: 1.0 is single spacing.
    Lines(f32),
    /// Exactly this many points.
    Points(f32),
}

impl Spacing {
    fn is_valid(self) -> bool {
        match self {
            Spacing::Lines(lines) => lines.is_finite() && (0.0..=132.0).contains(&lines),
            Spacing::Points(points) => points.is_finite() && (0.0..=1584.0).contains(&points),
        }
    }
}

/// What starts a paragraph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Bullet {
    /// No bullet, even where the master's text styles would give one.
    None,
    /// A character, in its own font if it needs one (as Wingdings bullets
    /// do).
    Char {
        char: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
    },
    /// Automatic numbering in one of the [`NUMBER_SCHEMES`], from `start`.
    Numbered { scheme: String, start: u32 },
}

impl Bullet {
    /// The usual round bullet.
    pub fn dot() -> Self {
        Bullet::Char {
            char: "•".into(),
            font: None,
        }
    }

    /// "1.", "2." and so on.
    pub fn numbered() -> Self {
        Bullet::Numbered {
            scheme: "arabicPeriod".into(),
            start: 1,
        }
    }

    fn check(&self) -> Result<(), ShapeError> {
        match self {
            Bullet::None => Ok(()),
            Bullet::Char { char, font } => {
                if char.is_empty() || char.chars().count() > 4 || char.chars().any(char::is_control)
                {
                    return Err(ShapeError::Invalid(
                        "a bullet must be one to four printable characters",
                    ));
                }
                if font.as_ref().is_some_and(|font| font.trim().is_empty()) {
                    return Err(ShapeError::Invalid("a bullet's font must have a name"));
                }
                Ok(())
            }
            Bullet::Numbered { scheme, start } => {
                if !NUMBER_SCHEMES.contains(&scheme.as_str()) {
                    return Err(ShapeError::Invalid("unknown numbering scheme"));
                }
                if !(1..=MAX_NUMBER_START).contains(start) {
                    return Err(ShapeError::Invalid(
                        "a numbered list must start between 1 and 32767",
                    ));
                }
                Ok(())
            }
        }
    }
}

/// A paragraph of text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextParagraph {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<TextRun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// The outline level, 0 to [`MAX_LEVEL`]; deeper levels are indented
    /// further and, in a body placeholder, get the master's bullets for
    /// their level.
    #[serde(skip_serializing_if = "is_zero")]
    pub level: u8,
    /// `None` inherits the bullet of the paragraph's level from the master.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bullet: Option<Bullet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<Spacing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_before: Option<Spacing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space_after: Option<Spacing>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl TextParagraph {
    /// A paragraph of one unformatted run, or no run for empty text.
    pub fn plain(text: &str) -> Self {
        let mut paragraph = TextParagraph::default();
        if !text.is_empty() {
            paragraph.runs.push(TextRun::new(text));
        }
        paragraph.normalize();
        paragraph
    }

    /// The paragraph's text; line breaks are `'\n'`.
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Puts the paragraph in its canonical form: `"\r\n"`, `'\r'` and
    /// vertical tabs become line breaks (`'\n'`); other control characters
    /// but tabs are removed, as XML cannot hold most of them; a field's
    /// line breaks become spaces; empty runs are removed; and neighbouring
    /// runs with the same formatting, neither of them a field, are joined.
    pub fn normalize(&mut self) {
        let mut runs: Vec<TextRun> = Vec::with_capacity(self.runs.len());
        for mut run in std::mem::take(&mut self.runs) {
            run.text = clean_text(&run.text, run.field.is_some());
            if run.text.is_empty() {
                continue;
            }
            match runs.last_mut() {
                Some(last)
                    if last.field.is_none() && run.field.is_none() && last.format == run.format =>
                {
                    last.text.push_str(&run.text);
                }
                _ => runs.push(run),
            }
        }
        self.runs = runs;
    }

    fn check(&self) -> Result<(), ShapeError> {
        if self.level > MAX_LEVEL {
            return Err(ShapeError::Invalid("a paragraph level must be 0 to 8"));
        }
        if let Some(bullet) = &self.bullet {
            bullet.check()?;
        }
        for spacing in [self.line_spacing, self.space_before, self.space_after]
            .into_iter()
            .flatten()
        {
            if !spacing.is_valid() {
                return Err(ShapeError::Invalid("paragraph spacing is out of range"));
            }
        }
        self.runs.iter().try_for_each(TextRun::check)
    }

    fn repair(&mut self) {
        self.level = self.level.min(MAX_LEVEL);
        if self.bullet.as_ref().is_some_and(|b| b.check().is_err()) {
            self.bullet = None;
        }
        for spacing in [
            &mut self.line_spacing,
            &mut self.space_before,
            &mut self.space_after,
        ] {
            if spacing.is_some_and(|s| !s.is_valid()) {
                *spacing = None;
            }
        }
        for run in &mut self.runs {
            run.repair();
        }
        self.normalize();
    }
}

/// Removes what [`TextParagraph::normalize`] removes from a run's text.
fn clean_text(text: &str, field: bool) -> String {
    let text = text.replace("\r\n", "\n");
    text.chars()
        .filter_map(|ch| match ch {
            '\r' | '\u{b}' | '\n' if field => Some(' '),
            '\r' | '\u{b}' => Some('\n'),
            '\n' | '\t' => Some(ch),
            ch if ch.is_control() || !is_xml_char(ch) => None,
            ch => Some(ch),
        })
        .collect()
}

/// Plain text, such as notes or a shape's name, in canonical form:
/// `"\r\n"` and `'\r'` become `'\n'`, and other control characters but
/// tabs (and, if `lines`, line breaks) are removed.
pub fn clean_plain_text(text: &str, lines: bool) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars()
        .filter(|&ch| match ch {
            '\n' => lines,
            '\t' => true,
            ch => !ch.is_control() && is_xml_char(ch),
        })
        .collect()
}

/// Whether XML 1.0 can hold the character, which the PPTX writer needs.
fn is_xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Character formatting. `None` inherits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunFormat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    /// Superscript or subscript.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_align: Option<VerticalAlign>,
    /// Font size in points, [`MIN_FONT_SIZE`] to [`MAX_FONT_SIZE`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Font for Latin and other non-East-Asian text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Font for Chinese, Japanese and Korean text, which PowerPoint sets
    /// apart from the Latin font.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_east_asian: Option<String>,
    /// Hyperlink target, such as a web address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl RunFormat {
    pub fn is_empty(&self) -> bool {
        *self == RunFormat::default()
    }

    fn check(&self) -> Result<(), ShapeError> {
        if let Some(size) = self.size
            && !(size.is_finite() && (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size))
        {
            return Err(ShapeError::Invalid("a font size must be 1 to 4000 points"));
        }
        for font in [&self.font, &self.font_east_asian].into_iter().flatten() {
            if font.trim().is_empty() {
                return Err(ShapeError::Invalid("a font must have a name"));
            }
        }
        if self
            .link
            .as_ref()
            .is_some_and(|link| link.trim().is_empty())
        {
            return Err(ShapeError::Invalid("a link must have a target"));
        }
        Ok(())
    }

    fn repair(&mut self) {
        if let Some(size) = self.size {
            self.size = size
                .is_finite()
                .then(|| size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE));
        }
        for font in [&mut self.font, &mut self.font_east_asian] {
            if font.as_ref().is_some_and(|f| f.trim().is_empty()) {
                *font = None;
            }
        }
        if self.link.as_ref().is_some_and(|l| l.trim().is_empty()) {
            self.link = None;
        }
    }
}

/// A stretch of text in one format. `'\n'` in its text is a line break
/// inside the paragraph, and `'\t'` a tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextRun {
    pub text: String,
    #[serde(skip_serializing_if = "RunFormat::is_empty")]
    pub format: RunFormat,
    /// For a field, which PowerPoint fills in itself, its type, such as
    /// `slidenum` or `datetime1`; the text is what it showed last. A field
    /// holds no line breaks and is never joined with the runs around it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl TextRun {
    /// An unformatted run.
    pub fn new(text: impl Into<String>) -> Self {
        TextRun {
            text: text.into(),
            ..TextRun::default()
        }
    }

    /// A run in the given format.
    pub fn with_format(text: impl Into<String>, format: RunFormat) -> Self {
        TextRun {
            text: text.into(),
            format,
            field: None,
        }
    }

    fn check(&self) -> Result<(), ShapeError> {
        if let Some(field) = &self.field
            && !is_field_type(field)
        {
            return Err(ShapeError::Invalid(
                "a field type must be 1 to 32 ASCII letters, digits or dashes",
            ));
        }
        self.format.check()
    }

    fn repair(&mut self) {
        if self.field.as_deref().is_some_and(|f| !is_field_type(f)) {
            self.field = None;
        }
        self.format.repair();
    }
}

fn is_field_type(field: &str) -> bool {
    (1..=32).contains(&field.len())
        && field
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> RunFormat {
        RunFormat {
            bold: Some(true),
            ..RunFormat::default()
        }
    }

    #[test]
    fn plain_text_becomes_paragraphs() {
        let body = TextBody::from_text("一\r\ntwo\u{b}lines\n\nfour");
        let texts: Vec<String> = body.paragraphs.iter().map(TextParagraph::text).collect();
        assert_eq!(texts, ["一", "two\nlines", "", "four"]);
        assert_eq!(body.plain_text(), "一\ntwo\nlines\n\nfour");
        assert!(body.paragraphs[2].runs.is_empty());
        assert_eq!(TextBody::from_text("").paragraphs.len(), 1);
        assert!(TextBody::from_text("").is_empty());
    }

    #[test]
    fn normalize_joins_and_cleans_runs() {
        let mut paragraph = TextParagraph {
            runs: vec![
                TextRun::new("a\u{1}"),
                TextRun::new(""),
                TextRun::new("b\r\nc"),
                TextRun::with_format("d", bold()),
                TextRun {
                    text: "3\n".into(),
                    field: Some("slidenum".into()),
                    ..TextRun::default()
                },
                TextRun::new("e"),
            ],
            ..TextParagraph::default()
        };
        paragraph.normalize();
        let runs: Vec<&str> = paragraph.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(runs, ["ab\nc", "d", "3 ", "e"]);
    }

    #[test]
    fn check_and_repair_agree() {
        let mut body = TextBody {
            paragraphs: vec![TextParagraph {
                level: 12,
                bullet: Some(Bullet::Numbered {
                    scheme: "nonsense".into(),
                    start: 1,
                }),
                line_spacing: Some(Spacing::Lines(f32::NAN)),
                runs: vec![TextRun::with_format(
                    "x",
                    RunFormat {
                        size: Some(1e9),
                        font: Some(" ".into()),
                        ..RunFormat::default()
                    },
                )],
                ..TextParagraph::default()
            }],
            ..TextBody::default()
        };
        assert!(body.check().is_err());
        body.repair();
        assert_eq!(body.check(), Ok(()));
        let paragraph = &body.paragraphs[0];
        assert_eq!(paragraph.level, MAX_LEVEL);
        assert_eq!(paragraph.bullet, None);
        assert_eq!(paragraph.runs[0].format.size, Some(MAX_FONT_SIZE));
        assert_eq!(paragraph.runs[0].format.font, None);
        assert_eq!(TextBody::default().check(), Ok(()));
        assert!(
            TextBody {
                paragraphs: Vec::new(),
                ..TextBody::default()
            }
            .check()
            .is_err()
        );
        assert_eq!(Bullet::dot().check(), Ok(()));
        assert_eq!(Bullet::numbered().check(), Ok(()));
    }

    #[test]
    fn serde_round_trip() {
        let body = TextBody {
            paragraphs: vec![TextParagraph {
                runs: vec![TextRun::with_format("标题", bold())],
                alignment: Some(Alignment::Center),
                level: 2,
                bullet: Some(Bullet::Char {
                    char: "§".into(),
                    font: Some("Wingdings".into()),
                }),
                line_spacing: Some(Spacing::Lines(1.5)),
                space_before: Some(Spacing::Points(6.0)),
                space_after: None,
            }],
            anchor: Some(VerticalAnchor::Bottom),
            wrap: false,
        };
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(serde_json::from_str::<TextBody>(&json).unwrap(), body);
        let default: TextBody = serde_json::from_str("{}").unwrap();
        assert_eq!(default, TextBody::default());
    }
}
