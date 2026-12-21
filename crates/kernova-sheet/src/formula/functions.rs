//! The worksheet functions Kernova evaluates.

use super::ast::Expr;
use super::eval::{Calc, Grid, Val, compare, err, num, power, to_bool, to_number, to_text};
use crate::format::{date_to_serial, format_value, round_half_away, round15, serial_to_date};
use crate::input::parse_number;
use crate::{CellError, CellRange, CellRef, Value};
use std::cmp::Ordering;

/// The functions Kernova evaluates, in upper case.
pub const FUNCTIONS: &[&str] = &[
    "ABS",
    "AND",
    "AVERAGE",
    "AVERAGEIF",
    "CHOOSE",
    "CONCAT",
    "CONCATENATE",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "DATE",
    "DAY",
    "EXACT",
    "FALSE",
    "FIND",
    "HLOOKUP",
    "IF",
    "IFERROR",
    "IFNA",
    "IFS",
    "INDEX",
    "INT",
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISLOGICAL",
    "ISNA",
    "ISNUMBER",
    "ISTEXT",
    "LEFT",
    "LEN",
    "LOWER",
    "MATCH",
    "MAX",
    "MID",
    "MIN",
    "MOD",
    "MONTH",
    "NA",
    "NOT",
    "OR",
    "PI",
    "POWER",
    "PRODUCT",
    "REPT",
    "RIGHT",
    "ROUND",
    "ROUNDDOWN",
    "ROUNDUP",
    "SEARCH",
    "SIGN",
    "SQRT",
    "SUBSTITUTE",
    "SUM",
    "SUMIF",
    "SUMIFS",
    "SUMPRODUCT",
    "TEXT",
    "TEXTJOIN",
    "TRIM",
    "TRUE",
    "UPPER",
    "VALUE",
    "VLOOKUP",
    "XOR",
    "YEAR",
];

/// Functions that Excel files store with the `_xlfn.` prefix, being newer
/// than Excel 2007.
const NEW_IN_FILE: &[&str] = &["CONCAT", "IFNA", "IFS", "TEXTJOIN", "XOR"];

pub fn is_known(name: &str) -> bool {
    FUNCTIONS.binary_search(&name).is_ok()
}

pub(crate) fn is_new_in_file(name: &str) -> bool {
    NEW_IN_FILE.contains(&name)
}

/// The longest text a cell may hold, as in Excel.
const MAX_TEXT: usize = 32_767;

/// Values gathered from a function's arguments: those from references, and
/// those given directly.
enum Item {
    FromRef(Value),
    Direct(Value),
}

/// A SUMIF-style criterion.
struct Criterion {
    op: Ordering2,
    target: Value,
}

#[derive(Clone, Copy, PartialEq)]
enum Ordering2 {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Criterion {
    fn new(value: &Value) -> Criterion {
        let Value::Text(text) = value else {
            let target = if value.is_empty() {
                Value::Text(String::new())
            } else {
                value.clone()
            };
            return Criterion {
                op: Ordering2::Eq,
                target,
            };
        };
        let (op, rest) = [
            ("<>", Ordering2::Ne),
            ("<=", Ordering2::Le),
            (">=", Ordering2::Ge),
            ("<", Ordering2::Lt),
            (">", Ordering2::Gt),
            ("=", Ordering2::Eq),
        ]
        .iter()
        .find_map(|(prefix, op)| text.strip_prefix(prefix).map(|rest| (*op, rest)))
        .unwrap_or((Ordering2::Eq, text.as_str()));
        let target = if let Some((n, _)) = parse_number(rest) {
            Value::Number(n)
        } else if rest.eq_ignore_ascii_case("true") {
            Value::Bool(true)
        } else if rest.eq_ignore_ascii_case("false") {
            Value::Bool(false)
        } else if let Some(error) = CellError::parse(rest) {
            Value::Error(error)
        } else {
            Value::Text(rest.to_owned())
        };
        Criterion { op, target }
    }

    fn matches(&self, value: &Value) -> bool {
        let eq = match (&self.target, value) {
            (Value::Text(pattern), _) if pattern.is_empty() => {
                matches!(value, Value::Empty) || matches!(value, Value::Text(t) if t.is_empty())
            }
            (Value::Text(pattern), Value::Text(text)) => {
                if matches!(self.op, Ordering2::Eq | Ordering2::Ne) {
                    wildcard_match(pattern, text)
                } else {
                    return self.order(compare(value, &self.target));
                }
            }
            (Value::Number(n), Value::Number(x)) => {
                if matches!(self.op, Ordering2::Eq | Ordering2::Ne) {
                    round15(*n) == round15(*x)
                } else {
                    return self.order(x.partial_cmp(n).unwrap_or(Ordering::Equal));
                }
            }
            (Value::Number(n), Value::Text(text))
                if self.op == Ordering2::Eq || self.op == Ordering2::Ne =>
            {
                parse_number(text).is_some_and(|(x, _)| round15(x) == round15(*n))
            }
            (Value::Bool(b), Value::Bool(x)) => {
                if matches!(self.op, Ordering2::Eq | Ordering2::Ne) {
                    b == x
                } else {
                    return self.order(x.cmp(b));
                }
            }
            (Value::Error(e), Value::Error(x)) => e == x,
            _ => false,
        };
        match self.op {
            Ordering2::Eq => eq,
            Ordering2::Ne => !eq,
            _ => false,
        }
    }

    fn order(&self, ordering: Ordering) -> bool {
        match self.op {
            Ordering2::Lt => ordering == Ordering::Less,
            Ordering2::Le => ordering != Ordering::Greater,
            Ordering2::Gt => ordering == Ordering::Greater,
            Ordering2::Ge => ordering != Ordering::Less,
            Ordering2::Eq => ordering == Ordering::Equal,
            Ordering2::Ne => ordering != Ordering::Equal,
        }
    }

    fn matches_empty(&self) -> bool {
        self.matches(&Value::Empty)
    }
}

/// Matches text against a pattern with `*`, `?` and `~` escapes, ignoring
/// case.
pub(crate) fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // Tokens: Some(c) literal, None for '*', Some('\0')-free '?' as a flag.
    #[derive(Clone, Copy, PartialEq)]
    enum Tok {
        Lit(char),
        Any,
        Star,
    }
    let mut toks = Vec::new();
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            '~' if i + 1 < p.len() => {
                toks.push(Tok::Lit(p[i + 1]));
                i += 2;
                continue;
            }
            '*' => toks.push(Tok::Star),
            '?' => toks.push(Tok::Any),
            c => toks.push(Tok::Lit(c)),
        }
        i += 1;
    }
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < toks.len() && (toks[pi] == Tok::Any || toks[pi] == Tok::Lit(t[ti])) {
            ti += 1;
            pi += 1;
        } else if pi < toks.len() && toks[pi] == Tok::Star {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while pi < toks.len() && toks[pi] == Tok::Star {
        pi += 1;
    }
    pi == toks.len()
}

fn text(value: String) -> Val {
    if value.chars().count() > MAX_TEXT {
        err(CellError::Value)
    } else {
        Val::V(Value::Text(value))
    }
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(error) => return err(error),
        }
    };
}

impl Calc<'_> {
    pub(crate) fn call(&mut self, name: &str, args: &[Expr], s: usize) -> Val {
        let n = args.len();
        let arity = |min: usize, max: usize| (min..=max).contains(&n);
        let ok = match name {
            "PI" | "NA" | "TRUE" | "FALSE" => n == 0,
            "ABS" | "INT" | "SQRT" | "SIGN" | "NOT" | "LEN" | "UPPER" | "LOWER" | "TRIM"
            | "VALUE" | "ISBLANK" | "ISNUMBER" | "ISTEXT" | "ISERROR" | "ISERR" | "ISNA"
            | "ISLOGICAL" | "YEAR" | "MONTH" | "DAY" => n == 1,
            "MOD" | "POWER" | "IFERROR" | "IFNA" | "EXACT" | "REPT" | "TEXT" => n == 2,
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" => n == 2,
            "LEFT" | "RIGHT" => arity(1, 2),
            "MID" | "DATE" => n == 3,
            "IF" => arity(1, 3),
            "FIND" | "SEARCH" => arity(2, 3),
            "SUBSTITUTE" => arity(3, 4),
            "SUMIF" | "AVERAGEIF" => arity(2, 3),
            "COUNTIF" => n == 2,
            "COUNTBLANK" => n == 1,
            "VLOOKUP" | "HLOOKUP" => arity(3, 4),
            "MATCH" | "INDEX" => arity(2, 3),
            "IFS" => n >= 2 && n.is_multiple_of(2),
            "COUNTIFS" => n >= 2 && n.is_multiple_of(2),
            "SUMIFS" => n >= 3 && n % 2 == 1,
            "TEXTJOIN" => n >= 3,
            "CHOOSE" => n >= 2,
            _ => n >= 1,
        };
        if !ok {
            // Excel refuses such a formula; Kernova shows #VALUE!.
            return err(CellError::Value);
        }
        match name {
            "TRUE" => Value::Bool(true).into(),
            "FALSE" => Value::Bool(false).into(),
            "PI" => num(std::f64::consts::PI),
            "NA" => err(CellError::Na),
            "SUM" => {
                let numbers = tri!(self.numbers(args, s));
                num(numbers.iter().sum())
            }
            "PRODUCT" => {
                let numbers = tri!(self.numbers(args, s));
                if numbers.is_empty() {
                    num(0.0)
                } else {
                    num(numbers.iter().product())
                }
            }
            "AVERAGE" => {
                let numbers = tri!(self.numbers(args, s));
                if numbers.is_empty() {
                    err(CellError::Div0)
                } else {
                    num(numbers.iter().sum::<f64>() / numbers.len() as f64)
                }
            }
            "MIN" => {
                let numbers = tri!(self.numbers(args, s));
                num(numbers
                    .iter()
                    .copied()
                    .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x))))
                    .unwrap_or(0.0))
            }
            "MAX" => {
                let numbers = tri!(self.numbers(args, s));
                num(numbers
                    .iter()
                    .copied()
                    .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
                    .unwrap_or(0.0))
            }
            "COUNT" => {
                let count = self
                    .items(args, s)
                    .iter()
                    .filter(|item| match item {
                        Item::FromRef(v) => matches!(v, Value::Number(_)),
                        Item::Direct(v) => match v {
                            Value::Number(_) | Value::Bool(_) => true,
                            Value::Text(t) => parse_number(t).is_some(),
                            _ => false,
                        },
                    })
                    .count();
                num(count as f64)
            }
            "COUNTA" => {
                let count = self
                    .items(args, s)
                    .iter()
                    .filter(|item| match item {
                        Item::FromRef(v) => !v.is_empty(),
                        Item::Direct(_) => true,
                    })
                    .count();
                num(count as f64)
            }
            "COUNTBLANK" => {
                let Val::Area(sheet, range) = self.eval(&args[0], s) else {
                    return err(CellError::Value);
                };
                let filled = self
                    .area_values(sheet, range)
                    .iter()
                    .filter(|(_, v)| !v.is_empty() && !matches!(v, Value::Text(t) if t.is_empty()))
                    .count() as u64;
                num((range.len() - filled) as f64)
            }
            "ABS" => self.unary_number(&args[0], s, |x| Ok(x.abs())),
            "INT" => self.unary_number(&args[0], s, |x| Ok(x.floor())),
            "SIGN" => self.unary_number(&args[0], s, |x| {
                Ok(if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    0.0
                })
            }),
            "SQRT" => self.unary_number(&args[0], s, |x| {
                if x < 0.0 {
                    Err(CellError::Num)
                } else {
                    Ok(x.sqrt())
                }
            }),
            "MOD" => {
                let x = tri!(self.number_arg(&args[0], s));
                let y = tri!(self.number_arg(&args[1], s));
                if y == 0.0 {
                    return err(CellError::Div0);
                }
                num(x - y * (x / y).floor())
            }
            "POWER" => {
                let x = tri!(self.number_arg(&args[0], s));
                let y = tri!(self.number_arg(&args[1], s));
                num(tri!(power(x, y)))
            }
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" => {
                let x = tri!(self.number_arg(&args[0], s));
                let digits = tri!(self.number_arg(&args[1], s)).trunc() as i32;
                let digits = digits.clamp(-308, 308);
                num(match name {
                    "ROUND" => round_half_away(x, digits),
                    _ => {
                        let factor = 10f64.powi(digits);
                        let scaled = round15(x * factor);
                        let rounded = if name == "ROUNDUP" {
                            scaled.abs().ceil().copysign(x)
                        } else {
                            scaled.abs().floor().copysign(x)
                        };
                        round15(rounded / factor)
                    }
                })
            }
            "SUMPRODUCT" => self.sumproduct(args, s),
            "SUMIF" | "AVERAGEIF" => self.sumif(name == "AVERAGEIF", args, s),
            "COUNTIF" => self.countifs(args, s),
            "COUNTIFS" => self.countifs(args, s),
            "SUMIFS" => self.sumifs(args, s),
            "IF" => {
                let condition = self.eval_scalar(&args[0], s);
                let truth = tri!(to_bool(&condition));
                match (truth, args.get(1), args.get(2)) {
                    (true, Some(then), _) => self.branch(then, s),
                    (true, None, _) => Value::Bool(true).into(),
                    (false, _, Some(otherwise)) => self.branch(otherwise, s),
                    (false, _, None) => Value::Bool(false).into(),
                }
            }
            "IFS" => {
                for pair in args.chunks(2) {
                    let condition = self.eval_scalar(&pair[0], s);
                    if tri!(to_bool(&condition)) {
                        return self.branch(&pair[1], s);
                    }
                }
                err(CellError::Na)
            }
            "IFERROR" | "IFNA" => {
                let value = self.eval(&args[0], s);
                let scalar = match &value {
                    Val::V(v) => v.clone(),
                    Val::Area(..) => self.scalar(value.clone(), s),
                };
                let caught = match &scalar {
                    Value::Error(CellError::Na) => true,
                    Value::Error(_) => name == "IFERROR",
                    _ => false,
                };
                if caught {
                    self.branch(&args[1], s)
                } else {
                    value
                }
            }
            "AND" | "OR" | "XOR" => {
                let mut values = Vec::new();
                for item in self.items(args, s) {
                    match item {
                        Item::FromRef(Value::Bool(b)) => values.push(b),
                        Item::FromRef(Value::Number(n)) => values.push(n != 0.0),
                        Item::FromRef(Value::Error(e)) => return err(e),
                        Item::FromRef(_) => {}
                        Item::Direct(Value::Empty) => {}
                        Item::Direct(v) => values.push(tri!(to_bool(&v))),
                    }
                }
                if values.is_empty() {
                    return err(CellError::Value);
                }
                Value::Bool(match name {
                    "AND" => values.iter().all(|b| *b),
                    "OR" => values.iter().any(|b| *b),
                    _ => values.iter().filter(|b| **b).count() % 2 == 1,
                })
                .into()
            }
            "NOT" => {
                let value = self.eval_scalar(&args[0], s);
                Value::Bool(!tri!(to_bool(&value))).into()
            }
            "CONCATENATE" => {
                let mut out = String::new();
                for arg in args {
                    let value = self.eval_scalar(arg, s);
                    out.push_str(&tri!(to_text(&value)));
                }
                text(out)
            }
            "CONCAT" => {
                let mut out = String::new();
                for item in self.items(args, s) {
                    let (Item::FromRef(v) | Item::Direct(v)) = item;
                    out.push_str(&tri!(to_text(&v)));
                }
                text(out)
            }
            "TEXTJOIN" => {
                let delimiter = tri!(to_text(&self.eval_scalar(&args[0], s)));
                let ignore_empty = tri!(to_bool(&self.eval_scalar(&args[1], s)));
                let mut parts = Vec::new();
                for item in self.items(&args[2..], s) {
                    let (Item::FromRef(v) | Item::Direct(v)) = item;
                    let part = tri!(to_text(&v));
                    if !(ignore_empty && part.is_empty()) {
                        parts.push(part);
                    }
                }
                text(parts.join(&delimiter))
            }
            "LEN" => {
                let t = tri!(self.text_arg(&args[0], s));
                num(t.chars().count() as f64)
            }
            "LEFT" | "RIGHT" => {
                let t = tri!(self.text_arg(&args[0], s));
                let count = match args.get(1) {
                    Some(arg) if *arg != Expr::Missing => tri!(self.number_arg(arg, s)).trunc(),
                    Some(_) => 0.0,
                    None => 1.0,
                };
                if count < 0.0 {
                    return err(CellError::Value);
                }
                let chars: Vec<char> = t.chars().collect();
                let count = (count as usize).min(chars.len());
                text(if name == "LEFT" {
                    chars[..count].iter().collect()
                } else {
                    chars[chars.len() - count..].iter().collect()
                })
            }
            "MID" => {
                let t = tri!(self.text_arg(&args[0], s));
                let start = tri!(self.number_arg(&args[1], s)).trunc();
                let count = tri!(self.number_arg(&args[2], s)).trunc();
                if start < 1.0 || count < 0.0 {
                    return err(CellError::Value);
                }
                let out: String = t
                    .chars()
                    .skip(start as usize - 1)
                    .take(count.min(MAX_TEXT as f64) as usize)
                    .collect();
                text(out)
            }
            "UPPER" => text(tri!(self.text_arg(&args[0], s)).to_uppercase()),
            "LOWER" => text(tri!(self.text_arg(&args[0], s)).to_lowercase()),
            "TRIM" => {
                let t = tri!(self.text_arg(&args[0], s));
                text(
                    t.split(' ')
                        .filter(|p| !p.is_empty())
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            }
            "VALUE" => {
                let value = self.eval_scalar(&args[0], s);
                match value {
                    Value::Number(n) => num(n),
                    Value::Empty => num(0.0),
                    Value::Text(t) => match parse_number(&t) {
                        Some((n, _)) => num(n),
                        None => err(CellError::Value),
                    },
                    Value::Bool(_) => err(CellError::Value),
                    Value::Error(e) => err(e),
                }
            }
            "TEXT" => {
                let value = self.eval_scalar(&args[0], s);
                if let Value::Error(e) = value {
                    return err(e);
                }
                let code = tri!(self.text_arg(&args[1], s));
                let value = match &value {
                    Value::Text(t) => match parse_number(t) {
                        Some((n, _)) => Value::Number(n),
                        None => value.clone(),
                    },
                    Value::Empty => Value::Number(0.0),
                    _ => value.clone(),
                };
                text(format_value(&value, &code))
            }
            "FIND" | "SEARCH" => {
                let needle = tri!(self.text_arg(&args[0], s));
                let haystack = tri!(self.text_arg(&args[1], s));
                let start = match args.get(2) {
                    Some(arg) => tri!(self.number_arg(arg, s)).trunc(),
                    None => 1.0,
                };
                let chars: Vec<char> = haystack.chars().collect();
                if start < 1.0 || start as usize > chars.len() + 1 {
                    return err(CellError::Value);
                }
                let start = start as usize - 1;
                if needle.is_empty() {
                    return num((start + 1) as f64);
                }
                let found = if name == "FIND" {
                    let needle: Vec<char> = needle.chars().collect();
                    (start..chars.len()).find(|&i| {
                        i + needle.len() <= chars.len() && chars[i..i + needle.len()] == needle[..]
                    })
                } else {
                    let pattern = format!("{needle}*");
                    (start..chars.len()).find(|&i| {
                        let rest: String = chars[i..].iter().collect();
                        wildcard_match(&pattern, &rest)
                    })
                };
                match found {
                    Some(i) => num((i + 1) as f64),
                    None => err(CellError::Value),
                }
            }
            "SUBSTITUTE" => {
                let t = tri!(self.text_arg(&args[0], s));
                let old = tri!(self.text_arg(&args[1], s));
                let new = tri!(self.text_arg(&args[2], s));
                if old.is_empty() {
                    return text(t);
                }
                match args.get(3) {
                    None => text(t.replace(&old, &new)),
                    Some(arg) => {
                        let instance = tri!(self.number_arg(arg, s)).trunc();
                        if instance < 1.0 {
                            return err(CellError::Value);
                        }
                        match t.match_indices(&old).nth(instance as usize - 1) {
                            Some((at, _)) => {
                                text(format!("{}{new}{}", &t[..at], &t[at + old.len()..]))
                            }
                            None => text(t),
                        }
                    }
                }
            }
            "REPT" => {
                let t = tri!(self.text_arg(&args[0], s));
                let times = tri!(self.number_arg(&args[1], s)).trunc();
                if times < 0.0 || t.chars().count() as f64 * times > MAX_TEXT as f64 {
                    return err(CellError::Value);
                }
                text(t.repeat(times as usize))
            }
            "EXACT" => {
                let a = tri!(self.text_arg(&args[0], s));
                let b = tri!(self.text_arg(&args[1], s));
                Value::Bool(a == b).into()
            }
            "ISBLANK" | "ISNUMBER" | "ISTEXT" | "ISERROR" | "ISERR" | "ISNA" | "ISLOGICAL" => {
                let value = self.eval_scalar(&args[0], s);
                Value::Bool(match name {
                    "ISBLANK" => value.is_empty() && matches!(args[0], Expr::Ref(_)),
                    "ISNUMBER" => matches!(value, Value::Number(_)),
                    "ISTEXT" => matches!(value, Value::Text(_)),
                    "ISERROR" => matches!(value, Value::Error(_)),
                    "ISERR" => matches!(value, Value::Error(e) if e != CellError::Na),
                    "ISNA" => matches!(value, Value::Error(CellError::Na)),
                    _ => matches!(value, Value::Bool(_)),
                })
                .into()
            }
            "DATE" => {
                let mut year = tri!(self.number_arg(&args[0], s)).trunc() as i64;
                let month = tri!(self.number_arg(&args[1], s)).trunc() as i64;
                let day = tri!(self.number_arg(&args[2], s)).trunc() as i64;
                if (0..1900).contains(&year) {
                    year += 1900;
                }
                if !(1900..10_000).contains(&year) {
                    return err(CellError::Num);
                }
                let months = year * 12 + month - 1;
                let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
                let Some(base) = (if y < 1900 {
                    Some(-1.0e9)
                } else {
                    date_to_serial(y, m, 1)
                }) else {
                    return err(CellError::Num);
                };
                let serial = base + (day - 1) as f64;
                if !(0.0..=2_958_465.0).contains(&serial) {
                    return err(CellError::Num);
                }
                num(serial)
            }
            "YEAR" | "MONTH" | "DAY" => {
                let serial = tri!(self.number_arg(&args[0], s));
                let Some((y, m, d)) = serial_to_date(serial) else {
                    return err(CellError::Num);
                };
                num(match name {
                    "YEAR" => y as f64,
                    "MONTH" => f64::from(m),
                    _ => f64::from(d),
                })
            }
            "CHOOSE" => {
                let index = tri!(self.number_arg(&args[0], s)).trunc();
                if index < 1.0 || index as usize >= args.len() {
                    return err(CellError::Value);
                }
                self.branch(&args[index as usize], s)
            }
            "VLOOKUP" | "HLOOKUP" => self.lookup(name == "VLOOKUP", args, s),
            "MATCH" => self.match_fn(args, s),
            "INDEX" => self.index(args, s),
            _ => err(CellError::Name),
        }
    }

    /// An argument chosen by IF and the like: a reference stays one, a
    /// missing argument is 0.
    fn branch(&mut self, expr: &Expr, s: usize) -> Val {
        match expr {
            Expr::Missing => Value::Number(0.0).into(),
            _ => self.eval(expr, s),
        }
    }

    fn items(&mut self, args: &[Expr], s: usize) -> Vec<Item> {
        let mut items = Vec::new();
        for arg in args {
            match self.eval(arg, s) {
                Val::Area(sheet, range) => {
                    for (_, value) in self.area_values(sheet, range) {
                        items.push(Item::FromRef(value));
                    }
                }
                Val::V(value) => items.push(Item::Direct(value)),
            }
        }
        items
    }

    /// The numbers of SUM's arguments: numbers in references (other values
    /// there are skipped), and direct arguments taken as numbers.
    fn numbers(&mut self, args: &[Expr], s: usize) -> Result<Vec<f64>, CellError> {
        let mut numbers = Vec::new();
        for item in self.items(args, s) {
            match item {
                Item::FromRef(Value::Number(n)) => numbers.push(n),
                Item::FromRef(Value::Error(e)) => return Err(e),
                Item::FromRef(_) => {}
                Item::Direct(Value::Empty) => {}
                Item::Direct(v) => numbers.push(to_number(&v)?),
            }
        }
        Ok(numbers)
    }

    fn number_arg(&mut self, expr: &Expr, s: usize) -> Result<f64, CellError> {
        let value = self.eval_scalar(expr, s);
        to_number(&value)
    }

    fn text_arg(&mut self, expr: &Expr, s: usize) -> Result<String, CellError> {
        let value = self.eval_scalar(expr, s);
        to_text(&value)
    }

    fn unary_number(&mut self, expr: &Expr, s: usize, f: fn(f64) -> Result<f64, CellError>) -> Val {
        let x = tri!(self.number_arg(expr, s));
        num(tri!(f(x)))
    }

    fn grid_of(
        &mut self,
        expr: &Expr,
        s: usize,
    ) -> Result<(Grid, Option<(usize, CellRange)>), CellError> {
        match self.eval(expr, s) {
            Val::Area(sheet, range) => Ok((self.grid(sheet, range), Some((sheet, range)))),
            Val::V(Value::Error(e)) => Err(e),
            Val::V(value) => Ok((Grid::from_value(value), None)),
        }
    }

    fn sumproduct(&mut self, args: &[Expr], s: usize) -> Val {
        let mut grids = Vec::new();
        for arg in args {
            grids.push(tri!(self.grid_of(arg, s)).0);
        }
        let (rows, cols) = (grids[0].rows, grids[0].cols);
        if grids.iter().any(|g| g.rows != rows || g.cols != cols) {
            return err(CellError::Value);
        }
        let used_rows = grids
            .iter()
            .map(Grid::used_rows)
            .max()
            .unwrap_or(0)
            .min(rows);
        let used_cols = grids
            .iter()
            .map(Grid::used_cols)
            .max()
            .unwrap_or(0)
            .min(cols);
        let mut total = 0.0;
        for r in 0..used_rows {
            for c in 0..used_cols {
                let mut product = 1.0;
                for grid in &grids {
                    match grid.get(r, c) {
                        Value::Number(n) => product *= n,
                        Value::Error(e) => return err(e),
                        _ => product = 0.0,
                    }
                }
                total += product;
            }
        }
        num(total)
    }

    fn criteria_range(&mut self, expr: &Expr, s: usize) -> Result<(usize, CellRange), CellError> {
        match self.eval(expr, s) {
            Val::Area(sheet, range) => Ok((sheet, range)),
            Val::V(Value::Error(e)) => Err(e),
            Val::V(_) => Err(CellError::Value),
        }
    }

    fn sumif(&mut self, average: bool, args: &[Expr], s: usize) -> Val {
        let (sheet, range) = tri!(self.criteria_range(&args[0], s));
        let criterion = Criterion::new(&self.eval_scalar(&args[1], s));
        let (sum_sheet, sum_start) = match args.get(2) {
            Some(arg) => {
                let (sheet, range) = tri!(self.criteria_range(arg, s));
                (sheet, range.start)
            }
            None => (sheet, range.start),
        };
        let mut total = 0.0;
        let mut count = 0usize;
        let Some(clipped) = self.clip(sheet, range) else {
            return if average {
                err(CellError::Div0)
            } else {
                num(0.0)
            };
        };
        for at in clipped.iter().collect::<Vec<_>>() {
            let value = self.cell_value(sheet, at);
            if !criterion.matches(&value) {
                continue;
            }
            let target = CellRef::new(
                sum_start.row + (at.row - range.start.row),
                sum_start.col + (at.col - range.start.col),
            );
            match self.cell_value(sum_sheet, target) {
                Value::Number(n) => {
                    total += n;
                    count += 1;
                }
                Value::Error(e) => return err(e),
                _ => {}
            }
        }
        if average {
            if count == 0 {
                err(CellError::Div0)
            } else {
                num(total / count as f64)
            }
        } else {
            num(total)
        }
    }

    /// The places, relative to each range's top left, where every
    /// criterion holds; `None` stands for matches outside the used cells.
    fn matching(&mut self, pairs: &[Expr], s: usize) -> Result<(Vec<(u32, u32)>, u64), CellError> {
        let mut ranges = Vec::new();
        for pair in pairs.chunks(2) {
            let (sheet, range) = self.criteria_range(&pair[0], s)?;
            let criterion = Criterion::new(&self.eval_scalar(&pair[1], s));
            ranges.push((sheet, range, criterion));
        }
        let (rows, cols) = (ranges[0].1.rows(), ranges[0].1.cols());
        if ranges
            .iter()
            .any(|(_, r, _)| r.rows() != rows || r.cols() != cols)
        {
            return Err(CellError::Value);
        }
        // Places within the used cells of any range are checked one by one;
        // the rest match only if every criterion matches an empty cell.
        let mut extent = (0u32, 0u32);
        for (sheet, range, _) in &ranges {
            if let Some(clipped) = self.clip(*sheet, *range) {
                extent.0 = extent.0.max(clipped.end.row - range.start.row + 1);
                extent.1 = extent.1.max(clipped.end.col - range.start.col + 1);
            }
        }
        let extent = (extent.0.min(rows), extent.1.min(cols));
        let mut places = Vec::new();
        for r in 0..extent.0 {
            for c in 0..extent.1 {
                let mut all = true;
                for (sheet, range, criterion) in &ranges {
                    let value = self.cell_value(
                        *sheet,
                        CellRef::new(range.start.row + r, range.start.col + c),
                    );
                    if !criterion.matches(&value) {
                        all = false;
                        break;
                    }
                }
                if all {
                    places.push((r, c));
                }
            }
        }
        let outside = if ranges.iter().all(|(_, _, c)| c.matches_empty()) {
            u64::from(rows) * u64::from(cols) - u64::from(extent.0) * u64::from(extent.1)
        } else {
            0
        };
        Ok((places, outside))
    }

    fn countifs(&mut self, args: &[Expr], s: usize) -> Val {
        let (places, outside) = tri!(self.matching(args, s));
        num(places.len() as f64 + outside as f64)
    }

    fn sumifs(&mut self, args: &[Expr], s: usize) -> Val {
        let (sheet, range) = tri!(self.criteria_range(&args[0], s));
        let (places, _) = tri!(self.matching(&args[1..], s));
        let first = tri!(self.criteria_range(&args[1], s)).1;
        if first.rows() != range.rows() || first.cols() != range.cols() {
            return err(CellError::Value);
        }
        let mut total = 0.0;
        for (r, c) in places {
            match self.cell_value(
                sheet,
                CellRef::new(range.start.row + r, range.start.col + c),
            ) {
                Value::Number(n) => total += n,
                Value::Error(e) => return err(e),
                _ => {}
            }
        }
        num(total)
    }

    fn lookup(&mut self, vertical: bool, args: &[Expr], s: usize) -> Val {
        let needle = self.eval_scalar(&args[0], s);
        if let Value::Error(e) = needle {
            return err(e);
        }
        let (sheet, range) = match self.eval(&args[1], s) {
            Val::Area(sheet, range) => (sheet, range),
            Val::V(Value::Error(e)) => return err(e),
            Val::V(_) => return err(CellError::Na),
        };
        let index = tri!(self.number_arg(&args[2], s)).trunc();
        let approximate = match args.get(3) {
            Some(Expr::Missing) => false,
            Some(arg) => tri!(to_bool(&self.eval_scalar(arg, s))),
            None => true,
        };
        let span = if vertical { range.cols() } else { range.rows() };
        if index < 1.0 {
            return err(CellError::Value);
        }
        if index > f64::from(span) {
            return err(CellError::Ref);
        }
        let length = if vertical { range.rows() } else { range.cols() };
        let used = self.clip(sheet, range).map_or(0, |c| {
            if vertical {
                c.end.row - range.start.row + 1
            } else {
                c.end.col - range.start.col + 1
            }
        });
        let key_at = |i: u32| {
            if vertical {
                CellRef::new(range.start.row + i, range.start.col)
            } else {
                CellRef::new(range.start.row, range.start.col + i)
            }
        };
        let mut keys = Vec::new();
        for i in 0..used.min(length) {
            keys.push(self.cell_value(sheet, key_at(i)));
        }
        let found = find_position(&needle, &keys, if approximate { 1 } else { 0 });
        let Some(i) = found else {
            return err(CellError::Na);
        };
        let offset = index as u32 - 1;
        let at = if vertical {
            CellRef::new(range.start.row + i as u32, range.start.col + offset)
        } else {
            CellRef::new(range.start.row + offset, range.start.col + i as u32)
        };
        Val::Area(sheet, CellRange::cell(at))
    }

    fn match_fn(&mut self, args: &[Expr], s: usize) -> Val {
        let needle = self.eval_scalar(&args[0], s);
        if let Value::Error(e) = needle {
            return err(e);
        }
        let kind = match args.get(2) {
            Some(arg) => tri!(self.number_arg(arg, s)),
            None => 1.0,
        };
        let kind = if kind > 0.0 {
            1
        } else if kind < 0.0 {
            -1
        } else {
            0
        };
        let (grid, _) = tri!(self.grid_of(&args[1], s));
        if grid.rows != 1 && grid.cols != 1 {
            return err(CellError::Na);
        }
        let length = grid.rows.max(grid.cols);
        let used = if grid.rows == 1 {
            grid.used_cols()
        } else {
            grid.used_rows()
        };
        let values: Vec<Value> = (0..used.min(length))
            .map(|i| {
                if grid.rows == 1 {
                    grid.get(0, i)
                } else {
                    grid.get(i, 0)
                }
            })
            .collect();
        match find_position(&needle, &values, kind) {
            Some(i) => num((i + 1) as f64),
            None => err(CellError::Na),
        }
    }

    fn index(&mut self, args: &[Expr], s: usize) -> Val {
        let (grid, area) = tri!(self.grid_of(&args[0], s));
        let row = tri!(self.number_arg(&args[1], s)).trunc();
        let col = match args.get(2) {
            Some(Expr::Missing) | None => None,
            Some(arg) => Some(tri!(self.number_arg(arg, s)).trunc()),
        };
        if row < 0.0 || col.is_some_and(|c| c < 0.0) {
            return err(CellError::Value);
        }
        // A single row or column takes one index for its length.
        let (row, col) = match col {
            None if grid.rows == 1 && grid.cols > 1 => (1.0, row),
            None => (row, if grid.cols == 1 { 1.0 } else { 0.0 }),
            Some(col) => (row, col),
        };
        if row as usize > grid.rows || col as usize > grid.cols {
            return err(CellError::Ref);
        }
        let Some((sheet, range)) = area else {
            return if row <= 1.0 && col <= 1.0 {
                grid.get(0, 0).into()
            } else {
                err(CellError::Ref)
            };
        };
        let (r0, r1) = if row == 0.0 {
            (range.start.row, range.end.row)
        } else {
            let r = range.start.row + row as u32 - 1;
            (r, r)
        };
        let (c0, c1) = if col == 0.0 {
            (range.start.col, range.end.col)
        } else {
            let c = range.start.col + col as u32 - 1;
            (c, c)
        };
        Val::Area(
            sheet,
            CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1)),
        )
    }
}

/// MATCH's search: 0 finds the first equal value (with wildcards for
/// text), 1 the last value not greater in sorted data, -1 the last value
/// not less in data sorted downwards.
fn find_position(needle: &Value, values: &[Value], kind: i32) -> Option<usize> {
    let same_kind = |v: &Value| {
        std::mem::discriminant(v) == std::mem::discriminant(needle)
            || matches!((v, needle), (Value::Empty, Value::Number(_)))
    };
    match kind {
        0 => values.iter().position(|v| match (needle, v) {
            (Value::Text(pattern), Value::Text(text)) => wildcard_match(pattern, text),
            _ => same_kind(v) && !v.is_empty() && compare(v, needle) == Ordering::Equal,
        }),
        1 => {
            let mut found = None;
            for (i, v) in values.iter().enumerate() {
                if v.is_empty() || !same_kind(v) {
                    continue;
                }
                match compare(v, needle) {
                    Ordering::Greater => break,
                    _ => found = Some(i),
                }
            }
            found
        }
        _ => {
            let mut found = None;
            for (i, v) in values.iter().enumerate() {
                if v.is_empty() || !same_kind(v) {
                    continue;
                }
                match compare(v, needle) {
                    Ordering::Less => break,
                    _ => found = Some(i),
                }
            }
            found
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_list_is_sorted() {
        let mut sorted = FUNCTIONS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, FUNCTIONS);
    }

    #[test]
    fn wildcards() {
        assert!(wildcard_match("a*", "Apple"));
        assert!(wildcard_match("?pple", "apple"));
        assert!(!wildcard_match("?pple", "pple"));
        assert!(wildcard_match("*", ""));
        assert!(wildcard_match("a~*", "a*"));
        assert!(!wildcard_match("a~*", "ab"));
        assert!(wildcard_match("*b*", "abc"));
    }
}
