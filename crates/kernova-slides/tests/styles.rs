//! Fills, lines and effects of shapes: what they may be, what a file keeps
//! of them, and what they share with files from before.

use kernova_slides::{
    Advance, Color, Compound, EditError, Effect, Effects, Fill, Form, Frame, Geometry, Glow,
    Gradient, ImageData, ImageId, Layout, LineEndKind, Origin, Outline, Pattern, PatternFill,
    Picture, PictureColors, PictureFill, PictureLook, Presentation, Recolor, Reflection, Shadow,
    Shape, ShapeId, ShapeKind, Theme, ThemeSlot, Transition, Tx, picture_fill,
};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

/// A presentation with one shape on its slide.
fn with_shape() -> (Presentation, ShapeId) {
    let mut pres = Presentation::new();
    let (shape, _) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            tx.add_geometry(slide, "rect", Frame::new(0, 0, 900_000, 600_000))
        })
        .unwrap();
    (pres, shape)
}

fn geometry(pres: &Presentation, shape: ShapeId) -> &Geometry {
    match &pres.shape(shape).unwrap().kind {
        ShapeKind::Geometry(geometry) => geometry,
        _ => panic!("not a geometry"),
    }
}

fn reopened(pres: &Presentation) -> Presentation {
    serde_json::from_str(&serde_json::to_string(pres).unwrap()).unwrap()
}

#[test]
fn a_shape_takes_every_kind_of_fill_line_and_effect() {
    let (mut pres, shape) = with_shape();
    let before = pres.clone();
    let accent = Color::theme(ThemeSlot::Accent2);
    let pattern = PatternFill {
        pattern: Pattern::DiagonalCross,
        ink: accent,
        paper: Color::WHITE,
    };
    let effects = Effects {
        shadow: Some(Shadow::default()),
        glow: Some(Glow {
            color: accent,
            radius: 63_500,
        }),
        reflection: Some(Reflection::default()),
        ..Effects::default()
    };
    let line = Outline {
        compound: Compound::ThickThin,
        tail: LineEndKind::Stealth.into(),
        ..Outline::new(Gradient::linear(accent, Color::BLACK, 0.0), 38_100)
    };
    let (image, all) = pres
        .edit(Origin::User, |tx| {
            let image = tx.add_image(ImageData::from_bytes(png(4, 3)).unwrap())?;
            tx.set_fill(shape, picture_fill(image))?;
            tx.set_outline(shape, Some(line.clone()))?;
            tx.set_effects(shape, effects.clone())?;
            Ok(image)
        })
        .unwrap();
    let look = geometry(&pres, shape);
    assert_eq!(look.fill, Fill::from(picture_fill(image)));
    assert_eq!((&look.outline, &look.effects), (&Some(line), &effects));
    // The picture is one the file must hold.
    assert!(pres.referenced_images().contains(&image));
    assert_eq!(pres.format_version(), 2);
    assert_eq!(reopened(&pres).slides(), pres.slides());

    pres.edit(Origin::User, |tx| tx.set_fill(shape, pattern))
        .unwrap();
    assert_eq!(geometry(&pres, shape).fill, Fill::Pattern(pattern));
    assert!(pres.referenced_images().is_empty());
    assert_eq!(reopened(&pres).slides(), pres.slides());

    // One step brings back what was there.
    pres.edit(Origin::User, |tx| tx.set_fill(shape, picture_fill(image)))
        .unwrap();
    pres.apply(&all.inverted()).unwrap();
    assert_eq!(pres.slides(), before.slides());
}

#[test]
fn what_cannot_be_drawn_is_refused() {
    let (mut pres, shape) = with_shape();
    let mut refused = |f: &dyn Fn(&mut Tx) -> Result<(), EditError>| {
        let before = pres.clone();
        assert!(pres.edit(Origin::User, |tx| f(tx)).is_err());
        assert_eq!(pres, before);
    };
    refused(&|tx| tx.set_fill(shape, picture_fill(ImageId(99))));
    refused(&|tx| {
        let mut lone = Gradient::linear(Color::BLACK, Color::WHITE, 0.0);
        lone.stops.pop();
        tx.set_fill(shape, lone)
    });
    refused(&|tx| {
        let faint = PictureFill {
            alpha: f32::NAN,
            ..picture_fill(ImageId(1))
        };
        tx.set_outline(shape, Some(Outline::new(faint, 12_700)))
    });
    refused(&|tx| {
        let shadow = Shadow {
            blur: -1,
            ..Shadow::default()
        };
        let effects = Effects {
            shadow: Some(shadow),
            ..Effects::default()
        };
        tx.set_effects(shape, effects)
    });
}

/// A presentation with one picture on its slide.
fn with_picture() -> (Presentation, ShapeId) {
    let mut pres = Presentation::new();
    let (picture, _) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            tx.insert_picture(slide, png(300, 200), None)
        })
        .unwrap();
    (pres, picture)
}

fn picture(pres: &Presentation, shape: ShapeId) -> &Picture {
    match &pres.shape(shape).unwrap().kind {
        ShapeKind::Picture(picture) => picture,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_picture_is_dressed_as_a_shape_is_and_has_colours_besides() {
    let (mut pres, id) = with_picture();
    let bare = pres.clone();
    assert_eq!(pres.format_version(), 1);
    let accent = Color::theme(ThemeSlot::Accent2);
    let shadow = Effects {
        shadow: Some(Shadow::default()),
        ..Effects::default()
    };
    let look = PictureLook {
        form: Form::preset("roundRect"),
        fill: accent.into(),
        outline: Some(Outline::new(accent, 57_150)),
        effects: shadow,
        colors: PictureColors {
            brightness: 0.2,
            contrast: -0.4,
            recolor: Some(Recolor::Duotone {
                dark: Color::BLACK,
                light: accent,
            }),
        },
        alpha: 0.75,
    };
    let (_, step) = pres
        .edit(Origin::User, |tx| {
            tx.set_fill(id, look.fill.clone())?;
            tx.set_outline(id, look.outline.clone())?;
            tx.set_effects(id, look.effects.clone())?;
            tx.update_picture(id, |picture| {
                picture.look.form = look.form.clone();
                picture.look.colors = look.colors;
                picture.look.alpha = look.alpha;
            })
        })
        .unwrap();
    assert_eq!(picture(&pres, id).look, look);
    assert_eq!(pres.format_version(), 2);
    assert_eq!(reopened(&pres).slides(), pres.slides());
    pres.apply(&step.inverted()).unwrap();
    assert_eq!(pres, bare);

    // Only the picture's own steps make it a new kind of file.
    let mut any = |change: fn(&mut PictureLook)| {
        pres.edit(Origin::User, |tx| {
            tx.update_picture(id, |picture| {
                picture.look = PictureLook::default();
                change(&mut picture.look);
            })
        })
        .unwrap();
        pres.format_version()
    };
    assert_eq!(any(|_| {}), 1);
    assert_eq!(any(|look| look.alpha = 0.5), 2);
    assert_eq!(any(|look| look.colors.brightness = 0.1), 2);
    assert_eq!(any(|look| look.form = Form::preset("ellipse")), 2);
}

#[test]
fn a_picture_that_cannot_be_drawn_is_refused() {
    let (mut pres, id) = with_picture();
    let (shape, _) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.presentation().slides()[0].id;
            tx.add_geometry(slide, "rect", Frame::new(0, 0, 900_000, 600_000))
        })
        .unwrap();
    let mut refused = |f: &dyn Fn(&mut Tx) -> Result<(), EditError>| {
        let before = pres.clone();
        assert!(pres.edit(Origin::User, |tx| f(tx)).is_err());
        assert_eq!(pres, before);
    };
    refused(&|tx| tx.set_fill(id, picture_fill(ImageId(99))));
    refused(&|tx| tx.update_picture(id, |picture| picture.look.alpha = 1.5));
    refused(&|tx| tx.update_picture(id, |picture| picture.look.colors.contrast = f32::NAN));
    refused(&|tx| tx.update_picture(id, |picture| picture.image = ImageId(99)));
    refused(&|tx| tx.update_picture(shape, |_| {}));
}

/// A shape as Kernova 0.2 saved it opens as it was, and is saved the same.
#[test]
fn shapes_from_before_read_and_write_as_they_did() {
    let old = concat!(
        r##"{"id":4,"name":"Shape 4","frame":{"x":1,"y":2,"width":3,"height":4},"##,
        r##""type":"geometry","preset":"rightArrow","fill":"#4472C4","##,
        r##""outline":{"color":"#2F528F","width":12700,"dash":"systemDot","##,
        r##""head":"oval","tail":"triangle"},"text":{"paragraphs":[]}}"##,
    );
    let shape: Shape = serde_json::from_str(old).unwrap();
    let ShapeKind::Geometry(look) = &shape.kind else {
        panic!("not a geometry");
    };
    assert_eq!(look.fill, Fill::Solid(Color::rgb(0x44, 0x72, 0xC4)));
    let outline = look.outline.as_ref().unwrap();
    assert_eq!(outline.color(), Some(Color::rgb(0x2F, 0x52, 0x8F)));
    assert_eq!(outline.head, LineEndKind::Oval.into());
    let mut saved = serde_json::to_value(&shape).unwrap();
    // What the text says of itself has not changed here.
    saved["text"] = serde_json::json!({ "paragraphs": [] });
    let old: serde_json::Value = serde_json::from_str(old).unwrap();
    assert_eq!(saved, old);

    let (mut pres, shape) = with_shape();
    pres.edit(Origin::User, |tx| {
        tx.set_fill(shape, Color::rgb(1, 2, 3))?;
        tx.set_outline(shape, Some(Outline::new(Color::BLACK, 12_700)))
    })
    .unwrap();
    assert_eq!(pres.format_version(), 1);
    pres.edit(Origin::User, |tx| tx.set_fill(shape, None))
        .unwrap();
    assert_eq!(geometry(&pres, shape).fill, Fill::None);
    assert_eq!(pres.format_version(), 1);
}

#[test]
fn text_on_a_shape_can_be_read_whatever_fills_it() {
    let (mut pres, shape) = with_shape();
    let theme = Theme::default();
    let mut on = |fill: Fill| {
        pres.edit(Origin::User, |tx| tx.set_fill(shape, fill))
            .unwrap();
        let color = pres.shape(shape).unwrap().text_color(&theme);
        color.map(Color::to_hex)
    };
    let hex = |hex: &str| Color::from_hex(hex).unwrap();
    assert_eq!(on(hex("4472C4").into()).unwrap(), "FFFFFF");
    assert_eq!(on(hex("FFF2CC").into()).unwrap(), "000000");
    let dusk = Gradient::linear(hex("0B1026"), hex("2B3A67"), 90.0);
    assert_eq!(on(dusk.into()).unwrap(), "FFFFFF");
    assert_eq!(on(Fill::None), None);
}

#[test]
fn how_slides_come_on_needs_the_new_format() {
    let mut pres = Presentation::new();
    let add = |tx: &mut Tx<'_>| tx.add_slide(0, Layout::Blank);
    let (slide, _) = pres.edit(Origin::User, add).unwrap();
    let mut set = |transition: Option<Transition>, advance: Advance| {
        pres.edit(Origin::User, |tx| {
            tx.set_transition(slide, transition)?;
            tx.set_advance(slide, advance)
        })
        .unwrap();
        pres.format_version()
    };
    let plain = Advance::default();
    let after = Some(3.0);
    let fade = Transition::new(Effect::Fade {
        through_black: false,
    });
    assert_eq!(set(None, plain), 1);
    assert_eq!(set(None, Advance { after, ..plain }), 2);
    assert_eq!(set(Some(fade), plain), 2);
    assert_eq!(set(None, plain), 1);
}
