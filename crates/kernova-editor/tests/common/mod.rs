//! Documents to lay out in tests and benchmarks, the same on every run.

#![allow(dead_code)]

use gpui_kit::{TextSystem, WindowTextSystem};
use kernova_document::{
    Alignment, Document, IMAGE_CHAR, ImageData, ImageFormat, InlineImage, LineSpacing, ListDef,
    ListRef, Paragraph, ParagraphProps, Run, RunProps, StyleId, TableDef,
};
use kernova_editor::fonts::FontBook;
use std::sync::Arc;

/// The platform's real text system, so that text is shaped in the installed
/// fonts as the app shapes it.
pub fn text_system() -> (WindowTextSystem, FontBook) {
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
        gpui_kit::platform::current_text_system(),
    )));
    let fonts = FontBook::new(text_system.all_font_names());
    (text_system, fonts)
}

/// Numbers that look random and are the same on every run (xorshift).
pub struct Numbers(u64);

impl Numbers {
    pub fn new(seed: u64) -> Self {
        Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `limit`, which is more than zero.
    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    pub fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }
}

const CHARACTERS: &str = "的一是在不了有和人这中大为上个国我以要他时来用们生到作地于出就分对成会可主发\
年动同工也能下过子说产种面而方后多定行学法所民得经十三之进着等部度家电力里如水化高自二理起小物现实加量\
都两体制机当使点从业本去把性好应开它合还因由其些然前外天政四日那社义事平形相全表间样与关各重新线内数正\
心反你明看原又么利比或但质气第向道命此变条只没结解问意建月公无系军很情者最立代想已通并提直题党程展五果\
料象员革位入常文总次品式活设及管特件长求老头基资边流路级少图山统接知较将组见计别她手角期根论运农指几";

const WORDS: [&str; 12] = [
    "Kernova", "GPUI", "PDF", "2026", "Office", "Word", "3.14", "layout", "page", "A4", "Unicode",
    "Excel",
];

/// About `count` characters of Chinese, with punctuation and a few Latin
/// words.
pub fn prose(numbers: &mut Numbers, count: usize) -> String {
    let characters: Vec<char> = CHARACTERS.chars().collect();
    let mut text = String::new();
    let mut length = 0;
    let mut until_mark = 6 + numbers.below(16);
    while length < count {
        if numbers.one_in(40) {
            let word = WORDS[numbers.below(WORDS.len())];
            text.push(' ');
            text.push_str(word);
            text.push(' ');
            length += word.len() + 2;
        } else {
            text.push(characters[numbers.below(characters.len())]);
            length += 1;
        }
        until_mark -= 1;
        if until_mark == 0 {
            text.push(if numbers.one_in(3) { '。' } else { '，' });
            length += 1;
            until_mark = 6 + numbers.below(16);
        }
    }
    text.push('。');
    text
}

/// What to put in a long document.
#[derive(Clone, Copy)]
pub struct Long {
    pub characters: usize,
    pub pictures: usize,
    pub tables: usize,
    pub font_size: f32,
    pub line_spacing: LineSpacing,
}

impl Long {
    /// The document the speed targets are for, set like a Chinese official
    /// document: 200,000 characters and 200 pictures on about 500 pages.
    pub const REPORT: Long = Long {
        characters: 200_000,
        pictures: 200,
        tables: 40,
        font_size: 16.0,
        line_spacing: LineSpacing::Exact(28.95),
    };
    /// As many pages of small, close text and many more paragraphs.
    pub const DENSE: Long = Long {
        characters: 640_000,
        pictures: 0,
        tables: 100,
        font_size: 10.5,
        line_spacing: LineSpacing::Multiple(1.0),
    };
}

/// A long document with headings, body text, lists, tables and pictures.
pub fn long_document(what: Long) -> Document {
    let mut numbers = Numbers::new(7);
    let mut builder = Document::builder();
    let bullets = builder.add_list(ListDef::bullet());
    let ordered = builder.add_list(ListDef::ordered(1));
    let body = ParagraphProps {
        alignment: Some(Alignment::Justify),
        first_line_indent: Some(what.font_size * 2.0),
        line_spacing: Some(what.line_spacing),
        ..ParagraphProps::default()
    };
    let run = RunProps {
        font_size: Some(what.font_size),
        ..RunProps::default()
    };
    let mut written = 0;
    let (mut pictures, mut tables) = (0, 0);
    let mut index = 0;
    while written < what.characters {
        index += 1;
        if index % 60 == 1 {
            let title = prose(&mut numbers, 12);
            written += 12;
            builder.push(Paragraph::with_text(title).with_style(StyleId::heading(1)));
            continue;
        }
        if index % 12 == 1 {
            let title = prose(&mut numbers, 10);
            written += 10;
            builder.push(Paragraph::with_text(title).with_style(StyleId::heading(2)));
            continue;
        }
        if index % 20 == 5 {
            let list = if index % 40 == 5 { bullets } else { ordered };
            for item in 0..4 {
                let text = prose(&mut numbers, 24);
                written += 24;
                let level = u8::from(item == 2);
                let mut paragraph = Paragraph::with_text("").with_list(ListRef { list, level });
                paragraph.push(Run::styled(text, run.clone()));
                builder.push(paragraph);
            }
            continue;
        }
        let length = 40 + numbers.below(150);
        let text = prose(&mut numbers, length);
        written += length;
        let mut paragraph = Paragraph::new();
        paragraph.props = body.clone();
        // Some bold words in the middle, as real text has.
        let mut cut = text.len() / 2;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        paragraph.push(Run::styled(&text[..cut], run.clone()));
        let bold = RunProps {
            bold: numbers.one_in(3).then_some(true),
            ..run.clone()
        };
        paragraph.push(Run::styled(&text[cut..], bold));
        builder.push(paragraph);

        let done = written as f32 / what.characters as f32;
        if (pictures as f32) < what.pictures as f32 * done {
            pictures += 1;
            let id = builder.add_image(ImageData::new(ImageFormat::Png, vec![pictures as u8; 64]));
            let image = InlineImage {
                placement: None,
                image: id,
                width: 300.0,
                height: 120.0 + numbers.below(160) as f32,
            };
            let props = RunProps {
                image: Some(Box::new(image)),
                ..RunProps::default()
            };
            let mut paragraph =
                Paragraph::new().with_run(Run::styled(IMAGE_CHAR.to_string(), props));
            paragraph.props.alignment = Some(Alignment::Center);
            builder.push(paragraph);
        }
        if (tables as f32) < what.tables as f32 * done {
            tables += 1;
            push_table(&mut builder, &mut numbers, 6 + tables % 9, 4);
        }
    }
    builder.push(Paragraph::new());
    builder.build()
}

/// Adds a table with a heading row and a few words in each cell.
pub fn push_table(
    builder: &mut kernova_document::DocumentBuilder,
    numbers: &mut Numbers,
    rows: usize,
    columns: usize,
) {
    let mut grid = TableDef::new(rows, columns, 415.0);
    grid.rows[0].header = true;
    let table = builder.add_table(grid.clone());
    for cell in grid.cells(table) {
        let length = 2 + numbers.below(18);
        builder.push(Paragraph::with_text(prose(numbers, length)).with_cell(cell));
    }
}
