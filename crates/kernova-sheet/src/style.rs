//! Cell styles, kept once in the workbook and shared by id.

use kernova_document::Color;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A style's place in [`Workbook::styles`](crate::Workbook::styles). Style
/// 0 is the default style, which every workbook has.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct StyleId(pub u32);

impl StyleId {
    pub const DEFAULT: StyleId = StyleId(0);

    pub fn is_default(&self) -> bool {
        self.0 == 0
    }
}

impl fmt::Display for StyleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "st{}", self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HAlign {
    /// Text to the left, numbers to the right, logical values and errors
    /// centred, as Excel does.
    #[default]
    General,
    Left,
    Center,
    Right,
    Fill,
    Justify,
    CenterAcross,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VAlign {
    Top,
    Center,
    /// Excel's default.
    #[default]
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BorderKind {
    #[default]
    Thin,
    Medium,
    Thick,
    Dashed,
    Dotted,
    Double,
}

/// One side of a cell's border.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BorderLine {
    pub kind: BorderKind,
    /// `None` is automatic: black.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl BorderLine {
    pub const THIN: BorderLine = BorderLine {
        kind: BorderKind::Thin,
        color: None,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Borders {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<BorderLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<BorderLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<BorderLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<BorderLine>,
}

impl Borders {
    /// Thin lines on all four sides.
    pub fn all_thin() -> Self {
        Borders {
            left: Some(BorderLine::THIN),
            right: Some(BorderLine::THIN),
            top: Some(BorderLine::THIN),
            bottom: Some(BorderLine::THIN),
        }
    }

    pub fn is_none(&self) -> bool {
        *self == Borders::default()
    }
}

/// The font Excel uses when a style names none.
pub const DEFAULT_FONT: &str = "Calibri";
/// The font size Excel uses when a style gives none, in points.
pub const DEFAULT_FONT_SIZE: f32 = 11.0;

/// How a cell looks. Fields left as their defaults are Excel's: the
/// General number format, 11 point Calibri, black, no fill, aligned by
/// value, at the bottom.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CellStyle {
    /// An Excel number format code, such as `0.00` or `yyyy-mm-dd`.
    /// `None` is General.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// In points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    pub h_align: HAlign,
    pub v_align: VAlign,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    #[serde(skip_serializing_if = "Borders::is_none")]
    pub borders: Borders,
    /// The cell format of the Excel file the workbook came from that this
    /// style started as, by its place there, when that format holds more
    /// than Kernova reads: a theme's colour, text at an angle, a locked
    /// cell. A style made from this one keeps it, so that saving changes
    /// that format instead of starting from nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_format: Option<u32>,
}

impl CellStyle {
    /// The number format code, `General` when none is set.
    pub fn format_code(&self) -> &str {
        self.number_format.as_deref().unwrap_or("General")
    }

    /// Whether the style is the default, so a cell need not name it.
    pub fn is_default(&self) -> bool {
        *self == CellStyle::default()
    }

    /// Whether both look the same, whatever format of a file they started
    /// as.
    pub fn looks_like(&self, other: &CellStyle) -> bool {
        let mut other = other.clone();
        other.file_format = self.file_format;
        *self == other
    }

    /// The same style with a number format, `General` meaning none.
    pub fn with_format(mut self, code: &str) -> Self {
        self.number_format =
            (!code.is_empty() && !code.eq_ignore_ascii_case("general")).then(|| code.to_owned());
        self
    }

    /// Whether the style can be kept: sizes in range, numbers finite.
    pub(crate) fn repaired(mut self) -> Self {
        if let Some(size) = self.font_size {
            self.font_size = (size.is_finite() && size > 0.0).then(|| size.clamp(1.0, 409.0));
        }
        if self
            .number_format
            .as_deref()
            .is_some_and(|code| code.is_empty() || code.eq_ignore_ascii_case("general"))
        {
            self.number_format = None;
        }
        if let Some(code) = &mut self.number_format {
            code.truncate(code.char_indices().nth(255).map_or(code.len(), |(i, _)| i));
        }
        self
    }
}
