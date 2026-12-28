//! Random workbooks and edits, for tests that hold two ways of doing the
//! same thing against each other.

use crate::*;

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

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u32) as usize]
    }

    fn cell(&mut self) -> CellRef {
        CellRef::new(self.below(9), self.below(5))
    }

    fn range(&mut self) -> CellRange {
        let start = self.cell();
        let end = CellRef::new(start.row + self.below(4), start.col + self.below(3));
        CellRange::new(start, end)
    }
}

/// A reference as someone might write it.
fn reference(book: &Workbook, rng: &mut Rng) -> String {
    let abs = |rng: &mut Rng| if rng.below(4) == 0 { "$" } else { "" };
    let at = |rng: &mut Rng, at: CellRef| {
        let (col, row) = (abs(rng), abs(rng));
        format!("{col}{}{row}{}", column_name(at.col), at.row + 1)
    };
    let sheet = match rng.below(4) {
        0 => {
            let name = rng.one(book.sheets()).name().to_owned();
            if formula::ast::needs_quotes(&name) {
                format!("'{name}'!")
            } else {
                format!("{name}!")
            }
        }
        _ => String::new(),
    };
    let area = match rng.below(9) {
        0..=3 => {
            let cell = rng.cell();
            at(rng, cell)
        }
        4..=6 => {
            let range = rng.range();
            format!("{}:{}", at(rng, range.start), at(rng, range.end))
        }
        7 => {
            let col = rng.below(4);
            format!("{}:{}", column_name(col), column_name(col + 1))
        }
        _ => {
            let row = rng.below(8);
            format!("{}:{}", row + 1, row + 2)
        }
    };
    sheet + &area
}

fn formula(book: &Workbook, rng: &mut Rng) -> String {
    let mut one = reference(book, rng);
    let kind = rng.below(4);
    let place = one.rsplit('!').next().unwrap_or_default();
    let whole = !place.contains(|c: char| c.is_ascii_digit())
        || !place.contains(|c: char| c.is_ascii_alphabetic());
    if kind > 1 && whole {
        // It would spill over the whole sheet, which takes its time.
        one = format!("MAX({one})");
    }
    match kind {
        0 => format!("SUM({one})+1"),
        1 => format!("COUNT({one},{})", reference(book, rng)),
        2 => format!("IF({one}=1,\"A1\",0)"),
        _ => one,
    }
}

/// Puts something in a cell: at times a formula as a file has it, which
/// Kernova cannot read and has to follow all the same.
fn put(tx: &mut Tx<'_>, sheet: SheetId, at: CellRef, rng: &mut Rng) -> Result<(), EditError> {
    if rng.below(8) == 0 {
        let one = reference(tx.workbook(), rng).to_lowercase();
        let text = format!("SUM( 表1[[#This Row],[A1]] ,{one};\"B2\")");
        return tx.set_cell(sheet, at, Cell::formula(text));
    }
    if rng.below(12) == 0 {
        let end = CellRef::new(at.row + rng.below(3), at.col + rng.below(3));
        let text = formula(tx.workbook(), rng);
        let entered = tx.set_array_formula(sheet, CellRange::new(at, end), &text);
        // Not over a part of another.
        return entered.or(Ok(()));
    }
    let text = cell_text(tx.workbook(), rng);
    tx.set_input(sheet, at, &text)
}

fn some_sheet(book: &Workbook, rng: &mut Rng) -> SheetId {
    rng.one(book.sheets()).id()
}

fn cell_text(book: &Workbook, rng: &mut Rng) -> String {
    match rng.below(5) {
        0 => String::new(),
        1 | 2 => format!("={}", formula(book, rng)),
        3 => format!("t{}", rng.below(5)),
        _ => rng.below(9).to_string(),
    }
}

/// Something said about a cell.
fn random_comment(tx: &mut Tx<'_>, sheet: SheetId, rng: &mut Rng) -> Result<(), EditError> {
    let some_text = |rng: &mut Rng| format!("说{}", rng.below(4));
    let by = |rng: &mut Rng| {
        let author = ["Ada", "Ben"][rng.below(2) as usize];
        Stamp::new(author, Moment::new(i64::from(rng.below(3)), 0))
    };
    let book = tx.workbook();
    let on = book.sheet(sheet).expect("a sheet");
    let comments: Vec<(CommentId, CellRef)> = on
        .props()
        .comments
        .iter()
        .map(|(id, comment)| (*id, comment.on))
        .collect();
    let some = |rng: &mut Rng| comments.get(rng.below(comments.len().max(1) as u32) as usize);
    let at = match some(rng) {
        Some((_, at)) if rng.below(3) > 0 => *at,
        _ => rng.cell(),
    };
    match (rng.below(12), some(rng)) {
        (0 | 1, Some((id, _))) => tx.set_comment_text(sheet, *id, &some_text(rng)),
        (2, Some((id, _))) => tx.resolve_comment(sheet, *id, rng.below(3) > 0),
        (3 | 4, Some((id, _))) => tx.remove_comment(sheet, *id),
        (5..=7, _) => {
            let mut note = on.note(at).cloned().unwrap_or_default();
            match rng.below(5) {
                0 => return tx.set_note(sheet, at, None),
                1 => note.shown = !note.shown,
                2 => {
                    note.frame = Some(Anchor::Cell {
                        from: Corner {
                            cell: rng.cell(),
                            ..Corner::default()
                        },
                        width: 10,
                        height: 10,
                    })
                }
                _ => note.text = kernova_shapes::text::TextBody::from_text(&some_text(rng)),
            }
            tx.set_note(sheet, at, Some(note))
        }
        _ => {
            let id = CommentId((0..4).fold(0, |id, _| id << 30 | u128::from(rng.below(1 << 30))));
            let comment = Comment::new(at, by(rng), some_text(rng));
            tx.put_comment(sheet, id, at, comment)
        }
    }
}

/// The same edits, mostly of comments and of where cells are.
pub(crate) fn random_comment_edit(book: &mut Workbook, rng: &mut Rng, mark: &str) -> Transaction {
    edit_of(book, rng, |tx, rng| match rng.below(4) {
        0 => random_change(tx, rng, mark),
        _ => {
            let sheet = some_sheet(tx.workbook(), rng);
            random_comment(tx, sheet, rng)
        }
    })
}

/// A workbook with some comments.
pub(crate) fn random_comments(rng: &mut Rng) -> Workbook {
    let mut book = random_workbook(rng);
    for _ in 0..4 {
        random_comment_edit(&mut book, rng, "");
    }
    book
}

/// One of the things a person does. `mark` tells names given on one side
/// from those on the other, now and then.
fn random_change(tx: &mut Tx<'_>, rng: &mut Rng, mark: &str) -> Result<(), EditError> {
    let sheet = some_sheet(tx.workbook(), rng);
    let (at, range) = (rng.cell(), rng.range());
    let count = 1 + rng.below(3);
    match rng.below(50) {
        46..=49 => random_comment(tx, sheet, rng),
        0..=7 => {
            for _ in 0..=rng.below(4) {
                let at = rng.cell();
                put(tx, sheet, at, rng)?;
            }
            Ok(())
        }
        8 | 9 => {
            let (bold, size) = (rng.below(2) == 0, 8.0 + rng.below(4) as f32);
            tx.update_style(sheet, range, |style| {
                if bold {
                    style.bold = !style.bold;
                } else {
                    style.font_size = Some(size);
                }
            })
        }
        10..=12 => tx.insert_rows(sheet, at.row, count),
        13..=15 => tx.delete_rows(sheet, at.row, count),
        16 => tx.insert_columns(sheet, at.col, count),
        17 => tx.delete_columns(sheet, at.col, 1),
        18 | 19 => {
            let left_to_right = rng.below(4) == 0;
            let start = range.start;
            let key = SortKey {
                line: if left_to_right { start.row } else { start.col },
                descending: rng.below(2) == 0,
            };
            tx.sort(
                sheet,
                range,
                &SortOptions {
                    keys: vec![key],
                    left_to_right,
                    ..SortOptions::default()
                },
            )
        }
        20..=22 => {
            let to = if rng.below(3) == 0 {
                some_sheet(tx.workbook(), rng)
            } else {
                sheet
            };
            tx.move_range(sheet, range, to, at)
        }
        23 => tx.copy_range(sheet, range, sheet, at),
        // Not over an array formula.
        24 | 25 => tx.merge(sheet, range).or(Ok(())),
        26 => tx.unmerge(sheet, range),
        27 => tx.set_column_width(sheet, at.col, Some(f64::from(rng.below(30)))),
        28 => tx.set_row_height(sheet, at.row, (rng.below(3) > 0).then_some(20.0)),
        29 => {
            tx.set_auto_filter(sheet, Some(range))?;
            let condition = ColumnFilter::Values {
                texts: [rng.below(9).to_string()].into(),
                blanks: rng.below(2) == 0,
            };
            tx.filter_column(sheet, range.start.col, Some(condition))
        }
        30 => {
            let mut page = tx
                .workbook()
                .sheet(sheet)
                .expect("a sheet")
                .props()
                .page
                .clone();
            page.print_area = (rng.below(3) > 0).then_some(range);
            tx.set_page_setup(sheet, page)
        }
        31 | 32 => {
            let name = format!("名{}", rng.below(2));
            let text = reference(tx.workbook(), rng);
            tx.define_name(&name, (rng.below(4) > 0).then_some(&text), sheet)
        }
        33 => {
            let name = format!("新{mark}{}", rng.below(4));
            let index = rng.below(tx.workbook().sheets().len() as u32 + 1);
            let new = tx.add_sheet(Some(&name), Some(index as usize))?;
            let text = format!("={}", formula(tx.workbook(), rng));
            tx.set_input(new, at, &text)?;
            tx.update_style(new, range, |style| style.italic = true)
        }
        34 => tx.delete_sheet(sheet),
        35 => {
            let index = rng.below(tx.workbook().sheets().len() as u32);
            tx.move_sheet(sheet, index as usize)
        }
        37..=44 => random_object(tx, sheet, rng),
        36 => {
            let name = format!("改 {mark}{}", rng.below(4));
            tx.rename_sheet(sheet, &name)
        }
        _ => match rng.below(3) {
            0 => tx.set_active(sheet),
            1 => tx.set_sheet_hidden(sheet, rng.below(2) == 0),
            _ => tx.freeze(sheet, Some(at)),
        },
    }
}

fn anchor(rng: &mut Rng) -> Anchor {
    let mut length = || i64::from(rng.below(4)) * 100_000;
    let (x, y, width, height) = (length(), length(), length(), length());
    let from = Corner {
        cell: rng.cell(),
        x,
        y,
    };
    let to = rng.range().end;
    let to = Corner {
        cell: CellRef::new(from.cell.row + to.row / 2, from.cell.col + to.col / 2),
        x: width,
        y: height,
    };
    match rng.below(6) {
        0 => Anchor::Page {
            x,
            y,
            width,
            height,
        },
        1 => Anchor::Cell {
            from,
            width,
            height,
        },
        _ => Anchor::Cells { from, to },
    }
}

/// A chart of cells as a file or a person might say where they are.
fn chart(book: &Workbook, rng: &mut Rng) -> Chart {
    use kernova_chart::model::{Group, Name, Numbers, Series};
    let source = |rng: &mut Rng| match rng.below(5) {
        0 => format!("({},{})", reference(book, rng), reference(book, rng)),
        1 => "[1]别处!$A$1:$A$3".to_owned(),
        _ => reference(book, rng),
    };
    let series = (0..=rng.below(2)).map(|id| Series {
        id,
        name: Name {
            source: source(rng),
            text: "旧名".into(),
        },
        values: Numbers {
            source: source(rng),
            ..Numbers::new([1.0, 2.0])
        },
        ..Series::default()
    });
    let group = Group {
        series: series.collect(),
        ..Group::default()
    };
    Chart {
        groups: vec![group],
        ..Chart::default()
    }
}

/// Puts a chart, a shape or a picture over the cells, or changes one.
fn random_object(tx: &mut Tx<'_>, sheet: SheetId, rng: &mut Rng) -> Result<(), EditError> {
    let there: Vec<ObjectId> = (tx.workbook().sheets().iter())
        .flat_map(|sheet| sheet.objects().into_iter().map(|object| object.id))
        .collect();
    if there.is_empty() || rng.below(6) == 0 {
        let kind = match rng.below(4) {
            0 => {
                let data = vec![rng.below(3) as u8; 9];
                let image = ImageData {
                    figure: None,
                    editing: None,
                    format: ImageFormat::Png,
                    width: 1,
                    height: 1,
                    bytes: data.into(),
                };
                let image = tx.add_image(image)?;
                ObjectKind::Picture(Box::new(Picture::from(image)))
            }
            1 => ObjectKind::Shape(Box::new(SheetShape {
                text_from: reference(tx.workbook(), rng),
                ..SheetShape::default()
            })),
            _ => ObjectKind::Chart(Box::new(chart(tx.workbook(), rng))),
        };
        return tx
            .add_object(sheet, Object::new("", anchor(rng), kind))
            .map(|_| ());
    }
    let id = *rng.one(&there);
    match rng.below(10) {
        0 => tx.remove_object(id),
        1 => {
            let to = [
                Arrange::ToFront,
                Arrange::Forward,
                Arrange::Backward,
                Arrange::ToBack,
            ];
            tx.arrange_object(id, *rng.one(&to))
        }
        2 => {
            let new = chart(tx.workbook(), rng);
            tx.update_object(id, |object| {
                if let ObjectKind::Chart(chart) = &mut object.kind {
                    **chart = new;
                }
                Ok(())
            })
        }
        3 => {
            let anchor = anchor(rng);
            tx.update_object(id, |object| {
                object.anchor = anchor;
                Ok(())
            })
        }
        _ => {
            let from = reference(tx.workbook(), rng);
            tx.update_object(id, |object| {
                random_setting(object, &from, rng);
                Ok(())
            })
        }
    }
}

/// Changes one or two of an object's own settings.
fn random_setting(object: &mut Object, from: &str, rng: &mut Rng) {
    use kernova_chart::model::{Axis, Group, Kind, Look, Numbers, Series, Title, Words};
    let color = match rng.below(3) {
        0 => Color::theme(ThemeSlot::Accent2),
        n => Color::rgb(n as u8, 0, 9),
    };
    let word = *rng.one(&["甲", "乙", "ab"]);
    let paragraph = |text: &str| {
        let body = kernova_shapes::text::TextBody::from_text(text);
        body.paragraphs.into_iter().next().unwrap_or_default()
    };
    match rng.below(8) {
        0 => object.name = word.to_owned(),
        1 => object.hidden = !object.hidden,
        _ => {}
    }
    let which = rng.below(9);
    match &mut object.kind {
        ObjectKind::Picture(picture) => {
            match which {
                0 => picture.look.fill = color.into(),
                1 => {
                    let line = kernova_drawing::style::Outline::new(color, 12_700);
                    picture.look.outline = Some(line);
                }
                2 => picture.look.form = Form::preset("ellipse"),
                3 => picture.look.colors.contrast = 0.25,
                4 => picture.look.alpha = 0.5,
                _ => picture.crop.left = f64::from(which) / 20.0,
            }
            object.rotation = f64::from(rng.below(3)) * 90.0;
        }
        ObjectKind::Shape(shape) => {
            let paragraphs = &mut shape.geometry.text.paragraphs;
            match which {
                0..=3 => {
                    let at = rng.below(paragraphs.len() as u32) as usize;
                    let mut text = paragraphs[at].text();
                    text.insert_str(0, word);
                    paragraphs[at] = paragraph(&text);
                }
                4 => paragraphs.push(paragraph(word)),
                5 => shape.geometry.fill = color.into(),
                6 => shape.geometry.preset = "ellipse".into(),
                _ => shape.text_from = from.to_owned(),
            }
        }
        ObjectKind::Chart(chart) => {
            let ids = chart.series().map(|(_, series)| series.id);
            let next = ids.max().map_or(0, |id| id + 1);
            let count = chart.series().count() as u32;
            let any = rng.below(count.max(1)) as usize;
            match which {
                0 => {
                    chart.title = match chart.title {
                        Some(_) if rng.below(2) == 0 => None,
                        _ => Some(Title::typed(word)),
                    }
                }
                1 => {
                    let title = chart.title.get_or_insert_default();
                    title.words = Words::Linked {
                        source: from.to_owned(),
                        text: String::new(),
                    };
                    title.overlay = rng.below(2) == 0;
                }
                2 => {
                    if let Some(series) = chart.series_mut().nth(any) {
                        series.look = Look::filled(color);
                        series.name = word.into();
                    }
                }
                3 => {
                    if let Some(series) = chart.series_mut().nth(any) {
                        series.values.source = from.to_owned();
                    }
                }
                4 if !chart.groups.is_empty() => {
                    let series = Series {
                        id: next,
                        values: Numbers {
                            source: from.to_owned(),
                            ..Numbers::default()
                        },
                        ..Series::default()
                    };
                    let group = rng.below(chart.groups.len() as u32) as usize;
                    let list = &mut chart.groups[group].series;
                    list.insert(rng.below(list.len() as u32 + 1) as usize, series);
                }
                5 => {
                    let mut left = any;
                    for group in &mut chart.groups {
                        if left < group.series.len() {
                            group.series.remove(left);
                            break;
                        }
                        left -= group.series.len();
                    }
                }
                6 if chart.groups.len() > 1 => {
                    let last = chart.groups.pop().expect("more than one");
                    chart.groups[0].series.extend(last.series);
                }
                6 => {
                    let series = chart
                        .groups
                        .first_mut()
                        .and_then(|group| group.series.pop());
                    chart.groups.push(Group {
                        kind: Kind::Line(Default::default()),
                        series: series.into_iter().collect(),
                        ..Group::default()
                    });
                }
                7 => {
                    let id = rng.below(3);
                    match chart.axes.iter().position(|axis| axis.id == id) {
                        Some(at) => drop(chart.axes.remove(at)),
                        None => chart.axes.push(Axis {
                            id,
                            title: (rng.below(2) == 0).then(|| Title::typed(word)),
                            ..Axis::default()
                        }),
                    }
                }
                _ => {
                    for axis in &mut chart.axes {
                        axis.max = Some(f64::from(rng.below(3)));
                        if let Some(title) = &mut axis.title {
                            title.overlay = !title.overlay;
                        }
                    }
                    if let Some(group) = chart.groups.first_mut() {
                        group.vary_colors = !group.vary_colors;
                    }
                }
            }
        }
    }
}

/// The seeds a random test runs with: `count` of them, or as many as
/// `KERNOVA_SEEDS` says, from `KERNOVA_FIRST_SEED` on.
pub(crate) fn seeds(count: u64) -> std::ops::Range<u64> {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = number("KERNOVA_FIRST_SEED").unwrap_or(1);
    first..first + number("KERNOVA_SEEDS").unwrap_or(count)
}

/// Makes a random edit of up to three changes, or none where the workbook
/// refuses it.
pub(crate) fn random_edit(book: &mut Workbook, rng: &mut Rng, mark: &str) -> Transaction {
    edit_of(book, rng, |tx, rng| random_change(tx, rng, mark))
}

/// The same, mostly of the objects.
pub(crate) fn random_object_edit(book: &mut Workbook, rng: &mut Rng, mark: &str) -> Transaction {
    edit_of(book, rng, |tx, rng| match rng.below(5) {
        0 => random_change(tx, rng, mark),
        _ => {
            let sheet = SheetId(1 + u64::from(rng.below(3)));
            match tx.workbook().sheet(sheet) {
                Some(_) => random_object(tx, sheet, rng),
                None => Ok(()),
            }
        }
    })
}

/// A workbook with an object or two.
pub(crate) fn random_objects(rng: &mut Rng) -> Workbook {
    let mut book = random_workbook(rng);
    for _ in 0..2 {
        random_object_edit(&mut book, rng, "");
    }
    book
}

fn edit_of(
    book: &mut Workbook,
    rng: &mut Rng,
    change: impl Fn(&mut Tx<'_>, &mut Rng) -> Result<(), EditError>,
) -> Transaction {
    let changes = 1 + rng.below(3);
    let before = book.clone();
    let made = book.edit(Origin::User, |tx| {
        for _ in 0..changes {
            change(tx, rng)?;
        }
        Ok(())
    });
    match made {
        Ok(((), transaction)) => {
            assert_calculated(book);
            transaction
        }
        Err(_) => {
            assert!(*book == before, "a refused edit changes nothing");
            Transaction::default()
        }
    }
}

pub(crate) fn random_workbook(rng: &mut Rng) -> Workbook {
    let mut book = Workbook::new();
    book.edit(Origin::User, |tx| {
        tx.add_sheet(Some("Data"), None)?;
        tx.add_sheet(Some("表 三"), None)?;
        for sheet in 1..=3 {
            for _ in 0..12 {
                let at = rng.cell();
                put(tx, SheetId(sheet), at, rng)?;
            }
        }
        Ok(())
    })
    .expect("a workbook to start from");
    for _ in 0..rng.below(4) {
        random_edit(&mut book, rng, "");
    }
    book
}

/// Whether the workbook keeps what it promises: saving and reading it gives
/// the same.
pub(crate) fn is_sound(book: &Workbook) -> bool {
    let json = serde_json::to_string(book).expect("a workbook is saved");
    serde_json::from_str::<Workbook>(&json).is_ok_and(|mut back| {
        for (id, image) in book.images() {
            back.set_image_bytes(*id, image.bytes.clone());
        }
        back == *book
    })
}

/// Fails if a formula gives something else than when everything is
/// calculated from the start.
fn assert_calculated(book: &Workbook) {
    let mut afresh = book.clone();
    afresh.engine = Default::default();
    afresh.recalculate();
    for (now, right) in book.sheets().iter().zip(afresh.sheets()) {
        let spills = |book: &Workbook| book.spills(now.id()).collect::<Vec<_>>();
        assert_eq!(spills(book), spills(&afresh), "{}", now.name());
        for ((at, now), (_, right)) in now.cells().zip(right.cells()) {
            assert_eq!(now.content, right.content, "{at}");
        }
    }
}
