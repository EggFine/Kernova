//! A tab per open document, backed by its real window and undo history.
//! Side-by-side review is a read-only PDF snapshot, never a second writer.
use crate::{file_window::FileWindow, preview::Preview};
use gpui_kit::{
    base::TestSupportExt as _,
    component::{ActiveTheme as _, h_flex, v_flex},
    *,
};
use kernova_editor::pdf::PdfFile;
use neo_ui::Button;
use std::{cell::RefCell, rc::Rc};

type Snapshot = Rc<dyn Fn(&mut App) -> Result<PdfFile, String>>;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Text(usize),
    Document(kernova_document::Range),
    Sheet(kernova_sheet::SheetId, kernova_sheet::CellRef),
    Slide(usize),
}
type Contents = Rc<dyn Fn(&App, &str) -> Option<Vec<(Location, String)>>>;
type Visit = Rc<dyn Fn(Location, &mut Window, &mut App)>;
#[derive(Clone, PartialEq)]
pub struct Hit(pub String, pub String, AnyWindowHandle, Location);
#[derive(Clone)]
struct Tab {
    handle: AnyWindowHandle,
    title: Rc<RefCell<String>>,
    pinned: bool,
    group: u8,
    capture: Snapshot,
    text: Contents,
    visit: Visit,
}
#[derive(Default)]
struct Index(Vec<Tab>);
impl Global for Index {}
#[derive(Clone)]
struct DragTab(AnyWindowHandle, String);
impl Render for DragTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().muted)
            .rounded_md()
            .p_2()
            .child(self.1.clone())
    }
}
fn sort_tabs(cx: &mut App) {
    cx.global_mut::<Index>()
        .0
        .sort_by_key(|t| (!t.pinned, t.group));
    cx.refresh_windows()
}
pub struct Desk {
    handle: AnyWindowHandle,
    title: Rc<RefCell<String>>,
    other: Option<Tab>,
    preview: Entity<Preview>,
    hits: Vec<Hit>,
    term: String,
}
impl Desk {
    pub fn register<W: FileWindow>(
        w: &mut Window,
        cx: &mut Context<W>,
        text: fn(&W, &App, &str) -> Vec<(Location, String)>,
        visit: fn(&mut W, Location, &mut Window, &mut Context<W>),
    ) -> Entity<Self> {
        let handle = w.window_handle();
        let title = Rc::new(RefCell::new("Kernova".into()));
        let file = cx.weak_entity();
        let source = file.clone();
        let target = file.clone();
        let tab = Tab {
            handle,
            title: title.clone(),
            group: 0,
            pinned: false,
            capture: Rc::new(move |cx| {
                handle
                    .update(cx, |_, w, cx| {
                        source
                            .update(cx, |this, cx| this.pdf(w, cx))
                            .map_err(|e| e.to_string())?
                    })
                    .map_err(|e| e.to_string())?
            }),
            visit: Rc::new(move |loc, w, cx| {
                let _ = target.update(cx, |this, cx| visit(this, loc, w, cx));
            }),
            text: Rc::new(move |cx, q| Some(text(file.upgrade()?.read(cx), cx, q))),
        };
        if !cx.has_global::<Index>() {
            cx.set_global(Index::default());
        }
        cx.global_mut::<Index>().0.push(tab);
        if cx.global::<Index>().0.len() > 1 {
            cx.defer(|cx| cx.refresh_windows());
        }
        cx.on_release(move |_, cx| {
            if cx.has_global::<Index>() {
                cx.global_mut::<Index>()
                    .0
                    .retain(|tab| tab.handle != handle);
                cx.refresh_windows();
            }
        })
        .detach();
        let desk = cx.new(|cx| Self {
            handle,
            title,
            other: None,
            hits: vec![],
            term: String::new(),
            preview: cx.new(|_| Preview::default()),
        });
        cx.observe(&desk, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(w, |_, _, cx| cx.notify())
            .detach();
        desk
    }
    pub fn label(desk: &Entity<Self>, name: String, cx: &mut App) {
        let title = &desk.read(cx).title;
        if *title.borrow() != name {
            title.replace(name);
            if cx.global::<Index>().0.len() > 1 {
                cx.defer(|cx| cx.refresh_windows());
            }
        }
    }
    fn find(&mut self, term: &str, cx: &mut Context<Self>) {
        self.term = term.trim().to_string();
        self.hits = search(&self.term, cx);
        cx.notify();
    }
    fn jump(&mut self, hit: &Hit, cx: &mut Context<Self>) {
        // Revalidate the target before jumping. The window, its file or the
        // matching text may have changed since the user ran the search.
        self.hits = search(&self.term, cx);
        cx.notify();
        if !self.hits.contains(hit) {
            return;
        }
        if let Some(tab) = self.tabs(cx).into_iter().find(|t| t.handle == hit.2) {
            let location = hit.3;
            cx.defer(move |cx| {
                let _ = tab.handle.update(cx, |_, w, cx| {
                    w.activate_window();
                    (tab.visit)(location, w, cx)
                });
            });
        }
    }
    fn tabs(&self, cx: &App) -> Vec<Tab> {
        cx.global::<Index>().0.clone()
    }
    fn show(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle == tab.handle {
            return;
        }
        let side = (window.scale_factor() * 1150.).clamp(640., 2400.) as u32;
        let data = (tab.capture)(cx);
        self.other = Some(tab);
        self.preview.update(cx, |p, cx| p.load(data, side, cx));
        cx.notify();
    }
    pub fn comparing(&self, cx: &App) -> bool {
        self.other
            .as_ref()
            .is_some_and(|tab| cx.windows().contains(&tab.handle))
    }
    pub fn beside(&self, content: AnyElement, window: &Window, cx: &App) -> AnyElement {
        if !self.comparing(cx) {
            return content;
        }
        let main = div().flex_1().min_w_0().min_h_0().child(content);
        let copy = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.preview.clone());
        if window.viewport_size().width < px(820.) {
            v_flex()
                .size_full()
                .items_stretch()
                .child(main)
                .child(copy)
                .into_any_element()
        } else {
            h_flex()
                .size_full()
                .items_stretch()
                .child(main)
                .child(copy)
                .into_any_element()
        }
    }
    pub fn bar(desk: &Entity<Self>, cx: &App) -> Option<Entity<Self>> {
        (cx.global::<Index>().0.len() > 1).then(|| desk.clone())
    }
    pub fn cycle(event: &KeyDownEvent, w: &mut Window, cx: &mut App) {
        let key = &event.keystroke;
        if key.key != "tab" || !key.modifiers.control || key.modifiers.alt || key.modifiers.platform
        {
            return;
        }
        let tabs = &cx.global::<Index>().0;
        let Some(at) = tabs.iter().position(|t| t.handle == w.window_handle()) else {
            return;
        };
        if tabs.len() < 2 {
            return;
        }
        let step = if key.modifiers.shift {
            tabs.len() - 1
        } else {
            1
        };
        let next = tabs[(at + step) % tabs.len()].handle;
        cx.stop_propagation();
        let _ = next.update(cx, |_, w, _| w.activate_window());
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs(cx);
        let mut row = h_flex()
            .id("file-tabs")
            .overflow_x_scroll()
            .min_w_0()
            .flex_1()
            .gap_1();
        for (i, tab) in tabs.into_iter().enumerate() {
            let selected = tab.handle == self.handle;
            let title = tab.title.borrow().clone();
            let mut label = title.chars().take(24).collect::<String>();
            if label.len() < title.len() {
                label.push('…');
            }
            let h = tab.handle;
            let drag = DragTab(h, title.clone());
            let pinned = tab.pinned;
            let group = tab.group;
            let mut file = h_flex()
                .id(("drag-tab", i))
                .flex_none()
                .rounded_sm()
                .on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()))
                .on_drop(move |drag: &DragTab, _, cx| {
                    let tabs = &mut cx.global_mut::<Index>().0;
                    if let Some(from) = tabs.iter().position(|t| t.handle == drag.0)
                        && drag.0 != h
                    {
                        let mut moved = tabs.remove(from);
                        moved.group = group;
                        tabs.insert(i.min(tabs.len()), moved);
                        sort_tabs(cx)
                    }
                })
                .child(
                    Button::new(("pin-tab", i))
                        .compact()
                        .ghost()
                        .label(if pinned { "◆" } else { "◇" })
                        .tooltip(if pinned {
                            "取消固定"
                        } else {
                            "固定标签"
                        })
                        .on_click(move |_, _, cx| {
                            if let Some(t) = cx
                                .global_mut::<Index>()
                                .0
                                .iter_mut()
                                .find(|t| t.handle == h)
                            {
                                t.pinned = !t.pinned
                            }
                            sort_tabs(cx)
                        }),
                )
                .child(
                    Button::new(("tab", i))
                        .ghost()
                        .compact()
                        .selected(selected)
                        .label(label)
                        .tooltip(title)
                        .on_click(move |_, _, cx| {
                            if !selected {
                                let _ = h.update(cx, |_, w, _| w.activate_window());
                            }
                        }),
                );
            if !selected {
                file = file.child(
                    Button::new(("split", i))
                        .ghost()
                        .compact()
                        .label("并排")
                        .tooltip("在旁边查看此文件的只读副本")
                        .on_click(cx.listener(move |this, _, w, cx| this.show(tab.clone(), w, cx))),
                );
            }
            if selected {
                file = file.child(
                    Button::new(("group-tab", i))
                        .compact()
                        .ghost()
                        .label(if group == 0 { "A" } else { "B" })
                        .tooltip("切换标签分组，拖放至其他标签可排序或加入同组")
                        .on_click(move |_, _, cx| {
                            if let Some(t) = cx
                                .global_mut::<Index>()
                                .0
                                .iter_mut()
                                .find(|t| t.handle == h)
                            {
                                t.group = 1 - t.group
                            }
                            sort_tabs(cx)
                        }),
                )
            }
            row = row.child(file);
        }
        let other = self
            .other
            .clone()
            .filter(|t| cx.windows().contains(&t.handle));
        let mut bar = h_flex()
            .w_full()
            .flex_none()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(row.test_support());
        if let Some(tab) = other {
            let label = format!(
                "{}（只读）",
                tab.title.borrow().chars().take(14).collect::<String>()
            );
            bar = bar
                .child(div().text_sm().child(label))
                .child(
                    Button::new("refresh-split")
                        .ghost()
                        .compact()
                        .label("刷新")
                        .on_click(cx.listener(move |this, _, w, cx| this.show(tab.clone(), w, cx))),
                )
                .child(
                    Button::new("close-split")
                        .ghost()
                        .compact()
                        .label("结束并排")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.other = None;
                            this.preview.update(cx, |view, _| view.reset());
                            cx.notify();
                        })),
                );
        }
        let bar = bar.child(
            Button::new("find-in-files")
                .ghost()
                .compact()
                .label("跨文件查找")
                .on_click(cx.listener(|_, _, w, cx| {
                    let weak = cx.weak_entity();
                    crate::entry::open(
                        "查找已打开的文件",
                        [("关键词", String::new())],
                        w,
                        cx,
                        move |v, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.find(&v[0], cx));
                            Ok(())
                        },
                    );
                })),
        );
        let mut top = v_flex().w_full().flex_none().child(bar);
        if !self.term.is_empty() {
            let mut results = v_flex()
                .id("open-file-hits")
                .w_full()
                .max_h(px(168.))
                .overflow_y_scroll()
                .px_2();
            for (i, hit) in self.hits.iter().enumerate() {
                let Hit(source, text, _, _) = hit;
                let target = hit.clone();
                let reference = format!("{text} 〔{source}〕");
                results = results.child(
                    h_flex()
                        .gap_2()
                        .flex_none()
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(format!("{source}   {text}"))
                                .id(("open-hit", i))
                                .test_support()
                                .cursor_pointer()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.jump(&target, cx)),
                                ),
                        )
                        .child(
                            Button::new(("cite", i))
                                .ghost()
                                .compact()
                                .label("复制引用")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        reference.clone(),
                                    ))
                                }),
                        ),
                );
            }
            top = top
                .child(
                    h_flex()
                        .justify_between()
                        .px_2()
                        .child(format!(
                            "“{}” 显示 {} 条结果，每份文件最多 20 条",
                            self.term,
                            self.hits.len()
                        ))
                        .child(
                            Button::new("dismiss-results")
                                .ghost()
                                .compact()
                                .label("收起")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.term.clear();
                                    this.hits.clear();
                                    cx.notify();
                                })),
                        ),
                )
                .child(results);
        }
        top
    }
}

/// Local search reads other windows only on demand. No document content is
/// cached in the global tab registry.
pub fn search(term: &str, cx: &App) -> Vec<Hit> {
    let query = term.trim().to_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let mut results = vec![];
    if let Some(index) = cx.try_global::<Index>() {
        for tab in &index.0 {
            if let Some(lines) = (tab.text)(cx, &query) {
                for (loc, line) in lines {
                    results.push(Hit(tab.title.borrow().clone(), line, tab.handle, loc));
                }
            }
            if results.len() >= 100 {
                results.truncate(100);
                break;
            }
        }
    }
    results
}

/// Map the folded match back to a UTF-8 boundary in the original line.
pub fn offset(source: &str, query: &str) -> Option<usize> {
    let mut at = source.to_lowercase().find(query)?;
    for (i, ch) in source.char_indices() {
        let size: usize = ch.to_lowercase().map(char::len_utf8).sum();
        if at < size {
            return Some(i);
        }
        at -= size;
    }
    None
}
/// Preserve the matched text even if it occurs late in a long paragraph.
pub fn excerpt(source: &str, query: &str) -> Option<String> {
    let folded = source.to_lowercase();
    let pos = folded.find(query)?;
    let skip = folded[..pos].chars().count().saturating_sub(50);
    let mut text = source.chars().skip(skip).take(240).collect::<String>();
    if skip > 0 {
        text.insert(0, '…');
    }
    if text.len() < source.len() {
        text.push('…');
    }
    Some(text)
}
#[cfg(test)]
mod tests {
    #[test]
    fn matches_unicode_in_long_lines() {
        let text = format!("{}Kernova 中文", "。".repeat(280));
        assert!(
            super::excerpt(&text, "kernova")
                .unwrap()
                .contains("Kernova 中文")
        );
        assert!(super::excerpt("其他", "kernova").is_none());
    }
}
