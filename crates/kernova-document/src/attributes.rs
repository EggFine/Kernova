//! The settings a document is made of, as edits record them: one by one. See
//! [`Attribute`](kernova_history::Attribute).

use crate::{
    Alignment, CellRef, Color, Comment, CommentMark, Field, InlineImage, LineSpacing, ListDef,
    ListKind, ListLevel, ListRef, MarginTable, Margins, Metadata, NumberFormat, PageSetup,
    PageStories, Paragraph, ParagraphProps, RareAttribute, RunProps, Section, SectionId,
    SectionStart, Settings, Stamp, StoryId, Style, StyleId, StyleKind, StyleListing, TableColumn,
    TableDef, TableRow, TextColumns, TrackedParagraphAttribute, TrackedRowAttribute,
    TrackedTextAttribute, VerticalAlign,
};
use kernova_history::attributes;
use kernova_theme::{FontPair, Theme, ThemeColors, ThemeFonts};

attributes! {
    /// A setting of text.
    RunAttribute of RunProps, all RunProps {
        style, bold, italic, underline, strikethrough, vertical_align, font_family,
        font_family_east_asia, font_size, typography, color, highlight, link, image, wrap_polygon, field, comments, tracked,
    } =>
    Style(Option<StyleId>) = style;
    Bold(Option<bool>) = bold;
    Italic(Option<bool>) = italic;
    Underline(Option<bool>) = underline;
    Strikethrough(Option<bool>) = strikethrough;
    VerticalAlign(Option<VerticalAlign>) = vertical_align;
    FontFamily(Option<String>) = font_family;
    FontFamilyEastAsia(Option<String>) = font_family_east_asia;
    FontSize(Option<f32>) = font_size;
    Typography(Option<std::sync::Arc<crate::Typography>>)=typography;
    Color(Option<Color>) = color;
    Highlight(Option<Color>) = highlight;
    Link(Option<String>) = link;
    Image(Option<Box<InlineImage>>) = image;
    WrapPolygon(Option<std::sync::Arc<crate::WrapPolygon>>) = wrap_polygon;
    Field(Option<Field>) = field;
    @in Comment(CommentMark) = comments;
    @in Tracked(RareAttribute<TrackedTextAttribute>) = tracked;
}

attributes! {
    /// A setting of [`ParagraphProps`].
    ParagraphPropsAttribute of ParagraphProps, all ParagraphProps {
        alignment, indent_left, indent_right, first_line_indent, space_before, space_after,
        line_spacing, page_break_before, keep_with_next, keep_lines, widow_control,
    } =>
    Alignment(Option<Alignment>) = alignment;
    IndentLeft(Option<f32>) = indent_left;
    IndentRight(Option<f32>) = indent_right;
    FirstLineIndent(Option<f32>) = first_line_indent;
    SpaceBefore(Option<f32>) = space_before;
    SpaceAfter(Option<f32>) = space_after;
    LineSpacing(Option<LineSpacing>) = line_spacing;
    PageBreakBefore(Option<bool>) = page_break_before;
    KeepWithNext(Option<bool>) = keep_with_next;
    KeepLines(Option<bool>) = keep_lines;
    WidowControl(Option<bool>) = widow_control;
}

attributes! {
    /// A setting of a paragraph as a whole. Its text is no setting: edits
    /// record that by itself.
    ParagraphAttribute of Paragraph, all Paragraph {
        style, props, list, cell, section, comments, tracked, runs: _,
    } =>
    Style(StyleId) = style;
    List(Option<ListRef>) = list;
    Cell(Option<CellRef>) = cell;
    Section(Option<SectionId>) = section;
    @in Comment(CommentMark) = comments;
    @in Tracked(RareAttribute<TrackedParagraphAttribute>) = tracked;
    @in Props(ParagraphPropsAttribute) = props;
}

attributes! {
    /// A setting of a style.
    StyleAttribute of Style, all Style {
        id: _, name, kind, based_on, next, outline_level, listing, paragraph, run,
    } =>
    Name(String) = name;
    /// Edits leave it as it is, but two people may each add a style of the
    /// same name at once.
    Kind(StyleKind) = kind;
    BasedOn(Option<StyleId>) = based_on;
    Next(Option<StyleId>) = next;
    OutlineLevel(Option<u8>) = outline_level;
    Listing(Option<StyleListing>) = listing;
    @in Paragraph(ParagraphPropsAttribute) = paragraph;
    @in Run(RunAttribute) = run;
}

attributes! {
    /// A setting of the pages.
    PageAttribute of PageSetup, all PageSetup {
        width, height, margins: Margins { top, right, bottom, left, header, footer },
    } =>
    Width(f32) = width;
    Height(f32) = height;
    MarginTop(f32) = margins.top;
    MarginRight(f32) = margins.right;
    MarginBottom(f32) = margins.bottom;
    MarginLeft(f32) = margins.left;
    HeaderDistance(f32) = margins.header;
    FooterDistance(f32) = margins.footer;
}

attributes! {
    /// A part of the theme. Few of them are ever held, and boxed as they are.
    #[allow(clippy::large_enum_variant)]
    ThemeAttribute of Theme, all Theme { name, colors, fonts: ThemeFonts { heading, body } } =>
    Name(String) = name;
    Colors(ThemeColors) = colors;
    HeadingFonts(FontPair) = fonts.heading;
    BodyFonts(FontPair) = fonts.body;
}

attributes! {
    /// A piece of the document's description.
    MetaAttribute of Metadata, all Metadata { title, author, subject, keywords, description } =>
    Title(Option<String>) = title;
    Author(Option<String>) = author;
    Subject(Option<String>) = subject;
    Keywords(Option<String>) = keywords;
    Description(Option<String>) = description;
}

attributes! {
    /// A setting of a section.
    SectionAttribute of Section, all Section {
        page, columns, start, first_page_number, page_number_format, different_first_page, headers,
        footers,
    } =>
    Start(SectionStart) = start;
    Columns(Option<TextColumns>) = columns;
    FirstPageNumber(Option<u32>) = first_page_number;
    PageNumberFormat(NumberFormat) = page_number_format;
    DifferentFirstPage(bool) = different_first_page;
    @in Page(PageAttribute) = page;
    @in Headers(PageStoriesAttribute) = headers;
    @in Footers(PageStoriesAttribute) = footers;
}

attributes! {
    /// One of a section's headers or footers.
    PageStoriesAttribute of PageStories, all PageStories { usual, first, even } =>
    Usual(Option<StoryId>) = usual;
    First(Option<StoryId>) = first;
    Even(Option<StoryId>) = even;
}

attributes! {
    /// A setting of the document as a whole.
    SettingsAttribute of Settings, all Settings {
        different_even_pages, track_changes, remove_personal_information, paper,
    } =>
    Paper(crate::PaperDesign)=paper;
    DifferentEvenPages(bool) = different_even_pages;
    TrackChanges(bool) = track_changes;
    RemovePersonalInformation(bool) = remove_personal_information;
}

attributes! {
    /// A setting of a comment. Its text is a story of its own.
    CommentAttribute of Comment, all Comment { by, initials, reply_to, done } =>
    By(Stamp) = by;
    Initials(String) = initials;
    ReplyTo(Option<StoryId>) = reply_to;
    Done(bool) = done;
}

attributes! {
    /// A setting of a list.
    ListAttribute of ListDef, all ListDef { kind, start, levels } =>
    Kind(ListKind) = kind;
    Start(u32) = start;
    Levels(std::collections::BTreeMap<u8,ListLevel>) = levels;
}

attributes! {
    /// A setting of a table as a whole. Its rows, columns and merged cells
    /// are recorded by themselves.
    TableAttribute of TableDef, all TableDef { columns: _, rows: _, borders, margin, merges: _ } =>
    Borders(bool) = borders;
    Margin(Option<MarginTable>) = margin;
}

attributes! {
    /// A setting of a table's row.
    RowAttribute of TableRow, all TableRow { id: _, header, tracked } =>
    Header(bool) = header;
    @in Tracked(RareAttribute<TrackedRowAttribute>) = tracked;
}

attributes! {
    /// A setting of a table's column.
    ColumnAttribute of TableColumn, all TableColumn { id: _, width } =>
    Width(f32) = width;
}
