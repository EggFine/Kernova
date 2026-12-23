//! Keeping what follows the theme looking as the theme has it.
//!
//! A [`Color`](crate::Color) of the theme carries what it looks like, which
//! the layout and the exports go by. Whatever puts such a color into the
//! document, or changes the theme, makes it look right here, so that it
//! always does.

use crate::attributes::{StyleAttribute, ThemeAttribute};
use crate::step::{Part, Setting, Step};
use crate::{Block, Document, Paragraph, Section, Settings, Style, StyleId, ThemeFonts};
use kernova_theme::Palette;

impl Paragraph {
    fn resolve_colors(&mut self, palette: &Palette) {
        for run in &mut self.runs {
            run.props.resolve_colors(palette);
        }
    }

    /// Whether a color in it follows the theme.
    fn follows_theme(&self) -> bool {
        let mut colors = self.runs.iter().flat_map(|run| run.props.colors());
        colors.any(|color| color.theme_color().is_some())
    }
}

impl Document {
    /// Makes every color that follows the theme look as in the document's.
    pub(crate) fn resolve_colors(&mut self) {
        let palette = self.theme().palette();
        for paragraph in self
            .all_blocks_mut()
            .iter_mut()
            .filter_map(Block::as_paragraph_mut)
        {
            paragraph.resolve_colors(&palette);
        }
        for style in self.styles_mut().iter_mut() {
            style.run.resolve_colors(&palette);
        }
    }

    /// Makes the colors right that a step put in or changed.
    pub(crate) fn resolve_colors_of(&mut self, step: &Step) {
        match step {
            Step::InsertText { at, .. } | Step::FormatText { at, .. } => {
                if self
                    .paragraph(at.block)
                    .is_some_and(Paragraph::follows_theme)
                {
                    let palette = self.theme().palette();
                    let block = self.block_mut(at.block);
                    if let Some(paragraph) = block.and_then(Block::as_paragraph_mut) {
                        paragraph.resolve_colors(&palette);
                    }
                }
            }
            Step::InsertBlocks { blocks, .. } => {
                let mut paragraphs = blocks.iter().filter_map(Block::as_paragraph);
                if !paragraphs.any(Paragraph::follows_theme) {
                    return;
                }
                let palette = self.theme().palette();
                for block in blocks {
                    let block = self.block_mut(block.id);
                    if let Some(paragraph) = block.and_then(Block::as_paragraph_mut) {
                        paragraph.resolve_colors(&palette);
                    }
                }
            }
            Step::Add(part) => {
                if let Part::Style(style) = &**part {
                    self.resolve_colors_of_style(&style.id);
                }
            }
            Step::Set(Setting::Style(id, change)) => {
                if matches!(change.new, StyleAttribute::Run(_)) {
                    self.resolve_colors_of_style(id);
                }
            }
            Step::Set(Setting::Theme(change)) => {
                if matches!(change.new, ThemeAttribute::Colors(_)) {
                    self.resolve_colors();
                }
            }
            _ => {}
        }
    }

    fn resolve_colors_of_style(&mut self, id: &StyleId) {
        let palette = self.theme().palette();
        if let Some(style) = self.styles_mut().get_mut(id) {
            style.run.resolve_colors(&palette);
        }
    }

    /// The oldest version of Kernova's file format that can hold the
    /// document whole: 1, or 2 for texts beside the body, sections, what is
    /// set for headers and footers, fields, tracked changes, a theme, and
    /// colors and fonts that follow it.
    pub fn format_version(&self) -> u32 {
        let text = self
            .all_paragraphs()
            .flat_map(|(_, paragraph)| &paragraph.runs);
        let styles = self.styles().iter().map(|style: &Style| &style.run);
        let mut props = text.map(|run| &run.props).chain(styles);
        // The paper and margins are all version 1 has of a section.
        let last = Section {
            page: *self.page(),
            ..Section::default()
        };
        let is_new = self.stories().next().is_some()
            || !self.sections().is_empty()
            || !self.comments().is_empty()
            || *self.last_section() != last
            || *self.settings() != Settings::default()
            || !self.theme().is_default()
            || self.has_tracked_changes()
            || props.any(|props| {
                props.field.is_some()
                    || props.colors().any(|color| !color.is_plain())
                    || props.fonts().any(|font| ThemeFonts::is_theme_font(font))
            });
        if is_new { 2 } else { 1 }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Color, Document, FontPair, Origin, Paragraph, Run, RunProps, Style, StyleId, Theme,
        ThemeColor, ThemeFonts, ThemeSlot,
    };

    fn colored(color: Color) -> RunProps {
        RunProps {
            color: Some(color),
            ..RunProps::default()
        }
    }

    /// What the first run of the first paragraph looks like.
    fn look(doc: &Document) -> String {
        let (_, paragraph) = doc.paragraphs().next().unwrap();
        let shown = doc.effective_run_props(paragraph, &paragraph.runs[0].props);
        shown.color.unwrap().to_hex()
    }

    #[test]
    fn colors_follow_the_theme_through_edits_undo_and_files() {
        let accent = Color::theme(ThemeSlot::Accent1);
        let mut builder = Document::builder();
        let text = Paragraph::new().with_run(Run::styled("主题色", colored(accent)));
        builder.push(text);
        let mut doc = builder.build();
        assert_eq!(look(&doc), "4472C4");

        let mut green = Theme {
            name: "Green".into(),
            ..Theme::default()
        };
        green.colors.accents[0] = Color::rgb(0x1F, 0x8A, 0x70);
        let (_, tx) = doc.edit(Origin::User, |tx| tx.set_theme(green)).unwrap();
        assert_eq!(look(&doc), "1F8A70");
        let changes = tx.changes(&doc);
        assert!(changes.theme && !changes.blocks.is_empty() && !changes.styles.is_empty());
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(look(&doc), "4472C4");
        doc.apply(&tx).unwrap();

        // A color put in later looks right too, whatever it looked like.
        let start = doc.start();
        let darker = ThemeColor::darker(ThemeSlot::Accent1, 0.5);
        let stale = colored(Color::theme(darker));
        doc.edit(Origin::User, |tx| tx.insert_text_with(start, "字", stale))
            .unwrap();
        let expected = Color::theme(darker).resolved(&doc.theme().palette());
        assert_eq!(look(&doc), expected.to_hex());
        assert_ne!(look(&doc), Color::theme(darker).to_hex());
        let json = serde_json::to_string(&doc).unwrap();
        let back: Document = serde_json::from_str(&json).unwrap();
        assert_eq!((look(&back), &back), (expected.to_hex(), &doc));

        let mut styled = Style::paragraph(StyleId::new("Accent"), "Accent");
        styled.run.color = Some(accent);
        doc.edit(Origin::User, |tx| tx.set_style(styled)).unwrap();
        let color = |doc: &Document| {
            let style = doc.styles().get(&StyleId::new("Accent")).unwrap();
            style.run.color.unwrap().to_hex()
        };
        assert_eq!(color(&doc), "1F8A70");
        doc.edit(Origin::User, |tx| tx.set_theme(Theme::default()))
            .unwrap();
        assert_eq!(color(&doc), "4472C4");
    }

    #[test]
    fn text_is_in_the_themes_fonts_where_it_follows_them() {
        let mut builder = Document::builder();
        let props = RunProps {
            font_family: Some(ThemeFonts::HEADING_LATIN.into()),
            font_family_east_asia: Some(ThemeFonts::HEADING_EAST_ASIAN.into()),
            ..RunProps::default()
        };
        builder.push(Paragraph::new().with_run(Run::styled("标题", props)));
        builder.theme.fonts.heading = FontPair::new("Georgia", "宋体");
        let doc = builder.build();
        let (_, paragraph) = doc.paragraphs().next().unwrap();
        let shown = doc.effective_run_props(paragraph, &paragraph.runs[0].props);
        assert_eq!(shown.font_family.as_deref(), Some("Georgia"));
        assert_eq!(shown.font_family_east_asia.as_deref(), Some("宋体"));
    }

    #[test]
    fn only_what_is_new_needs_the_new_format() {
        let mut doc = Document::new();
        let start = doc.start();
        let fixed = colored(Color::rgb(1, 2, 3));
        doc.edit(Origin::User, |tx| tx.insert_text_with(start, "a", fixed))
            .unwrap();
        assert_eq!(doc.format_version(), 1);
        let json = serde_json::to_value(&doc).unwrap();
        assert!(json.get("theme").is_none());

        let mut themed = doc.clone();
        let accent = colored(Color::theme(ThemeSlot::Accent2));
        let edit = themed.edit(Origin::User, |tx| tx.insert_text_with(start, "b", accent));
        edit.unwrap();
        assert_eq!(themed.format_version(), 2);
        let theme = Theme {
            name: "Mine".into(),
            ..Theme::default()
        };
        doc.edit(Origin::User, |tx| tx.set_theme(theme)).unwrap();
        assert_eq!(doc.format_version(), 2);
    }
}
