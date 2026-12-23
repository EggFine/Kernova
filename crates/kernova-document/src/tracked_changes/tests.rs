use super::*;
use crate::testing::{Rng, random_document, random_paragraph, random_range, random_stamp, seeds};
use crate::{ListRef, Moment, ParagraphProps, Run};

/// The blocks of a document as they are once the changes in it are accepted,
/// each with those that are one with it then.
fn finals(doc: &Document) -> Vec<Vec<BlockId>> {
    let mut all: Vec<Vec<BlockId>> = Vec::new();
    let mut goes_on = false;
    for block in doc.all_blocks() {
        match all.last_mut().filter(|_| goes_on) {
            Some(last) => last.push(block.id),
            None => all.push(vec![block.id]),
        }
        goes_on = doc.runs_on(block.id, View::Final);
    }
    let paragraph = |id: &BlockId| doc.paragraph(*id);
    all.retain(|ids| {
        let last = ids.last().and_then(paragraph);
        last.is_none_or(|last| last.mark_deleted().is_none())
            || ids
                .iter()
                .filter_map(paragraph)
                .any(|paragraph| !paragraph.shows_nothing(View::Final))
    });
    all
}

/// Where an offset in one of the blocks as they are in the end is.
fn place(doc: &Document, ids: &[BlockId], mut offset: usize) -> Position {
    let shows = |id: &&BlockId| !doc.paragraph(**id).unwrap().shows_nothing(View::Final);
    if offset == 0 {
        return Position::new(*ids.iter().find(shows).unwrap_or(&ids[0]), 0);
    }
    for id in ids {
        let shown = doc.paragraph(*id).unwrap().shown(View::Final);
        let len = shown.paragraph.len();
        if offset <= len {
            return Position::new(*id, shown.offset_of(offset));
        }
        offset -= len;
    }
    panic!("no such offset")
}

/// What the blocks of a document say, whatever their ids.
fn content(doc: &Document) -> Vec<Block> {
    let mut blocks = doc.all_blocks().to_vec();
    for block in &mut blocks {
        block.id = BlockId(0);
    }
    blocks
}

fn texts(doc: &Document) -> Vec<Vec<Run>> {
    let paragraphs = doc.all_blocks().iter().map(Block::as_paragraph);
    paragraphs
        .map(|paragraph| paragraph.map(|p| p.runs.clone()).unwrap_or_default())
        .collect()
}

/// A document in a few words, to see what went wrong.
fn sketch(doc: &Document) -> String {
    let edit = |sign: &str, edit: Option<&TrackedEdit>| {
        edit.map_or(String::new(), |edit| format!("{sign}{}", edit.by.author))
    };
    let lines = doc.all_blocks().iter().map(|block| {
        let Some(p) = block.as_paragraph() else {
            return format!("{:?} --", block.id.0);
        };
        let format = |format: &ParagraphFormat| {
            let set = &format.props;
            let props = (set.indent_left, set.page_break_before);
            format!("{} {props:?} {:?}", format.style, format.list.is_some())
        };
        let runs = p.runs.iter().map(|run| {
            let props = &run.props;
            format!(
                "{:?}[{}{}{}{}]",
                run.text,
                props.bold.map_or("", |_| "b"),
                edit("+", props.inserted()),
                edit("-", props.deleted()),
                props
                    .formatted()
                    .map_or(String::new(), |was| format!("~{}", was.by.author)),
            )
        });
        format!(
            "{} {}{}{}{} {}",
            block.id.0,
            runs.collect::<Vec<_>>().join(" "),
            edit(" +", p.mark_inserted()),
            edit(" -", p.mark_deleted()),
            p.cell
                .map_or(String::new(), |cell| format!(" cell {cell:?}")),
            format(&ParagraphFormat::of(p))
                + &p.formatted().map_or(String::new(), |was| {
                    format!(" was({}) {}", was.by.author, format(&was.format))
                }),
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn ada() -> Stamp {
    Stamp::new("Ada", Moment::new(95, 0))
}

fn doc_with(lines: &[&str]) -> Document {
    let mut builder = Document::builder();
    for line in lines {
        builder.push(Paragraph::with_text(*line));
    }
    builder.build()
}

/// What each tracked change is, whose, and the text it is on.
fn said(doc: &Document) -> Vec<(TrackedKind, String, String)> {
    let changes = doc.tracked_changes().into_iter().map(|change| {
        let text = doc.copy_fragment(change.range).unwrap();
        let text: Vec<String> = text.iter().map(Paragraph::text).collect();
        (change.kind, change.by.author.to_string(), text.join("¶"))
    });
    changes.collect()
}

fn change(kind: TrackedKind, by: &str, text: &str) -> (TrackedKind, String, String) {
    (kind, by.to_owned(), text.to_owned())
}

#[test]
fn what_is_taken_out_stays_and_what_was_just_put_in_goes() {
    let mut doc = doc_with(&["one two three"]);
    let block = doc.start().block;
    let at = |offset| Position::new(block, offset);
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    // "two" is replaced, and what is new goes after what it replaces.
    doc.edit_by(Origin::User, ada(), |tx| {
        let start = tx.delete(Range::new(at(4), at(7)))?;
        assert_eq!(start, at(4));
        let after = tx.doc().after_deleted(start);
        assert_eq!(after, at(7));
        tx.insert_text(after, "2x").map(drop)
    })
    .unwrap();
    use TrackedKind::{Deleted, Inserted};
    assert_eq!(doc.plain_text(), "one two2x three");
    let all = [change(Deleted, "Ada", "two"), change(Inserted, "Ada", "2x")];
    assert_eq!(said(&doc), all);
    assert_eq!(doc.tracked_changes()[0].by.at, Some(Moment::new(60, 0)));

    // One letter of it goes for good, unlike that of someone else's.
    let last = Range::new(at(8), at(9));
    doc.edit_by(Origin::User, ada(), |tx| tx.delete(last))
        .unwrap();
    assert_eq!(doc.plain_text(), "one two2 three");
    let ben = Stamp::new("Ben", Moment::new(300, 0));
    doc.edit_by(Origin::User, ben, |tx| tx.delete(Range::new(at(7), at(9))))
        .unwrap();
    let all = [
        change(Deleted, "Ada", "two"),
        change(Deleted, "Ben", "2 "),
        change(Inserted, "Ada", "2"),
    ];
    assert_eq!(said(&doc), all);
    assert_eq!(doc.shown(View::Final).plain_text(), "one three");
    assert_eq!(doc.shown(View::Original).plain_text(), "one two three");

    // Where things are in a view, and back.
    let shown = doc.paragraph(block).unwrap().shown(View::Final);
    assert_eq!(shown.paragraph.text(), "one three");
    assert_eq!((shown.shown_offset(6), shown.shown_offset(10)), (4, 5));
    assert_eq!((shown.offset_of(4), shown.offset_of(5)), (4, 10));
    assert_eq!(shown.pieces_of(2..6), [2..4, 9..11]);
}

#[test]
fn formatting_is_kept_as_it_was_at_first() {
    let mut doc = doc_with(&["one two"]);
    let block = doc.start().block;
    let word = Range::new(Position::new(block, 0), Position::new(block, 3));
    let mut format = |f: fn(&mut RunProps)| {
        doc.edit_tracked(Origin::User, ada(), |tx| tx.format_text(word, f))
            .unwrap();
        doc.paragraph(block).unwrap().runs[0].props.clone()
    };
    format(|props| props.bold = Some(true));
    let props = format(|props| props.italic = Some(true));
    assert_eq!(props.formatted().unwrap().props, RunProps::default());
    format(|props| props.italic = None);
    // As it was, it is no change.
    let props = format(|props| props.bold = None);
    assert_eq!(props, RunProps::default());
    // Comments are no formatting.
    format(|props| props.bold = Some(true));
    assert_eq!(said(&doc), [change(TrackedKind::Formatted, "Ada", "one")]);
    doc.edit(Origin::User, |tx| tx.reject_all()).unwrap();
    assert_eq!(doc, doc_with(&["one two"]));
}

#[test]
fn paragraphs_are_cut_and_joined() {
    let mut original = doc_with(&["Title", "one", "two"]);
    let ids: Vec<BlockId> = original.blocks().iter().map(|block| block.id).collect();
    original
        .edit(Origin::User, |tx| {
            tx.set_paragraph_style(ids[0], StyleId::heading(1))
        })
        .unwrap();
    let mut doc = original.clone();
    // Enter after the title, and what is written there.
    let (new, _) = doc
        .edit_tracked(Origin::User, ada(), |tx| {
            let new = tx.split_block(Position::new(ids[0], 5))?;
            tx.insert_text(new, "New")?;
            Ok(new.block)
        })
        .unwrap();
    // Text and its paragraph are one change, and that it is no heading is
    // part of it.
    use TrackedKind::{Deleted, Inserted};
    assert_eq!(said(&doc), [change(Inserted, "Ada", "¶New")]);
    assert_eq!(doc.paragraph(new).unwrap().style, StyleId::NORMAL);
    assert!(doc.runs_on(ids[0], View::Original) && !doc.runs_on(ids[0], View::Final));
    assert_eq!(content(&doc.shown(View::Original)), content(&original));

    // The next two become one.
    let gap = Range::new(Position::new(ids[1], 3), Position::new(ids[2], 0));
    doc.edit_tracked(Origin::User, ada(), |tx| tx.delete(gap))
        .unwrap();
    assert_eq!(said(&doc)[1], change(Deleted, "Ada", "¶"));
    assert!(doc.runs_on(ids[1], View::Final));
    assert_eq!(doc.shown(View::Final).plain_text(), "Title\nNew\nonetwo");
    // An assistant is given them as one, too.
    doc.edit_tracked(Origin::Ai, ada(), |tx| {
        tx.update_paragraph(ids[1], |paragraph| {
            assert_eq!(paragraph.text(), "onetwo");
            paragraph.runs = vec![Run::new("one and two")];
        })
    })
    .unwrap();
    assert_eq!(
        doc.shown(View::Final).plain_text(),
        "Title\nNew\none and two"
    );
    doc.edit(Origin::User, |tx| tx.reject_all()).unwrap();
    assert_eq!(content(&doc), content(&original));
}

#[derive(Clone, Debug)]
enum Change {
    Type(usize, usize, String),
    Delete((usize, usize), (usize, usize)),
    Enter(usize, usize),
    Format((usize, usize), (usize, usize), usize),
    Style(usize, StyleId),
    Indent(usize, usize),
    Rewrite(usize, Vec<Run>),
    Add(usize, Vec<Paragraph>),
    Remove(usize),
    Paste(usize, usize, Vec<Paragraph>),
    List(usize),
}

impl Change {
    fn random(doc: &Document, rng: &mut Rng) -> Change {
        let blocks = doc.all_blocks();
        let spot = |rng: &mut Rng, near: Option<usize>| loop {
            let place = match near {
                Some(near) => (near + rng.below(3)).min(blocks.len() - 1),
                None => rng.below(blocks.len()),
            };
            let Some(paragraph) = blocks[place].as_paragraph() else {
                if let Some(near) = near {
                    return (near, 0);
                }
                continue;
            };
            let mut offset = rng.below(paragraph.len() + 1);
            while !paragraph.is_char_boundary(offset) {
                offset -= 1;
            }
            return (place, offset);
        };
        let at = spot(rng, None);
        let some = |rng: &mut Rng| {
            (0..rng.below(3) + 1)
                .map(|_| random_paragraph(rng))
                .collect()
        };
        match rng.below(20) {
            0..=3 => Change::Type(at.0, at.1, ["x", "yz ", "字"][rng.below(3)].to_owned()),
            4..=7 => {
                // Whole tables that go are not tracked yet.
                let to = spot(rng, Some(at.0));
                let (first, last) = (at.0.min(to.0), at.0.max(to.0));
                let mut cells = blocks[first..=last].iter().map(cell_of);
                let cell = cells.next().flatten();
                match cells.all(|other| other == cell) {
                    true => Change::Delete(at, to),
                    false => Change::Delete(at, (at.0, 0)),
                }
            }
            8 | 9 => Change::Enter(at.0, at.1),
            10 | 11 => Change::Format(at, spot(rng, Some(at.0)), rng.below(5)),
            12 => {
                let style = [StyleId::NORMAL, StyleId::QUOTE, StyleId::heading(2)];
                Change::Style(at.0, style[rng.below(3)].clone())
            }
            13 => Change::Indent(at.0, rng.below(3)),
            14 => Change::Rewrite(at.0, random_paragraph(rng).runs),
            15 => Change::Add(at.0, some(rng)),
            16 | 17 => Change::Remove(at.0),
            18 => Change::Paste(at.0, at.1, some(rng)),
            _ => Change::List(at.0),
        }
    }

    /// Makes the change, with places in what is left once the changes in the
    /// document are accepted.
    fn make(&self, tx: &mut Tx<'_>) -> Result<(), EditError> {
        let blocks = finals(tx.doc());
        let at =
            |tx: &Tx<'_>, (block, offset): (usize, usize)| place(tx.doc(), &blocks[block], offset);
        match self.clone() {
            Change::Type(block, offset, text) => {
                let at = at(tx, (block, offset));
                tx.insert_text(at, &text).map(drop)
            }
            Change::Delete(from, to) => {
                let range = Range::new(at(tx, from), at(tx, to));
                tx.delete(range).map(drop)
            }
            Change::Enter(block, offset) => {
                let at = at(tx, (block, offset));
                tx.split_block(at).map(drop)
            }
            Change::Format(from, to, what) => {
                let range = Range::new(at(tx, from), at(tx, to));
                tx.format_text(range, |props| match what {
                    0 => props.bold = Some(true),
                    1 => props.bold = None,
                    2 => props.font_size = Some(9.0),
                    3 => props.italic = Some(true),
                    _ => {
                        // What it shows is no formatting.
                        *props = RunProps {
                            image: props.image,
                            field: props.field,
                            ..RunProps::default()
                        }
                    }
                })
            }
            Change::Style(block, style) => tx.set_paragraph_style(blocks[block][0], style),
            Change::Indent(block, what) => {
                tx.update_paragraph(blocks[block][0], |paragraph| match what {
                    0 => paragraph.props.indent_left = Some(12.0),
                    1 => paragraph.props.page_break_before = Some(true),
                    _ => paragraph.props = ParagraphProps::default(),
                })
            }
            Change::Rewrite(block, runs) => {
                tx.update_paragraph(blocks[block][0], |paragraph| paragraph.runs = runs)
            }
            Change::Add(block, new) => tx.insert_paragraphs(Some(blocks[block][0]), new).map(drop),
            Change::Remove(block) => tx.remove_block(blocks[block][0]),
            Change::Paste(block, offset, new) => {
                let at = at(tx, (block, offset));
                tx.insert_fragment(at, new).map(drop)
            }
            Change::List(block) => {
                let list = tx.doc().lists().keys().next_back().copied();
                let list = list.map(|list| ListRef { list, level: 0 });
                tx.set_list(blocks[block][0], list)
            }
        }
    }
}

/// A document without tracked changes, or comments, which are not tracked.
fn plain_document(rng: &mut Rng) -> Document {
    let mut documents = std::iter::repeat_with(|| random_document(rng).shown(View::Final));
    documents.find(|doc| doc.comments().is_empty()).unwrap()
}

/// The same edits, tracked and not: accepted, they come to the same, and
/// rejected, to nothing.
#[test]
fn accepting_makes_and_rejecting_unmakes_what_was_edited() {
    let mut formats = 0;
    let mut edits = 0;
    for seed in seeds(600) {
        let mut rng = Rng::new(seed);
        let original = plain_document(&mut rng);
        let (mut plain, mut tracked) = (original.clone(), original.clone());
        for _ in 0..rng.below(12) + 1 {
            let change = Change::random(&plain, &mut rng);
            let by = random_stamp(&mut rng);
            let before = tracked.clone();
            assert_eq!(
                finals(&tracked).len(),
                plain.all_blocks().len(),
                "{seed} {change:?}\n{}\n{}",
                sketch(&tracked),
                sketch(&plain)
            );
            let done = plain.edit(Origin::User, |tx| change.make(tx));
            let marked = tracked.edit_tracked(Origin::User, by, |tx| change.make(tx));
            if done.is_ok() && matches!(marked, Err(EditError::BrokenTable(_))) {
                // The table of one cell went with its paragraph.
                plain = tracked.shown(View::Final);
                continue;
            }
            assert_eq!(
                done.is_ok(),
                marked.is_ok(),
                "{seed} {change:?} {:?} {marked:?}\n{}\n{}",
                done.err(),
                sketch(&before),
                sketch(&plain),
            );
            let Ok((_, marked)) = marked else { continue };
            edits += 1;

            let accepted = tracked.shown(View::Final);
            let rejected = tracked.shown(View::Original);
            let story = || {
                let docs = [
                    ("before", &before),
                    ("after", &tracked),
                    ("accepted", &accepted),
                    ("plain", &plain),
                    ("rejected", &rejected),
                    ("original", &original),
                ];
                let docs = docs.map(|(name, doc)| format!("{name}:\n{}\n", sketch(doc)));
                format!("{seed} {change:?}\n{}", docs.concat())
            };
            assert!(texts(&accepted) == texts(&plain), "accept {}", story());
            assert!(
                content(&rejected) == content(&original),
                "reject {}",
                story()
            );
            if content(&accepted) != content(&plain) {
                formats += 1;
                if std::env::var_os("SHOW").is_some() {
                    println!("format {}\n", story());
                }
                plain = accepted;
            }
            let mut undone = tracked.clone();
            undone.apply(&marked.inverted()).unwrap();
            assert_eq!(undone, before, "{seed}");
        }
    }
    println!("{formats} of {edits} differ in a paragraph's format");
}

/// Whichever way the changes are gone through, one by one or by stretches of
/// text, all of them accepted or rejected is the same.
#[test]
fn changes_can_be_gone_through_in_any_order() {
    for seed in seeds(600) {
        let mut rng = Rng::new(seed);
        let mut doc = plain_document(&mut rng);
        for _ in 0..rng.below(8) + 1 {
            let by = random_stamp(&mut rng);
            let change = Change::random(&doc.shown(View::Final), &mut rng);
            let _ = doc.edit_tracked(Origin::User, by, |tx| change.make(tx));
        }
        let accept = rng.chance(50);
        let view = [View::Original, View::Final][usize::from(accept)];
        let all = doc.shown(view);
        let before = doc.clone();
        let mut left = 200;
        while doc.has_tracked_changes() {
            left -= 1;
            assert!(left > 0, "{seed}\n{}\n{}", sketch(&before), sketch(&doc));
            let changes = doc.tracked_changes();
            assert!(!changes.is_empty(), "{seed} {}", sketch(&doc));
            let change = changes[rng.below(changes.len())].clone();
            let range = match rng.chance(50) {
                true => None,
                false => Some(random_range(&doc, &mut rng)),
            };
            let was = doc.clone();
            let (_, made) = doc
                .edit(Origin::User, |tx| match (range, accept) {
                    (None, true) => tx.accept(&change),
                    (None, false) => tx.reject(&change),
                    (Some(range), true) => tx.accept_in(range),
                    (Some(range), false) => tx.reject_in(range),
                })
                .unwrap_or_else(|error| {
                    assert_eq!(error, EditError::AcrossStories);
                    Default::default()
                });
            assert!(
                range.is_some() || !made.is_empty(),
                "{seed} {change:?}\n{}",
                sketch(&was)
            );
        }
        // The mark that ends a paragraph before a table stays if it goes
        // before the text does, and so an empty paragraph does.
        let kept = |doc: &Document| -> Vec<Vec<Run>> {
            let texts = texts(doc).into_iter();
            texts.filter(|runs| !runs.is_empty()).collect()
        };
        assert!(
            kept(&doc) == kept(&all),
            "{seed}\n{}\n\n{}\n\n{}",
            sketch(&before),
            sketch(&doc),
            sketch(&all)
        );
    }
}
