//! Random presentations and edits, for tests that hold two ways of doing
//! the same thing against each other.

use crate::*;
use kernova_drawing::custom::{CustomPath, Step, Value};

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

    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    pub fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u32) as usize]
    }

    fn frame(&mut self) -> Frame {
        let mut side = |n| i64::from(self.below(n)) * 10_000;
        Frame::new(side(9), side(9), side(9) + 10_000, side(9) + 10_000)
    }

    fn color(&mut self) -> Color {
        match self.below(3) {
            0 => Color::theme(*self.one(&[ThemeSlot::Accent1, ThemeSlot::Text1])),
            _ => Color::rgb(200, 0, self.below(3) as u8),
        }
    }

    pub fn text(&mut self) -> &'static str {
        self.one(&["", "ab", "你好", "x y", "，", "one two", "a\nb", "é"])
    }

    fn format(&mut self) -> RunFormat {
        RunFormat {
            bold: self.one(&[None, Some(true), Some(false)]).to_owned(),
            size: self.one(&[None, Some(12.0), Some(40.0)]).to_owned(),
            color: self.chance(30).then(|| self.color()),
            ..RunFormat::default()
        }
    }

    pub fn paragraph(&mut self) -> TextParagraph {
        let runs = (0..self.below(4)).map(|_| {
            let field = self
                .chance(15)
                .then(|| (*self.one(&["slidenum", "datetime1"])).into());
            TextRun {
                text: match &field {
                    Some(_) => self.one(&["1", "二"]).to_string(),
                    None => self.text().to_owned(),
                },
                format: self.format(),
                field,
            }
        });
        let mut paragraph = TextParagraph {
            runs: runs.collect(),
            level: self.below(2) as u8,
            alignment: *self.one(&[None, Some(Alignment::Center)]),
            bullet: self
                .one(&[None, Some(Bullet::dot()), Some(Bullet::None)])
                .clone(),
            ..TextParagraph::default()
        };
        paragraph.normalize();
        paragraph
    }

    pub fn paragraphs(&mut self) -> Vec<TextParagraph> {
        (0..=self.below(3)).map(|_| self.paragraph()).collect()
    }
}

/// Changes a text a little, as typing, Enter, Backspace and a format button
/// do, or gives it anew.
pub(crate) fn change_text(paragraphs: &mut Vec<TextParagraph>, rng: &mut Rng) {
    let at = rng.below(paragraphs.len() as u32) as usize;
    let new = rng.paragraph();
    let text = rng.text();
    match rng.below(9) {
        0 => *paragraphs = rng.paragraphs(),
        1 => paragraphs.insert(at, new),
        2 if paragraphs.len() > 1 => drop(paragraphs.remove(at)),
        3 => {
            // Enter in the middle of a paragraph.
            let mut rest = paragraphs[at].clone();
            let half = rest.runs.len() / 2;
            paragraphs[at].runs.truncate(half);
            rest.runs.drain(..half);
            paragraphs.insert(at + 1, rest);
        }
        4 if at + 1 < paragraphs.len() => {
            let next = paragraphs.remove(at + 1);
            paragraphs[at].runs.extend(next.runs);
        }
        5 => paragraphs[at].level = rng.below(3) as u8,
        6 => {
            let format = rng.format();
            for run in &mut paragraphs[at].runs {
                run.format = format.clone();
            }
        }
        7 => paragraphs[at].runs.extend(new.runs),
        _ => {
            let runs = &mut paragraphs[at].runs;
            match runs.first_mut().filter(|run| run.field.is_none()) {
                Some(run) if rng.chance(50) => run.text.insert_str(0, text),
                Some(run) => drop(run.text.pop()),
                None => runs.insert(0, TextRun::new(text)),
            }
        }
    }
    paragraphs.iter_mut().for_each(TextParagraph::normalize);
}

fn png(rng: &mut Rng) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&(1 + rng.below(4)).to_be_bytes());
    png.extend_from_slice(&2u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

fn fill(pres: &Presentation, rng: &mut Rng) -> Fill {
    let images: Vec<ImageId> = pres.images().keys().copied().collect();
    match rng.below(4) {
        0 => Fill::None,
        1 if !images.is_empty() => Fill::from(picture_fill(*rng.one(&images))),
        _ => rng.color().into(),
    }
}

/// Puts in or takes out rows and columns of a table, merges its cells or
/// changes one.
fn random_table_change(tx: &mut Tx<'_>, id: ShapeId, rng: &mut Rng) -> Result<(), EditError> {
    let shape = tx.presentation().shape(id);
    let Some(ShapeKind::Table(table)) = shape.map(|shape| &shape.kind) else {
        return Ok(());
    };
    let table = table.clone();
    let axis = *rng.one(&[TableAxis::Rows, TableAxis::Columns]);
    let count = table.count(axis);
    let at = rng.below(count as u32) as usize;
    let few = 1 + rng.below(2) as usize;
    let fill = rng.color();
    let (r, c) = (
        rng.below(table.rows.len() as u32) as usize,
        rng.below(table.columns.len() as u32) as usize,
    );
    match rng.below(12) {
        0..=2 if count < 7 => {
            // Mostly like the one beside it.
            let like = match rng.chance(70) {
                true => at,
                false => rng.below(count as u32) as usize,
            };
            let at = at + rng.below(2) as usize;
            tx.insert_table_lines(id, axis, at, few, like)
        }
        0..=4 if count > few => {
            let at = at.min(count - few);
            tx.delete_table_lines(id, axis, at..at + few)
        }
        // As one does who gives the whole table anew.
        5 => tx.update_shape(id, |shape| {
            let ShapeKind::Table(table) = &mut shape.kind else {
                return;
            };
            let row = TableRow {
                height: 7,
                cells: vec![TableCell::default(); table.columns.len()],
            };
            if rng.chance(50) || table.rows.len() < 2 {
                table.rows.push(row);
            } else {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    (cell.row_span, cell.column_span) = (1, 1);
                }
                table.rows.remove(r);
                if rng.chance(30) {
                    table.rows.insert(0, row.clone());
                    table.rows.insert(1, row);
                }
            }
        }),
        6..=8 => tx.update_shape(id, |shape| {
            // Merges cells, or takes all that are merged apart.
            let ShapeKind::Table(table) = &mut shape.kind else {
                return;
            };
            let cells = || {
                (0..table.rows.len()).flat_map(|r| (0..table.columns.len()).map(move |c| (r, c)))
            };
            let is_free = |(r, c): (usize, usize)| {
                let cell = &table.rows[r].cells[c];
                table.owner(r, c) == (r, c) && (cell.row_span, cell.column_span) == (1, 1)
            };
            let high = 1 + rng.below(3) as usize;
            let wide = 1 + rng.below(3) as usize;
            let area = cells().filter(|(row, column)| {
                (r..r + high).contains(row) && (c..c + wide).contains(column)
            });
            let area: Vec<_> = area.collect();
            if area.len() == high * wide && area.iter().all(|cell| is_free(*cell)) {
                let cell = &mut table.rows[r].cells[c];
                (cell.row_span, cell.column_span) = (high as u32, wide as u32);
            } else {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    if rng.chance(70) {
                        (cell.row_span, cell.column_span) = (1, 1);
                    }
                }
            }
        }),
        9 => tx.update_cell(id, r, c, |cell| cell.fill = Some(fill.into())),
        _ => tx.update_cell(id, r, c, |cell| change_text(&mut cell.text.paragraphs, rng)),
    }
}

/// The same edits, mostly of tables.
pub(crate) fn random_table_edit(pres: &mut Presentation, rng: &mut Rng, ids: u64) -> Transaction {
    random_edit_of(pres, rng, ids, |tx, rng| {
        let pres = tx.presentation();
        let slides: Vec<SlideId> = pres.slides().iter().map(|s| s.id).collect();
        let is_table = |shape: &Shape| matches!(shape.kind, ShapeKind::Table(_));
        let tables = pres.shapes().filter(|(_, shape)| is_table(shape));
        let tables: Vec<ShapeId> = tables.map(|(_, shape)| shape.id).collect();
        if slides.is_empty() || rng.chance(5) {
            return random_change(tx, rng);
        }
        if tables.is_empty() || rng.chance(5) {
            let (slide, frame) = (*rng.one(&slides), rng.frame());
            return tx.add_table(slide, 4, 4, frame).map(drop);
        }
        // Mostly the same one.
        let table = if rng.chance(80) {
            tables[0]
        } else {
            *rng.one(&tables)
        };
        random_table_change(tx, table, rng)
    })
}

/// Puts in, changes or takes out a comment on a slide.
fn random_comment(tx: &mut Tx<'_>, slide: SlideId, rng: &mut Rng) -> Result<(), EditError> {
    let on = tx.presentation().slide(slide);
    let on = on.ok_or(EditError::SlideNotFound(slide))?;
    let shapes: Vec<ShapeId> = on.shapes.iter().map(|shape| shape.id).collect();
    let comments: Vec<CommentId> = on.comments.keys().copied().collect();
    let place = match rng.below(4) {
        0 => CommentPlace::Slide,
        1 => CommentPlace::Point {
            x: i64::from(rng.below(3)),
            y: 5,
        },
        _ if shapes.is_empty() => CommentPlace::Slide,
        _ => CommentPlace::Shape(*rng.one(&shapes)),
    };
    let by = |rng: &mut Rng| {
        let minute = i64::from(rng.below(30));
        Stamp::new(*rng.one(&["Ada", "Ben"]), Moment::new(minute * 60, 480))
    };
    // The ids are the same for a seed each time.
    let id = CommentId((0..4).fold(0, |id, _| id << 30 | u128::from(rng.below(1 << 30))));
    if comments.is_empty() || rng.chance(30) {
        let comment = Comment::new(place, by(rng), rng.text());
        return tx.put_comment(slide, id, comment);
    }
    let one = *rng.one(&comments);
    match rng.below(7) {
        0 | 1 => {
            let reply = Comment::new(CommentPlace::Slide, by(rng), rng.text());
            tx.put_reply(one, id, reply)
        }
        2 => tx.set_comment_text(one, rng.text()),
        3 => tx.resolve_comment(one, rng.chance(60)),
        4 => tx.move_comment(one, place),
        5 => tx.remove_comment(one),
        _ => {
            // What it is on goes.
            let gone = on.comments.values().find_map(|comment| match comment.on {
                CommentPlace::Shape(shape) => Some(shape),
                _ => None,
            });
            gone.map_or(Ok(()), |shape| tx.remove_shape(shape))
        }
    }
}

/// The same edits, mostly of comments and the shapes they are on.
pub(crate) fn random_comment_edit(pres: &mut Presentation, rng: &mut Rng, ids: u64) -> Transaction {
    random_edit_of(pres, rng, ids, |tx, rng| {
        let slides: Vec<SlideId> = tx.presentation().slides().iter().map(|s| s.id).collect();
        if slides.is_empty() || rng.chance(25) {
            return random_change(tx, rng);
        }
        let slide = *rng.one(&slides);
        random_comment(tx, slide, rng)
    })
}

/// One of the things a person does.
fn random_change(tx: &mut Tx<'_>, rng: &mut Rng) -> Result<(), EditError> {
    let pres = tx.presentation();
    let slides: Vec<SlideId> = pres.slides().iter().map(|slide| slide.id).collect();
    let shapes: Vec<ShapeId> = pres.shapes().map(|(_, shape)| shape.id).collect();
    if slides.is_empty() || rng.chance(8) {
        let layout = *rng.one(&Layout::ALL);
        return tx
            .add_slide(rng.below(slides.len() as u32 + 1) as usize, layout)
            .map(drop);
    }
    let slide = *rng.one(&slides);
    let fill = fill(pres, rng);
    let to = rng.below(slides.len() as u32) as usize;
    let frame = rng.frame();
    match rng.below(30) {
        0 => return tx.delete_slide(slide),
        1 | 2 => return tx.move_slide(slide, to),
        3 => return tx.duplicate_slide(slide).map(drop),
        4 => {
            let notes = format!("{}{}", rng.text(), rng.text());
            return tx.set_notes(slide, &notes);
        }
        5 => return tx.set_background(slide, (!fill.is_none()).then_some(fill)),
        6 => return tx.set_hidden(slide, rng.chance(50)),
        7 => return tx.apply_layout(slide, *rng.one(&Layout::ALL)),
        8 | 9 => return tx.add_text_box(slide, frame, rng.text()).map(drop),
        10 => {
            return tx
                .add_geometry(slide, rng.one(&["rect", "line"]), frame)
                .map(drop);
        }
        11 => return tx.add_table(slide, 3, 3, frame).map(drop),
        12 => return tx.insert_picture(slide, png(rng), Some(frame)).map(drop),
        13 if rng.chance(50) => {
            let mut theme = tx.presentation().theme().clone();
            theme.dark = rng.chance(50);
            theme.colors.accents[0] = Color::rgb(1, 2, rng.below(3) as u8);
            return tx.set_theme(theme);
        }
        13 => {
            let meta = Metadata {
                title: Some(rng.text().to_owned()),
                author: rng.chance(50).then(|| "我".to_owned()),
                ..Metadata::default()
            };
            return tx.set_meta(meta);
        }
        14..=17 => return random_comment(tx, slide, rng),
        _ => {}
    }
    if shapes.is_empty() {
        return Ok(());
    }
    let shape = *rng.one(&shapes);
    let order = *rng.one(&[
        ZOrder::Front,
        ZOrder::Back,
        ZOrder::Forward,
        ZOrder::Backward,
    ]);
    match rng.below(12) {
        0 => tx.remove_shape(shape),
        1 | 2 => tx.reorder_shape(shape, order),
        3 => tx.set_frame(shape, frame),
        4 => tx.update_shape(shape, |shape| {
            shape.name = rng.text().to_owned();
            if !matches!(shape.kind, ShapeKind::Table(_)) {
                shape.frame.rotation = f64::from(rng.below(3)) * 30.0;
                shape.frame.flip_h = rng.chance(50);
            }
            shape.frame.x += 10_000;
        }),
        // It becomes something else, as a placeholder does.
        5 if rng.chance(40) => {
            let images: Vec<ImageId> = tx.presentation().images().keys().copied().collect();
            tx.update_shape(shape, |shape| {
                shape.kind = match rng.below(3) {
                    0 if !images.is_empty() => ShapeKind::Picture(Picture::from(*rng.one(&images))),
                    1 => ShapeKind::Geometry(Geometry::default()),
                    _ => ShapeKind::Table(Table::new(2 + rng.below(2) as usize, 3, 100, 100)),
                };
                if matches!(shape.kind, ShapeKind::Table(_)) {
                    shape.frame.rotation = 0.0;
                    (shape.frame.flip_h, shape.frame.flip_v) = (false, false);
                }
            })
        }
        6 => random_table_change(tx, shape, rng),
        _ => tx.update_shape(shape, |shape| change_shape(shape, fill, rng)),
    }
}

/// A triangle whose top is `at` halves across.
fn freeform(at: i64) -> Freeform {
    let place = |x, y| [Value::Number(x), Value::Number(y)];
    let path = CustomPath {
        width: 2,
        height: 1,
        steps: vec![
            Step::MoveTo(place(at, 0)),
            Step::LineTo(place(2, 1)),
            Step::LineTo(place(0, 1)),
            Step::Close,
        ],
        ..CustomPath::default()
    };
    let custom = CustomGeometry {
        paths: vec![path],
        ..CustomGeometry::default()
    };
    Freeform::new(custom).expect("numbers can be read")
}

fn change_shape(shape: &mut Shape, fill: Fill, rng: &mut Rng) {
    match &mut shape.kind {
        ShapeKind::Geometry(geometry) => match rng.below(7) {
            0 => geometry.fill = fill,
            1 => {
                geometry.outline = rng.chance(70).then(|| Outline::new(rng.color(), 12_700));
            }
            2 => match *rng.one(&["ellipse", "roundRect", "rect", ""]) {
                "" => geometry.set_custom(freeform(rng.below(3) as i64)),
                preset => geometry.set_preset(preset),
            },
            3 => {
                geometry.text.anchor = *rng.one(&[None, Some(VerticalAnchor::Middle)]);
                geometry.text.wrap = rng.chance(50);
            }
            _ => change_text(&mut geometry.text.paragraphs, rng),
        },
        ShapeKind::Picture(picture) => match rng.below(6) {
            0 => picture.look.fill = fill,
            1 => picture.look.outline = rng.chance(70).then(|| Outline::new(rng.color(), 12_700)),
            2 => picture.look.form = Form::preset(rng.one(&["ellipse", "roundRect", "rect"])),
            3 => picture.look.colors.brightness = rng.below(3) as f32 / 4.0,
            4 => picture.look.alpha = 1.0 - rng.below(3) as f32 / 4.0,
            _ => picture.crop.left = f64::from(rng.below(3)) / 10.0,
        },
        ShapeKind::Table(table) => {
            let (rows, columns) = (table.rows.len(), table.columns.len());
            let r = (rng.below(3) as usize).min(rows - 1);
            let c = (rng.below(3) as usize).min(columns - 1);
            match rng.below(6) {
                0 => table.columns[c] = i64::from(rng.below(9)) * 10_000,
                1 => table.first_row = rng.chance(50),
                2 | 3 if rows > 1 && columns > 2 => {
                    // Merges two by two cells, or takes the merged apart.
                    let is_merged = |cell: &TableCell| (cell.row_span, cell.column_span) != (1, 1);
                    let mut cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
                    if cells.any(|cell| is_merged(cell)) {
                        for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                            (cell.row_span, cell.column_span) = (1, 1);
                        }
                    } else {
                        let cell = &mut table.rows[r.min(rows - 2)].cells[c.min(1)];
                        (cell.row_span, cell.column_span) = (2, 1 + rng.below(2));
                    }
                }
                4 => {
                    table.rows[r].cells[c].fill = (!fill.is_none()).then_some(fill);
                }
                _ => {
                    let cell = &mut table.rows[r].cells[c];
                    change_text(&mut cell.text.paragraphs, rng);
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

/// Makes a random edit of up to three changes, or none where the
/// presentation refuses it. What it adds gets ids from `ids` on.
pub(crate) fn random_edit(pres: &mut Presentation, rng: &mut Rng, ids: u64) -> Transaction {
    random_edit_of(pres, rng, ids, random_change)
}

fn random_edit_of(
    pres: &mut Presentation,
    rng: &mut Rng,
    ids: u64,
    change: impl Fn(&mut Tx<'_>, &mut Rng) -> Result<(), EditError>,
) -> Transaction {
    pres.skip_ids(ids);
    let before = pres.clone();
    let changes = 1 + rng.below(3);
    let made = pres.edit(Origin::User, |tx| {
        (0..changes).try_for_each(|_| change(tx, rng))
    });
    match made {
        Ok(((), transaction)) => transaction,
        Err(_) => {
            assert!(*pres == before, "a refused edit changes nothing");
            Transaction::default()
        }
    }
}

pub(crate) fn random_presentation(rng: &mut Rng) -> Presentation {
    let mut pres = Presentation::new();
    for _ in 0..8 + rng.below(8) {
        random_edit(&mut pres, rng, 0);
    }
    pres
}
