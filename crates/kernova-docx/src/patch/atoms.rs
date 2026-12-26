//! A paragraph of the file taken apart: its letters, the elements that show
//! them, and what stands between them that shows nothing here.

use crate::import::trace::{Piece, Span};
use kernova_document::{Field, ImageId, RunProps};
use kernova_ooxml::tree::{Elem, Item};
use std::collections::HashMap;
use std::ops::Range;

/// One letter of a text, or something that stands for one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Letter {
    Char(char),
    Image(ImageId),
    Field(Field),
    /// The end of a paragraph.
    End,
}

/// The letters of text with one formatting.
pub(super) fn letters<'t>(
    text: &'t str,
    props: &'t RunProps,
) -> impl Iterator<Item = Letter> + use<'t> {
    text.chars().map(|ch| match (props.picture(), props.field) {
        (Some(image), _) => Letter::Image(image.image),
        (None, Some(field)) => Letter::Field(field),
        (None, None) => Letter::Char(ch),
    })
}

/// What an element of a paragraph is to its text.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    /// Text, of which any part may stay.
    Text(Range<usize>),
    /// Something that shows these letters as one: a tab, a picture, a
    /// formula, a field.
    Whole(Range<usize>),
    /// Something more that goes with the letter, as the end of a field does.
    With(usize),
    /// Nothing that Kernova knows.
    Unknown,
}

/// An element inside a paragraph that is kept or dropped as one.
pub(super) struct Atom<'t> {
    pub item: &'t Item,
    /// The elements around it, outermost first, by where they start.
    pub chain: Vec<usize>,
    pub part: Part,
    /// How many letters of the paragraph stand before it.
    pub at: usize,
}

/// A paragraph of the file.
pub(super) struct Source<'t> {
    pub letters: Vec<Letter>,
    /// The formatting of each letter: an index into `pieces`.
    pub piece_of: Vec<usize>,
    pub pieces: &'t [Piece],
    pub atoms: Vec<Atom<'t>>,
    /// The atom that shows each letter.
    pub atom_of: Vec<usize>,
    /// The elements around atoms, by where they start, with the atoms in
    /// each.
    pub around: HashMap<usize, (&'t Elem, Range<usize>)>,
}

/// Elements that say how what they stand in is, and belong to that.
pub(super) fn is_head(name: &str) -> bool {
    matches!(
        name,
        "w:pPr"
            | "w:rPr"
            | "w:sdtPr"
            | "w:sdtEndPr"
            | "w:smartTagPr"
            | "w:customXmlPr"
            | "w:tblPr"
            | "w:tblGrid"
            | "w:tblPrEx"
            | "w:trPr"
            | "w:tcPr"
            | "w:fldData"
    )
}

impl<'t> Source<'t> {
    pub fn new(elem: &'t Elem, pieces: &'t [Piece]) -> Source<'t> {
        let mut source = Source {
            letters: Vec::new(),
            piece_of: Vec::new(),
            pieces,
            atoms: Vec::new(),
            atom_of: Vec::new(),
            around: HashMap::new(),
        };
        let mut ranges = Vec::with_capacity(pieces.len());
        for (index, piece) in pieces.iter().enumerate() {
            let start = source.letters.len();
            source.letters.extend(letters(&piece.text, &piece.props));
            source.piece_of.resize(source.letters.len(), index);
            ranges.push(start..source.letters.len());
        }
        let mut walk = Walk {
            pieces,
            ranges,
            next: 0,
            within: None,
            at: 0,
            chain: Vec::new(),
        };
        walk.inside(elem, &mut source);
        source.atom_of = vec![0; source.letters.len()];
        for (index, atom) in source.atoms.iter().enumerate() {
            if let Part::Text(letters) | Part::Whole(letters) = &atom.part {
                source.atom_of[letters.clone()].fill(index);
            }
        }
        source
    }

    /// The formatting of a letter, with what makes it a picture or a field.
    pub fn props(&self, letter: usize) -> &'t RunProps {
        &self.pieces[self.piece_of[letter]].props
    }
}

struct Walk<'t> {
    pieces: &'t [Piece],
    /// The letters of each piece.
    ranges: Vec<Range<usize>>,
    /// The first piece that has not come up.
    next: usize,
    /// The end of the piece being walked through, and its letter.
    within: Option<(usize, usize)>,
    /// How many letters came up.
    at: usize,
    chain: Vec<usize>,
}

impl<'t> Walk<'t> {
    fn inside(&mut self, elem: &'t Elem, source: &mut Source<'t>) {
        for item in elem.items() {
            if item.as_elem().is_some_and(|elem| is_head(elem.name())) {
                continue;
            }
            let span = item.as_elem().and_then(Elem::place);
            let (Item::Elem(elem), Some(span)) = (item, span) else {
                let part = self.go_with(None);
                self.add(source, item, part);
                continue;
            };
            // Pieces that do not stand where they should are of nothing.
            while self
                .pieces
                .get(self.next)
                .is_some_and(|piece| piece.span.end <= span.start)
            {
                self.next += 1;
            }
            let holds_more = |piece: &Piece| {
                span.start < piece.span.start && piece.span.start < span.end
                    || span.start <= piece.span.start && piece.span.end < span.end
            };
            if self.pieces.get(self.next).is_some_and(holds_more)
                || self
                    .within
                    .is_some_and(|(end, _)| end > span.start && end < span.end)
            {
                let first = source.atoms.len();
                self.chain.push(span.start);
                self.inside(elem, source);
                self.chain.pop();
                let atoms = first..source.atoms.len();
                source.around.insert(span.start, (elem, atoms));
                continue;
            }
            let part = self
                .go_with(Some(&span))
                .or_else(|| self.piece(elem, &span));
            self.add(source, item, part);
        }
    }

    /// The letter something goes with that is inside a field.
    fn go_with(&mut self, span: Option<&Span>) -> Option<Part> {
        let (end, letter) = self.within?;
        match span {
            Some(span) if span.start >= end => {
                self.within = None;
                None
            }
            _ => Some(Part::With(letter)),
        }
    }

    /// The letters an element shows.
    fn piece(&mut self, elem: &Elem, span: &Span) -> Option<Part> {
        let first = self.next;
        let here = |piece: &Piece| {
            // All of it, or the start of something longer.
            piece.span == *span
                || (piece.span.start == span.start && piece.span.end > span.end)
                || (piece.span.start >= span.start && piece.span.end <= span.end)
        };
        while self.pieces.get(self.next).is_some_and(here) {
            self.next += 1;
        }
        if first == self.next {
            return None;
        }
        let letters = self.ranges[first].start..self.ranges[self.next - 1].end;
        self.at = letters.end;
        let end = self.pieces[first].span.end;
        if end > span.end {
            self.within = Some((end, letters.start));
        }
        let is_text = (elem.is("w:t") || elem.is("w:delText")) && self.next == first + 1;
        Some(match is_text {
            true => Part::Text(letters),
            false => Part::Whole(letters),
        })
    }

    fn add(&mut self, source: &mut Source<'t>, item: &'t Item, part: Option<Part>) {
        let part = part.unwrap_or(Part::Unknown);
        let at = match &part {
            Part::Text(letters) | Part::Whole(letters) => letters.start,
            _ => self.at,
        };
        source.atoms.push(Atom {
            item,
            chain: self.chain.clone(),
            part,
            at,
        });
    }
}
