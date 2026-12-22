//! 文本.

mod join;
mod numbers;
mod pcre;
mod places;
pub(super) mod regex;
mod split;
mod width;

use super::{Args, Call, Category::*, Func, HIDDEN, NEW, func};
use crate::formula::text_value::number_in;
use crate::formula::value::{Res, Val};
use crate::{CellError, Value};
use places::{BYTES, UNITS};

/// The longest text a cell may hold, as in Excel.
pub(super) const MAX_TEXT: usize = 32_767;

pub(super) const FUNCS: &[Func] = &[
    func(
        "ARRAYTOTEXT",
        Text,
        "array 数组或区域|[format] 0 或省略为只写值，1 写成公式里数组的样子，带引号和大括号",
        "把数组或区域里的值写成一个文本。",
        Call::Mixed("rv", join::array_to_text),
    )
    .with(NEW),
    func(
        "ASC",
        Text,
        "text 要转换的文本",
        "把全角的字母、数字和符号换成半角。",
        Call::Each(|a| Ok(width::narrow(&a.text(0)?).into())),
    ),
    func(
        "BAHTTEXT",
        Text,
        "number 要转换的数字",
        "把数字写成泰文的泰铢金额。",
        Call::Each(numbers::baht_text),
    ),
    func(
        "CHAR",
        Text,
        "number 字符的编码：1 到 127 为英文字符，汉字为国标码的两个字节合成的数，如 54992 为“中”",
        "返回编码所代表的字符，与 CODE 相反。",
        Call::Each(width::char_of),
    ),
    func(
        "CLEAN",
        Text,
        "text 要清理的文本",
        "去掉文本中换行符之类打印不出来的字符。",
        Call::Each(|a| {
            // Microsoft names only the first 32, but Excel takes those
            // from 128 to 159 out too.
            let kept = |c: &char| !matches!(c, '\0'..='\x1f' | '\u{80}'..='\u{9f}');
            Ok(a.text(0)?.chars().filter(kept).collect::<String>().into())
        }),
    ),
    func(
        "CODE",
        Text,
        "text 取第一个字符的文本",
        "返回文本第一个字符的编码，汉字为国标码。",
        Call::Each(width::code),
    ),
    func(
        "CONCAT",
        Text,
        "text1 要连接的文本或区域|[text2] 更多要连接的文本或区域|...",
        "把一串文本或区域里的文本连成一个。",
        Call::Mixed("r", join::concat),
    )
    .with(NEW),
    func(
        "CONCATENATE",
        Compatibility,
        "text1 要连接的文本|[text2] 更多要连接的文本|...",
        "把几个文本字符串连成一个，新表格可以用 CONCAT。",
        Call::Each(|a| {
            let mut out = String::new();
            for i in 0..a.len() {
                out.push_str(&a.text(i)?);
            }
            text(out)
        }),
    ),
    func(
        "DBCS",
        Text,
        "text 要转换的文本",
        "把半角的字母、数字和符号换成全角，与 WIDECHAR 相同。",
        Call::Each(|a| text(width::wide(&a.text(0)?))),
    )
    .with(HIDDEN),
    func(
        "DOLLAR",
        Text,
        "number 要转换的数字|[decimals] 小数位数，省略为 2，负数舍入到小数点左边",
        "把数字写成人民币金额的文本，与 RMB 相同。",
        Call::Each(numbers::yuan),
    ),
    func(
        "EXACT",
        Text,
        "text1 第一个文本|text2 第二个文本",
        "比较两个文本是否完全相同，区分大小写。",
        Call::Each(|a| Ok((a.text(0)? == a.text(1)?).into())),
    ),
    func(
        "FIND",
        Text,
        "find_text 要找的文本|within_text 在哪个文本里找|[start_num] 从第几个字符开始找，省略为 1",
        "返回一个文本在另一个文本中开始的位置，区分大小写。",
        Call::Each(|a| places::find(a, UNITS)),
    ),
    func(
        "FINDB",
        Text,
        "find_text 要找的文本|within_text 在哪个文本里找|[start_num] 从第几个字节开始找，省略为 1",
        "返回一个文本在另一个文本中开始的字节位置，一个汉字算两个字节，区分大小写。",
        Call::Each(|a| places::find(a, BYTES)),
    ),
    func(
        "FIXED",
        Text,
        "number 要舍入的数字|[decimals] 小数位数，省略为 2，负数舍入到小数点左边|[no_commas] TRUE 不加千位分隔符，FALSE 或省略时加",
        "把数字舍入到指定的小数位数，写成文本。",
        Call::Each(numbers::fixed_text),
    ),
    func(
        "JIS",
        Text,
        "text 要转换的文本",
        "把半角的字母、数字和符号换成全角，与 WIDECHAR 相同。",
        Call::Each(|a| text(width::wide(&a.text(0)?))),
    )
    .with(HIDDEN),
    func(
        "LEFT",
        Text,
        "text 要取字符的文本|[num_chars] 取几个字符，省略为 1",
        "从文本的第一个字符起，返回指定个数的字符。",
        Call::Each(places::left),
    ),
    func(
        "LEFTB",
        Text,
        "text 要取字符的文本|[num_bytes] 取几个字节，一个汉字算两个，省略为 1",
        "从文本的第一个字符起，返回指定字节数的字符。",
        Call::Each(places::left_bytes),
    ),
    func(
        "LEN",
        Text,
        "text 要计算长度的文本",
        "返回文本中的字符个数。",
        Call::Each(|a| Ok((length(&a.text(0)?) as f64).into())),
    ),
    func(
        "LENB",
        Text,
        "text 要计算长度的文本",
        "返回文本的字节数，一个汉字算两个。",
        Call::Each(|a| Ok((BYTES.length(&a.text(0)?) as f64).into())),
    ),
    func(
        "LOWER",
        Text,
        "text 要换成小写的文本",
        "把文本中的字母都换成小写。",
        Call::Each(|a| Ok(a.text(0)?.to_lowercase().into())),
    ),
    func(
        "MID",
        Text,
        "text 要取字符的文本|start_num 从第几个字符开始|num_chars 取几个字符",
        "从文本中指定的位置起，返回指定个数的字符。",
        Call::Each(|a| places::mid(a, UNITS)),
    ),
    func(
        "MIDB",
        Text,
        "text 要取字符的文本|start_num 从第几个字节开始，一个汉字算两个|num_bytes 取几个字节",
        "从文本中指定的位置起，返回指定字节数的字符。",
        Call::Each(|a| places::mid(a, BYTES)),
    ),
    func(
        "NUMBERSTRING",
        Text,
        "value 不小于 0 的数字|type 写法：1 为一百二十三，2 为壹佰贰拾叁，3 为一二三",
        "把数字写成中文数字。",
        Call::Each(numbers::chinese_number),
    )
    .with(HIDDEN),
    func(
        "NUMBERVALUE",
        Text,
        "text 表示数字的文本|[decimal_separator] 小数点用的字符，省略为 .|[group_separator] 千位分隔符用的字符，省略为 ,",
        "按指定的小数点和千位分隔符，把文本换成数字。",
        Call::Each(numbers::number_value),
    )
    .with(NEW),
    func(
        "PHONETIC",
        Text,
        "reference 单元格或区域",
        "返回文本的日文读音，没有读音时返回文本本身，几个单元格的连在一起。",
        Call::Mixed("r", join::phonetic),
    ),
    func(
        "PROPER",
        Text,
        "text 要转换的文本",
        "把每个单词的第一个字母换成大写，其余换成小写。",
        Call::Each(|a| Ok(capitalized(&a.text(0)?).into())),
    ),
    func(
        "REGEXEXTRACT",
        Text,
        "text 在哪个文本里找|pattern 正则表达式|[return_mode] 返回什么：0 或省略为第一处匹配，1 为所有匹配，2 为第一处匹配里各个括号的内容|[case_sensitivity] 0 或省略为区分大小写，1 为不区分",
        "按正则表达式从文本中取出匹配的部分。",
        Call::Mixed("vvvv", |_, vals| Val::from(on_args(vals, regex::extract))),
    )
    .with(NEW),
    func(
        "REGEXREPLACE",
        Text,
        "text 要修改的文本|pattern 正则表达式|replacement 换成的文本，$1、$2 代表各个括号匹配到的内容|[occurrence] 换第几处，0 或省略为全部，负数从后往前数|[case_sensitivity] 0 或省略为区分大小写，1 为不区分",
        "把文本中匹配正则表达式的部分换成新的文本。",
        Call::Each(regex::replace),
    )
    .with(NEW),
    func(
        "REGEXTEST",
        Text,
        "text 要检查的文本|pattern 正则表达式|[case_sensitivity] 0 或省略为区分大小写，1 为不区分",
        "判断文本中有没有匹配正则表达式的部分。",
        Call::Each(regex::test),
    )
    .with(NEW),
    func(
        "REPLACE",
        Text,
        "old_text 要修改的文本|start_num 从第几个字符开始换|num_chars 换掉几个字符|new_text 换成的文本",
        "把文本中指定位置的几个字符换成新的文本。",
        Call::Each(|a| places::replace(a, UNITS)),
    ),
    func(
        "REPLACEB",
        Text,
        "old_text 要修改的文本|start_num 从第几个字节开始换，一个汉字算两个|num_bytes 换掉几个字节|new_text 换成的文本",
        "把文本中指定位置的几个字节换成新的文本。",
        Call::Each(|a| places::replace(a, BYTES)),
    ),
    func(
        "REPT",
        Text,
        "text 要重复的文本|number_times 重复几次",
        "把文本重复指定的次数。",
        Call::Each(|a| {
            let (what, times) = (a.text(0)?, a.int(1)?);
            let fits = length(&what) as f64 * times <= MAX_TEXT as f64;
            if !(0.0..2_147_483_648.0).contains(&times) || !fits {
                return Err(CellError::Value);
            }
            let times = if what.is_empty() { 0 } else { times as usize };
            Ok(what.repeat(times).into())
        }),
    ),
    func(
        "RIGHT",
        Text,
        "text 要取字符的文本|[num_chars] 取几个字符，省略为 1",
        "从文本的最后一个字符起，返回指定个数的字符。",
        Call::Each(places::right),
    ),
    func(
        "RIGHTB",
        Text,
        "text 要取字符的文本|[num_bytes] 取几个字节，一个汉字算两个，省略为 1",
        "从文本的最后一个字符起，返回指定字节数的字符。",
        Call::Each(places::right_bytes),
    ),
    func(
        "RMB",
        Text,
        "number 要转换的数字|[decimals] 小数位数，省略为 2，负数舍入到小数点左边",
        "把数字写成人民币金额的文本，如 ¥1,234.50。",
        Call::Each(numbers::yuan),
    ),
    func(
        "SEARCH",
        Text,
        "find_text 要找的文本，可以用 ? 和 * 代表别的字符|within_text 在哪个文本里找|[start_num] 从第几个字符开始找，省略为 1",
        "返回一个文本在另一个文本中开始的位置，不区分大小写。",
        Call::Each(|a| places::search(a, UNITS)),
    ),
    func(
        "SEARCHB",
        Text,
        "find_text 要找的文本，? 代表一个单字节的字符，* 代表任意字符|within_text 在哪个文本里找|[start_num] 从第几个字节开始找，省略为 1",
        "返回一个文本在另一个文本中开始的字节位置，一个汉字算两个字节，不区分大小写。",
        Call::Each(|a| places::search(a, BYTES)),
    ),
    func(
        "SUBSTITUTE",
        Text,
        "text 要修改的文本|old_text 要换掉的文本|new_text 换成的文本|[instance_num] 只换第几处，省略时全部换",
        "把文本中的一段换成新的文本。",
        Call::Each(places::substitute),
    ),
    func(
        "T",
        Text,
        "value 要检查的值",
        "是文本就返回它，不是文本就返回空文本。",
        Call::Mixed("r", join::text_only),
    ),
    func(
        "TEXT",
        Text,
        "value 要写成文本的值|format_text 数字格式，如 \"0.00\"、\"yyyy年m月d日\"、\"[DBNum2]\"",
        "按数字格式把值写成文本。",
        Call::Each(formatted),
    ),
    func(
        "TEXTAFTER",
        Text,
        "text 要取的文本|delimiter 分隔符，可以给几个|[instance_num] 第几个分隔符，省略为 1，负数从后往前数|[match_mode] 0 或省略为区分大小写，1 为不区分|[match_end] 1 把文本末尾也当作分隔符，0 或省略为不当作|[if_not_found] 找不到时返回的值，省略为 #N/A",
        "返回分隔符之后的文本。",
        Call::Mixed("vrvvvv", |calc, a| split::part(calc, a, false)),
    )
    .with(NEW),
    func(
        "TEXTBEFORE",
        Text,
        "text 要取的文本|delimiter 分隔符，可以给几个|[instance_num] 第几个分隔符，省略为 1，负数从后往前数|[match_mode] 0 或省略为区分大小写，1 为不区分|[match_end] 1 把文本末尾也当作分隔符，0 或省略为不当作|[if_not_found] 找不到时返回的值，省略为 #N/A",
        "返回分隔符之前的文本。",
        Call::Mixed("vrvvvv", |calc, a| split::part(calc, a, true)),
    )
    .with(NEW),
    func(
        "TEXTJOIN",
        Text,
        "delimiter 放在中间的分隔符|ignore_empty 是否跳过空的，省略为 TRUE|text1 要连接的文本或区域|[text2] 更多要连接的文本或区域|...",
        "用分隔符把一串文本或区域里的文本连起来。",
        Call::Mixed("r", |calc, a| Val::from(join::text_join(calc, a))),
    )
    .with(NEW),
    func(
        "TEXTSPLIT",
        Text,
        "text 要拆分的文本|col_delimiter 分开各列的分隔符，可以给几个|[row_delimiter] 分开各行的分隔符，可以给几个|[ignore_empty] TRUE 跳过空的部分，FALSE 或省略为保留|[match_mode] 0 或省略为区分大小写，1 为不区分|[pad_with] 用什么补齐较短的行，省略为 #N/A",
        "用分隔符把文本拆成几列、几行。",
        Call::Mixed("vrrvvv", |calc, a| Val::from(split::split(calc, a))),
    )
    .with(NEW),
    func(
        "TRIM",
        Text,
        "text 要去掉空格的文本",
        "去掉文本前后的空格，词与词之间只留一个空格。",
        Call::Each(|a| {
            let from = a.text(0)?;
            let words: Vec<&str> = from.split(' ').filter(|word| !word.is_empty()).collect();
            Ok(words.join(" ").into())
        }),
    ),
    func(
        "UNICHAR",
        Text,
        "number 字符的 Unicode 编码，如 20013 为“中”",
        "返回 Unicode 编码所代表的字符。",
        Call::Each(width::unichar),
    )
    .with(NEW),
    func(
        "UNICODE",
        Text,
        "text 取第一个字符的文本",
        "返回文本第一个字符的 Unicode 编码。",
        Call::Each(|a| {
            let first = a.text(0)?.chars().next().ok_or(CellError::Value)?;
            Ok(f64::from(u32::from(first)).into())
        }),
    )
    .with(NEW),
    func(
        "UPPER",
        Text,
        "text 要换成大写的文本",
        "把文本中的字母都换成大写。",
        Call::Each(|a| Ok(a.text(0)?.chars().map(upper).collect::<String>().into())),
    ),
    func(
        "USDOLLAR",
        Text,
        "number 要转换的数字|[decimals] 小数位数，省略为 2，负数舍入到小数点左边",
        "把数字写成美元金额的文本，如 $1,234.50。",
        Call::Each(numbers::dollars),
    )
    .with(HIDDEN),
    func(
        "VALUE",
        Text,
        "text 表示数字、日期或时间的文本",
        "把表示数字的文本换成数字。",
        Call::Each(|a| match a.value(0) {
            Value::Bool(_) => Err(CellError::Value),
            _ => Ok(a.num(0)?.into()),
        }),
    ),
    func(
        "VALUETOTEXT",
        Text,
        "value 任何值|[format] 0 或省略为只写值，1 写成公式里的样子，文本带引号",
        "把值写成文本，错误值也写成它的名称。",
        Call::Each(|a| join::value_to_text(a.value(0), a.num_or(1, 0.0)?)),
    )
    .with(NEW),
    func(
        "WIDECHAR",
        Text,
        "text 要转换的文本",
        "把半角的字母、数字和符号换成全角。",
        Call::Each(|a| text(width::wide(&a.text(0)?))),
    ),
];

/// Text as a result: `#VALUE!` if it is too long for a cell.
pub(super) fn text(value: String) -> Res<Value> {
    if value.len() > MAX_TEXT && length(&value) > MAX_TEXT {
        return Err(CellError::Value);
    }
    Ok(Value::Text(value))
}

/// The length of text as Excel counts it: characters outside the basic
/// plane, such as emoji, count as two.
pub(super) fn length(text: &str) -> usize {
    UNITS.length(text)
}

/// Calls a function whose arguments are all single values but whose result
/// is not one.
fn on_args<T>(vals: &[Val], f: fn(&Args) -> Res<T>) -> Res<T> {
    let mut missing = 0;
    let values: Vec<Value> = vals
        .iter()
        .enumerate()
        .map(|(i, val)| match val {
            Val::V(value) => value.clone(),
            _ => {
                missing |= 1 << i.min(63);
                Value::Empty
            }
        })
        .collect();
    f(&Args::new(&values, missing))
}

/// A character in upper case. One that would become two, such as ß, stays,
/// since Excel goes character by character.
fn upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// PROPER: a letter is upper case if none comes right before it.
fn capitalized(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_word = false;
    for c in text.chars() {
        if in_word {
            out.extend(c.to_lowercase());
        } else {
            out.push(upper(c));
        }
        in_word = c.is_alphabetic();
    }
    out
}

/// TEXT.
fn formatted(a: &Args) -> Res<Value> {
    let value = match a.value(0) {
        Value::Error(error) => return Err(*error),
        Value::Text(text) => match number_in(text) {
            Some(n) => Value::Number(n),
            None => Value::Text(text.clone()),
        },
        Value::Empty => Value::Number(0.0),
        other => other.clone(),
    };
    let code = a.text(1)?;
    if code.is_empty() {
        // A format of nothing hides a number, but not its minus.
        return Ok(match value {
            Value::Number(n) if n < 0.0 => "-".into(),
            Value::Number(_) => "".into(),
            other => other.display().into(),
        });
    }
    text(crate::format::text_of(&value, &code).ok_or(CellError::Value)?)
}
