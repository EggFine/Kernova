//! Transient controls for edits that have no unambiguous visual insertion
//! point (addresses, hidden markup and arbitrary source fragments).
use super::*;
use gpui_kit::component::{
    h_flex,
    input::{Editor, InputState},
    text::RenderedText,
};
use gpui_kit::prelude::FluentBuilder as _;
use neo_ui::{Button, Input};

pub(super) enum Panel {
    Find {
        query: Entity<InputState>,
        replace: Option<Entity<InputState>>,
    },
    Source {
        revision: u64,
        at: Range<usize>,
        text: Entity<EditorState>,
    },
    Link {
        revision: u64,
        at: Range<usize>,
        image: bool,
        original: Option<String>,
        title: Entity<InputState>,
        url: Entity<InputState>,
    },
}

impl Panel {
    pub(super) fn focused(&self, w: &Window, cx: &App) -> bool {
        match self {
            Self::Find { query, replace } => {
                query.focus_handle(cx).is_focused(w)
                    || replace
                        .as_ref()
                        .is_some_and(|r| r.focus_handle(cx).is_focused(w))
            }
            Self::Source { text, .. } => text.focus_handle(cx).is_focused(w),
            Self::Link { title, url, .. } => {
                title.focus_handle(cx).is_focused(w) || url.focus_handle(cx).is_focused(w)
            }
        }
    }
}

/// Invert GPUI's monotonically increasing prefix mapping, leaving leading
/// and trailing delimiters intact. Work only at UTF-8 boundaries.
fn source_match(text: &RenderedText, target: Range<usize>) -> Option<Range<usize>> {
    let source = text.source();
    let boundary = |visible: usize| {
        let (mut lo, mut hi) = (0, source.len());
        while lo < hi {
            let mid = source.ceil_char_boundary(lo + (hi - lo) / 2 + 1);
            if text
                .range_for_source(0..mid)
                .is_none_or(|r| r.end <= visible)
            {
                lo = mid;
            } else {
                hi = source.floor_char_boundary(mid - 1);
            }
        }
        lo
    };
    let start = boundary(target.start);
    let end =
        source.ceil_char_boundary((boundary(target.end.checked_sub(1)?) + 1).min(source.len()));
    let at = start..end;
    (text.range_for_source(at.clone()) == Some(target)).then_some(at)
}

/// The optional tooltip belongs to neither text field. Preserve it verbatim,
/// including its quoting, when changing the destination or the label.
pub(super) struct InlineLink<'a> {
    pub(super) label: &'a str,
    url: &'a str,
    pub(super) suffix: &'a str,
}

pub(super) fn link_parts(value: &str) -> Option<InlineLink<'_>> {
    let body = value
        .strip_prefix('!')
        .unwrap_or(value)
        .strip_prefix('[')?
        .strip_suffix(')')?;
    let (label, target) = body.rsplit_once("](")?;
    let target = target.trim_start();
    let end = if target.starts_with('<') {
        target.find('>')? + 1
    } else {
        target.find(char::is_whitespace).unwrap_or(target.len())
    };
    let (url, suffix) = target.split_at(end);
    Some(InlineLink { label, url, suffix })
}

fn label_text(label: &str) -> String {
    label
        .replace("\\]", "]")
        .replace("\\[", "[")
        .replace("\\\\", "\\")
}

pub(super) fn link_range(md: &Markdown, cx: &App, image: bool) -> Option<Range<usize>> {
    let e = md.input.read(cx);
    let at = e.selected_range();
    if md.indexed != md.revision {
        let raw = e.text().slice(at.clone()).to_string();
        return (raw.starts_with('!') == image
            && link_parts(&raw).is_some()
            && Index::parse(&raw)
                .spans
                .contains(&(0..raw.len(), Ink::Link)))
        .then_some(at);
    }
    md.index.spans.iter().find_map(|(r, ink)| {
        if *ink != Ink::Link || r.start > at.start || r.end < at.end {
            return None;
        }
        let raw = e.text().slice(r.clone()).to_string();
        (raw.starts_with('!') == image && link_parts(&raw).is_some()).then(|| r.clone())
    })
}

fn address(title: &str, url: &str, image: bool, original: Option<&str>) -> String {
    let old = original.and_then(link_parts);
    let title = if let Some(prev) = &old
        && label_text(prev.label) == title
    {
        prev.label.to_string()
    } else {
        let display = if !image && title.is_empty() {
            url.trim()
        } else {
            title
        };
        display
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]")
    };
    let suffix = old.as_ref().map_or("", |p| p.suffix);
    let url = if old.as_ref().is_some_and(|p| p.url == url) {
        url.to_string()
    } else {
        url.trim()
            .replace('\\', "/")
            .replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
    };
    format!("{}[{title}]({url}{suffix})", if image { "!" } else { "" })
}

impl Workspace {
    pub(super) fn fragment(
        &mut self,
        range: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if md.mode(w) == Mode::Preview || md.writer.composing.is_some() {
            return;
        }
        let e = md.input.read(cx);
        let row = e.text().offset_to_point(e.cursor()).row;
        let at = range.unwrap_or_else(|| {
            if e.selected_range().is_empty() {
                e.text().line_start_offset(row)..e.text().line_end_offset(row)
            } else {
                e.selected_range()
            }
        });
        if at.end > e.text().len() || at.start > at.end {
            return;
        }
        let Ok(raw) = e.text().try_slice(at.clone()) else {
            return;
        };
        let value = raw.to_string();
        let text = cx.new(|cx| EditorState::new(w, cx).soft_wrap(true).default_value(value));
        w.focus(&text.focus_handle(cx), cx);
        md.panel = Some(Panel::Source {
            revision: md.revision,
            at,
            text,
        });
        cx.notify();
    }

    pub(super) fn link_form(&mut self, image: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        let e = md.input.read(cx);
        let existing = link_range(md, cx, image);
        let at = existing.clone().unwrap_or_else(|| e.selected_range());
        let selected = e.text().slice(at.clone()).to_string();
        let (title, url) = existing
            .as_ref()
            .and_then(|_| link_parts(&selected))
            .map_or_else(
                || (selected.clone(), String::new()),
                |p| (label_text(p.label), p.url.to_string()),
            );
        let title = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(if image {
                    "图片替代文本"
                } else {
                    "链接文字"
                })
                .default_value(title)
        });
        let url = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(if image {
                    "附件相对路径"
                } else {
                    "链接地址"
                })
                .default_value(url)
        });
        w.focus(&url.focus_handle(cx), cx);
        md.panel = Some(Panel::Link {
            original: existing.map(|_| selected),
            revision: md.revision,
            at,
            title,
            url,
            image,
        });
        cx.notify();
    }

    pub(super) fn find_text(&mut self, replace: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        if !md.writing(w) {
            self.search_source(replace, w, cx);
            return;
        }
        let at = md.input.read(cx).selected_range();
        let text = md.preview.read(cx).rendered_text();
        let selected = md
            .frame
            .visible(at, &text)
            .map(|r| text.as_str()[r].to_string())
            .unwrap_or_default();
        let query = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("查找正文")
                .default_value(selected)
        });
        let replace = replace.then(|| cx.new(|cx| InputState::new(w, cx).placeholder("替换为")));
        w.focus(&query.focus_handle(cx), cx);
        md.panel = Some(Panel::Find { query, replace });
        cx.notify();
    }

    pub(super) fn markdown_find_next(
        &mut self,
        replace_match: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        let Some(Panel::Find { query, replace }) = &md.panel else {
            return;
        };
        if !md.complete_layout() {
            self.notify(neo_ui::Toast::warning("正文正在更新，请稍后查找。"), w, cx);
            return;
        }
        let needle = query.read(cx).value();
        if needle.is_empty() {
            return;
        }
        let text = md.preview.read(cx).rendered_text();
        let visible = text.as_str();
        let e = md.input.read(cx);
        let selected = e.selected_range();
        let current = md.frame.visible(selected.clone(), &text);
        let start = md
            .frame
            .visible(md.frame.body..selected.end, &text)
            .map_or(0, |r| r.end);
        let found = if replace_match
            && let Some(r) = current
            && &visible[r.clone()] == needle.as_ref()
        {
            Some(r.start)
        } else {
            visible[start..]
                .find(needle.as_ref())
                .map(|i| i + start)
                .or_else(|| visible.find(needle.as_ref()))
        };
        let Some(hit) = found.and_then(|i| source_match(&text, i..i + needle.len())) else {
            self.notify(neo_ui::Toast::warning("未找到可定位的正文。"), w, cx);
            return;
        };
        let at = md.frame.absolute(hit);
        md.paused = false;
        if replace_match && let Some(field) = replace {
            // Never silently delete inline syntax or a link destination.
            if e.text().slice(at.clone()) != needle.as_ref() {
                self.fragment(Some(at), w, cx);
                return;
            }
            let value = field.read(cx).value();
            md.replace(Change::wrap(at, &value, "", ""), w, cx);
        } else {
            md.select(at.start, at.end, cx);
            md.reveal(at.start, cx);
        }
        cx.notify();
    }

    pub(super) fn dismiss_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(md) = &mut self.markdown {
            md.panel = None;
            md.focus(w, cx);
            cx.notify();
        }
    }

    pub(super) fn apply_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(md) = &mut self.markdown else {
            return;
        };
        let (version, edit) = match &md.panel {
            Some(Panel::Find { .. }) => return self.markdown_find_next(false, w, cx),
            Some(Panel::Source { revision, at, text }) => (
                *revision,
                Change::wrap(at.clone(), &text.read(cx).value(), "", ""),
            ),
            Some(Panel::Link {
                revision,
                at,
                title,
                url,
                image,
                original,
            }) => {
                let url = url.read(cx).value();
                if url.trim().is_empty() {
                    self.notify(neo_ui::Toast::warning("请填写地址或相对路径。"), w, cx);
                    return;
                }
                let title = title.read(cx).value();
                let value = address(&title, &url, *image, original.as_deref());
                (*revision, Change::wrap(at.clone(), &value, "", ""))
            }
            None => return,
        };
        if md.revision != version {
            self.notify(
                neo_ui::Toast::warning("原文已变化，请复制编辑内容后重新定位。"),
                w,
                cx,
            );
            return;
        }
        md.replace(edit, w, cx);
        self.dismiss_panel(w, cx);
    }

    pub(super) fn panel_bar(&self, panel: &Panel, cx: &mut Context<Self>) -> Div {
        let bar = h_flex()
            .flex_none()
            .w_full()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.35))
            .text_sm();
        let apply = |label| {
            Button::new("md-apply")
                .compact()
                .label(label)
                .on_click(cx.listener(|this, _, w, cx| this.apply_panel(w, cx)))
        };
        let field = |state: &Entity<InputState>| div().flex_1().min_w_0().child(Input::new(state));
        let bar = match panel {
            Panel::Find { query, replace } => bar
                .child("正文")
                .child(field(query))
                .when_some(replace.as_ref(), |d, r| d.child(field(r)))
                .child(apply("下一个"))
                .when(replace.is_some(), |d| {
                    d.child(
                        Button::new("md-substitute")
                            .compact()
                            .label("替换")
                            .on_click(
                                cx.listener(|this, _, w, cx| this.markdown_find_next(true, w, cx)),
                            ),
                    )
                }),
            Panel::Link {
                title, url, image, ..
            } => bar
                .child(if *image { "图片" } else { "链接" })
                .child(field(title))
                .child(field(url))
                .child(apply("应用")),
            Panel::Source { text, .. } => bar
                .child("局部源码")
                .child(
                    div()
                        .flex_1()
                        .h(rems(7.))
                        .min_w_0()
                        .child(Editor::new(text).size_full()),
                )
                .child(apply("应用")),
        };
        bar.child(
            Button::new("md-cancel")
                .compact()
                .ghost()
                .label("关闭")
                .on_click(cx.listener(|this, _, w, cx| this.dismiss_panel(w, cx))),
        )
    }
}

impl Workspace {
    pub(super) fn fenced_action(
        &mut self,
        location: sync::Location,
        range: Range<usize>,
        lang: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = self.markdown.as_ref().filter(|md| md.accepts(location)) else {
            return;
        };
        let at = md.frame.absolute(range);
        let e = md.input.read(cx);
        if at.end > e.text().len() || at.start > at.end {
            return;
        }
        let Ok(raw) = e.text().try_slice(at.clone()) else {
            return;
        };
        let first = raw.to_string();
        let opening = first.lines().next().unwrap_or_default();
        let trimmed = opening.trim_start();
        let Some(lang) = lang else {
            self.fragment(Some(at), w, cx);
            return;
        };
        let Some(fence) = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')) else {
            return;
        };
        let tail = trimmed.trim_start_matches(fence);
        if trimmed.len() - tail.len() < 3 {
            return;
        }
        let info = tail.trim_start();
        let start = at.start + opening.len() - info.len();
        let end = start + info.split_whitespace().next().unwrap_or_default().len();
        let value = if lang.is_empty() && end < at.start + opening.len() {
            // Don't promote the existing metadata to language.
            "text"
        } else {
            lang
        };
        md.replace(Change::wrap(start..end, value, "", ""), w, cx);
        md.focus(w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::address;
    #[test]
    fn inline_form_edits_only_the_changed_field() {
        let picture = r#"![图\[一\]](<my photo.png> "提示 文本")"#;
        assert_eq!(
            address("图[一]", "新图 (2).png", true, Some(picture)),
            r#"![图\[一\]](新图%20%282%29.png "提示 文本")"#
        );
        assert_eq!(
            address("图二", "<my photo.png>", true, Some(picture)),
            r#"![图二](<my photo.png> "提示 文本")"#
        );
        assert_eq!(
            address("文字", "a(b)", false, Some("[**旧**](a(b) '标题')")),
            "[文字](a(b) '标题')"
        );
        assert_eq!(
            address("", "https://example.org", false, None),
            "[https://example.org](https://example.org)"
        );
    }
}
