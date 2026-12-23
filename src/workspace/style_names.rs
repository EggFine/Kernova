//! What the styles are called on screen.
//!
//! Word files name the built-in styles in English whatever the language, and
//! each Word shows them in its own. These are the names the Chinese Word
//! shows. A style that is not one of Word's shows the name it was given.

use gpui_kit::SharedString;
use kernova_document::Style;

/// The built-in styles that have no number, by their names in the file.
const NAMES: &[(&str, &str)] = &[
    ("Normal", "正文"),
    ("No Spacing", "无间隔"),
    ("Title", "标题"),
    ("Subtitle", "副标题"),
    ("Subtle Emphasis", "不明显强调"),
    ("Emphasis", "强调"),
    ("Intense Emphasis", "明显强调"),
    ("Strong", "要点"),
    ("Quote", "引用"),
    ("Intense Quote", "明显引用"),
    ("Subtle Reference", "不明显参考"),
    ("Intense Reference", "明显参考"),
    ("Book Title", "书籍标题"),
    ("List Paragraph", "列表段落"),
    ("TOC Heading", "TOC 标题"),
    ("Bibliography", "书目"),
    ("caption", "题注"),
    ("header", "页眉"),
    ("footer", "页脚"),
    ("page number", "页码"),
    ("line number", "行号"),
    ("footnote text", "脚注文本"),
    ("footnote reference", "脚注引用"),
    ("endnote text", "尾注文本"),
    ("endnote reference", "尾注引用"),
    ("annotation text", "批注文字"),
    ("annotation reference", "批注引用"),
    ("annotation subject", "批注主题"),
    ("Balloon Text", "批注框文本"),
    ("Body Text", "正文文本"),
    ("Body Text Indent", "正文文本缩进"),
    ("Body Text First Indent", "正文文本首行缩进"),
    ("Normal Indent", "正文缩进"),
    ("Block Text", "文本块"),
    ("Plain Text", "纯文本"),
    ("macro", "宏文本"),
    ("List", "列表"),
    ("List Bullet", "列表项目符号"),
    ("List Number", "列表编号"),
    ("List Continue", "列表接续"),
    ("table of figures", "图表目录"),
    ("table of authorities", "引文目录"),
    ("toa heading", "引文目录标题"),
    ("index heading", "索引标题"),
    ("Date", "日期"),
    ("Salutation", "称呼"),
    ("Closing", "结束语"),
    ("Signature", "签名"),
    ("E-mail Signature", "电子邮件签名"),
    ("Note Heading", "注释标题"),
    ("Message Header", "信息标题"),
    ("envelope address", "收信人地址"),
    ("envelope return", "寄信人地址"),
    ("Document Map", "文档结构图"),
    ("Normal (Web)", "普通(网站)"),
    ("HTML Preformatted", "HTML 预设格式"),
    ("HTML Address", "HTML 地址"),
    ("Hyperlink", "超链接"),
    ("FollowedHyperlink", "已访问的超链接"),
    ("Placeholder Text", "占位符文本"),
    // Kernova's own.
    ("Code Block", "代码"),
    ("Inline Code", "行内代码"),
    ("Horizontal Rule", "横线"),
];

/// Those of which there are several, each with its number after the name,
/// and the most there are.
const NUMBERED: &[(&str, &str, u8)] = &[
    ("heading", "标题", 9),
    ("toc", "TOC", 9),
    ("index", "索引", 9),
    ("Body Text", "正文文本", 3),
    ("Body Text Indent", "正文文本缩进", 3),
    ("Body Text First Indent", "正文文本首行缩进", 2),
    ("List", "列表", 5),
    ("List Bullet", "列表项目符号", 5),
    ("List Number", "列表编号", 5),
    ("List Continue", "列表接续", 5),
];

/// The name to show for the built-in style of a name, if it is one.
fn chinese_name(name: &str) -> Option<String> {
    let is = |known: &str, name: &str| known.eq_ignore_ascii_case(name);
    if let Some((_, shown)) = NAMES.iter().find(|(known, _)| is(known, name)) {
        return Some((*shown).to_owned());
    }
    let (stem, number) = name.rsplit_once(' ')?;
    let number = number.parse::<u8>().ok()?;
    let mut numbered = NUMBERED.iter();
    let (_, shown, _) = numbered.find(|(known, _, most)| is(known, stem) && number <= *most)?;
    Some(format!("{shown} {number}"))
}

/// Whether it is one of Word's own styles, or Kernova's, whose names stay.
pub(in crate::workspace) fn is_built_in(style: &Style) -> bool {
    chinese_name(style.name.trim()).is_some()
}

/// What a style is called on screen.
pub(in crate::workspace) fn style_title(style: &Style) -> SharedString {
    chinese_name(style.name.trim()).map_or_else(|| style.name.clone().into(), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{StyleId, Styles};

    #[test]
    fn built_in_styles_have_chinese_names() {
        let title = |name: &str| style_title(&Style::paragraph(StyleId::new("x"), name));
        for (name, shown) in [
            ("heading 1", "标题 1"),
            ("Heading 9", "标题 9"),
            ("Body Text", "正文文本"),
            ("Body Text 2", "正文文本 2"),
            ("List Bullet 3", "列表项目符号 3"),
            ("header", "页眉"),
            ("caption", "题注"),
            ("Subtitle", "副标题"),
            ("Intense Quote", "明显引用"),
            ("toc 2", "TOC 2"),
            // The names people give stay.
            ("heading 10", "heading 10"),
            ("我的样式", "我的样式"),
            ("List Bullet Red", "List Bullet Red"),
            ("Body", "Body"),
        ] {
            assert_eq!(title(name), shown, "{name}");
        }
        for style in Styles::builtin().iter() {
            let shown = style_title(style);
            assert!(!shown.is_ascii(), "{} shows as {shown}", style.name);
        }
    }
}
