//! What PowerPoint does to whole slides, from the slide pane, its menu,
//! the keys and 开始 → 幻灯片: a new slide of a layout (Ctrl+M), copies of
//! the chosen ones (Ctrl+D), deleting them, moving them by a drag, hiding
//! them from the show, another layout or the layout's places again (重设),
//! and cutting, copying and pasting them, from one presentation window to
//! another too. Each is one step to undo.

use super::{CopySlides, CutSlides, DuplicateSlides, NewSlide, PasteSlides, PresentationWindow};
use gpui_kit::*;
use kernova_slides::{ImageData, ImageId, Layout, ShapeKind, Slide, SlideId, SlideSize};
use neo_ui::{MenuItem, PointMenu};
use std::collections::HashMap;

/// Slides cut or copied, with the pictures they show, for any
/// presentation window to paste.
pub(super) struct SlideClipboard {
    slides: Vec<Slide>,
    images: HashMap<ImageId, ImageData>,
    size: SlideSize,
    /// The text put on the system's clipboard with them: while it is still
    /// there, a paste pastes these slides.
    text: String,
}

impl Global for SlideClipboard {}

/// What PowerPoint calls each layout, in its menu of layouts.
pub(super) fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Title => "标题幻灯片",
        Layout::TitleAndContent => "标题和内容",
        Layout::SectionHeader => "节标题",
        Layout::TwoContent => "两栏内容",
        Layout::TitleOnly => "仅标题",
        Layout::Blank => "空白",
    }
}

/// The layout a new slide after one of `layout` gets: the same, but after
/// a title slide a title and content slide, as PowerPoint does.
fn next_layout(layout: Option<Layout>) -> Layout {
    match layout {
        None => Layout::Title,
        Some(Layout::Title) => Layout::TitleAndContent,
        Some(layout) => layout,
    }
}

impl PresentationWindow {
    /// The slides the slide pane has chosen, in their order; the one shown
    /// when it has chosen none.
    pub(super) fn chosen_slides(&self, cx: &App) -> Vec<SlideId> {
        let (keys, _) = self.thumbnails.read(cx).selection();
        let chosen: Vec<SlideId> = self
            .presentation
            .slides()
            .iter()
            .filter(|slide| keys.contains(&slide.id.0))
            .map(|slide| slide.id)
            .collect();
        if !chosen.is_empty() {
            return chosen;
        }
        self.presentation
            .slides()
            .get(self.current)
            .map(|slide| vec![slide.id])
            .unwrap_or_default()
    }

    /// Chooses `slides` in the slide pane and shows `shown`.
    pub(super) fn choose_slides(
        &mut self,
        slides: &[SlideId],
        shown: SlideId,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.presentation.slide_index(shown) else {
            return;
        };
        let keys: Vec<u64> = slides.iter().map(|slide| slide.0).collect();
        self.thumbnails
            .update(cx, |list, cx| list.set_selection(keys, Some(shown.0), cx));
        if index != self.current {
            self.current = index;
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.sync_notes(cx);
        cx.notify();
    }

    // ----- New, copies, delete, move -----------------------------------------

    pub(super) fn new_slide(&mut self, _: &NewSlide, window: &mut Window, cx: &mut Context<Self>) {
        let after = (self.slide_count() > 0).then_some(self.current);
        self.new_slide_after(after, None, window, cx);
    }

    /// Adds a slide after the one at `after`, or first: of `layout`, or of
    /// the layout PowerPoint would give it.
    pub(super) fn new_slide_after(
        &mut self,
        after: Option<usize>,
        layout: Option<Layout>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = after.map_or(0, |after| (after + 1).min(self.slide_count()));
        let layout = layout.unwrap_or_else(|| {
            let before = after.and_then(|after| self.presentation.slides().get(after));
            match before {
                Some(slide) => next_layout(Some(slide.layout)),
                None if self.slide_count() == 0 => next_layout(None),
                None => Layout::TitleAndContent,
            }
        });
        if let Some(added) = self.try_edit(window, cx, |tx| tx.add_slide(index, layout)) {
            self.choose_slides(&[added], added, cx);
        }
    }

    /// Copies of the chosen slides, together after the last of them.
    pub(super) fn duplicate_slides(
        &mut self,
        _: &DuplicateSlides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = self.chosen_slides(cx);
        let Some(last) = chosen
            .last()
            .and_then(|slide| self.presentation.slide_index(*slide))
        else {
            return;
        };
        let copies: Vec<Slide> = chosen
            .iter()
            .filter_map(|id| self.presentation.slide(*id).cloned())
            .collect();
        let added = self.try_edit(window, cx, |tx| {
            copies
                .into_iter()
                .enumerate()
                .map(|(i, copy)| tx.insert_slide(last + 1 + i, copy))
                .collect::<Result<Vec<_>, _>>()
        });
        if let Some(added) = added
            && let Some(first) = added.first().copied()
        {
            self.choose_slides(&added, first, cx);
        }
    }

    /// Deletes slides; the one after them, or before at the end, is shown.
    pub(super) fn delete_slides(
        &mut self,
        keys: &[u64],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doomed: Vec<SlideId> = keys.iter().map(|key| SlideId(*key)).collect();
        let Some(first) = doomed
            .iter()
            .filter_map(|slide| self.presentation.slide_index(*slide))
            .min()
        else {
            return;
        };
        let deleted = self.try_edit(window, cx, |tx| {
            doomed.iter().try_for_each(|slide| tx.delete_slide(*slide))
        });
        if deleted.is_some() {
            self.current = usize::MAX;
            self.show_slide(first, cx);
        }
    }

    /// Moves slides, in their order, to before the slide `before`, or to
    /// the end: a drag in the slide pane.
    pub(super) fn move_slides(
        &mut self,
        keys: &[u64],
        before: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved: Vec<SlideId> = self
            .presentation
            .slides()
            .iter()
            .filter(|slide| keys.contains(&slide.id.0))
            .map(|slide| slide.id)
            .collect();
        if moved.is_empty() {
            return;
        }
        // The order they end in: the others as they were, the moved ones
        // together before `before`.
        let mut order: Vec<SlideId> = self
            .presentation
            .slides()
            .iter()
            .map(|slide| slide.id)
            .filter(|id| !moved.contains(id))
            .collect();
        let at = before
            .and_then(|key| order.iter().position(|id| id.0 == key))
            .unwrap_or(order.len());
        order.splice(at..at, moved.iter().copied());
        let shown = self.presentation.slides().get(self.current).map(|s| s.id);
        let done = self.try_edit(window, cx, |tx| {
            for (to, id) in order.iter().enumerate() {
                tx.move_slide(*id, to)?;
            }
            Ok(())
        });
        if done.is_some() {
            let shown = shown.filter(|id| moved.contains(id)).unwrap_or(moved[0]);
            self.choose_slides(&moved, shown, cx);
        }
    }

    /// Hides the chosen slides from the show, or shows them again when they
    /// are all hidden, as PowerPoint's 隐藏幻灯片 does.
    pub(super) fn toggle_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen_slides(cx);
        let hide = !chosen.iter().all(|id| {
            self.presentation
                .slide(*id)
                .is_some_and(|slide| slide.hidden)
        });
        self.try_edit(window, cx, |tx| {
            chosen.iter().try_for_each(|id| tx.set_hidden(*id, hide))
        });
    }

    /// Whether the chosen slides are all hidden.
    pub(super) fn chosen_hidden(&self, cx: &App) -> bool {
        let chosen = self.chosen_slides(cx);
        !chosen.is_empty()
            && chosen.iter().all(|id| {
                self.presentation
                    .slide(*id)
                    .is_some_and(|slide| slide.hidden)
            })
    }

    /// 版式: the chosen slides take `layout`.
    pub(super) fn apply_layout(
        &mut self,
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = self.chosen_slides(cx);
        self.try_edit(window, cx, |tx| {
            chosen
                .iter()
                .try_for_each(|id| tx.apply_layout(*id, layout))
        });
    }

    /// 重设: the chosen slides' placeholders go back to their layout's
    /// places.
    pub(super) fn reset_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen: Vec<(SlideId, Layout)> = self
            .chosen_slides(cx)
            .into_iter()
            .filter_map(|id| Some((id, self.presentation.slide(id)?.layout)))
            .collect();
        self.try_edit(window, cx, |tx| {
            chosen
                .iter()
                .try_for_each(|(id, layout)| tx.apply_layout(*id, *layout))
        });
    }

    /// The layout of the slide shown, for 版式 to mark.
    pub(super) fn shown_layout(&self) -> Option<Layout> {
        self.presentation
            .slides()
            .get(self.current)
            .map(|slide| slide.layout)
    }

    // ----- The clipboard -----------------------------------------------------

    pub(super) fn copy_slides(&mut self, _: &CopySlides, _: &mut Window, cx: &mut Context<Self>) {
        self.put_on_clipboard(cx);
    }

    pub(super) fn cut_slides(
        &mut self,
        _: &CutSlides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys: Vec<u64> = self.chosen_slides(cx).iter().map(|id| id.0).collect();
        if self.put_on_clipboard(cx) {
            self.delete_slides(&keys, window, cx);
        }
    }

    /// Puts the chosen slides on the clipboard: the slides themselves for
    /// Kernova's windows, their text for other programs.
    fn put_on_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let slides: Vec<Slide> = self
            .chosen_slides(cx)
            .iter()
            .filter_map(|id| self.presentation.slide(*id).cloned())
            .collect();
        if slides.is_empty() {
            return false;
        }
        let images = slides
            .iter()
            .flat_map(|slide| &slide.shapes)
            .filter_map(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => Some(picture.image),
                _ => None,
            })
            .filter_map(|id| Some((id, self.presentation.image(id)?.clone())))
            .collect();
        let mut text = slides
            .iter()
            .map(Slide::plain_text)
            .collect::<Vec<_>>()
            .join("\n\n");
        if text.trim().is_empty() {
            // Something for the system's clipboard to hold, so that the
            // slides are known to be what is on it.
            text = format!("{} 张幻灯片", slides.len());
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        cx.set_global(SlideClipboard {
            slides,
            images,
            size: self.presentation.slide_size(),
            text,
        });
        true
    }

    /// Pastes slides cut or copied in Kernova after the slide shown, their
    /// pictures with them; nothing when something else has been copied
    /// since.
    pub(super) fn paste_slides(
        &mut self,
        _: &PasteSlides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        let Some(copied) = cx.try_global::<SlideClipboard>() else {
            return;
        };
        if on_clipboard.as_deref() != Some(copied.text.as_str()) {
            return;
        }
        let (slides, images) = (copied.slides.clone(), copied.images.clone());
        let resized = copied.size != self.presentation.slide_size();
        let at = if self.slide_count() == 0 {
            0
        } else {
            self.current + 1
        };
        let added = self.try_edit(window, cx, |tx| {
            let mut ids = HashMap::new();
            for (old, data) in images {
                ids.insert(old, tx.add_image(data)?);
            }
            let mut added = Vec::new();
            for (i, mut slide) in slides.into_iter().enumerate() {
                for shape in &mut slide.shapes {
                    if let ShapeKind::Picture(picture) = &mut shape.kind
                        && let Some(id) = ids.get(&picture.image)
                    {
                        picture.image = *id;
                    }
                }
                added.push(tx.insert_slide(at + i, slide)?);
            }
            Ok(added)
        });
        if let Some(added) = added
            && let Some(first) = added.first().copied()
        {
            self.choose_slides(&added, first, cx);
            if resized {
                self.notify(
                    neo_ui::Toast::info(
                        "粘贴的幻灯片来自另一种大小的演示文稿，内容没有按这里的大小缩放。",
                    ),
                    window,
                    cx,
                );
            }
        }
    }

    /// Whether a paste would paste slides.
    pub(super) fn can_paste_slides(&self, cx: &App) -> bool {
        let Some(copied) = cx.try_global::<SlideClipboard>() else {
            return false;
        };
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| text == copied.text)
    }

    // ----- The slide pane's menu ---------------------------------------------

    /// The slide pane's right-click menu, for the slides `keys`.
    pub(super) fn open_slide_menu(
        &mut self,
        keys: Vec<u64>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = cx.entity().downgrade();
        let any = !keys.is_empty();
        let hidden = self.chosen_hidden(cx);
        let can_paste = self.can_paste_slides(cx);
        let layout = self.shown_layout();
        let builder = move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
            let command = |label: &'static str,
                           run: fn(
                &mut PresentationWindow,
                &mut Window,
                &mut Context<PresentationWindow>,
            )| {
                let shown = shown.clone();
                MenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = shown.update(cx, |this, cx| run(this, window, cx));
                })
            };
            let layouts = {
                let shown = shown.clone();
                move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                    Layout::ALL.into_iter().fold(menu, |menu, each| {
                        let shown = shown.clone();
                        menu.item(
                            MenuItem::new(layout_name(each))
                                .checked(layout == Some(each))
                                .on_click(move |_, window, cx| {
                                    let _ = shown
                                        .update(cx, |this, cx| this.apply_layout(each, window, cx));
                                }),
                        )
                    })
                }
            };
            menu.item(
                command("剪切 (Ctrl+X)", |this, window, cx| {
                    this.cut_slides(&CutSlides, window, cx)
                })
                .disabled(!any),
            )
            .item(
                command("复制 (Ctrl+C)", |this, window, cx| {
                    this.copy_slides(&CopySlides, window, cx)
                })
                .disabled(!any),
            )
            .item(
                command("粘贴 (Ctrl+V)", |this, window, cx| {
                    this.paste_slides(&PasteSlides, window, cx)
                })
                .disabled(!can_paste),
            )
            .separator()
            .item(command("新建幻灯片 (Ctrl+M)", |this, window, cx| {
                this.new_slide(&NewSlide, window, cx)
            }))
            .item(
                command("复制幻灯片 (Ctrl+D)", |this, window, cx| {
                    this.duplicate_slides(&DuplicateSlides, window, cx)
                })
                .disabled(!any),
            )
            .item(
                command("删除幻灯片", |this, window, cx| {
                    let keys: Vec<u64> = this.chosen_slides(cx).iter().map(|id| id.0).collect();
                    this.delete_slides(&keys, window, cx)
                })
                .disabled(!any),
            )
            .separator()
            .submenu("版式", layouts)
            .item(
                command("重设幻灯片", |this, window, cx| {
                    this.reset_slides(window, cx)
                })
                .disabled(!any),
            )
            .item(
                command("隐藏幻灯片", |this, window, cx| {
                    this.toggle_hidden(window, cx)
                })
                .checked(hidden)
                .disabled(!any),
            )
            .separator()
            .item(
                command("设置背景格式…", |this, _, cx| {
                    this.open_background_pane(cx)
                })
                .disabled(!any),
            )
        };
        self.context_menu = Some(PointMenu::open(
            at,
            window,
            cx,
            builder,
            |this, window, cx| {
                this.context_menu = None;
                window.focus(&this.thumbnails.focus_handle(cx), cx);
                cx.notify();
            },
        ));
        cx.notify();
    }
}
