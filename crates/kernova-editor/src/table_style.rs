//! How a table's style draws it: the fill of each row, the colour and
//! weight of its text, and which of its cells' edges have lines.
//!
//! Styles are PowerPoint's own, named by the GUID a file gives them, and
//! are written here as a table of what each part takes, after the
//! definitions Office writes (as LibreOffice's `predefined-table-styles`
//! has them), not as a branch for each style. A style Kernova does not
//! know yet is drawn as PowerPoint's default, "Medium Style 2 - Accent 1",
//! and keeps its own id in the file.

use kernova_drawing::canvas::{Canvas, Stroke};
use kernova_drawing::{Path, Rgba};
use kernova_slides::{
    BAND_TINT, Color, LIGHT_BAND_TINT, Outline, Share, Table, Theme, ThemeSlot, tint,
};

/// "Table Grid": no fills, thin lines round every cell.
pub(crate) const TABLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

/// The colour a part of a style names.
#[derive(Clone, Copy, Debug)]
enum Ink {
    /// One of the theme's colours.
    Slot(ThemeSlot),
    /// The style's accent, or what it takes where it names none.
    Accent,
}

/// A part's fill: its colour, made lighter, or see-through.
#[derive(Clone, Copy, Debug)]
struct Paint {
    ink: Ink,
    /// How much of the colour is left, mixed with white in linear light.
    tint: Option<f32>,
    /// How opaque it is.
    alpha: Option<f32>,
}

const fn plain(ink: Ink) -> Paint {
    Paint {
        ink,
        tint: None,
        alpha: None,
    }
}

/// Where lines go: round the table, between its rows and its columns, and
/// under the header row.
#[derive(Clone, Copy, Debug)]
struct Lines {
    ink: Ink,
    width: i64,
    /// The table's top and bottom edges.
    top_and_bottom: bool,
    /// Its left and right edges.
    sides: bool,
    /// Between rows, and between columns.
    across: bool,
    down: bool,
    /// Under the header row, when the table has one.
    under_header: bool,
}

/// What a style gives each part of a table that Kernova keeps apart: the
/// table as a whole, the banded rows and the header row.
#[derive(Clone, Copy, Debug)]
struct Definition {
    /// The colour a style of this kind takes where it names no accent.
    plain_accent: ThemeSlot,
    fill: Option<Paint>,
    band: Option<Paint>,
    header_fill: Option<Paint>,
    text: Ink,
    header_text: Ink,
    header_bold: bool,
    lines: Option<Lines>,
}

/// "No Style, No Grid", and a table with no style: nothing but its text.
const NO_STYLE: Definition = Definition {
    plain_accent: ThemeSlot::Text1,
    fill: None,
    band: None,
    header_fill: None,
    text: Ink::Slot(ThemeSlot::Text1),
    header_text: Ink::Slot(ThemeSlot::Text1),
    header_bold: false,
    lines: None,
};

/// "Table Grid".
const GRID: Definition = Definition {
    lines: Some(Lines {
        ink: Ink::Slot(ThemeSlot::Text1),
        width: 6_350,
        top_and_bottom: true,
        sides: true,
        across: true,
        down: true,
        under_header: true,
    }),
    ..NO_STYLE
};

/// "Medium Style 2": the accent's light tints, banded a little darker, a
/// header row in the accent itself under light text, and light lines
/// between every cell.
const MEDIUM_2: Definition = Definition {
    plain_accent: ThemeSlot::Dark1,
    fill: Some(Paint {
        ink: Ink::Accent,
        tint: Some(LIGHT_BAND_TINT),
        alpha: None,
    }),
    band: Some(Paint {
        ink: Ink::Accent,
        tint: Some(BAND_TINT),
        alpha: None,
    }),
    header_fill: Some(plain(Ink::Accent)),
    text: Ink::Slot(ThemeSlot::Dark1),
    header_text: Ink::Slot(ThemeSlot::Light1),
    header_bold: true,
    lines: Some(Lines {
        ink: Ink::Slot(ThemeSlot::Light1),
        width: 12_700,
        top_and_bottom: true,
        sides: true,
        across: true,
        down: true,
        under_header: true,
    }),
};

/// "Light Style 1": no fill but the banded rows' accent at a fifth of its
/// strength, text in the page's text colour, and accent lines over and
/// under the table and under its header. On a dark slide it is light text
/// on rows a little lighter than the slide.
const LIGHT_1: Definition = Definition {
    plain_accent: ThemeSlot::Text1,
    fill: None,
    band: Some(Paint {
        ink: Ink::Accent,
        tint: None,
        alpha: Some(0.2),
    }),
    header_fill: None,
    text: Ink::Slot(ThemeSlot::Text1),
    header_text: Ink::Slot(ThemeSlot::Text1),
    header_bold: true,
    lines: Some(Lines {
        ink: Ink::Accent,
        width: 12_700,
        top_and_bottom: true,
        sides: false,
        across: false,
        down: false,
        under_header: true,
    }),
};

const ACCENTS: [ThemeSlot; 6] = [
    ThemeSlot::Accent1,
    ThemeSlot::Accent2,
    ThemeSlot::Accent3,
    ThemeSlot::Accent4,
    ThemeSlot::Accent5,
    ThemeSlot::Accent6,
];

/// The styles Kernova knows, by their ids: the kind, and its accent from
/// 1 to 6, or 0 for none.
const STYLES: [(&str, Definition, usize); 16] = [
    ("{2D5ABB26-0587-4C30-8999-92F81FD0307C}", NO_STYLE, 0),
    (TABLE_GRID, GRID, 0),
    ("{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}", MEDIUM_2, 0),
    ("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", MEDIUM_2, 1),
    ("{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}", MEDIUM_2, 2),
    ("{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}", MEDIUM_2, 3),
    ("{00A15C55-8517-42AA-B614-E9B94910E393}", MEDIUM_2, 4),
    ("{7DF18680-E054-41AD-8BC1-D1AEF772440D}", MEDIUM_2, 5),
    ("{93296810-A885-4BE3-A3E7-6D5BEEA58F35}", MEDIUM_2, 6),
    ("{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}", LIGHT_1, 0),
    ("{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}", LIGHT_1, 1),
    ("{0E3FDE45-AF77-4B5C-9715-49D594BDF05E}", LIGHT_1, 2),
    ("{C083E6E3-FA7D-4D7B-A595-EF9225AFEA82}", LIGHT_1, 3),
    ("{D27102A9-8310-4765-A935-A1911B00CA55}", LIGHT_1, 4),
    ("{5FD0F851-EC5A-4D38-B0AD-8093EC10F338}", LIGHT_1, 5),
    ("{68D230F3-CF80-4859-8CE7-A43EE81993B5}", LIGHT_1, 6),
];

/// What a table's style gives its rows, text and lines, worked out for
/// the theme.
pub(crate) struct TableLook {
    header_row: bool,
    banded: bool,
    fill: Option<Color>,
    band: Option<Color>,
    header_fill: Option<Color>,
    text: Color,
    header_text: Color,
    header_bold: bool,
    lines: Option<(Lines, Outline)>,
}

impl TableLook {
    pub(crate) fn of(theme: &Theme, table: &Table) -> Self {
        let (definition, accent) = match table.style.as_deref() {
            None => (NO_STYLE, 0),
            Some(id) => STYLES
                .iter()
                .find(|(each, _, _)| each.eq_ignore_ascii_case(id))
                .map_or((MEDIUM_2, 1), |(_, definition, accent)| {
                    (*definition, *accent)
                }),
        };
        let palette = theme.palette();
        let accent = match accent {
            0 => definition.plain_accent,
            n => ACCENTS[n - 1],
        };
        let ink = |ink: Ink| {
            let slot = match ink {
                Ink::Slot(slot) => slot,
                Ink::Accent => accent,
            };
            Color::theme(slot).resolved(&palette).fixed()
        };
        let paint = |paint: Option<Paint>| {
            paint.map(|paint| {
                let mut color = ink(paint.ink);
                if let Some(amount) = paint.tint {
                    color = tint(color, amount);
                }
                if let Some(alpha) = paint.alpha {
                    color = color.with_alpha(Share::of(f64::from(alpha)));
                }
                color
            })
        };
        TableLook {
            header_row: table.first_row,
            banded: table.band_rows,
            fill: paint(definition.fill),
            band: paint(definition.band),
            header_fill: paint(definition.header_fill),
            text: ink(definition.text),
            header_text: ink(definition.header_text),
            header_bold: definition.header_bold,
            lines: definition.lines.map(|lines| {
                let outline = Outline::new(ink(lines.ink), lines.width);
                (lines, outline)
            }),
        }
    }

    /// Whether `row` is the header row.
    pub(crate) fn header(&self, row: usize) -> bool {
        self.header_row && row == 0
    }

    /// The fill the style gives `row`, if any.
    pub(crate) fn fill(&self, row: usize) -> Option<Color> {
        if self.header(row) {
            return self.header_fill.or(self.fill);
        }
        let body_row = row - usize::from(self.header_row);
        if self.banded && body_row.is_multiple_of(2) {
            self.band.or(self.fill)
        } else {
            self.fill
        }
    }

    /// The colour and boldness of text the style formats in `row`.
    pub(crate) fn text(&self, row: usize) -> (Color, bool) {
        if self.header(row) {
            (self.header_text, self.header_bold)
        } else {
            (self.text, false)
        }
    }

    /// Strokes the lines of the cell at `bounds`, which takes rows `rows`
    /// and columns `columns` of a table `size` rows by columns large.
    pub(crate) fn stroke_cell(
        &self,
        canvas: &mut dyn Canvas,
        (x, y, w, h): (f32, f32, f32, f32),
        (rows, columns): (std::ops::Range<usize>, std::ops::Range<usize>),
        size: (usize, usize),
    ) {
        let Some((lines, outline)) = &self.lines else {
            return;
        };
        let Some(color) = outline.color() else {
            return;
        };
        let width = kernova_drawing::line::width(outline);
        let stroke = Stroke {
            join: outline.join,
            dashes: outline.dash.lengths().iter().map(|l| l * width).collect(),
            ..Stroke::new(width)
        };
        let paint = Rgba::from(color).into();
        let under_header = |at: usize| self.header_row && at == 1;
        let edge = |at: usize, last: usize, outer: bool, inner: bool, header: bool| {
            if at == 0 || at == last {
                outer
            } else if header {
                lines.under_header || inner
            } else {
                inner
            }
        };
        let top = edge(
            rows.start,
            size.0,
            lines.top_and_bottom,
            lines.across,
            under_header(rows.start),
        );
        let bottom = edge(
            rows.end,
            size.0,
            lines.top_and_bottom,
            lines.across,
            under_header(rows.end),
        );
        let left = edge(columns.start, size.1, lines.sides, lines.down, false);
        let right = edge(columns.end, size.1, lines.sides, lines.down, false);
        // All four sides as one path, as before, so corners join.
        if top && bottom && left && right {
            let rect = kernova_drawing::Rect::new(x, y, w, h);
            canvas.stroke(&Path::rect(rect), &stroke, &paint);
            return;
        }
        let mut segment = |from: (f32, f32), to: (f32, f32)| {
            let mut path = Path::new();
            path.move_to(from.0, from.1);
            path.line_to(to.0, to.1);
            canvas.stroke(&path, &stroke, &paint);
        };
        if top {
            segment((x, y), (x + w, y));
        }
        if bottom {
            segment((x, y + h), (x + w, y + h));
        }
        if left {
            segment((x, y), (x, y + h));
        }
        if right {
            segment((x + w, y), (x + w, y + h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_slides::DEFAULT_TABLE_STYLE;

    fn table(style: Option<&str>) -> Table {
        let mut table = Table::new(3, 2, 100, 100);
        table.style = style.map(Into::into);
        table
    }

    #[test]
    fn the_default_style_fills_with_the_accent_and_its_tints() {
        let theme = Theme::default();
        let look = TableLook::of(&theme, &table(Some(DEFAULT_TABLE_STYLE)));
        let accent = theme.accent1();
        assert_eq!(look.fill(0), Some(accent));
        assert_eq!(look.fill(1), Some(tint(accent, BAND_TINT)));
        assert_eq!(look.fill(2), Some(tint(accent, LIGHT_BAND_TINT)));
        assert_eq!(look.text(0), (theme.colors.light1, true));
        // A style Kernova does not know draws as the default.
        let unknown = TableLook::of(
            &theme,
            &table(Some("{00000000-0000-0000-0000-000000000000}")),
        );
        assert_eq!(unknown.fill(0), Some(accent));
    }

    #[test]
    fn light_style_1_takes_the_pages_text_and_see_through_bands() {
        let night = Theme {
            dark: true,
            ..Theme::default()
        };
        let look = TableLook::of(
            &night,
            &table(Some("{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}")),
        );
        assert_eq!(look.fill(0), None);
        assert_eq!(look.fill(2), None);
        let band = look.fill(1).expect("a band");
        assert_eq!(band.to_hex(), night.accent1().to_hex());
        assert!((band.alpha().fraction() - 0.2).abs() < 1e-3);
        // Light text on a dark slide.
        assert_eq!(look.text(1).0.to_hex(), night.colors.light1.to_hex());
        assert_eq!(look.text(0), (look.text(1).0, true));
    }
}
