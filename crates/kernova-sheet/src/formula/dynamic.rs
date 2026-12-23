//! Arrays in files. Before formulas could spill, one that was not entered
//! as an array formula took a single value wherever a range or an array
//! stood for one: that of its own row or column. Excel files still mean
//! that by an ordinary formula; those that may give arrays are marked. When
//! Excel reads the first kind it puts an `@` wherever that matters, and
//! when it writes a formula that says no more than that, it leaves the `@`
//! out and the mark too. So does Kernova.

use super::ast::{Area, BinaryOp, Expr, UnaryOp};
use super::functions::{Call, find, pattern_at};
use super::parse;
use crate::{CellRange, DefinedName};
use std::collections::BTreeMap;

/// A formula as an Excel file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFormula {
    /// What the file's `f` holds, without `=`.
    pub text: String,
    /// What it is to be marked as (`t="array"`), or Excel would take single
    /// values for its arrays.
    pub array: Option<FileArray>,
}

/// How an Excel file marks a formula that works with arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileArray {
    /// The cells its values are in.
    pub range: CellRange,
    /// It spills over as many cells as it has values for, which the cell's
    /// `cm` says; any other was entered with Ctrl+Shift+Enter.
    pub dynamic: bool,
}

/// The names a workbook defines, by their names in upper case.
pub type Names = BTreeMap<String, DefinedName>;

/// An ordinary formula of an Excel file, as Kernova means it: with `@`
/// where Excel would have taken one value of several. A formula Kernova
/// cannot read stays as it is.
pub fn from_file(text: &str, names: &Names) -> String {
    match parse(text) {
        Ok(expr) => ordinary(expr, names).to_text(),
        Err(_) => text.to_owned(),
    }
}

/// A formula that takes one of the values it would give, as an ordinary one
/// of an Excel file does. For those that [`from_file`] did not know to give
/// several.
pub(crate) fn one_value(text: &str) -> String {
    match parse(text) {
        Ok(expr) => at(expr).to_text(),
        Err(_) => text.to_owned(),
    }
}

/// How an Excel file has to hold a formula, and whether it has to be marked
/// as one that may spill. One Kernova cannot read is as it came from a file.
pub(crate) fn to_file(text: &str, names: &Names) -> (String, bool) {
    let Ok(expr) = parse(text) else {
        return (text.to_owned(), false);
    };
    // `@` before the whole of an ordinary formula says nothing more: the
    // cell takes one value anyway.
    if let Expr::Unary(UnaryOp::At, inner) = &expr {
        let inner = match &**inner {
            Expr::Paren(inner) => inner,
            inner => inner,
        };
        let mut bare = inner.clone();
        strip(&mut bare);
        if ordinary(bare.clone(), names) == *inner {
            return (bare.to_file_text(), false);
        }
    }
    let mut bare = expr.clone();
    let ats = strip(&mut bare);
    let spills = ordinary(bare.clone(), names) != expr;
    let mut out = String::new();
    if spills || ats == 0 {
        expr.write(&mut out, true);
    } else {
        bare.write(&mut out, true);
    }
    (out, spills)
}

/// Takes every `@` away, and tells how many there were.
fn strip(expr: &mut Expr) -> usize {
    let mut count = 0;
    while let Expr::Unary(UnaryOp::At, inner) = expr {
        *expr = std::mem::replace(inner, Expr::Missing);
        count += 1;
    }
    for part in expr.parts_mut() {
        count += strip(part);
    }
    count
}

/// What Excel took where something stands in an ordinary formula.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    /// One value.
    One,
    /// A range or an array as it is, but one value for what is worked out
    /// from others.
    Any,
    /// Arrays throughout, as SUMPRODUCT does.
    Array,
}

fn ordinary(expr: Expr, names: &Names) -> Expr {
    let expr = mark(expr, Wanted::One, names);
    // An array constant is worked with whole, and only what comes out is
    // one value.
    if has_constant(&expr) { at(expr) } else { expr }
}

fn at(expr: Expr) -> Expr {
    Expr::Unary(UnaryOp::At, Box::new(expr))
}

fn mark(expr: Expr, wanted: Wanted, names: &Names) -> Expr {
    super::with_stack(|| marked(expr, wanted, names))
}

fn marked(expr: Expr, wanted: Wanted, names: &Names) -> Expr {
    // What is worked out from it is one value too, unless in an array.
    let inner = match wanted {
        Wanted::Array => Wanted::Array,
        Wanted::One | Wanted::Any => Wanted::One,
    };
    let within = |expr: Box<Expr>, wanted| Box::new(mark(*expr, wanted, names));
    let expr = match expr {
        Expr::Paren(e) => return Expr::Paren(within(e, wanted)),
        Expr::Unary(UnaryOp::At, e) => return Expr::Unary(UnaryOp::At, within(e, Wanted::Any)),
        Expr::Unary(op, e) => return Expr::Unary(op, within(e, inner)),
        Expr::Percent(e) => return Expr::Percent(within(e, inner)),
        Expr::Chain(first, rest) => {
            let joins = joins_references(&rest);
            let each = if joins { Wanted::Any } else { inner };
            let rest = rest.into_iter();
            let rest = rest.map(|(op, next)| (op, mark(next, each, names)));
            let chain = Expr::Chain(within(first, each), rest.collect());
            if !joins {
                return chain;
            }
            chain
        }
        Expr::Call(name, args) => {
            let args = args
                .into_iter()
                .enumerate()
                .map(|(i, arg)| mark(arg, argument(&name, i, wanted), names))
                .collect();
            Expr::Call(name, args)
        }
        // Worked with whole; see `ordinary`.
        Expr::Array(_) => return expr,
        other => other,
    };
    if wanted == Wanted::One && is_many(&expr, names) {
        at(expr)
    } else {
        expr
    }
}

/// How a function's argument at `i` was taken, where the function's own
/// result is `wanted`.
fn argument(name: &str, i: usize, wanted: Wanted) -> Wanted {
    let one = match wanted {
        Wanted::Array => Wanted::Array,
        Wanted::One | Wanted::Any => Wanted::One,
    };
    match name {
        // The condition was always one value, unless in an array formula.
        "IF" | "CHOOSE" => return if i == 0 { Wanted::One } else { wanted },
        "LET" | "LAMBDA" | "ISREF" => return Wanted::Any,
        _ => {}
    }
    match find(name).map(|func| func.call) {
        Some(Call::Each(_) | Call::EachIn(_) | Call::Lazy(_)) => one,
        Some(Call::Mixed(pattern, _)) if pattern_at(pattern, i) == b'v' => one,
        Some(Call::Mixed(..)) if ARRAYS.contains(&name) => Wanted::Array,
        Some(Call::Mixed(..)) => match wanted {
            Wanted::Array => Wanted::Array,
            Wanted::One | Wanted::Any => Wanted::Any,
        },
        None => Wanted::Any,
    }
}

/// The functions that took arrays worked out from others without being
/// entered as an array formula.
const ARRAYS: [&str; 41] = [
    "AGGREGATE",
    "CHISQ.TEST",
    "CHITEST",
    "CORREL",
    "COVAR",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "F.TEST",
    "FORECAST",
    "FORECAST.LINEAR",
    "FREQUENCY",
    "FTEST",
    "GROWTH",
    "INDEX",
    "INTERCEPT",
    "LINEST",
    "LOGEST",
    "LOOKUP",
    "MDETERM",
    "MINVERSE",
    "MMULT",
    "MODE",
    "MODE.MULT",
    "MODE.SNGL",
    "PEARSON",
    "PROB",
    "RSQ",
    "SLOPE",
    "STEYX",
    "SUMPRODUCT",
    "SUMX2MY2",
    "SUMX2PY2",
    "SUMXMY2",
    "T.TEST",
    "TRANSPOSE",
    "TREND",
    "TTEST",
    "Z.TEST",
    "ZTEST",
    "PERCENTOF",
    "XMATCH",
];

/// Functions that may give several values from single ones or ranges.
const MANY: [&str; 41] = [
    "BYCOL",
    "BYROW",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "DROP",
    "EXPAND",
    "FILTER",
    "FREQUENCY",
    "GROUPBY",
    "GROWTH",
    "HSTACK",
    "INDEX",
    "INDIRECT",
    "LET",
    "LINEST",
    "LOGEST",
    "MAKEARRAY",
    "MAP",
    "MINVERSE",
    "MMULT",
    "MODE.MULT",
    "MUNIT",
    "OFFSET",
    "PIVOTBY",
    "RANDARRAY",
    "REDUCE",
    "SCAN",
    "SEQUENCE",
    "SORT",
    "SORTBY",
    "TAKE",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "TRANSPOSE",
    "TREND",
    "TRIMRANGE",
    "UNIQUE",
    "VSTACK",
    "WRAPCOLS",
    "WRAPROWS",
];

/// Whether something may be several values, its parts being as Excel took
/// them.
fn is_many(expr: &Expr, names: &Names) -> bool {
    many(expr, names, 0)
}

/// As [`is_many`], `hops` names away from the formula.
fn many(expr: &Expr, names: &Names, hops: usize) -> bool {
    match expr {
        Expr::Ref(reference) => covers_many(reference.area),
        Expr::Name(name) => match names.get(&name.to_uppercase()) {
            Some(name) => match parse(&name.refers_to) {
                // Names may go in a circle.
                Ok(expr) if hops < 64 => many(&expr, names, hops + 1),
                _ => true,
            },
            // A name nobody defines gives an error all the same.
            None => false,
        },
        Expr::Array(rows) => rows.len() > 1 || rows.first().is_some_and(|row| row.len() > 1),
        Expr::Paren(e) => many(e, names, hops),
        Expr::Chain(_, rest) => joins_references(rest),
        Expr::Spilled(_) | Expr::Apply(..) => true,
        Expr::Call(name, args) => match name.as_str() {
            "ROW" | "COLUMN" => args.first().is_some_and(|arg| many(arg, names, hops)),
            // From a single row or column comes a single value.
            "XLOOKUP" => args.get(2).is_some_and(|from| match from {
                Expr::Ref(reference) => {
                    let (r1, c1, r2, c2) = reference.area.bounds();
                    r1 != r2 && c1 != c2
                }
                other => many(other, names, hops),
            }),
            name => find(name).is_none() || MANY.contains(&name),
        },
        _ => false,
    }
}

/// Whether what a chain does is put references together. Operators of
/// different precedence are never in one chain.
fn joins_references(rest: &[(BinaryOp, Expr)]) -> bool {
    rest.first().is_some_and(|(op, _)| op.joins_references())
}

fn covers_many(area: Area) -> bool {
    let (r1, c1, r2, c2) = area.bounds();
    (r1, c1) != (r2, c2)
}

/// Whether the value of an expression comes from an array constant.
fn has_constant(expr: &Expr) -> bool {
    match expr {
        Expr::Array(rows) => rows.len() > 1 || rows.first().is_some_and(|row| row.len() > 1),
        Expr::Unary(UnaryOp::At, _) => false,
        Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => has_constant(e),
        Expr::Chain(first, rest) => {
            has_constant(first) || rest.iter().any(|(_, next)| has_constant(next))
        }
        Expr::Call(name, args) => args
            .iter()
            .enumerate()
            .any(|(i, arg)| argument(name, i, Wanted::One) == Wanted::One && has_constant(arg)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        [("税率", "Sheet1!$H$1"), ("单价", "Sheet1!$B$2:$B$9")]
            .into_iter()
            .map(|(name, refers_to)| {
                let defined = DefinedName {
                    name: name.into(),
                    refers_to: refers_to.into(),
                };
                (name.to_uppercase(), defined)
            })
            .collect()
    }

    #[test]
    fn ordinary_formulas_of_files_take_one_value() {
        for (file, here) in [
            // Nothing to say.
            ("SUM(A1:A9)*2", "SUM(A1:A9)*2"),
            ("VLOOKUP(A1,C:D,2,FALSE)", "VLOOKUP(A1,C:D,2,FALSE)"),
            ("IF(A1>2,B1,C1)", "IF(A1>2,B1,C1)"),
            ("COUNTIF(A1:A9,B1)", "COUNTIF(A1:A9,B1)"),
            ("A1*税率", "A1*税率"),
            ("SUM(_xlfn.ANCHORARRAY(B1))", "SUM(B1#)"),
            ("_xlfn.XLOOKUP(A1,C:C,D:D)", "XLOOKUP(A1,C:C,D:D)"),
            // Functions that took arrays all along.
            (
                "SUMPRODUCT((A1:A9=\"x\")*B1:B9)",
                "SUMPRODUCT((A1:A9=\"x\")*B1:B9)",
            ),
            ("SUMPRODUCT(LEN(A1:A9))", "SUMPRODUCT(LEN(A1:A9))"),
            (
                "LOOKUP(2,1/(A1:A9<>\"\"),B1:B9)",
                "LOOKUP(2,1/(A1:A9<>\"\"),B1:B9)",
            ),
            ("SUM({1,2,3}*2)", "SUM({1,2,3}*2)"),
            ("SUM(LARGE(A1:A9,{1,2,3}))", "SUM(LARGE(A1:A9,{1,2,3}))"),
            ("OR(A1={1,2,3})", "OR(A1={1,2,3})"),
            // One value of a range or an array.
            ("A1:A9*2", "@A1:A9*2"),
            ("A:A", "@A:A"),
            ("B2*单价", "B2*@单价"),
            ("SUM(A1:A9*B1:B9)", "SUM(@A1:A9*@B1:B9)"),
            ("SUM(IF(A1:A9>1,B1:B9))", "SUM(IF(@A1:A9>1,B1:B9))"),
            (
                "SUMPRODUCT(IF(A1:A9>1,B1:B9))",
                "SUMPRODUCT(IF(@A1:A9>1,B1:B9))",
            ),
            ("LEN(A1:A9)", "LEN(@A1:A9)"),
            ("INDEX(A1:A9,B1)", "@INDEX(A1:A9,B1)"),
            ("SUM(INDEX(A1:C9,0,2))", "SUM(INDEX(A1:C9,0,2))"),
            ("INDIRECT(B1)&\"x\"", "@INDIRECT(B1)&\"x\""),
            ("{1,2,3}", "@{1,2,3}"),
            ("ROW(A1:A9)", "@ROW(A1:A9)"),
            ("ROW(A5)", "ROW(A5)"),
            ("A1:INDEX(A:A,5)", "@A1:INDEX(A:A,5)"),
            ("COUNTIF(A1:A9,B1:B9)", "COUNTIF(A1:A9,@B1:B9)"),
            ("_xlfn.UNIQUE(A1:A9)", "@UNIQUE(A1:A9)"),
        ] {
            assert_eq!(from_file(file, &names()), here, "{file}");
            // And back as it was.
            let back = to_file(here, &names());
            assert_eq!(back, (file.to_owned(), false), "{here}");
        }
    }

    #[test]
    fn formulas_that_may_spill_are_marked() {
        for (here, file) in [
            ("A1:A9*2", "A1:A9*2"),
            ("SUM(A1:A9*B1:B9)", "SUM(A1:A9*B1:B9)"),
            ("SORT(A1:A9)", "_xlfn._xlws.SORT(A1:A9)"),
            ("B1#", "_xlfn.ANCHORARRAY(B1)"),
            ("{1,2,3}", "{1,2,3}"),
            // What says one value where files say it otherwise.
            ("SUM(@A1:A9)", "SUM(_xlfn.SINGLE(A1:A9))"),
            ("@A1:A9*B1:B9", "_xlfn.SINGLE(A1:A9)*B1:B9"),
            (
                "LET(x,A1:A9,SUM(x))",
                "_xlfn.LET(_xlpm.x,A1:A9,SUM(_xlpm.x))",
            ),
        ] {
            let there = to_file(here, &names());
            assert_eq!(there, (file.to_owned(), true), "{here}");
        }
    }
}
