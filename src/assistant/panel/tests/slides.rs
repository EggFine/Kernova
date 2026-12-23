//! The same in the presentation window.

use super::seat::{self, Does, Model, Seat, choose, results, take_back};
use crate::assistant::Keys;
use crate::assistant::panel::Bring;
use crate::assistant::tests::init;
use crate::file_window::{By, FileWindow as _};
use crate::slides::PresentationWindow;
use gpui_kit::{Entity, TestAppContext};
use kernova_format::PresentationFormat;
use kernova_mcp::tools::{Prepared, prepare};
use kernova_slides::{Layout, Origin, Presentation};
use serde_json::{Value, json};
use std::ops::Deref;

struct Desk {
    seat: Seat,
    deck: Entity<PresentationWindow>,
}

impl Deref for Desk {
    type Target = Seat;

    fn deref(&self) -> &Seat {
        &self.seat
    }
}

const TITLES: [&str; 3] = ["开头", "中间", "结尾"];

/// Three slides of a title and a list, the second with notes.
fn sample() -> Presentation {
    let mut presentation = Presentation::new();
    presentation
        .edit(Origin::User, |tx| {
            for (place, title) in TITLES.iter().enumerate() {
                let slide = tx.add_slide(place, Layout::TitleAndContent)?;
                let shapes: Vec<_> = tx.presentation().slides()[place]
                    .shapes
                    .iter()
                    .map(|shape| shape.id)
                    .collect();
                tx.set_text(shapes[0], title)?;
                tx.set_text(shapes[1], &format!("{title}的要点"))?;
                if place == 1 {
                    tx.set_notes(slide, "别说出去")?;
                }
            }
            Ok(())
        })
        .expect("the sample");
    presentation
}

/// A window with [`sample`], its first slide shown.
fn desk(model: &Model, cx: &mut TestAppContext) -> Desk {
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    cx.update(|cx| {
        kernova_editor::init(cx);
        crate::slides::bind_keys(cx);
    });
    choose(model, cx);
    let opening = cx.update(crate::slides::open_window);
    cx.run_until_parked();
    let (window, deck) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("the window");
    let path = dir.join("deck.knp");
    kernova_format::presentation::save(&path, PresentationFormat::Native, &sample())
        .expect("saved");
    let seat = Seat::new(window, deck.clone(), dir, cx);
    seat.update(cx, |window, cx| {
        deck.update(cx, |deck, cx| deck.load(path, window, cx));
    });
    seat.settle(cx);
    let desk = Desk { seat, deck };
    assert_eq!(desk.titles(cx), TITLES);
    desk
}

fn context(asked: &Value) -> Value {
    seat::context("presentation", asked)
}

impl Desk {
    fn with<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&Presentation) -> R) -> R {
        cx.update(|cx| f(self.deck.read(cx).open_file(cx).content()))
    }

    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.with(cx, |deck| {
            let slides = deck.slides().iter();
            slides.map(|it| it.title().unwrap_or_default()).collect()
        })
    }

    /// The ids of a slide and of the shapes on it.
    fn ids(&self, slide: usize, cx: &mut TestAppContext) -> (String, Vec<String>) {
        self.with(cx, |deck| {
            let slide = &deck.slides()[slide];
            let shapes = slide.shapes.iter().map(|shape| shape.id.to_string());
            (slide.id.to_string(), shapes.collect())
        })
    }

    /// The title of the slide shown.
    fn shown(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| {
            let open = self.deck.read(cx).open_file(cx);
            open.content().slide(open.selection().slide?)?.title()
        })
    }

    fn open(&self, cx: &mut TestAppContext) {
        self.press("alt-i", "cmd-alt-i", cx);
    }

    /// Someone else than the assistant changes the text of a shape.
    fn others_set(&self, shape: &str, text: &str, cx: &mut TestAppContext) {
        let args = json!({ "shape": shape, "paragraphs": [text] });
        self.update(cx, |window, cx| {
            self.deck.update(cx, |deck, cx| {
                let made = match prepare("set_slide_text", &args, &deck.open_file(cx)) {
                    Ok(Prepared::Edit(edit)) => {
                        deck.make_edit(By::Agent("AI".into()), edit, window, cx)
                    }
                    _ => panic!("an edit"),
                };
                made.expect("the text is set");
            });
        });
        self.settle(cx);
    }

    fn bring(&self, bring: Bring, cx: &mut TestAppContext) {
        self.assistant(cx)
            .update(cx, |assistant, _| assistant.bring = Some(bring));
    }
}

#[gpui_kit::test]
async fn all_the_slides_go_along_by_themselves(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好。")]);
    let desk = desk(&model, cx);
    desk.press("pagedown", "pagedown", cx);
    desk.open(cx);
    desk.ask("说说", cx);
    let context = context(&model.asked());
    assert_eq!(context["brought"], "presentation");
    let slides = context["slides"].as_array().expect("slides");
    assert_eq!(slides.len(), 3);
    assert_eq!(slides[2]["number"], 3);
    assert_eq!(context["shown_slide"], slides[1]["id"]);
    assert_eq!(desk.brought(cx), "整份演示文稿，共 3 页，正在看第 2 页");
}

#[gpui_kit::test]
async fn only_the_slide_shown_goes_along_and_can_be_reached(cx: &mut TestAppContext) {
    // The sample's ids are the same each time it is opened.
    let probe = desk(&Model::new(Vec::new()), cx);
    let (first, second) = (probe.ids(0, cx), probe.ids(1, cx));
    drop(probe);
    let body = second.1[1].clone();
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                ("read_slides", json!({ "from": first.0 })),
                ("find_in_slides", json!({ "query": "要点" })),
                (
                    "set_slide_text",
                    json!({ "shape": first.1[0], "paragraphs": ["改"] }),
                ),
                (
                    "edit_slides",
                    json!({ "action": "delete", "slides": [first.0] }),
                ),
                (
                    "set_slide_text",
                    json!({ "shape": body, "paragraphs": ["短一点"] }),
                ),
            ],
        ),
        Does::Says("改好了。"),
    ]);
    let desk = desk(&model, cx);
    desk.press("pagedown", "pagedown", cx);
    desk.open(cx);
    desk.bring(Bring::Shown, cx);
    desk.ask("精简这一页", cx);

    let asked = model.asked();
    let sent = asked.to_string();
    assert!(!sent.contains("开头") && !sent.contains("结尾"), "{sent}");
    let context = context(&asked);
    assert_eq!(context["brought"], "slides");
    // It is the second slide of all, not the first of those brought.
    assert_eq!(context["slides"][0]["number"], 2);
    assert_eq!(desk.brought(cx), "第 2 页");
    let results = results(&model.asked());
    let all = results.concat();
    assert!(!all.contains("开头") && !all.contains("结尾"), "{all}");
    for refused in [0, 2, 3] {
        assert!(results[refused].starts_with("Error"), "{results:?}");
    }
    assert_eq!(desk.titles(cx), TITLES);
    assert_eq!(desk.answer(cx).2[1..], ["改写了第 2 页的文字"]);
}

#[gpui_kit::test]
async fn what_it_changes_for_a_question_is_one_step_to_take_back(cx: &mut TestAppContext) {
    let probe = desk(&Model::new(Vec::new()), cx);
    let (first, second) = (probe.ids(0, cx), probe.ids(1, cx));
    drop(probe);
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                (
                    "add_slides",
                    json!({ "after": "start", "slides": [{ "title": "封面" }] }),
                ),
                (
                    "set_slide_text",
                    json!({ "shape": second.1[0], "paragraphs": ["中段"] }),
                ),
            ],
        ),
        Does::Calls(
            "",
            vec![(
                "set_slide_properties",
                json!({ "slides": [first.0], "notes": "慢一点说" }),
            )],
        ),
        Does::Says("好了。"),
    ]);
    let desk = desk(&model, cx);
    desk.press("pagedown", "pagedown", cx);
    assert_eq!(desk.shown(cx).as_deref(), Some("中间"));
    desk.open(cx);
    desk.ask("加个封面", cx);
    assert_eq!(desk.titles(cx), ["封面", "开头", "中段", "结尾"]);
    assert_eq!(
        desk.answer(cx).2,
        ["新加了第 1 页", "改写了第 3 页的文字", "写了第 2 页的备注"]
    );
    // The user still looks at the slide they looked at.
    assert_eq!(desk.shown(cx).as_deref(), Some("中段"));
    let id = desk.last_id(cx);
    desk.click(take_back(id), cx);
    assert_eq!(desk.titles(cx), TITLES);
    assert_eq!(desk.shown(cx).as_deref(), Some("中间"));
    assert!(!desk.has(take_back(id), cx));
}

#[gpui_kit::test]
async fn what_was_changed_since_stays_when_a_change_is_taken_back(cx: &mut TestAppContext) {
    let probe = desk(&Model::new(Vec::new()), cx);
    let (first, second) = (probe.ids(0, cx), probe.ids(1, cx));
    drop(probe);
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![(
                "set_slide_text",
                json!({ "shape": second.1[0], "paragraphs": ["中段"] }),
            )],
        ),
        Does::Says("改好了。"),
        Does::Calls(
            "",
            vec![(
                "add_slides",
                json!({ "after": first.0, "slides": [{ "title": "目录" }] }),
            )],
        ),
        Does::Says("加好了。"),
    ]);
    let desk = desk(&model, cx);
    desk.open(cx);
    desk.ask("改短", cx);
    let changed = desk.last_id(cx);
    // Another text on the same slide, and another slide's title.
    desk.others_set(&second.1[1], "后来写的", cx);
    desk.others_set(&first.1[0], "开场", cx);
    desk.click(take_back(changed), cx);
    assert_eq!(desk.titles(cx), ["开场", "中间", "结尾"]);
    let kept = desk.with(cx, |deck| deck.slides()[1].shapes[1].plain_text());
    assert_eq!(kept, "后来写的");

    // A slide it added goes back only as it added it.
    desk.ask("加个目录", cx);
    let added = desk.last_id(cx);
    assert_eq!(desk.titles(cx), ["开场", "目录", "中间", "结尾"]);
    assert!(desk.has(take_back(added), cx));
    let title = desk.ids(1, cx).1[0].clone();
    desk.others_set(&title, "我的目录", cx);
    assert!(!desk.has(take_back(added), cx));
    assert_eq!(desk.titles(cx)[1], "我的目录");
}

#[gpui_kit::test]
async fn the_shapes_selected_go_along_alone(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好。")]);
    let desk = desk(&model, cx);
    desk.press("tab", "tab", cx);
    desk.open(cx);
    desk.bring(Bring::Selected, cx);
    desk.ask("改短", cx);
    let asked = model.asked();
    let sent = asked.to_string();
    assert!(
        !sent.contains("开头的要点") && !sent.contains("中间"),
        "{sent}"
    );
    assert_eq!(context(&asked)["brought"], "shapes");
    assert_eq!(desk.brought(cx), "第 1 页选中的 1 个对象");
}
