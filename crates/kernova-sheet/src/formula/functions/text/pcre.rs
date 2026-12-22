//! Patterns as PCRE2, Excel's engine, reads them, put the way
//! `fancy-regex` does. The two agree on most; what is here is the rest.

/// Horizontal and vertical space, for inside brackets.
const HORIZONTAL: &str = r"\x09\x20\x{A0}\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}";
const VERTICAL: &str = r"\x0A-\x0D\x{85}\x{2028}\x{2029}";

/// What the names in `[[:alpha:]]` stand for, for inside brackets.
const CLASSES: [(&str, &str); 14] = [
    ("alnum", r"\p{L}\p{N}"),
    ("alpha", r"\p{L}"),
    ("ascii", r"\x00-\x7F"),
    ("blank", HORIZONTAL),
    ("cntrl", r"\p{Cc}"),
    ("digit", r"\p{Nd}"),
    ("graph", r"\p{L}\p{M}\p{N}\p{P}\p{S}\p{Cf}"),
    ("lower", r"\p{Ll}"),
    ("print", r"\p{L}\p{M}\p{N}\p{P}\p{S}\p{Cf}\p{Zs}"),
    ("punct", r"\p{P}\$+<=>\^`|\~"),
    ("space", r"\s"),
    ("upper", r"\p{Lu}"),
    ("word", r"\w"),
    ("xdigit", "0-9A-Fa-f"),
];

/// A pattern for `fancy-regex`, or `None` for one PCRE2 refuses that the
/// other might not. `ends_line` says that the text ends with a line break,
/// before which `$` holds too.
pub(super) fn translate(pattern: &str, ends_line: bool) -> Option<String> {
    let mut reader = Reader {
        chars: pattern.chars().collect(),
        at: 0,
        groups: 0,
        out: String::with_capacity(pattern.len() + 16),
    };
    // Every line's end is meant anyway where `m` is set.
    let lines = pattern.contains("(?") && has_flag(pattern, 'm');
    reader.verbs();
    while let Some(c) = reader.next() {
        match c {
            '\\' => reader.escape(false)?,
            '[' => reader.class()?,
            '(' => reader.group(),
            '{' if !reader.is_repeat() => reader.out.push_str(r"\{"),
            '$' if ends_line && !lines => reader.out.push_str(r"(?=\n?\z)"),
            c => reader.out.push(c),
        }
    }
    Some(reader.out)
}

/// Whether some `(?…)` of a pattern sets a flag.
fn has_flag(pattern: &str, flag: char) -> bool {
    pattern.split("(?").skip(1).any(|rest| {
        rest.split([')', ':', '-']).next().is_some_and(|flags| {
            flags.chars().all(|c| c.is_ascii_alphabetic() || c == '^') && flags.contains(flag)
        })
    })
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    /// How many groups have been opened that keep what they match.
    groups: i64,
    out: String,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.chars[self.at..]
            .iter()
            .copied()
            .zip(text.chars())
            .filter(|(a, b)| a == b)
            .count()
            == text.chars().count();
        if found {
            self.at += text.chars().count();
        }
        found
    }

    /// The text up to a character, which is passed over; `None` if it does
    /// not come.
    fn until(&mut self, end: char) -> Option<String> {
        let length = self.chars[self.at..].iter().position(|c| *c == end)?;
        let text = self.chars[self.at..self.at + length].iter().collect();
        self.at += length + 1;
        Some(text)
    }

    /// `(*UTF)` and `(*UCP)` at the start, which are always on in Excel.
    fn verbs(&mut self) {
        while self.eat("(*UTF)") || self.eat("(*UTF8)") || self.eat("(*UCP)") {}
    }

    /// Whether the `{` just read begins `{2}`, `{2,}`, `{2,3}` or `{,3}`.
    /// Else it stands for itself.
    fn is_repeat(&self) -> bool {
        let inner: Vec<char> = self.chars[self.at..]
            .iter()
            .copied()
            .take_while(|c| *c != '}')
            .collect();
        let ended = self.chars.get(self.at + inner.len()) == Some(&'}');
        let commas = inner.iter().filter(|c| **c == ',').count();
        ended
            && commas <= 1
            && inner.iter().any(char::is_ascii_digit)
            && inner.iter().all(|c| c.is_ascii_digit() || *c == ',')
    }

    /// A character as itself.
    fn literal(&mut self, c: char) {
        match c {
            // Spaces and `#` could be passed over where `x` is set.
            ' ' => self.out.push_str(r"\x20"),
            // `\<` and `\>` would be the sides of a word.
            '<' | '>' => self.out.push(c),
            c if c.is_ascii_punctuation() => self.out.extend(['\\', c]),
            c => self.out.push(c),
        }
    }

    fn escape(&mut self, in_class: bool) -> Option<()> {
        let c = self.next()?;
        let set = |out: &mut String, inner: &str, negative: bool| {
            match (in_class, negative) {
                (true, false) => out.push_str(inner),
                (_, true) => out.extend(["[^", inner, "]"]),
                (false, false) => out.extend(["[", inner, "]"]),
            };
        };
        match c {
            'h' | 'H' => set(&mut self.out, HORIZONTAL, c == 'H'),
            'v' | 'V' => set(&mut self.out, VERTICAL, c == 'V'),
            // One line break at most, where the other engine means any.
            'Z' if !in_class => self.out.push_str(r"(?=\n?\z)"),
            'b' if in_class => self.out.push_str(r"\x08"),
            'Q' => {
                while self.at < self.chars.len() && !self.eat(r"\E") {
                    let c = self.next()?;
                    self.literal(c);
                }
            }
            'E' => {}
            'g' if !in_class => self.reference(),
            'k' if !in_class => match self.next()? {
                '{' => self.named('}')?,
                '\'' => self.named('\'')?,
                '<' => self.named('>')?,
                _ => return None,
            },
            // PCRE2 knows these only in replacements, or not at all.
            'u' | 'U' | 'l' | 'L' | 'F' => return None,
            c if c.is_ascii_alphanumeric() => self.out.extend(['\\', c]),
            c => self.literal(c),
        }
        Some(())
    }

    fn named(&mut self, end: char) -> Option<()> {
        let name = self.until(end)?;
        self.out.extend([r"\k<", &name, ">"]);
        Some(())
    }

    /// `\g1`, `\g{1}`, `\g{-1}` and `\g{name}` refer back; `\g<name>` calls
    /// a group again.
    fn reference(&mut self) {
        let name = if self.eat("{") {
            self.until('}')
        } else if matches!(self.peek(), Some('<' | '\'')) {
            let end = if self.next() == Some('<') { '>' } else { '\'' };
            let name = self.until(end).unwrap_or_default();
            self.out.extend([r"\g<", &name, ">"]);
            return;
        } else {
            let from = self.at;
            self.eat("-");
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.at += 1;
            }
            Some(self.chars[from..self.at].iter().collect())
        };
        let name = name.unwrap_or_default();
        match name.parse::<i64>() {
            Ok(n) => {
                let n = if n < 0 { self.groups + 1 + n } else { n };
                // In a group of its own, lest a digit follow.
                self.out.push_str(&format!(r"(?:\{n})"));
            }
            Err(_) => self.out.extend([r"\k<", &name, ">"]),
        }
    }

    /// What a `(` begins.
    fn group(&mut self) {
        if !self.eat("?") {
            self.groups += i64::from(self.peek() != Some('*'));
            self.out.push('(');
            return;
        }
        if self.eat("#") {
            // A remark.
            if self.until(')').is_none() {
                self.out.push('(');
            }
        } else if self.eat("'") {
            self.groups += 1;
            let name = self.until('\'').unwrap_or_default();
            self.out.extend(["(?<", &name, ">"]);
        } else if self.eat("R)") {
            self.out.push_str(r"\g<0>");
        } else if self.eat("&") || self.eat("P>") {
            let name = self.until(')').unwrap_or_default();
            self.out.extend([r"\g<", &name, ">"]);
        } else if let Some(call) = self.call() {
            self.out.push_str(&format!(r"\g<{call}>"));
        } else {
            let named = (self.eat("P<") || self.eat("<"))
                .then(|| self.peek())
                .flatten();
            match named {
                // What is before: `(?<=` and `(?<!`.
                Some('=' | '!') => self.out.push_str("(?<"),
                Some(_) => {
                    self.groups += 1;
                    self.out.push_str("(?<");
                }
                None => self.out.push_str("(?"),
            }
        }
    }

    /// `(?1)`, `(?-1)` and `(?+1)` call a group again.
    fn call(&mut self) -> Option<i64> {
        let length = self.chars[self.at..].iter().position(|c| *c == ')')?;
        let inner: String = self.chars[self.at..self.at + length].iter().collect();
        let number = inner.trim_start_matches(['+', '-']);
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: i64 = inner.parse().ok()?;
        self.at += length + 1;
        Some(match inner.chars().next() {
            Some('-') => self.groups + 1 + n,
            Some('+') => self.groups + n,
            _ => n,
        })
    }

    /// `[…]`, where `[`, `&&` and `--` mean nothing special.
    fn class(&mut self) -> Option<()> {
        self.out.push('[');
        if self.eat("^") {
            self.out.push('^');
        }
        let mut first = true;
        // Whether a `-` here goes on from a character to another.
        let mut may_range = false;
        loop {
            let c = self.next()?;
            match c {
                ']' if !first => {
                    self.out.push(']');
                    return Some(());
                }
                '[' if self.peek() == Some(':') && self.posix().is_some() => may_range = false,
                '-' if may_range && self.peek() != Some(']') => {
                    self.out.push('-');
                    match self.next()? {
                        '\\' => self.escape(true)?,
                        c => self.literal(c),
                    }
                    may_range = false;
                }
                '\\' => {
                    // `\d` and the like are many characters.
                    may_range = !self.peek().is_some_and(|c| "dDwWsShHvVpPNRX".contains(c));
                    self.escape(true)?;
                }
                c => {
                    self.literal(c);
                    may_range = true;
                }
            }
            first = false;
        }
    }

    /// `[:alpha:]` after its `[`.
    fn posix(&mut self) -> Option<()> {
        let from = self.at;
        self.eat(":");
        let negative = self.eat("^");
        let class = CLASSES
            .iter()
            .find(|(name, _)| self.eat(&format!("{name}:]")));
        match class {
            Some((_, inner)) if negative => self.out.extend(["[^", inner, "]"]),
            Some((_, inner)) => self.out.push_str(inner),
            None => {
                self.at = from;
                return None;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(pattern: &str, text: &str) -> Option<String> {
        let pattern = translate(pattern, text.ends_with('\n'))?;
        let regex = fancy_regex::Regex::new(&pattern).ok()?;
        let found = regex.find(text).ok()??;
        Some(found.as_str().to_owned())
    }

    #[test]
    fn reads_patterns_as_pcre2_does() {
        for (pattern, text, found) in [
            (r"\h+", "a \t\u{3000}b", " \t\u{3000}"),
            (r"[\h,]+", "a, b", ", "),
            (r"[^\H]", "ab c", " "),
            (r"\v", "a\nb", "\n"),
            (r"\Qa.b(\E+", "xa.b((", "a.b(("),
            (r"\<b\>", "a<b>", "<b>"),
            (r"[[]", "a[b", "["),
            (r"[]a]+", "b]a", "]a"),
            (r"[a&&b]+", "c&&a", "&&a"),
            (r"[+--]+", "a+,-b", "+,-"),
            (r"[[:alpha:]]+", "12中文é3", "中文é"),
            (r"[[:^digit:]]+", "12ab3", "ab"),
            (r"a{", "a{b", "a{"),
            (r"a{,2}b", "aaab", "aab"),
            (r"x{2,}", "axxx", "xxx"),
            (r"(\w)\g1", "abccd", "cc"),
            (r"(\w)(\d)\g{-2}", "a1ba2a", "a2a"),
            (r"(?'q'['\x22]).*?\k'q'", "say 'hi'", "'hi'"),
            (r"(?P<y>\d)(?P=y)", "1233", "33"),
            (r"\((?:[^()]|(?R))*\)", "f(a(b)c)", "(a(b)c)"),
            (r"(?#a [remark)b", "ab", "b"),
            (r"(*UCP)\w+", "中文", "中文"),
            (r"b$", "ab\n", "b"),
            (r"\中\ 文", "中 文", "中 文"),
            (r"(?x) a \  b # end", "a b", "a b"),
            (r"(?i)ABC", "xabc", "abc"),
            (r"foo\Kbar", "foobar", "bar"),
            (r"(?<=¥)\d+", "¥12", "12"),
            (
                r"^\([0-9]{3}\) [0-9]{3}-[0-9]{4}$",
                "(378) 555-4195",
                "(378) 555-4195",
            ),
        ] {
            assert_eq!(matched(pattern, text).as_deref(), Some(found), "{pattern}");
        }
        for pattern in [r"\u4e00", "[a", "a)", "(", "*", r"\", r"[\u4e00-\u9fa5]"] {
            let built = translate(pattern, false).and_then(|p| fancy_regex::Regex::new(&p).ok());
            assert!(built.is_none(), "{pattern}");
        }
        assert_eq!(matched("a$", "a\nb"), None);
        assert_eq!(matched("(?m)a$", "a\nb\n").as_deref(), Some("a"));
    }
}
