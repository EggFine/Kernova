//! Writes a presentation with every kind of fill, line and effect, as .knp
//! and .pptx, to look at in Kernova and in PowerPoint side by side.
//!
//! cargo run -p kernova-format --example styled_deck FOLDER [PICTURE]

use kernova_format::presentation::{PresentationFormat, save};
use kernova_slides::*;
use std::path::Path;

const POINT: i64 = 12_700;

fn at(column: usize, row: usize) -> Frame {
    let (x, y) = (40 + 224 * column as i64, 40 + 160 * row as i64);
    Frame::new(x * POINT, y * POINT, 190 * POINT, 116 * POINT)
}

fn accent(slot: usize) -> Color {
    Color::theme(ThemeSlot::ACCENTS[slot])
}

fn lighter(slot: usize, by: f64) -> Color {
    Color::theme(ThemeColor::lighter(ThemeSlot::ACCENTS[slot], by))
}

type Made<'a, 'b> = &'a mut Tx<'b>;

/// A shape with a word in it, which has no colour of its own.
fn shape(tx: Made, slide: SlideId, place: usize, preset: &str, says: &str) -> ShapeId {
    let frame = at(place % 4, place / 4);
    let id = tx.add_geometry(slide, preset, frame).unwrap();
    tx.set_paragraphs(
        id,
        vec![TextParagraph {
            alignment: Some(Alignment::Center),
            ..TextParagraph::plain(says)
        }],
    )
    .unwrap();
    tx.update_shape(id, |shape| {
        if let Some(text) = shape.text_mut() {
            text.anchor = Some(VerticalAnchor::Middle);
        }
    })
    .unwrap();
    id
}

fn fills(tx: Made, slide: SlideId, image: ImageId) {
    let round = |shape: GradientShape| Gradient {
        shape,
        ..Gradient::linear(lighter(3, 0.6), accent(1), 0.0)
    };
    let hatch = |pattern: Pattern| PatternFill {
        pattern,
        ink: accent(0),
        paper: Color::theme(ThemeSlot::Background1),
    };
    let mut three = Gradient::linear(accent(0), accent(5), 45.0);
    three.stops.insert(
        1,
        Stop {
            at: 0.5,
            color: accent(3),
        },
    );
    let middle = Insets::point(0.5, 0.5);
    let fills: [(&str, &str, Fill); 12] = [
        ("rect", "深色主题色", accent(0).into()),
        ("roundRect", "浅色主题色", lighter(3, 0.8).into()),
        (
            "rect",
            "半透明",
            accent(1).with_alpha(Share::of(0.35)).into(),
        ),
        (
            "ellipse",
            "线性渐变",
            Gradient::linear(lighter(0, 0.6), accent(0), 90.0).into(),
        ),
        ("rect", "三种颜色，45°", three.into()),
        (
            "ellipse",
            "射线渐变",
            round(GradientShape::Circle { focus: middle }).into(),
        ),
        (
            "rect",
            "矩形渐变",
            round(GradientShape::Rectangle { focus: middle }).into(),
        ),
        (
            "star5",
            "路径渐变",
            round(GradientShape::Path { focus: middle }).into(),
        ),
        ("rect", "图案", hatch(Pattern::WideUpDiagonal).into()),
        ("hexagon", "图案", hatch(Pattern::DottedDiamond).into()),
        ("cloud", "图片", picture_fill(image).into()),
        (
            "rect",
            "平铺",
            PictureFill {
                mode: PictureMode::Tile {
                    x: 0,
                    y: 0,
                    scale_x: 0.25,
                    scale_y: 0.25,
                    mirror: Mirror::Horizontal,
                    align: Corner::Center,
                },
                alpha: 0.6,
                ..picture_fill(image)
            }
            .into(),
        ),
    ];
    for (place, (preset, says, fill)) in fills.into_iter().enumerate() {
        let id = shape(tx, slide, place, preset, says);
        tx.set_fill(id, fill).unwrap();
    }
}

fn lines(tx: Made, slide: SlideId) {
    let end = |kind: LineEndKind, size: EndSize| LineEnd {
        kind,
        width: size,
        length: size,
    };
    let thick = |points: i64| Outline::new(accent(0), points * POINT);
    let lines: [(&str, &str, Outline); 12] = [
        (
            "rect",
            "双线",
            Outline {
                compound: Compound::Double,
                ..thick(8)
            },
        ),
        (
            "rect",
            "由粗到细",
            Outline {
                compound: Compound::ThickThin,
                ..thick(8)
            },
        ),
        (
            "ellipse",
            "三线",
            Outline {
                compound: Compound::Triple,
                ..thick(10)
            },
        ),
        (
            "rect",
            "渐变线",
            Outline::new(Gradient::linear(accent(0), accent(1), 0.0), 8 * POINT),
        ),
        (
            "triangle",
            "圆角连接",
            Outline {
                join: Join::Round,
                ..thick(12)
            },
        ),
        (
            "triangle",
            "棱角连接",
            Outline {
                join: Join::Bevel,
                ..thick(12)
            },
        ),
        ("triangle", "斜接", thick(12)),
        (
            "rect",
            "圆点虚线",
            Outline {
                dash: Dash::SystemDot,
                cap: Cap::Round,
                ..thick(5)
            },
        ),
        (
            "line",
            "",
            Outline {
                head: end(LineEndKind::Oval, EndSize::Large),
                tail: end(LineEndKind::Triangle, EndSize::Large),
                ..thick(4)
            },
        ),
        (
            "line",
            "",
            Outline {
                head: end(LineEndKind::Diamond, EndSize::Medium),
                tail: end(LineEndKind::Stealth, EndSize::Medium),
                ..thick(4)
            },
        ),
        (
            "curvedConnector3",
            "",
            Outline {
                dash: Dash::Dash,
                tail: end(LineEndKind::Arrow, EndSize::Small),
                ..thick(4)
            },
        ),
        (
            "bentConnector3",
            "",
            Outline {
                dash: Dash::LongDashDotDot,
                ..thick(3)
            },
        ),
    ];
    for (place, (preset, says, line)) in lines.into_iter().enumerate() {
        let id = shape(tx, slide, place, preset, says);
        tx.set_fill(id, None).unwrap();
        tx.set_outline(id, Some(line)).unwrap();
    }
}

fn effects(tx: Made, slide: SlideId) {
    let none = Effects::default;
    let shadow = |shadow: Shadow| Effects {
        shadow: Some(shadow),
        ..none()
    };
    let effects: [(&str, &str, Effects); 8] = [
        ("roundRect", "右下阴影", shadow(Shadow::default())),
        (
            "ellipse",
            "四周阴影",
            shadow(Shadow {
                blur: 20 * POINT,
                distance: 0,
                align: Corner::Center,
                ..Shadow::default()
            }),
        ),
        (
            "rect",
            "透视阴影",
            shadow(Shadow {
                blur: 6 * POINT,
                distance: 0,
                direction: 0.0,
                scale_y: 0.23,
                skew_x: -20.0,
                align: Corner::BottomLeft,
                ..Shadow::default()
            }),
        ),
        (
            "roundRect",
            "内部阴影",
            Effects {
                inner_shadow: Some(InnerShadow::default()),
                ..none()
            },
        ),
        (
            "ellipse",
            "发光",
            Effects {
                glow: Some(Glow {
                    color: accent(1).with_alpha(Share::of(0.4)),
                    radius: 18 * POINT,
                }),
                ..none()
            },
        ),
        (
            "rect",
            "柔化边缘",
            Effects {
                soft_edge: Some(10 * POINT),
                ..none()
            },
        ),
        (
            "rect",
            "映像",
            Effects {
                reflection: Some(Reflection::default()),
                ..none()
            },
        ),
        (
            "star5",
            "阴影和发光",
            Effects {
                glow: Some(Glow {
                    color: accent(3).with_alpha(Share::of(0.4)),
                    radius: 8 * POINT,
                }),
                ..shadow(Shadow::default())
            },
        ),
    ];
    for (place, (preset, says, effects)) in effects.into_iter().enumerate() {
        let id = shape(tx, slide, place, preset, says);
        tx.set_outline(id, None).unwrap();
        tx.set_effects(id, effects).unwrap();
    }
}

fn table(tx: Made, slide: SlideId, image: ImageId) {
    let frame = Frame::new(60 * POINT, 60 * POINT, 840 * POINT, 300 * POINT);
    let id = tx.add_table(slide, 4, 4, frame).unwrap();
    let fills: [Fill; 4] = [
        Color::rgb(0x20, 0x38, 0x64).into(),
        Gradient::linear(lighter(5, 0.6), accent(5), 0.0).into(),
        PatternFill {
            pattern: Pattern::LightUpDiagonal,
            ink: lighter(1, 0.4),
            paper: Color::WHITE,
        }
        .into(),
        picture_fill(image).into(),
    ];
    let cells: Vec<(usize, usize)> = (0..4).flat_map(|r| (0..4).map(move |c| (r, c))).collect();
    for (row, column) in cells {
        tx.set_cell_text(id, row, column, "单元格 Cell").unwrap();
    }
    tx.update_shape(id, |shape| {
        if let ShapeKind::Table(table) = &mut shape.kind {
            for (column, fill) in fills.into_iter().enumerate() {
                table.rows[2].cells[column].fill = Some(fill);
            }
        }
    })
    .unwrap();
}

/// The picture, dressed as 图片格式 can.
fn pictures(tx: Made, slide: SlideId, image: ImageId) {
    let plain = PictureLook::default;
    let form = |name: &str| PictureLook {
        form: Form::preset(name),
        ..plain()
    };
    let shadow = || Effects {
        shadow: Some(Shadow::default()),
        ..Effects::default()
    };
    let recolored = |recolor: Recolor| PictureLook {
        colors: PictureColors {
            recolor: Some(recolor),
            ..PictureColors::default()
        },
        ..plain()
    };
    let toned = |brightness: f32, contrast: f32| PictureLook {
        colors: PictureColors {
            brightness,
            contrast,
            recolor: None,
        },
        ..plain()
    };
    let looks: [PictureLook; 12] = [
        PictureLook {
            outline: Some(Outline::new(Color::WHITE, 7 * POINT)),
            effects: shadow(),
            ..plain()
        },
        PictureLook {
            outline: Some(Outline::new(Color::BLACK, 6 * POINT)),
            ..form("roundRect")
        },
        PictureLook {
            effects: Effects {
                soft_edge: Some(12 * POINT),
                ..Effects::default()
            },
            ..form("ellipse")
        },
        PictureLook {
            effects: Effects {
                reflection: Some(Reflection::default()),
                ..Effects::default()
            },
            ..form("round2DiagRect")
        },
        toned(0.4, 0.0),
        toned(0.0, 0.4),
        toned(-0.4, -0.4),
        PictureLook {
            colors: PictureColors::WASHOUT,
            ..plain()
        },
        recolored(Recolor::Grayscale),
        recolored(Recolor::BlackAndWhite { threshold: 0.5 }),
        recolored(Recolor::Duotone {
            dark: Color::BLACK,
            light: lighter(1, 0.4),
        }),
        PictureLook {
            alpha: 0.4,
            fill: accent(3).into(),
            ..plain()
        },
    ];
    for (place, look) in looks.into_iter().enumerate() {
        let picture = Picture {
            look,
            ..image.into()
        };
        let kind = ShapeKind::Picture(picture);
        let frame = at(place % 4, place / 4);
        tx.add_shape(slide, Shape::new(ShapeId(0), "图片", frame, kind))
            .unwrap();
    }
}

fn main() {
    let mut words = std::env::args().skip(1);
    let folder = words.next().expect("a folder to write to");
    let picture = words.next().map(|path| std::fs::read(path).unwrap());
    let mut presentation = Presentation::new();
    presentation
        .edit(Origin::User, |tx| {
            let image = tx.add_image(match picture.and_then(ImageData::from_bytes) {
                Some(image) => image,
                None => ImageData::from_bytes(halves()).unwrap(),
            })?;
            let slide = |tx: Made| {
                let last = tx.presentation().slides().len();
                tx.add_slide(last, Layout::Blank).unwrap()
            };
            let first = slide(tx);
            fills(tx, first, image);
            let second = slide(tx);
            lines(tx, second);
            let third = slide(tx);
            effects(tx, third);
            let fourth = slide(tx);
            table(tx, fourth, image);
            let dusk = Gradient {
                shape: GradientShape::Circle {
                    focus: Insets::point(1.0, 1.0),
                },
                ..Gradient::linear(lighter(3, 0.6), lighter(0, 0.6), 0.0)
            };
            tx.set_background(fourth, Some(dusk.into()))?;
            let fifth = slide(tx);
            let hatch = PatternFill {
                pattern: Pattern::Trellis,
                ink: lighter(0, 0.8),
                paper: Color::WHITE,
            };
            tx.set_background(fifth, Some(hatch.into()))?;
            shape(tx, fifth, 5, "rect", "图案背景");
            let sixth = slide(tx);
            let faint = PictureFill {
                alpha: 0.35,
                ..picture_fill(image)
            };
            tx.set_background(sixth, Some(faint.into()))?;
            shape(tx, sixth, 5, "rect", "淡化的图片背景");
            let seventh = slide(tx);
            pictures(tx, seventh, image);
            Ok(())
        })
        .unwrap();
    let folder = Path::new(&folder);
    for (name, format) in [
        ("styles.knp", PresentationFormat::Native),
        ("styles.pptx", PresentationFormat::Pptx),
    ] {
        save(&folder.join(name), format, &presentation).unwrap();
    }
}

/// A picture of two halves, for want of another.
fn halves() -> Vec<u8> {
    let bmp = [
        b"BM".as_slice(),
        &70u32.to_le_bytes(),
        &[0; 4],
        &54u32.to_le_bytes(),
        &40u32.to_le_bytes(),
        &2i32.to_le_bytes(),
        &2i32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &24u16.to_le_bytes(),
        &[0; 24],
        &[0, 0, 200, 200, 0, 0, 0, 0, 0, 0, 200, 200, 0, 0, 0, 0],
    ];
    bmp.concat()
}
