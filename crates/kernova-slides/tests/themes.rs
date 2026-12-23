//! Themes and slide backgrounds: what a new theme recolours, the gradients
//! and pictures a background takes, and what a saved presentation keeps.

use kernova_slides::{
    Color, Fill, FontPair, Frame, Gradient, GradientShape, History, LINE_SHADE, Layout, Origin,
    PictureFill, PictureMode, Presentation, ShapeKind, Stop, Theme, ThemeColors, ThemeFonts,
    ThemeSlot, picture_fill, shade,
};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

fn hex(value: u32) -> Color {
    Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// A theme unlike the default one in every colour and font.
fn ocean() -> Theme {
    Theme {
        name: "海洋".into(),
        colors: ThemeColors {
            dark1: hex(0x10_2030),
            light1: hex(0xF8_FCFF),
            dark2: hex(0x1F_3A5F),
            light2: hex(0xDD_EEF6),
            accents: [
                hex(0x00_7C91),
                hex(0x2E_86AB),
                hex(0xF2_A541),
                hex(0x5B_8C5A),
                hex(0x8E_6C8A),
                hex(0xC8_553D),
            ],
            link: hex(0x00_6D77),
            followed_link: hex(0x6A_4C93),
        },
        fonts: ThemeFonts {
            heading: FontPair::new("Georgia", "宋体"),
            body: FontPair::new("Verdana", "微软雅黑"),
        },
        dark: false,
        background: None,
    }
}

#[test]
fn a_new_theme_recolours_what_is_in_the_themes_colours_and_undoes_in_one_step() {
    let mut pres = Presentation::new();
    let mut history = History::default();
    let old = pres.theme().clone();
    let (slide, shape, own, text) = {
        let ((slide, shape, own, text), tx) = pres
            .edit(Origin::User, |tx| {
                let slide = tx.add_slide(0, Layout::Blank)?;
                let shape = tx.add_geometry(slide, "rect", Frame::new(0, 0, 900_000, 600_000))?;
                let own = tx.add_geometry(slide, "ellipse", Frame::new(0, 0, 900_000, 600_000))?;
                tx.update_shape(own, |shape| {
                    if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                        geometry.fill = hex(0x12_3456).into();
                    }
                })?;
                let text = tx.add_text_box(slide, Frame::new(0, 0, 900_000, 300_000), "标题")?;
                tx.format_text(text, |format| {
                    format.color = Some(Color::theme(ThemeSlot::Accent2));
                    format.font = Some(old.fonts.heading.latin.clone());
                })?;
                tx.set_background(slide, Some(Color::theme(ThemeSlot::Light2).into()))?;
                Ok((slide, shape, own, text))
            })
            .unwrap();
        history.record(tx);
        (slide, shape, own, text)
    };
    let before = pres.clone();

    let next = ocean();
    let ((), tx) = pres
        .edit(Origin::User, |tx| tx.apply_theme(next.clone()))
        .unwrap();
    history.record(tx);

    assert_eq!(pres.theme(), &next);
    let geometry = |pres: &Presentation, id| match &pres.shape(id).unwrap().kind {
        ShapeKind::Geometry(geometry) => geometry.clone(),
        _ => panic!("not a geometry"),
    };
    // The inserted shape keeps its theme colours, so its accent fill and
    // its darker outline show the new accent; a colour of one's own stays.
    let palette = next.palette();
    let shown = |color: Color| color.resolved(&palette).fixed();
    let recoloured = geometry(&pres, shape);
    assert_eq!(recoloured.fill, geometry(&before, shape).fill);
    assert_eq!(recoloured.fill.color().map(shown), Some(next.accent1()));
    assert_eq!(
        recoloured.outline.and_then(|line| line.color()).map(shown),
        Some(shade(next.accent1(), LINE_SHADE))
    );
    assert_eq!(geometry(&pres, own).fill, Fill::Solid(hex(0x12_3456)));
    // Text in the second accent shows the new one, and the heading font
    // takes the new theme's.
    let run = &geometry(&pres, text).text.paragraphs[0].runs[0];
    assert_eq!(run.format.color.map(shown), Some(next.colors.accents[1]));
    assert_eq!(run.format.font.as_deref(), Some("Georgia"));
    // So does the slide's background in the second light colour.
    let background = pres.slides().iter().find(|s| s.id == slide).unwrap();
    assert_eq!(
        background
            .background
            .as_ref()
            .and_then(Fill::color)
            .map(shown),
        Some(next.colors.light2)
    );

    history.undo(&mut pres).unwrap().unwrap();
    assert_eq!(pres, before);
    history.redo(&mut pres).unwrap().unwrap();
    assert_eq!(pres.theme(), &next);
}

#[test]
fn backgrounds_take_gradients_and_pictures_and_refuse_bad_ones() {
    let mut pres = Presentation::new();
    let ((slide, image), _) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            let image = tx.add_image(kernova_slides::ImageData::from_bytes(png(4, 3)).unwrap())?;
            Ok((slide, image))
        })
        .unwrap();
    let gradient = Gradient {
        stops: vec![
            Stop {
                at: 0.0,
                color: hex(0xFF_0000),
            },
            Stop {
                at: 0.5,
                color: hex(0x00_FF00),
            },
            Stop {
                at: 1.0,
                color: hex(0x00_00FF),
            },
        ],
        shape: GradientShape::Linear {
            angle: 45.0,
            scaled: false,
        },
        turns: true,
    };
    assert_eq!(gradient.color_at(0.5), hex(0x00_FF00));
    assert_eq!(gradient.color_at(0.0), hex(0xFF_0000));
    assert_eq!(gradient.color_at(1.0), hex(0x00_00FF));
    pres.edit(Origin::User, |tx| {
        tx.set_background(slide, Some(Fill::Gradient(gradient.clone())))
    })
    .unwrap();

    // Stops out of order, a lone stop and a picture that isn't there are
    // refused, and leave the slide as it was.
    let mut backwards = gradient.clone();
    backwards.stops.reverse();
    let lone = Gradient {
        stops: vec![gradient.stops[0]],
        ..gradient.clone()
    };
    let missing = picture_fill(kernova_slides::ImageId(999));
    for bad in [
        Fill::Gradient(backwards),
        Fill::Gradient(lone),
        Fill::Picture(missing),
    ] {
        let refused = pres.edit(Origin::User, |tx| {
            tx.set_background(slide, Some(bad.clone()))
        });
        assert!(refused.is_err(), "{bad:?} was taken");
    }
    assert_eq!(
        pres.slides()[0].background,
        Some(Fill::Gradient(gradient.clone()))
    );

    // A tiled picture: the picture counts as used, so saving keeps it.
    let picture = Fill::Picture(PictureFill {
        mode: PictureMode::tiled(),
        ..picture_fill(image)
    });
    pres.edit(Origin::User, |tx| {
        tx.set_background(slide, Some(picture.clone()))
    })
    .unwrap();
    assert!(pres.referenced_images().contains(&image));
    assert_eq!(pres.background_of(&pres.slides()[0]), picture);
}

#[test]
fn themes_and_backgrounds_survive_saving() {
    let mut pres = Presentation::new();
    let theme = Theme {
        dark: true,
        background: Some(Gradient::linear(hex(0x0B_1026), hex(0x2B_3A67), 90.0).into()),
        ..ocean()
    };
    pres.edit(Origin::User, |tx| {
        let first = tx.add_slide(0, Layout::Blank)?;
        let second = tx.add_slide(1, Layout::Blank)?;
        tx.set_theme(theme.clone())?;
        let image = tx.add_image(kernova_slides::ImageData::from_bytes(png(8, 8)).unwrap())?;
        tx.set_background(first, Some(picture_fill(image).into()))?;
        tx.set_background(second, Some(hex(0x33_3333).into()))
    })
    .unwrap();

    let json = serde_json::to_string(&pres).unwrap();
    let back: Presentation = serde_json::from_str(&json).unwrap();
    assert_eq!(back.theme(), &theme);
    assert_eq!(back.slides(), pres.slides());
    // A slide of the theme's own background shows the theme's gradient.
    let third = {
        let mut back = back.clone();
        let (id, _) = back
            .edit(Origin::User, |tx| tx.add_slide(2, Layout::Blank))
            .unwrap();
        let slide = back.slides().iter().find(|s| s.id == id).unwrap().clone();
        back.background_of(&slide)
    };
    assert_eq!(Some(third), theme.background);

    // A presentation in the default theme writes no theme at all, so files
    // from before themes read as they were.
    let plain = serde_json::to_value(Presentation::new()).unwrap();
    assert!(plain.get("theme").is_none());
}

#[test]
fn a_dark_theme_keeps_light_text_on_shapes_and_lights_text_over_the_slide() {
    let mut pres = Presentation::new();
    let ((boxed, loose, own), _) = pres
        .edit(Origin::User, |tx| {
            let slide = tx.add_slide(0, Layout::Blank)?;
            let boxed = tx.add_geometry(slide, "rect", Frame::new(0, 0, 900_000, 600_000))?;
            tx.set_text(boxed, "文档")?;
            tx.format_text(boxed, |format| {
                format.color = Some(Color::theme(ThemeSlot::Light1));
            })?;
            let loose = tx.add_text_box(slide, Frame::new(0, 0, 900_000, 300_000), "说明")?;
            tx.format_text(loose, |format| {
                format.color = Some(Color::theme(ThemeSlot::Text1));
            })?;
            let own = tx.add_text_box(slide, Frame::new(0, 0, 900_000, 300_000), "黑字")?;
            tx.format_text(own, |format| format.color = Some(Color::BLACK))?;
            Ok((boxed, loose, own))
        })
        .unwrap();
    let night = Theme {
        dark: true,
        ..ocean()
    };
    pres.edit(Origin::User, |tx| tx.apply_theme(night.clone()))
        .unwrap();
    let palette = night.palette();
    let color = |id| {
        pres.shape(id).unwrap().text().unwrap().paragraphs[0].runs[0]
            .format
            .color
            .map(|color| color.resolved(&palette).fixed())
    };
    assert_eq!(color(boxed), Some(night.colors.light1));
    assert_eq!(color(loose), Some(night.colors.light1));
    // A colour of one's own is the user's, as in PowerPoint.
    assert_eq!(color(own), Some(Color::BLACK));
}
