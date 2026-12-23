//! What a tracked change did, in words.

use crate::workspace::style_names::style_title;
use crate::workspace::styles::describe::{of_paragraphs, of_text};
use kernova_document::{
    Alignment, Document, IMAGE_CHAR, LineSpacing, ListKind, ListRef, Paragraph, ParagraphFormat,
    ParagraphProps, RunProps, StyleId, TrackedChange, TrackedKind,
};
use kernova_editor::layout::DEFAULT_FONT_SIZE_PT;
use kernova_mcp::tools::rows_of_change;

/// How much of the text that was put in or taken out is said.
const MOST: usize = 60;

/// What a change did: `插入了“第二版”`, `设置了格式：加粗，18 磅`.
pub(crate) fn describe(doc: &Document, change: &TrackedChange) -> String {
    match change.kind {
        TrackedKind::Inserted => format!("插入了{}", what(doc, change)),
        TrackedKind::Deleted => format!("删除了{}", what(doc, change)),
        TrackedKind::MovedAway => format!("已移动{}，原来在这里", what(doc, change)),
        TrackedKind::MovedHere => format!("已移动{}到这里", what(doc, change)),
        TrackedKind::Formatted => formatted("设置了格式", text_formats(doc, change)),
        TrackedKind::ParagraphFormatted => {
            formatted("设置了段落格式", paragraph_formats(doc, change))
        }
    }
}

/// Who had put the text in that a change took out, if that was not the one
/// who did.
pub(super) fn put_in_by(doc: &Document, change: &TrackedChange) -> Option<String> {
    if !matches!(change.kind, TrackedKind::Deleted | TrackedKind::MovedAway) {
        return None;
    }
    let mut runs = runs_of(doc, change).into_iter();
    let (_, props, _) = runs.next()?;
    let by = &props.inserted()?.by.author;
    (*by != change.by.author).then(|| format!("这段文字是{}插入的", by.name()))
}

fn formatted(done: &str, formats: Vec<String>) -> String {
    match formats.is_empty() {
        true => done.to_owned(),
        false => format!("{done}：{}", formats.join("，")),
    }
}

/// The paragraphs a change is on, each with the part of its text.
fn paragraphs_of<'a>(
    doc: &'a Document,
    change: &TrackedChange,
) -> Vec<(&'a Paragraph, std::ops::Range<usize>)> {
    let (start, end) = (change.range.start, change.range.end);
    let story = doc.story_of(start.block);
    let blocks = story.and_then(|story| doc.story(story)).unwrap_or_default();
    let first = blocks.iter().position(|block| block.id == start.block);
    let mut paragraphs = Vec::new();
    for block in &blocks[first.unwrap_or(blocks.len())..] {
        if let Some(paragraph) = block.as_paragraph() {
            let from = if block.id == start.block {
                start.offset
            } else {
                0
            };
            let to = match block.id == end.block {
                true => end.offset,
                false => paragraph.len(),
            };
            paragraphs.push((paragraph, from..to));
        }
        if block.id == end.block {
            break;
        }
    }
    paragraphs
}

/// The stretches of text of one look that a change is on.
fn runs_of<'a>(
    doc: &'a Document,
    change: &TrackedChange,
) -> Vec<(&'a Paragraph, &'a RunProps, &'a str)> {
    let mut found = Vec::new();
    for (paragraph, range) in paragraphs_of(doc, change) {
        let mut at = 0;
        for run in &paragraph.runs {
            let own = at..at + run.text.len();
            at = own.end;
            let (from, to) = (own.start.max(range.start), own.end.min(range.end));
            if from < to {
                let text = &run.text[from - own.start..to - own.start];
                found.push((paragraph, &run.props, text));
            }
        }
    }
    found
}

/// The text a change is on, in quotes, or what else is there.
fn what(doc: &Document, change: &TrackedChange) -> String {
    match rows_of_change(doc, change) {
        Some((rows, true)) => return format!("一张表格（{rows} 行）"),
        Some((rows, false)) => return format!("表格的 {rows} 行"),
        None => {}
    }
    let mut text = String::new();
    let mut last: Option<*const Paragraph> = None;
    let mut pictures = 0;
    for (paragraph, props, part) in runs_of(doc, change) {
        if last.is_some_and(|last| !std::ptr::eq(last, paragraph)) {
            text.push(' ');
        }
        last = Some(paragraph);
        match props.image {
            Some(_) => {
                pictures += part.matches(IMAGE_CHAR).count();
                text.push_str(&part.replace(IMAGE_CHAR, "[图片]"));
            }
            None => text.push_str(part),
        }
    }
    let said = text.trim();
    let is_only_pictures = pictures > 0 && said == "[图片]".repeat(pictures);
    match said {
        "" if text.is_empty() => "分段".to_owned(),
        "" => "空格".to_owned(),
        _ if is_only_pictures && pictures == 1 => "图片".to_owned(),
        _ if is_only_pictures => format!(" {pictures} 张图片"),
        said if said.chars().count() > MOST => {
            let start: String = said.chars().take(MOST).collect();
            format!("“{}……”", start.trim_end())
        }
        said => format!("“{said}”"),
    }
}

/// What about its text is not as it was.
fn text_formats(doc: &Document, change: &TrackedChange) -> Vec<String> {
    let mut said = Vec::new();
    for (paragraph, props, _) in runs_of(doc, change) {
        let Some(was) = props.formatted() else {
            continue;
        };
        add(&mut said, text_changes(doc, paragraph, &was.props, props));
    }
    said
}

fn add(said: &mut Vec<String>, more: Vec<String>) {
    for more in more {
        if !said.contains(&more) {
            said.push(more);
        }
    }
}

fn style_named(doc: &Document, id: &StyleId) -> String {
    let style = doc.styles().get(id);
    style.map_or_else(
        || id.as_str().to_owned(),
        |style| style_title(style).to_string(),
    )
}

/// What is set otherwise on text, and what of that shows.
fn text_changes(
    doc: &Document,
    paragraph: &Paragraph,
    was: &RunProps,
    now: &RunProps,
) -> Vec<String> {
    let before = doc.effective_run_props(paragraph, was);
    let after = doc.effective_run_props(paragraph, now);
    let mut said = Vec::new();
    if was.style != now.style {
        said.push(match &now.style {
            Some(style) => format!("样式“{}”", style_named(doc, style)),
            None => "去掉字符样式".to_owned(),
        });
    }
    let of_letters = RunProps {
        font_family_east_asia: changed(
            was.font_family_east_asia != now.font_family_east_asia,
            &before.font_family_east_asia,
            &after.font_family_east_asia,
        ),
        font_family: changed(
            was.font_family != now.font_family,
            &before.font_family,
            &after.font_family,
        ),
        font_size: changed(
            was.font_size != now.font_size,
            &before.font_size,
            &after.font_size,
        ),
        ..RunProps::default()
    };
    said.extend(of_text(doc, &of_letters));
    let flags = [
        (was.bold != now.bold, before.bold, after.bold, "加粗"),
        (
            was.italic != now.italic,
            before.italic,
            after.italic,
            "倾斜",
        ),
        (
            was.underline != now.underline,
            before.underline,
            after.underline,
            "下划线",
        ),
        (
            was.strikethrough != now.strikethrough,
            before.strikethrough,
            after.strikethrough,
            "删除线",
        ),
    ];
    for (is_set, before, after, name) in flags {
        match (before == Some(true), after == Some(true)) {
            (false, true) if is_set => said.push(name.to_owned()),
            (true, false) if is_set => said.push(format!("取消{name}")),
            _ => {}
        }
    }
    let of_rest = RunProps {
        vertical_align: changed(
            was.vertical_align != now.vertical_align,
            &before.vertical_align,
            &after.vertical_align,
        ),
        color: changed(was.color != now.color, &before.color, &after.color),
        highlight: changed(
            was.highlight != now.highlight,
            &before.highlight,
            &after.highlight,
        ),
        ..RunProps::default()
    };
    said.extend(of_text(doc, &of_rest));
    if before.color.is_some() && after.color.is_none() {
        said.push("字体颜色 自动".to_owned());
    }
    if before.highlight.is_some() && after.highlight.is_none() {
        said.push("取消突出显示".to_owned());
    }
    said
}

/// What a setting is now, if it was set and is not what it was.
fn changed<T: Clone + PartialEq>(is_set: bool, before: &Option<T>, after: &Option<T>) -> Option<T> {
    after.clone().filter(|_| is_set && before != after)
}

/// What about its paragraphs is not as it was.
fn paragraph_formats(doc: &Document, change: &TrackedChange) -> Vec<String> {
    let mut said = Vec::new();
    for (paragraph, _) in paragraphs_of(doc, change) {
        if let Some(was) = paragraph.formatted() {
            add(&mut said, paragraph_changes(doc, paragraph, &was.format));
        }
    }
    said
}

fn paragraph_changes(doc: &Document, now: &Paragraph, was: &ParagraphFormat) -> Vec<String> {
    let mut said = Vec::new();
    if was.style != now.style {
        said.push(format!("样式“{}”", style_named(doc, &now.style)));
    }
    said.extend(list_change(doc, was.list, now.list));
    let mut before = doc.styles().resolve_paragraph(&was.style).paragraph;
    before.merge(&was.props);
    let after = doc.effective_paragraph_props(now);
    // What a style brings with it goes without saying.
    let (was, set) = (&was.props, &now.props);
    fn value<T: Copy + PartialEq>(
        is_set: bool,
        before: Option<T>,
        after: Option<T>,
        usual: T,
    ) -> Option<T> {
        let (before, after) = (before.unwrap_or(usual), after.unwrap_or(usual));
        (is_set && before != after).then_some(after)
    }
    macro_rules! value {
        ($name:ident, $usual:expr) => {
            value(was.$name != set.$name, before.$name, after.$name, $usual)
        };
    }
    let mut changes = ParagraphProps {
        alignment: value!(alignment, Alignment::Left),
        indent_left: value!(indent_left, 0.),
        indent_right: value!(indent_right, 0.),
        first_line_indent: value!(first_line_indent, 0.),
        space_before: value!(space_before, 0.),
        space_after: value!(space_after, 0.),
        line_spacing: value!(line_spacing, LineSpacing::Multiple(1.)),
        page_break_before: value!(page_break_before, false),
        keep_with_next: value!(keep_with_next, false),
        keep_lines: value!(keep_lines, false),
        widow_control: value!(widow_control, false),
    };
    if let (Some(left), None) = (&mut changes.indent_left, changes.first_line_indent) {
        // It is counted from where the first line hangs out to.
        *left += after.first_line_indent.unwrap_or(0.).min(0.);
    }
    let size = doc.styles().resolve_paragraph(&now.style).run.font_size;
    said.extend(of_paragraphs(
        &changes,
        size.unwrap_or(DEFAULT_FONT_SIZE_PT),
    ));
    said
}

fn list_change(doc: &Document, was: Option<ListRef>, now: Option<ListRef>) -> Option<String> {
    let kind = |list: ListRef| match doc.list(list.list).map(|list| list.kind) {
        Some(ListKind::Ordered) => "编号",
        _ => "项目符号",
    };
    match (was, now) {
        (None, Some(now)) => Some(format!("加上{}", kind(now))),
        (Some(was), None) => Some(format!("去掉{}", kind(was))),
        (Some(was), Some(now)) if kind(was) != kind(now) => Some(format!("改成{}", kind(now))),
        (Some(was), Some(now)) if was.level != now.level => {
            Some(format!("列表第 {} 级", now.level + 1))
        }
        (Some(was), Some(now)) if was.list != now.list => Some("换到另一个列表".to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Moment, Origin, Position, Range, Stamp, VerticalAlign};

    fn by(name: &str) -> Stamp {
        let at: Moment = "2026-12-01T09:30:00+08:00".parse().unwrap();
        Stamp::new(name, at)
    }

    /// What is said of the changes that an edit of `第一行` and `第二行`
    /// makes.
    fn said(
        f: impl FnOnce(&mut kernova_document::Tx<'_>, &[kernova_document::BlockId]),
    ) -> Vec<String> {
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("第一行"));
        builder.push(Paragraph::with_text("第二行"));
        let mut doc = builder.build();
        doc.edit(Origin::User, |tx| {
            tx.update_settings(|settings| settings.track_changes = true)
        })
        .unwrap();
        let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
        doc.edit_by(Origin::User, by("张三"), |tx| {
            f(tx, &blocks);
            Ok(())
        })
        .unwrap();
        let changes = doc.tracked_changes();
        changes
            .iter()
            .map(|change| describe(&doc, change))
            .collect()
    }

    fn part(block: kernova_document::BlockId, from: usize, to: usize) -> Range {
        Range::new(Position::new(block, from), Position::new(block, to))
    }

    #[test]
    fn text_put_in_and_taken_out_is_quoted() {
        let inserted = said(|tx, blocks| {
            tx.insert_text(Position::new(blocks[0], 3), "一二").unwrap();
        });
        assert_eq!(inserted, ["插入了“一二”"]);
        let deleted = said(|tx, blocks| {
            tx.delete(Range::new(
                Position::new(blocks[0], 3),
                Position::new(blocks[1], 3),
            ))
            .unwrap();
        });
        assert_eq!(deleted, ["删除了“一行 第”"]);
        let long = "字".repeat(MOST + 1);
        let long = said(|tx, blocks| {
            tx.insert_text(Position::new(blocks[0], 3), &long).unwrap();
        });
        assert_eq!(long, [format!("插入了“{}……”", "字".repeat(MOST))]);
        let split = said(|tx, blocks| {
            tx.split_block(Position::new(blocks[0], 3)).unwrap();
        });
        assert_eq!(split, ["插入了分段"]);
    }

    #[test]
    fn what_text_was_formatted_as_is_named() {
        let formatted = said(|tx, blocks| {
            tx.format_text(part(blocks[0], 0, 9), |props| {
                props.bold = Some(true);
                props.font_size = Some(18.);
                props.vertical_align = Some(VerticalAlign::Superscript);
            })
            .unwrap();
        });
        assert_eq!(formatted, ["设置了格式：18 磅，加粗，上标"]);
    }

    #[test]
    fn what_a_paragraph_was_formatted_as_is_named() {
        let formatted = said(|tx, blocks| {
            tx.update_paragraph(blocks[0], |paragraph| {
                paragraph.props.alignment = Some(Alignment::Center);
                paragraph.props.space_before = Some(12.);
            })
            .unwrap();
        });
        assert_eq!(formatted, ["设置了段落格式：居中，段前 12 磅"]);
        let styled = said(|tx, blocks| {
            tx.set_paragraph_style(blocks[0], StyleId::heading(1))
                .unwrap();
        });
        assert_eq!(styled, ["设置了段落格式：样式“标题 1”"]);
    }
}
