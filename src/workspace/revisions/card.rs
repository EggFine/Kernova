//! The card of a tracked change, under its text while the pointer rests on
//! that or once it was gone to: who, when and what, with 接受 and 拒绝.

use super::describe::{describe, put_in_by};
use crate::workspace::byline::Byline;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_document::{TrackedChange, TrackedKind};
use kernova_editor::{Editor, EditorEvent, Resolved, SCROLLBAR_WIDTH};
use neo_ui::Button;
use std::time::Duration;

/// How long the pointer rests on a change before its card opens, and how
/// long the card waits for it to come over.
const OPENS_AFTER: Duration = Duration::from_millis(350);
const CLOSES_AFTER: Duration = Duration::from_millis(250);
/// How wide it is.
const WIDTH: Rems = Rems(16.5);
/// Between it and its text, and the edges of the view.
const GAP: Pixels = px(5.);
const EDGE: Pixels = px(12.);

struct Shown {
    change: TrackedChange,
    /// Where the pointer was. None if the change was gone to, whose card
    /// stays until the cursor goes elsewhere.
    pointer: Option<Point<Pixels>>,
}

pub(in crate::workspace) struct ChangeCard {
    editor: Entity<Editor>,
    shown: Option<Shown>,
    /// Opens it, or closes it, after a moment.
    waits: Option<Task<()>>,
    /// Whether the pointer is on it.
    is_hovered: bool,
    /// Whether a menu is open over the text, which none opens under.
    is_held: bool,
    _subscriptions: Vec<Subscription>,
}

impl ChangeCard {
    pub(in crate::workspace) fn new(
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scrolled = cx.observe(editor, |this, _, cx| {
            if this.shown.is_some() {
                cx.notify();
            }
        });
        let events = cx.subscribe_in(editor, window, |this, editor, event, window, cx| {
            match event {
                EditorEvent::ChangeHovered => {
                    let hovered = editor.read(cx).hovered_change().cloned();
                    this.follow(hovered, window, cx);
                }
                // What it is about may be no more.
                EditorEvent::Edited => this.hide(cx),
                EditorEvent::SelectionChanged => {
                    let was_gone_to = |shown: &Shown| shown.pointer.is_none();
                    let here = editor.read(cx).change_here();
                    let has_left = |shown: &Shown| Some(&shown.change) != here.as_ref();
                    if this
                        .shown
                        .as_ref()
                        .is_some_and(|s| was_gone_to(s) && has_left(s))
                    {
                        this.hide(cx);
                    }
                }
                _ => {}
            }
        });
        ChangeCard {
            editor: editor.clone(),
            shown: None,
            waits: None,
            is_hovered: false,
            is_held: false,
            _subscriptions: vec![scrolled, events],
        }
    }

    /// Shows the card of the change that is selected.
    pub(in crate::workspace) fn show_by_text(
        &mut self,
        change: TrackedChange,
        cx: &mut Context<Self>,
    ) {
        self.waits = None;
        self.shown = Some(Shown {
            change,
            pointer: None,
        });
        cx.notify();
    }

    /// Closes it and keeps it closed, or lets it open again.
    pub(in crate::workspace) fn hold(&mut self, held: bool, cx: &mut Context<Self>) {
        self.is_held = held;
        if held {
            self.hide(cx);
        }
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.waits = None;
        self.is_hovered = false;
        if self.shown.take().is_some() {
            cx.notify();
        }
    }

    /// The pointer went onto a change, or off it.
    fn follow(
        &mut self,
        hovered: Option<TrackedChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown.as_ref();
        self.waits = match hovered {
            Some(hovered) if shown.is_some_and(|shown| shown.change == hovered) => None,
            Some(hovered) => Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(OPENS_AFTER).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let editor = this.editor.read(cx);
                    if !this.is_held && editor.hovered_change() == Some(&hovered) {
                        this.shown = Some(Shown {
                            change: hovered,
                            pointer: Some(window.mouse_position()),
                        });
                        cx.notify();
                    }
                });
            })),
            None if shown.is_some_and(|shown| shown.pointer.is_some()) => {
                Some(self.close_soon(window, cx))
            }
            None => None,
        };
    }

    fn close_soon(&self, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CLOSES_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                let is_on_text = this.editor.read(cx).hovered_change().is_some();
                if !this.is_hovered && !is_on_text {
                    this.hide(cx);
                }
            });
        })
    }

    fn hover(&mut self, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_hovered = hovered;
        let is_by_pointer = (self.shown.as_ref()).is_some_and(|shown| shown.pointer.is_some());
        self.waits = (!hovered && is_by_pointer).then(|| self.close_soon(window, cx));
    }

    fn resolve(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(shown) = self.shown.take() {
            self.hide(cx);
            self.editor.update(cx, |editor, cx| {
                editor.resolve_changes(Resolved::One(shown.change), accept, window, cx);
                window.focus(&editor.focus_handle(cx), cx);
            });
        }
        cx.notify();
    }

    /// Goes to the other end of what was moved, and shows its card there.
    fn go_to(&mut self, change: TrackedChange, window: &mut Window, cx: &mut Context<Self>) {
        self.is_hovered = false;
        self.editor.update(cx, |editor, cx| {
            editor.go_to_change(&change, window, cx);
            window.focus(&editor.focus_handle(cx), cx);
        });
        self.show_by_text(change, cx);
    }

    fn draw(&self, change: &TrackedChange, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let editor = self.editor.read(cx);
        let doc = editor.document();
        let by = Byline::new(&change.by, editor.color_of(&change.by.author));
        let did = describe(doc, change);
        let mut said = format!("{}{did}", by.name);
        if let Some(written) = &by.written {
            said += &format!("，{}", written.short);
        }
        let before = put_in_by(doc, change);
        let other_end = editor.other_end(change);
        let go = other_end.map(|other| {
            let label = match change.kind {
                TrackedKind::MovedAway => "转到新处",
                _ => "转到原处",
            };
            Button::new("go-to-other-end")
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to(other.clone(), window, cx);
                }))
        });
        let both = go.is_some().then_some("接受或拒绝时，两处会一起处理。");
        let muted = theme.muted_foreground;
        v_flex()
            .id("change-card")
            .w(WIDTH)
            .gap_2()
            .px_3()
            .py_2p5()
            .rounded(neo_look::radius_lg(cx))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .block_mouse_except_scroll()
            .role(Role::Group)
            .aria_label(said)
            .on_hover(
                cx.listener(|this, hovered: &bool, window, cx| this.hover(*hovered, window, cx)),
            )
            .child(by.draw("change-time", cx))
            .child(div().text_sm().whitespace_normal().child(did))
            .children(before.map(|before| div().text_xs().text_color(muted).child(before)))
            .children(both.map(|both| div().text_xs().text_color(muted).child(both)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("accept-change")
                            .outline()
                            .xsmall()
                            .icon(IconName::Check)
                            .label("接受")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.resolve(true, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("reject-change")
                            .outline()
                            .xsmall()
                            .icon(IconName::X)
                            .label("拒绝")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.resolve(false, window, cx)),
                            ),
                    )
                    .children(go),
            )
            .test_support()
            .into_any_element()
    }

    /// Lays it out under its text, or over it where there is no room, in the
    /// view. The editor is laid out by now, so that is where the text is.
    fn lay_out(
        this: &Entity<Self>,
        view: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let card = this.read(cx);
        let shown = card.shown.as_ref()?;
        let (change, pointer) = (shown.change.clone(), shown.pointer);
        let near = pointer.unwrap_or(view.origin);
        let place = card.editor.read(cx).place_of_change(&change, near)?;
        if place.bottom() < view.top() || place.top() > view.bottom() {
            return None;
        }
        let mut element = this.update(cx, |this, cx| this.draw(&change, cx));
        let size = element.layout_as_root(AvailableSpace::min_size(), window, cx);
        let below = place.bottom() + GAP;
        let above = place.top() - GAP - size.height;
        let has_room = below + size.height <= view.bottom() - EDGE;
        let top = if has_room || above < view.top() {
            below
        } else {
            above
        };
        let left = pointer.map_or(place.left(), |pointer| pointer.x - px(24.));
        let most = view.right() - SCROLLBAR_WIDTH - EDGE - size.width;
        let left = left.min(most).max(view.left() + EDGE);
        window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
            element.prepaint_at(point(left, top), window, cx)
        });
        Some(element)
    }
}

impl Render for ChangeCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        div()
            .absolute()
            .inset_0()
            .children(self.shown.is_some().then(|| {
                canvas(
                    move |view, window, cx| Self::lay_out(&this, view, window, cx),
                    |view, card, window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
                            if let Some(mut card) = card {
                                card.paint(window, cx);
                            }
                        })
                    },
                )
                .size_full()
            }))
    }
}
