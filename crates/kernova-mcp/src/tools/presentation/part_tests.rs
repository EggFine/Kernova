//! What the assistant may do when only a slide or some of its shapes were
//! brought along: every tool, tried on what is outside.

use super::part::PresentationPart;
use super::*;
use crate::tools::{Prepared, Reach, Scope, prepare_within, tools_for};
use std::collections::BTreeSet;

/// Three slides, s1 to s3, each with a title and its points: sh1 to sh6.
fn deck() -> Presentation {
    let mut deck = Presentation::new();
    let slide = |title: &str| {
        json!({
            "title": title,
            "paragraphs": [format!("{title}的内容")],
            "notes": format!("{title}的备注"),
        })
    };
    let args = json!({ "slides": [slide("开场"), slide("预算"), slide("机密")] });
    let whole = &mut PresentationPart::Whole;
    run(&mut deck, whole, "add_slides", args).unwrap();
    deck
}

fn slides(ids: &[u64]) -> PresentationPart {
    PresentationPart::Slides(ids.iter().map(|id| SlideId(*id)).collect())
}

fn shapes(slide: u64, ids: &[u64]) -> PresentationPart {
    let shapes: BTreeSet<ShapeId> = ids.iter().map(|id| ShapeId(*id)).collect();
    PresentationPart::Shapes(SlideId(slide), shapes)
}

/// Runs a tool as the window does for the part.
fn run(
    deck: &mut Presentation,
    part: &mut PresentationPart,
    tool: &str,
    args: Value,
) -> Result<Value, String> {
    let open = Open::new(deck, PresentationSelection::default());
    let prepared =
        prepare_within(part, tool, &args, &open).map_err(|error| error.message().to_owned())?;
    let edit = match prepared {
        Prepared::Read(answer) => return Ok(answer),
        Prepared::Edit(edit) => edit,
        _ => panic!("{tool}"),
    };
    let before = deck.clone();
    let answer = deck.make(edit).unwrap();
    part.grow(&before, deck);
    Ok(answer)
}

fn titles(deck: &Presentation) -> Vec<String> {
    let titles = deck.outline().into_iter();
    titles
        .map(|entry| entry.title.unwrap_or_default())
        .collect()
}

#[test]
fn nothing_outside_the_part_can_be_read() {
    let mut deck = deck();
    for (part, secrets) in [
        (slides(&[2]), &["开场", "机密"][..]),
        (shapes(2, &[3]), &["开场", "机密", "内容", "备注"]),
    ] {
        let reads = tools_for::<Presentation>()
            .filter(|tool| tool.reach() == Reach::OpenFile && tool.is_read())
            .map(Tool::name);
        for tool in reads {
            let args = match tool {
                "find_in_slides" => json!({ "query": "的" }),
                _ => json!({}),
            };
            let answer = match run(&mut deck, &mut part.clone(), tool, args) {
                Ok(answer) => answer.to_string(),
                Err(refusal) => refusal,
            };
            for secret in secrets {
                assert!(!answer.contains(secret), "{tool}: {answer}");
            }
        }
        for args in [json!({ "from": "s3" }), json!({ "shape": "sh5" })] {
            let read = run(&mut deck, &mut part.clone(), "read_slides", args);
            assert!(read.is_err(), "{read:?}");
        }
    }
}

#[test]
fn an_edit_that_reaches_past_the_part_is_not_made() {
    let whole = deck();
    let slides_only = [
        (
            "set_slide_text",
            json!({ "shape": "sh5", "paragraphs": ["改"] }),
        ),
        (
            "edit_slides",
            json!({ "action": "delete", "slides": ["s1"] }),
        ),
        ("edit_slides", json!({ "action": "move", "slides": ["s1"] })),
        ("set_slide_size", json!({ "size": "4:3" })),
        (
            "set_slide_properties",
            json!({ "slides": ["s3"], "hidden": true }),
        ),
        (
            "edit_shapes",
            json!({ "action": "copy", "shapes": ["sh3"], "to_slides": ["s1"] }),
        ),
        (
            "edit_shapes",
            json!({ "action": "copy", "shapes": ["sh5"], "to_slides": ["s2"] }),
        ),
    ];
    let shapes_only = [
        (
            "set_slide_text",
            json!({ "shape": "sh4", "paragraphs": ["改"] }),
        ),
        (
            "edit_shapes",
            json!({ "action": "delete", "shapes": ["sh4"] }),
        ),
        (
            "set_slide_properties",
            json!({ "slides": ["s2"], "notes": "改" }),
        ),
        (
            "edit_slides",
            json!({ "action": "delete", "slides": ["s2"] }),
        ),
        ("add_slides", json!({ "slides": [{ "title": "新" }] })),
    ];
    for (part, calls) in [
        (slides(&[2]), slides_only.iter().collect::<Vec<_>>()),
        (
            shapes(2, &[3]),
            slides_only.iter().chain(&shapes_only).collect(),
        ),
    ] {
        for (tool, args) in calls {
            let mut deck = whole.clone();
            let done = run(&mut deck, &mut part.clone(), tool, args.clone());
            assert!(done.is_err(), "{tool} {args}: {done:?}");
            assert_eq!(deck, whole, "{tool} {args}");
            // It is the part that stops it, and nothing else about it.
            let done = run(&mut deck, &mut PresentationPart::Whole, tool, args.clone());
            assert!(done.is_ok(), "{tool} {args}: {done:?}");
        }
    }
}

#[test]
fn a_slide_brought_along_can_be_worked_on_and_added_to() {
    let mut deck = deck();
    let mut part = slides(&[2]);
    let mut run = |tool, args| {
        run(&mut deck, &mut part, tool, args).unwrap_or_else(|error| panic!("{tool}: {error}"))
    };
    // After the slide, not after as many slides as the part has.
    let new = json!({ "slides": [{ "title": "明细" }], "after": "s2" });
    run("add_slides", new);
    run(
        "set_slide_properties",
        json!({ "slides": ["s4"], "notes": "新的一页" }),
    );
    // Every one there is, in the part.
    run(
        "replace_in_slides",
        json!({ "find": "的", "replace": "之", "all": true }),
    );
    assert_eq!(titles(&deck), ["开场", "预算", "明细", "机密"]);
    let text = deck.plain_text();
    assert!(text.contains("预算之内容"), "{text}");
    assert!(
        text.contains("开场的内容") && text.contains("机密的内容"),
        "{text}"
    );
}

#[test]
fn shapes_brought_along_can_be_worked_on_and_added_to() {
    let mut deck = deck();
    let mut part = shapes(2, &[3]);
    let mut run = |tool, args| {
        run(&mut deck, &mut part, tool, args).unwrap_or_else(|error| panic!("{tool}: {error}"))
    };
    run(
        "set_slide_text",
        json!({ "shape": "sh3", "paragraphs": ["明年预算"] }),
    );
    run(
        "add_slide_shape",
        json!({ "slide": "s2", "shape": "rect", "paragraphs": ["合计"] }),
    );
    run(
        "set_slide_text",
        json!({ "shape": "sh7", "paragraphs": ["总计"] }),
    );
    assert_eq!(titles(&deck), ["开场", "明年预算", "机密"]);
    assert_eq!(deck.slides()[1].shapes.len(), 3);
}

#[test]
fn the_answer_to_an_edit_tells_of_the_part_only() {
    let mut deck = deck();
    let args = json!({ "action": "duplicate", "slides": ["s2"] });
    let answer = run(&mut deck, &mut slides(&[2]), "edit_slides", args).unwrap();
    let listed = answer["slides"].as_array().unwrap();
    assert_eq!(listed.len(), 2, "{answer}");
    assert!(listed.iter().all(|slide| slide["title"] == "预算"));
    assert_eq!(titles(&deck), ["开场", "预算", "预算", "机密"]);
}
