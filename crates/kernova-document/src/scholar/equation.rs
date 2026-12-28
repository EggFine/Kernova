//! A bounded, editable subset of TeX and Office Math. No macro expansion,
//! file access or evaluation is performed.
use super::Content;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operator {
    Sum,
    Integral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delimiters {
    None,
    Round,
    Square,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Equation {
    Text(String),
    Row(Vec<Self>),
    Fraction(Box<Self>, Box<Self>),
    Root(Box<Self>),
    Scripts {
        base: Box<Self>,
        sub: Option<Box<Self>>,
        sup: Option<Box<Self>>,
    },
    Nary {
        op: Operator,
        lower: Box<Self>,
        upper: Box<Self>,
        body: Box<Self>,
    },
    Matrix(Delimiters, Vec<Vec<Self>>),
}

const TOO_LARGE: &str = "公式过长或嵌套过深。请拆成较短的公式。";
const EMPTY: &str = "公式的各部分都需要填写。";
const BAD_MATRIX: &str = "矩阵每一行的列数应相同，最多 16 行、16 列。";
const BAD_ARGUMENT: &str = "请用成对的花括号包住公式的各个部分。";
const BAD_SCRIPT: &str = "上下标需要底数，且不能重复。";
pub const DEPTH: usize = 16;
pub const SIDE: usize = 16;

impl Equation {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > 8192 {
            return Err(TOO_LARGE);
        }
        if text.chars().any(char::is_control) {
            return Err("请将公式写在一行内。");
        }
        let mut p = Parser { rest: text.trim() };
        let root = p.row(0)?;
        if !p.rest.is_empty() {
            return Err(BAD_ARGUMENT);
        }
        if !root.valid() {
            return Err(TOO_LARGE);
        }
        Ok(root)
    }

    /// Apply the same structural limits to input from outside the editor.
    pub fn valid(&self) -> bool {
        fn fits(e: &Equation, depth: usize, left: &mut usize, bytes: &mut usize) -> bool {
            if depth > DEPTH || *left == 0 {
                return false;
            }
            *left -= 1;
            let mut child = |e| fits(e, depth + 1, left, bytes);
            match e {
                Equation::Text(t) => {
                    if t.is_empty() || t.len() > *bytes || t.chars().any(char::is_control) {
                        return false;
                    }
                    *bytes -= t.len();
                    true
                }
                Equation::Row(terms) => !terms.is_empty() && terms.iter().all(child),
                Equation::Fraction(a, b) => child(a) && child(b),
                Equation::Root(r) => child(r),
                Equation::Scripts { base, sub, sup } => {
                    (sub.is_some() || sup.is_some())
                        && child(base)
                        && sub.as_deref().is_none_or(&mut child)
                        && sup.as_deref().is_none_or(child)
                }
                Equation::Nary {
                    lower, upper, body, ..
                } => child(lower) && child(upper) && child(body),
                Equation::Matrix(_, rows) => {
                    (1..=SIDE).contains(&rows.len())
                        && (1..=SIDE).contains(&rows[0].len())
                        && rows.iter().all(|r| r.len() == rows[0].len())
                        && rows.iter().flatten().all(child)
                }
            }
        }
        fits(self, 0, &mut 1024, &mut 8192)
    }

    /// Keep the representation of the three original formula commands so
    /// existing KND files and newly imported simple equations compare equal.
    pub fn content(self) -> Content {
        use Equation::*;
        match &self {
            Fraction(a, b) => {
                if let (Text(top), Text(bottom)) = (&**a, &**b) {
                    return Content::Fraction {
                        top: top.clone(),
                        bottom: bottom.clone(),
                    };
                }
            }
            Root(a) => {
                if let Text(t) = &**a {
                    return Content::Radical(t.clone());
                }
            }
            Scripts {
                base,
                sub: None,
                sup: Some(s),
            } => {
                if let (Text(base), Text(exponent)) = (&**base, &**s) {
                    return Content::Power {
                        base: base.clone(),
                        exponent: exponent.clone(),
                    };
                }
            }
            _ => {}
        }
        Content::Equation(Box::new(self))
    }

    pub fn row(mut terms: Vec<Self>) -> Option<Self> {
        match terms.len() {
            0 => None,
            1 => terms.pop(),
            _ => Some(Self::Row(terms)),
        }
    }

    /// Reversible text for the equation editor and text-only formats.
    pub fn tex(&self) -> String {
        use Equation::*;
        match self {
            Text(t) => {
                let mut s = String::new();
                for c in t.chars() {
                    if matches!(c, '\\' | '{' | '}' | '_' | '^' | '&') {
                        s.push('\\')
                    }
                    s.push(c);
                }
                s
            }
            Row(row) => row.iter().map(Self::tex).collect(),
            Fraction(a, b) => format!("\\frac{{{}}}{{{}}}", a.tex(), b.tex()),
            Root(r) => format!("\\sqrt{{{}}}", r.tex()),
            Scripts { base, sub, sup } => {
                let mut s = format!("{{{}}}", base.tex());
                if let Some(sub) = sub {
                    s.push_str(&format!("_{{{}}}", sub.tex()))
                }
                if let Some(sup) = sup {
                    s.push_str(&format!("^{{{}}}", sup.tex()))
                }
                s
            }
            Nary {
                op,
                lower,
                upper,
                body,
            } => {
                let symbol = if *op == Operator::Integral {
                    "int"
                } else {
                    "sum"
                };
                format!(
                    "\\{symbol}_{{{}}}^{{{}}}{{{}}}",
                    lower.tex(),
                    upper.tex(),
                    body.tex()
                )
            }
            Matrix(delims, rows) => {
                let name = match delims {
                    Delimiters::None => "matrix",
                    Delimiters::Round => "pmatrix",
                    Delimiters::Square => "bmatrix",
                };
                let values = rows
                    .iter()
                    .map(|row| row.iter().map(Self::tex).collect::<Vec<_>>().join("&"))
                    .collect::<Vec<_>>()
                    .join("\\\\");
                format!("\\begin{{{name}}}{values}\\end{{{name}}}")
            }
        }
    }
}

impl Content {
    pub fn equation(&self) -> Option<Equation> {
        use Equation::*;
        let text = |t: &String| Box::new(Text(t.clone()));
        Some(match self {
            Self::Equation(e) if e.valid() => (**e).clone(),
            Self::Fraction { top, bottom } => Fraction(text(top), text(bottom)),
            Self::Radical(t) => Root(text(t)),
            Self::Power { base, exponent } => Scripts {
                base: text(base),
                sub: None,
                sup: Some(text(exponent)),
            },
            _ => return None,
        })
    }
}

struct Parser<'a> {
    rest: &'a str,
}
type Parsed = Result<Equation, &'static str>;
impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(next) = self.rest.strip_prefix(token) {
            self.rest = next;
            true
        } else {
            false
        }
    }

    fn group(&mut self, depth: usize) -> Parsed {
        if !self.take("{") {
            return Err(BAD_ARGUMENT);
        }
        let value = self.row(depth + 1)?;
        if !self.take("}") {
            return Err(BAD_ARGUMENT);
        }
        Ok(value)
    }

    fn argument(&mut self, depth: usize) -> Parsed {
        if self.rest.starts_with('{') {
            return self.group(depth);
        }
        let Some(ch) = self.rest.chars().next() else {
            return Err(EMPTY);
        };
        if matches!(ch, '}' | '_' | '^' | '&' | '\\' | ' ') {
            return Err(BAD_ARGUMENT);
        }
        self.rest = &self.rest[ch.len_utf8()..];
        Ok(Equation::Text(ch.to_string()))
    }

    fn row(&mut self, depth: usize) -> Parsed {
        if depth > DEPTH {
            return Err(TOO_LARGE);
        }
        let mut terms = Vec::new();
        while !self.rest.is_empty()
            && !self.rest.starts_with(['}', '&'])
            && !self.rest.starts_with("\\\\")
            && !self.rest.starts_with("\\end{")
        {
            let mut value = if self.take("\\frac") {
                Equation::Fraction(self.group(depth)?.into(), self.group(depth)?.into())
            } else if self.take("\\sqrt") {
                Equation::Root(self.group(depth)?.into())
            } else if self.take("\\begin{") {
                self.matrix(depth)?
            } else if self.rest.starts_with("\\sum") || self.rest.starts_with("\\int") {
                let op = if self.take("\\sum") {
                    Operator::Sum
                } else {
                    self.take("\\int");
                    Operator::Integral
                };
                if !self.take("_") {
                    return Err("请依次输入下限、上限和表达式。");
                }
                let lower = self.argument(depth)?;
                if !self.take("^") {
                    return Err("请补充上限。");
                }
                Equation::Nary {
                    op,
                    lower: lower.into(),
                    upper: self.argument(depth)?.into(),
                    body: self.group(depth)?.into(),
                }
            } else if self.rest.starts_with('{') {
                self.group(depth)?
            } else {
                let escaped = self.take("\\");
                let ch = self.rest.chars().next().ok_or(BAD_ARGUMENT)?;
                if escaped && !matches!(ch, '\\' | '{' | '}' | '_' | '^' | '&') {
                    return Err("不支持此命令。希腊字母等符号可以直接输入。");
                }
                if !escaped && matches!(ch, '_' | '^') {
                    return Err(BAD_SCRIPT);
                }
                self.rest = &self.rest[ch.len_utf8()..];
                Equation::Text(ch.to_string())
            };
            if self.rest.starts_with(['_', '^']) {
                let (mut sub, mut sup) = (None, None);
                while self.rest.starts_with(['_', '^']) {
                    let target = if self.take("_") {
                        &mut sub
                    } else {
                        self.take("^");
                        &mut sup
                    };
                    if target.is_some() {
                        return Err(BAD_SCRIPT);
                    }
                    *target = Some(self.argument(depth)?.into());
                }
                value = Equation::Scripts {
                    base: value.into(),
                    sub,
                    sup,
                };
            }
            if let (Some(Equation::Text(last)), Equation::Text(next)) = (terms.last_mut(), &value) {
                last.push_str(next);
            } else {
                terms.push(value);
            }
        }
        if let [Equation::Text(t)] = terms.as_slice()
            && t.trim().is_empty()
        {
            return Err(EMPTY);
        }
        Equation::row(terms).ok_or(EMPTY)
    }

    fn matrix(&mut self, depth: usize) -> Parsed {
        let (delims, end) = if self.take("matrix}") {
            (Delimiters::None, "\\end{matrix}")
        } else if self.take("bmatrix}") {
            (Delimiters::Square, "\\end{bmatrix}")
        } else if self.take("pmatrix}") {
            (Delimiters::Round, "\\end{pmatrix}")
        } else {
            return Err("支持 matrix、bmatrix 和 pmatrix 三种矩阵。");
        };
        let mut rows: Vec<Vec<Equation>> = vec![];
        loop {
            let mut row = vec![];
            loop {
                row.push(self.row(depth + 1)?);
                if row.len() > SIDE {
                    return Err(BAD_MATRIX);
                }
                if !self.take("&") {
                    break;
                }
            }
            if rows.len() >= SIDE || rows.first().is_some_and(|r| r.len() != row.len()) {
                return Err(BAD_MATRIX);
            }
            rows.push(row);
            if self.take(end) {
                break;
            }
            if !self.take("\\\\") {
                return Err("请检查矩阵的结束标记。");
            }
        }
        Ok(Equation::Matrix(delims, rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_tex_is_reversible() {
        for source in [
            r"\frac{\sqrt{a^2+b^2}}{x_1}",
            r"\begin{bmatrix}a&b\\c&d\end{bmatrix}",
            r"\sum_{i=1}^{n}{x_i^2}+\int_0^1{\frac{dx}{y}}",
            r"{sin(x)}_{α}",
            r"\{x\}\&y\^",
        ] {
            let e = Equation::parse(source).unwrap();
            assert_eq!(Equation::parse(&e.tex()).unwrap(), e);
            let content = e.clone().content();
            assert_eq!(content.equation().unwrap(), e);
        }
    }

    #[test]
    fn malformed_or_oversized_input_is_refused() {
        for text in [
            "",
            r"\frac{a}",
            r"\foo{x}",
            r"\sqrt{}",
            r"a^b^c",
            r"\begin{matrix}x&y\\z\end{matrix}",
            r"X}",
            "a\nb",
        ] {
            assert!(Equation::parse(text).is_err(), "{text}");
        }
        assert!(Equation::parse(&"{".repeat(5000)).is_err());
        assert!(Equation::parse(&"x".repeat(8193)).is_err());
    }
}
