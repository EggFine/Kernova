//! The arithmetic of shape geometries: values worked out from a shape's
//! size and its adjustments.
//!
//! The same [`Expr`] is read from two notations: the infix one Kernova's
//! preset shapes are written in (`w * pin(0, adj, 50000) / 1e5`), and the
//! prefix formulas of DrawingML's guides (`*/ w a 100000`), which custom
//! shapes in files have.
//!
//! Angles are in degrees here, clockwise; DrawingML's are in 1/60000 of a
//! degree, and its formulas are turned into degrees as they are read.
//! Dividing by zero gives zero, and so does the root of a negative number,
//! so no shape, however flat, is drawn with numbers that are not finite.

/// A value of a geometry, by its place in the list of values worked out.
pub(crate) type Slot = u16;

/// The values every geometry starts with.
pub(crate) const BUILT_IN: usize = 2;
pub(crate) const WIDTH: Slot = 0;
pub(crate) const HEIGHT: Slot = 1;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Value(Slot),
    One(One, Box<Expr>),
    Two(Two, Box<[Expr; 2]>),
    /// The second when the first is above zero, or else the third.
    If(Box<[Expr; 3]>),
    /// Where a line from the first point through the second crosses an
    /// ellipse around the origin, nearest the second point: x or y.
    Cross(bool, Box<[Expr; 6]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum One {
    Negate,
    Abs,
    Sqrt,
    Sin,
    Cos,
    Tan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Two {
    Add,
    Subtract,
    Multiply,
    Divide,
    Min,
    Max,
    /// The angle of the point (second, first), as atan2(y, x).
    Atan2,
    /// The length of (first, second).
    Hypot,
    /// The remainder, of the divisor's sign.
    Mod,
}

impl Expr {
    pub(crate) fn evaluate(&self, values: &[f64]) -> f64 {
        let value = match self {
            Expr::Number(number) => *number,
            Expr::Value(slot) => values.get(usize::from(*slot)).copied().unwrap_or(0.0),
            Expr::One(op, a) => {
                let a = a.evaluate(values);
                match op {
                    One::Negate => -a,
                    One::Abs => a.abs(),
                    One::Sqrt => a.max(0.0).sqrt(),
                    One::Sin => a.to_radians().sin(),
                    One::Cos => a.to_radians().cos(),
                    One::Tan => a.to_radians().tan(),
                }
            }
            Expr::Two(op, sides) => {
                let a = sides[0].evaluate(values);
                let b = sides[1].evaluate(values);
                match op {
                    Two::Add => a + b,
                    Two::Subtract => a - b,
                    Two::Multiply => a * b,
                    Two::Divide => {
                        if b == 0.0 {
                            0.0
                        } else {
                            a / b
                        }
                    }
                    Two::Min => a.min(b),
                    Two::Max => a.max(b),
                    Two::Atan2 => a.atan2(b).to_degrees(),
                    Two::Hypot => a.hypot(b),
                    Two::Mod => {
                        if b == 0.0 {
                            0.0
                        } else {
                            a.rem_euclid(b)
                        }
                    }
                }
            }
            Expr::If(parts) => {
                if parts[0].evaluate(values) > 0.0 {
                    parts[1].evaluate(values)
                } else {
                    parts[2].evaluate(values)
                }
            }
            Expr::Cross(y, parts) => {
                let [x1, y1, x2, y2, rx, ry] =
                    [0, 1, 2, 3, 4, 5].map(|i| parts[i].evaluate(values));
                let (cross_x, cross_y) = cross(x1, y1, x2, y2, rx, ry);
                if *y { cross_y } else { cross_x }
            }
        };
        if value.is_finite() { value } else { 0.0 }
    }

    fn two(op: Two, a: Expr, b: Expr) -> Expr {
        Expr::Two(op, Box::new([a, b]))
    }

    fn one(op: One, a: Expr) -> Expr {
        Expr::One(op, Box::new(a))
    }

    fn pin(low: Expr, value: Expr, high: Expr) -> Expr {
        Expr::two(Two::Max, low, Expr::two(Two::Min, value, high))
    }
}

/// Where the line from (x1, y1) through (x2, y2) crosses the ellipse with
/// radii `rx` and `ry` around the origin, on the side of (x2, y2); its
/// nearest point to the ellipse when they do not meet.
fn cross(x1: f64, y1: f64, x2: f64, y2: f64, rx: f64, ry: f64) -> (f64, f64) {
    if rx <= 0.0 || ry <= 0.0 {
        return (0.0, 0.0);
    }
    // In units of the radii, where the ellipse is a circle of radius 1.
    let (ax, ay) = (x1 / rx, y1 / ry);
    let (bx, by) = (x2 / rx, y2 / ry);
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return (x2, y2);
    }
    let middle = -(ax * dx + ay * dy) / length;
    let over = 1.0 - (ax * ax + ay * ay) + middle * middle * length;
    let reach = (over.max(0.0) / length).sqrt();
    let t = if (middle + reach - 1.0).abs() <= (middle - reach - 1.0).abs() {
        middle + reach
    } else {
        middle - reach
    };
    ((ax + t * dx) * rx, (ay + t * dy) * ry)
}

/// The names a notation can use, in the order their values come.
#[derive(Clone, Debug)]
pub(crate) struct Names {
    names: Vec<String>,
}

impl Names {
    pub(crate) fn new() -> Self {
        Names {
            names: vec!["w".into(), "h".into()],
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.names.len()
    }

    /// Where the latest value called `name` is.
    pub(crate) fn find(&self, name: &str) -> Option<Slot> {
        self.names
            .iter()
            .rposition(|known| known == name)
            .map(|at| at as Slot)
    }

    pub(crate) fn add(&mut self, name: &str) {
        self.names.push(name.to_owned());
    }
}

/// What is wrong with a formula.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FormulaError(pub(crate) String);

fn wrong<T>(what: impl Into<String>) -> Result<T, FormulaError> {
    Err(FormulaError(what.into()))
}

// ----- Infix ---------------------------------------------------------------

/// Reads infix expressions one after another from a line of text.
pub(crate) struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Reader { rest: text }
    }

    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    pub(crate) fn at_end(&mut self) -> bool {
        self.skip_space();
        self.rest.is_empty()
    }

    /// Takes `token` if it comes next.
    pub(crate) fn take(&mut self, token: char) -> bool {
        self.skip_space();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    pub(crate) fn expect(&mut self, token: char) -> Result<(), FormulaError> {
        if self.take(token) {
            Ok(())
        } else {
            wrong(format!("expected {token:?} before {:?}", self.rest))
        }
    }

    /// Takes the single uppercase letter of a path command.
    pub(crate) fn command(&mut self) -> Option<char> {
        self.skip_space();
        let letter = self.rest.chars().next().filter(char::is_ascii_uppercase)?;
        self.rest = &self.rest[1..];
        Some(letter)
    }

    /// Whether a path command or the end comes next.
    pub(crate) fn before_command(&mut self) -> bool {
        self.skip_space();
        self.rest
            .chars()
            .next()
            .is_none_or(|next| next.is_ascii_uppercase() || next == '@')
    }

    pub(crate) fn word(&mut self) -> Option<&'a str> {
        self.skip_space();
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        if word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        self.rest = rest;
        Some(word)
    }

    fn number(&mut self) -> Option<f64> {
        self.skip_space();
        let bytes = self.rest.as_bytes();
        let mut end = 0;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            // `0..100` is a range, not a number with two points.
            if bytes[end] == b'.' && bytes.get(end + 1) == Some(&b'.') {
                break;
            }
            end += 1;
        }
        if end > 0
            && bytes.get(end) == Some(&b'e')
            && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
        {
            end += 2;
        }
        let number = self.rest[..end].parse().ok()?;
        self.rest = &self.rest[end..];
        Some(number)
    }

    /// Reads one expression: sums of products of factors.
    pub(crate) fn expression(&mut self, names: &Names) -> Result<Expr, FormulaError> {
        let mut left = self.product(names)?;
        loop {
            let op = if self.take('+') {
                Two::Add
            } else if self.take('-') {
                Two::Subtract
            } else {
                return Ok(left);
            };
            left = Expr::two(op, left, self.product(names)?);
        }
    }

    fn product(&mut self, names: &Names) -> Result<Expr, FormulaError> {
        let mut left = self.factor(names)?;
        loop {
            let op = if self.take('*') {
                Two::Multiply
            } else if self.take('/') {
                Two::Divide
            } else {
                return Ok(left);
            };
            left = Expr::two(op, left, self.factor(names)?);
        }
    }

    fn factor(&mut self, names: &Names) -> Result<Expr, FormulaError> {
        if self.take('-') {
            return Ok(Expr::one(One::Negate, self.factor(names)?));
        }
        if self.take('(') {
            let inner = self.expression(names)?;
            self.expect(')')?;
            return Ok(inner);
        }
        if let Some(number) = self.number() {
            return Ok(Expr::Number(number));
        }
        let Some(word) = self.word() else {
            return wrong(format!("expected a value before {:?}", self.rest));
        };
        if !self.take('(') {
            return match names.find(word) {
                Some(slot) => Ok(Expr::Value(slot)),
                None => wrong(format!("no value is called {word:?}")),
            };
        }
        let mut arguments = Vec::new();
        loop {
            arguments.push(self.expression(names)?);
            if !self.take(',') {
                break;
            }
        }
        self.expect(')')?;
        call(word, arguments)
    }
}

/// A function of the infix notation.
fn call(name: &str, arguments: Vec<Expr>) -> Result<Expr, FormulaError> {
    let count = arguments.len();
    let one = |op| match <[Expr; 1]>::try_from(arguments.clone()) {
        Ok([a]) => Ok(Expr::one(op, a)),
        Err(_) => wrong(format!("{name} takes one value, not {count}")),
    };
    let two = |op| match <[Expr; 2]>::try_from(arguments.clone()) {
        Ok([a, b]) => Ok(Expr::two(op, a, b)),
        Err(_) => wrong(format!("{name} takes two values, not {count}")),
    };
    match name {
        "abs" => one(One::Abs),
        "sqrt" => one(One::Sqrt),
        "sin" => one(One::Sin),
        "cos" => one(One::Cos),
        "tan" => one(One::Tan),
        "min" => two(Two::Min),
        "max" => two(Two::Max),
        "atan2" => two(Two::Atan2),
        "hypot" => two(Two::Hypot),
        "mod" => two(Two::Mod),
        "pin" => match <[Expr; 3]>::try_from(arguments) {
            Ok([low, value, high]) => Ok(Expr::pin(low, value, high)),
            Err(_) => wrong(format!("pin takes three values, not {count}")),
        },
        "if" => match <[Expr; 3]>::try_from(arguments) {
            Ok(parts) => Ok(Expr::If(Box::new(parts))),
            Err(_) => wrong(format!("if takes three values, not {count}")),
        },
        "crossx" | "crossy" => match <[Expr; 6]>::try_from(arguments) {
            Ok(parts) => Ok(Expr::Cross(name == "crossy", Box::new(parts))),
            Err(_) => wrong(format!("{name} takes six values, not {count}")),
        },
        _ => wrong(format!("no function is called {name:?}")),
    }
}

// ----- DrawingML -----------------------------------------------------------

/// Reads one operand of a DrawingML formula or coordinate: a number, a
/// guide, or one of the values DrawingML names itself.
pub(crate) fn drawingml_value(text: &str, names: &Names) -> Result<Expr, FormulaError> {
    // A guide of the shape's own hides DrawingML's names.
    if let Some(slot) = names.find(text)
        && usize::from(slot) >= BUILT_IN
    {
        return Ok(Expr::Value(slot));
    }
    if let Ok(number) = text.parse::<f64>() {
        return Ok(Expr::Number(number));
    }
    let width = || Expr::Value(WIDTH);
    let height = || Expr::Value(HEIGHT);
    let part = |of: Expr, by: f64| Expr::two(Two::Divide, of, Expr::Number(by));
    let short = || Expr::two(Two::Min, width(), height());
    Ok(match text {
        "l" | "t" => Expr::Number(0.0),
        "r" | "w" => width(),
        "b" | "h" => height(),
        "hc" => part(width(), 2.0),
        "vc" => part(height(), 2.0),
        "ss" => short(),
        "ls" => Expr::two(Two::Max, width(), height()),
        // Angles, in DrawingML's 1/60000 of a degree.
        "cd2" => Expr::Number(10_800_000.0),
        "cd4" => Expr::Number(5_400_000.0),
        "cd8" => Expr::Number(2_700_000.0),
        "3cd4" => Expr::Number(16_200_000.0),
        "3cd8" => Expr::Number(8_100_000.0),
        "5cd8" => Expr::Number(13_500_000.0),
        "7cd8" => Expr::Number(18_900_000.0),
        _ => {
            let divided = |prefix: &str| {
                text.strip_prefix(prefix)
                    .and_then(|by| by.parse::<f64>().ok())
                    .filter(|by| *by > 0.0)
            };
            if let Some(by) = divided("ssd") {
                part(short(), by)
            } else if let Some(by) = divided("wd") {
                part(width(), by)
            } else if let Some(by) = divided("hd") {
                part(height(), by)
            } else {
                return wrong(format!("no guide is called {text:?}"));
            }
        }
    })
}

/// DrawingML's angles, in 1/60000 of a degree, as degrees.
fn degrees(angle: Expr) -> Expr {
    Expr::two(Two::Divide, angle, Expr::Number(60_000.0))
}

/// Reads a DrawingML guide formula, such as `*/ w a 100000`. Values keep
/// DrawingML's units: angles stay in 1/60000 of a degree.
pub(crate) fn drawingml_formula(text: &str, names: &Names) -> Result<Expr, FormulaError> {
    let mut words = text.split_ascii_whitespace();
    let Some(op) = words.next() else {
        return wrong("an empty formula");
    };
    let values = words
        .map(|word| drawingml_value(word, names))
        .collect::<Result<Vec<_>, _>>()?;
    let count = values.len();
    let need = |n: usize| {
        if count == n {
            Ok(())
        } else {
            wrong(format!("{op:?} takes {n} values, not {count}"))
        }
    };
    let mut values = values.into_iter();
    let mut next = || values.next().unwrap_or(Expr::Number(0.0));
    Ok(match op {
        "val" => {
            need(1)?;
            next()
        }
        "*/" => {
            need(3)?;
            let product = Expr::two(Two::Multiply, next(), next());
            Expr::two(Two::Divide, product, next())
        }
        "+-" => {
            need(3)?;
            let sum = Expr::two(Two::Add, next(), next());
            Expr::two(Two::Subtract, sum, next())
        }
        "+/" => {
            need(3)?;
            let sum = Expr::two(Two::Add, next(), next());
            Expr::two(Two::Divide, sum, next())
        }
        "?:" => {
            need(3)?;
            Expr::If(Box::new([next(), next(), next()]))
        }
        "abs" => {
            need(1)?;
            Expr::one(One::Abs, next())
        }
        "sqrt" => {
            need(1)?;
            Expr::one(One::Sqrt, next())
        }
        "min" => {
            need(2)?;
            Expr::two(Two::Min, next(), next())
        }
        "max" => {
            need(2)?;
            Expr::two(Two::Max, next(), next())
        }
        "pin" => {
            need(3)?;
            Expr::pin(next(), next(), next())
        }
        // The length of three values.
        "mod" => {
            need(3)?;
            let first = Expr::two(Two::Hypot, next(), next());
            Expr::two(Two::Hypot, first, next())
        }
        "sin" | "cos" | "tan" => {
            need(2)?;
            let length = next();
            let function = match op {
                "sin" => One::Sin,
                "cos" => One::Cos,
                _ => One::Tan,
            };
            Expr::two(Two::Multiply, length, Expr::one(function, degrees(next())))
        }
        "at2" => {
            need(2)?;
            let (x, y) = (next(), next());
            Expr::two(
                Two::Multiply,
                Expr::two(Two::Atan2, y, x),
                Expr::Number(60_000.0),
            )
        }
        "cat2" | "sat2" => {
            need(3)?;
            let (length, x, y) = (next(), next(), next());
            let angle = Expr::two(Two::Atan2, y, x);
            let function = if op == "cat2" { One::Cos } else { One::Sin };
            Expr::two(Two::Multiply, length, Expr::one(function, angle))
        }
        _ => return wrong(format!("no formula starts with {op:?}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn infix(text: &str) -> f64 {
        let mut names = Names::new();
        names.add("a");
        let mut reader = Reader::new(text);
        let expression = reader.expression(&names).unwrap();
        assert!(reader.at_end(), "all of {text:?} is read");
        expression.evaluate(&[200.0, 100.0, 25_000.0])
    }

    fn prefix(text: &str) -> f64 {
        let mut names = Names::new();
        names.add("a");
        drawingml_formula(text, &names)
            .unwrap()
            .evaluate(&[200.0, 100.0, 25_000.0])
    }

    #[test]
    fn infix_follows_the_usual_order() {
        assert_eq!(infix("1 + 2 * 3 - 4 / 2"), 5.0);
        assert_eq!(infix("-(w - h) / 4"), -25.0);
        assert_eq!(infix("min(w, h) * pin(0, a, 5e4) / 1e5"), 25.0);
        assert_eq!(infix("if(h - w, 1, 2)"), 2.0);
        assert!((infix("w * sin(30)") - 100.0).abs() < 1e-9);
        assert_eq!(infix("atan2(1, 0)"), 90.0);
    }

    #[test]
    fn both_notations_agree() {
        assert_eq!(prefix("*/ w a 100000"), infix("w * a / 1e5"));
        assert_eq!(prefix("+- hc 0 wd8"), infix("w / 2 - w / 8"));
        assert_eq!(prefix("+/ w h 3"), 100.0);
        assert_eq!(prefix("?: a w h"), 200.0);
        assert_eq!(prefix("mod 3 4 0"), 5.0);
        assert_eq!(prefix("at2 1 1"), 2_700_000.0);
        assert!((prefix("sin w 1800000") - 100.0).abs() < 1e-9);
        assert!((prefix("cat2 10 3 4") - 6.0).abs() < 1e-9);
        assert_eq!(prefix("*/ ssd8 1 1"), 12.5);
    }

    #[test]
    fn nothing_is_infinite() {
        assert_eq!(infix("1 / 0"), 0.0);
        assert_eq!(infix("sqrt(0 - 4)"), 0.0);
        assert_eq!(prefix("*/ w h 0"), 0.0);
    }

    #[test]
    fn mistakes_are_told() {
        let names = Names::new();
        assert!(Reader::new("w +").expression(&names).is_err());
        assert!(Reader::new("nothing").expression(&names).is_err());
        assert!(Reader::new("min(1)").expression(&names).is_err());
        assert!(drawingml_formula("*/ w 2", &names).is_err());
        assert!(drawingml_formula("huh 1", &names).is_err());
    }

    #[test]
    fn a_line_meets_an_ellipse_on_the_far_points_side() {
        let (x, y) = cross(-20.0, 0.0, 20.0, 0.0, 10.0, 5.0);
        assert!((x - 10.0).abs() < 1e-9 && y.abs() < 1e-9);
        let (x, y) = cross(0.0, 20.0, 0.0, -20.0, 10.0, 5.0);
        assert!(x.abs() < 1e-9 && (y + 5.0).abs() < 1e-9);
    }
}
