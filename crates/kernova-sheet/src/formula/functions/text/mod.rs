//! 文本.

use super::criteria::Pattern;
use super::{Args, Call, Category::*, Func, NEW, func};
use crate::format::format_value;
use crate::formula::eval::{Calc, Item};
use crate::formula::text_value::number_in;
use crate::formula::value::{Res, Val, to_bool, to_text};
use crate::{CellError, Value};

/// The longest text a cell may hold, as in Excel.
pub(super) const MAX_TEXT: usize = 32_767;

pub(super) const FUNCS: &[Func] = &[
    func(
        "CONCAT",
        Text,
        "text1 要连接的文本或区域|[text2] 更多要连接的文本或区域|...",
        "把一串文本或区域里的文本连成一个。",
        Call::Mixed("r", |calc, a| {
            let mut out = String::new();
            let result = calc.go_through(a, &mut |item| {
                let (Item::Held(value) | Item::Given(value)) = item;
                out.push_str(&to_text(value)?);
                Ok(())
            });
            Val::from(result.and_then(|()| text(out)))
        }),
    )
    .with(NEW),
    func(
        "CONCATENATE",
        Text,
        "text1 要连接的文本|[text2] 更多要连接的文本|...",
        "把几个文本字符串连成一个。",
        Call::Each(|a| {
            let mut out = String::new();
            for i in 0..a.len() {
                out.push_str(&a.text(i)?);
            }
            text(out)
        }),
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
        Call::Each(|a| {
            let needle: Vec<char> = a.text(0)?.chars().collect();
            let (within, start) = search_in(a)?;
            (start..=within.len())
                .find(|&at| within[at..].starts_with(&needle))
                .map(|at| Value::Number((at + 1) as f64))
                .ok_or(CellError::Value)
        }),
    ),
    func(
        "LEFT",
        Text,
        "text 要取字符的文本|[num_chars] 取几个字符，省略为 1",
        "从文本的第一个字符起，返回指定个数的字符。",
        Call::Each(|a| {
            let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
            Ok(from.chars().take(count).collect::<String>().into())
        }),
    ),
    func(
        "LEN",
        Text,
        "text 要计算长度的文本",
        "返回文本中的字符个数。",
        Call::Each(|a| Ok((length(&a.text(0)?) as f64).into())),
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
        Call::Each(|a| {
            let from = a.text(0)?;
            let start = a.int(1)?;
            let count = count(a, 2, 0.0)?;
            if start < 1.0 {
                return Err(CellError::Value);
            }
            Ok(from
                .chars()
                .skip(start as usize - 1)
                .take(count)
                .collect::<String>()
                .into())
        }),
    ),
    func(
        "REPT",
        Text,
        "text 要重复的文本|number_times 重复几次",
        "把文本重复指定的次数。",
        Call::Each(|a| {
            let (what, times) = (a.text(0)?, a.int(1)?);
            if times < 0.0 || length(&what) as f64 * times > MAX_TEXT as f64 {
                return Err(CellError::Value);
            }
            Ok(what.repeat(times as usize).into())
        }),
    ),
    func(
        "RIGHT",
        Text,
        "text 要取字符的文本|[num_chars] 取几个字符，省略为 1",
        "从文本的最后一个字符起，返回指定个数的字符。",
        Call::Each(|a| {
            let (from, count) = (a.text(0)?, count(a, 1, 1.0)?);
            let skip = from.chars().count().saturating_sub(count);
            Ok(from.chars().skip(skip).collect::<String>().into())
        }),
    ),
    func(
        "SEARCH",
        Text,
        "find_text 要找的文本，可以用 ? 和 * 代表别的字符|within_text 在哪个文本里找|[start_num] 从第几个字符开始找，省略为 1",
        "返回一个文本在另一个文本中开始的位置，不区分大小写。",
        Call::Each(|a| {
            let pattern = Pattern::new(&a.text(0)?);
            let (within, start) = search_in(a)?;
            pattern
                .find(&within, start)
                .map(|at| Value::Number((at + 1) as f64))
                .ok_or(CellError::Value)
        }),
    ),
    func(
        "SUBSTITUTE",
        Text,
        "text 要修改的文本|old_text 要换掉的文本|new_text 换成的文本|[instance_num] 只换第几处，省略时全部换",
        "把文本中的一段换成新的文本。",
        Call::Each(substitute),
    ),
    func(
        "TEXT",
        Text,
        "value 要写成文本的值|format_text 数字格式，如 \"0.00\"、\"yyyy年m月d日\"",
        "按数字格式把值写成文本。",
        Call::Each(|a| {
            let value = match a.value(0) {
                Value::Error(error) => return Err(*error),
                Value::Text(text) => match number_in(text) {
                    Some(n) => Value::Number(n),
                    None => Value::Text(text.clone()),
                },
                Value::Empty => Value::Number(0.0),
                other => other.clone(),
            };
            text(format_value(&value, &a.text(1)?))
        }),
    ),
    func(
        "TEXTJOIN",
        Text,
        "delimiter 放在中间的分隔符|ignore_empty 是否跳过空的，省略为 TRUE|text1 要连接的文本或区域|[text2] 更多要连接的文本或区域|...",
        "用分隔符把一串文本或区域里的文本连起来。",
        Call::Mixed("r", |calc, a| Val::from(text_join(calc, a))),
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
        "UPPER",
        Text,
        "text 要换成大写的文本",
        "把文本中的字母都换成大写。",
        Call::Each(|a| Ok(a.text(0)?.to_uppercase().into())),
    ),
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
    text.chars().map(char::len_utf16).sum()
}

/// How many characters an argument asks for.
fn count(a: &Args, i: usize, default: f64) -> Res<usize> {
    let count = a.int_or(i, default)?;
    if count < 0.0 {
        return Err(CellError::Value);
    }
    Ok(count.min(MAX_TEXT as f64) as usize)
}

/// The text FIND and SEARCH look in, and where they start, from 0.
fn search_in(a: &Args) -> Res<(Vec<char>, usize)> {
    let within: Vec<char> = a.text(1)?.chars().collect();
    let start = a.int_or(2, 1.0)?;
    if start < 1.0 || start > within.len() as f64 + 1.0 {
        return Err(CellError::Value);
    }
    Ok((within, start as usize - 1))
}

fn substitute(a: &Args) -> Res<Value> {
    let (from, old, new) = (a.text(0)?, a.text(1)?, a.text(2)?);
    if old.is_empty() {
        return Ok(from.into());
    }
    if a.len() < 4 {
        return text(from.replace(&old, &new));
    }
    let instance = a.int(3)?;
    if instance < 1.0 {
        return Err(CellError::Value);
    }
    match from.match_indices(&old).nth(instance as usize - 1) {
        Some((at, _)) => text(format!("{}{new}{}", &from[..at], &from[at + old.len()..])),
        None => Ok(from.into()),
    }
}

fn text_join(calc: &mut Calc, args: &[Val]) -> Res<Value> {
    // The delimiters may be several, used in turn.
    let mut delimiters = Vec::new();
    let array = calc.array(&args[0])?;
    for value in array.values() {
        delimiters.push(to_text(value)?);
    }
    let ignore_empty = match &args[1] {
        Val::Missing => true,
        other => to_bool(&calc.single(other.clone()))?,
    };
    let mut out = String::new();
    let mut count = 0;
    let mut add = |part: &str| {
        if ignore_empty && part.is_empty() {
            return;
        }
        if count > 0 {
            out.push_str(&delimiters[(count - 1) % delimiters.len()]);
        }
        out.push_str(part);
        count += 1;
    };
    for arg in &args[2..] {
        if arg.is_many() && !matches!(arg, Val::Areas(_)) {
            // Empty cells count too, unless they are to be passed over.
            let array = calc.array(arg)?;
            if array.rest_count() > MAX_TEXT && !ignore_empty {
                return Err(CellError::Value);
            }
            if ignore_empty {
                for value in array.held_values() {
                    add(&to_text(value)?);
                }
            } else {
                for value in array.values() {
                    add(&to_text(value)?);
                }
            }
        } else {
            add(&to_text(&calc.single(arg.clone()))?);
        }
    }
    text(out)
}
