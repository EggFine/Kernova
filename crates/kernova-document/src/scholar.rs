//! Semantic content carried by a run. Plain text remains available to
//! search, copy and text-only formats.
mod equation;
use crate::RunProps;
pub use equation::{DEPTH, Delimiters, Equation, Operator, SIDE};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    Equation(Box<Equation>),
    Fraction {
        top: String,
        bottom: String,
    },
    Radical(String),
    Power {
        base: String,
        exponent: String,
    },
    Reference {
        author: String,
        title: String,
        year: String,
    },
    Note {
        end: bool,
        spans: Vec<NoteSpan>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NoteSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}
impl NoteSpan {
    /// The small editor uses Markdown markers and backslash escapes.
    pub fn parse(text: &str) -> Vec<Self> {
        let mut pieces = vec![];
        let mut style = Self::default();
        let mut input = text;
        while !input.is_empty() {
            if input.starts_with("**") || input.starts_with("__") || input.starts_with('*') {
                if !style.text.is_empty() {
                    pieces.push(style.clone());
                    style.text.clear();
                }
                if let Some(rest) = input.strip_prefix("**") {
                    style.bold = !style.bold;
                    input = rest;
                } else if let Some(rest) = input.strip_prefix("__") {
                    style.underline = !style.underline;
                    input = rest;
                } else {
                    style.italic = !style.italic;
                    input = &input[1..];
                }
            } else {
                if input.starts_with('\\') && input.len() > 1 {
                    input = &input[1..]
                }
                let ch = input.chars().next().unwrap();
                style.text.push(ch);
                input = &input[ch.len_utf8()..];
            }
        }
        if !style.text.is_empty() {
            pieces.push(style)
        }
        pieces
    }
    pub fn markup(&self) -> String {
        let mut s = String::new();
        if self.underline {
            s.push_str("__")
        }
        if self.bold {
            s.push_str("**")
        }
        if self.italic {
            s.push('*')
        }
        let mut text = s.clone();
        for ch in self.text.chars() {
            if matches!(ch, '*' | '_' | '\\') {
                text.push('\\')
            }
            text.push(ch)
        }
        text.extend(s.chars().rev());
        text
    }
}
impl Content {
    pub fn label(&self, number: usize) -> String {
        match self {
            Self::Equation(expr) => expr.tex(),
            Self::Fraction { top, bottom } => format!("{top}/{bottom}"),
            Self::Radical(text) => format!("√({text})"),
            Self::Power { base, exponent } => format!("{base}{exponent}"),
            Self::Reference { author, year, .. } => format!("（{author}，{year}）"),
            Self::Note { end: true, .. } => crate::NumberFormat::LowerRoman.write(number as u32),
            Self::Note { end: false, .. } => number.to_string(),
        }
    }
    pub fn reference(&self) -> Option<String> {
        if let Self::Reference {
            author,
            title,
            year,
        } = self
        {
            Some(format!("{author}. {title}. {year}."))
        } else {
            None
        }
    }
}
impl RunProps {
    pub fn content(&self) -> Option<&Content> {
        self.typography.as_ref()?.content.as_ref()
    }
}
