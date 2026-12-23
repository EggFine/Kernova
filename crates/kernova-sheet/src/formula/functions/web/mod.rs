//! Web: ENCODEURL, FILTERXML and WEBSERVICE.

mod xml;
mod xpath;

use super::{Args, Call, Category::*, Func, GOES_OUT, NEW, func};
use crate::formula::text_value::number_in;
use crate::formula::value::{Array, Res, Val, to_text};
use crate::{CellError, Value};
use std::fmt::Write;

pub(super) const FUNCS: &[Func] = &[
    func(
        "ENCODEURL",
        Web,
        "text 要编码的文本",
        "把文本编码成可以放进网址里的形式：字母、数字和 - . _ ~ 不变，其他字符写成 %XX。",
        Call::Each(|a| Ok(encode_url(&a.text(0)?).into())),
    )
    .with(NEW),
    func(
        "FILTERXML",
        Web,
        "xml 一段 XML 文本|xpath 要找的内容，写成 XPath，如 //书/@书名",
        "用 XPath 从 XML 文本里取出数据，找到几处就返回几行；XML 有误或找不到时返回 #VALUE!。",
        Call::Mixed("vv", |_, a| filter_xml(a).into()),
    )
    .with(NEW),
    func(
        "WEBSERVICE",
        Web,
        "url 网址，要以 http:// 或 https:// 开头",
        "从网址读取数据。Kernova 不会自己为公式上网，目前总是返回 #BLOCKED!。",
        Call::Each(web_service),
    )
    .with(NEW | GOES_OUT),
];

/// Text as it may stand in an address: everything but the characters RFC
/// 3986 leaves unreserved is written by its bytes in UTF-8.
fn encode_url(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn filter_xml(args: &[Val]) -> Res<Array> {
    let text = |i: usize| match args.get(i) {
        Some(Val::V(value)) => to_text(value),
        _ => Ok(String::new()),
    };
    let (source, path) = (text(0)?, text(1)?);
    let document = xml::Document::read(&source).ok_or(CellError::Value)?;
    let found = xpath::select(&document, &path).ok_or(CellError::Value)?;
    if found.is_empty() {
        return Err(CellError::Value);
    }
    let values = found
        .into_iter()
        .map(|node| {
            // Text that reads as a number or a date becomes one, as when
            // it is typed.
            let text = document.text(node);
            match number_in(&text) {
                Some(n) => Value::Number(n),
                None => Value::Text(text),
            }
        })
        .collect();
    Array::column(values)
}

/// The longest address WEBSERVICE takes, as in Excel.
const LONGEST_ADDRESS: usize = 2048;

/// Whether text is an address Excel would ask for data.
pub(super) fn is_web_address(url: &str, secure_only: bool) -> bool {
    let lower = url.to_ascii_lowercase();
    let host = match lower.strip_prefix("https://") {
        Some(host) => host,
        None if secure_only => return false,
        None => match lower.strip_prefix("http://") {
            Some(host) => host,
            None => return false,
        },
    };
    let host = host.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !host.contains(char::is_whitespace)
}

fn web_service(a: &Args) -> Res<Value> {
    let url = a.text(0)?;
    if url.chars().count() > LONGEST_ADDRESS || !is_web_address(&url, false) {
        return Err(CellError::Value);
    }
    Err(CellError::Blocked)
}
