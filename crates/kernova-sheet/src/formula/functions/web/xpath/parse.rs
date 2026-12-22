//! Reading XPath expressions.

use super::super::xml::{Document, space_of};
use std::rc::Rc;

/// An expression, or `None` if it is not one XPath allows.
pub(super) fn parse(document: &Document, path: &str) -> Option<Expr> {
    let mut parser = Parser {
        chars: path.chars().collect(),
        at: 0,
        depth: 0,
        document,
    };
    let expr = parser.expr()?;
    parser.space();
    (parser.at == parser.chars.len()).then_some(expr)
}

/// Expressions nested deeper than this are refused.
const DEEPEST: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Axis {
    Ancestor,
    AncestorOrSelf,
    Attribute,
    Child,
    Descendant,
    DescendantOrSelf,
    Following,
    FollowingSibling,
    Parent,
    Preceding,
    PrecedingSibling,
    Own,
}

#[derive(Clone, Debug)]
pub(super) enum Test {
    /// `node()`.
    Node,
    Text,
    Comment,
    Instruction(Option<String>),
    /// `*`, or `prefix:*` with the namespace it stands for.
    Any(Option<Rc<str>>),
    Named(Rc<str>, String),
}

#[derive(Clone, Debug)]
pub(super) struct Step {
    pub axis: Axis,
    pub test: Test,
    pub predicates: Vec<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Op {
    Or,
    And,
    Equal,
    Not,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Union,
}

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Text(String),
    Number(f64),
    Two(Op, Box<Expr>, Box<Expr>),
    Negative(Box<Expr>),
    Call(&'static str, Vec<Expr>),
    Path {
        /// From the document rather than the node at hand.
        absolute: bool,
        steps: Vec<Step>,
    },
    /// What an expression finds, taken further.
    From {
        base: Box<Expr>,
        predicates: Vec<Expr>,
        steps: Vec<Step>,
    },
}

/// The functions, with the fewest and the most arguments they take.
const FUNCTIONS: &[(&str, usize, usize)] = &[
    ("boolean", 1, 1),
    ("ceiling", 1, 1),
    ("concat", 2, usize::MAX),
    ("contains", 2, 2),
    ("count", 1, 1),
    ("false", 0, 0),
    ("floor", 1, 1),
    ("lang", 1, 1),
    ("last", 0, 0),
    ("local-name", 0, 1),
    ("name", 0, 1),
    ("namespace-uri", 0, 1),
    ("normalize-space", 0, 1),
    ("not", 1, 1),
    ("number", 0, 1),
    ("position", 0, 0),
    ("round", 1, 1),
    ("starts-with", 2, 2),
    ("string", 0, 1),
    ("string-length", 0, 1),
    ("substring", 2, 3),
    ("substring-after", 2, 2),
    ("substring-before", 2, 2),
    ("sum", 1, 1),
    ("translate", 3, 3),
    ("true", 0, 0),
];

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    depth: usize,
    document: &'a Document,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || matches!(c, '-' | '.')
}

impl Parser<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn space(&mut self) {
        while self.peek(0).is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// Goes past `sign` if it comes next.
    fn eat(&mut self, sign: &str) -> bool {
        self.space();
        let next = self.chars[self.at..].iter().take(sign.chars().count());
        if next.copied().eq(sign.chars()) {
            self.at += sign.chars().count();
            true
        } else {
            false
        }
    }

    /// Goes past a word such as `and` that stands on its own.
    fn eat_word(&mut self, word: &str) -> bool {
        let before = self.at;
        if self.eat(word) && !self.peek(0).is_some_and(is_name_char) {
            return true;
        }
        self.at = before;
        false
    }

    fn name(&mut self) -> Option<String> {
        self.space();
        let start = self.at;
        if !self.peek(0).is_some_and(is_name_start) {
            return None;
        }
        while self.peek(0).is_some_and(is_name_char) {
            self.at += 1;
        }
        Some(self.chars[start..self.at].iter().collect())
    }

    fn expr(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let expr = self.level(0);
        self.depth -= 1;
        expr
    }

    /// An expression of operators that bind at least as close as `level`.
    fn level(&mut self, level: usize) -> Option<Expr> {
        const WORDS: [&[(&str, Op)]; 2] = [&[("or", Op::Or)], &[("and", Op::And)]];
        const SIGNS: [&[(&str, Op)]; 3] = [
            &[("!=", Op::Not), ("=", Op::Equal)],
            &[
                ("<=", Op::LessOrEqual),
                (">=", Op::GreaterOrEqual),
                ("<", Op::Less),
                (">", Op::Greater),
            ],
            &[("+", Op::Add), ("-", Op::Subtract)],
        ];
        if level == 6 {
            return self.unary();
        }
        let mut left = self.level(level + 1)?;
        loop {
            let op = match level {
                0 | 1 => WORDS[level]
                    .iter()
                    .find(|(word, _)| self.eat_word(word))
                    .map(|(_, op)| *op),
                5 => {
                    if self.eat("*") {
                        Some(Op::Multiply)
                    } else if self.eat_word("div") {
                        Some(Op::Divide)
                    } else if self.eat_word("mod") {
                        Some(Op::Modulo)
                    } else {
                        None
                    }
                }
                _ => SIGNS[level - 2]
                    .iter()
                    .find(|(sign, _)| self.eat(sign))
                    .map(|(_, op)| *op),
            };
            let Some(op) = op else {
                return Some(left);
            };
            let right = self.level(level + 1)?;
            left = Expr::Two(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Option<Expr> {
        let mut minuses = 0;
        while self.eat("-") {
            minuses += 1;
        }
        let mut left = self.path()?;
        while self.eat("|") {
            let right = self.path()?;
            left = Expr::Two(Op::Union, Box::new(left), Box::new(right));
        }
        Some(match minuses {
            0 => left,
            n if n % 2 == 1 => Expr::Negative(Box::new(left)),
            _ => Expr::Negative(Box::new(Expr::Negative(Box::new(left)))),
        })
    }

    fn path(&mut self) -> Option<Expr> {
        self.space();
        if let Some(base) = self.primary() {
            let base = base?;
            let predicates = self.predicates()?;
            let steps = self.more_steps()?;
            return Some(if predicates.is_empty() && steps.is_empty() {
                base
            } else {
                Expr::From {
                    base: Box::new(base),
                    predicates,
                    steps,
                }
            });
        }
        if self.peek(0) == Some('/') {
            let steps = if self.peek(1) == Some('/') {
                self.more_steps()?
            } else {
                self.at += 1;
                self.space();
                let on = |c: char| is_name_start(c) || matches!(c, '*' | '@' | '.');
                if !self.peek(0).is_some_and(on) {
                    // The document itself.
                    return Some(Expr::Path {
                        absolute: true,
                        steps: Vec::new(),
                    });
                }
                self.steps()?
            };
            return Some(Expr::Path {
                absolute: true,
                steps,
            });
        }
        Some(Expr::Path {
            absolute: false,
            steps: self.steps()?,
        })
    }

    /// Something that is not a path: text, a number, parentheses or a
    /// function. The outer `None` says that a path is to be read instead.
    fn primary(&mut self) -> Option<Option<Expr>> {
        let c = self.peek(0)?;
        if self.eat("(") {
            let inner = self.expr();
            return Some(inner.filter(|_| self.eat(")")));
        }
        if c == '"' || c == '\'' {
            self.at += 1;
            let start = self.at;
            while self.peek(0).is_some_and(|next| next != c) {
                self.at += 1;
            }
            let text = self.chars[start..self.at].iter().collect();
            return Some(self.eat(&c.to_string()).then_some(Expr::Text(text)));
        }
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if digit(Some(c)) || c == '.' && digit(self.peek(1)) {
            let start = self.at;
            while digit(self.peek(0)) {
                self.at += 1;
            }
            if self.peek(0) == Some('.') {
                self.at += 1;
                while digit(self.peek(0)) {
                    self.at += 1;
                }
            }
            let text: String = self.chars[start..self.at].iter().collect();
            return Some(text.parse().ok().map(Expr::Number));
        }
        let before = self.at;
        let name = self.name()?;
        self.space();
        let types = ["node", "text", "comment", "processing-instruction"];
        if self.peek(0) != Some('(') || types.contains(&name.as_str()) {
            self.at = before;
            return None;
        }
        Some(self.call(&name))
    }

    fn call(&mut self, name: &str) -> Option<Expr> {
        let (name, least, most) = *FUNCTIONS.iter().find(|(known, ..)| *known == name)?;
        self.eat("(");
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                args.push(self.expr()?);
                if self.eat(")") {
                    break;
                }
                if !self.eat(",") {
                    return None;
                }
            }
        }
        (least..=most)
            .contains(&args.len())
            .then_some(Expr::Call(name, args))
    }

    fn predicates(&mut self) -> Option<Vec<Expr>> {
        let mut predicates = Vec::new();
        while self.eat("[") {
            predicates.push(self.expr()?);
            if !self.eat("]") {
                return None;
            }
        }
        Some(predicates)
    }

    /// Steps after a `/` or `//`, as many as there are.
    fn more_steps(&mut self) -> Option<Vec<Step>> {
        let mut steps = Vec::new();
        loop {
            if self.eat("//") {
                steps.push(Step {
                    axis: Axis::DescendantOrSelf,
                    test: Test::Node,
                    predicates: Vec::new(),
                });
            } else if !self.eat("/") {
                return Some(steps);
            }
            steps.push(self.step()?);
        }
    }

    fn steps(&mut self) -> Option<Vec<Step>> {
        let mut steps = vec![self.step()?];
        steps.extend(self.more_steps()?);
        Some(steps)
    }

    fn step(&mut self) -> Option<Step> {
        let short = if self.eat("..") {
            Some(Axis::Parent)
        } else if self.eat(".") {
            Some(Axis::Own)
        } else {
            None
        };
        if let Some(axis) = short {
            return Some(Step {
                axis,
                test: Test::Node,
                predicates: Vec::new(),
            });
        }
        let axis = if self.eat("@") {
            Axis::Attribute
        } else {
            self.axis()?
        };
        let test = self.test()?;
        Some(Step {
            axis,
            test,
            predicates: self.predicates()?,
        })
    }

    fn axis(&mut self) -> Option<Axis> {
        let before = self.at;
        let Some(name) = self.name() else {
            return Some(Axis::Child);
        };
        if !self.eat("::") {
            self.at = before;
            return Some(Axis::Child);
        }
        Some(match name.as_str() {
            "ancestor" => Axis::Ancestor,
            "ancestor-or-self" => Axis::AncestorOrSelf,
            "attribute" => Axis::Attribute,
            "child" => Axis::Child,
            "descendant" => Axis::Descendant,
            "descendant-or-self" => Axis::DescendantOrSelf,
            "following" => Axis::Following,
            "following-sibling" => Axis::FollowingSibling,
            "parent" => Axis::Parent,
            "preceding" => Axis::Preceding,
            "preceding-sibling" => Axis::PrecedingSibling,
            "self" => Axis::Own,
            _ => return None,
        })
    }

    fn test(&mut self) -> Option<Test> {
        if self.eat("*") {
            return Some(Test::Any(None));
        }
        let name = self.name()?;
        if self.peek(0) == Some(':') && self.peek(1) != Some(':') {
            self.at += 1;
            let space = space_of(&self.document.prefixes, &name)?;
            if self.eat("*") {
                return Some(Test::Any(Some(space)));
            }
            return Some(Test::Named(space, self.name()?));
        }
        if self.eat("(") {
            let target = match self.primary() {
                Some(Some(Expr::Text(target))) if name == "processing-instruction" => Some(target),
                None => None,
                _ => return None,
            };
            if !self.eat(")") {
                return None;
            }
            return Some(match name.as_str() {
                "node" => Test::Node,
                "text" => Test::Text,
                "comment" => Test::Comment,
                "processing-instruction" => Test::Instruction(target),
                _ => return None,
            });
        }
        Some(Test::Named("".into(), name))
    }
}
