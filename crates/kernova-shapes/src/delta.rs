//! Changes to the text of a shape, a cell of a table on a slide or a slide's
//! notes, letter by letter.
//!
//! For this, a text is one long row: the letters of its first paragraph,
//! the end of that paragraph, the letters of the second, and so on. It is
//! counted in bytes, with one for the end of a paragraph, which carries the
//! paragraph's settings, and one for a field, which is a letter of its own.
//! A change goes along the row and says of each stretch whether it is kept,
//! kept with other settings, or taken out, and what is put in before it. The
//! end of the last paragraph is always kept.

use crate::attribute::{ParagraphAttribute, RunAttribute};
use crate::text::{TextParagraph, TextRun};
use kernova_history::{Attribute, Change, Priority, Side, make, text_changes};
use std::collections::VecDeque;

/// Something in a text: letters of one format, a field, or the end of a
/// paragraph with its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Run(TextRun),
    /// A paragraph without its runs.
    End(Box<TextParagraph>),
}

/// What is done to a stretch of text.
#[derive(Clone, Debug, PartialEq)]
pub enum TextOp {
    /// This much stays as it is.
    Keep(usize),
    /// This much stays, with other formatting.
    Format(usize, Vec<Change<RunAttribute>>),
    /// The end of a paragraph stays, and its settings change.
    Paragraph(Vec<Change<ParagraphAttribute>>),
    /// A field stays, but shows something else or is of another type.
    Field {
        old: Box<TextRun>,
        new: Box<TextRun>,
    },
    Insert(Vec<Piece>),
    Delete(Vec<Piece>),
}

/// A change to a text: what is done along it, from its start on. What comes
/// after the last of it stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextDelta {
    ops: Vec<TextOp>,
}

impl Piece {
    fn len(&self) -> usize {
        match self {
            Piece::Run(run) if run.field.is_none() => run.text.len(),
            _ => 1,
        }
    }

    /// The first `at` bytes, and the rest.
    fn split(self, at: usize) -> (Option<Piece>, Option<Piece>) {
        if at == 0 {
            return (None, Some(self));
        }
        match self {
            Piece::Run(mut run) if at < run.text.len() && run.field.is_none() => {
                let rest = TextRun {
                    text: run.text.split_off(at),
                    ..run.clone()
                };
                (Some(Piece::Run(run)), Some(Piece::Run(rest)))
            }
            whole => (Some(whole), None),
        }
    }
}

/// The pieces of paragraphs, in order.
fn pieces(paragraphs: &[TextParagraph]) -> impl Iterator<Item = Piece> {
    paragraphs.iter().flat_map(|paragraph| {
        let runs = paragraph.runs.iter().cloned().map(Piece::Run);
        let end = TextParagraph {
            runs: Vec::new(),
            ..paragraph.clone()
        };
        runs.chain([Piece::End(Box::new(end))])
    })
}

fn size(pieces: &[Piece]) -> usize {
    pieces.iter().map(Piece::len).sum()
}

/// Adds a piece, joined with the last one if both are letters of one format.
fn push_piece(pieces: &mut Vec<Piece>, piece: Piece) {
    match (pieces.last_mut(), piece) {
        (Some(Piece::Run(last)), Piece::Run(run))
            if last.field.is_none() && run.field.is_none() && last.format == run.format =>
        {
            last.text.push_str(&run.text);
        }
        (_, piece) => pieces.push(piece),
    }
}

/// Text that is taken from the front.
struct Reader {
    pieces: VecDeque<Piece>,
}

impl Reader {
    fn of(pieces: impl IntoIterator<Item = Piece>) -> Reader {
        Reader {
            pieces: pieces.into_iter().collect(),
        }
    }

    /// The next piece, or as much of it as `most` bytes. `None` at the end,
    /// or if `most` ends inside a letter.
    fn take(&mut self, most: usize) -> Option<Piece> {
        let piece = self.pieces.pop_front()?;
        if let Piece::Run(run) = &piece
            && run.field.is_none()
            && !run.text.is_char_boundary(most.min(run.text.len()))
        {
            return None;
        }
        let (first, rest) = piece.split(most);
        if let Some(rest) = rest {
            self.pieces.push_front(rest);
        }
        first
    }

    /// Goes past what must be there; `None` if it is not.
    fn skip(&mut self, gone: &Piece) -> Option<()> {
        let Piece::Run(run) = gone else {
            return (self.take(1)? == *gone).then_some(());
        };
        let mut left = run.text.as_str();
        while !left.is_empty() {
            let there = self.take(if run.field.is_some() { 1 } else { left.len() })?;
            match &there {
                Piece::Run(one) if one.field.is_none() && run.field.is_none() => {
                    if one.format != run.format {
                        return None;
                    }
                    left = left.strip_prefix(one.text.as_str())?;
                }
                _ => return (there == *gone).then_some(()),
            }
        }
        Some(())
    }
}

impl TextOp {
    /// How much of the text before the change it is about.
    fn len(&self) -> usize {
        match self {
            TextOp::Keep(len) | TextOp::Format(len, _) => *len,
            TextOp::Paragraph(_) | TextOp::Field { .. } => 1,
            TextOp::Insert(_) => 0,
            TextOp::Delete(pieces) => size(pieces),
        }
    }

    /// The first `at` bytes of it, and the rest.
    fn split(self, at: usize) -> (TextOp, Option<TextOp>) {
        if at >= self.len() {
            return (self, None);
        }
        match self {
            TextOp::Keep(len) => (TextOp::Keep(at), Some(TextOp::Keep(len - at))),
            TextOp::Format(len, changes) => (
                TextOp::Format(at, changes.clone()),
                Some(TextOp::Format(len - at, changes)),
            ),
            TextOp::Delete(pieces) => {
                let mut rest = Reader::of(pieces);
                let mut first = Vec::new();
                let mut left = at;
                while left > 0 {
                    let Some(piece) = rest.take(left) else { break };
                    left -= piece.len().min(left);
                    first.push(piece);
                }
                let rest = rest.pieces.into_iter().collect();
                (TextOp::Delete(first), Some(TextOp::Delete(rest)))
            }
            whole => (whole, None),
        }
    }

    fn inverted(&self) -> TextOp {
        fn back<A: Clone>(changes: &[Change<A>]) -> Vec<Change<A>> {
            changes.iter().cloned().map(Change::inverted).collect()
        }
        match self {
            TextOp::Keep(len) => TextOp::Keep(*len),
            TextOp::Format(len, changes) => TextOp::Format(*len, back(changes)),
            TextOp::Paragraph(changes) => TextOp::Paragraph(back(changes)),
            TextOp::Field { old, new } => TextOp::Field {
                old: new.clone(),
                new: old.clone(),
            },
            TextOp::Insert(pieces) => TextOp::Delete(pieces.clone()),
            TextOp::Delete(pieces) => TextOp::Insert(pieces.clone()),
        }
    }

    /// Changes a piece that stays; `false` if it is not what this is for.
    fn change(&self, piece: &mut Piece) -> bool {
        match (self, piece) {
            (TextOp::Keep(_), _) => true,
            (TextOp::Format(_, changes), Piece::Run(run)) => {
                changes.iter().all(|change| make(change, &mut run.format))
            }
            (TextOp::Paragraph(changes), Piece::End(end)) => {
                changes.iter().all(|change| make(change, end))
            }
            (TextOp::Field { old, new }, Piece::Run(run)) => {
                let fits = *run == **old;
                run.clone_from(new);
                fits
            }
            _ => false,
        }
    }
}

impl TextDelta {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// What is done along the text, from its start on.
    pub fn ops(&self) -> &[TextOp] {
        &self.ops
    }

    /// The change that takes this one back.
    pub fn inverted(&self) -> TextDelta {
        let mut back = TextDelta::default();
        self.ops.iter().for_each(|op| back.push(op.inverted()));
        back.trimmed()
    }

    /// Adds an operation, as a part of the last one where it can be. What is
    /// put in where something is taken out always comes first.
    fn push(&mut self, op: TextOp) {
        match (self.ops.last_mut(), op) {
            (_, TextOp::Keep(0) | TextOp::Format(0, _)) => {}
            (_, TextOp::Insert(pieces) | TextOp::Delete(pieces)) if pieces.is_empty() => {}
            (_, TextOp::Format(len, changes)) if changes.is_empty() => {
                self.push(TextOp::Keep(len));
            }
            (_, TextOp::Paragraph(changes)) if changes.is_empty() => self.push(TextOp::Keep(1)),
            (Some(TextOp::Keep(last)), TextOp::Keep(len)) => *last += len,
            (Some(TextOp::Format(last, one)), TextOp::Format(len, two)) if *one == two => {
                *last += len;
            }
            (Some(TextOp::Insert(last)), TextOp::Insert(pieces))
            | (Some(TextOp::Delete(last)), TextOp::Delete(pieces)) => {
                pieces.into_iter().for_each(|piece| push_piece(last, piece));
            }
            (Some(TextOp::Delete(_)), insert @ TextOp::Insert(_)) => {
                let deleted = self.ops.pop().expect("the one just seen");
                self.push(insert);
                self.ops.push(deleted);
            }
            (_, op) => self.ops.push(op),
        }
    }

    /// Without what it keeps at the end.
    fn trimmed(mut self) -> TextDelta {
        while matches!(self.ops.last(), Some(TextOp::Keep(_))) {
            self.ops.pop();
        }
        self
    }

    /// The change that turns one list of paragraphs into another, both
    /// normalized.
    pub fn between(old: &[TextParagraph], new: &[TextParagraph]) -> TextDelta {
        // The text by itself, with a sign that no text holds for each field
        // and each end of a paragraph. The last end stays whatever happens.
        let plain = |paragraphs: &[TextParagraph]| {
            let mut text = String::new();
            for piece in pieces(paragraphs) {
                match &piece {
                    Piece::Run(run) if run.field.is_none() => text.push_str(&run.text),
                    Piece::Run(_) => text.push('\u{2}'),
                    Piece::End(_) => text.push('\u{1}'),
                }
            }
            text.pop();
            text
        };
        let (from, to) = (plain(old), plain(new));
        let (mut old, mut new) = (Reader::of(pieces(old)), Reader::of(pieces(new)));
        let mut delta = TextDelta::default();
        let mut at = 0;
        let kept = |delta: &mut TextDelta, old: &mut Reader, new: &mut Reader, len: usize| {
            let mut left = len;
            while left > 0 {
                let one = old.take(left).expect("text that is there");
                let two = new.take(one.len()).expect("the same text");
                // The new one has more formats in it than the old one.
                let (one, rest) = one.split(two.len());
                if let Some(rest) = rest {
                    old.pieces.push_front(rest);
                }
                left -= two.len();
                delta.keep(&one.expect("some text"), &two);
            }
        };
        let taken = |reader: &mut Reader, len: usize| {
            let mut pieces = Vec::new();
            let mut left = len;
            while left > 0 {
                let piece = reader.take(left).expect("text that is there");
                left -= piece.len();
                pieces.push(piece);
            }
            pieces
        };
        for (removed, added) in text_changes(&from, &to) {
            kept(&mut delta, &mut old, &mut new, removed.start - at);
            delta.push(TextOp::Insert(taken(&mut new, added.len())));
            delta.push(TextOp::Delete(taken(&mut old, removed.len())));
            at = removed.end;
        }
        kept(&mut delta, &mut old, &mut new, from.len() + 1 - at);
        delta.trimmed()
    }

    /// Keeps a piece, which is now another one of the same text.
    fn keep(&mut self, old: &Piece, new: &Piece) {
        let len = old.len();
        match (old, new) {
            (Piece::Run(one), Piece::Run(two)) => {
                if (&one.text, &one.field) != (&two.text, &two.field) && one.field.is_some() {
                    self.push(TextOp::Field {
                        old: Box::new(one.clone()),
                        new: Box::new(two.clone()),
                    });
                    return;
                }
                let changes = RunAttribute::changes(&one.format, &two.format);
                self.push(TextOp::Format(len, changes));
            }
            (Piece::End(one), Piece::End(two)) => {
                self.push(TextOp::Paragraph(ParagraphAttribute::changes(one, two)));
            }
            _ => unreachable!("a letter and the end of a paragraph differ"),
        }
    }

    /// Makes the change; `None` if the text is not the one it is for.
    pub fn apply(&self, paragraphs: &[TextParagraph]) -> Option<Vec<TextParagraph>> {
        let mut text = Reader::of(pieces(paragraphs));
        let mut out: Vec<TextParagraph> = Vec::with_capacity(paragraphs.len());
        let mut runs: Vec<Piece> = Vec::new();
        let mut put = |piece: Piece| match piece {
            Piece::End(end) => {
                let runs = std::mem::take(&mut runs).into_iter();
                let mut paragraph = *end;
                paragraph.runs = runs
                    .filter_map(|piece| match piece {
                        Piece::Run(run) => Some(run),
                        Piece::End(_) => None,
                    })
                    .collect();
                out.push(paragraph);
            }
            run => push_piece(&mut runs, run),
        };
        for op in &self.ops {
            if let TextOp::Insert(pieces) = op {
                pieces.iter().cloned().for_each(&mut put);
                continue;
            }
            if let TextOp::Delete(pieces) = op {
                pieces.iter().try_for_each(|gone| text.skip(gone))?;
                continue;
            }
            let mut left = op.len();
            while left > 0 {
                let mut piece = text.take(left)?;
                left -= piece.len();
                if !op.change(&mut piece) {
                    return None;
                }
                put(piece);
            }
        }
        text.pieces.into_iter().for_each(&mut put);
        // Everything ends with the end of a paragraph.
        (runs.is_empty() && !out.is_empty()).then_some(out)
    }
}

/// The operations of a change, taken as far as wanted at a time.
struct Ops {
    ops: VecDeque<TextOp>,
}

impl Ops {
    fn of(delta: &TextDelta) -> Ops {
        Ops {
            ops: delta.ops.iter().cloned().collect(),
        }
    }

    /// What is put in here, if something is.
    fn inserted(&mut self) -> Option<Vec<Piece>> {
        match self.ops.front() {
            Some(TextOp::Insert(_)) => match self.ops.pop_front() {
                Some(TextOp::Insert(pieces)) => Some(pieces),
                _ => None,
            },
            _ => None,
        }
    }

    /// How far the next operation goes: past everything once there is none.
    fn len(&self) -> usize {
        self.ops.front().map_or(usize::MAX, TextOp::len)
    }

    fn take(&mut self, len: usize) -> TextOp {
        let Some(op) = self.ops.pop_front() else {
            return TextOp::Keep(len);
        };
        let (first, rest) = op.split(len);
        if let Some(rest) = rest {
            self.ops.push_front(rest);
        }
        first
    }
}

/// Two changes to one text, each as it is after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextsMet {
    pub a: TextDelta,
    pub b: TextDelta,
    /// Whether something the first did does not hold after the second, and
    /// the other way round.
    pub lost: (bool, bool),
}

/// Takes two changes to one text past each other. Both sets of letters put
/// in stay, but for those put in the middle of what the other takes out;
/// what one takes out goes, whatever the other set on it.
pub fn meet_texts(a: &TextDelta, b: &TextDelta, priority: Priority) -> TextsMet {
    let (mut one, mut two) = (Ops::of(a), Ops::of(b));
    let mut met = TextsMet::default();
    // Whether what is right before is taken out by one, and by the other.
    let mut taken = (false, false);
    loop {
        let (put_a, put_b) = (one.inserted(), two.inserted());
        let inside =
            |taken: bool, ops: &Ops| taken && matches!(ops.ops.front(), Some(TextOp::Delete(_)));
        // Put in the middle of what the other takes out, it goes too.
        let (gone_a, gone_b) = (inside(taken.1, &two), inside(taken.0, &one));
        let mut put = |side: Side| {
            let (pieces, gone) = match side {
                Side::A => (put_a.clone(), gone_a),
                Side::B => (put_b.clone(), gone_b),
            };
            let Some(pieces) = pieces else { return };
            let TextsMet { a, b, lost } = &mut met;
            let (own, other, lost) = match side {
                Side::A => (a, b, &mut lost.0),
                Side::B => (b, a, &mut lost.1),
            };
            if gone {
                other.push(TextOp::Delete(pieces));
                *lost = true;
            } else {
                other.push(TextOp::Keep(size(&pieces)));
                own.push(TextOp::Insert(pieces));
            }
        };
        let order = match priority.left {
            Side::A => [Side::A, Side::B],
            Side::B => [Side::B, Side::A],
        };
        order.into_iter().for_each(&mut put);

        let len = one.len().min(two.len());
        if len == usize::MAX {
            break;
        }
        let (x, y) = (one.take(len), two.take(len));
        taken = (
            matches!(x, TextOp::Delete(_)),
            matches!(y, TextOp::Delete(_)),
        );
        match (x, y) {
            (TextOp::Delete(_), TextOp::Delete(_)) => {}
            (TextOp::Delete(pieces), op) => {
                met.lost.1 |= !matches!(op, TextOp::Keep(_));
                met.a.push(TextOp::Delete(changed(pieces, &op)));
            }
            (op, TextOp::Delete(pieces)) => {
                met.lost.0 |= !matches!(op, TextOp::Keep(_));
                met.b.push(TextOp::Delete(changed(pieces, &op)));
            }
            (x, y) => {
                let (x, y) = kept_by_both(x, y, len, priority.wins, &mut met.lost);
                met.a.push(x);
                met.b.push(y);
            }
        }
    }
    met.a = met.a.trimmed();
    met.b = met.b.trimmed();
    met
}

/// Pieces that go, as they are once `op` was made on them.
fn changed(mut pieces: Vec<Piece>, op: &TextOp) -> Vec<Piece> {
    for piece in &mut pieces {
        op.change(piece);
    }
    pieces
}

/// The settings of two changes that both set: each after the other.
fn settings_meet<A: Attribute>(
    a: &[Change<A>],
    b: &[Change<A>],
    wins: Side,
    lost: &mut (bool, bool),
) -> (Vec<Change<A>>, Vec<Change<A>>) {
    let after = |own: &[Change<A>], other: &[Change<A>], wins: bool, lost: &mut bool| {
        let after = own.iter().filter_map(|change| {
            let same = |two: &&Change<A>| two.new.is_same_setting(&change.new);
            let Some(two) = other.iter().find(same) else {
                return Some(change.clone());
            };
            if two.new == change.new {
                return None;
            }
            *lost |= !wins;
            wins.then(|| Change::new(two.new.clone(), change.new.clone()))
        });
        after.collect::<Vec<_>>()
    };
    let one = after(a, b, wins == Side::A, &mut lost.0);
    (one, after(b, a, wins == Side::B, &mut lost.1))
}

/// Two operations on the same stretch, which both keep.
fn kept_by_both(
    a: TextOp,
    b: TextOp,
    len: usize,
    wins: Side,
    lost: &mut (bool, bool),
) -> (TextOp, TextOp) {
    match (a, b) {
        (TextOp::Format(_, x), TextOp::Format(_, y)) => {
            let (x, y) = settings_meet(&x, &y, wins, lost);
            (TextOp::Format(len, x), TextOp::Format(len, y))
        }
        (TextOp::Paragraph(x), TextOp::Paragraph(y)) => {
            let (x, y) = settings_meet(&x, &y, wins, lost);
            (TextOp::Paragraph(x), TextOp::Paragraph(y))
        }
        (TextOp::Field { old, new }, TextOp::Format(_, changes)) => {
            let (field, format) = field_meets_format(*old, *new, &changes);
            (field, format)
        }
        (TextOp::Format(_, changes), TextOp::Field { old, new }) => {
            let (field, format) = field_meets_format(*old, *new, &changes);
            (format, field)
        }
        (TextOp::Field { new: x, .. }, TextOp::Field { new: y, .. }) => {
            if x == y {
                return (TextOp::Keep(1), TextOp::Keep(1));
            }
            let field = |old, new| TextOp::Field { old, new };
            match wins {
                Side::A => {
                    lost.1 = true;
                    (field(y, x), TextOp::Keep(1))
                }
                Side::B => {
                    lost.0 = true;
                    (TextOp::Keep(1), field(x, y))
                }
            }
        }
        // One of them leaves it as it is.
        (a, b) => (a, b),
    }
}

/// A field that becomes another one, and its format that is changed: both
/// happen.
fn field_meets_format(
    mut old: TextRun,
    mut new: TextRun,
    changes: &[Change<RunAttribute>],
) -> (TextOp, TextOp) {
    let before = new.format.clone();
    for change in changes {
        change.new.put(&mut old.format);
        change.new.put(&mut new.format);
    }
    let changes = RunAttribute::changes(&before, &new.format);
    let field = TextOp::Field {
        old: Box::new(old),
        new: Box::new(new),
    };
    (field, TextOp::Format(1, changes))
}

impl TextDelta {
    /// This change and one made right after it, as one.
    pub fn then(&self, next: &TextDelta) -> TextDelta {
        let (mut first, mut second) = (Ops::of(self), Ops::of(next));
        let mut both = TextDelta::default();
        loop {
            // What the second puts in, and what the first takes out, the
            // other one never sees.
            if let Some(pieces) = second.inserted() {
                both.push(TextOp::Insert(pieces));
                continue;
            }
            if matches!(first.ops.front(), Some(TextOp::Delete(_))) {
                both.push(first.take(usize::MAX));
                continue;
            }
            if let Some(mut pieces) = first.inserted() {
                let len = size(&pieces).min(second.len());
                let mut text = Reader::of(std::mem::take(&mut pieces));
                let op = second.take(len);
                let mut left = len;
                let mut stays = Vec::new();
                while left > 0 {
                    let Some(mut piece) = text.take(left) else {
                        break;
                    };
                    left -= piece.len();
                    if !matches!(op, TextOp::Delete(_)) {
                        op.change(&mut piece);
                        stays.push(piece);
                    }
                }
                both.push(TextOp::Insert(stays));
                if !text.pieces.is_empty() {
                    let rest = text.pieces.into_iter().collect();
                    first.ops.push_front(TextOp::Insert(rest));
                }
                continue;
            }
            let len = first.len().min(second.len());
            if len == usize::MAX {
                break;
            }
            let (x, y) = (first.take(len), second.take(len));
            both.push(one_after_other(x, y, len));
        }
        both.trimmed()
    }
}

/// Two operations made on the same stretch, one after the other, neither of
/// which puts anything in, and of which the first takes nothing out.
fn one_after_other(first: TextOp, second: TextOp, len: usize) -> TextOp {
    fn joined<A: Attribute>(first: Vec<Change<A>>, second: Vec<Change<A>>) -> Vec<Change<A>> {
        let mut all = first;
        for change in second {
            let same = |one: &Change<A>| one.new.is_same_setting(&change.new);
            match all.iter().position(same) {
                Some(at) if all[at].old == change.new => drop(all.remove(at)),
                Some(at) => all[at].new = change.new,
                None => all.push(change),
            }
        }
        all
    }
    match (first, second) {
        (first, TextOp::Keep(_)) => first,
        (TextOp::Keep(_), second) => second,
        // It was not yet as the second one found it.
        (first, TextOp::Delete(pieces)) => TextOp::Delete(changed(pieces, &first.inverted())),
        (TextOp::Format(_, one), TextOp::Format(_, two)) => TextOp::Format(len, joined(one, two)),
        (TextOp::Paragraph(one), TextOp::Paragraph(two)) => TextOp::Paragraph(joined(one, two)),
        (TextOp::Field { old, new }, second) => {
            let mut piece = Piece::Run(*new);
            second.change(&mut piece);
            match piece {
                Piece::Run(new) => field_op(*old, new),
                Piece::End(_) => unreachable!("a field stays one"),
            }
        }
        (first, TextOp::Field { old, new }) => {
            let mut piece = Piece::Run(*old);
            first.inverted().change(&mut piece);
            match piece {
                Piece::Run(old) => field_op(old, *new),
                Piece::End(_) => unreachable!("a field stays one"),
            }
        }
        (first, _) => first,
    }
}

fn field_op(old: TextRun, new: TextRun) -> TextOp {
    if (&old.text, &old.field) == (&new.text, &new.field) {
        return TextOp::Format(1, RunAttribute::changes(&old.format, &new.format));
    }
    TextOp::Field {
        old: Box::new(old),
        new: Box::new(new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Rng, change_text, seeds};

    fn plain(text: &str) -> Vec<TextParagraph> {
        text.split('\n').map(TextParagraph::plain).collect()
    }

    fn texts(paragraphs: &[TextParagraph]) -> String {
        let texts: Vec<String> = paragraphs.iter().map(TextParagraph::text).collect();
        texts.join("\n")
    }

    /// What two who change `start` at once both see in the end.
    fn both(start: &str, a: &str, b: &str) -> (String, (bool, bool)) {
        let start = plain(start);
        let (a, b) = (plain(a), plain(b));
        let (one, two) = (
            TextDelta::between(&start, &a),
            TextDelta::between(&start, &b),
        );
        let priority = Priority {
            left: Side::A,
            wins: Side::A,
        };
        let met = meet_texts(&one, &two, priority);
        let after = met.b.apply(&a).unwrap();
        assert_eq!(met.a.apply(&b).unwrap(), after);
        (texts(&after), met.lost)
    }

    #[test]
    fn letters_typed_by_two_all_stay() {
        let kept = (false, false);
        assert_eq!(
            both("公司年报", "公司的年报", "公司年报2026"),
            ("公司的年报2026".into(), kept)
        );
        // At one place, those of the one who goes first come first.
        assert_eq!(both("ab", "a1b", "a2b"), ("a12b".into(), kept));
        // One presses Enter, the other types in both halves.
        assert_eq!(
            both("one two", "one \ntwo", "1 one two 2"),
            ("1 one \ntwo 2".into(), kept)
        );
        // One joins two paragraphs, the other types at the end of the first.
        assert_eq!(both("a\nb", "ab", "a1\nb"), ("a1b".into(), kept));
        // Both take out some of the same.
        assert_eq!(both("abcdef", "af", "abef"), ("af".into(), kept));
        // What was typed into something that goes has gone.
        assert_eq!(both("a big dog", "a dog", "a biig dog").0, "a dog");
        assert_eq!(
            both("one\ntwo\nthree", "one\nthree", "one\nt x wo\nthree").1,
            (false, true)
        );
    }

    #[test]
    fn settings_of_one_stretch_go_together() {
        let start = vec![TextParagraph::plain("one two three")];
        let with = |f: &dyn Fn(&mut TextParagraph)| {
            let mut paragraph = start.clone();
            f(&mut paragraph[0]);
            paragraph.iter_mut().for_each(TextParagraph::normalize);
            TextDelta::between(&start, &paragraph)
        };
        let bold = with(&|p| p.runs[0].format.bold = Some(true));
        let red = with(&|p| {
            p.runs[0].text = "one ".into();
            let mut run = TextRun::new("two");
            run.format.bold = Some(false);
            run.format.size = Some(20.0);
            p.runs.push(run);
            p.runs.push(TextRun::new(" three"));
            p.level = 1;
        });
        assert_eq!(bold.ops().len(), 1);
        let priority = Priority {
            left: Side::A,
            wins: Side::B,
        };
        let met = meet_texts(&bold, &red, priority);
        assert_eq!(met.lost, (true, false));
        let after = met.a.apply(&red.apply(&start).unwrap()).unwrap();
        assert_eq!(after, met.b.apply(&bold.apply(&start).unwrap()).unwrap());
        let formats: Vec<_> = after[0]
            .runs
            .iter()
            .map(|r| (r.format.bold, r.format.size))
            .collect();
        assert_eq!(
            formats,
            [
                (Some(true), None),
                (Some(false), Some(20.0)),
                (Some(true), None)
            ]
        );
        assert_eq!(after[0].level, 1);
    }

    /// Any text turns into any other and back, two changes in a row are one,
    /// and two at once lead to the same.
    #[test]
    fn changes_lead_where_they_say() {
        for seed in seeds(6_000) {
            let mut rng = Rng::new(seed);
            let start = rng.paragraphs();
            let change = |from: &[TextParagraph], rng: &mut Rng| {
                let mut to = from.to_vec();
                (0..=rng.below(2)).for_each(|_| change_text(&mut to, rng));
                (TextDelta::between(from, &to), to)
            };
            let (one, first) = change(&start, &mut rng);
            assert_eq!(one.is_empty(), start == first, "seed {seed}");
            assert_eq!(one.apply(&start).as_ref(), Some(&first), "seed {seed}");
            assert_eq!(
                one.inverted().apply(&first).as_ref(),
                Some(&start),
                "seed {seed}"
            );
            assert_eq!(one.inverted().inverted(), one, "seed {seed}");
            let (next, second) = change(&first, &mut rng);
            let together = one.then(&next);
            assert_eq!(
                together.apply(&start).as_ref(),
                Some(&second),
                "seed {seed}"
            );
            assert_eq!(
                together.inverted().apply(&second).as_ref(),
                Some(&start),
                "seed {seed}"
            );

            let (other, elsewhere) = change(&start, &mut rng);
            let side = |first| if first { Side::A } else { Side::B };
            let priority = Priority {
                left: side(rng.below(2) == 0),
                wins: side(rng.below(2) == 0),
            };
            let met = meet_texts(&one, &other, priority);
            let after = met.b.apply(&first);
            assert!(after.is_some(), "seed {seed}");
            assert_eq!(after, met.a.apply(&elsewhere), "seed {seed}");
        }
    }

    #[test]
    fn a_text_it_is_not_for_is_refused() {
        let delta = TextDelta::between(&plain("one two"), &plain("one 2"));
        assert_eq!(
            delta.apply(&plain("one two")).map(|p| texts(&p)),
            Some("one 2".into())
        );
        for other in ["one", "one 二二二", "one 2"] {
            assert_eq!(delta.apply(&plain(other)), None, "{other}");
        }
    }
}
