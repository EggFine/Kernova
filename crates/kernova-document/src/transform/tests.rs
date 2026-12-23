use super::*;
use crate::Document;
use crate::testing::{Rng, looks_right, random_document, random_edit, seeds};
use kernova_history::Undoable;

const PRIORITIES: [Priority; 4] = [
    Priority {
        left: Side::A,
        wins: Side::A,
    },
    Priority {
        left: Side::A,
        wins: Side::B,
    },
    Priority {
        left: Side::B,
        wins: Side::A,
    },
    Priority {
        left: Side::B,
        wins: Side::B,
    },
];

/// Makes `count` edits of a session in a copy of a document, and gives them
/// as one, joined as a burst of typing is or left as they are.
fn edits_of(doc: &Document, session: u32, count: usize, rng: &mut Rng) -> Transaction {
    let mut copy = doc.clone();
    copy.set_session(session);
    let joins = rng.below(2) == 0;
    let mut all = Transaction::default();
    for _ in 0..count {
        let edit = random_edit(&mut copy, rng);
        match joins {
            true => all.absorb(edit),
            false => all.steps.extend(edit.steps),
        }
    }
    all
}

/// A document's blocks and tables, in a few lines.
fn show(doc: &Document) -> String {
    let mut lines = vec![String::new()];
    for (id, paragraph) in doc.paragraphs() {
        let cell = paragraph
            .cell
            .map(|cell| (cell.table.0, cell.row, cell.column));
        let runs: Vec<_> = paragraph.runs.iter().map(|run| &run.text).collect();
        lines.push(format!("{id} {} {cell:?} {runs:?}", paragraph.style));
    }
    for (id, table) in doc.tables() {
        let rows: Vec<_> = table.rows.iter().map(|row| row.id).collect();
        let columns: Vec<_> = table.columns.iter().map(|column| column.id).collect();
        lines.push(format!(
            "{id} {rows:?} x {columns:?}, {:?}",
            table.reaches()
        ));
    }
    lines.join("\n")
}

/// Whether a document is one that could be opened from a file.
fn is_sound(doc: &Document) -> bool {
    let json = serde_json::to_string(doc).unwrap();
    let Ok(mut back) = serde_json::from_str::<Document>(&json) else {
        return false;
    };
    for (id, image) in doc.images() {
        back.set_image_bytes(*id, image.bytes.clone());
    }
    back == *doc
}

/// Applies two edits of the same document in both orders, and checks that
/// the documents come out the same and sound, and that both can be undone.
fn check_both_orders(doc: &Document, a: &Transaction, b: &Transaction, priority: Priority) {
    let (a_after, b_after) = a.meet(b, priority);
    let context = || {
        format!(
            "{priority:?}{}\na: {:?}\nb: {:?}\na after b: {:?}\nb after a: {:?}",
            show(doc),
            a.steps,
            b.steps,
            a_after.steps,
            b_after.steps
        )
    };
    let run = |first: &Transaction, second: &Transaction| {
        let mut copy = doc.clone();
        copy.apply(first).unwrap();
        for step in &second.steps {
            if let Err(error) = copy.apply_step(step) {
                panic!("{error}: {step:#?}\n{}", context());
            }
        }
        copy
    };
    let (mut one, mut other) = (run(a, &b_after), run(b, &a_after));
    let differ = || format!("differ:{}\n{}\n{}", show(&one), show(&other), context());
    assert!(one == other, "{}", differ());

    let steps = one.settle().unwrap();
    assert_eq!(other.settle().unwrap(), steps);
    assert!(one == other);
    assert!(is_sound(&one), "unsound:{}\n{}", show(&one), context());
    assert!(looks_right(&one) && looks_right(&other), "{}", context());

    // Back the way it came.
    for step in steps.iter().rev() {
        one.apply_step(&step.inverted()).unwrap();
    }
    one.apply(&b_after.inverted())
        .unwrap_or_else(|error| panic!("{error} {}", context()));
    one.apply(&a.inverted()).unwrap();
    assert_eq!(&one, doc);
    assert!(looks_right(&one), "{}", context());
}

fn check_random(seeds: std::ops::Range<u64>, count: usize) {
    for seed in seeds {
        let mut rng = Rng::new(seed);
        let doc = random_document(&mut rng);
        let edits = |rng: &mut Rng| rng.below(count) + 1;
        let (of_a, of_b) = (edits(&mut rng), edits(&mut rng));
        let a = edits_of(&doc, 1, of_a, &mut rng);
        let b = edits_of(&doc, 2, of_b, &mut rng);
        let priority = PRIORITIES[rng.below(4)];
        let checked = std::panic::catch_unwind(|| check_both_orders(&doc, &a, &b, priority));
        assert!(checked.is_ok(), "seed {seed}, up to {count} edits each");
    }
}

#[test]
fn two_edits_lead_to_the_same_whichever_goes_first() {
    check_random(seeds(8_000), 1);
}

#[test]
fn two_bursts_of_edits_lead_to_the_same_whichever_goes_first() {
    check_random(seeds(2_000), 6);
}
