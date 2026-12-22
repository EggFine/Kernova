//! Random texts and changes to them, for tests that hold two ways of doing
//! the same thing against each other.

use crate::text::{Bullet, RunFormat, TextParagraph, TextRun};
use kernova_document::{Alignment, Color};
use kernova_theme::ThemeSlot;

/// A small pseudo-random sequence, the same for a seed every time.
pub(crate) struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % u64::from(n)) as u32
    }

    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    pub fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u32) as usize]
    }

    fn color(&mut self) -> Color {
        match self.below(3) {
            0 => Color::theme(*self.one(&[ThemeSlot::Accent1, ThemeSlot::Text1])),
            _ => Color::rgb(200, 0, self.below(3) as u8),
        }
    }

    pub fn text(&mut self) -> &'static str {
        self.one(&["", "ab", "你好", "x y", "，", "one two", "a\nb", "é"])
    }

    fn format(&mut self) -> RunFormat {
        RunFormat {
            bold: self.one(&[None, Some(true), Some(false)]).to_owned(),
            size: self.one(&[None, Some(12.0), Some(40.0)]).to_owned(),
            color: self.chance(30).then(|| self.color()),
            ..RunFormat::default()
        }
    }

    pub fn paragraph(&mut self) -> TextParagraph {
        let runs = (0..self.below(4)).map(|_| {
            let field = self
                .chance(15)
                .then(|| (*self.one(&["slidenum", "datetime1"])).into());
            TextRun {
                text: match &field {
                    Some(_) => self.one(&["1", "二"]).to_string(),
                    None => self.text().to_owned(),
                },
                format: self.format(),
                field,
            }
        });
        let mut paragraph = TextParagraph {
            runs: runs.collect(),
            level: self.below(2) as u8,
            alignment: *self.one(&[None, Some(Alignment::Center)]),
            bullet: self
                .one(&[None, Some(Bullet::dot()), Some(Bullet::None)])
                .clone(),
            ..TextParagraph::default()
        };
        paragraph.normalize();
        paragraph
    }

    pub fn paragraphs(&mut self) -> Vec<TextParagraph> {
        (0..=self.below(3)).map(|_| self.paragraph()).collect()
    }
}

/// Changes a text a little, as typing, Enter, Backspace and a format button
/// do, or gives it anew.
pub(crate) fn change_text(paragraphs: &mut Vec<TextParagraph>, rng: &mut Rng) {
    let at = rng.below(paragraphs.len() as u32) as usize;
    let new = rng.paragraph();
    let text = rng.text();
    match rng.below(9) {
        0 => *paragraphs = rng.paragraphs(),
        1 => paragraphs.insert(at, new),
        2 if paragraphs.len() > 1 => drop(paragraphs.remove(at)),
        3 => {
            // Enter in the middle of a paragraph.
            let mut rest = paragraphs[at].clone();
            let half = rest.runs.len() / 2;
            paragraphs[at].runs.truncate(half);
            rest.runs.drain(..half);
            paragraphs.insert(at + 1, rest);
        }
        4 if at + 1 < paragraphs.len() => {
            let next = paragraphs.remove(at + 1);
            paragraphs[at].runs.extend(next.runs);
        }
        5 => paragraphs[at].level = rng.below(3) as u8,
        6 => {
            let format = rng.format();
            for run in &mut paragraphs[at].runs {
                run.format = format.clone();
            }
        }
        7 => paragraphs[at].runs.extend(new.runs),
        _ => {
            let runs = &mut paragraphs[at].runs;
            match runs.first_mut().filter(|run| run.field.is_none()) {
                Some(run) if rng.chance(50) => run.text.insert_str(0, text),
                Some(run) => drop(run.text.pop()),
                None => runs.insert(0, TextRun::new(text)),
            }
        }
    }
    paragraphs.iter_mut().for_each(TextParagraph::normalize);
}

/// The seeds a random test runs with: `count` of them, or as many as
/// `KERNOVA_SEEDS` says, from `KERNOVA_FIRST_SEED` on.
pub(crate) fn seeds(count: u64) -> std::ops::Range<u64> {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = number("KERNOVA_FIRST_SEED").unwrap_or(1);
    first..first + number("KERNOVA_SEEDS").unwrap_or(count)
}
