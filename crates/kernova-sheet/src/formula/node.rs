//! Formulas made ready to calculate: functions looked up, sheets found and
//! references kept relative to the formula's own cell, so that a column of
//! formulas filled down shares one [`Node`].

use super::ast::{Addr, Area, BinaryOp, Expr, Reference, UnaryOp};
use super::functions::{self, Func};
use super::value::{Array, Param};
use crate::cell::{MAX_COLS, MAX_ROWS};
use crate::{CellRange, CellRef, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// One coordinate of a reference: at a fixed place, or so far from the
/// formula's cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Coord {
    At(u32),
    By(i32),
    /// So far from the formula's cell, or at the end of the sheet if that
    /// is nearer. No reference as it is written has one.
    Upto(i32),
}

impl Coord {
    fn new(index: u32, absolute: bool, own: u32) -> Coord {
        if absolute {
            Coord::At(index)
        } else {
            Coord::By(index as i32 - own as i32)
        }
    }

    /// Where it is for a formula at `own`. One that would leave the sheet,
    /// as only a defined name's can, comes in again on the other side, as
    /// in Excel.
    fn from(self, own: u32, max: u32) -> u32 {
        match self {
            Coord::At(index) => index,
            Coord::By(by) => (own as i32 + by).rem_euclid(max as i32) as u32,
            Coord::Upto(by) => (own as i32 + by).clamp(0, max as i32 - 1) as u32,
        }
    }
}

/// Whether the first end of a reference is before the last.
fn own_ahead((first, last): (Coord, Coord)) -> bool {
    match (first, last) {
        (Coord::At(a), Coord::At(b)) => a <= b,
        (Coord::By(a), Coord::By(b)) => a <= b,
        _ => false,
    }
}

/// Which sheets a reference is to, by their places in the workbook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SheetRef {
    Own,
    One(usize),
    /// From one to another, both included.
    Span(usize, usize),
    /// A sheet the workbook does not have.
    None,
}

/// A reference to a rectangle of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AreaRef {
    pub sheet: SheetRef,
    pub top: Coord,
    pub left: Coord,
    pub bottom: Coord,
    pub right: Coord,
}

impl AreaRef {
    /// The cells it covers, for a formula in `own`.
    pub fn range(&self, own: CellRef) -> CellRange {
        CellRange::new(
            CellRef::new(
                self.top.from(own.row, MAX_ROWS),
                self.left.from(own.col, MAX_COLS),
            ),
            CellRef::new(
                self.bottom.from(own.row, MAX_ROWS),
                self.right.from(own.col, MAX_COLS),
            ),
        )
    }

    /// The cells from its start that are as many as `other` has, as far as
    /// the sheet goes, if that is the same number for every formula.
    pub fn sized_as(&self, other: &AreaRef) -> Option<AreaRef> {
        let end = |own: (Coord, Coord), other: (Coord, Coord), max: u32| {
            let more = |(first, last): (Coord, Coord)| match (first, last) {
                (Coord::At(a), Coord::At(b)) => Some(b as i32 - a as i32),
                (Coord::By(a), Coord::By(b)) => Some(b - a),
                _ => None,
            };
            // Ends the wrong way round are not worth the trouble.
            let more = more(own)
                .and(more(other))
                .filter(|more| *more >= 0 && own_ahead(own))?;
            Some(match own.0 {
                Coord::At(at) => Coord::At((at as i32 + more).min(max as i32 - 1) as u32),
                Coord::By(by) | Coord::Upto(by) => Coord::Upto(by + more),
            })
        };
        let bottom = end((self.top, self.bottom), (other.top, other.bottom), MAX_ROWS)?;
        let right = end((self.left, self.right), (other.left, other.right), MAX_COLS)?;
        Some(AreaRef {
            bottom,
            right,
            ..*self
        })
    }

    /// The sheets and cells it covers, for a formula in `own`.
    pub fn areas(&self, sheet: usize, own: CellRef) -> impl Iterator<Item = (usize, CellRange)> {
        let range = self.range(own);
        let sheets = match self.sheet {
            SheetRef::Own => sheet..sheet + 1,
            SheetRef::One(at) => at..at + 1,
            SheetRef::Span(a, b) => a.min(b)..a.max(b) + 1,
            SheetRef::None => 0..0,
        };
        sheets.map(move |sheet| (sheet, range))
    }
}

/// A formula ready to calculate.
#[derive(Debug)]
pub(crate) enum Node {
    Value(Value),
    Array(Arc<Array>),
    Ref(AreaRef),
    /// A name LET or LAMBDA gives, in upper case.
    Local(Arc<str>),
    /// A name the workbook defines, in upper case.
    Defined(Arc<str>),
    /// One of Excel's functions named without parentheses.
    Function(&'static Func),
    Unary(UnaryOp, Box<Node>),
    Percent(Box<Node>),
    Spilled(Box<Node>),
    /// Values with operators between them, worked out from the left.
    Chain(Box<Node>, Box<[(BinaryOp, Node)]>),
    /// A sum or a difference that is the last step of the whole formula:
    /// one that comes to nothing but the error of binary fractions is 0,
    /// as `=1.1-1-0.1` is in Excel (and `=(1.1-1-0.1)` is not).
    Last(Box<Node>, Box<[(BinaryOp, Node)]>),
    Call(&'static Func, Box<[Node]>),
    Apply(Box<Node>, Box<[Node]>),
    Let(Box<[(Arc<str>, Node)]>, Box<Node>),
    Lambda(Arc<[Param]>, Arc<Node>),
    Missing,
}

/// What a formula's names and sheets are looked up in while it is made
/// ready.
pub(crate) struct Names<'a> {
    /// The places of the sheets, by name in lower case.
    pub sheets: &'a HashMap<String, usize>,
    /// Whether the workbook defines a name, in upper case.
    pub defined: &'a dyn Fn(&str) -> bool,
}

/// Makes a formula in `own` ready. `None` if it calls a function Kernova
/// does not have, or is not one Excel would take: the cell then keeps the
/// value it had.
pub(crate) fn compile(expr: &Expr, own: CellRef, names: &Names) -> Option<Node> {
    let node = Compiler {
        own,
        names,
        given: Vec::new(),
    }
    .node(expr)?;
    Some(match (expr, node) {
        (Expr::Chain(..), Node::Chain(first, rest))
            if matches!(rest.last(), Some((BinaryOp::Add | BinaryOp::Sub, _))) =>
        {
            Node::Last(first, rest)
        }
        (_, node) => node,
    })
}

struct Compiler<'a> {
    own: CellRef,
    names: &'a Names<'a>,
    /// The names LET and LAMBDA give around the part being read.
    given: Vec<Arc<str>>,
}

impl Compiler<'_> {
    fn nodes(&mut self, exprs: &[Expr]) -> Option<Box<[Node]>> {
        exprs.iter().map(|expr| self.node(expr)).collect()
    }

    fn boxed(&mut self, expr: &Expr) -> Option<Box<Node>> {
        self.node(expr).map(Box::new)
    }

    fn node(&mut self, expr: &Expr) -> Option<Node> {
        super::with_stack(|| self.made(expr))
    }

    fn made(&mut self, expr: &Expr) -> Option<Node> {
        Some(match expr {
            Expr::Number(n) => Node::Value(Value::Number(*n)),
            Expr::Text(text) => Node::Value(Value::Text(text.clone())),
            Expr::Bool(b) => Node::Value(Value::Bool(*b)),
            Expr::Error(error) => Node::Value(Value::Error(*error)),
            Expr::Array(rows) => Node::Array(Arc::new(Array::from_rows(rows.clone()).ok()?)),
            Expr::Ref(reference) => Node::Ref(self.area(reference)),
            Expr::Name(name) => self.name(name),
            Expr::Unary(op, e) => Node::Unary(*op, self.boxed(e)?),
            Expr::Percent(e) => Node::Percent(self.boxed(e)?),
            Expr::Spilled(e) => Node::Spilled(self.boxed(e)?),
            Expr::Chain(first, rest) => {
                let first = self.boxed(first)?;
                let rest = rest.iter().map(|(op, next)| Some((*op, self.node(next)?)));
                Node::Chain(first, rest.collect::<Option<_>>()?)
            }
            Expr::Paren(e) => self.node(e)?,
            Expr::Missing => Node::Missing,
            Expr::Optional(_) => return None,
            Expr::Apply(e, args) => Node::Apply(self.boxed(e)?, self.nodes(args)?),
            Expr::Call(name, args) => self.call(name, args)?,
        })
    }

    fn name(&self, name: &str) -> Node {
        let upper = name.to_uppercase();
        if let Some(given) = self.given.iter().rev().find(|given| ***given == *upper) {
            return Node::Local(given.clone());
        }
        if !(self.names.defined)(&upper)
            && let Some(func) = functions::find(&upper)
        {
            return Node::Function(func);
        }
        Node::Defined(upper.into())
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Option<Node> {
        let upper = name.to_uppercase();
        let given = self.given.iter().any(|given| **given == *upper);
        if !given {
            match upper.as_str() {
                "LET" => return self.let_(args),
                "LAMBDA" => return self.lambda(args),
                _ => {}
            }
            if let Some(func) = functions::find(&upper) {
                return Some(Node::Call(func, self.nodes(args)?));
            }
            if !(self.names.defined)(&upper) {
                return None;
            }
        }
        Some(Node::Apply(Box::new(self.name(name)), self.nodes(args)?))
    }

    fn let_(&mut self, args: &[Expr]) -> Option<Node> {
        if args.len() < 3 || args.len().is_multiple_of(2) {
            return None;
        }
        let before = self.given.len();
        let mut given = Vec::new();
        for pair in args[..args.len() - 1].chunks(2) {
            let Expr::Name(name) = &pair[0] else {
                self.given.truncate(before);
                return None;
            };
            let name: Arc<str> = name.to_uppercase().into();
            let value = self.node(&pair[1]);
            self.given.push(name.clone());
            match value {
                Some(value) => given.push((name, value)),
                None => {
                    self.given.truncate(before);
                    return None;
                }
            }
        }
        let body = self.boxed(&args[args.len() - 1]);
        self.given.truncate(before);
        Some(Node::Let(given.into(), body?))
    }

    fn lambda(&mut self, args: &[Expr]) -> Option<Node> {
        let (body, params) = args.split_last()?;
        let params: Arc<[Param]> = params
            .iter()
            .map(|param| match param {
                Expr::Name(name) => Some(Param {
                    name: name.to_uppercase().into(),
                    optional: false,
                }),
                Expr::Optional(name) => Some(Param {
                    name: name.to_uppercase().into(),
                    optional: true,
                }),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let before = self.given.len();
        self.given
            .extend(params.iter().map(|param| param.name.clone()));
        let body = self.node(body);
        self.given.truncate(before);
        Some(Node::Lambda(params, Arc::new(body?)))
    }

    fn area(&self, reference: &Reference) -> AreaRef {
        let place = |name: &str| self.names.sheets.get(&name.to_lowercase()).copied();
        let sheet = match (&reference.sheet, &reference.last) {
            (None, _) => SheetRef::Own,
            (Some(name), None) => place(name).map_or(SheetRef::None, SheetRef::One),
            (Some(first), Some(last)) => match (place(first), place(last)) {
                (Some(first), Some(last)) => SheetRef::Span(first, last),
                _ => SheetRef::None,
            },
        };
        let row = |addr: Addr| Coord::new(addr.row, addr.row_abs, self.own.row);
        let col = |addr: Addr| Coord::new(addr.col, addr.col_abs, self.own.col);
        let (top, left, bottom, right) = match reference.area {
            Area::Cell(a) => (row(a), col(a), row(a), col(a)),
            Area::Range(a, b) => (row(a), col(a), row(b), col(b)),
            Area::Cols(a, b) => (
                Coord::At(0),
                Coord::new(a.index, a.abs, self.own.col),
                Coord::At(MAX_ROWS - 1),
                Coord::new(b.index, b.abs, self.own.col),
            ),
            Area::Rows(a, b) => (
                Coord::new(a.index, a.abs, self.own.row),
                Coord::At(0),
                Coord::new(b.index, b.abs, self.own.row),
                Coord::At(MAX_COLS - 1),
            ),
        };
        AreaRef {
            sheet,
            top,
            left,
            bottom,
            right,
        }
    }
}
