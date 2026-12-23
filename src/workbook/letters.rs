//! How wide the letters in cells are, and the fonts they are drawn in: a
//! font this computer does not have is stood in for by one like it, as in
//! documents, so that text takes about the room it takes in Excel and bold
//! shows.

use gpui_kit::*;
use kernova_editor::breaking::is_east_asian;
use kernova_editor::fonts::FontBook;
use kernova_sheet::format::general_in;
use kernova_sheet::{CellStyle, DEFAULT_FONT, DEFAULT_FONT_SIZE, Workbook};
use std::cell::RefCell;
use std::collections::HashMap;

/// A style's text size in logical pixels.
pub(super) fn text_size(style: &CellStyle) -> f32 {
    style.font_size.unwrap_or(DEFAULT_FONT_SIZE) * 96. / 72.
}

pub(super) fn has_chinese(text: &str) -> bool {
    text.chars().any(is_east_asian)
}

/// A font by its family, and whether it is bold and italic.
type Face = (SharedString, bool, bool);

#[derive(Default)]
pub(super) struct Letters {
    /// The fonts this computer has; not known in some tests.
    fonts: Option<FontBook>,
    /// How wide a character is at size 1.
    widths: RefCell<HashMap<(Face, char), f32>>,
}

impl Letters {
    pub(super) fn of(window: &Window) -> Self {
        Letters {
            fonts: Some(FontBook::new(window.text_system().all_font_names())),
            ..Letters::default()
        }
    }

    /// The font of cells whose style names none.
    pub(super) fn usual(&self) -> SharedString {
        match &self.fonts {
            None => DEFAULT_FONT.into(),
            Some(fonts) => fonts.latin(Some(DEFAULT_FONT)),
        }
    }

    /// The font a style's text is drawn in, `None` for the usual. One of
    /// the theme's is two fonts: text with Chinese in it takes the second,
    /// as a cell is drawn in one.
    pub(super) fn family(
        &self,
        workbook: &Workbook,
        style: &CellStyle,
        chinese: bool,
    ) -> Option<SharedString> {
        style.font.as_ref()?;
        let (latin, other) = workbook.fonts_of(style);
        let other = other.filter(|name| chinese && !name.is_empty());
        let wanted = other.unwrap_or(latin);
        Some(match &self.fonts {
            None => wanted.to_owned().into(),
            Some(fonts) if chinese => fonts.east_asian(Some(wanted)),
            Some(fonts) => fonts.latin(Some(wanted)),
        })
    }

    /// The run a style's text is drawn in.
    fn run(&self, workbook: &Workbook, text: &str, style: &CellStyle) -> TextRun {
        let family = self.family(workbook, style, has_chinese(text));
        let family = family.unwrap_or_else(|| self.usual());
        TextRun {
            len: text.len(),
            font: font_of(&(family, style.bold, style.italic)),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }

    /// About how wide a text is, letter by letter, to find the widest of
    /// many without laying each of them out. `None` where there are no
    /// fonts to ask.
    pub(super) fn about(
        &self,
        workbook: &Workbook,
        text: &str,
        style: &CellStyle,
        cx: &App,
    ) -> Option<f32> {
        let family = self.family(workbook, style, has_chinese(text));
        let family = family.unwrap_or_else(|| self.usual());
        let face = (family, style.bold, style.italic);
        let mut font = None;
        let mut widths = self.widths.borrow_mut();
        let mut width = 0.;
        for letter in text.chars() {
            let key = (face.clone(), letter);
            let known = widths.get(&key).copied();
            let one = match known {
                Some(one) => one,
                None => {
                    const SIZE: Pixels = px(100.);
                    let fonts = cx.text_system();
                    let id = *font.get_or_insert_with(|| fonts.resolve_font(&font_of(&face)));
                    // A letter the font has not is drawn in another; about
                    // as wide as it is high if it is Chinese.
                    let advance = fonts.advance(id, SIZE, letter).ok();
                    let one = match advance {
                        Some(advance) if advance.width > px(0.) => advance.width / SIZE,
                        _ if is_east_asian(letter) => 1.,
                        _ => return None,
                    };
                    widths.insert(key, one);
                    one
                }
            };
            width += one;
        }
        Some(width * text_size(style))
    }

    /// How wide `text` is on one line in a style's font, in logical pixels
    /// at 100%.
    pub(super) fn width(
        &self,
        window: &mut Window,
        workbook: &Workbook,
        text: &str,
        style: &CellStyle,
    ) -> f32 {
        let line = text.replace(['\n', '\r'], " ");
        let run = self.run(workbook, &line, style);
        let size = px(text_size(style));
        let laid = window.text_system().layout_line(&line, size, &[run], None);
        f32::from(laid.width)
    }

    /// How many lines `text` takes wrapped to `room` pixels.
    pub(super) fn lines(
        &self,
        window: &mut Window,
        workbook: &Workbook,
        text: &str,
        style: &CellStyle,
        room: f32,
    ) -> usize {
        let run = self.run(workbook, text, style);
        let text = SharedString::from(text.to_owned());
        let size = px(text_size(style));
        let shaped = window
            .text_system()
            .shape_text(text, size, &[run], Some(px(room)), None);
        shaped.map_or(1, |lines| {
            let lines = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
            lines.sum::<usize>().max(1)
        })
    }

    /// A number in 常规 as `room` pixels have room for it: with fewer
    /// decimals than it could show, or in powers of ten. `None` if it needs
    /// no less than `full`, or not even that fits.
    pub(super) fn narrowed(
        &self,
        workbook: &Workbook,
        (number, full): (f64, &str),
        style: &CellStyle,
        room: f32,
        cx: &App,
    ) -> Option<String> {
        let fits = |text: &str| {
            let width = self.about(workbook, text, style, cx)?;
            Some(width <= room)
        };
        if fits(full)? {
            return None;
        }
        let texts = (1..full.len())
            .rev()
            .map_while(|most| general_in(number, most));
        let mut texts = texts.filter(|text| fits(text) == Some(true));
        texts.next()
    }
}

fn font_of((family, bold, italic): &Face) -> Font {
    let mut font = font(family.clone());
    let fallbacks = neo_look::CJK_FALLBACKS.iter().map(|it| it.to_string());
    font.fallbacks = Some(FontFallbacks::from_fonts(fallbacks.collect()));
    if *bold {
        font.weight = FontWeight::BOLD;
    }
    if *italic {
        font.style = FontStyle::Italic;
    }
    font
}

#[cfg(test)]
mod tests {
    use super::{CellStyle, FontBook, Letters, Workbook};

    #[test]
    fn fonts_that_are_not_there_are_stood_in_for() {
        // With one that each system falls back on.
        let names = [
            "Carlito",
            "Noto Sans CJK SC",
            "DejaVu Sans",
            "Segoe UI",
            "Helvetica",
        ];
        let letters = Letters {
            fonts: Some(FontBook::new(names.map(str::to_owned))),
            ..Letters::default()
        };
        let workbook = Workbook::new();
        let family = |font: &str, chinese| {
            let style = CellStyle {
                font: Some(font.to_owned()),
                ..CellStyle::default()
            };
            letters.family(&workbook, &style, chinese).unwrap()
        };
        assert_eq!(family("Calibri", false), "Carlito");
        assert_eq!(family("Carlito", false), "Carlito");
        assert_eq!(family("等线", true), "Noto Sans CJK SC");
        assert_eq!(letters.usual(), "Carlito");
        // One nobody knows is drawn in one there is, or bold would not show.
        assert!(names.contains(&&*family("Nobody Sans", false)));
        assert_eq!(
            letters.family(&workbook, &CellStyle::default(), false),
            None
        );
    }
}
