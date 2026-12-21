//! Reading formula text into a tree.

use super::ast::{Addr, Area, BinaryOp, Expr, Line, Reference, UnaryOp};
use crate::CellError;
use crate::cell::{MAX_COLS, MAX_ROWS, parse_column};

/// Why formula text could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("公式有误：{0}")]
    Syntax(String),
    /// Valid Excel that Kernova cannot read yet, such as array constants
    /// or table references.
    #[error("Kernova 暂不支持公式中的{0}")]
    Unsupported(&'static str),
}

/// Formulas longer than Excel allows are refused.
const MAX_FORMULA_CHARS: usize = 8192;
/// Nesting deeper than this is refused, which keeps parsing and
/// evaluation well within the stack.
const MAX_NESTING: usize = 64;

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
    Ok(expr)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '.' | '$' | '\\')
        || (!c.is_ascii() && !c.is_whitespace())
}

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '_' | '\\' | '$') || (!c.is_ascii() && !c.is_whitespace())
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
            return Err(ParseError::Syntax("公式嵌套太深".into()));
        }
        Ok(())
    }

    fn expression(&mut self) -> Result<Expr, ParseError> {
        self.nest()?;
        let result = self.comparison();
        self.depth -= 1;
        result
    }

    fn comparison(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.concat()?;
        loop {
            self.skip_spaces();
            let op = match (self.peek(), self.peek_at(1)) {
                (Some('<'), Some('>')) => (BinaryOp::Ne, 2),
                (Some('<'), Some('=')) => (BinaryOp::Le, 2),
                (Some('>'), Some('=')) => (BinaryOp::Ge, 2),
                (Some('<'), _) => (BinaryOp::Lt, 1),
                (Some('>'), _) => (BinaryOp::Gt, 1),
                (Some('='), _) => (BinaryOp::Eq, 1),
                _ => return Ok(left),
            };
            self.pos += op.1;
            let right = self.concat()?;
            left = Expr::Binary(op.0, Box::new(left), Box::new(right));
        }
    }

    fn concat(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.additive()?;
        while self.eat('&') {
            let right = self.additive()?;
            left = Expr::Binary(BinaryOp::Concat, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.multiplicative()?;
        loop {
            let op = if self.eat('+') {
                BinaryOp::Add
            } else if self.eat('-') {
                BinaryOp::Sub
            } else {
                return Ok(left);
            };
            let right = self.multiplicative()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.power()?;
        loop {
            let op = if self.eat('*') {
                BinaryOp::Mul
            } else if self.eat('/') {
                BinaryOp::Div
            } else {
                return Ok(left);
            };
            let right = self.power()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.percent()?;
        while self.eat('^') {
            let right = self.percent()?;
            left = Expr::Binary(BinaryOp::Pow, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn percent(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.unary()?;
        while self.eat('%') {
            expr = Expr::Percent(Box::new(expr));
        }
        Ok(expr)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.skip_spaces();
        let op = match self.peek() {
            Some('-') => UnaryOp::Neg,
            Some('+') => UnaryOp::Plus,
            _ => return self.primary(),
        };
        self.pos += 1;
        self.nest()?;
        let operand = self.unary();
        self.depth -= 1;
        Ok(Expr::Unary(op, Box::new(operand?)))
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
                let inner = self.expression()?;
                if !self.eat(')') {
                    return Err(self.unexpected());
                }
                Ok(Expr::Paren(Box::new(inner)))
            }
            '{' => Err(ParseError::Unsupported("数组常量")),
            '[' => Err(ParseError::Unsupported("外部工作簿或表格引用")),
            '\'' => {
                let sheet = self.quoted_sheet()?;
                self.sheet_reference(sheet)
            }
            c if c.is_ascii_digit() || c == '.' => {
                if let Some(area) = self.area() {
                    return Ok(Expr::Ref(Reference { sheet: None, area }));
                }
                self.number()
            }
            c if is_word_start(c) => self.word(),
            _ => Err(self.unexpected()),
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
        let rest: String = self.chars[self.pos..].iter().take(8).collect();
        let upper = rest.to_ascii_uppercase();
        for error in [
            CellError::Div0,
            CellError::Na,
            CellError::Name,
            CellError::Null,
            CellError::Num,
            CellError::Ref,
            CellError::Value,
        ] {
            if upper.starts_with(error.as_str()) {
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
        let text: String = self.chars[start..self.pos].iter().collect();
        match text.parse::<f64>() {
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

    fn sheet_reference(&mut self, sheet: String) -> Result<Expr, ParseError> {
        if let Some(area) = self.area() {
            return Ok(Expr::Ref(Reference {
                sheet: Some(sheet),
                area,
            }));
        }
        if self.peek() == Some('#')
            && let Ok(Expr::Error(CellError::Ref)) = self.error_literal()
        {
            return Ok(Expr::Error(CellError::Ref));
        }
        Err(self.unexpected())
    }

    fn word(&mut self) -> Result<Expr, ParseError> {
        if let Some(area) = self.area() {
            return Ok(Expr::Ref(Reference { sheet: None, area }));
        }
        let start = self.pos;
        while self.peek().is_some_and(is_word_char) {
            self.pos += 1;
        }
        let word: String = self.chars[start..self.pos].iter().collect();
        if self.peek() == Some('!') {
            self.pos += 1;
            return self.sheet_reference(word);
        }
        if self.peek() == Some('[') {
            return Err(ParseError::Unsupported("表格引用"));
        }
        self.skip_spaces();
        if self.peek() == Some('(') {
            self.pos += 1;
            // Files name functions newer than Excel 2007 with a prefix,
            // which Kernova drops for the functions it knows and keeps
            // (as Excel writes it) for the others, so that they are
            // written back as they were.
            let upper = word.to_uppercase();
            let (prefix, bare) = ["_XLFN._XLWS.", "_XLFN.", "_XLWS."]
                .iter()
                .find_map(|prefix| upper.strip_prefix(prefix).map(|bare| (*prefix, bare)))
                .unwrap_or(("", upper.as_str()));
            let name = if prefix.is_empty() || super::functions::is_known(bare) {
                bare.to_owned()
            } else {
                format!("{}{bare}", prefix.to_lowercase())
            };
            return self.call(name);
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

    fn call(&mut self, name: String) -> Result<Expr, ParseError> {
        self.nest()?;
        let mut args = Vec::new();
        self.skip_spaces();
        if self.peek() == Some(')') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Expr::Call(name, args));
        }
        loop {
            self.skip_spaces();
            if matches!(self.peek(), Some(',') | Some(')')) {
                args.push(Expr::Missing);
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
        self.depth -= 1;
        Ok(Expr::Call(name, args))
    }

    /// A cell, a range, whole columns or whole rows at the current place,
    /// or `None` (with the place unchanged) if there is none.
    fn area(&mut self) -> Option<Area> {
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

    fn area_inner(&mut self) -> Option<Area> {
        let start = self.pos;
        if let Some(a) = self.addr() {
            let after_first = self.pos;
            if self.peek() == Some(':') {
                self.pos += 1;
                if let Some(b) = self.addr() {
                    return Some(Area::Range(a, b));
                }
            }
            self.pos = after_first;
            return Some(Area::Cell(a));
        }
        self.pos = start;
        if let Some(a) = self.line(true)
            && self.peek() == Some(':')
        {
            self.pos += 1;
            if let Some(b) = self.line(true) {
                return Some(Area::Cols(a, b));
            }
        }
        self.pos = start;
        if let Some(a) = self.line(false)
            && self.peek() == Some(':')
        {
            self.pos += 1;
            if let Some(b) = self.line(false) {
                return Some(Area::Rows(a, b));
            }
        }
        self.pos = start;
        None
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
