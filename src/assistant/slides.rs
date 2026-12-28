//! The presentation window's side of the assistant.

use super::side::{Done, Side, Talk, most};
use super::surface::{
    Bring, Brought, Choice, Mode, Ran, Starter, Surface, found_said, replaced_said, specs, written,
};
use crate::slides::PresentationWindow;
use gpui_kit::assets::IconName;
use gpui_kit::{App, WeakEntity, Window};
use kernova_ai::{ToolCall, ToolSpec};
use kernova_document::{RequestId, RequestState};
use kernova_mcp::tools::{PresentationPart, PresentationSelection};
use kernova_slides::{Presentation, ShapeId, SlideId};
use serde_json::{Map, Value, json};

const TALK: Talk<Presentation> = Talk {
    not_brought: "The user did not bring the presentation along to this message, so it cannot be read or changed. If you need it, ask them to choose 这一页 or 整份演示文稿 below the message box.",
    answer_only: "The user wants an answer only this time, so the presentation stays as it is. Give the text in your answer, and tell them they can switch on 可以改演示文稿 below the message box.",
    read: read_said,
    edit: edit_said,
    mend: number_slides,
};

const PROMPT: &str = "\
The open file is a presentation. Slides have ids such as \"s3\" and shapes ids such as \"sh12\", \
which only the tools use: never mention ids to the user, but say 第 3 页 by the slide's `number`, \
or name a shape by what it says.

Before each message you get JSON about the presentation. `brought` says what the user brought \
along: \"shapes\" (some shapes of the slide they are looking at), \"slides\" (one or more slides), \
\"presentation\" (all of it) or \"nothing\". The tools reach what was brought along and nothing \
else, but new slides or shapes may be added to it. `slides` is what `read_slides` answers, so do \
not read it again; with `slides_truncated` there are more slides, which `outline` lists. \
`shown_slide` is the slide the user is looking at, which is what \"this slide\" means, and \
`selected_shapes` and `selected_text` what they have selected on it. `same_as_before` means \
nothing has changed since you were last shown it. With `answer_only` the user wants an answer and \
no changes.

When the user asks for a change, make it with the tools instead of writing it in your answer. \
Change only what they asked for and keep the look the slides have. Slides are read from afar: \
short points, about five to a slide, one idea each; what is said aloud goes into the speaker \
notes. Put text into the placeholders a layout has before adding text boxes, and check \
`text_overflows` in the answers: if text does not fit, shorten it or split the slide. When they \
ask a question, or for ideas, answer without changing anything.";

pub(crate) struct PresentationSurface(Side<PresentationWindow, PresentationPart>);

impl PresentationSurface {
    pub fn new(window: WeakEntity<PresentationWindow>) -> Self {
        PresentationSurface(Side::new(window))
    }

    fn selection(&self, cx: &App) -> Option<PresentationSelection> {
        self.0.with_file(cx, |open| open.selection().clone())
    }

    /// How much is selected: 2 个对象, or 3 页 in the list of slides.
    fn selected(&self, cx: &App) -> Option<String> {
        let selection = self.selection(cx)?;
        match (selection.slides.len(), selection.shapes.len()) {
            (slides @ 2.., _) => Some(format!("{slides} 页")),
            (_, 0) => None,
            (_, shapes) => Some(format!("{shapes} 个对象")),
        }
    }

    /// The slides as `read_slides` gives them, up to `most` characters, and
    /// whether that is all.
    fn slides(&self, most: usize, cx: &App) -> (Vec<Value>, bool) {
        let mut slides = Vec::new();
        let mut room = most;
        let mut from: Option<Value> = None;
        loop {
            let mut args = json!({ "count": 50 });
            if let Some(from) = from {
                args["from"] = from;
            }
            let Some(mut answer) = self.0.read("read_slides", args, cx) else {
                return (slides, true);
            };
            self.0
                .with_file(cx, |open| number_slides(&mut answer, open.content()));
            let Value::Array(some) = answer["slides"].take() else {
                return (slides, true);
            };
            for slide in some {
                let size = slide.to_string().chars().count();
                if size > room && !slides.is_empty() {
                    return (slides, false);
                }
                room = room.saturating_sub(size);
                slides.push(slide);
            }
            from = Some(answer["next"].take()).filter(|next| !next.is_null());
            if from.is_none() {
                return (slides, true);
            }
        }
    }
}

/// Numbers the slides of an answer as they are in the whole presentation.
fn number_slides(answer: &mut Value, presentation: &Presentation) {
    let number = |entry: &mut Value| {
        let place = named_slide(&entry["id"]).and_then(|id| presentation.slide_index(id));
        if let Some(place) = place
            && entry["number"].is_number()
        {
            entry["number"] = json!(place + 1);
        }
    };
    for list in ["slides", "added"] {
        if let Some(slides) = answer[list].as_array_mut() {
            slides.iter_mut().for_each(number);
        }
    }
}

impl Surface for PresentationSurface {
    fn noun(&self) -> &'static str {
        "演示文稿"
    }

    fn starters(&self, cx: &App) -> &'static [Starter] {
        const SELECTED: &[Starter] = &[
            Starter {
                icon: IconName::Pencil,
                label: "改得更简短",
                prompt: "把选中的文字改得更简短、更有力。",
            },
            Starter {
                icon: IconName::Shapes,
                label: "对齐排好",
                prompt: "把选中的对象对齐，间距弄匀。",
            },
        ];
        const FILLED: &[Starter] = &[
            Starter {
                icon: IconName::SquarePlus,
                label: "后面加一页",
                prompt: "在这一页后面加一页，讲的是：",
            },
            Starter {
                icon: IconName::ListFilter,
                label: "精简这一页",
                prompt: "把这一页的文字精简一下，每条一行以内，删掉的意思放进备注。",
            },
            Starter {
                icon: IconName::NotebookText,
                label: "写这一页的备注",
                prompt: "给这一页写演讲者备注，口语一点，一分钟左右能讲完。",
            },
            Starter {
                icon: IconName::Search,
                label: "检查整份",
                prompt: "检查整份演示文稿的错别字和前后不一致的地方，直接改好，再告诉我改了哪些。",
            },
        ];
        const EMPTY: &[Starter] = &[
            Starter {
                icon: IconName::Presentation,
                label: "做一份初稿",
                prompt: "帮我做一份 8 页左右的演示文稿，每页都写备注，主题是：",
            },
            Starter {
                icon: IconName::List,
                label: "先列大纲",
                prompt: "先帮我列一份演示文稿的大纲，每页一行，主题是：",
            },
        ];
        let empty = self.0.with_file(cx, |open| {
            let mut slides = open.content().slides().iter();
            slides.all(|slide| slide.plain_text().trim().is_empty())
        });
        if empty.unwrap_or(false) {
            EMPTY
        } else if self.selected(cx).is_some() {
            SELECTED
        } else {
            FILLED
        }
    }

    fn prompt(&self) -> &'static str {
        PROMPT
    }

    fn tools(&self) -> Vec<ToolSpec> {
        specs::<Presentation>()
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let shown = self.0.with_file(cx, |open| {
            let index = open.content().slide_index(open.selection().slide?)?;
            Some(index + 1)
        });
        let mut slide = Choice::new(Bring::Shown, IconName::LayoutPanelLeft, "这一页");
        match shown.flatten() {
            Some(number) => slide.note = Some(format!("现在是第 {number} 页").into()),
            None => slide.disabled = true,
        }
        vec![
            Choice::selected(
                "选中的内容",
                self.selected(cx).as_deref(),
                "先在幻灯片里选中一些内容",
            ),
            slide,
            Choice::new(Bring::Everything, IconName::Presentation, "整份演示文稿"),
            Choice::nothing("演示文稿"),
        ]
    }

    /// Everything, with a shape selected too: one often is because it was
    /// clicked last, and the next question may be about any slide.
    fn usual(&self, _: &App) -> Bring {
        Bring::Everything
    }

    fn bring(&mut self, bring: Bring, mode: Mode, cx: &App) -> Brought {
        let selection = self.selection(cx).filter(|_| bring != Bring::Nothing);
        let Some(selection) = selection else {
            self.0.hold(None, cx);
            let context = json!({ "brought": "nothing" });
            return Brought {
                context: Some(written("presentation", context, mode)),
                said: "没带演示文稿".into(),
            };
        };
        let several = selection.slides.len() > 1;
        let (part, brought) = match (bring, selection.slide) {
            (Bring::Selected, _) if several => {
                let slides = selection.slides.iter().copied().collect();
                (PresentationPart::Slides(slides), "slides")
            }
            (Bring::Selected, Some(slide)) if !selection.shapes.is_empty() => {
                let shapes = selection.shapes.iter().copied().collect();
                (PresentationPart::Shapes(slide, shapes), "shapes")
            }
            (Bring::Selected | Bring::Shown, Some(slide)) => {
                (PresentationPart::Slides([slide].into()), "slides")
            }
            _ => (PresentationPart::Whole, "presentation"),
        };
        self.0.hold(Some(part), cx);
        let whole = brought == "presentation";
        let mut content = Map::new();
        if whole
            && let Some(Value::Object(overview)) = self.0.read("get_presentation", json!({}), cx)
        {
            content = overview;
            // Of the window, not of the presentation, and they would differ
            // from question to question.
            for key in ["mode", "modified", "shown_slide"] {
                content.remove(key);
            }
        }
        let (slides, all) = self.slides(most(mode.tools), cx);
        let outline = content.insert("slides".into(), Value::Array(slides));
        if !all {
            content.insert("slides_truncated".into(), json!(true));
            content.insert("outline".into(), json!(outline));
        }
        let mut context = self.0.show(Value::Object(content));
        context["brought"] = json!(brought);
        context["shown_slide"] = json!(selection.slide.map(|id| id.to_string()));
        if !selection.shapes.is_empty() {
            let shapes = selection.shapes.iter().map(ShapeId::to_string);
            context["selected_shapes"] = json!(shapes.collect::<Vec<_>>());
        }
        if let Some(text) = selection.text.as_ref().filter(|text| !text.is_empty()) {
            context["selected_text"] = json!(text);
        }
        let place = self.0.with_file(cx, |open| {
            let presentation = open.content();
            let index = presentation.slide_index(selection.slide?)?;
            Some((index + 1, presentation.slides().len()))
        });
        let (number, count) = place.flatten().unwrap_or_default();
        let mut said = match brought {
            "shapes" => format!("第 {number} 页选中的 {} 个对象", selection.shapes.len()),
            "slides" if several && bring == Bring::Selected => {
                format!("选中的 {} 页", selection.slides.len())
            }
            "slides" => format!("第 {number} 页"),
            _ if count == 0 => "整份演示文稿".into(),
            _ => format!("整份演示文稿，共 {count} 页，正在看第 {number} 页"),
        };
        if !all {
            said.push_str(match mode.tools {
                true => "，先发前面几页和大纲",
                false => "，太长，只带了前面几页",
            });
        }
        Brought {
            context: Some(written("presentation", context, mode)),
            said: said.into(),
        }
    }

    fn forget(&mut self) {
        self.0.forget();
    }

    fn proposal(&self, call: &ToolCall, cx: &App) -> Option<super::review::Proposal> {
        self.0.proposal(call, &TALK, cx)
    }
    fn run(
        &mut self,
        call: &ToolCall,
        may_edit: bool,
        request: RequestId,
        window: &mut Window,
        cx: &mut App,
    ) -> Ran {
        self.0.run(call, may_edit, request, &TALK, window, cx)
    }

    fn settle(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.0.settle(window, cx)
    }

    fn request_state(&self, request: RequestId, cx: &App) -> RequestState {
        self.0.request_state(request, cx)
    }

    fn take_back(&mut self, request: RequestId, window: &mut Window, cx: &mut App) -> bool {
        self.0.take_back(request, window, cx)
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.focus(window, cx);
    }
}

// ----- What the conversation says a call did -------------------------------

/// The slide an argument or an answer names.
fn named_slide(value: &Value) -> Option<SlideId> {
    value.as_str()?.trim().parse().ok()
}

/// The slides the shapes of a call are on.
fn slides_with(value: &Value, presentation: &Presentation) -> Vec<SlideId> {
    let of = |value: &Value| {
        let shape: ShapeId = value.as_str()?.trim().parse().ok()?;
        Some(presentation.slide_of(shape)?.id)
    };
    match value.as_array() {
        Some(list) => list.iter().filter_map(of).collect(),
        None => of(value).into_iter().collect(),
    }
}

/// Where slides are, counted from 1: 第 3 页, 第 3–5 页, or how many when
/// they are apart.
fn places(
    slides: impl IntoIterator<Item = SlideId>,
    presentation: &Presentation,
) -> Option<String> {
    let mut places: Vec<usize> = slides
        .into_iter()
        .filter_map(|id| presentation.slide_index(id))
        .collect();
    places.sort_unstable();
    places.dedup();
    let (first, last) = (*places.first()? + 1, *places.last()? + 1);
    Some(match places.len() {
        1 => format!("第 {first} 页"),
        count if last - first + 1 == count => format!("第 {first}–{last} 页"),
        count => format!("{count} 页"),
    })
}

/// The slides a list names, by themselves or in entries with an `id`.
fn listed(list: &Value) -> Vec<SlideId> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| named_slide(entry).or_else(|| named_slide(&entry["id"])))
        .collect()
}

fn read_said(tool: &str, args: &Value, answer: &Value, presentation: &Presentation) -> String {
    match tool {
        "get_presentation" => "看了有哪些页".into(),
        "read_slides" => {
            let slides = match named_slide(&answer["slide"]) {
                Some(slide) => vec![slide],
                None => listed(&answer["slides"]),
            };
            match places(slides, presentation) {
                Some(places) => format!("读了{places}"),
                None => "读了演示文稿".into(),
            }
        }
        "find_in_slides" => found_said(args, answer),
        _ => "读了演示文稿".into(),
    }
}

fn edit_said(done: &Done<'_, Presentation>) -> String {
    let Done {
        tool,
        args,
        answer,
        before,
        after,
    } = *done;
    // On which slides the shapes the call names are, or were.
    let on = |shapes: &Value| {
        places(slides_with(shapes, after), after)
            .or_else(|| places(slides_with(shapes, before), before))
            .unwrap_or_default()
    };
    let slides = |list: &Value| places(listed(list), after).unwrap_or("所有页".into());
    match tool {
        "add_slides" => match places(listed(&answer["added"]), after) {
            Some(places) => format!("新加了{places}"),
            None => "新加了几页".into(),
        },
        "edit_slides" => match args["action"].as_str() {
            Some("delete") => format!(
                "删了{}",
                places(listed(&args["slides"]), before).unwrap_or_default()
            ),
            Some("duplicate") => format!(
                "复制了{}",
                places(listed(&args["slides"]), after).unwrap_or_default()
            ),
            _ => format!(
                "把{}移了位置",
                places(listed(&args["slides"]), before).unwrap_or_default()
            ),
        },
        "set_slide_properties" => match args["notes"].is_string() {
            true => format!("写了{}的备注", slides(&args["slides"])),
            false => format!("改了{}的版式或背景", slides(&args["slides"])),
        },
        "set_slide_size" => "改了幻灯片大小".into(),
        "set_slide_footers" => format!("改了{}的页脚", slides(&args["slides"])),
        "add_slide_shape" | "add_slide_table" => {
            let slide = places(named_slide(&args["slide"]), after).unwrap_or_default();
            let what = if tool == "add_slide_table" {
                "表格"
            } else {
                match args["shape"].as_str() {
                    None | Some("text_box") => "文本框",
                    _ => "形状",
                }
            };
            format!("在{slide}加了{what}")
        }
        "arrange_shapes" => format!("排了{}的位置", on(&args["shapes"])),
        "format_shapes" => format!("调整了{}的样式", on(&args["shapes"])),
        "edit_shapes" => match args["action"].as_str() {
            Some("delete") => format!("删了{}的对象", on(&args["shapes"])),
            _ => format!("复制了{}的对象", on(&args["shapes"])),
        },
        "set_slide_text" => format!("改写了{}的文字", on(&args["shape"])),
        "replace_in_slides" => replaced_said(args),
        "format_slide_text" | "format_slide_paragraphs" => {
            format!("调整了{}的文字格式", on(&args["shapes"]))
        }
        "set_slide_table_cells" | "edit_slide_table" => {
            format!("改了{}的表格", on(&args["table"]))
        }
        _ => "改了演示文稿".into(),
    }
}
