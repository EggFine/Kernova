//! What a formula reads, as far as its text tells: which changes elsewhere
//! mean that it has to be calculated again.

use super::ast::{BinaryOp, UnaryOp};
use super::eval::Book;
use super::functions::{BY_ROWS_SHOWN, Func, VOLATILE};
use super::node::{AreaRef, Node};
use std::sync::Arc;

/// What a formula depends on.
#[derive(Debug, Default)]
pub(crate) struct Reads {
    /// The cells it reads.
    pub areas: Box<[AreaRef]>,
    /// Calculated every time: it calls one of Excel's volatile functions,
    /// or reads cells that only its values tell.
    pub restless: bool,
    /// Depends on which rows are hidden or filtered out.
    pub shown: bool,
    /// Uses names the workbook defines, or would if it defined them.
    pub named: bool,
}

/// Finds what a formula reads.
pub(crate) fn reads(node: &Node, book: &Book) -> Reads {
    let mut finder = Finder {
        book,
        areas: Vec::new(),
        found: Reads::default(),
        naming: Vec::new(),
    };
    finder.visit(node);
    let mut areas = finder.areas;
    let mut seen = Vec::with_capacity(areas.len());
    areas.retain(|area| {
        let new = !seen.contains(area);
        if new && seen.len() < 64 {
            seen.push(*area);
        }
        new
    });
    Reads {
        areas: areas.into(),
        ..finder.found
    }
}

struct Finder<'a> {
    book: &'a Book,
    areas: Vec<AreaRef>,
    found: Reads,
    /// Defined names being gone through, as one may use another.
    naming: Vec<Arc<str>>,
}

impl Finder<'_> {
    fn all<'n>(&mut self, nodes: impl IntoIterator<Item = &'n Node>) {
        for node in nodes {
            self.visit(node);
        }
    }

    fn visit(&mut self, node: &Node) {
        match node {
            Node::Ref(area) => self.areas.push(*area),
            Node::Defined(name) => self.defined(name),
            Node::Function(func) => self.called(func),
            // What is between two references worked out on the way.
            Node::Binary(BinaryOp::Range, a, b) => {
                self.found.restless = true;
                self.all([&**a, &**b]);
            }
            Node::Unary(UnaryOp::Neg | UnaryOp::Plus | UnaryOp::At, e)
            | Node::Percent(e)
            | Node::Spilled(e) => self.visit(e),
            Node::Binary(_, a, b) | Node::Last(_, a, b) => self.all([&**a, &**b]),
            Node::Call(func, args) => {
                self.called(func);
                if matches!(func.name, "SUMIF" | "AVERAGEIF") {
                    self.sized(args);
                }
                self.all(args);
            }
            Node::Apply(e, args) => {
                self.visit(e);
                self.all(args);
            }
            Node::Let(given, body) => {
                self.all(given.iter().map(|(_, value)| value));
                self.visit(body);
            }
            Node::Lambda(_, body) => self.visit(body),
            Node::Value(_) | Node::Array(_) | Node::Local(_) | Node::Missing => {}
        }
    }

    fn called(&mut self, func: &Func) {
        self.found.restless |= func.traits & VOLATILE != 0;
        self.found.shown |= func.traits & BY_ROWS_SHOWN != 0;
    }

    fn defined(&mut self, name: &Arc<str>) {
        self.found.named = true;
        if self.naming.contains(name) {
            return;
        }
        if let Some(Some(node)) = self.book.defined.get(name) {
            let node = node.clone();
            self.naming.push(name.clone());
            self.visit(&node);
            self.naming.pop();
        }
    }

    /// SUMIF and AVERAGEIF take as many cells from the start of the third
    /// argument as the first has, whatever its own size.
    fn sized(&mut self, args: &[Node]) {
        match args {
            [Node::Ref(range), _, Node::Ref(from)] => match from.sized_as(range) {
                Some(area) => self.areas.push(area),
                None => self.found.restless = true,
            },
            [_, _, Node::Missing] | [_, _] => {}
            _ => self.found.restless = true,
        }
    }
}
