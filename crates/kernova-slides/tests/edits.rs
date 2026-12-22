//! Edits through `Presentation::edit`, their undo and redo, and the ids
//! they keep.

use kernova_slides::{
    Alignment, Bullet, Color, Crop, EditError, Frame, History, Layout, Origin, Outline,
    PlaceholderKind, Presentation, RunFormat, ShapeId, ShapeKind, Slide, SlideId, SlideSize, Step,
    TextParagraph, TextRun, ZOrder,
};

/// The header of a PNG of `width` by `height` pixels, which is all the
/// model reads.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

fn edit<T>(
    pres: &mut Presentation,
    history: &mut History,
    f: impl FnOnce(&mut kernova_slides::Tx<'_>) -> Result<T, EditError>,
) -> T {
    let (value, tx) = pres.edit(Origin::User, f).unwrap();
    history.record(tx);
    value
}

fn shape_ids(pres: &Presentation) -> Vec<ShapeId> {
    pres.shapes().map(|(_, shape)| shape.id).collect()
}

#[test]
fn new_slides_get_their_layouts_placeholders() {
    let mut pres = Presentation::new();
    assert!(pres.slides().is_empty());
    let ids = pres
        .edit(Origin::User, |tx| {
            Layout::ALL
                .iter()
                .enumerate()
                .map(|(index, layout)| tx.add_slide(index, *layout))
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap()
        .0;
    assert_eq!(ids, (1..=6).map(SlideId).collect::<Vec<_>>());
    let kinds: Vec<Vec<PlaceholderKind>> = pres
        .slides()
        .iter()
        .map(|slide| {
            slide
                .shapes
                .iter()
                .map(|shape| shape.placeholder.unwrap().kind)
                .collect()
        })
        .collect();
    use PlaceholderKind::*;
    assert_eq!(
        kinds,
        vec![
            vec![CenterTitle, Subtitle],
            vec![Title, Object],
            vec![Title, Body],
            vec![Title, Object, Object],
            vec![Title],
            vec![],
        ]
    );
    let two = &pres.slides()[3];
    assert_eq!(two.shapes[1].placeholder.unwrap().index, 1);
    assert_eq!(two.shapes[2].placeholder.unwrap().index, 2);
    assert_eq!(two.shapes[0].name, "Title 2");
    assert_eq!(two.shapes[2].name, "Content Placeholder 4");
    // PowerPoint's frames for its default 16:9 slide.
    assert_eq!(
        pres.slides()[1].shapes[0].frame,
        Frame::new(838_200, 365_125, 10_515_600, 1_325_563)
    );
    // Shape ids run through the whole presentation.
    assert_eq!(shape_ids(&pres), (1..=10).map(ShapeId).collect::<Vec<_>>());
}

#[test]
fn placeholders_scale_to_the_slide_size() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        tx.set_slide_size(SlideSize::STANDARD)?;
        tx.add_slide(0, Layout::TitleAndContent)
    })
    .unwrap();
    let title = &pres.slides()[0].shapes[0];
    // 838 200 × 9 144 000 / 12 192 000
    assert_eq!(title.frame.x, 628_650);
    assert_eq!(title.frame.width, 7_886_700);
    assert_eq!(title.frame.height, 1_325_563);
}

type Edit = Box<dyn Fn(&mut kernova_slides::Tx<'_>) -> Result<(), EditError>>;

/// A run of edits of every kind, each recorded, then undone one by one
/// back to the start and redone to the end, checking every state.
#[test]
fn undo_and_redo_restore_every_state() {
    // The ids the first edit gives: the title slide's title is sh1, the
    // second slide is s2 and its body sh4.
    let (title, body, second) = (ShapeId(1), ShapeId(4), SlideId(2));
    let edits: Vec<Edit> = vec![
        Box::new(|tx| {
            tx.add_slide(0, Layout::Title)?;
            tx.add_slide(1, Layout::TitleAndContent)?;
            Ok(())
        }),
        Box::new(move |tx| tx.set_text(title, "年度汇报\n2026")),
        Box::new(move |tx| {
            tx.format_text(title, |format| {
                format.bold = Some(true);
                format.color = Some(Color::rgb(0xC0, 0, 0));
            })
        }),
        Box::new(move |tx| {
            tx.set_paragraphs(
                body,
                vec![
                    TextParagraph::plain("one"),
                    TextParagraph {
                        level: 1,
                        bullet: Some(Bullet::numbered()),
                        ..TextParagraph::plain("two")
                    },
                ],
            )
        }),
        Box::new(move |tx| {
            tx.set_notes(second, "Say hello.\nThen go on.")?;
            tx.set_background(
                second,
                Some(kernova_slides::Background::Solid(Color::rgb(
                    0x20, 0x20, 0x20,
                ))),
            )?;
            tx.set_hidden(second, true)
        }),
        Box::new(move |tx| {
            let shape = tx.add_geometry(second, "ellipse", Frame::new(0, 0, 914_400, 914_400))?;
            tx.set_outline(shape, Some(Outline::new(Color::BLACK, 25_400)))?;
            tx.set_fill(shape, None)?;
            tx.reorder_shape(shape, ZOrder::Back)
        }),
        Box::new(move |tx| {
            let picture = tx.insert_picture(second, png(800, 600), None)?;
            tx.set_crop(
                picture,
                Crop {
                    left: 0.1,
                    ..Crop::default()
                },
            )
        }),
        Box::new(move |tx| {
            let table = tx.add_table(second, 2, 2, Frame::new(0, 0, 2_000_000, 600_000))?;
            tx.set_cell_text(table, 1, 1, "cell")
        }),
        Box::new(move |tx| {
            tx.duplicate_slide(second)?;
            tx.move_slide(second, 0)
        }),
        Box::new(|tx| {
            let first = tx.presentation().slides()[2].id;
            tx.delete_slide(first)
        }),
    ];

    let mut pres = Presentation::new();
    let mut history = History::default();
    let mut states = vec![pres.clone()];
    for f in &edits {
        edit(&mut pres, &mut history, |tx| f(tx));
        states.push(pres.clone());
    }
    assert_eq!(pres.slides().len(), 2);
    assert_eq!(pres.slides()[0].id, second);
    for expected in states.iter().rev().skip(1) {
        history.undo(&mut pres).unwrap().unwrap();
        assert_eq!(&pres, expected);
    }
    assert!(!history.can_undo());
    assert_eq!(pres, Presentation::new());
    for expected in states.iter().skip(1) {
        history.redo(&mut pres).unwrap().unwrap();
        assert_eq!(&pres, expected);
    }
    assert!(!history.can_redo());
}

#[test]
fn a_failed_edit_changes_nothing() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| tx.add_slide(0, Layout::TitleAndContent))
        .unwrap();
    let before = pres.clone();
    let title = pres.slides()[0].shapes[0].id;
    let result = pres.edit(Origin::Ai, |tx| {
        tx.set_text(title, "changed")?;
        tx.add_slide(1, Layout::Blank)?;
        tx.insert_picture(SlideId(1), png(10, 10), None)?;
        tx.set_frame(
            title,
            Frame {
                rotation: f64::NAN,
                ..Frame::default()
            },
        )
    });
    assert_eq!(result.unwrap_err(), EditError::InvalidFrame);
    assert_eq!(pres, before);
    assert!(pres.images().is_empty());

    // Each kind of refusal leaves the presentation alone.
    let refusals: Vec<Edit> = vec![
        Box::new(|tx| tx.add_slide(5, Layout::Blank).map(drop)),
        Box::new(|tx| tx.delete_slide(SlideId(99))),
        Box::new(|tx| tx.move_slide(SlideId(1), 1)),
        Box::new(|tx| tx.set_text(ShapeId(99), "x")),
        Box::new(|tx| {
            tx.add_geometry(SlideId(1), "nonsense", Frame::default())
                .map(drop)
        }),
        Box::new(|tx| {
            tx.insert_picture(SlideId(1), b"not a picture".to_vec(), None)
                .map(drop)
        }),
        Box::new(|tx| {
            tx.set_slide_size(SlideSize {
                width: 1,
                height: 1,
            })
        }),
        Box::new(move |tx| {
            tx.set_text(title, "x")?;
            tx.format_text(title, |format| format.size = Some(0.0))
        }),
        Box::new(move |tx| tx.update_shape(title, |shape| shape.id = ShapeId(1234))),
        Box::new(move |tx| {
            tx.update_shape(title, |shape| {
                shape.kind = ShapeKind::Picture(kernova_slides::Picture {
                    image: kernova_slides::ImageId(7),
                    crop: Crop::default(),
                })
            })
        }),
        Box::new(move |tx| tx.set_cell_text(title, 0, 0, "x")),
        Box::new(move |tx| {
            tx.set_paragraphs(
                title,
                vec![TextParagraph {
                    level: 9,
                    ..TextParagraph::default()
                }],
            )
        }),
        Box::new(|tx| tx.add_table(SlideId(1), 0, 3, Frame::default()).map(drop)),
    ];
    for (number, refusal) in refusals.iter().enumerate() {
        let result = pres.edit(Origin::User, |tx| refusal(tx));
        assert!(result.is_err(), "refusal {number} succeeded");
        assert_eq!(pres, before);
    }
}

#[test]
fn ids_are_stable_and_never_reused() {
    let mut pres = Presentation::new();
    let mut history = History::default();
    let (a, b, c) = edit(&mut pres, &mut history, |tx| {
        Ok((
            tx.add_slide(0, Layout::Title)?,
            tx.add_slide(1, Layout::TitleOnly)?,
            tx.add_slide(2, Layout::Blank)?,
        ))
    });
    let title_of_b = pres.slide(b).unwrap().shapes[0].id;
    edit(&mut pres, &mut history, |tx| tx.move_slide(c, 0));
    let order: Vec<SlideId> = pres.slides().iter().map(|s| s.id).collect();
    assert_eq!(order, [c, a, b]);
    assert_eq!(pres.slide(b).unwrap().shapes[0].id, title_of_b);
    assert_eq!(pres.slide_of(title_of_b).unwrap().id, b);

    let copy = edit(&mut pres, &mut history, |tx| tx.duplicate_slide(b));
    assert_eq!(pres.slide_index(copy), Some(3));
    let copied = pres.slide(copy).unwrap();
    assert_ne!(copied.shapes[0].id, title_of_b);
    let ids = shape_ids(&pres);
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());

    // An undone slide's id is not given again.
    edit(&mut pres, &mut history, |tx| tx.delete_slide(copy));
    history.undo(&mut pres).unwrap();
    history.undo(&mut pres).unwrap();
    let next = edit(&mut pres, &mut history, |tx| tx.add_slide(0, Layout::Blank));
    assert!(next.0 > copy.0);
    assert!(pres.slide(copy).is_none());
}

#[test]
fn pictures_are_sized_from_their_pixels() {
    let mut pres = Presentation::new();
    let slide = pres
        .edit(Origin::User, |tx| tx.add_slide(0, Layout::Blank))
        .unwrap()
        .0;
    let (small, big) = pres
        .edit(Origin::User, |tx| {
            Ok((
                tx.insert_picture(slide, png(96, 48), None)?,
                tx.insert_picture(slide, png(4000, 1000), None)?,
            ))
        })
        .unwrap()
        .0;
    let small = pres.shape(small).unwrap();
    // 96 pixels at 96 to the inch is an inch.
    assert_eq!((small.frame.width, small.frame.height), (914_400, 457_200));
    assert_eq!(small.frame.x, (12_192_000 - 914_400) / 2);
    let big = pres.shape(big).unwrap();
    assert_eq!((big.frame.width, big.frame.height), (12_192_000, 3_048_000));
    assert_eq!(big.frame.x, 0);
    assert_eq!(pres.images().len(), 2);
    assert_eq!(pres.referenced_images().len(), 2);
    assert_eq!(small.name, "Picture 2");

    // Removing a picture leaves its data until the file is written.
    let id = small.id;
    pres.edit(Origin::User, |tx| tx.remove_shape(id)).unwrap();
    assert_eq!(pres.images().len(), 2);
    assert_eq!(pres.without_unused().images().len(), 1);
}

#[test]
fn set_text_keeps_the_look() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| tx.add_slide(0, Layout::TitleOnly))
        .unwrap();
    let title = pres.slides()[0].shapes[0].id;
    pres.edit(Origin::User, |tx| {
        tx.set_paragraphs(
            title,
            vec![TextParagraph {
                alignment: Some(Alignment::Center),
                runs: vec![TextRun::with_format(
                    "old",
                    RunFormat {
                        size: Some(54.0),
                        font_east_asian: Some("黑体".into()),
                        ..RunFormat::default()
                    },
                )],
                ..TextParagraph::default()
            }],
        )
    })
    .unwrap();
    pres.edit(Origin::User, |tx| tx.set_text(title, "新的\r\n标题"))
        .unwrap();
    let text = pres.shape(title).unwrap().text().unwrap();
    assert_eq!(text.paragraphs.len(), 2);
    for paragraph in &text.paragraphs {
        assert_eq!(paragraph.alignment, Some(Alignment::Center));
        assert_eq!(paragraph.runs[0].format.size, Some(54.0));
        assert_eq!(
            paragraph.runs[0].format.font_east_asian.as_deref(),
            Some("黑体")
        );
    }
    assert_eq!(text.plain_text(), "新的\n标题");

    // Setting text that is already there records nothing.
    let (_, tx) = pres
        .edit(Origin::User, |tx| tx.set_text(title, "新的\n标题"))
        .unwrap();
    assert!(tx.is_empty());
    // Nor does an empty list of paragraphs stay empty.
    pres.edit(Origin::User, |tx| tx.set_paragraphs(title, Vec::new()))
        .unwrap();
    assert_eq!(
        pres.shape(title).unwrap().text().unwrap().paragraphs.len(),
        1
    );
}

#[test]
fn z_order_moves() {
    let mut pres = Presentation::new();
    let slide = pres
        .edit(Origin::User, |tx| tx.add_slide(0, Layout::Blank))
        .unwrap()
        .0;
    let ids = pres
        .edit(Origin::User, |tx| {
            (0..3)
                .map(|_| tx.add_geometry(slide, "rect", Frame::new(0, 0, 10, 10)))
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap()
        .0;
    let order = |pres: &Presentation| -> Vec<ShapeId> {
        pres.slide(slide)
            .unwrap()
            .shapes
            .iter()
            .map(|s| s.id)
            .collect()
    };
    let (a, b, c) = (ids[0], ids[1], ids[2]);
    pres.edit(Origin::User, |tx| tx.reorder_shape(a, ZOrder::Front))
        .unwrap();
    assert_eq!(order(&pres), [b, c, a]);
    pres.edit(Origin::User, |tx| tx.reorder_shape(a, ZOrder::Backward))
        .unwrap();
    assert_eq!(order(&pres), [b, a, c]);
    pres.edit(Origin::User, |tx| tx.reorder_shape(c, ZOrder::Back))
        .unwrap();
    assert_eq!(order(&pres), [c, b, a]);
    let (_, tx) = pres
        .edit(Origin::User, |tx| tx.reorder_shape(a, ZOrder::Forward))
        .unwrap();
    assert!(tx.is_empty());
}

#[test]
fn outline_and_text() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        let first = tx.add_slide(0, Layout::Title)?;
        let second = tx.add_slide(1, Layout::TitleAndContent)?;
        tx.add_slide(2, Layout::Blank)?;
        let shapes = &tx.presentation().slide(first).unwrap().shapes;
        let (title, subtitle) = (shapes[0].id, shapes[1].id);
        let shapes = &tx.presentation().slide(second).unwrap().shapes;
        let (title2, body) = (shapes[0].id, shapes[1].id);
        tx.set_text(subtitle, "副标题")?;
        tx.set_text(title, "  Kernova  ")?;
        tx.set_text(title2, "议程")?;
        tx.set_text(body, "一\n二")?;
        tx.set_notes(second, "notes are not slide text")
    })
    .unwrap();
    let outline = pres.outline();
    let titles: Vec<Option<&str>> = outline.iter().map(|e| e.title.as_deref()).collect();
    assert_eq!(titles, [Some("Kernova"), Some("议程"), None]);
    assert_eq!(outline[2].index, 2);
    assert_eq!(pres.slides()[0].plain_text(), "  Kernova  \n\n副标题");
    assert_eq!(pres.slides()[1].plain_text(), "议程\n\n一\n二");
    assert_eq!(
        pres.plain_text(),
        "  Kernova  \n\n副标题\n\u{c}\n议程\n\n一\n二\n\u{c}\n"
    );
}

#[test]
fn history_merges_and_refuses_mismatches() {
    let mut pres = Presentation::new();
    let mut history = History::default();
    let slide = edit(&mut pres, &mut history, |tx| tx.add_slide(0, Layout::Blank));
    let shape = edit(&mut pres, &mut history, |tx| {
        tx.add_text_box(slide, Frame::new(0, 0, 100, 100), "")
    });
    // Typing starts a burst of its own.
    history.clear();
    let before_typing = pres.clone();
    for text in ["a", "ab", "abc"] {
        let (_, tx) = pres
            .edit(Origin::User, |tx| tx.set_text(shape, text))
            .unwrap();
        history.record_merged(tx);
    }
    history.undo(&mut pres).unwrap();
    assert_eq!(pres, before_typing);
    history.redo(&mut pres).unwrap();
    assert_eq!(pres.shape(shape).unwrap().plain_text(), "abc");

    // A change behind the history's back makes its undo fail, and the
    // failed undo stays to be tried again.
    pres.edit(Origin::Mcp, |tx| tx.set_text(shape, "zzz"))
        .unwrap();
    assert_eq!(history.undo(&mut pres), Err(EditError::Mismatch));
    assert!(history.can_undo());
    assert_eq!(history.undo_origin(), Some(Origin::User));
    assert_eq!(pres.shape(shape).unwrap().plain_text(), "zzz");
}

#[test]
fn steps_invert_exactly() {
    let mut pres = Presentation::new();
    let (_, tx) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::TwoContent)?;
            tx.set_notes(slide, "n")?;
            tx.insert_picture(slide, png(2, 2), None)?;
            tx.set_meta(kernova_slides::Metadata {
                title: Some("t".into()),
                ..Default::default()
            })
        })
        .unwrap();
    for step in &tx.steps {
        assert_eq!(&step.inverted().inverted(), step);
    }
    assert!(matches!(tx.steps[0], Step::ReplaceSlides { .. }));
    assert_eq!(tx.written_slides(), [SlideId(1)]);
    let inverse = tx.inverted();
    pres.apply(&inverse).unwrap();
    assert_eq!(pres, Presentation::new());
    // Applying the inverse again does not match.
    assert_eq!(pres.apply(&inverse), Err(EditError::Mismatch));
    assert_eq!(pres, Presentation::new());
}

#[test]
fn serde_round_trip_and_checks() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        let slide = tx.add_slide(0, Layout::Title)?;
        tx.insert_picture(slide, png(3, 2), None)?;
        tx.add_table(slide, 2, 3, Frame::new(0, 0, 3_000_000, 800_000))?;
        tx.set_notes(slide, "备注")
    })
    .unwrap();
    let json = serde_json::to_string(&pres).unwrap();
    let back: Presentation = serde_json::from_str(&json).unwrap();
    // Picture bytes are kept beside the JSON, not in it.
    assert_eq!(back.slides(), pres.slides());
    assert_eq!(back.slide_size(), pres.slide_size());
    // New ids continue after the ones read.
    let mut back = back;
    let id = back
        .edit(Origin::User, |tx| tx.add_slide(1, Layout::Blank))
        .unwrap()
        .0;
    assert_eq!(id, SlideId(2));

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let slide = value["slides"][0].clone();
    value["slides"].as_array_mut().unwrap().push(slide);
    assert!(serde_json::from_value::<Presentation>(value).is_err());

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["images"] = serde_json::json!({});
    assert!(serde_json::from_value::<Presentation>(value).is_err());

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["slideSize"]["width"] = 5.into();
    assert!(serde_json::from_value::<Presentation>(value).is_err());

    let empty: Presentation = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Presentation::new());
}

#[test]
fn builder_numbers_and_repairs() {
    let mut builder = Presentation::builder();
    let image = builder.add_image(kernova_slides::ImageData::from_bytes(png(2, 2)).unwrap());
    let mut slide = Slide::new(SlideId(40), Layout::Blank);
    let picture = |image| {
        kernova_slides::Shape::new(
            ShapeId(7),
            "p",
            Frame::new(0, 0, 10, 10),
            ShapeKind::Picture(kernova_slides::Picture {
                image,
                crop: Crop::default(),
            }),
        )
    };
    slide.shapes.push(picture(image));
    slide.shapes.push(picture(kernova_slides::ImageId(99)));
    let mut wild = picture(image);
    wild.frame.width = i64::MAX;
    wild.frame.rotation = -30.0;
    slide.shapes.push(wild);
    builder.push(slide.clone()).push(slide);
    let pres = builder.build();
    assert_eq!(
        pres.slides().iter().map(|s| s.id).collect::<Vec<_>>(),
        [SlideId(1), SlideId(2)]
    );
    assert_eq!(shape_ids(&pres), (1..=4).map(ShapeId).collect::<Vec<_>>());
    let wild = &pres.slides()[0].shapes[1];
    assert_eq!(wild.frame.width, kernova_slides::MAX_COORDINATE);
    assert_eq!(wild.frame.rotation, 330.0);
}

#[test]
fn tables_and_adjustments_are_checked() {
    let mut pres = Presentation::new();
    let slide = pres
        .edit(Origin::User, |tx| tx.add_slide(0, Layout::Blank))
        .unwrap()
        .0;
    let (table, shape) = pres
        .edit(Origin::User, |tx| {
            Ok((
                tx.add_table(slide, 2, 2, Frame::new(0, 0, 100, 100))?,
                tx.add_geometry(slide, "roundRect", Frame::new(0, 0, 100, 100))?,
            ))
        })
        .unwrap()
        .0;
    let before = pres.clone();
    // PowerPoint neither turns nor mirrors tables.
    let turned = pres.edit(Origin::User, |tx| {
        tx.update_shape(table, |shape| shape.frame.rotation = 90.0)
    });
    assert!(turned.is_err());
    assert_eq!(
        pres.edit(Origin::User, |tx| tx.set_cell_text(table, 2, 0, "x")),
        Err(EditError::CellOutOfRange {
            shape: table,
            row: 2,
            column: 0
        })
    );
    let bad_name = pres.edit(Origin::User, |tx| {
        tx.update_shape(shape, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.adjustments.push(kernova_slides::Adjustment {
                    name: "not a name".into(),
                    value: 1,
                });
            }
        })
    });
    assert!(bad_name.is_err());
    assert_eq!(pres, before);
    pres.edit(Origin::User, |tx| {
        tx.update_shape(shape, |shape| {
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                geometry.adjustments.push(kernova_slides::Adjustment {
                    name: "adj".into(),
                    value: 50_000,
                });
            }
        })
    })
    .unwrap();
    assert_eq!(pres.shape(table).unwrap().plain_text(), "\t\n\t");
}

#[test]
fn a_new_layout_moves_placeholders_and_keeps_what_they_hold() {
    let mut pres = Presentation::new();
    let mut history = History::default();
    let slide = edit(&mut pres, &mut history, |tx| tx.add_slide(0, Layout::Title));
    let shapes: Vec<ShapeId> = pres.slides()[0].shapes.iter().map(|s| s.id).collect();
    edit(&mut pres, &mut history, |tx| {
        tx.set_text(shapes[0], "年度规划")?;
        tx.set_text(shapes[1], "产品组")?;
        tx.add_text_box(slide, Frame::new(0, 0, 914_400, 457_200), "备注")
    });
    let before = pres.clone();

    // Title Slide to Title and Content: the centred title becomes the
    // title, the subtitle the content, each at the new layout's place.
    edit(&mut pres, &mut history, |tx| {
        tx.apply_layout(slide, Layout::TitleAndContent)
    });
    let after = &pres.slides()[0];
    assert_eq!(after.layout, Layout::TitleAndContent);
    let templates = Layout::TitleAndContent.placeholders(pres.slide_size());
    let title = after.shape(shapes[0]).unwrap();
    assert_eq!(title.placeholder.unwrap().kind, PlaceholderKind::Title);
    assert_eq!(title.frame, templates[0].frame);
    assert_eq!(after.title().as_deref(), Some("年度规划"));
    let content = after.shape(shapes[1]).unwrap();
    assert_eq!(content.placeholder.unwrap().kind, PlaceholderKind::Object);
    assert_eq!(content.frame, templates[1].frame);
    assert!(after.plain_text().contains("产品组"));
    assert_eq!(after.shapes.len(), 3, "the text box stays");

    // Two Content adds the second column, empty.
    edit(&mut pres, &mut history, |tx| {
        tx.apply_layout(slide, Layout::TwoContent)
    });
    let two = &pres.slides()[0];
    assert_eq!(two.shapes.len(), 4);
    let added = two.shapes.last().unwrap();
    assert_eq!(added.placeholder.unwrap().index, 2);
    let added = added.id;

    // Title Only: the empty column goes, the content that holds text stays.
    edit(&mut pres, &mut history, |tx| {
        tx.apply_layout(slide, Layout::TitleOnly)
    });
    let only = &pres.slides()[0];
    assert_eq!(only.shapes.len(), 3);
    assert!(only.shape(shapes[1]).is_some());
    assert!(only.shape(added).is_none());

    // Its own layout again puts a moved title back: PowerPoint's 重设.
    edit(&mut pres, &mut history, |tx| {
        tx.set_frame(shapes[0], Frame::new(12_700, 12_700, 914_400, 914_400))
    });
    edit(&mut pres, &mut history, |tx| {
        tx.apply_layout(slide, Layout::TitleOnly)
    });
    let reset = &pres.slides()[0];
    assert_eq!(
        reset.shape(shapes[0]).unwrap().frame,
        Layout::TitleOnly.placeholders(pres.slide_size())[0].frame
    );

    // Each is one step back.
    for _ in 0..5 {
        history.undo(&mut pres).unwrap();
    }
    assert_eq!(pres, before);
}
