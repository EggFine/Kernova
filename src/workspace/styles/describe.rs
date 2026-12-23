//! What a style says, in words.

use crate::colours;
use crate::workspace::paragraph::number_text;
use crate::workspace::ribbon::size_label;
use crate::workspace::style_names::style_title;
use kernova_document::{
    Alignment, Document, LineSpacing, ParagraphProps, RunProps, Style, StyleId, StyleKind,
    VerticalAlign,
};
use kernova_editor::fonts::display_name;
use kernova_editor::layout::DEFAULT_FONT_SIZE_PT;

/// What a style says of its own, over the one it is based on: `基于“正文”：
/// 18 磅，加粗，段前 12 磅`.
pub(super) fn describe(doc: &Document, style: &Style) -> String {
    let base = style.based_on.as_ref();
    let base = base.and_then(|base| doc.styles().get(base));
    let base_title = base.map(style_title);
    let mut said = of_text(doc, &style.run);
    if style.kind == StyleKind::Paragraph {
        // Indents are counted in characters of the text the style makes.
        let size = style.run.font_size.or_else(|| {
            let base = style.based_on.as_ref()?;
            doc.styles().resolve_paragraph(base).run.font_size
        });
        let width = size.unwrap_or(DEFAULT_FONT_SIZE_PT);
        said.extend(of_paragraphs(&style.paragraph, width));
    }
    let said = said.join("，");
    match (base_title, said.is_empty()) {
        (Some(base), true) => format!("和“{base}”一样"),
        (Some(base), false) => format!("基于“{base}”：{said}"),
        (None, true) => "没有设置格式".to_owned(),
        (None, false) => said,
    }
}

/// The styles a paragraph style leads to: what comes after it.
pub(super) fn next_title(doc: &Document, style: &Style) -> Option<String> {
    let next = style.next.as_ref().filter(|next| **next != style.id)?;
    let next = doc.styles().get(next)?;
    Some(style_title(next).to_string())
}

/// The settings of text, one by one.
pub(in crate::workspace) fn of_text(doc: &Document, run: &RunProps) -> Vec<String> {
    let mut said = Vec::new();
    let font = |font: &Option<String>| {
        let font = font.as_deref()?;
        Some(display_name(doc.theme().fonts.resolve(font)).to_owned())
    };
    let fonts = (font(&run.font_family_east_asia), font(&run.font_family));
    match fonts {
        (Some(chinese), Some(latin)) if chinese == latin => said.push(chinese),
        (chinese, latin) => {
            said.extend(chinese.map(|font| format!("中文 {font}")));
            said.extend(latin.map(|font| format!("西文 {font}")));
        }
    }
    said.extend(run.font_size.map(|size| format!("{} 磅", size_label(size))));
    let mut flag = |value: Option<bool>, on: &str, off: &str| {
        said.extend(value.map(|value| if value { on } else { off }.to_owned()));
    };
    flag(run.bold, "加粗", "不加粗");
    flag(run.italic, "倾斜", "不倾斜");
    flag(run.underline, "下划线", "无下划线");
    flag(run.strikethrough, "删除线", "无删除线");
    let align = run.vertical_align.map(|align| match align {
        VerticalAlign::Baseline => "不升不降",
        VerticalAlign::Superscript => "上标",
        VerticalAlign::Subscript => "下标",
    });
    said.extend(align.map(str::to_owned));
    let color = |color| colours::name(color);
    said.extend(run.color.map(|it| format!("字体颜色 {}", color(it))));
    said.extend(run.highlight.map(|it| format!("突出显示 {}", color(it))));
    said
}

/// The settings of a paragraph, whose characters are `width` points wide.
pub(in crate::workspace) fn of_paragraphs(props: &ParagraphProps, width: f32) -> Vec<String> {
    let mut said = Vec::new();
    let align = props.alignment.map(|align| match align {
        Alignment::Left => "左对齐",
        Alignment::Center => "居中",
        Alignment::Right => "右对齐",
        Alignment::Justify => "两端对齐",
    });
    said.extend(align.map(str::to_owned));
    let chars = |points: f32| number_text(points / width);
    let first = props.first_line_indent.unwrap_or(0.);
    // The first line of a hanging indent starts where Word's 左侧 is.
    let left = props.indent_left.map(|left| left + first.min(0.));
    said.extend(left.map(|left| format!("左缩进 {} 字符", chars(left))));
    said.extend((props.indent_right).map(|right| format!("右缩进 {} 字符", chars(right))));
    said.extend(props.first_line_indent.map(|first| match first {
        first if first > 0. => format!("首行缩进 {} 字符", chars(first)),
        first if first < 0. => format!("悬挂缩进 {} 字符", chars(-first)),
        _ => "首行不缩进".to_owned(),
    }));
    let points = |name: &str, value: Option<f32>| {
        value.map(|value| format!("{name} {} 磅", number_text(value)))
    };
    said.extend(points("段前", props.space_before));
    said.extend(points("段后", props.space_after));
    said.extend(props.line_spacing.map(|spacing| match spacing {
        LineSpacing::Multiple(1.) => "单倍行距".to_owned(),
        LineSpacing::Multiple(lines) => format!("{} 倍行距", number_text(lines)),
        LineSpacing::Exact(points) => format!("行距固定 {} 磅", number_text(points)),
        LineSpacing::AtLeast(points) => format!("行距最小 {} 磅", number_text(points)),
    }));
    let mut flag = |value: Option<bool>, on: &str, off: &str| {
        said.extend(value.map(|value| if value { on } else { off }.to_owned()));
    };
    flag(props.widow_control, "孤行控制", "不控制孤行");
    flag(props.keep_with_next, "与下段同页", "不与下段同页");
    flag(props.keep_lines, "段中不分页", "段中可分页");
    flag(props.page_break_before, "段前分页", "段前不分页");
    said
}

/// The name a new style starts with, as Word gives them: the first of 样式
/// 1, 样式 2 and so on that is free.
pub(super) fn new_name(doc: &Document) -> String {
    let names = (1..).map(|number| format!("样式 {number}"));
    let mut free = names.filter(|name| taken_by(doc, name, None).is_none());
    free.next().unwrap_or_default()
}

/// The style that has a name already, on screen or in the file, other than
/// `own`: names differ by more than the case of their letters.
pub(super) fn taken_by(doc: &Document, name: &str, own: Option<&StyleId>) -> Option<StyleId> {
    let name = name.trim().to_lowercase();
    let is_it = |style: &&Style| {
        Some(&style.id) != own
            && (style.name.trim().to_lowercase() == name
                || style_title(style).to_lowercase() == name)
    };
    doc.styles()
        .iter()
        .find(is_it)
        .map(|style| style.id.clone())
}
