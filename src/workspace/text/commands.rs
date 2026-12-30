use super::{
    view::{button, command},
    *,
};
use kernova_text::Action;
use neo_ui::DropdownMenu as _;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Commands {
    bookmarks: BTreeSet<usize>,
    anchored: Option<Rope>,
    recording: bool,
    steps: Vec<Action>,
}
impl Commands {
    // Rope snapshots share storage. Rebase only when a bookmark command
    // needs the positions, never diff the document on every keystroke.
    fn rebase(&mut self, text: &Rope) {
        if let Some(old) = self.anchored.take()
            && !self.bookmarks.is_empty()
            && &old != text
        {
            self.bookmarks =
                kernova_text::relocate_rows(&old.to_string(), &text.to_string(), &self.bookmarks);
        }
        self.anchored = Some(text.clone());
    }
}
impl Workspace {
    fn execute(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        if t.readonly() {
            return;
        }
        let e = md.input.read(cx);
        let ranges = e.selections().into_iter().map(|(r, _)| r).collect();
        match action.edits(&e.value(), ranges, t.language, e.indent_tab_size().tab_size) {
            Ok(edits) => {
                if t.commands.recording && t.commands.steps.len() < 128 {
                    t.commands.steps.push(action)
                }
                self.edit_text(edits, w, cx)
            }
            Err(e) => self.notify(Toast::warning(e.to_string()), w, cx),
        }
    }
    pub(super) fn replay(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &self.text else { return };
        if t.commands.recording {
            return;
        }
        for step in t.commands.steps.clone() {
            self.execute(step, w, cx)
        }
    }
    pub(super) fn bookmark(&mut self, cx: &mut Context<Self>) {
        if let (Some(t), Some(md)) = (&mut self.text, &self.markdown) {
            t.commands.rebase(md.input.read(cx).text());
            let i = md.input.read(cx).cursor_position().line as usize;
            if !t.commands.bookmarks.remove(&i) {
                t.commands.bookmarks.insert(i);
            }
            cx.notify()
        }
    }
    pub(super) fn next_bookmark(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        t.commands.rebase(md.input.read(cx).text());
        let bookmarks = &t.commands.bookmarks;
        let e = md.input.read(cx);
        let line = e.cursor_position().line as usize;
        if let Some(&next) = bookmarks
            .range(line + 1..)
            .next()
            .or_else(|| bookmarks.first())
        {
            use gpui_kit::component::input::RopeExt as _;
            let start = e.text().line_start_offset(next);
            self.select_text(start..start, w, cx);
        }
    }
    pub(super) fn next_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(md) = &self.markdown {
            md.input.update(cx, |e, cx| {
                let s = e.value();
                let selections = e.selections();
                let range = e.selected_range();
                if range.is_empty() {
                    return;
                }
                if let Some((i, word)) = s
                    .match_indices(&s[range.clone()])
                    .filter(|(start, word)| {
                        selections
                            .iter()
                            .all(|(r, _)| r.end <= *start || *start + word.len() <= r.start)
                    })
                    .min_by_key(|(i, _)| (*i < range.end, *i))
                {
                    e.add_selection(i..i + word.len(), cx)
                }
            })
        }
    }
    fn marked_lines(&mut self, remove: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(md)) = (&mut self.text, &self.markdown) else {
            return;
        };
        t.commands.rebase(md.input.read(cx).text());
        let src = md.input.read(cx).value();
        let mut off = 0;
        let mut edits = Vec::new();
        let mut text = String::new();
        for (i, line) in src.split_inclusive('\n').enumerate() {
            if t.commands.bookmarks.contains(&i) {
                text.push_str(line);
                edits.push((off..off + line.len(), String::new()))
            }
            off += line.len()
        }
        if remove {
            t.commands.bookmarks.clear();
            t.commands.anchored = None;
            self.edit_text(edits, w, cx)
        } else if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text))
        }
    }
    pub(super) fn commands_menu(&self, t: &Session, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let recording = t.commands.recording;
        let count = t.commands.bookmarks.len();
        button("text-edit", "编辑").dropdown_menu(move |mut menu, w, _| {
            menu = menu.max_h(w.viewport_size().height - px(130.));
            menu = menu
                .item(command(
                    "选择下一处相同内容    Ctrl+D",
                    &weak,
                    |s, _, cx| s.next_selection(cx),
                ))
                .item(command("选区转矩形多光标", &weak, |s, _, cx| {
                    if let Some(md) = &s.markdown {
                        md.input.update(cx, |e, cx| {
                            let rs = kernova_text::rectangle(
                                &e.value(),
                                e.selected_range(),
                                e.indent_tab_size().tab_size,
                            );
                            e.set_selections(rs.into_iter().map(|r| (r, false)).collect(), cx)
                        })
                    }
                }))
                .item(command("显示空白字符", &weak, |s, w, cx| {
                    if let (Some(t), Some(md)) = (&mut s.text, &s.markdown) {
                        t.whitespace = !t.whitespace;
                        md.input
                            .update(cx, |e, cx| e.set_show_whitespaces(t.whitespace, w, cx))
                    }
                }));
            for &(op, label) in Action::ALL {
                menu = menu.item(command(label, &weak, move |s, w, cx| s.execute(op, w, cx)))
            }
            menu.item(command(
                format!("切换书签（共 {count} 个）    Ctrl+F2"),
                &weak,
                |s, _, cx| s.bookmark(cx),
            ))
            .item(command("下一个书签    F2", &weak, Self::next_bookmark))
            .item(command("复制书签行", &weak, |s, w, cx| {
                s.marked_lines(false, w, cx)
            }))
            .item(command("删除书签行", &weak, |s, w, cx| {
                s.marked_lines(true, w, cx)
            }))
            .item(command("筛选与标记行", &weak, |s, w, cx| {
                s.toggle_panel(Panel::Filter, w, cx)
            }))
            .item(command(
                if recording {
                    "停止录制"
                } else {
                    "录制行编辑命令"
                },
                &weak,
                |s, _, cx| {
                    if let Some(t) = &mut s.text {
                        t.commands.recording = !t.commands.recording;
                        if t.commands.recording {
                            t.commands.steps.clear()
                        }
                        cx.notify()
                    }
                },
            ))
            .item(command("回放命令    Ctrl+Shift+R", &weak, Self::replay))
        })
    }
    pub(super) fn mark_matches(&mut self, cx: &mut Context<Self>) {
        if let (Some(t), Some(md)) = (&mut self.text, &self.markdown) {
            let q = t.query.read(cx).value();
            t.commands.bookmarks = md
                .input
                .read(cx)
                .value()
                .lines()
                .enumerate()
                .filter_map(|(i, l)| l.contains(&*q).then_some(i))
                .collect();
            cx.notify()
        }
    }
}

#[cfg(test)]
mod tests {
    #[gpui_kit::test]
    async fn delete_marked_lines_follows_insertions(cx: &mut gpui_kit::TestAppContext) {
        use crate::workspace::ribbon::tests::settle;
        use gpui_kit::AppContext as _;
        let (_dir, w, view) = super::super::tests::config(cx).await;
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                let pos = s
                    .markdown
                    .as_ref()
                    .unwrap()
                    .input
                    .read(cx)
                    .value()
                    .find("PORT")
                    .unwrap();
                s.select_text(pos..pos, w, cx);
                s.bookmark(cx);
            })
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| {
                s.edit_text(vec![(0..0, "# head\n".into())], w, cx);
            })
        })
        .unwrap();
        settle(w, cx);
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.marked_lines(true, w, cx))
        })
        .unwrap();
        settle(w, cx);
        cx.read(|cx| {
            let buffer = view
                .read(cx)
                .markdown
                .as_ref()
                .unwrap()
                .input
                .read(cx)
                .value();
            assert!(
                buffer.contains("environment:") && !buffer.contains("PORT"),
                "wrong line removed"
            );
        });
    }
}
