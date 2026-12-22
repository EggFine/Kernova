//! Chinese numerals: `[DBNum1]`, `[DBNum2]` and `[DBNum3]`, and
//! NUMBERSTRING.

use super::decimal::Decimal;

/// How the digits of a format are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Numerals {
    #[default]
    Plain,
    /// 一二三, `[DBNum1]`.
    Small,
    /// 壹贰叁, as on cheques, `[DBNum2]`.
    Formal,
    /// １２３ with 十 and 百, `[DBNum3]`.
    Wide,
}

const SMALL: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
const FORMAL: [char; 10] = ['零', '壹', '贰', '叁', '肆', '伍', '陆', '柒', '捌', '玖'];
const WIDE: [char; 10] = ['０', '１', '２', '３', '４', '５', '６', '７', '８', '９'];

impl Numerals {
    /// A digit from 0 to 9.
    pub fn digit(self, digit: u8) -> char {
        let at = usize::from(digit.min(9));
        match self {
            Numerals::Plain => char::from(b'0' + digit.min(9)),
            Numerals::Small => SMALL[at],
            Numerals::Formal => FORMAL[at],
            Numerals::Wide => WIDE[at],
        }
    }

    /// 十, 百 and 千 after the digits of a group of four.
    fn unit(self, place: usize) -> Option<char> {
        let units = match self {
            Numerals::Formal => ['拾', '佰', '仟'],
            _ => ['十', '百', '千'],
        };
        place.checked_sub(1).map(|at| units[at])
    }

    /// A whole number read out: 一百二十三.
    fn whole(self, digits: &Decimal, out: &mut String) {
        let len = digits.whole();
        if len == 0 {
            out.push(self.digit(0));
            return;
        }
        let mut started = false;
        // Zeros between two digits are read as one 〇, those that end a
        // group of four not at all.
        let mut gap = false;
        // Whether 兆 has something to stand after.
        let mut trillions = false;
        for group in (0..(len + 3) / 4).rev() {
            let mut any = false;
            for place in (0..4usize).rev() {
                let digit = digits.digit(group * 4 + place as i32);
                if digit == 0 {
                    gap = started;
                    continue;
                }
                if std::mem::take(&mut gap) {
                    out.push(self.digit(0));
                }
                out.push(self.digit(digit));
                out.extend(self.unit(place));
                any = true;
                started = true;
            }
            gap &= !any;
            trillions |= any;
            // Past 兆 the names begin again: 一万兆.
            match group % 3 {
                1 if any => out.push('万'),
                2 if any => out.push('亿'),
                0 if group > 0 && std::mem::take(&mut trillions) => {
                    out.extend(std::iter::repeat_n('兆', group as usize / 3));
                }
                _ => {}
            }
        }
    }

    /// A number read out, with its decimals digit by digit: 一百二十三.四五.
    pub(super) fn read_out(self, digits: &Decimal, out: &mut String) {
        if self == Numerals::Plain {
            digits.write(out);
            return;
        }
        self.whole(digits, out);
        if digits.decimals() > 0 {
            out.push('.');
            for place in 1..=digits.decimals() {
                out.push(self.digit(digits.digit(-place)));
            }
        }
    }

    /// A day, month, hour or the like, in at least `width` digits: 十五,
    /// 二十, 〇五.
    pub fn clock(self, n: u64, width: usize, out: &mut String) {
        match self {
            Numerals::Small | Numerals::Formal if (10..100).contains(&n) => {
                let (tens, ones) = ((n / 10) as u8, (n % 10) as u8);
                // 十五 for 15, but 壹拾伍 in full on cheques.
                if tens > 1 || self == Numerals::Formal {
                    out.push(self.digit(tens));
                }
                out.extend(self.unit(1));
                if ones > 0 {
                    out.push(self.digit(ones));
                }
            }
            _ => self.digits(n, width, out),
        }
    }

    /// A number digit by digit, in at least `width` of them: 二〇二四.
    pub fn digits(self, n: u64, width: usize, out: &mut String) {
        for c in format!("{n:0width$}").bytes() {
            out.push(self.digit(c - b'0'));
        }
    }
}

/// A whole number as NUMBERSTRING writes it.
pub(crate) fn number_string(n: f64, numerals: Numerals) -> String {
    let mut digits = Decimal::new(n);
    digits.round(0);
    let mut out = String::new();
    numerals.read_out(&digits, &mut out);
    out
}

/// A whole number digit by digit: 一二三.
pub(crate) fn digit_string(n: f64, numerals: Numerals) -> String {
    let mut digits = Decimal::new(n);
    digits.round(0);
    (0..digits.whole().max(1))
        .rev()
        .map(|place| numerals.digit(digits.digit(place)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_out() {
        let small = |n| number_string(n, Numerals::Small);
        assert_eq!(small(0.0), "〇");
        assert_eq!(small(10.0), "一十");
        assert_eq!(small(12.0), "一十二");
        assert_eq!(small(105.0), "一百〇五");
        assert_eq!(small(110.0), "一百一十");
        assert_eq!(small(1001.0), "一千〇一");
        assert_eq!(small(10_000.0), "一万");
        assert_eq!(small(10_010.0), "一万〇一十");
        assert_eq!(small(100_100.0), "一十万〇一百");
        assert_eq!(small(123_456_789.0), "一亿二千三百四十五万六千七百八十九");
        assert_eq!(small(100_000_001.0), "一亿〇一");
        assert_eq!(small(100_001_000.0), "一亿〇一千");
        assert_eq!(small(10_001_000.0), "一千万一千");
        assert_eq!(small(1e12), "一兆");
        assert_eq!(small(1.2e16), "一万二千兆");
        assert_eq!(number_string(1234.0, Numerals::Formal), "壹仟贰佰叁拾肆");
        assert_eq!(number_string(123.0, Numerals::Wide), "１百２十３");
        assert_eq!(digit_string(2010.0, Numerals::Small), "二〇一〇");
    }
}
