//! The settings of a presentation, its slides and their shapes, as edits
//! record them: one by one. See [`Attribute`].

use crate::{
    Advance, Fill, FontPair, Frame, ImageId, Layout, Metadata, Placeholder, Shape, ShapeId,
    ShapeKind, Slide, Table, TableAxis, TableCell, Theme, ThemeColors, ThemeFonts, Transition,
    image_of,
};
use kernova_history::{Attribute, Change, attributes};
use kernova_shapes::{BodyAttribute, FrameAttribute, GeometryAttribute, PictureAttribute};

attributes! {
    /// A setting of a slide. Its shapes and notes are recorded by
    /// themselves.
    SlideAttribute of Slide, all Slide {
        id: _, origin: _, layout, shapes: _, notes: _, background, hidden, transition, advance, entrance,timeline,layout_master,
        comments: _,
    } =>
    Layout(Layout) = layout;
    Background(Option<Fill>) = background;
    Hidden(bool) = hidden;
    Transition(Option<Transition>) = transition;
    Advance(Advance) = advance;
    Entrance(Option<crate::Entrance>) = entrance;
    Timeline(crate::Timeline)=timeline;
    LayoutMaster(bool) = layout_master;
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

/// A setting of a shape. Its text is recorded by itself.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeAttribute {
    Binding(Option<crate::Binding>),
    Name(String),
    Placeholder(Option<Placeholder>),
    Frame(FrameAttribute),
    /// What it is altogether, when it becomes something else, or a table
    /// with both other rows and other columns. Comprises all below, and the
    /// text.
    Kind(Box<ShapeKind>),
    Geometry(GeometryAttribute),
    Picture(PictureAttribute),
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

/// Where a setting of a table's part is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InTable {
    /// By its row and column.
    Cell(usize, usize),
    Line(TableAxis, usize),
}

use ShapeAttribute as A;

impl ShapeAttribute {
    /// Whether it is about what the shape shows, so that [`A::Kind`]
    /// comprises it.
    pub(crate) fn is_of_kind(&self) -> bool {
        !matches!(
            self,
            A::Binding(_) | A::Name(_) | A::Placeholder(_) | A::Frame(_)
        )
    }

    /// Where it is in a table, if it is of a part of one.
    pub(crate) fn place_in_table(&self) -> Option<InTable> {
        match self {
            A::ColumnWidth(at, _) => Some(InTable::Line(TableAxis::Columns, *at)),
            A::RowHeight(at, _) => Some(InTable::Line(TableAxis::Rows, *at)),
            A::CellFill(r, c, _) | A::CellSpan(r, c, _) | A::CellBody(r, c, _) => {
                Some(InTable::Cell(*r, *c))
            }
            _ => None,
        }
    }

    /// The same of another part.
    pub(crate) fn placed(&self, at: InTable) -> Self {
        let mut placed = self.clone();
        match (&mut placed, at) {
            (A::ColumnWidth(place, _) | A::RowHeight(place, _), InTable::Line(_, at)) => {
                *place = at;
            }
            (
                A::CellFill(r, c, _) | A::CellSpan(r, c, _) | A::CellBody(r, c, _),
                InTable::Cell(row, column),
            ) => (*r, *c) = (row, column),
            _ => {}
        }
        placed
    }

    /// Makes it so in a cell, wherever that is.
    pub(crate) fn put_in_cell(&self, cell: &mut TableCell) {
        match self {
            A::CellFill(_, _, fill) => cell.fill.clone_from(fill),
            A::CellSpan(_, _, span) => (cell.row_span, cell.column_span) = *span,
            A::CellBody(_, _, body) => body.put(&mut cell.text),
            _ => {}
        }
    }

    /// The pictures it shows.
    pub(crate) fn images(&self) -> Vec<ImageId> {
        match self {
            A::Picture(picture) => picture.image().into_iter().collect(),
            A::Geometry(geometry) => geometry.image().into_iter().collect(),
            A::CellFill(_, _, Some(fill)) => image_of(fill).into_iter().collect(),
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

/// Adds the changes of a part that has settings of its own.
fn note_all<P: Attribute>(
    old: &P::Owner,
    new: &P::Owner,
    setting: impl Fn(P) -> A,
    changes: &mut Vec<Change<ShapeAttribute>>,
) {
    let part = P::changes(old, new).into_iter();
    changes.extend(part.map(|change| Change::new(setting(change.old), setting(change.new))));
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
            origin: _,
            binding,
            name,
            frame,
            placeholder,
            kind,
        } = old;
        note(name.clone(), new.name.clone(), A::Name, changes);
        note(binding.clone(), new.binding.clone(), A::Binding, changes);
        note(*placeholder, new.placeholder, A::Placeholder, changes);
        // A table cannot be turned: a shape is turned back before it becomes
        // one, and turned after it was one.
        let was_table = matches!(kind, ShapeKind::Table(_));
        if !was_table {
            note_all(frame, &new.frame, A::Frame, changes);
        }
        match (kind, &new.kind) {
            (ShapeKind::Geometry(one), ShapeKind::Geometry(two)) => {
                note_all(one, two, A::Geometry, changes);
            }
            (ShapeKind::Picture(one), ShapeKind::Picture(two)) => {
                note_all(one, two, A::Picture, changes);
            }
            (ShapeKind::Table(one), ShapeKind::Table(two)) if is_same_grid(one, two) => {
                table(one, two, changes);
            }
            (one, two) => note(one, two, |kind| A::Kind(Box::new(kind.clone())), changes),
        }
        if was_table {
            note_all(frame, &new.frame, A::Frame, changes);
        }
    }

    fn of(&self, shape: &Shape) -> Self {
        let table = match &shape.kind {
            ShapeKind::Table(table) => Some(table),
            _ => None,
        };
        let cell = |row: usize, column: usize| table.and_then(|table| table.cell(row, column));
        let found = match (self, &shape.kind) {
            (A::Name(_), _) => Some(A::Name(shape.name.clone())),
            (A::Binding(_), _) => Some(A::Binding(shape.binding.clone())),
            (A::Placeholder(_), _) => Some(A::Placeholder(shape.placeholder)),
            (A::Frame(frame), _) => Some(A::Frame(frame.of(&shape.frame))),
            (A::Geometry(part), ShapeKind::Geometry(geometry)) => {
                Some(A::Geometry(part.of(geometry)))
            }
            (A::Picture(part), ShapeKind::Picture(picture)) => Some(A::Picture(part.of(picture))),
            (A::TableStyle(_), _) => table.map(|table| A::TableStyle(table.style.clone())),
            (A::FirstRow(_), _) => table.map(|table| A::FirstRow(table.first_row)),
            (A::BandRows(_), _) => table.map(|table| A::BandRows(table.band_rows)),
            (A::ColumnWidth(at, _), _) => {
                let width = table.and_then(|table| table.columns.get(*at));
                width.map(|width| A::ColumnWidth(*at, *width))
            }
            (A::RowHeight(at, _), _) => {
                let row = table.and_then(|table| table.rows.get(*at));
                row.map(|row| A::RowHeight(*at, row.height))
            }
            (A::CellFill(r, c, _), _) => {
                cell(*r, *c).map(|cell| A::CellFill(*r, *c, cell.fill.clone()))
            }
            (A::CellSpan(r, c, _), _) => {
                cell(*r, *c).map(|cell| A::CellSpan(*r, *c, (cell.row_span, cell.column_span)))
            }
            (A::CellBody(r, c, body), _) => {
                cell(*r, *c).map(|cell| A::CellBody(*r, *c, body.of(&cell.text)))
            }
            (A::Kind(_) | A::Geometry(_) | A::Picture(_), _) => None,
        };
        // What the shape has none of is not what any change says it was.
        found.unwrap_or_else(|| A::Kind(Box::new(shape.kind.clone())))
    }

    fn put(&self, shape: &mut Shape) {
        match (self, &mut shape.kind) {
            (A::Name(name), _) => shape.name.clone_from(name),
            (A::Binding(binding), _) => shape.binding.clone_from(binding),
            (A::Placeholder(placeholder), _) => shape.placeholder = *placeholder,
            (A::Frame(frame), _) => frame.put(&mut shape.frame),
            (A::Kind(new), kind) => kind.clone_from(new),
            (A::Geometry(part), ShapeKind::Geometry(geometry)) => part.put(geometry),
            (A::Picture(part), ShapeKind::Picture(picture)) => part.put(picture),
            (_, ShapeKind::Table(table)) => self.put_table(table),
            _ => {}
        }
    }

    fn is_same_setting(&self, other: &Self) -> bool {
        match (self, other) {
            (A::Frame(a), A::Frame(b)) => a.is_same_setting(b),
            (A::Geometry(a), A::Geometry(b)) => a.is_same_setting(b),
            (A::Picture(a), A::Picture(b)) => a.is_same_setting(b),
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
    fn put_table(&self, table: &mut Table) {
        match self {
            A::CellFill(r, c, _) | A::CellSpan(r, c, _) | A::CellBody(r, c, _) => {
                let cells = table.rows.get_mut(*r).map(|row| &mut row.cells);
                if let Some(cell) = cells.and_then(|cells| cells.get_mut(*c)) {
                    self.put_in_cell(cell);
                }
            }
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
    // Those that get smaller, and then those that get bigger: at no time do
    // two merged cells overlap.
    let mut spans = (Vec::new(), Vec::new());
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
            let (old_span, new_span) = (span(old), span(new));
            let smaller = (old_span.0.min(new_span.0), old_span.1.min(new_span.1));
            let span = |span| A::CellSpan(r, c, span);
            note(old_span, smaller, span, &mut spans.0);
            note(smaller, new_span, span, &mut spans.1);
            note_all(
                &old.text,
                &new.text,
                |body| A::CellBody(r, c, body),
                changes,
            );
        }
    }
    changes.extend(spans.0);
    changes.extend(spans.1);
}
