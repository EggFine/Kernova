//! The settings a document is made of, one by one.
//!
//! An edit records which of them it changed, and from what to what, rather
//! than the whole paragraph, style or page it changed them in. So two
//! changes to different settings of the same thing do not touch each other,
//! and undoing one leaves the other.

use crate::{
    Alignment, CellRef, Color, Comment, CommentMark, Field, InlineImage, LineSpacing, ListDef,
    ListKind, ListRef, Margins, Metadata, NumberFormat, PageSetup, PageStories, Paragraph,
    ParagraphProps, RunProps, Section, SectionId, SectionStart, Settings, Stamp, StoryId, Style,
    StyleId, StyleKind, StyleListing, TableColumn, TableDef, TableRow, VerticalAlign,
};
use kernova_theme::{FontPair, Theme, ThemeColors, ThemeFonts};
use std::mem::discriminant;

/// What a setting was, and what it became.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<A> {
    pub old: A,
    pub new: A,
}

impl<A> Change<A> {
    pub fn new(old: A, new: A) -> Self {
        Change { old, new }
    }

    pub(crate) fn inverted(self) -> Self {
        Change {
            old: self.new,
            new: self.old,
        }
    }
}

/// One setting of something, with a value for it.
pub trait Attribute: Clone + PartialEq {
    /// What it is a setting of.
    type Owner;

    /// Adds a change for each setting that differs between two owners.
    fn compare(old: &Self::Owner, new: &Self::Owner, changes: &mut Vec<Change<Self>>);

    /// The same setting as `owner` has it.
    fn of(&self, owner: &Self::Owner) -> Self;

    /// Gives `owner` this value of the setting.
    fn put(&self, owner: &mut Self::Owner);

    /// Whether both are values of the same setting.
    fn is_same_setting(&self, other: &Self) -> bool;

    /// The settings that differ between two owners.
    fn changes(old: &Self::Owner, new: &Self::Owner) -> Vec<Change<Self>> {
        let mut changes = Vec::new();
        Self::compare(old, new, &mut changes);
        changes
    }
}

/// Makes a change to `owner` if it still has the old value.
pub(crate) fn make<A: Attribute>(change: &Change<A>, owner: &mut A::Owner) -> bool {
    let fits = change.old.of(owner) == change.old;
    if fits {
        change.new.put(owner);
    }
    fits
}

/// Defines the settings of a struct: a variant for each field, or for each
/// setting of a field that has settings of its own (`@in`). `all` names every
/// field of the struct, so that adding one without a setting for it does not
/// compile.
macro_rules! attributes {
    (
        $(#[$meta:meta])*
        $name:ident of $owner:ty, all $all:pat =>
        $($(#[$doc:meta])* $variant:ident($ty:ty) = $($field:ident).+;)*
        $(@in $nested:ident($nested_ty:ty) = $nested_field:ident;)*
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $($(#[$doc])* $variant($ty),)*
            $($nested($nested_ty),)*
        }

        impl Attribute for $name {
            type Owner = $owner;

            fn compare(old: &$owner, new: &$owner, changes: &mut Vec<Change<Self>>) {
                // Every field has its setting.
                #[allow(unused_variables)]
                let $all = old;
                $(if old.$($field).+ != new.$($field).+ {
                    changes.push(Change::new(
                        $name::$variant(old.$($field).+.clone()),
                        $name::$variant(new.$($field).+.clone()),
                    ));
                })*
                $({
                    let nested = <$nested_ty>::changes(&old.$nested_field, &new.$nested_field);
                    changes.extend(nested.into_iter().map(|change| {
                        Change::new($name::$nested(change.old), $name::$nested(change.new))
                    }));
                })*
            }

            fn of(&self, owner: &$owner) -> Self {
                match self {
                    $($name::$variant(_) => $name::$variant(owner.$($field).+.clone()),)*
                    $($name::$nested(value) => $name::$nested(value.of(&owner.$nested_field)),)*
                }
            }

            fn put(&self, owner: &mut $owner) {
                match self {
                    $($name::$variant(value) => owner.$($field).+ = value.clone(),)*
                    $($name::$nested(value) => value.put(&mut owner.$nested_field),)*
                }
            }

            fn is_same_setting(&self, other: &Self) -> bool {
                match (self, other) {
                    $(($name::$nested(a), $name::$nested(b)) => a.is_same_setting(b),)*
                    _ => discriminant(self) == discriminant(other),
                }
            }
        }
    };
}

attributes! {
    /// A setting of text.
    RunAttribute of RunProps, all RunProps {
        style, bold, italic, underline, strikethrough, vertical_align, font_family,
        font_family_east_asia, font_size, color, highlight, link, image, field, comments,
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
    Color(Option<Color>) = color;
    Highlight(Option<Color>) = highlight;
    Link(Option<String>) = link;
    Image(Option<InlineImage>) = image;
    Field(Option<Field>) = field;
    @in Comment(CommentMark) = comments;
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
        style, props, list, cell, section, comments, runs: _,
    } =>
    Style(StyleId) = style;
    List(Option<ListRef>) = list;
    Cell(Option<CellRef>) = cell;
    Section(Option<SectionId>) = section;
    @in Comment(CommentMark) = comments;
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
        page, start, first_page_number, page_number_format, different_first_page, headers,
        footers,
    } =>
    Start(SectionStart) = start;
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
    SettingsAttribute of Settings, all Settings { different_even_pages } =>
    DifferentEvenPages(bool) = different_even_pages;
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
    ListAttribute of ListDef, all ListDef { kind, start } =>
    Kind(ListKind) = kind;
    Start(u32) = start;
}

attributes! {
    /// A setting of a table as a whole. Its rows, columns and merged cells
    /// are recorded by themselves.
    TableAttribute of TableDef, all TableDef { columns: _, rows: _, borders, merges: _ } =>
    Borders(bool) = borders;
}

attributes! {
    /// A setting of a table's row.
    RowAttribute of TableRow, all TableRow { id: _, header } =>
    Header(bool) = header;
}

attributes! {
    /// A setting of a table's column.
    ColumnAttribute of TableColumn, all TableColumn { id: _, width } =>
    Width(f32) = width;
}
