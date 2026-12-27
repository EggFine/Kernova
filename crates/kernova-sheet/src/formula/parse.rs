//! Reading formula text into a tree.

use super::ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
use super::text_value::{PRECISION, cut};
use crate::cell::{MAX_COLS, MAX_ROWS, parse_column};
use crate::{CellError, Value};

/// Why formula text could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("公式有误：{0}")]
    Syntax(String),
    /// Valid Excel that Kernova cannot read yet, such as table references.
    #[error("Kernova 暂不支持公式中的{0}")]
    Unsupported(&'static str),
}

/// Formulas longer than Excel allows are refused.
const MAX_FORMULA_CHARS: usize = 8192;
/// Functions within functions, as Excel counts them: 64 levels in the
/// outermost one.
const MAX_CALLS: usize = 65;
/// Nesting of any kind deeper than this is refused, parentheses and signs
/// included.
const MAX_NESTING: usize = 256;
/// As is more than this after a single value.
const MAX_RUN: usize = 16;
/// And a tree higher than this, operators included. What goes through one
/// goes a call deeper for each level, and has to do with a small stack: half
/// a megabyte in the threads of a pool.
const MAX_HEIGHT: usize = 512;

/// Parses a formula, with or without its leading `=`.
pub fn parse(text: &str) -> Result<Expr, ParseError> {
    let text = text.strip_prefix('=').unwrap_or(text);
    if text.chars().count() > MAX_FORMULA_CHARS {
        return Err(ParseError::Syntax("公式太长".into()));
    }
    let mut parser = Parser {
        chars: text.chars().collect(),
        pos: 0,
        depth: 0,
        calls: 0,
    };
    parser.skip_spaces();
    if parser.at_end() {
        return Err(ParseError::Syntax("公式是空的".into()));
    }
    let expr = parser.expression()?;
    parser.skip_spaces();
    if !parser.at_end() {
        return Err(parser.unexpected());
    }
    // Every level takes a character.
    match parser.chars.len() <= MAX_HEIGHT || height(&expr) <= MAX_HEIGHT {
        true => Ok(expr),
        false => Err(too_deep()),
    }
}

fn too_deep() -> ParseError {
    ParseError::Syntax("公式嵌套太深".into())
}

/// How many levels a tree has.
fn height(expr: &Expr) -> usize {
    let mut most = 0;
    let mut left = vec![(expr, 1)];
    while let Some((expr, level)) = left.pop() {
        most = most.max(level);
        left.extend(expr.parts().into_iter().map(|part| (part, level + 1)));
    }
    most
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    calls: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '.' | '$' | '\\')
        || (!c.is_ascii() && !c.is_whitespace())
}

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '_' | '\\' | '$') || (!c.is_ascii() && !c.is_whitespace())
}

/// Whether an expression can stand where a reference is asked for: one,
/// or something that may give one.
fn may_be_reference(expr: &Expr) -> bool {
    match expr {
        Expr::Ref(_)
        | Expr::Name(_)
        | Expr::Call(..)
        | Expr::Apply(..)
        | Expr::Spilled(_)
        | Expr::Error(CellError::Ref) => true,
        Expr::Chain(_, rest) => rest.first().is_some_and(|(op, _)| op.joins_references()),
        Expr::Paren(inner) => may_be_reference(inner),
        _ => false,
    }
}

/// Counts what follows one value, as the signs in `5%%` and the calls in
/// `f(1)(2)` do: each is a level of its own.
fn longer(run: usize) -> Result<usize, ParseError> {
    match run < MAX_RUN {
        true => Ok(run + 1),
        false => Err(too_deep()),
    }
}

/// Values with operators of one precedence between them.
fn chain(first: Expr, rest: Vec<(BinaryOp, Expr)>) -> Expr {
    match rest.is_empty() {
        true => first,
        false => Expr::Chain(Box::new(first), rest),
    }
}

/// A word without one of the prefixes files put before it, if it has one.
fn strip_file_prefix(word: &str, prefixes: &[&str]) -> Option<String> {
    prefixes.iter().find_map(|prefix| {
        let head = word.get(..prefix.len())?;
        (head.eq_ignore_ascii_case(prefix) && word.len() > prefix.len())
            .then(|| word[prefix.len()..].to_owned())
    })
}

impl Parser {
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn skip_spaces(&mut self) {
        while self
            .peek()
            .is_some_and(|c| c == ' ' || c == '\n' || c == '\r' || c == '\t')
        {
            self.pos += 1;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip_spaces();
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn unexpected(&self) -> ParseError {
        match self.peek() {
            Some(c) => ParseError::Syntax(format!("第 {} 个字符“{c}”不应出现在这里", self.pos + 1)),
            None => ParseError::Syntax("公式不完整".into()),
        }
    }

    fn nest(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(too_deep());
        }
        Ok(())
    }

    fn expression(&mut self) -> Result<Expr, ParseError> {
        self.nest()?;
        let result = super::with_stack(|| self.comparison());
        self.depth -= 1;
        result
    }

    fn comparison(&mut self) -> Result<Expr, ParseError> {
        let first = self.concat()?;
        let mut rest = Vec::new();
        loop {
            self.skip_spaces();
            let op = match (self.peek(), self.peek_at(1)) {
                (Some('<'), Some('>')) => (BinaryOp::Ne, 2),
                (Some('<'), Some('=')) => (BinaryOp::Le, 2),
                (Some('>'), Some('=')) => (BinaryOp::Ge, 2),
                (Some('<'), _) => (BinaryOp::Lt, 1),
                (Some('>'), _) => (BinaryOp::Gt, 1),
                (Some('='), _) => (BinaryOp::Eq, 1),
                _ => return Ok(chain(first, rest)),
            };
            self.pos += op.1;
            let right = self.concat()?;
            rest.push((op.0, right));
        }
    }

    fn concat(&mut self) -> Result<Expr, ParseError> {
        let first = self.additive()?;
        let mut rest = Vec::new();
        while self.eat('&') {
            let right = self.additive()?;
            rest.push((BinaryOp::Concat, right));
        }
        Ok(chain(first, rest))
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let first = self.multiplicative()?;
        let mut rest = Vec::new();
        loop {
            let op = if self.eat('+') {
                BinaryOp::Add
            } else if self.eat('-') {
                BinaryOp::Sub
            } else {
                return Ok(chain(first, rest));
            };
            let right = self.multiplicative()?;
            rest.push((op, right));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, ParseError> {
        let first = self.power()?;
        let mut rest = Vec::new();
        loop {
            let op = if self.eat('*') {
                BinaryOp::Mul
            } else if self.eat('/') {
                BinaryOp::Div
            } else {
                return Ok(chain(first, rest));
            };
            let right = self.power()?;
            rest.push((op, right));
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let first = self.percent()?;
        let mut rest = Vec::new();
        while self.eat('^') {
            let right = self.percent()?;
            rest.push((BinaryOp::Pow, right));
        }
        Ok(chain(first, rest))
    }

    fn percent(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.unary()?;
        let mut run = 0;
        while self.eat('%') {
            expr = Expr::Percent(Box::new(expr));
            run = longer(run)?;
        }
        Ok(expr)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.skip_spaces();
        let op = match self.peek() {
            Some('-') => UnaryOp::Neg,
            Some('+') => UnaryOp::Plus,
            Some('@') => UnaryOp::At,
            _ => return self.reference(),
        };
        self.pos += 1;
        self.nest()?;
        let operand = self.unary();
        self.depth -= 1;
        Ok(Expr::Unary(op, Box::new(operand?)))
    }

    /// References put together with the operators that bind closest: a
    /// space, for the cells two of them share.
    fn reference(&mut self) -> Result<Expr, ParseError> {
        let first = self.range()?;
        let mut rest = Vec::new();
        loop {
            let before = self.pos;
            self.skip_spaces();
            let joined = self.pos > before
                && may_be_reference(&first)
                && self
                    .peek()
                    .is_some_and(|c| is_word_start(c) || c == '\'' || c == '(');
            if !joined {
                self.pos = before;
                return Ok(chain(first, rest));
            }
            let right = self.range()?;
            rest.push((BinaryOp::Intersect, right));
        }
    }

    /// A `:` between references that are not both plain cells.
    fn range(&mut self) -> Result<Expr, ParseError> {
        let first = self.postfix()?;
        let mut rest = Vec::new();
        while self.peek() == Some(':') && may_be_reference(&first) {
            self.pos += 1;
            let right = self.postfix()?;
            if !may_be_reference(&right) {
                return Err(self.unexpected());
            }
            rest.push((BinaryOp::Range, right));
        }
        Ok(chain(first, rest))
    }

    /// `#` after a reference, and parentheses after something that gives a
    /// function.
    fn postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.primary()?;
        let mut run = 0;
        loop {
            run = longer(run)?;
            match self.peek() {
                Some('#') if may_be_reference(&expr) => {
                    self.pos += 1;
                    expr = Expr::Spilled(Box::new(expr));
                }
                Some('(') if matches!(expr, Expr::Call(..) | Expr::Apply(..) | Expr::Paren(_)) => {
                    self.pos += 1;
                    let args = self.arguments(false)?;
                    expr = Expr::Apply(Box::new(expr), args);
                }
                _ => return Ok(expr),
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        self.skip_spaces();
        let Some(c) = self.peek() else {
            return Err(self.unexpected());
        };
        match c {
            '"' => self.string(),
            '#' => self.error_literal(),
            '(' => {
                self.pos += 1;
                let first = self.expression()?;
                let mut rest = Vec::new();
                // References in parentheses with commas between them are
                // one reference to all of them.
                while may_be_reference(&first) && self.eat(',') {
                    let next = self.expression()?;
                    if !may_be_reference(&next) {
                        return Err(self.unexpected());
                    }
                    rest.push((BinaryOp::Union, next));
                }
                if !self.eat(')') {
                    return Err(self.unexpected());
                }
                Ok(Expr::Paren(Box::new(chain(first, rest))))
            }
            '{' => self.array(),
            '[' => Err(ParseError::Unsupported("外部工作簿或表格引用")),
            '\'' => {
                let sheet = self.quoted_sheet()?;
                match sheet.split_once(':') {
                    Some((first, last)) => {
                        let (first, last) = (first.to_owned(), last.to_owned());
                        self.sheet_reference(first, Some(last))
                    }
                    None => self.sheet_reference(sheet, None),
                }
            }
            c if c.is_ascii_digit() || c == '.' => {
                if let Some((area, trim)) = self.area() {
                    return Ok(trim_ref(Reference::new(None, area), trim));
                }
                self.number()
            }
            c if is_word_start(c) => self.word(),
            _ => Err(self.unexpected()),
        }
    }

    /// An array constant: numbers, text, logical values and errors, with
    /// commas between columns and semicolons between rows.
    fn array(&mut self) -> Result<Expr, ParseError> {
        self.pos += 1;
        let mut rows: Vec<Vec<Value>> = vec![Vec::new()];
        loop {
            self.skip_spaces();
            let value = match self.peek() {
                Some('"') => match self.string()? {
                    Expr::Text(text) => Value::Text(text),
                    _ => return Err(self.unexpected()),
                },
                Some('#') => match self.error_literal()? {
                    Expr::Error(error) => Value::Error(error),
                    _ => return Err(self.unexpected()),
                },
                Some(sign) if sign == '-' || sign == '+' => {
                    self.pos += 1;
                    self.skip_spaces();
                    match self.number()? {
                        Expr::Number(n) if sign == '-' => Value::Number(-n),
                        Expr::Number(n) => Value::Number(n),
                        _ => return Err(self.unexpected()),
                    }
                }
                Some(c) if c.is_ascii_digit() || c == '.' => match self.number()? {
                    Expr::Number(n) => Value::Number(n),
                    _ => return Err(self.unexpected()),
                },
                Some(c) if c.is_ascii_alphabetic() => {
                    let start = self.pos;
                    while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                        self.pos += 1;
                    }
                    let word: String = self.chars[start..self.pos].iter().collect();
                    match word.to_ascii_uppercase().as_str() {
                        "TRUE" => Value::Bool(true),
                        "FALSE" => Value::Bool(false),
                        _ => {
                            self.pos = start;
                            return Err(self.unexpected());
                        }
                    }
                }
                _ => return Err(self.unexpected()),
            };
            let row = rows.last_mut().expect("there is always a row");
            row.push(value);
            if self.eat(',') {
                continue;
            }
            let width = rows[0].len();
            if rows.last().is_some_and(|row| row.len() != width) {
                return Err(ParseError::Syntax("数组常量的每一行要一样长".into()));
            }
            if self.eat(';') {
                rows.push(Vec::new());
                continue;
            }
            if self.eat('}') {
                return Ok(Expr::Array(rows));
            }
            return Err(self.unexpected());
        }
    }

    fn string(&mut self) -> Result<Expr, ParseError> {
        self.pos += 1;
        let mut text = String::new();
        loop {
            match self.peek() {
                None => return Err(ParseError::Syntax("文本缺少结尾的引号".into())),
                Some('"') if self.peek_at(1) == Some('"') => {
                    text.push('"');
                    self.pos += 2;
                }
                Some('"') => {
                    self.pos += 1;
                    return Ok(Expr::Text(text));
                }
                Some(c) => {
                    text.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn error_literal(&mut self) -> Result<Expr, ParseError> {
        let rest: String = self.chars[self.pos..].iter().take(13).collect();
        let upper = rest.to_ascii_uppercase();
        for error in CellError::ALL {
            if error != CellError::Circular && upper.starts_with(error.as_str()) {
                self.pos += error.as_str().chars().count();
                return Ok(Expr::Error(error));
            }
        }
        Err(self.unexpected())
    }

    fn number(&mut self) -> Result<Expr, ParseError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let power = self.pos;
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            } else {
                self.pos = save;
            }
        }
        let text = |from: usize, to: usize| self.chars[from..to].iter().collect::<String>();
        let read = |digits: String| (digits + &text(power, self.pos)).parse::<f64>();
        let number = read(text(start, power)).and_then(|n| {
            // Files write 98.1 as 98.099999999999994, which is still 98.1.
            let shortest = format!("{n:e}");
            let digits = shortest.split('e').next().unwrap_or_default();
            if digits.bytes().filter(u8::is_ascii_digit).count() > PRECISION {
                read(cut(&text(start, power)))
            } else {
                Ok(n)
            }
        });
        match number {
            Ok(n) if n.is_finite() => Ok(Expr::Number(n)),
            _ => {
                self.pos = start;
                Err(self.unexpected())
            }
        }
    }

    fn quoted_sheet(&mut self) -> Result<String, ParseError> {
        self.pos += 1;
        let mut name = String::new();
        loop {
            match self.peek() {
                None => return Err(ParseError::Syntax("工作表名称缺少结尾的引号".into())),
                Some('\'') if self.peek_at(1) == Some('\'') => {
                    name.push('\'');
                    self.pos += 2;
                }
                Some('\'') => {
                    self.pos += 1;
                    break;
                }
                Some(c) => {
                    name.push(c);
                    self.pos += 1;
                }
            }
        }
        if name.starts_with('[') {
            return Err(ParseError::Unsupported("外部工作簿引用"));
        }
        if self.peek() != Some('!') {
            return Err(self.unexpected());
        }
        self.pos += 1;
        Ok(name)
    }

    fn sheet_reference(&mut self, sheet: String, last: Option<String>) -> Result<Expr, ParseError> {
        if let Some((area, trim)) = self.area() {
            return Ok(trim_ref(
                Reference {
                    sheet: Some(sheet),
                    last,
                    area,
                },
                trim,
            ));
        }
        if self.peek() == Some('#')
            && let Ok(Expr::Error(CellError::Ref)) = self.error_literal()
        {
            return Ok(Expr::Error(CellError::Ref));
        }
        Err(self.unexpected())
    }

    fn word(&mut self) -> Result<Expr, ParseError> {
        if let Some((area, trim)) = self.area() {
            return Ok(trim_ref(Reference::new(None, area), trim));
        }
        let start = self.pos;
        while self.peek().is_some_and(is_word_char) {
            self.pos += 1;
        }
        let word: String = self.chars[start..self.pos].iter().collect();
        if self.peek() == Some('!') {
            self.pos += 1;
            return self.sheet_reference(word, None);
        }
        // `一月:三月!B2`, the same cells of several sheets.
        if self.peek() == Some(':') {
            let colon = self.pos;
            self.pos += 1;
            let from = self.pos;
            while self.peek().is_some_and(is_word_char) {
                self.pos += 1;
            }
            if self.pos > from && self.peek() == Some('!') {
                let last: String = self.chars[from..self.pos].iter().collect();
                self.pos += 1;
                return self.sheet_reference(word, Some(last));
            }
            self.pos = colon;
        }
        if self.peek() == Some('[') {
            return Err(ParseError::Unsupported("表格引用"));
        }
        let after = self.pos;
        self.skip_spaces();
        if self.peek() == Some('(') {
            self.pos += 1;
            return self.call(&word);
        }
        self.pos = after;
        let word = strip_file_prefix(&word, &["_xlpm.", "_xleta."]).unwrap_or(word);
        if let Some(name) = strip_file_prefix(&word, &["_xlop."]) {
            return Ok(Expr::Optional(name));
        }
        match word.to_ascii_uppercase().as_str() {
            "TRUE" => Ok(Expr::Bool(true)),
            "FALSE" => Ok(Expr::Bool(false)),
            _ if word.contains('$') => {
                self.pos = start;
                Err(self.unexpected())
            }
            _ => Ok(Expr::Name(word)),
        }
    }

    /// A call of `word`, past its opening parenthesis.
    ///
    /// Files name functions newer than Excel 2007 with a prefix, which
    /// Kernova drops for the functions it knows and keeps (as Excel writes
    /// it) for the others, so that they are written back as they were.
    fn call(&mut self, word: &str) -> Result<Expr, ParseError> {
        let word = strip_file_prefix(word, &["_xlpm."]).unwrap_or_else(|| word.to_owned());
        let upper = word.to_uppercase();
        let (prefix, bare) = ["_XLFN._XLWS.", "_XLFN.", "_XLWS."]
            .iter()
            .find_map(|prefix| upper.strip_prefix(prefix).map(|bare| (*prefix, bare)))
            .unwrap_or(("", upper.as_str()));
        let mut args = self.arguments(bare == "LAMBDA")?;
        // Files write `@` and `#` as functions.
        if !prefix.is_empty() && args.len() == 1 {
            if bare == "SINGLE" {
                return Ok(Expr::Unary(UnaryOp::At, Box::new(args.remove(0))));
            }
            if bare == "ANCHORARRAY" {
                return Ok(Expr::Spilled(Box::new(args.remove(0))));
            }
        }
        let name = if super::functions::is_known(bare) {
            bare.to_owned()
        } else if prefix.is_empty() {
            word
        } else {
            format!("{}{bare}", prefix.to_lowercase())
        };
        Ok(Expr::Call(name, args))
    }

    /// Arguments up to the closing parenthesis. LAMBDA's may be names in
    /// brackets.
    fn arguments(&mut self, lambda: bool) -> Result<Vec<Expr>, ParseError> {
        self.calls += 1;
        if self.calls > MAX_CALLS {
            return Err(too_deep());
        }
        let mut args = Vec::new();
        self.skip_spaces();
        if self.peek() == Some(')') {
            self.pos += 1;
            self.calls -= 1;
            return Ok(args);
        }
        loop {
            self.skip_spaces();
            if matches!(self.peek(), Some(',') | Some(')')) {
                args.push(Expr::Missing);
            } else if lambda && self.peek() == Some('[') {
                self.pos += 1;
                self.skip_spaces();
                let start = self.pos;
                while self.peek().is_some_and(is_word_char) {
                    self.pos += 1;
                }
                let name: String = self.chars[start..self.pos].iter().collect();
                if name.is_empty() || !self.eat(']') {
                    return Err(self.unexpected());
                }
                args.push(Expr::Optional(name));
            } else {
                args.push(self.expression()?);
            }
            if args.len() > 255 {
                return Err(ParseError::Syntax("函数的参数太多".into()));
            }
            if self.eat(',') {
                continue;
            }
            if self.eat(')') {
                break;
            }
            return Err(self.unexpected());
        }
        self.calls -= 1;
        Ok(args)
    }

    /// A cell, a range, whole columns or whole rows at the current place,
    /// or `None` (with the place unchanged) if there is none.
    fn area(&mut self) -> Option<(Area, u8)> {
        let start = self.pos;
        let area = self.area_inner();
        // A reference is not followed by more of a word, a call or a sheet
        // separator.
        let ok = area.is_some()
            && !self
                .peek()
                .is_some_and(|c| is_word_char(c) || c == '(' || c == '!' || c == '[');
        if ok {
            area
        } else {
            self.pos = start;
            None
        }
    }

    fn area_inner(&mut self) -> Option<(Area, u8)> {
        let start = self.pos;
        if let Some(a) = self.addr() {
            let after_first = self.pos;
            if let Some(trim) = self.range_operator() {
                if let Some(b) = self.addr() {
                    return Some((Area::Range(a, b), trim));
                }
            }
            self.pos = after_first;
            return Some((Area::Cell(a), 0));
        }
        self.pos = start;
        if let Some(a) = self.line(true)
            && let Some(trim) = self.range_operator()
        {
            if let Some(b) = self.line(true) {
                return Some((Area::Cols(a, b), trim));
            }
        }
        self.pos = start;
        if let Some(a) = self.line(false)
            && let Some(trim) = self.range_operator()
        {
            if let Some(b) = self.line(false) {
                return Some((Area::Rows(a, b), trim));
            }
        }
        self.pos = start;
        None
    }

    // A1.:A9, A1:.A9 and A1.:.A9 trim leading, trailing or both
    // empty edges. Keep the ordinary range a single expression.
    fn range_operator(&mut self) -> Option<u8> {
        let first = self.peek() == Some('.');
        if self.chars.get(self.pos + usize::from(first)) != Some(&':') {
            return None;
        }
        self.pos += 1 + usize::from(first);
        let last = self.peek() == Some('.');
        self.pos += usize::from(last);
        Some(u8::from(first) + u8::from(last) * 2)
    }
    fn addr(&mut self) -> Option<Addr> {
        let start = self.pos;
        let col_abs = self.peek() == Some('$');
        if col_abs {
            self.pos += 1;
        }
        let letters_start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let letters: String = self.chars[letters_start..self.pos].iter().collect();
        let row_abs = self.peek() == Some('$');
        if row_abs {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        let digits: String = self.chars[digits_start..self.pos].iter().collect();
        let col = parse_column(&letters);
        let row = digits
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=MAX_ROWS).contains(r));
        match (col, row) {
            (Some(col), Some(row)) if !digits.starts_with('0') => Some(Addr {
                row: row - 1,
                col,
                row_abs,
                col_abs,
            }),
            _ => {
                self.pos = start;
                None
            }
        }
    }

    fn line(&mut self, column: bool) -> Option<Line> {
        let start = self.pos;
        let abs = self.peek() == Some('$');
        if abs {
            self.pos += 1;
        }
        let body_start = self.pos;
        let index = if column {
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.pos += 1;
            }
            let letters: String = self.chars[body_start..self.pos].iter().collect();
            parse_column(&letters).filter(|c| *c < MAX_COLS)
        } else {
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
            let digits: String = self.chars[body_start..self.pos].iter().collect();
            digits
                .parse::<u32>()
                .ok()
                .filter(|r| (1..=MAX_ROWS).contains(r))
                .map(|r| r - 1)
        };
        match index {
            Some(index) => Some(Line { index, abs }),
            None => {
                self.pos = start;
                None
            }
        }
    }
}

fn trim_ref(reference: Reference, trim: u8) -> Expr {
    let expr = Expr::Ref(reference);
    if trim == 0 {
        expr
    } else {
        Expr::Call(
            "TRIMRANGE".into(),
            vec![expr, Expr::Number(trim.into()), Expr::Number(trim.into())],
        )
    }
}
#[cfg(test)]
#[test]
fn trim_operators_work_with_ranges_and_quoted_sheets() {
    for (input, explicit) in [
        ("A1.:A8", "TRIMRANGE(A1:A8,1,1)"),
        ("A:.A", "TRIMRANGE(A:A,2,2)"),
        (
            "SUM('abc def'!A1.:.B8)",
            "SUM(TRIMRANGE('abc def'!A1:B8,3,3))",
        ),
        ("1.:.4", "TRIMRANGE(1:4,3,3)"),
    ] {
        assert_eq!(parse(input).unwrap(), parse(explicit).unwrap());
    }
    assert!(parse("A1.:.").is_err());
    assert!(parse("SUM(1.5,0.25)").is_ok());
}
