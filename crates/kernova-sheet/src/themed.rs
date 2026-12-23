//! Keeping colours that follow the theme looking as the theme has them.
//!
//! A [`Color`] of the theme carries what it looks like, which the grid and
//! the exports go by. Whatever puts such a colour into the workbook, or
//! changes the theme, makes it look right here, so that it always does.

use crate::{CellStyle, DEFAULT_FONT, Sheet, SheetSetting, Step, Workbook};
use kernova_theme::{Color, Theme, ThemeFonts};

impl CellStyle {
    fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        self.color.iter_mut().for_each(&mut *f);
        self.fill.iter_mut().for_each(&mut *f);
        let borders = &mut self.borders;
        for line in [
            &mut borders.left,
            &mut borders.right,
            &mut borders.top,
            &mut borders.bottom,
        ] {
            if let Some(color) = line.as_mut().and_then(|line| line.color.as_mut()) {
                f(color);
            }
        }
    }
}

impl Sheet {
    fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        self.props.tab_color.iter_mut().for_each(&mut *f);
        for object in self.objects.0.values_mut() {
            object.each_color(f);
        }
        for note in self.props.notes.values_mut() {
            note.text.each_color(f);
        }
    }
}

impl Workbook {
    /// The theme: the colours and fonts that styles can follow.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The fonts text in a style shows in: the one for Latin text, and the
    /// one for Chinese where that is another.
    pub fn fonts_of<'a>(&'a self, style: &'a CellStyle) -> (&'a str, Option<&'a str>) {
        let fonts = &self.theme.fonts;
        match style.font.as_deref() {
            None => (DEFAULT_FONT, None),
            Some(ThemeFonts::HEADING_LATIN) => {
                (&fonts.heading.latin, Some(&fonts.heading.east_asian))
            }
            Some(ThemeFonts::BODY_LATIN) => (&fonts.body.latin, Some(&fonts.body.east_asian)),
            Some(name) => (fonts.resolve(name), None),
        }
    }

    /// Makes every colour that follows the theme look as in this one.
    pub(crate) fn resolve_colors(&mut self) {
        let palette = self.theme.palette();
        let mut resolve = |color: &mut Color| *color = color.resolved(&palette);
        for style in &mut self.styles {
            style.each_color(&mut resolve);
        }
        for sheet in &mut self.sheets {
            sheet.each_color(&mut resolve);
        }
    }

    /// Makes the colours right that a step put in or changed.
    pub(crate) fn resolve_colors_of(&mut self, step: &Step) {
        let changed = match step {
            Step::SetTheme { .. } => return self.resolve_colors(),
            Step::AddStyle { id, .. } => {
                let palette = self.theme.palette();
                if let Some(style) = self.styles.get_mut(id.0 as usize) {
                    style.each_color(&mut |color| *color = color.resolved(&palette));
                }
                return;
            }
            Step::Sheets(list) => &list.added,
            Step::Object {
                sheet,
                new: Some(object),
                ..
            } => {
                return self.resolve_colors_of_object(*sheet, object.id);
            }
            Step::SetObject { sheet, object, .. } | Step::ObjectText { sheet, object, .. } => {
                return self.resolve_colors_of_object(*sheet, *object);
            }
            Step::Set {
                sheet,
                new: SheetSetting::TabColor(Some(_)) | SheetSetting::Note(_, Some(_)),
                ..
            } => return self.resolve_colors_of_sheet(*sheet),
            _ => return,
        };
        for sheet in changed {
            self.resolve_colors_of_sheet(sheet.id);
        }
    }

    fn resolve_colors_of_object(&mut self, sheet: crate::SheetId, id: crate::ObjectId) {
        let palette = self.theme.palette();
        let index = self.index_of(sheet);
        let there = index.and_then(|index| self.sheets[index].objects.0.get_mut(&id));
        if let Some(object) = there {
            object.each_color(&mut |color| *color = color.resolved(&palette));
        }
    }

    fn resolve_colors_of_sheet(&mut self, id: crate::SheetId) {
        let palette = self.theme.palette();
        for sheet in self.sheets.iter_mut().filter(|sheet| sheet.id == id) {
            sheet.each_color(&mut |color| *color = color.resolved(&palette));
        }
    }

    /// The oldest version of Kernova's file format that can hold the
    /// workbook whole: 1, or 2 for a theme, colours and fonts that follow
    /// it, objects over the cells, comments, notes, and a first style that is
    /// not the plain one, as Excel files have it: older versions take the
    /// first for the usual one and refuse the file otherwise.
    pub fn format_version(&self) -> u32 {
        let mut is_new = !self.theme.is_default()
            || !self.styles[0].is_default()
            || self.sheets.iter().any(|sheet| {
                let props = &sheet.props;
                !(sheet.objects.is_empty() && props.comments.is_empty() && props.notes.is_empty())
            });
        let mut note = |color: &mut Color| is_new |= !color.is_plain();
        for style in &self.styles {
            style.clone().each_color(&mut note);
        }
        for sheet in &self.sheets {
            sheet
                .props
                .tab_color
                .iter()
                .copied()
                .for_each(|mut color| note(&mut color));
        }
        let mut fonts = self.styles.iter().filter_map(|style| style.font.as_deref());
        is_new |= fonts.any(ThemeFonts::is_theme_font);
        if is_new { 2 } else { 1 }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn at(address: &str) -> CellRef {
        address.parse().unwrap()
    }

    fn cell(address: &str) -> CellRange {
        CellRange::cell(at(address))
    }

    /// What A1's fill and top line look like, and the sheet's tab.
    fn look(book: &Workbook) -> [String; 3] {
        let sheet = &book.sheets()[0];
        let style = book.cell_style(sheet.id, at("A1"));
        let line = style.borders.top.unwrap().color;
        [style.fill, line, sheet.props.tab_color].map(|color| color.unwrap().to_hex())
    }

    fn themed(slot: ThemeSlot) -> CellStyle {
        let mut borders = Borders::all_thin();
        borders.top.as_mut().unwrap().color = Some(Color::theme(slot));
        CellStyle {
            fill: Some(Color::theme(slot)),
            font: Some(ThemeFonts::BODY_LATIN.into()),
            borders,
            ..CellStyle::default()
        }
    }

    #[test]
    fn colours_follow_the_theme_through_edits_undo_and_files() {
        let mut book = Workbook::new();
        assert_eq!(book.format_version(), 1);
        let sheet = book.active();
        let accent = Color::theme(ThemeSlot::Accent2);
        book.edit(Origin::User, |tx| {
            tx.set_style(sheet, cell("A1"), themed(ThemeSlot::Accent2))?;
            tx.set_tab_color(sheet, Some(accent))
        })
        .unwrap();
        assert_eq!(look(&book), ["ED7D31"; 3]);
        assert_eq!(book.format_version(), 2);

        let mut theme = Theme::default();
        theme.colors.accents[1] = Color::rgb(0x1F, 0x8A, 0x70);
        theme.fonts.body = FontPair::new("Georgia", "宋体");
        let (_, tx) = book
            .edit(Origin::User, |tx| tx.set_theme(theme.clone()))
            .unwrap();
        assert_eq!(tx.steps.len(), 1);
        assert_eq!(look(&book), ["1F8A70"; 3]);
        let style = book.cell_style(sheet, at("A1"));
        assert_eq!(book.fonts_of(style), ("Georgia", Some("宋体")));
        assert_eq!(book.fonts_of(&CellStyle::default()), ("Calibri", None));

        // The same style again is the same one, whatever it looked like.
        let styles = book.styles().len();
        book.edit(Origin::User, |tx| {
            tx.set_style(sheet, cell("B1"), themed(ThemeSlot::Accent2))?;
            tx.set_tab_color(sheet, None)?;
            tx.set_tab_color(sheet, Some(accent))
        })
        .unwrap();
        assert_eq!(book.styles().len(), styles);
        assert_eq!(look(&book), ["1F8A70"; 3]);

        let json = serde_json::to_string(&book).unwrap();
        let back: Workbook = serde_json::from_str(&json).unwrap();
        assert_eq!((look(&back), &back), (look(&book), &book));
        assert_eq!(back.theme(), &theme);

        book.apply(&tx.inverted()).unwrap();
        assert_eq!(look(&book), ["ED7D31"; 3]);
        assert!(book.apply(&tx.inverted()).is_err());
    }

    #[test]
    fn a_workbook_without_a_theme_is_saved_as_before() {
        let mut book = Workbook::new();
        let sheet = book.active();
        let style = CellStyle {
            fill: Some(Color::BLACK),
            ..CellStyle::default()
        };
        book.edit(Origin::User, |tx| tx.set_style(sheet, cell("A1"), style))
            .unwrap();
        let json = serde_json::to_value(&book).unwrap();
        assert_eq!(json.get("theme"), None);
        assert_eq!(json["styles"][1]["fill"], "#000000");
        assert_eq!(book.format_version(), 1);
    }
}
