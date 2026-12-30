//! Toolbar edits are byte ranges in the original buffer. Each replacement
//! is one undo operation and leaves the intended text selected.
use gpui_kit::component::input::{Rope, RopeExt as _};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Bold,
    Italic,
    Strike,
    Inline,
    Heading(u8),
    Quote,
    List,
    Ordered,
    Task,
    Link,
    Picture,
    Fence,
    Rule,
    Table,
}

pub(super) struct Change {
    pub at: Range<usize>,
    pub value: String,
    pub select: Range<usize>,
}

impl Change {
    pub(super) fn wrap(at: Range<usize>, left: &str, middle: &str, right: &str) -> Self {
        let from = at.start + left.len();
        Self {
            at,
            value: format!("{left}{middle}{right}"),
            select: from..from + middle.len(),
        }
    }
}

fn heading(line: &str) -> usize {
    let n = line.len() - line.trim_start_matches('#').len();
    if (1..=6).contains(&n) && line[n..].starts_with(' ') {
        n + 1
    } else {
        0
    }
}

fn marker(line: &str) -> Option<(Mark, usize)> {
    if ["- ", "* ", "+ "]
        .iter()
        .any(|prefix| line.starts_with(prefix))
    {
        if matches!(line.get(2..6), Some("[ ] " | "[x] " | "[X] ")) {
            return Some((Mark::Task, 6));
        }
        return Some((Mark::List, 2));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && matches!(line.get(digits..digits + 2), Some(". " | ") ")) {
        return Some((Mark::Ordered, digits + 2));
    }
    None
}

/// The first editable character of a displayed block. A cursor brought
/// across from column zero must not insert before a hidden heading marker.
pub(super) fn writing_prefix(line: &str) -> usize {
    let mut rest = line;
    while let Some(inner) = rest.strip_prefix("> ") {
        rest = inner;
    }
    let skip = heading(rest);
    if skip != 0 {
        return line.len() - rest.len() + skip;
    }
    let item = rest.trim_start_matches([' ', '\t']);
    if let Some((_, n)) = marker(item) {
        return line.len() - item.len() + n;
    }
    line.len() - rest.len()
}

/// Add a matching marker on Enter, or finish a list on a blank item.
/// Do not turn an example inside a fenced block into an actual list.
pub(super) fn continuation(
    line: &str,
    cursor: usize,
    literal: impl FnOnce(usize) -> bool,
) -> Option<Change> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let (mark, n) = marker(body).or_else(|| body.starts_with("> ").then_some((Mark::Quote, 2)))?;
    if literal(cursor - body.len()) {
        return None;
    }
    if body[n..].trim().is_empty() {
        return Some(Change::wrap(cursor - line.len()..cursor, "", "", ""));
    }
    let next = match mark {
        Mark::Task => format!("{}[ ] ", &body[..2]),
        Mark::Ordered => format!(
            "{}{}",
            body[..n - 2].parse::<u32>().ok()? + 1,
            &body[n - 2..n]
        ),
        _ => body[..n].to_owned(),
    };
    Some(Change::wrap(
        cursor..cursor,
        &format!("\n{indent}{next}"),
        "",
        "",
    ))
}

fn tick_count(s: &str) -> usize {
    s.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1
}

/// A command can inspect full selected lines, inline delimiters and up to
/// two preceding line breaks. Keep offsets absolute for replace and undo.
pub(super) fn change_in(text: &Rope, at: Range<usize>, mark: Mark) -> Change {
    let first = text.offset_to_point(at.start).row;
    let last = text.offset_to_point(at.end).row;
    let start = text.line_start_offset(first.saturating_sub(2));
    let end = text.line_start_offset(last + 1);
    let lines = text.slice(start..end).to_string();
    let mut edit = change(&lines, at.start - start..at.end - start, mark);
    edit.at = edit.at.start + start..edit.at.end + start;
    edit.select = edit.select.start + start..edit.select.end + start;
    edit
}

fn change(text: &str, mut at: Range<usize>, mark: Mark) -> Change {
    let selected = &text[at.clone()];
    match mark {
        Mark::Bold | Mark::Italic | Mark::Strike | Mark::Inline => {
            let dynamic;
            let token = match mark {
                Mark::Bold => "**",
                Mark::Italic => "*",
                Mark::Strike => "~~",
                _ => {
                    dynamic = "`".repeat(tick_count(selected));
                    &dynamic
                }
            };
            if text[..at.start].ends_with(token)
                && text[at.end..].starts_with(token)
                && !(mark == Mark::Italic
                    && text[..at.start].ends_with("**")
                    && !text[..at.start].ends_with("***"))
            {
                at.start -= token.len();
                at.end += token.len();
                return Change::wrap(at, "", selected, "");
            }
            if selected.len() > token.len() * 2
                && selected.starts_with(token)
                && selected.ends_with(token)
                && !(mark == Mark::Italic && selected.starts_with("**"))
            {
                return Change::wrap(
                    at,
                    "",
                    &selected[token.len()..selected.len() - token.len()],
                    "",
                );
            }
            if selected.is_empty() {
                let demo = match mark {
                    Mark::Bold => "粗体",
                    Mark::Italic => "斜体",
                    Mark::Strike => "删除线",
                    _ => "代码",
                };
                return Change::wrap(at, token, demo, token);
            }
            if mark == Mark::Inline {
                let pad = if selected.starts_with('`')
                    || selected.ends_with('`')
                    || (selected.starts_with(' ') && selected.ends_with(' '))
                {
                    " "
                } else {
                    ""
                };
                return Change::wrap(
                    at,
                    &format!("{token}{pad}"),
                    selected,
                    &format!("{pad}{token}"),
                );
            }
            let inner = selected.trim();
            if inner.is_empty() {
                return Change::wrap(at, "", selected, "");
            }
            at.start += selected.len() - selected.trim_start().len();
            at.end -= selected.len() - selected.trim_end().len();
            Change::wrap(at, token, inner, token)
        }
        Mark::Link | Mark::Picture => {
            let start = if mark == Mark::Picture { "![" } else { "[" };
            let label = if selected.is_empty() {
                if mark == Mark::Picture {
                    "图片说明"
                } else {
                    "链接文字"
                }
            } else {
                selected
            };
            let label = label
                .replace('\\', "\\\\")
                .replace(']', "\\]")
                .replace('[', "\\[");
            let url = if mark == Mark::Picture {
                "image.png"
            } else {
                "https://"
            };
            Change::wrap(at, &format!("{start}{label}]("), url, ")")
        }
        Mark::Fence | Mark::Rule | Mark::Table => {
            let prefix = &text[..at.start];
            let before = if prefix.is_empty() || prefix.ends_with("\n\n") {
                ""
            } else if prefix.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            let after = if at.end == text.len() || text[at.end..].starts_with('\n') {
                ""
            } else {
                "\n\n"
            };
            match mark {
                Mark::Table => {
                    let name = if selected.is_empty() {
                        "列一".to_owned()
                    } else {
                        selected.replace('|', "\\|").replace('\n', "<br>")
                    };
                    Change::wrap(
                        at,
                        &format!("{before}| "),
                        &name,
                        &format!(" | 列二 |\n| --- | --- |\n| 内容 | 内容 |{after}"),
                    )
                }
                Mark::Rule => Change::wrap(at, &format!("{before}---\n"), selected, after),
                _ => {
                    let fence = "`".repeat(tick_count(selected).max(3));
                    let code = if selected.is_empty() {
                        "代码"
                    } else {
                        selected
                    };
                    let lf = if code.ends_with('\n') { "" } else { "\n" };
                    Change::wrap(
                        at,
                        &format!("{before}{fence}\n"),
                        code,
                        &format!("{lf}{fence}{after}"),
                    )
                }
            }
        }
        _ => {
            let begin = text[..at.start].rfind('\n').map_or(0, |p| p + 1);
            let end = if selected.ends_with('\n') {
                at.end - 1
            } else {
                at.end + text[at.end..].find('\n').unwrap_or(text.len() - at.end)
            };
            let lines = &text[begin..end];
            let tag = match mark {
                Mark::Heading(n) => format!("{} ", "#".repeat(n as usize)),
                Mark::Quote => "> ".into(),
                Mark::Task => "- [ ] ".into(),
                Mark::Ordered => "1. ".into(),
                _ => "- ".into(),
            };
            let remove = lines
                .split('\n')
                .filter(|l| !l.trim().is_empty())
                .all(|line| {
                    let body = line.trim_start_matches([' ', '\t']);
                    body.starts_with(&tag) && !matches!(mark, Mark::List)
                        || marker(body).is_some_and(|(m, _)| m == mark)
                })
                && !lines.trim().is_empty();
            let mut number = 0;
            let mut result = String::new();
            for (i, line) in lines.split('\n').enumerate() {
                if i > 0 {
                    result.push('\n');
                }
                let body = line.trim_start_matches([' ', '\t']);
                result.push_str(&line[..line.len() - body.len()]);
                if body.is_empty() && lines.contains('\n') {
                    continue;
                }
                let skip = match mark {
                    Mark::Heading(_) => heading(body),
                    Mark::Quote => {
                        if remove {
                            2
                        } else {
                            0
                        }
                    }
                    _ => marker(body).map_or(0, |(_, n)| n),
                };
                if !remove {
                    if mark == Mark::Ordered {
                        number += 1;
                        result.push_str(&format!("{number}. "));
                    } else {
                        result.push_str(&tag);
                    }
                }
                result.push_str(&body[skip..]);
            }
            let mut edit = Change::wrap(begin..end, "", &result, "");
            if at.is_empty() {
                let point = (at.start as isize + result.len() as isize - lines.len() as isize)
                    .max(begin as isize) as usize;
                let point = begin + result.ceil_char_boundary(point - begin);
                edit.select = point..point;
            }
            edit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(text: &str, c: Change) -> (String, Range<usize>) {
        let mut out = text.to_owned();
        out.replace_range(c.at, &c.value);
        assert!(out.get(c.select.clone()).is_some());
        (out, c.select)
    }
    #[test]
    fn local_commands_match_full_source_and_caret_offsets() {
        let text = "前\n一\n\n**甲**\n- 乙\n\n`丙`\n";
        let rope = Rope::from(text);
        let boundaries = text.char_indices().map(|(i, _)| i).chain([text.len()]);
        for start in boundaries.clone() {
            for end in boundaries.clone().filter(|i| *i >= start) {
                for mark in [
                    Mark::Bold,
                    Mark::Italic,
                    Mark::Inline,
                    Mark::Task,
                    Mark::Heading(2),
                    Mark::Fence,
                    Mark::Table,
                    Mark::Rule,
                ] {
                    let expected = apply(text, change(text, start..end, mark));
                    assert_eq!(
                        apply(text, change_in(&rope, start..end, mark)),
                        expected,
                        "{mark:?} {start}..{end}"
                    );
                }
            }
        }
    }
    #[test]
    fn inline_marks_toggle_without_eating_the_surrounding_text() {
        let t = "甲 中文 乙";
        let (bold, selection) = apply(t, change(t, 3..11, Mark::Bold));
        assert_eq!(bold, "甲 **中文** 乙");
        assert_eq!(apply(&bold, change(&bold, selection, Mark::Bold)).0, t);
        assert_eq!(
            apply("a``b", change("a``b", 0..4, Mark::Inline)).0,
            "```a``b```"
        );
    }
    #[test]
    fn prefixes_cover_exactly_the_selected_lines() {
        let t = "  甲\n  乙\n丙";
        let (v, sel) = apply(t, change(t, 0..12, Mark::Task));
        assert_eq!(v, "  - [ ] 甲\n  - [ ] 乙\n丙");
        assert_eq!(apply(&v, change(&v, sel, Mark::Task)).0, t);
        assert_eq!(
            apply(t, change(t, 2..2, Mark::Heading(2))).0,
            "  ## 甲\n  乙\n丙"
        );
    }
    fn continue_after(text: &str) -> Option<Change> {
        use kernova_markdown::writing::Index;
        continuation(text.rsplit('\n').next()?, text.len(), |at| {
            Index::parse(text).literal_at(at)
        })
    }
    #[test]
    fn blocks_stay_separate_from_the_previous_paragraph() {
        assert_eq!(
            apply("段落\n", change("段落\n", 7..7, Mark::Rule)).0,
            "段落\n\n---\n"
        );
        assert_eq!(apply("  ", change("  ", 2..2, Mark::List)).0, "  - ");
    }
    #[test]
    fn enter_continues_real_lists_not_fenced_examples() {
        for (s, v) in [
            ("- [x] 好", "\n- [ ] "),
            ("  9. 下一行", "\n  10. "),
            ("> 段落", "\n> "),
            ("- `hello`", "\n- "),
        ] {
            assert_eq!(continue_after(s).unwrap().value, v);
        }
        assert!(continue_after("```\n- hi").is_none());
        assert_eq!(apply("- ", continue_after("- ").unwrap()).0, "");
    }
}

/// A visual selection can cut through the end of one run and the start
/// of another. Keep the delimiters belonging to unselected text paired,
/// including link targets. The caller passes spans for this exact buffer.
pub(super) fn visual_change(
    text: &Rope,
    spans: &[(Range<usize>, kernova_markdown::writing::Ink)],
    mut at: Range<usize>,
    typed: &str,
) -> Change {
    use kernova_markdown::writing::Ink;
    let mut left = String::new();
    let mut right = String::new();
    if !at.is_empty() {
        // The parser emits outer runs before their children. Visiting
        // children first allows the last deletion to unwrap nested runs.
        for (r, ink) in spans.iter().rev() {
            if r.start >= at.end || r.end <= at.start || at.start <= r.start && at.end >= r.end {
                continue;
            }
            let width = match ink {
                Ink::Strong => 2,
                Ink::Emphasis => 1,
                Ink::Strike => {
                    if text.slice(r.clone()).chars().take(2).eq(['~', '~']) {
                        2
                    } else {
                        1
                    }
                }
                Ink::Code => {
                    let raw = text.slice(r.clone());
                    if raw.chars().any(|c| c == '\n') {
                        continue;
                    }
                    raw.chars().take_while(|c| *c == '`').count()
                }
                Ink::Link => 1,
                _ => continue,
            };
            if width == 0 || r.len() <= width * 2 {
                continue;
            }
            let end = if *ink == Ink::Link {
                let raw = text.slice(r.clone()).to_string();
                if !raw.starts_with('[') || !raw.ends_with(')') {
                    continue;
                }
                let Some(split) = raw.find("](") else {
                    continue;
                };
                r.start + split
            } else {
                r.end - width
            };
            let start = r.start + width;
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                continue;
            }
            if at.start <= start
                && at.end >= end
                && (typed.is_empty() || at.start < r.start || at.end > r.end)
            {
                at = at.start.min(r.start)..at.end.max(r.end);
            } else if at.start > start && at.start <= end && at.end >= r.end {
                left.push_str(&text.slice(end..r.end).to_string());
            } else if at.start <= r.start && at.end >= start && at.end < end {
                right.insert_str(0, &text.slice(r.start..start).to_string());
            }
        }
    }
    left.push_str(typed);
    Change::wrap(at, &left, "", &right)
}

#[cfg(test)]
mod visual_tests {
    use super::{Rope, visual_change};
    use kernova_markdown::writing::Index;

    #[test]
    fn a_selection_across_two_runs_does_not_orphan_markup() {
        for (text, selection, typed, expected) in [
            (
                "a **甲乙** 和 [丙丁](url)",
                "乙** 和 [丙",
                "x",
                "a **甲**x[丁](url)",
            ),
            ("**甲**", "甲", "", ""),
            ("a *乙*", "乙", "甲", "a *甲*"),
            ("`示例`", "示例", "", ""),
            ("[例子](x) 与书", "子](x) 与", "", "[例](x)书"),
            ("~~~\n**示例**\n~~~", "示例", "", "~~~\n****\n~~~"),
        ] {
            let start = text.find(selection).unwrap();
            let edit = visual_change(
                &Rope::from(text),
                &Index::parse(text).spans,
                start..start + selection.len(),
                typed,
            );
            let mut actual = text.to_string();
            actual.replace_range(edit.at, &edit.value);
            assert_eq!(actual, expected);
        }
    }
}
