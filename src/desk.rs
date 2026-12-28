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
type Contents = Rc<dyn Fn(&App, &str) -> Option<Vec<String>>>;
#[derive(Clone)]
struct Tab {
    handle: AnyWindowHandle,
    title: Rc<RefCell<String>>,
    capture: Snapshot,
    text: Contents,
}
#[derive(Default)]
struct Index(Vec<Tab>);
impl Global for Index {}
pub struct Desk {
    handle: AnyWindowHandle,
    title: Rc<RefCell<String>>,
    other: Option<Tab>,
    preview: Entity<Preview>,
    hits: Vec<(String, String)>,
}
impl Desk {
    pub fn register<W: FileWindow>(
        w: &mut Window,
        cx: &mut Context<W>,
        text: fn(&W, &App, &str) -> Vec<String>,
    ) -> Entity<Self> {
        let handle = w.window_handle();
        let title = Rc::new(RefCell::new("Kernova".into()));
        let file = cx.weak_entity();
        let source = file.clone();
        let tab = Tab {
            handle,
            title: title.clone(),
            capture: Rc::new(move |cx| {
                handle
                    .update(cx, |_, w, cx| {
                        source
                            .update(cx, |this, cx| this.pdf(w, cx))
                            .map_err(|e| e.to_string())?
                    })
                    .map_err(|e| e.to_string())?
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
            preview: cx.new(|_| Preview::default()),
        });
        cx.observe(&desk, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(w, |_, _, cx| cx.notify())
            .detach();
        desk
    }
    pub fn label(&self, name: String) {
        if *self.title.borrow() != name {
            self.title.replace(name);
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
            let mut file = h_flex().flex_none().rounded_sm().child(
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
                "只读 · {}",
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
                            let hits = search(&v[0], cx);
                            if hits.is_empty() {
                                return Err("未找到匹配内容。".into());
                            }
                            let _ = weak.update(cx, |this, cx| {
                                this.hits = hits;
                                cx.notify();
                            });
                            Ok(())
                        },
                    );
                })),
        );
        let mut top = v_flex().w_full().flex_none().child(bar);
        if !self.hits.is_empty() {
            let mut results = v_flex()
                .id("open-file-hits")
                .w_full()
                .max_h(px(168.))
                .overflow_y_scroll()
                .px_2();
            for (i, (source, text)) in self.hits.iter().enumerate() {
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
                                .child(format!("{source}   {text}")),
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
                            "{} 条本地结果，每份文件最多显示 20 条",
                            self.hits.len()
                        ))
                        .child(
                            Button::new("dismiss-results")
                                .ghost()
                                .compact()
                                .label("收起")
                                .on_click(cx.listener(|this, _, _, cx| {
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
pub fn search(term: &str, cx: &App) -> Vec<(String, String)> {
    let query = term.trim().to_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let mut results = vec![];
    if let Some(index) = cx.try_global::<Index>() {
        for tab in &index.0 {
            if let Some(lines) = (tab.text)(cx, &query) {
                for line in lines {
                    results.push((tab.title.borrow().clone(), line));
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
