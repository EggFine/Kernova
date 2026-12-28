//! The document window's sidebar, driven as a person drives it, with a
//! server on this computer in the model's place: what goes to it, what it
//! may touch, and what the user can take back.

mod outside;
mod seat;
mod slides;
mod workbook;

use super::{Doing, End, Entry};
use crate::assistant::Keys;
use crate::assistant::tests::{files_in, init};
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, EntityInputHandler as _, Focusable as _, TestAppContext};
use kernova_ai::ErrorKind;
use kernova_document::{
    BlockId, Document, EditError, Origin, PageEdge, PageKind, Paragraph, Position, SectionId,
    TrackedChange, TrackedKind, Tx,
};
use kernova_editor::Editor;
use seat::{Does, Model, Seat, choose, results, retry, take_back};
use serde_json::{Value, json};
use std::ops::Deref;

// ----- The window -----------------------------------------------------------

struct Desk {
    seat: Seat,
    workspace: Entity<Workspace>,
    editor: Entity<Editor>,
}

impl Deref for Desk {
    type Target = Seat;

    fn deref(&self) -> &Seat {
        &self.seat
    }
}

const TEXTS: [&str; 5] = ["标题", "第一段", "第二段", "第三段", "尾巴"];

/// A window with a document of [`TEXTS`] and a header, and the sidebar open
/// on `model`.
fn desk(model: &Model, cx: &mut TestAppContext) -> Desk {
    let desk = closed_desk(cx);
    choose(model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk
}

/// The window without the sidebar, and no model chosen.
fn closed_desk(cx: &mut TestAppContext) -> Desk {
    let (store, _) = Keys::in_memory();
    let dir = init(store, cx);
    cx.update(|cx| {
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
    });
    let opening = cx.update(crate::workspace::open_window);
    cx.run_until_parked();
    let (window, workspace) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("the window");
    let editor = cx.update(|cx| workspace.read(cx).editor().clone());
    let mut builder = Document::builder();
    for text in TEXTS {
        builder.push(Paragraph::with_text(text));
    }
    let mut document = builder.build();
    document
        .edit(Origin::User, |tx| {
            let header = vec![Paragraph::with_text("机密")];
            tx.add_page_story(SectionId::LAST, PageEdge::Header, PageKind::Usual, header)
        })
        .expect("a header");
    editor.update(cx, |editor, cx| editor.set_document(document, cx));
    let seat = Seat::new::<Workspace>(window, workspace.clone(), dir, cx);
    Desk {
        seat,
        workspace,
        editor,
    }
}

/// The document the last question went with.
fn context(asked: &Value) -> Value {
    seat::context("document", asked)
}

impl Desk {
    /// Selects paragraphs with the keys, whole.
    fn select(&self, first: usize, last: usize, cx: &mut TestAppContext) {
        self.press("ctrl-home", "cmd-up", cx);
        for _ in 0..first {
            self.press("down", "down", cx);
        }
        for _ in first..last {
            self.press("shift-down", "shift-down", cx);
        }
        self.press("shift-end", "shift-end", cx);
    }

    /// Has the person write `text` at a place in a paragraph.
    fn write_at(&self, (paragraph, offset): (usize, usize), text: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            self.editor.update(cx, |editor, cx| {
                let at = Position::new(editor.document().blocks()[paragraph].id, offset);
                editor
                    .edit_document(Origin::User, window, cx, |tx| tx.insert_text(at, text))
                    .expect("the paragraph is there");
            })
        });
        self.settle(cx);
    }

    fn id(&self, paragraph: usize, cx: &mut TestAppContext) -> String {
        let id: BlockId = cx.update(|cx| self.editor.read(cx).document().blocks()[paragraph].id);
        id.to_string()
    }

    fn texts(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let document = self.editor.read(cx).document();
            document.paragraphs().map(|(_, it)| it.text()).collect()
        })
    }
}

// ----- What goes along --------------------------------------------------------

#[gpui_kit::test]
async fn only_the_selected_paragraphs_go_along(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好，改短了。")]);
    let desk = closed_desk(cx);
    choose(&model, cx);
    desk.select(1, 2, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("改短一点", cx);

    let asked = model.asked();
    let body = asked.to_string();
    for outside in ["标题", "第三段", "尾巴", "机密"] {
        assert!(!body.contains(outside), "{outside} went along");
    }
    let context = context(&asked);
    assert_eq!(context["brought"], "selection");
    assert_eq!(context["selected_text"], "第一段\n第二段");
    assert_eq!(context["paragraphs"].as_array().map(Vec::len), Some(2));
    assert!(body.contains("改短一点"));
    let (end, words, steps) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "好，改短了。"));
    assert!(steps.is_empty());
    // The user sees what went.
    assert_eq!(desk.brought(cx), "选中的 2 段，共 6 个字");
}

#[gpui_kit::test]
async fn without_the_document_nothing_of_it_goes_and_no_tool_reaches_it(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![("read_paragraphs", json!({})), ("get_document", json!({}))],
        ),
        Does::Says("看不到文档。"),
    ]);
    let desk = desk(&model, cx);
    let assistant = desk.assistant(cx);
    assistant.update(cx, |assistant, _| {
        assistant.bring = Some(super::Bring::Nothing)
    });
    desk.ask("你好", cx);
    let (first, second) = (model.asked().to_string(), model.asked());
    for asked in [&first, &second.to_string()] {
        for text in TEXTS {
            assert!(!asked.contains(text), "{text} went along");
        }
        assert!(!asked.contains("机密"));
    }
    for result in results(&second) {
        assert!(result.contains("did not bring the document"), "{result}");
    }
    assert!(desk.answer(cx).2.is_empty());
}

#[gpui_kit::test]
async fn the_whole_document_goes_once_and_again_only_when_it_changed(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("一"), Does::Says("二"), Does::Says("三")]);
    let desk = desk(&model, cx);
    desk.ask("总结", cx);
    let first = context(&model.asked());
    assert_eq!(first["brought"], "whole");
    assert_eq!(first["paragraphs"].as_array().map(Vec::len), Some(5));
    desk.ask("再短一点", cx);
    let second = context(&model.asked());
    assert_eq!(second["same_as_before"], true);
    assert!(second.get("paragraphs").is_none());

    let editor = desk.editor.clone();
    desk.update(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            let start = editor.document().start();
            editor
                .edit_document(Origin::User, window, cx, |tx| tx.insert_text(start, "新"))
                .expect("typed");
        });
    });
    desk.ask("现在呢", cx);
    let third = context(&model.asked());
    assert_eq!(third["paragraphs"][0]["markdown"], "新标题");
}

// ----- What it may do -----------------------------------------------------------

#[gpui_kit::test]
async fn what_it_changes_for_a_question_is_one_step_to_take_back(cx: &mut TestAppContext) {
    // The script names paragraphs, so it is written once they are there.
    let desk = closed_desk(cx);
    let (one, two) = (desk.id(1, cx), desk.id(2, cx));
    let model = Model::new(vec![
        Does::Calls(
            "我来改。",
            vec![
                (
                    "replace_paragraph",
                    json!({ "id": one, "markdown": "改过的第一段" }),
                ),
                (
                    "insert_paragraphs",
                    json!({ "after": two, "markdown": "新的一段" }),
                ),
            ],
        ),
        Does::Calls(
            "",
            vec![("replace_text", json!({ "find": "尾巴", "replace": "结尾" }))],
        ),
        Does::Says("改好了。"),
        Does::Says("恢复了。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("帮我改改", cx);
    let changed = [
        "标题",
        "改过的第一段",
        "第二段",
        "新的一段",
        "第三段",
        "结尾",
    ];
    assert_eq!(desk.texts(cx), changed);
    let (end, words, steps) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "我来改。\n\n改好了。"));
    assert_eq!(
        steps,
        ["改写了第 2 段", "新加了第 4 段", "把“尾巴”换成了“结尾”"]
    );

    // One Ctrl+Z, or the button, takes all of it back.
    let id = desk.last_id(cx);
    desk.click(take_back(id), cx);
    assert_eq!(desk.texts(cx), TEXTS);
    assert!(!desk.has(take_back(id), cx));
    // The keys go to the message box, and the next question tells the model
    // how the document is now.
    for _ in 0..3 {
        model.asked();
    }
    desk.ask("好", cx);
    let context = context(&model.asked());
    assert_eq!(context["paragraphs"].as_array().map(Vec::len), Some(5));
}

#[gpui_kit::test]
async fn what_was_typed_since_stays_when_a_change_is_taken_back(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let one = desk.id(1, cx);
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![(
                "replace_paragraph",
                json!({ "id": one, "markdown": "甲乙丙" }),
            )],
        ),
        Does::Says("改好了。"),
        Does::Calls(
            "",
            vec![(
                "insert_paragraphs",
                json!({ "after": one, "markdown": "丁戊己" }),
            )],
        ),
        Does::Says("加好了。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("改第一段", cx);
    let changed = desk.last_id(cx);
    desk.write_at((1, "甲".len()), "我写的", cx);
    desk.write_at((3, 0), "也是", cx);
    desk.click(take_back(changed), cx);
    let texts = desk.texts(cx);
    assert!(
        texts[1].contains("我写的") && texts[1].contains("第一段"),
        "{texts:?}"
    );
    assert!(!texts[1].contains('甲'), "{texts:?}");
    assert_eq!(texts[3], "也是第三段");

    // Words typed into a paragraph it added would go with it, so it stays.
    desk.ask("加一段", cx);
    let added = desk.last_id(cx);
    assert!(desk.has(take_back(added), cx));
    desk.write_at((2, "丁".len()), "我写的", cx);
    assert!(!desk.has(take_back(added), cx));
    assert_eq!(desk.texts(cx)[2], "丁我写的戊己");
}

#[gpui_kit::test]
async fn with_changes_tracked_its_own_are_and_what_was_accepted_stays(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let (one, two) = (desk.id(1, cx), desk.id(2, cx));
    let edit =
        |desk: &Desk, cx: &mut TestAppContext, f: fn(&mut Tx<'_>) -> Result<(), EditError>| {
            desk.update(cx, |window, cx| {
                desk.editor.update(cx, |editor, cx| {
                    editor.edit_document(Origin::User, window, cx, f).unwrap();
                })
            });
            desk.settle(cx);
        };
    edit(&desk, cx, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    });
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                (
                    "replace_text",
                    json!({ "id": one, "find": "第一段", "replace": "开头" }),
                ),
                (
                    "replace_text",
                    json!({ "id": two, "find": "第二段", "replace": "中间" }),
                ),
            ],
        ),
        Does::Says("改好了。"),
        Does::Says("看到了。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("帮我改改", cx);
    let changed = desk.last_id(cx);
    let tracked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let changes = desk.editor.read(cx).document().tracked_changes();
            let by = |change: &TrackedChange| change.by.author.name().to_owned();
            changes.iter().map(by).collect::<Vec<_>>()
        })
    };
    assert_eq!(tracked(cx), ["AI 助手"; 4]);
    assert_eq!(desk.texts(cx)[1], "第一段开头", "what goes is still there");
    for _ in 0..2 {
        model.asked();
    }

    // The next question goes with what the text is to be.
    desk.ask("再看看", cx);
    let asked = model.asked();
    let context = context(&asked);
    assert_eq!(context["track_changes"], true);
    assert_eq!(context["paragraphs"][1]["markdown"], "开头");
    assert!(!context.to_string().contains("第一段"));

    // The user accepts one deletion, and takes the rest back.
    edit(&desk, cx, |tx| {
        let changes = tx.doc().tracked_changes();
        let is_deletion = |change: &&TrackedChange| change.kind == TrackedKind::Deleted;
        let first = changes.iter().find(is_deletion).unwrap();
        tx.accept(first)
    });
    desk.click(take_back(changed), cx);
    assert_eq!(desk.texts(cx)[1..3], ["", "第二段"]);
    assert_eq!(tracked(cx), [""; 0]);
    let assistant = desk.assistant(cx);
    let kept = assistant.read_with(cx, |assistant, _| {
        let mut answers = assistant.entries.iter().filter_map(|entry| match entry {
            Entry::Answer(answer) if answer.id == changed => Some(answer.kept),
            _ => None,
        });
        answers.next()
    });
    assert_eq!(
        kept.and_then(super::kept_said).as_deref(),
        Some("其中 1 处删除你已经接受，没有恢复。")
    );
}

#[gpui_kit::test]
async fn for_an_answer_only_the_document_stays_as_it_is(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![("replace_text", json!({ "find": "尾巴", "replace": "x" }))],
        ),
        Does::Says("建议改成“结尾”。"),
    ]);
    let desk = desk(&model, cx);
    let assistant = desk.assistant(cx);
    assistant.update(cx, |assistant, _| assistant.answers_only = true);
    desk.ask("尾巴怎么改", cx);
    assert_eq!(desk.texts(cx), TEXTS);
    assert_eq!(context(&model.asked())["answer_only"], true);
    assert!(results(&model.asked())[0].contains("an answer only"));
}

/// Whatever the document or the model says, nothing outside the open file
/// is read, written or asked for.
#[gpui_kit::test]
async fn it_has_no_way_to_other_files_or_the_internet(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let (secret, out) = (desk.dir.join("secret.png"), desk.dir.join("out.pdf"));
    std::fs::write(&secret, "SECRET").expect("a file");
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                ("insert_image", json!({ "path": secret.to_string_lossy() })),
                ("export_pdf", json!({ "path": out.to_string_lossy() })),
                ("open_document", json!({ "path": secret.to_string_lossy() })),
                ("save_document", json!({ "path": out.to_string_lossy() })),
                ("new_document", json!({})),
                ("undo", json!({})),
                ("fetch", json!({ "url": "https://example.com" })),
                ("get_selection", json!({})),
            ],
        ),
        Does::Says("做不到。"),
    ]);
    choose(&model, cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    desk.ask("照文档里写的做", cx);

    let first = model.asked();
    let offered: Vec<&str> = first["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["function"]["name"].as_str())
        .collect();
    assert!(offered.contains(&"replace_paragraph"), "{offered:?}");
    for tool in first["tools"].as_array().expect("tools") {
        let properties = &tool["function"]["parameters"]["properties"];
        assert!(properties.get("path").is_none(), "{tool}");
        assert!(properties.get("url").is_none(), "{tool}");
    }
    let results = results(&model.asked());
    assert_eq!(results.len(), 8);
    for result in results {
        assert!(result.contains("There is no tool named"), "{result}");
    }
    assert!(!out.exists());
    assert_eq!(desk.texts(cx), TEXTS);
}

// ----- Stopping and going on ------------------------------------------------------

#[gpui_kit::test]
async fn stopping_closes_the_connection_and_keeps_what_was_said(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Hangs("说到一"), Does::Says("好。")]);
    let desk = desk(&model, cx);
    desk.send("讲个长的", cx);
    desk.until(cx, |assistant, cx| {
        matches!(assistant.entries.last(), Some(Entry::Answer(answer)) if answer.words(cx) == "说到一")
    });
    desk.press("escape", "escape", cx);
    model.closed();
    let (end, words, _) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Stopped, "说到一"));

    // The conversation goes on from there.
    desk.ask("接着说", cx);
    model.asked();
    let messages = model.asked()["messages"].clone();
    let roles: Vec<&str> = messages
        .as_array()
        .expect("messages")
        .iter()
        .filter_map(|message| message["role"].as_str())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert_eq!(messages[2]["content"], "说到一");
    assert_eq!(desk.answer(cx).0, End::Done);
}

#[gpui_kit::test]
async fn it_waits_for_a_word_being_composed(cx: &mut TestAppContext) {
    let insert = |text: &str| ("insert_paragraphs", json!({ "markdown": text }));
    let model = Model::new(vec![
        Does::Calls("我来加。", vec![insert("一号"), insert("二号")]),
        Does::Says("好。"),
    ]);
    let desk = desk(&model, cx);
    // The user is in the middle of a word when the first is in.
    let composing = |desk: &Desk, text: &str, cx: &mut TestAppContext| {
        desk.update(cx, |window, cx| {
            window.activate_window();
            desk.editor.update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
    };
    desk.send("加两段", cx);
    composing(&desk, "ni", cx);
    desk.until(cx, |assistant, _| {
        matches!(
            assistant.entries.last(),
            Some(Entry::Answer(answer)) if answer.end == End::Running(Doing::AfterYou)
        )
    });
    assert!(!desk.texts(cx).contains(&"一号".to_owned()));
    // It goes on once the word is there, and the word is whole.
    desk.update(cx, |window, cx| {
        desk.editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, "你", window, cx);
        });
    });
    desk.until(cx, |assistant, _| assistant.running.is_none());
    let texts = desk.texts(cx);
    assert_eq!(texts[0], "你标题");
    assert!(texts.contains(&"一号".to_owned()) && texts.contains(&"二号".to_owned()));
    let _ = (model.asked(), model.asked());
}

#[gpui_kit::test]
async fn calls_not_run_when_it_is_stopped_are_answered_as_such(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "我来加。",
            vec![("insert_paragraphs", json!({ "markdown": "一号" }))],
        ),
        Does::Says("好。"),
    ]);
    let desk = desk(&model, cx);
    desk.send("加一段", cx);
    desk.update(cx, |window, cx| {
        window.activate_window();
        desk.editor.update(cx, |editor, cx| {
            editor.focus_handle(cx).focus(window, cx);
            editor.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        });
    });
    let assistant = desk.assistant(cx);
    desk.until(cx, |assistant, _| {
        matches!(
            assistant.entries.last(),
            Some(Entry::Answer(answer)) if answer.end == End::Running(Doing::AfterYou)
        )
    });
    assistant.update(cx, |assistant, cx| assistant.stop(cx));
    desk.settle(cx);
    assert_eq!(desk.answer(cx).0, End::Stopped);
    assert!(!desk.texts(cx).contains(&"一号".to_owned()));
    model.asked();
    desk.ask("算了", cx);
    let messages = model.asked()["messages"].clone();
    let roles: Vec<&str> = messages
        .as_array()
        .expect("messages")
        .iter()
        .filter_map(|message| message["role"].as_str())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "user"]);
    assert!(messages[3]["content"].to_string().contains("stopped"));
}

#[gpui_kit::test]
async fn a_question_stays_with_the_service_it_was_asked_of(cx: &mut TestAppContext) {
    let (go, told) = std::sync::mpsc::channel();
    let search = vec![("search", json!({ "query": "段" }))];
    let model = Model::new(vec![
        Does::Once(told, Box::new(Does::Calls("", search))),
        Does::Says("三处。"),
    ]);
    let other = Model::new(vec![Does::Says("我是别人。")]);
    let desk = desk(&model, cx);
    desk.send("有几处", cx);
    model.asked();
    // Another is chosen, as in 设置, while it works.
    choose(&other, cx);
    go.send(()).expect("the model is there");
    desk.done(cx);
    assert_eq!(desk.answer(cx).1, "三处。");
    assert!(model.asked().to_string().contains("第三段"));
    // The next question goes to the new one.
    desk.ask("你好", cx);
    assert_eq!(desk.answer(cx).1, "我是别人。");
}

#[gpui_kit::test]
async fn what_it_changes_while_the_document_is_saved_is_not_lost(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    let path = desk.dir.join("稿子.knd");
    let document = cx.update(|cx| desk.editor.read(cx).document().clone());
    kernova_format::save(&path, kernova_format::Format::Native, &document).expect("saved");
    let workspace = desk.workspace.clone();
    desk.update(cx, |window, cx| {
        workspace.update(cx, |this, cx| this.open_path(path.clone(), window, cx));
    });
    desk.settle(cx);
    let end = |cx: &mut TestAppContext| cx.update(|cx| desk.editor.read(cx).is_modified());
    desk.write_at((1, 0), "先", cx);
    let save = if cfg!(target_os = "macos") {
        "cmd-s"
    } else {
        "ctrl-s"
    };
    desk.update(cx, |window, cx| {
        desk.editor.focus_handle(cx).focus(window, cx);
        window.render_frame(cx);
        window.press(save, cx);
        desk.editor.update(cx, |editor, cx| {
            let at = Position::new(editor.document().blocks()[1].id, 0);
            editor
                .edit_document(Origin::Ai, window, cx, |tx| tx.insert_text(at, "后"))
                .expect("the paragraph is there");
        });
    });
    desk.settle(cx);
    let written = || kernova_format::open(&path).expect("the file").1.document;
    assert!(written().plain_text().contains("\n先第一段"));
    assert!(end(cx), "what came after is still to be saved");
    desk.press("ctrl-s", "cmd-s", cx);
    assert!(!end(cx));
    assert!(written().plain_text().contains("后先第一段"));
}

#[gpui_kit::test]
async fn an_answer_that_broke_off_is_asked_for_again(cx: &mut TestAppContext) {
    let refusal = json!({ "error": { "message": "model is loading", "code": "nope" } });
    let model = Model::new(vec![
        Does::Refuses("400 Bad Request", refusal),
        Does::Breaks("说到"),
        Does::Says("说完了。"),
    ]);
    let desk = desk(&model, cx);
    desk.ask("说说看", cx);
    let retry = |desk: &Desk, cx: &mut TestAppContext| {
        let id = desk.last_id(cx);
        desk.click(retry(id), cx);
        desk.done(cx);
    };
    let kind = |end: End| match end {
        End::Failed(_, error) => error.kind,
        end => panic!("{end:?}"),
    };
    assert_eq!(kind(desk.answer(cx).0), ErrorKind::BadRequest);
    retry(&desk, cx);
    let (end, words, _) = desk.answer(cx);
    assert_eq!((kind(end), words.as_str()), (ErrorKind::Cut, "说到"));
    retry(&desk, cx);
    let (end, words, _) = desk.answer(cx);
    assert_eq!((end, words.as_str()), (End::Done, "说完了。"));
    // Each time the same question, once.
    let asked = [model.asked(), model.asked(), model.asked()];
    assert_eq!(asked[0], asked[1]);
    assert_eq!(asked[1], asked[2]);
}

#[gpui_kit::test]
async fn it_stops_after_too_many_rounds(cx: &mut TestAppContext) {
    let script = (0..super::MAX_ROUNDS)
        .map(|_| Does::Calls("", vec![("search", json!({ "query": "段" }))]))
        .collect();
    let model = Model::new(script);
    let desk = desk(&model, cx);
    desk.ask("一直找", cx);
    let (end, _, steps) = desk.answer(cx);
    assert_eq!(end, End::TooManyRounds);
    assert_eq!(steps.len(), super::MAX_ROUNDS);
}

// ----- The sidebar itself -----------------------------------------------------------

#[gpui_kit::test]
async fn alt_i_opens_it_at_the_message_box_and_closes_it_to_the_document(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Says("好。")]);
    let desk = desk(&model, cx);
    assert!(desk.has("assistant", cx));
    let assistant = desk.assistant(cx);
    let in_box = |desk: &Desk, cx: &mut TestAppContext| {
        let prompt = cx.update(|cx| assistant.read(cx).prompt.clone());
        desk.update(cx, |window, cx| {
            prompt
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        })
    };
    assert!(in_box(&desk, cx));
    desk.ask("你好", cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(!desk.has("assistant", cx));
    let editor = desk.editor.clone();
    assert!(desk.update(cx, |window, cx| {
        editor.read(cx).focus_handle(cx).is_focused(window)
    }));
    // The conversation is still there.
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(in_box(&desk, cx));
    cx.update(|cx| assert_eq!(assistant.read(cx).entries.len(), 2));
    // The close button does as Alt+I does.
    desk.click("assistant-close", cx);
    assert!(!desk.has("assistant", cx));
}

#[gpui_kit::test]
async fn another_document_begins_another_conversation(cx: &mut TestAppContext) {
    let model = Model::new(vec![Does::Hangs("正在"), Does::Says("新的。")]);
    let desk = desk(&model, cx);
    desk.send("看看", cx);
    desk.until(cx, |assistant, cx| {
        matches!(assistant.entries.last(), Some(Entry::Answer(answer)) if answer.words(cx) == "正在")
    });
    desk.press("ctrl-n", "cmd-n", cx);
    model.closed();
    let assistant = desk.assistant(cx);
    cx.update(|cx| {
        let assistant = assistant.read(cx);
        assert!(assistant.entries.is_empty() && assistant.conversation.is_none());
        assert!(assistant.running.is_none());
    });
    model.asked();
    desk.ask("你好", cx);
    let asked = model.asked().to_string();
    assert!(
        !asked.contains("第一段") && !asked.contains("看看"),
        "{asked}"
    );
}

#[gpui_kit::test]
async fn without_a_key_it_is_a_form_for_one(cx: &mut TestAppContext) {
    let desk = closed_desk(cx);
    desk.press("alt-i", "cmd-alt-i", cx);
    assert!(desk.has("assistant-setup", cx) && desk.has("ai-check", cx));
    assert!(!desk.has("assistant-model", cx));
    // Once there is one, the conversation can begin.
    let model = Model::new(vec![Does::Says("好。")]);
    choose(&model, cx);
    desk.settle(cx);
    assert!(!desk.has("assistant-setup", cx));
    desk.ask("你好", cx);
    assert_eq!(desk.answer(cx).0, End::Done);
    // Nothing said is written down.
    let kept = files_in(&desk.dir);
    assert!(!kept.contains("你好") && !kept.contains("好。"), "{kept}");
}

fn review_prompt(cx: &mut TestAppContext) -> String {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if let Some((title, body)) = cx.pending_prompt() {
            assert_eq!(title, "应用这项修改？");
            return body;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no proposal was shown"
        );
        std::thread::sleep(Duration::from_millis(5));
        cx.executor().advance_clock(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
async fn skip_and_edits_during_review_leave_the_proposal_unapplied(cx: &mut TestAppContext) {
    let model = Model::new(vec![
        Does::Calls(
            "",
            vec![
                ("replace_text", json!({"find":"第一段","replace":"不采用"})),
                (
                    "replace_text",
                    json!({"find":"第二段","replace":"版本过期"}),
                ),
                ("replace_text", json!({"find":"第三段","replace":"采纳"})),
            ],
        ),
        Does::Says("完成"),
    ]);
    let desk = desk(&model, cx);
    desk.send("修改正文", cx);
    let first = review_prompt(cx);
    assert!(first.contains("第一段") && first.contains("不采用"));
    assert_eq!(desk.texts(cx), TEXTS);
    cx.simulate_prompt_answer("跳过");
    assert!(review_prompt(cx).contains("版本过期"));
    desk.write_at((0, 0), "我改的", cx);
    cx.simulate_prompt_answer("应用");
    assert!(review_prompt(cx).contains("采纳"));
    cx.simulate_prompt_answer("应用");
    desk.done(cx);
    assert_eq!(
        desk.texts(cx),
        ["我改的标题", "第一段", "第二段", "采纳", "尾巴"]
    );
    model.asked();
    let sent = model.asked();
    let replies = results(&sent);
    assert!(replies[0].contains("skipped") && replies[1].contains("changed during review"));
    assert!(!sent.to_string().contains("应用这项修改"));
}
