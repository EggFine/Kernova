//! The settings of a presentation, its slides, their shapes and their text,
//! as edits record them: one by one. See [`Attribute`].

use crate::{
    Adjustment, Advance, Alignment, Bullet, Color, Crop, Effects, Fill, FontPair, Frame, Geometry,
    ImageId, Layout, Metadata, Outline, Picture, Placeholder, RunFormat, Shape, ShapeId, ShapeKind,
    Slide, Spacing, Table, TableCell, TextBody, TextParagraph, Theme, ThemeColors, ThemeFonts,
    Transition, VerticalAlign, VerticalAnchor,
};
use kernova_history::{Attribute, Change, attributes};

attributes! {
    /// A setting of a slide. Its shapes and notes are recorded by
    /// themselves.
    SlideAttribute of Slide, all Slide {
        id: _, layout, shapes: _, notes: _, background, hidden, transition, advance,
    } =>
    Layout(Layout) = layout;
    Background(Option<Fill>) = background;
    Hidden(bool) = hidden;
    Transition(Option<Transition>) = transition;
    Advance(Advance) = advance;
}

attributes! {
    /// A part of the theme.
    ThemeAttribute of Theme, all Theme {
        name, colors, fonts: ThemeFonts { heading, body }, dark, background,
    } =>
    Name(String) = name;
    Colors(ThemeColors) = colors;
    HeadingFonts(FontPair) = fonts.heading;
    BodyFonts(FontPair) = fonts.body;
    Dark(bool) = dark;
    Background(Option<Fill>) = background;
}

attributes! {
    /// A piece of the presentation's description.
    MetaAttribute of Metadata, all Metadata { title, author, subject, keywords, description } =>
    Title(Option<String>) = title;
    Author(Option<String>) = author;
    Subject(Option<String>) = subject;
    Keywords(Option<String>) = keywords;
    Description(Option<String>) = description;
}

attributes! {
    /// A setting of text.
    RunAttribute of RunFormat, all RunFormat {
        bold, italic, underline, strike, vertical_align, size, color, font, font_east_asian, link,
    } =>
    Bold(Option<bool>) = bold;
    Italic(Option<bool>) = italic;
    Underline(Option<bool>) = underline;
    Strike(Option<bool>) = strike;
    VerticalAlign(Option<VerticalAlign>) = vertical_align;
    Size(Option<f32>) = size;
    Color(Option<Color>) = color;
    Font(Option<String>) = font;
    FontEastAsian(Option<String>) = font_east_asian;
    Link(Option<String>) = link;
}

attributes! {
    /// A setting of a paragraph.
    ParagraphAttribute of TextParagraph, all TextParagraph {
        runs: _, alignment, level, bullet, line_spacing, space_before, space_after,
    } =>
    Alignment(Option<Alignment>) = alignment;
    Level(u8) = level;
    Bullet(Option<Bullet>) = bullet;
    LineSpacing(Option<Spacing>) = line_spacing;
    SpaceBefore(Option<Spacing>) = space_before;
    SpaceAfter(Option<Spacing>) = space_after;
}

attributes! {
    /// A setting of a text box as a whole.
    BodyAttribute of TextBody, all TextBody { paragraphs: _, anchor, wrap } =>
    Anchor(Option<VerticalAnchor>) = anchor;
    Wrap(bool) = wrap;
}

/// What a [`Geometry`] is drawn as: adjustments only mean something with
/// the preset they adjust.
pub type Form = (String, Vec<Adjustment>);

/// A setting of a shape. Its text is recorded by itself.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeAttribute {
    Name(String),
    /// Where its frame's top left corner is.
    Position(i64, i64),
    /// How wide and how high its frame is.
    Size(i64, i64),
    Rotation(f64),
    FlipH(bool),
    FlipV(bool),
    Placeholder(Option<Placeholder>),
    /// What it is altogether, when it becomes something else, or a table
    /// with other rows or columns. Comprises all below, and the text.
    Kind(Box<ShapeKind>),
    Form(Form),
    Fill(Fill),
    Outline(Option<Outline>),
    Effects(Effects),
    TextBox(bool),
    Body(BodyAttribute),
    Image(ImageId),
    Crop(Crop),
    TableStyle(Option<String>),
    FirstRow(bool),
    BandRows(bool),
    ColumnWidth(usize, i64),
    RowHeight(usize, i64),
    /// The fill of the cell in a row and a column.
    CellFill(usize, usize, Option<Fill>),
    /// How many rows and how many columns the cell in a row and a column
    /// covers.
    CellSpan(usize, usize, (u32, u32)),
    CellBody(usize, usize, BodyAttribute),
}

use ShapeAttribute as A;

impl ShapeAttribute {
    /// Whether it is about what the shape shows, so that [`A::Kind`]
    /// comprises it.
    pub(crate) fn is_of_kind(&self) -> bool {
        !matches!(
            self,
            A::Name(_)
                | A::Position(..)
                | A::Size(..)
                | A::Rotation(_)
                | A::FlipH(_)
                | A::FlipV(_)
                | A::Placeholder(_)
        )
    }

    /// The pictures it shows.
    pub(crate) fn images(&self) -> Vec<ImageId> {
        let of = |fill: &Fill| crate::image_of(fill).into_iter().collect();
        match self {
            A::Image(image) => vec![*image],
            A::Fill(fill) | A::CellFill(_, _, Some(fill)) => of(fill),
            A::Outline(Some(outline)) => of(&outline.ink),
            A::Kind(kind) => {
                Shape::new(ShapeId(0), "", Frame::default(), (**kind).clone()).images()
            }
            _ => Vec::new(),
        }
    }
}

/// Adds a change if the two values differ.
fn note<T: PartialEq>(
    old: T,
    new: T,
    setting: impl Fn(T) -> A,
    changes: &mut Vec<Change<ShapeAttribute>>,
) {
    if old != new {
        changes.push(Change::new(setting(old), setting(new)));
    }
}

fn note_body(
    old: &TextBody,
    new: &TextBody,
    setting: impl Fn(BodyAttribute) -> A,
    changes: &mut Vec<Change<ShapeAttribute>>,
) {
    for change in BodyAttribute::changes(old, new) {
        changes.push(Change::new(setting(change.old), setting(change.new)));
    }
}

/// Whether two tables have the same rows and columns.
fn is_same_grid(a: &Table, b: &Table) -> bool {
    a.columns.len() == b.columns.len()
        && a.rows.len() == b.rows.len()
        && (a.rows.iter().zip(&b.rows)).all(|(a, b)| a.cells.len() == b.cells.len())
}

impl Attribute for ShapeAttribute {
    type Owner = Shape;

    fn compare(old: &Shape, new: &Shape, changes: &mut Vec<Change<Self>>) {
        let Shape {
            id: _,
            name,
            frame,
            placeholder,
            kind,
        } = old;
        let Frame {
            x,
            y,
            width,
            height,
            rotation,
            flip_h,
            flip_v,
        } = *frame;
        let to = new.frame;
        note(name.clone(), new.name.clone(), A::Name, changes);
        // A table cannot be turned: what it was before goes first, or after.
        let turned = |changes: &mut Vec<Change<Self>>| {
            note(rotation, to.rotation, A::Rotation, changes);
            note(flip_h, to.flip_h, A::FlipH, changes);
            note(flip_v, to.flip_v, A::FlipV, changes);
        };
        note((x, y), (to.x, to.y), |(x, y)| A::Position(x, y), changes);
        let sizes = ((width, height), (to.width, to.height));
        note(sizes.0, sizes.1, |(w, h)| A::Size(w, h), changes);
        note(*placeholder, new.placeholder, A::Placeholder, changes);
        let is_table = |shape: &Shape| matches!(shape.kind, ShapeKind::Table(_));
        if !is_table(old) {
            turned(changes);
        }
        match (kind, &new.kind) {
            (ShapeKind::Geometry(one), ShapeKind::Geometry(two)) => geometry(one, two, changes),
            (ShapeKind::Picture(one), ShapeKind::Picture(two)) => {
                let Picture { image, crop } = *one;
                note(image, two.image, A::Image, changes);
                note(crop, two.crop, A::Crop, changes);
            }
            (ShapeKind::Table(one), ShapeKind::Table(two)) if is_same_grid(one, two) => {
                table(one, two, changes);
            }
            (one, two) => note(one, two, |kind| A::Kind(Box::new(kind.clone())), changes),
        }
        if is_table(old) {
            turned(changes);
        }
    }

    fn of(&self, shape: &Shape) -> Self {
        let frame = &shape.frame;
        let geometry = match &shape.kind {
            ShapeKind::Geometry(geometry) => Some(geometry),
            _ => None,
        };
        let picture = match &shape.kind {
            ShapeKind::Picture(picture) => Some(picture),
            _ => None,
        };
        let table = match &shape.kind {
            ShapeKind::Table(table) => Some(table),
            _ => None,
        };
        let cell = |row: usize, column: usize| table.and_then(|table| table.cell(row, column));
        // What the shape has none of is not what any change says it was.
        let kind = || A::Kind(Box::new(shape.kind.clone()));
        match self {
            A::Name(_) => A::Name(shape.name.clone()),
            A::Position(..) => A::Position(frame.x, frame.y),
            A::Size(..) => A::Size(frame.width, frame.height),
            A::Rotation(_) => A::Rotation(frame.rotation),
            A::FlipH(_) => A::FlipH(frame.flip_h),
            A::FlipV(_) => A::FlipV(frame.flip_v),
            A::Placeholder(_) => A::Placeholder(shape.placeholder),
            A::Kind(_) => kind(),
            A::Form(_) => {
                geometry.map_or_else(kind, |g| A::Form((g.preset.clone(), g.adjustments.clone())))
            }
            A::Fill(_) => geometry.map_or_else(kind, |g| A::Fill(g.fill.clone())),
            A::Outline(_) => geometry.map_or_else(kind, |g| A::Outline(g.outline.clone())),
            A::Effects(_) => geometry.map_or_else(kind, |g| A::Effects(g.effects.clone())),
            A::TextBox(_) => geometry.map_or_else(kind, |g| A::TextBox(g.text_box)),
            A::Body(body) => geometry.map_or_else(kind, |g| A::Body(body.of(&g.text))),
            A::Image(_) => picture.map_or_else(kind, |p| A::Image(p.image)),
            A::Crop(_) => picture.map_or_else(kind, |p| A::Crop(p.crop)),
            A::TableStyle(_) => table.map_or_else(kind, |t| A::TableStyle(t.style.clone())),
            A::FirstRow(_) => table.map_or_else(kind, |t| A::FirstRow(t.first_row)),
            A::BandRows(_) => table.map_or_else(kind, |t| A::BandRows(t.band_rows)),
            A::ColumnWidth(at, _) => (table.and_then(|t| t.columns.get(*at)))
                .map_or_else(kind, |width| A::ColumnWidth(*at, *width)),
            A::RowHeight(at, _) => (table.and_then(|t| t.rows.get(*at)))
                .map_or_else(kind, |row| A::RowHeight(*at, row.height)),
            A::CellFill(r, c, _) => {
                cell(*r, *c).map_or_else(kind, |cell| A::CellFill(*r, *c, cell.fill.clone()))
            }
            A::CellSpan(r, c, _) => cell(*r, *c).map_or_else(kind, |cell| {
                A::CellSpan(*r, *c, (cell.row_span, cell.column_span))
            }),
            A::CellBody(r, c, body) => {
                cell(*r, *c).map_or_else(kind, |cell| A::CellBody(*r, *c, body.of(&cell.text)))
            }
        }
    }

    fn put(&self, shape: &mut Shape) {
        let frame = &mut shape.frame;
        match self {
            A::Name(name) => shape.name.clone_from(name),
            A::Position(x, y) => (frame.x, frame.y) = (*x, *y),
            A::Size(width, height) => (frame.width, frame.height) = (*width, *height),
            A::Rotation(rotation) => frame.rotation = *rotation,
            A::FlipH(flip) => frame.flip_h = *flip,
            A::FlipV(flip) => frame.flip_v = *flip,
            A::Placeholder(placeholder) => shape.placeholder = *placeholder,
            A::Kind(kind) => shape.kind = (**kind).clone(),
            _ => match &mut shape.kind {
                ShapeKind::Geometry(geometry) => self.put_geometry(geometry),
                ShapeKind::Picture(picture) => match self {
                    A::Image(image) => picture.image = *image,
                    A::Crop(crop) => picture.crop = *crop,
                    _ => {}
                },
                ShapeKind::Table(table) => self.put_table(table),
            },
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        match (self, other) {
            (A::Body(a), A::Body(b)) => a.is_same_setting(b),
            (A::ColumnWidth(a, _), A::ColumnWidth(b, _))
            | (A::RowHeight(a, _), A::RowHeight(b, _)) => a == b,
            (A::CellFill(r, c, _), A::CellFill(row, column, _))
            | (A::CellSpan(r, c, _), A::CellSpan(row, column, _)) => (r, c) == (row, column),
            (A::CellBody(r, c, a), A::CellBody(row, column, b)) => {
                (r, c) == (row, column) && a.is_same_setting(b)
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

impl ShapeAttribute {
    fn put_geometry(&self, geometry: &mut Geometry) {
        match self {
            A::Form((preset, adjustments)) => {
                geometry.preset.clone_from(preset);
                geometry.adjustments.clone_from(adjustments);
            }
            A::Fill(fill) => geometry.fill.clone_from(fill),
            A::Outline(outline) => geometry.outline.clone_from(outline),
            A::Effects(effects) => geometry.effects.clone_from(effects),
            A::TextBox(text_box) => geometry.text_box = *text_box,
            A::Body(body) => body.put(&mut geometry.text),
            _ => {}
        }
    }

    fn put_table(&self, table: &mut Table) {
        let mut cell = |row: &usize, column: &usize, f: &mut dyn FnMut(&mut TableCell)| {
            let cells = table.rows.get_mut(*row).map(|row| &mut row.cells);
            if let Some(cell) = cells.and_then(|cells| cells.get_mut(*column)) {
                f(cell);
            }
        };
        match self {
            A::CellFill(r, c, fill) => cell(r, c, &mut |cell| cell.fill.clone_from(fill)),
            A::CellSpan(r, c, span) => cell(r, c, &mut |cell| {
                (cell.row_span, cell.column_span) = *span;
            }),
            A::CellBody(r, c, body) => cell(r, c, &mut |cell| body.put(&mut cell.text)),
            A::TableStyle(style) => table.style.clone_from(style),
            A::FirstRow(first_row) => table.first_row = *first_row,
            A::BandRows(band_rows) => table.band_rows = *band_rows,
            A::ColumnWidth(at, width) => {
                table
                    .columns
                    .iter_mut()
                    .skip(*at)
                    .take(1)
                    .for_each(|w| *w = *width);
            }
            A::RowHeight(at, height) => {
                (table.rows.iter_mut().skip(*at).take(1)).for_each(|row| row.height = *height);
            }
            _ => {}
        }
    }
}

fn geometry(old: &Geometry, new: &Geometry, changes: &mut Vec<Change<ShapeAttribute>>) {
    let Geometry {
        preset,
        adjustments,
        fill,
        outline,
        effects,
        text,
        text_box,
    } = old;
    if (preset, adjustments) != (&new.preset, &new.adjustments) {
        let form = |of: &Geometry| A::Form((of.preset.clone(), of.adjustments.clone()));
        changes.push(Change::new(form(old), form(new)));
    }
    note(fill, &new.fill, |fill| A::Fill(fill.clone()), changes);
    let line = |outline: &Option<Outline>| A::Outline(outline.clone());
    note(outline, &new.outline, line, changes);
    let effect = |effects: &Effects| A::Effects(effects.clone());
    note(effects, &new.effects, effect, changes);
    note(*text_box, new.text_box, A::TextBox, changes);
    note_body(text, &new.text, A::Body, changes);
}

fn table(old: &Table, new: &Table, changes: &mut Vec<Change<ShapeAttribute>>) {
    let Table {
        columns,
        rows,
        style,
        first_row,
        band_rows,
    } = old;
    let named = |style: &Option<String>| A::TableStyle(style.clone());
    note(style, &new.style, named, changes);
    note(*first_row, new.first_row, A::FirstRow, changes);
    note(*band_rows, new.band_rows, A::BandRows, changes);
    for (at, (old, new)) in columns.iter().zip(&new.columns).enumerate() {
        note(*old, *new, |width| A::ColumnWidth(at, width), changes);
    }
    let mut spans = Vec::new();
    for (r, (old, new)) in rows.iter().zip(&new.rows).enumerate() {
        note(
            old.height,
            new.height,
            |height| A::RowHeight(r, height),
            changes,
        );
        for (c, (old, new)) in old.cells.iter().zip(&new.cells).enumerate() {
            let fill = |fill: &Option<Fill>| A::CellFill(r, c, fill.clone());
            note(&old.fill, &new.fill, fill, changes);
            let span = |cell: &TableCell| (cell.row_span, cell.column_span);
            note(
                span(old),
                span(new),
                |span| A::CellSpan(r, c, span),
                &mut spans,
            );
            note_body(
                &old.text,
                &new.text,
                |body| A::CellBody(r, c, body),
                changes,
            );
        }
    }
    changes.extend(spans);
}
