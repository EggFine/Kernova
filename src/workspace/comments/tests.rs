//! The cards, driven as a person drives them.

use super::super::Workspace;
use super::super::ribbon::tests::{open, settle};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Focusable as _, Pixels, TestAppContext,
    VisualTestContext, Window, point, px, size,
};
use kernova_document::{
    Comment, Document, Moment, Origin, Paragraph, Position, Range, Stamp, StoryId, StyleId,
};
use kernova_editor::{Editor, comment_text};
use neo_look::{Look, Motion};

/// Wide enough for the cards beside a page, and not.
const WIDE: f32 = 1300.;
const NARROW: f32 = 960.;
/// Too narrow for the whole width of a page.
const NARROWEST: f32 = 700.;

fn editor(workspace: &Entity<Workspace>, cx: &impl AppContext) -> Entity<Editor> {
    cx.read_entity(workspace, |workspace, _| workspace.editor.clone())
}

/// A document of `count` lines, those of `lines` with a comment.
fn commented(count: usize, lines: std::ops::Range<usize>) -> Document {
    let mut builder = Document::builder();
    for line in 0..count {
        builder.push(Paragraph::with_text(format!("第{line:02}行有些文字。")));
    }
    let mut doc = builder.build();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    doc.edit(Origin::User, |tx| {
        for line in lines {
            let block = &blocks[line];
            let on = Range::new(Position::new(*block, 0), Position::new(*block, 8));
            let at: Moment = "2026-12-01T09:30:00+08:00".parse().unwrap();
            let said =
                Paragraph::with_text(format!("意见{line}")).with_style(StyleId::COMMENT_TEXT);
            let by = ["张三", "李四"][line % 2];
            tx.add_comment(on, Comment::new(Stamp::new(by, at)), vec![said])?;
        }
        Ok(())
    })
    .unwrap();
    doc
}

fn show(
    doc: Document,
    workspace: &Entity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
) -> Vec<StoryId> {
    editor(workspace, cx).update(cx, |editor, cx| editor.set_document(doc, cx));
    settle(window, cx);
    threads(workspace, cx)
}

fn threads(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<StoryId> {
    let editor = editor(workspace, cx);
    cx.read(|cx| {
        let threads = editor.read(cx).comment_threads();
        threads.iter().map(|thread| thread.id).collect()
    })
}

/// What each comment says, a thread to a line.
fn said(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<String> {
    let editor = editor(workspace, cx);
    cx.read(|cx| {
        let editor = editor.read(cx);
        let threads = editor.comment_threads();
        let line = threads.iter().map(|thread| {
            let texts = thread
                .comments()
                .map(|id| comment_text(editor.document(), id));
            texts.collect::<Vec<_>>().join(" / ")
        });
        line.collect()
    })
}

fn act(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .expect("window is open");
    settle(window, cx);
}

fn card(id: StoryId) -> String {
    format!("comment-{id}")
}

fn bounds(id: &str, window: AnyWindowHandle, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
    let id = id.to_owned();
    cx.update_window(window, |_, window, _| {
        window.try_find(id).map(|found| found.bounds())
    })
    .expect("window is open")
}

#[gpui_kit::test]
async fn a_comment_is_written_on_its_card_and_posted(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    act(window, cx, |window, cx| {
        window.input("这一句有问题", cx);
        window.press("ctrl-a", cx);
        window.press("ctrl-alt-m", cx);
    });
    assert!(bounds("new-comment", window, cx).is_some());
    assert_eq!(said(&workspace, cx), [""; 0], "not in the document yet");
    act(window, cx, |window, cx| window.input("哪里有问题？", cx));
    act(window, cx, |window, cx| window.press("ctrl-enter", cx));
    assert_eq!(said(&workspace, cx), ["哪里有问题？"]);
    assert!(bounds("new-comment", window, cx).is_none());
    let id = threads(&workspace, cx)[0];
    // Typing now goes nowhere, not over the text the comment is on, which
    // is still selected.
    act(window, cx, |window, cx| {
        let label = window.find(card(id)).label().map(str::to_owned);
        assert!(label.unwrap().contains("哪里有问题？"));
        window.input("x", cx);
    });
    // Enter to answer, Esc back to the text, and back in one step each.
    act(window, cx, |window, cx| window.press("enter", cx));
    act(window, cx, |window, cx| window.input("这里。", cx));
    act(window, cx, |window, cx| window.press("ctrl-enter", cx));
    assert_eq!(said(&workspace, cx), ["哪里有问题？ / 这里。"]);
    act(window, cx, |window, cx| window.press("escape", cx));
    act(window, cx, |window, cx| window.press("ctrl-z", cx));
    assert_eq!(said(&workspace, cx), ["哪里有问题？"]);
    act(window, cx, |window, cx| window.press("ctrl-z", cx));
    assert_eq!(said(&workspace, cx), [""; 0]);
    let editor = editor(&workspace, cx);
    let text = cx.read(|cx| editor.read(cx).document().plain_text());
    assert_eq!(text.trim(), "这一句有问题");
}

#[gpui_kit::test]
async fn what_was_written_stays_until_it_is_posted_or_given_up(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    let ids = show(commented(6, 0..2), &workspace, window, cx);
    // Nothing written: Esc gives the new comment up.
    act(window, cx, |window, cx| window.press("ctrl-alt-m", cx));
    act(window, cx, |window, cx| window.press("escape", cx));
    assert!(bounds("new-comment", window, cx).is_none());
    // Something written: it waits, and Ctrl+Alt+M goes back to it.
    act(window, cx, |window, cx| window.press("ctrl-alt-m", cx));
    act(window, cx, |window, cx| window.input("还没", cx));
    act(window, cx, |window, cx| window.press("escape", cx));
    assert!(bounds("new-comment", window, cx).is_some());
    act(window, cx, |window, cx| window.press("ctrl-alt-m", cx));
    act(window, cx, |window, cx| window.input("想好", cx));
    act(window, cx, |window, cx| window.press("ctrl-enter", cx));
    assert!(said(&workspace, cx).contains(&"还没想好".to_owned()));
    // So does a reply, while another card is at work in.
    let reply = ids[0];
    act(window, cx, |window, cx| window.click(card(reply), cx));
    act(window, cx, |window, cx| window.press("enter", cx));
    act(window, cx, |window, cx| window.input("半句", cx));
    act(window, cx, |window, cx| window.click(card(ids[1]), cx));
    act(window, cx, |window, cx| window.click(card(reply), cx));
    act(window, cx, |window, cx| window.press("enter", cx));
    act(window, cx, |window, cx| window.press("ctrl-enter", cx));
    let replied = said(&workspace, cx).contains(&"意见0 / 半句".to_owned());
    assert!(replied, "{:?}", said(&workspace, cx));
}

#[gpui_kit::test]
async fn cards_keep_off_each_other_and_the_one_at_work_in_is_by_its_text(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    let ids = show(commented(20, 12..15), &workspace, window, cx);
    let editor = editor(&workspace, cx);
    for active in &ids {
        act(window, cx, |_, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_active_comment(Some(*active), cx)
            })
        });
        let cards: Vec<Bounds<Pixels>> = (ids.iter())
            .filter_map(|id| bounds(&card(*id), window, cx))
            .collect();
        assert!(cards.len() > 1);
        for pair in cards.windows(2) {
            assert!(pair[0].bottom() < pair[1].top(), "{cards:?}");
        }
        let places = cx.read(|cx| editor.read(cx).comment_places()).unwrap();
        assert!(places.is_beside);
        let anchor = places
            .anchors
            .iter()
            .find(|anchor| anchor.id == Some(*active));
        let anchor = anchor.unwrap();
        let own = bounds(&card(*active), window, cx).unwrap();
        assert!(own.left() > anchor.page_right && own.right() < places.view.right());
        assert!(
            own.top() < anchor.bottom && own.bottom() > anchor.top,
            "{own:?} {anchor:?}"
        );
    }
}

#[gpui_kit::test]
async fn the_pages_make_way_sideways_only(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    cx.update(|cx| {
        neo_look::choose(Look::default().with_motion(Motion::Full), cx);
        cx.set_reduce_motion(false);
    });
    show(commented(60, 0..0), &workspace, window, cx);
    let editor = editor(&workspace, cx);
    act(window, cx, |window, cx| {
        for _ in 0..30 {
            window.press("down", cx);
        }
    });
    let caret = |cx: &TestAppContext| cx.read(|cx| editor.read(cx).caret_bounds()).unwrap().origin;
    let before = caret(cx);
    cx.update_window(window, |_, window, cx| window.press("ctrl-alt-m", cx))
        .unwrap();
    let mut places = Vec::new();
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        places.push(caret(cx));
    }
    assert!(places.iter().all(|at| at.y == before.y), "{places:?}");
    let last = *places.last().unwrap();
    assert!(last.x < before.x - px(100.), "{before:?} {last:?}");
    assert!(places.windows(2).all(|pair| pair[1].x <= pair[0].x));
    let on_the_way = places.iter().filter(|at| at.x < before.x && at.x > last.x);
    assert!(on_the_way.count() > 3, "it moves, not jumps: {places:?}");
    // Without motion it is there at once.
    cx.update(|cx| neo_look::choose(Look::default().with_motion(Motion::Off), cx));
    cx.update_window(window, |_, window, cx| {
        window.press("escape", cx);
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(caret(cx), before);
}

#[gpui_kit::test]
async fn a_narrow_window_has_bubbles_that_open_the_cards(cx: &mut TestAppContext) {
    let (window, workspace) = open(NARROW, cx).await;
    let ids = show(commented(6, 0..3), &workspace, window, cx);
    let bubble = |id: StoryId| format!("comment-bubble-{id}");
    let bubbles: Vec<Bounds<Pixels>> = (ids.iter())
        .map(|id| bounds(&bubble(*id), window, cx).expect("a bubble"))
        .collect();
    assert!(
        bubbles
            .windows(2)
            .all(|pair| pair[0].bottom() < pair[1].top())
    );
    assert!(
        ids.iter()
            .all(|id| bounds(&card(*id), window, cx).is_none())
    );
    act(window, cx, |window, cx| window.click(bubble(ids[1]), cx));
    let open = bounds(&card(ids[1]), window, cx).expect("its card");
    assert!(
        bubbles.iter().all(|bubble| !bubble.intersects(&open)),
        "the other bubbles stay in reach"
    );
    // Esc puts it away, and so does the cursor going elsewhere.
    act(window, cx, |window, cx| window.press("escape", cx));
    assert!(bounds(&card(ids[1]), window, cx).is_none());
    act(window, cx, |window, cx| window.click(bubble(ids[0]), cx));
    assert!(bounds(&card(ids[0]), window, cx).is_some());
    act(window, cx, |window, cx| {
        let text = editor(&workspace, cx).focus_handle(cx);
        window.focus(&text, cx);
        window.press("ctrl-end", cx);
    });
    assert!(bounds(&card(ids[0]), window, cx).is_none());
    // A click on the tinted text opens it too, and typing there puts it
    // away.
    act(window, cx, |window, cx| window.press("ctrl-home", cx));
    assert!(bounds(&card(ids[0]), window, cx).is_none());
    let caret = editor(&workspace, cx);
    let caret = cx
        .read(|cx| caret.read(cx).caret_bounds())
        .expect("a caret");
    let on_text = caret.center() + point(px(20.), px(0.));
    VisualTestContext::from_window(window, cx).simulate_click(on_text, Default::default());
    settle(window, cx);
    assert!(bounds(&card(ids[0]), window, cx).is_some());
    act(window, cx, |window, cx| window.input("字", cx));
    assert!(bounds(&card(ids[0]), window, cx).is_none());
    // A wider window has the cards beside the page.
    cx.simulate_window_resize(window, size(px(WIDE), px(820.)));
    settle(window, cx);
    assert!(bounds(&bubble(ids[0]), window, cx).is_none());
    assert!(bounds(&card(ids[0]), window, cx).is_some());
}

#[gpui_kit::test]
async fn the_keyboard_goes_to_the_cards_and_back(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    let ids = show(commented(6, 0..3), &workspace, window, cx);
    let active = |cx: &TestAppContext| {
        let editor = editor(&workspace, cx);
        cx.read(|cx| editor.read(cx).active_comment())
    };
    let is_in_text = |cx: &mut TestAppContext| {
        let editor = editor(&workspace, cx);
        cx.update_window(window, |_, window, cx| {
            editor.focus_handle(cx).is_focused(window)
        })
        .unwrap()
    };
    act(window, cx, |window, cx| window.press("alt-f12", cx));
    assert!(!is_in_text(cx));
    let first = active(cx).unwrap();
    act(window, cx, |window, cx| window.press("down", cx));
    let second = active(cx).unwrap();
    assert_ne!(first, second);
    act(window, cx, |window, cx| window.press("up", cx));
    assert_eq!(active(cx), Some(first));
    act(window, cx, |window, cx| window.press("alt-f12", cx));
    assert!(is_in_text(cx));
    assert_eq!(ids.len(), 3);
}

#[gpui_kit::test]
async fn threads_are_resolved_reopened_and_removed(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    let ids = show(commented(6, 0..3), &workspace, window, cx);
    let id = ids[1];
    let is_done = |cx: &TestAppContext| {
        let editor = editor(&workspace, cx);
        cx.read(|cx| editor.read(cx).document().comment(id).unwrap().done)
    };
    let tall = bounds(&card(id), window, cx).unwrap().size.height;
    act(window, cx, |window, cx| window.click(card(id), cx));
    act(window, cx, |window, cx| {
        window.click(format!("resolve-{id}"), cx)
    });
    assert!(is_done(cx));
    let folded = bounds(&card(id), window, cx).unwrap().size.height;
    assert!(folded < tall, "one line: {folded:?} {tall:?}");
    act(window, cx, |window, cx| window.click(card(id), cx));
    act(window, cx, |window, cx| window.click("reopen", cx));
    assert!(!is_done(cx));
    // 审阅's 删除 removes the one the cursor is in the text of.
    act(window, cx, |window, cx| {
        window.click("ribbon-tab-review", cx)
    });
    act(window, cx, |window, cx| window.click("next-comment", cx));
    act(window, cx, |window, cx| window.click("delete-comment", cx));
    assert_eq!(threads(&workspace, cx).len(), 2);
    act(window, cx, |window, cx| window.press("ctrl-z", cx));
    assert_eq!(threads(&workspace, cx), ids);
    // 显示批注 hides them, and the pages go back to the middle.
    act(window, cx, |window, cx| window.click("show-comments", cx));
    assert!(
        ids.iter()
            .all(|id| bounds(&card(*id), window, cx).is_none())
    );
}

#[gpui_kit::test]
async fn a_card_at_the_end_of_the_view_scrolls_in(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    show(commented(30, 0..1), &workspace, window, cx);
    act(window, cx, |window, cx| window.press("ctrl-end", cx));
    act(window, cx, |window, cx| window.press("ctrl-alt-m", cx));
    act(window, cx, |window, cx| window.input("一\n二\n三\n四", cx));
    let editor = editor(&workspace, cx);
    let view = cx.read(|cx| editor.read(cx).comment_places()).unwrap().view;
    let own = bounds("new-comment", window, cx).unwrap();
    assert!(own.bottom() <= view.bottom(), "{own:?} in {view:?}");
}

/// What a screen reader says of what has the focus: its role and its name.
fn focused(cx: &mut VisualTestContext) -> (String, String) {
    let json = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree: serde_json::Value =
        serde_json::from_str(&json.unwrap_or_default()).unwrap_or_default();
    let node = &tree["nodes"][tree["gpui_focus"].as_str().unwrap_or_default()];
    let text = |of: &str| node["aria"][of].as_str().unwrap_or_default().to_owned();
    (text("role"), text("label"))
}

#[gpui_kit::test]
async fn a_screen_reader_is_told_what_the_cards_and_their_parts_are(cx: &mut TestAppContext) {
    let (window, workspace) = open(WIDE, cx).await;
    show(commented(6, 0..3), &workspace, window, cx);
    let mut cx = VisualTestContext::from_window(window, cx);
    cx.update(|window, _| window.activate_window());
    cx.simulate_accessibility_activation();
    let mut press = |key: &str| {
        cx.simulate_keystrokes(key);
        settle(window, &mut cx);
        focused(&mut cx)
    };
    let is_card = |(role, name): (String, String), of: &str, says: &str| {
        assert_eq!(role, "Comment");
        assert!(name.starts_with(of) && name.ends_with(says), "{name}");
    };
    is_card(press("alt-f12"), "张三的批注，", "：意见0");
    let part = |role: &str, name: &str| (role.to_owned(), name.to_owned());
    assert_eq!(press("tab"), part("Button", "解决"));
    assert_eq!(press("tab"), part("Button", "更多"));
    assert_eq!(press("tab"), part("MultilineTextInput", "回复"));
    is_card(press("tab"), "李四的批注，", "：意见1");
    is_card(press("down"), "张三的批注，", "：意见2");
    is_card(press("shift-tab"), "李四的批注，", "：意见1");
    assert_eq!(press("escape").0, "MultilineTextInput", "the text");
    // A new comment's box says what it is for.
    assert_eq!(press("ctrl-alt-m"), part("MultilineTextInput", "批注"));
}

#[gpui_kit::test]
async fn bubbles_stay_at_the_page_s_edge_and_never_cover_the_text(cx: &mut TestAppContext) {
    let (window, workspace) = open(NARROWEST, cx).await;
    let ids = show(commented(6, 0..2), &workspace, window, cx);
    let editor = editor(&workspace, cx);
    let places = |cx: &mut TestAppContext| {
        let editor = editor.clone();
        cx.read(|cx| editor.read(cx).comment_places())
            .expect("places")
    };
    let page_right = places(cx).anchors[0].page_right;
    assert!(
        page_right > px(NARROWEST),
        "the page goes on beyond the window"
    );
    let bubble = format!("comment-bubble-{}", ids[0]);
    let is_clear = |found: Option<Bounds<Pixels>>, page_right: Pixels| {
        found.is_none_or(|found| (found.center().x - page_right).abs() < px(1.))
    };
    assert!(is_clear(bounds(&bubble, window, cx), page_right));
    // Its card is all in sight nevertheless.
    act(window, cx, |window, cx| {
        workspace.update(cx, |workspace, cx| {
            let cards = workspace.comments.clone();
            cards.update(cx, |cards, cx| cards.step(true, window, cx));
        })
    });
    let open = bounds(&card(ids[0]), window, cx).expect("its card");
    assert!(
        open.left() >= px(0.) && open.right() <= px(NARROWEST),
        "{open:?}"
    );
}
