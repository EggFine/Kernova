//! Ways to write a number, as of a page or a list item.

use serde::{Deserialize, Serialize};

/// How a number is written. The names are those of Office files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NumberFormat {
    /// 1, 2, 3
    #[default]
    Decimal,
    /// 01, 02, …, 10
    DecimalZero,
    /// １, ２, ３
    DecimalFullWidth,
    /// - 1 -
    NumberInDash,
    /// ①, ②, ③
    DecimalEnclosedCircle,
    /// I, II, III
    UpperRoman,
    /// i, ii, iii
    LowerRoman,
    /// A, B, …, Z, AA, BB
    UpperLetter,
    /// a, b, …, z, aa, bb
    LowerLetter,
    /// 一, 二, …, 十, 一百零一
    ChineseCountingThousand,
    /// 一, 二, …, 十, 一○一
    ChineseCounting,
    /// 壹, 贰, …, 壹拾, 壹佰零壹
    ChineseLegalSimplified,
    /// 甲, 乙, …, 癸
    IdeographTraditional,
    /// 子, 丑, …, 亥
    IdeographZodiac,
}

impl NumberFormat {
    pub const ALL: [NumberFormat; 14] = [
        NumberFormat::Decimal,
        NumberFormat::DecimalZero,
        NumberFormat::DecimalFullWidth,
        NumberFormat::NumberInDash,
        NumberFormat::DecimalEnclosedCircle,
        NumberFormat::UpperRoman,
        NumberFormat::LowerRoman,
        NumberFormat::UpperLetter,
        NumberFormat::LowerLetter,
        NumberFormat::ChineseCountingThousand,
        NumberFormat::ChineseCounting,
        NumberFormat::ChineseLegalSimplified,
        NumberFormat::IdeographTraditional,
        NumberFormat::IdeographZodiac,
    ];

    /// Writes a number. One the format has no way to write, such as the
    /// thirteenth branch of the zodiac, comes out in digits, as in Word.
    pub fn write(self, number: u32) -> String {
        let of = |signs: &str| {
            let index = (number as usize).checked_sub(1)?;
            signs.chars().nth(index).map(String::from)
        };
        let written = match self {
            NumberFormat::Decimal => None,
            NumberFormat::DecimalZero => Some(format!("{number:02}")),
            NumberFormat::DecimalFullWidth => Some(digits(number, "０１２３４５６７８９")),
            NumberFormat::NumberInDash => Some(format!("- {number} -")),
            NumberFormat::DecimalEnclosedCircle => circled(number),
            NumberFormat::UpperRoman => roman(number),
            NumberFormat::LowerRoman => roman(number).map(|roman| roman.to_lowercase()),
            NumberFormat::UpperLetter => letters(number, b'A'),
            NumberFormat::LowerLetter => letters(number, b'a'),
            NumberFormat::ChineseCountingThousand => {
                chinese(number, "零一二三四五六七八九", ["", "十", "百", "千"], true)
            }
            NumberFormat::ChineseCounting if number < 100 => {
                chinese(number, "○一二三四五六七八九", ["", "十", "百", "千"], true)
            }
            NumberFormat::ChineseCounting => Some(digits(number, "○一二三四五六七八九")),
            NumberFormat::ChineseLegalSimplified => chinese(
                number,
                "零壹贰叁肆伍陆柒捌玖",
                ["", "拾", "佰", "仟"],
                false,
            ),
            NumberFormat::IdeographTraditional => of("甲乙丙丁戊己庚辛壬癸"),
            NumberFormat::IdeographZodiac => of("子丑寅卯辰巳午未申酉戌亥"),
        };
        written.unwrap_or_else(|| number.to_string())
    }
}

/// A number digit by digit, in other signs for the ten digits.
fn digits(number: u32, signs: &str) -> String {
    let signs: Vec<char> = signs.chars().collect();
    let digits = number.to_string().into_bytes();
    digits
        .iter()
        .map(|digit| signs[usize::from(digit - b'0')])
        .collect()
}

fn circled(number: u32) -> Option<String> {
    let first = match number {
        0 => return Some('⓪'.into()),
        1..=20 => '①' as u32 - 1,
        21..=35 => '㉑' as u32 - 21,
        36..=50 => '㊱' as u32 - 36,
        _ => return None,
    };
    char::from_u32(first + number).map(String::from)
}

fn roman(number: u32) -> Option<String> {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..=32767).contains(&number) {
        return None;
    }
    let mut left = number;
    let mut roman = String::new();
    for (value, sign) in PARTS {
        while left >= value {
            roman.push_str(sign);
            left -= value;
        }
    }
    Some(roman)
}

/// A to Z, then AA to ZZ, then AAA.
fn letters(number: u32, first: u8) -> Option<String> {
    let index = number.checked_sub(1)?;
    let letter = char::from(first + (index % 26) as u8);
    let times = index / 26 + 1;
    (times <= 30).then(|| std::iter::repeat_n(letter, times as usize).collect())
}

/// A number the way it is said in Chinese: 一百零一. With `short`, ten is 十
/// rather than 一十.
fn chinese(number: u32, signs: &str, places: [&str; 4], short: bool) -> Option<String> {
    let signs: Vec<char> = signs.chars().collect();
    let below_ten_thousand = |number: u32, text: &mut String| {
        let mut skipped = false;
        for (place, unit) in places.iter().enumerate().rev() {
            let digit = number / 10u32.pow(place as u32) % 10;
            if digit == 0 {
                skipped = !text.is_empty();
                continue;
            }
            if skipped {
                text.push(signs[0]);
                skipped = false;
            }
            text.push(signs[digit as usize]);
            text.push_str(unit);
        }
    };
    if number == 0 {
        return Some(signs[0].into());
    }
    if number >= 100_000_000 {
        return None;
    }
    let mut text = String::new();
    let (high, low) = (number / 10_000, number % 10_000);
    if high > 0 {
        below_ten_thousand(high, &mut text);
        text.push('万');
        if low > 0 && low < 1000 {
            text.push(signs[0]);
        }
    }
    let mut rest = String::new();
    below_ten_thousand(low, &mut rest);
    text.push_str(&rest);
    // 十二, not 一十二.
    let ten: String = [signs[1].to_string(), places[1].to_owned()].concat();
    if short && text.starts_with(&ten) {
        text.remove(0);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_in_each_way() {
        use NumberFormat::*;
        let cases: &[(NumberFormat, &[(u32, &str)])] = &[
            (Decimal, &[(0, "0"), (12, "12")]),
            (DecimalZero, &[(3, "03"), (12, "12"), (100, "100")]),
            (DecimalFullWidth, &[(10, "１０")]),
            (NumberInDash, &[(5, "- 5 -")]),
            (
                DecimalEnclosedCircle,
                &[(1, "①"), (20, "⑳"), (21, "㉑"), (36, "㊱"), (51, "51")],
            ),
            (UpperRoman, &[(4, "IV"), (1999, "MCMXCIX"), (0, "0")]),
            (LowerRoman, &[(14, "xiv")]),
            (UpperLetter, &[(1, "A"), (26, "Z"), (27, "AA"), (53, "AAA")]),
            (LowerLetter, &[(28, "bb"), (0, "0")]),
            (
                ChineseCountingThousand,
                &[
                    (1, "一"),
                    (10, "十"),
                    (12, "十二"),
                    (20, "二十"),
                    (101, "一百零一"),
                    (110, "一百一十"),
                    (1001, "一千零一"),
                    (1010, "一千零一十"),
                    (10_050, "一万零五十"),
                    (120_000, "十二万"),
                    (200_305, "二十万零三百零五"),
                    (0, "零"),
                ],
            ),
            (
                ChineseCounting,
                &[(10, "十"), (99, "九十九"), (100, "一○○"), (215, "二一五")],
            ),
            (
                ChineseLegalSimplified,
                &[(10, "壹拾"), (101, "壹佰零壹"), (2027, "贰仟零贰拾柒")],
            ),
            (IdeographTraditional, &[(1, "甲"), (10, "癸"), (11, "11")]),
            (IdeographZodiac, &[(12, "亥"), (13, "13")]),
        ];
        for (format, numbers) in cases {
            for (number, written) in *numbers {
                assert_eq!(format.write(*number), *written, "{format:?}");
            }
        }
    }
}
