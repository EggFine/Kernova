use super::text::Written;
use super::*;
use crate::tools::{Prepared, prepare, tools_for};
use kernova_format::PresentationFormat;
use kernova_format::presentation::{export, import};
use kernova_slides::{
    Bullet, Dash, History, Layout, LineEndKind, RunFormat, SlideSize, TextBody, TextParagraph,
    TextRun, VerticalAnchor,
};
use std::collections::BTreeMap;

/// A presentation with a cover, a slide of three points and a blank slide.
/// Their ids are s1 to s3; the shapes' sh1 and sh2 on the cover, sh3 and
/// sh4 on the second.
fn deck() -> Presentation {
    let mut presentation = Presentation::new();
    edit(
        &mut presentation,
        "add_slides",
        json!({ "slides": [
            { "layout": "title", "title": "年度总结", "paragraphs": ["2026 年"] },
            {
                "title": "进展",
                "paragraphs": ["收入增长", { "text": "华东最快", "level": 1 }, "成本下降"],
                "notes": "先讲收入。",
            },
            { "layout": "blank" },
        ] }),
    );
    presentation
}

fn open(presentation: &Presentation) -> OpenPresentation<'_> {
    let first = presentation.slides().first().map(|slide| slide.id);
    Open::new(presentation, PresentationSelection::new(first, Vec::new()))
        .file_name(Some("总结.knp".into()))
}

fn read(presentation: &Presentation, tool: &str, args: Value) -> Value {
    match prepare(tool, &args, &open(presentation)) {
        Ok(Prepared::Read(answer)) => answer,
        Ok(_) => panic!("{tool} should only read"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

/// Prepares and applies an edit, returning its answer. Every edit must
/// undo to the exact presentation before it and redo to the one after.
fn edit(presentation: &mut Presentation, tool: &str, args: Value) -> Value {
    let prepared = match prepare(tool, &args, &open(presentation)) {
        Ok(Prepared::Edit(edit)) => edit,
        Ok(_) => panic!("{tool} should edit"),
        Err(error) => panic!("{tool} was refused: {error}"),
    };
    let before = presentation.clone();
    let (answer, transaction) = presentation
        .edit(Origin::Mcp, |tx| prepared.apply(tx))
        .unwrap_or_else(|error| panic!("{tool} was prepared but failed: {error}"));
    let after = presentation.clone();
    let mut history = History::default();
    history.record(transaction);
    history.undo(presentation).unwrap();
    assert_eq!(*presentation, before, "{tool} was not undone");
    history.redo(presentation).unwrap();
    assert_eq!(*presentation, after, "{tool} was not redone");
    answer
}

fn refusal(presentation: &Presentation, tool: &str, args: Value) -> String {
    match prepare(tool, &args, &open(presentation)) {
        Err(error) => error.message().to_owned(),
        Ok(_) => panic!("{tool} should have been refused: {args}"),
    }
}

fn shape<'a>(presentation: &'a Presentation, id: &str) -> &'a Shape {
    presentation.shape(id.parse().unwrap()).unwrap()
}

fn body<'a>(presentation: &'a Presentation, id: &str) -> &'a TextBody {
    shape(presentation, id).text().unwrap()
}

fn texts_of(presentation: &Presentation, id: &str) -> Vec<String> {
    body(presentation, id)
        .paragraphs
        .iter()
        .map(TextParagraph::text)
        .collect()
}

fn table<'a>(presentation: &'a Presentation, id: &str) -> &'a kernova_slides::Table {
    match &shape(presentation, id).kind {
        ShapeKind::Table(table) => table,
        _ => panic!("{id} is no table"),
    }
}

/// The id of the one shape an edit added.
fn added(answer: &Value) -> String {
    answer["id"].as_str().unwrap().to_owned()
}

/// A deck with a table of three rows and columns on its blank slide, and
/// the table's id.
fn with_table() -> (Presentation, String) {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "add_slide_table",
        json!({ "slide": "s3", "rows": [["季度", "收入", "成本"], ["一", "120", "80"], ["二", "150", "90"]] }),
    );
    (presentation, added(&answer))
}

fn grid(presentation: &Presentation, id: &str) -> Value {
    read(presentation, "read_slides", json!({ "shape": id }))["shape"]["cells"].clone()
}

/// A GIF of 40 by 20 pixels, whose size is all that is read of it.
fn picture() -> String {
    let bytes = [b"GIF89a".as_slice(), &[40, 0, 20, 0, 0, 0, 0, 0x3b]].concat();
    kernova_document::base64::encode(&bytes)
}

fn with_picture() -> (Presentation, String) {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "add_slide_picture",
        json!({ "data": picture(), "slide": "s3" }),
    );
    (presentation, added(&answer))
}

#[test]
fn get_presentation_lists_the_slides() {
    let mut presentation = deck();
    edit(
        &mut presentation,
        "set_slide_properties",
        json!({ "slides": ["s3"], "hidden": true, "background": "#FFF2CC" }),
    );
    let answer = read(&presentation, "get_presentation", json!({}));
    assert_eq!(answer["file"], "总结.knp");
    assert_eq!(
        answer["slide_size_cm"],
        json!({ "width": 33.87, "height": 19.05 })
    );
    assert_eq!(answer["shown_slide"], "s1");
    assert_eq!(
        answer["slides"],
        json!([
            { "id": "s1", "number": 1, "title": "年度总结", "layout": "title", "shapes": 2 },
            {
                "id": "s2", "number": 2, "title": "进展", "layout": "title_and_content",
                "shapes": 2, "has_notes": true,
            },
            {
                "id": "s3", "number": 3, "title": null, "layout": "blank",
                "shapes": 0, "hidden": true, "background": "#FFF2CC",
            },
        ])
    );
    let empty = read(&Presentation::new(), "get_presentation", json!({}));
    assert_eq!(empty["shown_slide"], Value::Null);
    assert_eq!(empty["slides"], json!([]));
}

#[test]
fn read_slides_gives_shapes_with_their_places_and_paragraphs() {
    let presentation = deck();
    let answer = read(
        &presentation,
        "read_slides",
        json!({ "from": "s2", "count": 1 }),
    );
    assert_eq!(answer["total"], 3);
    assert_eq!(answer["next"], "s3");
    let slide = &answer["slides"][0];
    assert_eq!(slide["notes"], "先讲收入。");
    assert_eq!(
        slide["shapes"][1],
        json!({
            "id": "sh4", "kind": "shape", "placeholder": "content", "name": "Content Placeholder 3",
            "x_cm": 2.33, "y_cm": 5.07, "width_cm": 29.21, "height_cm": 12.09,
            "paragraphs": [
                { "text": "收入增长" }, { "text": "华东最快", "level": 1 }, { "text": "成本下降" },
            ],
        })
    );
    assert!(
        refusal(&presentation, "read_slides", json!({ "from": "2" })).contains("not slide numbers")
    );
    assert!(refusal(&presentation, "read_slides", json!({ "from": "s9" })).contains("no slide s9"));
    assert!(refusal(&presentation, "read_slides", json!({ "count": 0 })).contains("from 1"));
    assert!(refusal(&presentation, "read_slides", json!({ "from_row": 1 })).contains("`shape`"));
}

#[test]
fn read_slides_gives_formatting_when_asked() {
    let mut presentation = deck();
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": ["sh4"], "text": "增长", "bold": true, "color": "#C00000", "font_size": 32 }),
    );
    let answer = edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s2", "shape": "ellipse", "fill": "#FFFFFF", "line_color": "#000000", "line_width_pt": 2, "line_dash": "dash" }),
    );
    let ellipse = read(
        &presentation,
        "read_slides",
        json!({ "shape": added(&answer), "formatting": true }),
    );
    assert_eq!(ellipse["slide"], "s2");
    for (name, value) in [
        ("shape", json!("ellipse")),
        ("fill", json!("#FFFFFF")),
        ("line_color", json!("#000000")),
        ("line_width_pt", json!(2.0)),
        ("line_dash", json!("dash")),
        ("vertical_position", json!("middle")),
        ("paragraphs", json!([])),
    ] {
        assert_eq!(ellipse["shape"][name], value, "{name}");
    }
    let text = read(
        &presentation,
        "read_slides",
        json!({ "shape": "sh4", "formatting": true }),
    );
    assert_eq!(
        text["shape"]["paragraphs"][0],
        json!({
            "text": "收入增长",
            "runs": [
                { "text": "收入" },
                { "text": "增长", "bold": true, "color": "#C00000", "font_size": 32.0 },
            ],
        })
    );
}

#[test]
fn long_texts_and_tables_are_cut_until_read_alone() {
    let mut presentation = deck();
    let long = "长".repeat(6000);
    edit(
        &mut presentation,
        "set_slide_text",
        json!({ "shape": "sh4", "paragraphs": [long, "后面"] }),
    );
    let cut = read(&presentation, "read_slides", json!({ "from": "s2" }));
    let shape = &cut["slides"][0]["shapes"][1];
    assert_eq!(shape["paragraphs"].as_array().unwrap().len(), 1);
    assert_eq!(shape["paragraphs_total"], 2);
    assert!(shape["text_overflows"].is_object());
    let whole = read(&presentation, "read_slides", json!({ "shape": "sh4" }));
    assert_eq!(whole["shape"]["paragraphs"][0]["text"], long);

    let rows: Vec<Vec<String>> = (0..500)
        .map(|row| (0..5).map(|column| format!("{row}-{column}")).collect())
        .collect();
    let answer = edit(
        &mut presentation,
        "add_slide_table",
        json!({ "slide": "s3", "rows": rows }),
    );
    assert_eq!(answer["leaves_slide"], true);
    let id = added(&answer);
    let cut = read(&presentation, "read_slides", json!({ "from": "s3" }));
    assert_eq!(cut["slides"][0]["shapes"][0]["next_row"], 60);
    let rest = read(
        &presentation,
        "read_slides",
        json!({ "shape": id, "from_row": 400 }),
    );
    assert_eq!(rest["shape"]["cells"][0][0], "400-0");
    assert!(rest["shape"].get("next_row").is_none());
    assert!(
        refusal(
            &presentation,
            "read_slides",
            json!({ "shape": id, "from_row": 500 })
        )
        .contains("0 to 499")
    );
}

#[test]
fn find_in_slides_looks_in_shapes_tables_and_notes() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "set_slide_properties",
        json!({ "slides": ["s3"], "notes": "收入见表" }),
    );
    let answer = read(&presentation, "find_in_slides", json!({ "query": "收入" }));
    assert_eq!(answer["total"], 4);
    assert_eq!(
        answer["matches"],
        json!([
            { "slide": "s2", "number": 2, "shape": "sh4", "paragraph": 0, "text": "收入增长" },
            { "slide": "s2", "number": 2, "in": "notes", "text": "先讲收入。" },
            { "slide": "s3", "number": 3, "shape": id, "row": 0, "column": 1, "text": "收入" },
            { "slide": "s3", "number": 3, "in": "notes", "text": "收入见表" },
        ])
    );
    let limited = read(
        &presentation,
        "find_in_slides",
        json!({ "query": "收入", "limit": 1 }),
    );
    assert_eq!(limited["matches"].as_array().unwrap().len(), 1);
    assert!(refusal(&presentation, "find_in_slides", json!({ "query": "" })).contains("empty"));
}

#[test]
fn get_selected_slide_gives_the_slide_shapes_and_text_selected() {
    let presentation = deck();
    let selection =
        PresentationSelection::new(Some(SlideId(2)), vec!["sh4".parse().unwrap(), ShapeId(99)])
            .slides(vec![SlideId(1), SlideId(2)])
            .text(Some("增长".into()));
    let given = Open::new(&presentation, selection);
    let Ok(Prepared::Read(answer)) = prepare("get_selected_slide", &json!({}), &given) else {
        panic!("it should read");
    };
    assert_eq!(answer["slide"]["id"], "s2");
    assert_eq!(answer["selected_shapes"], json!(["sh4"]));
    assert_eq!(answer["selected_text"], "增长");
    assert_eq!(answer["selected_slides"], json!(["s1", "s2"]));
    let none = read(&Presentation::new(), "get_selected_slide", json!({}));
    assert_eq!(none["slide"], Value::Null);
}

#[test]
fn add_slides_writes_a_deck_in_one_edit() {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "add_slides",
        json!({
            "after": "s1",
            "slides": [
                { "layout": "section_header", "title": "第一部分" },
                {
                    "layout": "two_content", "title": "对比", "background": "#F2F2F2",
                    "paragraphs": ["左"], "second_paragraphs": [{ "text": "右", "bullet": "none", "alignment": "right" }],
                },
            ],
        }),
    );
    let order: Vec<String> = presentation
        .slides()
        .iter()
        .map(|slide| slide.id.to_string())
        .collect();
    assert_eq!(order, ["s1", "s4", "s5", "s2", "s3"]);
    assert_eq!(answer["added"][1]["number"], 3);
    let right = answer["added"][1]["shapes"][2]["id"].as_str().unwrap();
    assert_eq!(texts_of(&presentation, right), ["右"]);
    assert_eq!(
        body(&presentation, right).paragraphs[0].bullet,
        Some(Bullet::None)
    );
    edit(
        &mut presentation,
        "add_slides",
        json!({ "slides": [{}], "after": "start" }),
    );
    assert_eq!(presentation.slides()[0].layout, Layout::TitleAndContent);

    let refused = |slide: Value| refusal(&presentation, "add_slides", json!({ "slides": [slide] }));
    assert!(refused(json!({ "layout": "blank", "title": "x" })).contains("no title"));
    assert!(refused(json!({ "layout": "title_only", "paragraphs": ["x"] })).contains("no place"));
    assert!(refused(json!({ "second_paragraphs": ["x"] })).contains("two_content"));
    assert!(refused(json!({ "layout": "cover" })).contains("\"title\""));
    assert!(refused(json!({ "tittle": "x" })).contains("Unknown `tittle`"));
    assert!(refused(json!({ "paragraphs": [{ "text": "x", "level": 9 }] })).contains("0 to 8"));
    assert!(refused(json!({ "paragraphs": "x" })).contains("array of paragraphs"));
    assert!(refusal(&presentation, "add_slides", json!({ "slides": [] })).contains("required"));
}

#[test]
fn add_slides_tells_where_text_is_too_long() {
    let mut presentation = Presentation::new();
    let points: Vec<String> = (0..20).map(|n| format!("第 {n} 点说明")).collect();
    let answer = edit(
        &mut presentation,
        "add_slides",
        json!({ "slides": [{ "title": "短", "paragraphs": points }, { "title": "短", "paragraphs": ["一", "二"] }] }),
    );
    let full = &answer["added"][0]["shapes"][1]["text_overflows"]["needs_about_cm"];
    assert!(full.as_f64().unwrap() > 15.0, "{answer}");
    assert!(
        answer["added"][1]["shapes"][1]
            .get("text_overflows")
            .is_none()
    );
}

#[test]
fn edit_slides_moves_copies_and_deletes() {
    let mut presentation = deck();
    let order = |presentation: &Presentation| -> Vec<String> {
        presentation
            .slides()
            .iter()
            .map(|slide| slide.id.to_string())
            .collect()
    };
    edit(
        &mut presentation,
        "edit_slides",
        json!({ "action": "move", "slides": ["s3", "s2"], "after": "start" }),
    );
    assert_eq!(order(&presentation), ["s3", "s2", "s1"]);
    edit(
        &mut presentation,
        "edit_slides",
        json!({ "action": "move", "slides": ["s3"] }),
    );
    assert_eq!(order(&presentation), ["s2", "s1", "s3"]);
    edit(
        &mut presentation,
        "edit_slides",
        json!({ "action": "move", "slides": ["s3"], "after": "s2" }),
    );
    assert_eq!(order(&presentation), ["s2", "s3", "s1"]);
    let answer = edit(
        &mut presentation,
        "edit_slides",
        json!({ "action": "duplicate", "slides": ["s3", "s2"] }),
    );
    assert_eq!(order(&presentation), ["s2", "s3", "s4", "s5", "s1"]);
    assert_eq!(
        answer["slides"][2],
        json!({ "id": "s4", "number": 3, "title": "进展", "added": true })
    );
    edit(
        &mut presentation,
        "edit_slides",
        json!({ "action": "delete", "slides": ["s2", "s3", "s4", "s5", "s1"] }),
    );
    assert!(presentation.slides().is_empty());

    let presentation = deck();
    let refused = |args: Value| refusal(&presentation, "edit_slides", args);
    assert!(
        refused(json!({ "action": "move", "slides": ["s2"], "after": "s2" }))
            .contains("one of the slides")
    );
    assert!(refused(json!({ "action": "delete", "slides": [] })).contains("at least one"));
    assert!(
        refused(json!({ "action": "delete", "slides": ["s1"], "after": "s2" })).contains("`after`")
    );
    assert!(refused(json!({ "action": "delete", "slides": ["sh1"] })).contains("not a slide"));
}

#[test]
fn set_slide_properties_changes_layouts_and_notes() {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "set_slide_properties",
        json!({ "slides": ["s2"], "layout": "two_content", "notes": "改过" }),
    );
    assert_eq!(answer["slides"][0]["layout"], "two_content");
    let slide = presentation.slide(SlideId(2)).unwrap();
    assert_eq!(slide.shapes.len(), 3);
    assert_eq!(slide.notes, "改过");
    assert_eq!(texts_of(&presentation, "sh4")[0], "收入增长");
    edit(
        &mut presentation,
        "set_slide_properties",
        json!({ "all_slides": true, "background": "#222222" }),
    );
    assert!(
        presentation
            .slides()
            .iter()
            .all(|slide| slide.background == Color::from_hex("222222").map(Fill::Solid))
    );
    edit(
        &mut presentation,
        "set_slide_properties",
        json!({ "slides": ["s1"], "background": "" }),
    );
    assert_eq!(presentation.slides()[0].background, None);
    let refused = |args: Value| refusal(&presentation, "set_slide_properties", args);
    assert!(refused(json!({ "background": "#000000" })).contains("`slides` is required"));
    assert!(refused(json!({ "slides": ["s1"] })).contains("Nothing to change"));
    assert!(refused(json!({ "slides": ["s1", "s2"], "notes": "x" })).contains("one slide"));
    assert!(
        refused(json!({ "slides": ["s1"], "all_slides": true, "hidden": true })).contains("either")
    );
}

#[test]
fn set_slide_size_scales_what_is_on_the_slides() {
    let (mut presentation, id) = with_table();
    let before = shape(&presentation, &id).frame;
    edit(
        &mut presentation,
        "set_slide_size",
        json!({ "size": "4:3" }),
    );
    assert_eq!(presentation.slide_size(), SlideSize::STANDARD);
    let after = shape(&presentation, &id).frame;
    assert_eq!(after.width, before.width * 3 / 4);
    // Text without a size of its own is scaled from its layout's.
    let title = body(&presentation, "sh3");
    assert_eq!(title.paragraphs[0].runs[0].format.size, Some(33.0));
    let answer = edit(
        &mut presentation,
        "set_slide_size",
        json!({ "width_cm": 20, "height_cm": 10, "content": "keep" }),
    );
    assert_eq!(answer["scaled_shapes"], 0);
    let same = edit(
        &mut presentation,
        "set_slide_size",
        json!({ "width_cm": 20, "height_cm": 10 }),
    );
    assert_eq!(same["changed"], false);
    let refused = |args: Value| refusal(&presentation, "set_slide_size", args);
    assert!(refused(json!({ "width_cm": 20 })).contains("both"));
    assert!(refused(json!({ "size": "4:3", "width_cm": 20 })).contains("either"));
    assert!(refused(json!({ "width_cm": 1, "height_cm": 20 })).contains("2.54"));
}

#[test]
fn set_slide_footers_shows_changes_and_removes_them() {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "set_slide_footers",
        json!({ "slide_number": true, "footer": "内部资料", "date": "2026年3月1日", "date_updates": true }),
    );
    assert_eq!(answer["changed_slides"], 2);
    assert_eq!(presentation.slides()[0].shapes.len(), 2);
    let slide = &presentation.slides()[2];
    assert_eq!(slide.shapes.len(), 3);
    let fields: Vec<Option<String>> = slide
        .shapes
        .iter()
        .map(|shape| shape.text().unwrap().paragraphs[0].runs[0].field.clone())
        .collect();
    assert_eq!(
        fields,
        [Some("datetime4".into()), None, Some("slidenum".into())]
    );
    edit(
        &mut presentation,
        "set_slide_footers",
        json!({ "footer": "公开", "slide_number": false }),
    );
    let texts: Vec<String> = presentation.slides()[2]
        .shapes
        .iter()
        .map(Shape::plain_text)
        .collect();
    assert_eq!(texts, ["2026年3月1日", "公开"]);
    edit(
        &mut presentation,
        "set_slide_footers",
        json!({ "slides": ["s3"], "footer": "", "date": "" }),
    );
    assert!(presentation.slides()[2].shapes.is_empty());
    let refused = |args: Value| refusal(&presentation, "set_slide_footers", args);
    assert!(refused(json!({})).contains("Nothing to change"));
    assert!(refused(json!({ "footer": "a\nb" })).contains("one line"));
    assert!(refused(json!({ "footer": "a", "date_updates": true })).contains("goes with `date`"));
}

#[test]
fn add_slide_shape_adds_text_boxes_shapes_and_lines() {
    let mut presentation = deck();
    let answer = edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s3", "paragraphs": ["说明", "第二行"], "x_cm": 2, "y_cm": 3, "width_cm": 8 }),
    );
    assert_eq!(answer["slide"], "s3");
    assert_eq!(answer["width_cm"], 8.0);
    assert!(answer["height_cm"].as_f64().unwrap() > 1.5);
    let id = added(&answer);
    assert_eq!(texts_of(&presentation, &id), ["说明", "第二行"]);
    assert!(geometry(shape(&presentation, &id)).unwrap().text_box);

    let answer = edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s3", "shape": "roundrect", "paragraphs": ["开始"], "width_cm": 4, "height_cm": 2, "name": "起点" }),
    );
    let id = added(&answer);
    assert_eq!(answer["x_cm"], 14.93);
    let round = shape(&presentation, &id);
    assert_eq!(round.name, "起点");
    let look = geometry(round).unwrap();
    assert_eq!(look.preset, "roundRect");
    // White text in the middle of the usual blue.
    assert_eq!(look.text.anchor, Some(VerticalAnchor::Middle));
    assert_eq!(look.text.paragraphs[0].runs[0].format.color, None);
    let ink = round.text_color(presentation.theme());
    assert_eq!(ink.map(Color::to_hex).as_deref(), Some("FFFFFF"));

    let answer = edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s3", "shape": "straightConnector1", "x_cm": 10, "y_cm": 8, "to_x_cm": 4, "to_y_cm": 9, "line_end": "triangle", "line_color": "#FF0000", "line_width_pt": 3 }),
    );
    let line = shape(&presentation, &added(&answer));
    assert!(line.frame.flip_h && !line.frame.flip_v);
    assert_eq!((cm(line.frame.x), cm(line.frame.width)), (4.0, 6.0));
    let outline = geometry(line).unwrap().outline.as_ref().unwrap();
    assert_eq!(outline.tail.kind, LineEndKind::Triangle);
    assert_eq!(outline.width, 38_100);
    assert!(geometry(line).unwrap().fill.is_none());

    let off = edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s3", "x_cm": 30, "y_cm": 1 }),
    );
    assert_eq!(off["leaves_slide"], true);

    let refused = |args: Value| refusal(&presentation, "add_slide_shape", args);
    assert!(refused(json!({})).contains("`slide` is required"));
    assert!(refused(json!({ "slide": "s3", "shape": "arrow" })).contains("rightArrow"));
    assert!(refused(json!({ "slide": "s3", "shape": "圆" })).contains("ellipse"));
    assert!(
        refused(json!({ "slide": "s3", "shape": "line", "paragraphs": ["x"] })).contains("no text")
    );
    assert!(refused(json!({ "slide": "s3", "shape": "line", "to_x_cm": 3 })).contains("`x_cm`"));
    assert!(refused(json!({ "slide": "s3", "to_x_cm": 3 })).contains("lines"));
    assert!(refused(json!({ "slide": "s3", "width_cm": -1 })).contains("from 0"));
    assert!(refused(json!({ "slide": "s3", "x_cm": 1e300 })).contains("500"));
}

#[test]
fn add_slide_table_fills_an_empty_placeholder_or_the_middle() {
    let (presentation, id) = with_table();
    assert_eq!(
        grid(&presentation, &id),
        json!([
            ["季度", "收入", "成本"],
            ["一", "120", "80"],
            ["二", "150", "90"]
        ])
    );
    let middle = shape(&presentation, &id).frame;
    let size = presentation.slide_size();
    assert_eq!(middle.x * 2 + middle.width, size.width);

    let mut presentation = deck();
    edit(
        &mut presentation,
        "set_slide_text",
        json!({ "shape": "sh4", "paragraphs": [] }),
    );
    let answer = edit(
        &mut presentation,
        "add_slide_table",
        json!({ "slide": "s2", "rows": [["a", 1], [null, true]], "header_row": false }),
    );
    let id = added(&answer);
    let slide = presentation.slide(SlideId(2)).unwrap();
    assert_eq!(slide.shapes.len(), 2);
    assert_eq!(slide.shapes[1].id.to_string(), id);
    assert!(slide.shapes[1].placeholder.is_some());
    assert!(!table(&presentation, &id).first_row);
    assert_eq!(grid(&presentation, &id), json!([["a", "1"], ["", "true"]]));

    let refused = |args: Value| refusal(&presentation, "add_slide_table", args);
    assert!(refused(json!({ "slide": "s3", "rows": [] })).contains("at least one row"));
    assert!(refused(json!({ "slide": "s3", "rows": [[]] })).contains("at least one cell"));
    assert!(refused(json!({ "slide": "s3", "rows": ["a"] })).contains("array of rows"));
    let wide = vec![vec!["x"; 1001]];
    assert!(refused(json!({ "slide": "s3", "rows": wide })).contains("at most"));
}

#[test]
fn add_slide_picture_fits_the_slide_a_placeholder_or_a_width() {
    let (presentation, id) = with_picture();
    let own = shape(&presentation, &id).frame;
    assert_eq!((own.width, own.height), (381_000, 190_500));
    assert_eq!(presentation.images().len(), 1);

    let mut presentation = deck();
    edit(
        &mut presentation,
        "set_slide_text",
        json!({ "shape": "sh4", "paragraphs": [] }),
    );
    let answer = edit(
        &mut presentation,
        "add_slide_picture",
        json!({ "data": picture(), "slide": "s2" }),
    );
    assert_eq!(answer["height_cm"], 12.09);
    let answer = edit(
        &mut presentation,
        "add_slide_picture",
        json!({ "data": picture(), "slide": "s2", "width_cm": 8, "x_cm": 1, "y_cm": 1 }),
    );
    assert_eq!(
        (&answer["width_cm"], &answer["height_cm"]),
        (&json!(8.0), &json!(4.0))
    );
    let refused = |args: Value| refusal(&presentation, "add_slide_picture", args);
    assert!(refused(json!({ "slide": "s2" })).contains("`path` is required"));
    assert!(refused(json!({ "slide": "s2", "data": "%%" })).contains("base64"));
    assert!(refused(json!({ "slide": "s2", "data": "aGVsbG8=" })).contains("not a picture"));
}

#[test]
fn arrange_shapes_places_sizes_turns_and_orders() {
    let (mut presentation, table_id) = with_table();
    let answer = edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": ["sh4"], "x_cm": 1, "width_cm": 10, "rotation": -90, "flip_horizontal": true }),
    );
    assert_eq!(answer["shapes"][0]["x_cm"], 1.0);
    assert_eq!(answer["shapes"][0]["rotation"], 270.0);
    assert_eq!(shape(&presentation, "sh4").frame.width, 3_600_000);
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": ["sh3", "sh4"], "move_y_cm": 1 }),
    );
    assert_eq!(cm(shape(&presentation, "sh3").frame.y), 2.01);
    // A table's columns are sized with it.
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": [table_id], "width_cm": 15 }),
    );
    assert_eq!(table(&presentation, &table_id).columns, vec![1_800_000; 3]);
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": ["sh4"], "order": "back" }),
    );
    let slide = presentation.slide(SlideId(2)).unwrap();
    assert_eq!(slide.shapes[0].id.to_string(), "sh4");

    let refused = |args: Value| refusal(&presentation, "arrange_shapes", args);
    assert!(refused(json!({ "shapes": ["sh4"] })).contains("Nothing to change"));
    assert!(refused(json!({ "shapes": [] })).contains("at least one"));
    assert!(refused(json!({ "shapes": ["s4"], "x_cm": 1 })).contains("not a shape"));
    assert!(refused(json!({ "shapes": ["sh99"], "x_cm": 1 })).contains("no shape sh99"));
    assert!(refused(json!({ "shapes": [table_id], "rotation": 5 })).contains("cannot be turned"));
    assert!(refused(json!({ "shapes": ["sh4"], "x_cm": 1, "move_x_cm": 1 })).contains("either"));
    assert!(
        refused(json!({ "shapes": ["sh1", "sh4"], "align": "left" })).contains("different slides")
    );
    assert!(
        refused(json!({ "shapes": ["sh4"], "align": "left", "align_to": "shapes" }))
            .contains("2 shapes")
    );
}

#[test]
fn arrange_shapes_lines_shapes_up_and_spaces_them() {
    let mut presentation = deck();
    let mut ids = Vec::new();
    for (x, width) in [(1, 2), (5, 4), (20, 3)] {
        let answer = edit(
            &mut presentation,
            "add_slide_shape",
            json!({ "slide": "s3", "shape": "rect", "x_cm": x, "y_cm": x, "width_cm": width, "height_cm": 1 }),
        );
        ids.push(added(&answer));
    }
    let xs = |presentation: &Presentation| -> Vec<f64> {
        ids.iter()
            .map(|id| cm(shape(presentation, id).frame.x))
            .collect()
    };
    let mut across = presentation.clone();
    edit(
        &mut across,
        "arrange_shapes",
        json!({ "shapes": ids, "align": "distribute_across" }),
    );
    // From 1 to 23, 9 of it taken: gaps of 6.5.
    assert_eq!(xs(&across), [1.0, 9.5, 20.0]);
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": ids, "align": "right" }),
    );
    assert_eq!(xs(&presentation), [21.0, 19.0, 20.0]);
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": [ids[0]], "align": "center" }),
    );
    assert_eq!(xs(&presentation)[0], 15.93);
    // Orders keep the shapes' own.
    edit(
        &mut presentation,
        "arrange_shapes",
        json!({ "shapes": [ids[0], ids[1]], "order": "forward" }),
    );
    let order: Vec<String> = presentation.slides()[2]
        .shapes
        .iter()
        .map(|shape| shape.id.to_string())
        .collect();
    assert_eq!(order, [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
}

#[test]
fn format_shapes_changes_fill_line_form_crop_and_name() {
    let mut presentation = deck();
    let id = added(&edit(
        &mut presentation,
        "add_slide_shape",
        json!({ "slide": "s3", "shape": "rect" }),
    ));
    edit(
        &mut presentation,
        "format_shapes",
        json!({ "shapes": [id], "fill": "", "line_width_pt": 4, "line_dash": "dot", "shape": "roundRect", "adjustments": { "adj": 50000 }, "name": "框" }),
    );
    let look = geometry(shape(&presentation, &id)).unwrap();
    assert!(look.fill.is_none());
    assert_eq!(look.outline.as_ref().unwrap().dash, Dash::Dot);
    assert_eq!(look.adjustments[0].value, 50000);
    edit(
        &mut presentation,
        "format_shapes",
        json!({ "shapes": [id], "shape": "ellipse", "line_color": "" }),
    );
    let look = geometry(shape(&presentation, &id)).unwrap();
    assert!(look.adjustments.is_empty() && look.outline.is_none());

    let (mut pictured, picture) = with_picture();
    edit(
        &mut pictured,
        "format_shapes",
        json!({ "shapes": [picture], "crop_percent": { "left": 25, "bottom": 10 } }),
    );
    let read_back = read(&pictured, "read_slides", json!({ "shape": picture }));
    assert_eq!(
        read_back["shape"]["crop_percent"],
        json!({ "left": 25.0, "top": 0.0, "right": 0.0, "bottom": 10.0 })
    );

    let refused = |args: Value| refusal(&presentation, "format_shapes", args);
    assert!(refused(json!({ "shapes": [id] })).contains("Nothing to change"));
    assert!(refused(json!({ "shapes": [id], "fill": "blue" })).contains("#RRGGBB"));
    assert!(refused(json!({ "shapes": [id], "crop_percent": {} })).contains("not a picture"));
    assert!(refused(json!({ "shapes": [id], "adjustments": { "a b": 1 } })).contains("16"));
    assert!(refused(json!({ "shapes": [id, "sh3"], "name": "x" })).contains("one shape"));
    assert!(
        refused(json!({ "shapes": [id], "line_color": "", "line_width_pt": 1 }))
            .contains("takes the line away")
    );
    assert!(
        refusal(
            &pictured,
            "format_shapes",
            json!({ "shapes": [picture], "fill": "#000000" })
        )
        .contains("is a picture")
    );
    assert!(
        refusal(
            &pictured,
            "format_shapes",
            json!({ "shapes": [picture], "crop_percent": { "left": 60, "right": 60 } })
        )
        .contains("99")
    );
    let (tabled, table) = with_table();
    assert!(
        refusal(
            &tabled,
            "format_shapes",
            json!({ "shapes": [table], "fill": "#000000" })
        )
        .contains("edit_slide_table")
    );
}

#[test]
fn edit_shapes_copies_to_other_slides_and_deletes() {
    let (mut presentation, picture) = with_picture();
    let answer = edit(
        &mut presentation,
        "edit_shapes",
        json!({ "action": "copy", "shapes": [picture], "to_slides": ["s1", "s2"] }),
    );
    assert_eq!(answer["copies"].as_array().unwrap().len(), 2);
    let copy = answer["copies"][0]["id"].as_str().unwrap();
    assert_eq!(
        shape(&presentation, copy).frame,
        shape(&presentation, &picture).frame
    );
    // A copy of the title beside it is no second title, but looks like it.
    let answer = edit(
        &mut presentation,
        "edit_shapes",
        json!({ "action": "copy", "shapes": ["sh3"] }),
    );
    let copy = shape(&presentation, answer["copies"][0]["id"].as_str().unwrap());
    assert!(copy.placeholder.is_none());
    assert_eq!(
        copy.text().unwrap().paragraphs[0].runs[0].format.size,
        Some(44.0)
    );
    assert_eq!(copy.frame.x, shape(&presentation, "sh3").frame.x + 228_600);
    edit(
        &mut presentation,
        "edit_shapes",
        json!({ "action": "delete", "shapes": ["sh3", "sh4"] }),
    );
    assert!(presentation.shape(ShapeId(3)).is_none());
    assert!(
        refusal(
            &presentation,
            "edit_shapes",
            json!({ "action": "delete", "shapes": ["sh1"], "to_slides": ["s1"] })
        )
        .contains("`to_slides`")
    );
}

#[test]
fn copies_are_counted_before_they_are_made() {
    let mut presentation = deck();
    let more: Vec<Value> = (0..98).map(|_| json!({})).collect();
    edit(&mut presentation, "add_slides", json!({ "slides": more }));
    let slides: Vec<String> = presentation
        .slides()
        .iter()
        .map(|slide| slide.id.to_string())
        .collect();
    let shapes = ["sh1", "sh2", "sh3", "sh4", "sh5"];
    assert!(
        refusal(
            &presentation,
            "edit_shapes",
            json!({ "action": "copy", "shapes": shapes, "to_slides": slides })
        )
        .contains("505 copies")
    );
}

#[test]
fn set_slide_text_keeps_the_look_of_each_level() {
    let mut presentation = deck();
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": ["sh4"], "text": "华东最快", "color": "#C00000" }),
    );
    edit(
        &mut presentation,
        "set_slide_text",
        json!({ "shape": "sh4", "paragraphs": ["一", "二", { "text": "三", "level": 1 }, { "text": "四\n五", "level": 2, "bullet": "–" }] }),
    );
    let body = body(&presentation, "sh4");
    let color = |index: usize| body.paragraphs[index].runs[0].format.color;
    assert_eq!(color(1), None);
    assert_eq!(color(2), Color::from_hex("C00000"));
    assert_eq!(body.paragraphs[3].text(), "四\n五");
    assert_eq!(
        body.paragraphs[3].bullet,
        Some(Bullet::Char {
            char: "–".into(),
            font: None
        })
    );
    let emptied = edit(
        &mut presentation,
        "set_slide_text",
        json!({ "shape": "sh4", "paragraphs": [] }),
    );
    assert_eq!(emptied["id"], "sh4");
    assert!(self::body(&presentation, "sh4").is_empty());

    let (tabled, table) = with_table();
    assert!(
        refusal(
            &tabled,
            "set_slide_text",
            json!({ "shape": table, "paragraphs": ["x"] })
        )
        .contains("set_slide_table_cells")
    );
    let refused = |args: Value| refusal(&presentation, "set_slide_text", args);
    assert!(refused(json!({ "shape": "sh4" })).contains("`paragraphs` is required"));
    assert!(refused(json!({ "shape": "sh4", "paragraphs": [1] })).contains("must be a string"));
    assert!(
        refused(json!({ "shape": "sh4", "paragraphs": [{ "text": "x", "bullet": "a long one" }] }))
            .contains("not a bullet")
    );
    assert!(
        refused(json!({ "shape": "sh4", "paragraphs": [{ "text": "x", "bullet": "dash" }] }))
            .contains("not a bullet")
    );
    assert!(
        refused(json!({ "shape": "sh4", "paragraphs": ["x".repeat(200_000)] }))
            .contains("too much text")
    );
}

#[test]
fn text_set_like_a_link_is_no_link() {
    let old = TextBody {
        paragraphs: vec![TextParagraph {
            runs: vec![TextRun::with_format(
                "旧",
                RunFormat {
                    bold: Some(true),
                    link: Some("https://example.com".into()),
                    ..RunFormat::default()
                },
            )],
            ..TextParagraph::default()
        }],
        ..TextBody::default()
    };
    let new = super::text::paragraphs_like(&[Written::plain("新")], &old);
    assert_eq!(new[0].runs[0].format.bold, Some(true));
    assert_eq!(new[0].runs[0].format.link, None);
}

#[test]
fn replace_in_slides_keeps_formatting_and_wants_one_match() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": ["sh4"], "text": "增长", "bold": true }),
    );
    let message = refusal(
        &presentation,
        "replace_in_slides",
        json!({ "find": "收入", "replace": "营收" }),
    );
    assert!(
        message.contains("3 times") && message.contains("the notes of s2"),
        "{message}"
    );
    edit(
        &mut presentation,
        "replace_in_slides",
        json!({ "find": "入增", "replace": "益上", "shape": "sh4" }),
    );
    let runs = &body(&presentation, "sh4").paragraphs[0].runs;
    assert_eq!(runs[0].text, "收益上");
    assert_eq!(
        (runs[1].text.as_str(), runs[1].format.bold),
        ("长", Some(true))
    );
    let answer = edit(
        &mut presentation,
        "replace_in_slides",
        json!({ "find": "收", "replace": "营", "all": true }),
    );
    assert_eq!(answer["replaced"], 3);
    assert_eq!(answer["in_notes"], 1);
    assert_eq!(grid(&presentation, &id)[0][1], "营入");
    assert_eq!(presentation.slide(SlideId(2)).unwrap().notes, "先讲营入。");

    let refused = |args: Value| refusal(&presentation, "replace_in_slides", args);
    assert!(refused(json!({ "find": "无", "replace": "" })).contains("not in the presentation"));
    assert!(refused(json!({ "find": "", "replace": "" })).contains("empty"));
    assert!(
        refused(json!({ "find": "营", "replace": "", "slide": "s1", "shape": "sh4" }))
            .contains("not on slide")
    );
}

#[test]
fn text_powerpoint_writes_itself_is_not_replaced() {
    let mut presentation = deck();
    edit(
        &mut presentation,
        "set_slide_footers",
        json!({ "slide_number": true }),
    );
    assert!(
        refusal(
            &presentation,
            "replace_in_slides",
            json!({ "find": "#", "replace": "1", "all": true })
        )
        .contains("is not in")
    );
}

#[test]
fn format_slide_text_formats_shapes_matches_and_cells() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": ["sh3", "sh4"], "font": "Arial", "font_east_asian": "微软雅黑", "font_size": 20, "italic": true, "link": "https://example.com" }),
    );
    let format = &body(&presentation, "sh4").paragraphs[1].runs[0].format;
    assert_eq!(format.font.as_deref(), Some("Arial"));
    assert_eq!(format.font_east_asian.as_deref(), Some("微软雅黑"));
    assert_eq!(format.size, Some(20.0));
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": ["sh3", "sh4"], "font": "", "font_east_asian": "", "font_size": 0, "link": "" }),
    );
    let format = &body(&presentation, "sh4").paragraphs[1].runs[0].format;
    assert_eq!(
        *format,
        RunFormat {
            italic: Some(true),
            ..RunFormat::default()
        }
    );
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": [id], "rows": [1, 2], "columns": [0, 0], "bold": true }),
    );
    let bold = |row: usize, column: usize| {
        table(&presentation, &id).rows[row].cells[column]
            .text
            .paragraphs[0]
            .runs[0]
            .format
            .bold
    };
    assert_eq!(
        (bold(0, 0), bold(1, 0), bold(1, 1)),
        (None, Some(true), None)
    );

    let refused = |args: Value| refusal(&presentation, "format_slide_text", args);
    assert!(refused(json!({ "shapes": ["sh4"] })).contains("Nothing to change"));
    assert!(refused(json!({ "shapes": ["sh4"], "text": "没有", "bold": true })).contains("not in"));
    assert!(refused(json!({ "shapes": ["sh4"], "rows": [0, 0], "bold": true })).contains("tables"));
    assert!(refused(json!({ "shapes": [id], "rows": [0, 9], "bold": true })).contains("0 to 2"));
    assert!(
        refused(json!({ "shapes": [id], "rows": [1], "bold": true })).contains("first and last")
    );
    assert!(refused(json!({ "shapes": ["sh4"], "link": "example.com" })).contains("full address"));
    assert!(refused(json!({ "shapes": ["sh4"], "font_size": 0.5 })).contains("from 1"));
}

#[test]
fn format_slide_paragraphs_sets_bullets_spacing_and_position() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "format_slide_paragraphs",
        json!({
            "shapes": ["sh4"], "paragraphs": [0, 2], "alignment": "center", "bullet": "ea1ChsPeriod",
            "start_number": 3, "line_spacing": 1.5, "space_before_pt": 6, "space_after_pt": 0, "level": 1,
        }),
    );
    let answer = read(
        &presentation,
        "read_slides",
        json!({ "shape": "sh4", "formatting": true }),
    );
    assert_eq!(
        answer["shape"]["paragraphs"],
        json!([
            {
                "text": "收入增长", "level": 1, "bullet": "ea1ChsPeriod", "start_number": 3,
                "alignment": "center", "line_spacing": 1.5, "space_before_pt": 6.0, "space_after_pt": 0.0,
            },
            { "text": "华东最快", "level": 1 },
            {
                "text": "成本下降", "level": 1, "bullet": "ea1ChsPeriod", "start_number": 3,
                "alignment": "center", "line_spacing": 1.5, "space_before_pt": 6.0, "space_after_pt": 0.0,
            },
        ])
    );
    edit(
        &mut presentation,
        "format_slide_paragraphs",
        json!({ "shapes": ["sh4"], "alignment": "default", "bullet": "default", "line_spacing": 0, "vertical_position": "bottom", "wrap": false }),
    );
    let text = body(&presentation, "sh4");
    assert_eq!(text.anchor, Some(VerticalAnchor::Bottom));
    assert!(!text.wrap);
    assert_eq!(text.paragraphs[0].bullet, None);
    edit(
        &mut presentation,
        "format_slide_paragraphs",
        json!({ "shapes": [id], "columns": [1, 2], "alignment": "right", "exact_line_spacing_pt": 20 }),
    );
    let refused = |args: Value| refusal(&presentation, "format_slide_paragraphs", args);
    assert!(refused(json!({ "shapes": ["sh4"] })).contains("Nothing to change"));
    assert!(
        refused(json!({ "shapes": ["sh4"], "paragraphs": [7], "level": 0 }))
            .contains("no paragraph 7")
    );
    assert!(
        refused(json!({ "shapes": ["sh4"], "line_spacing": 1, "exact_line_spacing_pt": 9 }))
            .contains("either")
    );
    assert!(refused(json!({ "shapes": ["sh4"], "start_number": 2 })).contains("numbered"));
}

#[test]
fn set_slide_table_cells_sets_a_block() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "format_slide_text",
        json!({ "shapes": [id], "rows": [1, 1], "bold": true }),
    );
    let answer = edit(
        &mut presentation,
        "set_slide_table_cells",
        json!({ "table": id, "row": 1, "column": 1, "rows": [["130", null], ["", "95\n估"]] }),
    );
    assert_eq!(answer["set"], 3);
    assert_eq!(
        grid(&presentation, &id),
        json!([
            ["季度", "收入", "成本"],
            ["一", "130", "80"],
            ["二", "", "95\n估"]
        ])
    );
    let run = &table(&presentation, &id).rows[1].cells[1].text.paragraphs[0].runs[0];
    assert_eq!(run.format.bold, Some(true));
    let refused = |args: Value| refusal(&presentation, "set_slide_table_cells", args);
    assert!(
        refused(json!({ "table": id, "row": 2, "rows": [["a"], ["b"]] }))
            .contains("past the table")
    );
    assert!(refused(json!({ "table": id, "rows": [[null]] })).contains("sets no cell"));
    assert!(refused(json!({ "table": "sh4", "rows": [["a"]] })).contains("not a table"));
    assert!(refused(json!({ "table": id, "row": 3, "rows": [["a"]] })).contains("0 to 2"));
}

#[test]
fn edit_slide_table_puts_rows_and_columns_in_and_out() {
    let (mut presentation, id) = with_table();
    let answer = edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "insert_rows", "at": 1, "count": 2 }),
    );
    assert_eq!(answer["rows"], 5);
    assert_eq!(
        grid(&presentation, &id),
        json!([
            ["季度", "收入", "成本"],
            ["", "", ""],
            ["", "", ""],
            ["一", "120", "80"],
            ["二", "150", "90"]
        ])
    );
    let frame = shape(&presentation, &id).frame;
    assert_eq!(frame.height, 5 * 365_760);
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "delete_rows", "indices": [1, 2] }),
    );
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "insert_columns", "at": 0 }),
    );
    assert_eq!(
        grid(&presentation, &id)[0],
        json!(["", "季度", "收入", "成本"])
    );
    // Columns past the slide's edge share the width there was.
    let before = shape(&presentation, &id).frame.width;
    let answer = edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "insert_columns", "count": 20 }),
    );
    assert_eq!(answer["columns"], 24);
    assert!((shape(&presentation, &id).frame.width - before).abs() < 100);
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "delete_columns", "indices": (3..24).collect::<Vec<_>>() }),
    );
    assert_eq!(grid(&presentation, &id)[1], json!(["", "一", "120"]));
    let refused = |args: Value| refusal(&presentation, "edit_slide_table", args);
    assert!(
        refused(json!({ "table": id, "action": "delete_rows", "indices": [0, 1, 2] }))
            .contains("edit_shapes")
    );
    assert!(refused(json!({ "table": id, "action": "delete_rows" })).contains("`indices`"));
    assert!(refused(json!({ "table": id, "action": "insert_rows", "at": 9 })).contains("0 to 3"));
    assert!(
        refused(json!({ "table": id, "action": "insert_rows", "indices": [1] }))
            .contains("does not go with")
    );
    assert!(refused(json!({ "table": id, "action": "turn" })).contains("Unknown action"));
}

#[test]
fn merged_cells_of_a_slide_table_follow_its_rows_and_columns() {
    let (mut presentation, id) = with_table();
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "merge_cells", "rows": [1, 2], "columns": [0, 1] }),
    );
    assert_eq!(
        grid(&presentation, &id),
        json!([
            ["季度", "收入", "成本"],
            ["一\n120\n二\n150", null, "80"],
            [null, null, "90"]
        ])
    );
    let refused = |args: Value| refusal(&presentation, "edit_slide_table", args);
    assert!(
        refused(json!({ "table": id, "action": "merge_cells", "rows": [0, 1], "columns": [0, 0] }))
            .contains("cut through")
    );
    assert!(
        refused(json!({ "table": id, "action": "merge_cells", "rows": [0, 0], "columns": [0, 0] }))
            .contains("two cells")
    );
    assert!(
        refused(json!({ "table": id, "action": "split_cell", "row": 0, "column": 0 }))
            .contains("not a merged cell")
    );
    assert!(
        refusal(
            &presentation,
            "set_slide_table_cells",
            json!({ "table": id, "row": 2, "rows": [["x"]] })
        )
        .contains("covered")
    );
    // A row put in the middle of the merged cell makes it longer.
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "insert_rows", "at": 2 }),
    );
    assert_eq!(table(&presentation, &id).rows[1].cells[0].row_span, 3);
    assert_eq!(
        grid(&presentation, &id),
        json!([
            ["季度", "收入", "成本"],
            ["一\n120\n二\n150", null, "80"],
            [null, null, ""],
            [null, null, "90"]
        ])
    );
    // Without its first row and column, the rest keeps its text.
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "delete_rows", "indices": [1] }),
    );
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "delete_columns", "indices": [0] }),
    );
    let cell = &table(&presentation, &id).rows[1].cells[0];
    assert_eq!((cell.row_span, cell.column_span), (2, 1));
    assert_eq!(cell.text.plain_text(), "一\n120\n二\n150");
    assert_eq!(
        grid(&presentation, &id),
        json!([["收入", "成本"], ["一\n120\n二\n150", ""], [null, "90"]])
    );
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "split_cell", "row": 2, "column": 0 }),
    );
    assert_eq!(table(&presentation, &id).rows[1].cells[0].row_span, 1);
}

#[test]
fn edit_slide_table_sizes_fills_and_styles() {
    let (mut presentation, id) = with_table();
    let answer = edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "set_column_widths", "widths_cm": [2, 4, 4] }),
    );
    assert_eq!(answer["table"]["width_cm"], 10.0);
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "set_row_heights", "heights_cm": [2, 1, 1] }),
    );
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "fill_cells", "rows": [0, 0], "color": "#1F4E79" }),
    );
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "set_style", "banded_rows": false, "styled": false }),
    );
    let answer = read(
        &presentation,
        "read_slides",
        json!({ "shape": id, "formatting": true }),
    );
    let shape = &answer["shape"];
    assert_eq!(shape["row_heights_cm"], json!([2.0, 1.0, 1.0]));
    assert_eq!(shape["cell_fills"].as_array().unwrap().len(), 3);
    assert_eq!(shape["banded_rows"], false);
    assert_eq!(shape["styled"], false);
    edit(
        &mut presentation,
        "edit_slide_table",
        json!({ "table": id, "action": "fill_cells", "color": "" }),
    );
    let refused = |args: Value| refusal(&presentation, "edit_slide_table", args);
    assert!(
        refused(json!({ "table": id, "action": "set_column_widths", "widths_cm": [2] }))
            .contains("all 3")
    );
    assert!(
        refused(json!({ "table": id, "action": "set_column_widths", "widths_cm": [2, 0, 1] }))
            .contains("0.1")
    );
    assert!(refused(json!({ "table": id, "action": "fill_cells" })).contains("`color`"));
    assert!(refused(json!({ "table": id, "action": "set_style" })).contains("Nothing to change"));
}

/// Calls that work, one for each tool, to try odd arguments on. sh5 is a
/// table, sh6 a picture and sh7 a shape.
fn working_calls() -> BTreeMap<&'static str, Value> {
    BTreeMap::from([
        ("get_presentation", json!({})),
        ("read_slides", json!({})),
        ("find_in_slides", json!({ "query": "一" })),
        ("get_selected_slide", json!({})),
        ("add_slides", json!({ "slides": [{ "title": "x" }] })),
        ("edit_slides", json!({ "slides": ["s2"] })),
        (
            "set_slide_properties",
            json!({ "slides": ["s2"], "hidden": true }),
        ),
        ("set_slide_size", json!({})),
        ("set_slide_footers", json!({ "footer": "x" })),
        ("add_slide_shape", json!({ "slide": "s3" })),
        ("add_slide_table", json!({ "slide": "s3", "rows": [["a"]] })),
        (
            "add_slide_picture",
            json!({ "slide": "s3", "data": picture() }),
        ),
        (
            "arrange_shapes",
            json!({ "shapes": ["sh4", "sh5", "sh6", "sh7"] }),
        ),
        ("format_shapes", json!({ "shapes": ["sh7"] })),
        ("edit_shapes", json!({ "shapes": ["sh3", "sh5"] })),
        (
            "set_slide_text",
            json!({ "shape": "sh4", "paragraphs": ["x"] }),
        ),
        (
            "replace_in_slides",
            json!({ "find": "一", "replace": "x", "all": true }),
        ),
        (
            "format_slide_text",
            json!({ "shapes": ["sh4"], "bold": true }),
        ),
        (
            "format_slide_paragraphs",
            json!({ "shapes": ["sh5"], "level": 1 }),
        ),
        (
            "set_slide_table_cells",
            json!({ "table": "sh5", "rows": [["x"]] }),
        ),
        ("edit_slide_table", json!({ "table": "sh5" })),
        ("undo", json!({})),
        ("export_pdf", json!({ "path": "x.pdf" })),
    ])
}

/// Checks that a presentation comes back from a .knp file as it was, and
/// with its slides and shapes from a .pptx file.
fn assert_saves(presentation: &Presentation) {
    let saved = |format| {
        let bytes = export(format, presentation).unwrap();
        import(format, &bytes).unwrap().presentation
    };
    assert_eq!(
        saved(PresentationFormat::Native),
        presentation.without_unused()
    );
    let shapes = |presentation: &Presentation| -> Vec<(Frame, String)> {
        presentation
            .shapes()
            .map(|(_, shape)| (shape.frame, shape.plain_text()))
            .collect()
    };
    let opened = saved(PresentationFormat::Pptx);
    assert_eq!(opened.slides().len(), presentation.slides().len());
    assert_eq!(shapes(&opened), shapes(presentation));
}

#[test]
fn no_argument_breaks_a_tool() {
    let odd = [
        json!(null),
        json!(true),
        json!(0),
        json!(-1),
        json!(1),
        json!(3),
        json!(1e308),
        json!(-0.0),
        json!(0.1),
        json!(500),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(""),
        json!(" "),
        json!("s1"),
        json!("s+1"),
        json!("s99999999999999999999999"),
        json!("sh3"),
        json!("sh5"),
        json!("sh6"),
        json!("start"),
        json!("line"),
        json!("arc"),
        json!("\u{0}\u{7}\n"),
        json!("𝄞é"),
        json!([]),
        json!([[]]),
        json!([null]),
        json!([0, 0]),
        json!([0, 1]),
        json!([1, 0]),
        json!([1, 2, 3]),
        json!([[null, "a"], ["b"]]),
        json!(["s1", "s3", "s1"]),
        json!(["sh1", "sh2", "sh3", "sh4", "sh5", "sh6", "sh7"]),
        json!(["sh6"]),
        json!(["sh7"]),
        json!([{}]),
        json!([{ "text": "\n\n", "level": 8, "bullet": "" }]),
        json!([{ "layout": "two_content", "second_paragraphs": [] }]),
        json!({}),
        json!({ "adj": -2_147_483_648i64 }),
        json!({ "left": 99 }),
    ];
    let mut presentation = deck();
    for (tool, args) in [
        (
            "add_slide_table",
            json!({ "slide": "s3", "rows": [["一", "二", "三"], ["四", "五", "六"], ["七", "八", "九"]] }),
        ),
        (
            "add_slide_picture",
            json!({ "slide": "s3", "data": picture() }),
        ),
        ("add_slide_shape", json!({ "slide": "s3", "shape": "rect" })),
        (
            "edit_slide_table",
            json!({ "table": "sh5", "action": "merge_cells", "rows": [0, 1], "columns": [1, 2] }),
        ),
        (
            "set_slide_footers",
            json!({ "slide_number": true, "slides": ["s2"] }),
        ),
    ] {
        edit(&mut presentation, tool, args);
    }
    let calls = working_calls();
    let mut worked = 0;
    // Without those that open and save files, which nothing here does.
    let tools = tools_for::<Presentation>().filter(|tool| tool.reach() != Reach::Headless);
    for tool in tools {
        let call = &calls[tool.name()];
        let schema = tool.schema();
        let properties = schema["properties"].as_object().unwrap();
        let actions: Vec<Value> = properties
            .get("action")
            .and_then(|action| action["enum"].as_array())
            .cloned()
            .unwrap_or_else(|| vec![Value::Null]);
        for name in properties.keys() {
            // Saving every result would take long; one for each argument does.
            let mut last = None;
            for action in &actions {
                let words = properties[name]["enum"].as_array().cloned();
                for value in odd.iter().chain(words.iter().flatten()) {
                    let mut args = call.clone();
                    if !action.is_null() {
                        args["action"] = action.clone();
                    }
                    args[name.as_str()] = value.clone();
                    if let Ok(Prepared::Edit(edit)) =
                        prepare(tool.name(), &args, &open(&presentation))
                    {
                        let mut copy = presentation.clone();
                        let made = copy.edit(Origin::Mcp, |tx| edit.apply(tx));
                        assert!(made.is_ok(), "{} {args}: {made:?}", tool.name());
                        // What comes of it can be read and saved whatever
                        // it is.
                        read(&copy, "read_slides", json!({ "formatting": true }));
                        last = Some(copy);
                        worked += 1;
                    }
                }
            }
            if let Some(copy) = last {
                assert_saves(&copy);
            }
        }
    }
    assert!(worked > 100, "{worked}");
}
