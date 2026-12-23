//! Draws sheets of fills, outlines and effects as pictures, light and dark,
//! to look at: `styles DIR`.

use kernova_drawing::geometry::Drawn;
use kernova_drawing::presets::preset;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::style::*;
use kernova_drawing::*;
use std::sync::Arc;

const DENSITY: f32 = 2.0;

struct Photo(Arc<Bitmap>);

impl Pictures for Photo {
    fn picture(&self, _: PictureId) -> Option<Arc<Bitmap>> {
        Some(self.0.clone())
    }
}

/// Hills under a sun, so that crops and mirrors can be told.
fn photo() -> Arc<Bitmap> {
    let (width, height) = (240u32, 160u32);
    let mut canvas = RasterCanvas::new(width, height, Affine::IDENTITY).unwrap();
    let whole = Rect::new(0.0, 0.0, 240.0, 160.0);
    let sky = Paint::Linear {
        from: (0.0, 0.0),
        to: (0.0, 160.0),
        stops: vec![
            (0.0, Rgba::rgb(60, 120, 200)),
            (1.0, Rgba::rgb(240, 220, 200)),
        ],
    };
    canvas.fill(&Path::rect(whole), &sky);
    canvas.fill(
        &Path::ellipse(180.0, 45.0, 20.0, 20.0),
        &Rgba::rgb(255, 220, 120).into(),
    );
    for (x, color) in [(60.0, 90), (150.0, 70), (230.0, 50)] {
        canvas.fill(
            &Path::ellipse(x, 180.0, 90.0, 80.0),
            &Rgba::rgb(color / 2, color + 40, color).into(),
        );
    }
    Arc::new(canvas.finish().unwrap())
}

struct Sheet<'a> {
    canvas: RasterCanvas<'a>,
    at: usize,
    columns: usize,
    cell: (f32, f32),
}

impl Sheet<'_> {
    fn new(columns: usize, rows: usize, cell: (f32, f32), dark: bool) -> Self {
        let mut canvas = RasterCanvas::new(
            (columns as f32 * cell.0 * DENSITY) as u32,
            (rows as f32 * cell.1 * DENSITY) as u32,
            Affine::scale(DENSITY, DENSITY),
        )
        .unwrap();
        canvas.clear(if dark {
            Rgba::rgb(0x26, 0x26, 0x26)
        } else {
            Rgba::WHITE
        });
        Sheet {
            canvas,
            at: 0,
            columns,
            cell,
        }
    }

    fn shape(
        &mut self,
        name: &str,
        size: (f32, f32),
        rotation: f64,
        style: &ShapeStyle,
        scene: &Scene,
    ) {
        let (column, row) = (self.at % self.columns, self.at / self.columns);
        self.at += 1;
        let pt = |v: f32| (v * 12_700.0) as i64;
        let mut frame = Frame::new(
            pt(column as f32 * self.cell.0 + (self.cell.0 - size.0) / 2.0),
            pt(row as f32 * self.cell.1 + (self.cell.1 - size.1) / 2.0),
            pt(size.0),
            pt(size.1),
        );
        frame.rotation = rotation;
        let drawn: Drawn = preset(name).unwrap().draw(size.0, size.1, []);
        draw_shape(
            &mut self.canvas,
            &drawn,
            size,
            frame.transform(),
            style,
            scene,
        );
    }

    fn save(self, path: String) {
        std::fs::write(path, png(&self.canvas.finish().unwrap()).unwrap()).unwrap();
    }
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let photo = Photo(photo());
    let accent = |i: usize| Color::theme(ThemeSlot::ACCENTS[i]);
    for dark in [false, true] {
        let palette = if dark {
            ThemeColors::default().palette(true)
        } else {
            Palette::default()
        };
        let cache = PictureCache::default();
        let scene = Scene {
            palette: &palette,
            pictures: &photo,
            kept: Some(&cache),
        };
        let look = if dark { "dark" } else { "light" };
        let line = Outline::new(Color::theme(ThemeSlot::Text1), 9_525);

        // Fills.
        let mut sheet = Sheet::new(6, 4, (130.0, 100.0), dark);
        let gradient = |shape: GradientShape| {
            Fill::Gradient(Gradient {
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: accent(0).lit(0.2, 0.8),
                    },
                    Stop {
                        at: 0.5,
                        color: accent(0),
                    },
                    Stop {
                        at: 1.0,
                        color: accent(0).lit(0.5, 0.0),
                    },
                ],
                shape,
                turns: true,
            })
        };
        let middle = Insets::point(0.5, 0.5);
        let fills = [
            ("rect", Fill::Solid(accent(0))),
            (
                "roundRect",
                gradient(GradientShape::Linear {
                    angle: 0.0,
                    scaled: false,
                }),
            ),
            (
                "roundRect",
                gradient(GradientShape::Linear {
                    angle: 45.0,
                    scaled: false,
                }),
            ),
            (
                "roundRect",
                gradient(GradientShape::Linear {
                    angle: 45.0,
                    scaled: true,
                }),
            ),
            ("ellipse", gradient(GradientShape::Circle { focus: middle })),
            (
                "rect",
                gradient(GradientShape::Circle {
                    focus: Insets::point(0.0, 0.0),
                }),
            ),
            ("rect", gradient(GradientShape::Rectangle { focus: middle })),
            (
                "rect",
                gradient(GradientShape::Rectangle {
                    focus: Insets {
                        left: 0.3,
                        top: 0.3,
                        right: 0.3,
                        bottom: 0.3,
                    },
                }),
            ),
            ("star5", gradient(GradientShape::Path { focus: middle })),
            ("heart", gradient(GradientShape::Path { focus: middle })),
            (
                "cube",
                gradient(GradientShape::Linear {
                    angle: 90.0,
                    scaled: false,
                }),
            ),
            ("can", Fill::Solid(accent(1))),
            (
                "rect",
                Fill::Picture(PictureFill {
                    crop: Insets::default(),
                    mode: PictureMode::Stretch {
                        into: Insets::default(),
                    },
                    ..PictureId(1).into()
                }),
            ),
            (
                "ellipse",
                Fill::Picture(PictureFill {
                    crop: Insets {
                        left: 0.4,
                        top: 0.1,
                        right: 0.1,
                        bottom: 0.3,
                    },
                    mode: PictureMode::Stretch {
                        into: Insets::default(),
                    },
                    ..PictureId(1).into()
                }),
            ),
            (
                "rect",
                Fill::Picture(PictureFill {
                    crop: Insets::default(),
                    mode: PictureMode::Tile {
                        x: 0,
                        y: 0,
                        scale_x: 0.2,
                        scale_y: 0.2,
                        mirror: Mirror::Both,
                        align: Corner::TopLeft,
                    },
                    ..PictureId(1).into()
                }),
            ),
            (
                "rect",
                Fill::Picture(PictureFill {
                    crop: Insets::default(),
                    mode: PictureMode::Stretch {
                        into: Insets::default(),
                    },
                    alpha: 0.4,
                    ..PictureId(1).into()
                }),
            ),
            ("flowChartMagneticDisk", Fill::Solid(accent(5))),
            ("bevel", Fill::Solid(accent(3))),
            ("foldedCorner", Fill::Solid(accent(4))),
            ("cloud", Fill::Solid(accent(4).lit(0.4, 0.6))),
            ("curvedRightArrow", Fill::Solid(accent(1))),
            ("ribbon2", Fill::Solid(accent(3))),
            ("smileyFace", Fill::Solid(accent(3))),
            ("actionButtonHome", Fill::Solid(accent(0))),
        ];
        for (name, fill) in fills {
            let style = ShapeStyle {
                fill,
                outline: Some(line.clone()),
                effects: Effects::default(),
                ..ShapeStyle::default()
            };
            sheet.shape(name, (100.0, 70.0), 0.0, &style, &scene);
        }
        sheet.save(format!("{folder}/fills-{look}.png"));

        // Patterns.
        let mut sheet = Sheet::new(9, 6, (60.0, 48.0), dark);
        for pattern in Pattern::ALL {
            let style = ShapeStyle {
                fill: Fill::Pattern(PatternFill {
                    pattern: *pattern,
                    ink: accent(0),
                    paper: Color::theme(ThemeSlot::Background1),
                }),
                outline: Some(line.clone()),
                effects: Effects::default(),
                ..ShapeStyle::default()
            };
            sheet.shape("rect", (50.0, 38.0), 0.0, &style, &scene);
        }
        sheet.save(format!("{folder}/patterns-{look}.png"));

        // Outlines.
        let mut sheet = Sheet::new(6, 6, (130.0, 80.0), dark);
        let ink = accent(0);
        let dashes = [
            Dash::Dot,
            Dash::SystemDot,
            Dash::Dash,
            Dash::LongDash,
            Dash::DashDot,
            Dash::LongDashDotDot,
        ];
        for dash in dashes {
            let outline = Outline {
                dash,
                ..Outline::new(ink, 28_575)
            };
            sheet.shape(
                "roundRect",
                (100.0, 50.0),
                0.0,
                &ShapeStyle {
                    outline: Some(outline),
                    ..Default::default()
                },
                &scene,
            );
        }
        for compound in [
            Compound::Double,
            Compound::ThickThin,
            Compound::ThinThick,
            Compound::Triple,
        ] {
            let outline = Outline {
                compound,
                join: Join::Miter(8.0),
                ..Outline::new(ink, 76_200)
            };
            sheet.shape(
                "rect",
                (100.0, 50.0),
                0.0,
                &ShapeStyle {
                    outline: Some(outline),
                    ..Default::default()
                },
                &scene,
            );
        }
        for join in [Join::Round, Join::Bevel] {
            let outline = Outline {
                join,
                ..Outline::new(ink, 101_600)
            };
            sheet.shape(
                "triangle",
                (90.0, 50.0),
                0.0,
                &ShapeStyle {
                    outline: Some(outline),
                    ..Default::default()
                },
                &scene,
            );
        }
        for kind in [
            LineEndKind::Triangle,
            LineEndKind::Stealth,
            LineEndKind::Arrow,
            LineEndKind::Diamond,
            LineEndKind::Oval,
        ] {
            let outline = Outline {
                head: LineEnd {
                    kind,
                    width: EndSize::Small,
                    length: EndSize::Small,
                },
                tail: kind.into(),
                ..Outline::new(ink, 28_575)
            };
            sheet.shape(
                "curvedConnector3",
                (100.0, 50.0),
                0.0,
                &ShapeStyle {
                    outline: Some(outline),
                    ..Default::default()
                },
                &scene,
            );
        }
        let large = |kind: LineEndKind| LineEnd {
            kind,
            width: EndSize::Large,
            length: EndSize::Large,
        };
        let outline = Outline {
            head: large(LineEndKind::Oval),
            tail: large(LineEndKind::Triangle),
            ..Outline::new(ink, 12_700)
        };
        sheet.shape(
            "straightConnector1",
            (100.0, 50.0),
            0.0,
            &ShapeStyle {
                outline: Some(outline),
                ..Default::default()
            },
            &scene,
        );
        let outline = Outline {
            head: LineEndKind::Triangle.into(),
            tail: LineEndKind::Triangle.into(),
            ..Outline::new(ink, 38_100)
        };
        for name in ["bentConnector3", "arc", "leftBrace", "line"] {
            sheet.shape(
                name,
                (90.0, 50.0),
                0.0,
                &ShapeStyle {
                    outline: Some(outline.clone()),
                    ..Default::default()
                },
                &scene,
            );
        }
        let outline = Outline {
            compound: Compound::Double,
            tail: LineEndKind::Triangle.into(),
            ..Outline::new(ink, 76_200)
        };
        sheet.shape(
            "curvedConnector3",
            (90.0, 50.0),
            0.0,
            &ShapeStyle {
                outline: Some(outline),
                ..Default::default()
            },
            &scene,
        );
        let outline = Outline {
            cap: Cap::Round,
            dash: Dash::Dash,
            ..Outline::new(ink, 57_150)
        };
        sheet.shape(
            "line",
            (90.0, 50.0),
            0.0,
            &ShapeStyle {
                outline: Some(outline),
                ..Default::default()
            },
            &scene,
        );
        let outline = Outline::new(
            Fill::Gradient(Gradient::linear(accent(1), accent(0), 0.0)),
            76_200,
        );
        sheet.shape(
            "ellipse",
            (90.0, 50.0),
            0.0,
            &ShapeStyle {
                outline: Some(outline),
                ..Default::default()
            },
            &scene,
        );
        sheet.save(format!("{folder}/outlines-{look}.png"));

        // Effects.
        let mut sheet = Sheet::new(6, 4, (140.0, 120.0), dark);
        let shadow = Shadow::default();
        let glow = Glow {
            color: accent(1).with_alpha(Share::of(0.4)),
            radius: 101_600,
        };
        let effects = [
            Effects {
                shadow: Some(shadow),
                ..Default::default()
            },
            Effects {
                shadow: Some(Shadow {
                    blur: 0,
                    distance: 63_500,
                    ..shadow
                }),
                ..Default::default()
            },
            Effects {
                shadow: Some(Shadow {
                    blur: 190_500,
                    distance: 0,
                    scale_x: 1.02,
                    scale_y: 1.02,
                    align: Corner::Center,
                    ..shadow
                }),
                ..Default::default()
            },
            Effects {
                shadow: Some(Shadow {
                    blur: 76_200,
                    distance: 0,
                    direction: 90.0,
                    scale_y: 0.23,
                    skew_x: 20.0,
                    align: Corner::Bottom,
                    color: Color::BLACK.with_alpha(Share::of(0.3)),
                    ..shadow
                }),
                ..Default::default()
            },
            Effects {
                inner_shadow: Some(InnerShadow::default()),
                ..Default::default()
            },
            Effects {
                inner_shadow: Some(InnerShadow {
                    blur: 114_300,
                    distance: 0,
                    ..Default::default()
                }),
                ..Default::default()
            },
            Effects {
                glow: Some(glow),
                ..Default::default()
            },
            Effects {
                glow: Some(Glow {
                    radius: 228_600,
                    ..glow
                }),
                ..Default::default()
            },
            Effects {
                soft_edge: Some(63_500),
                ..Default::default()
            },
            Effects {
                soft_edge: Some(158_750),
                ..Default::default()
            },
            Effects {
                reflection: Some(Reflection::default()),
                ..Default::default()
            },
            Effects {
                reflection: Some(Reflection {
                    distance: 50_800,
                    end: 0.9,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];
        for (i, effects) in effects.iter().enumerate() {
            let name = ["roundRect", "ellipse", "star5", "rect"][i % 4];
            sheet.shape(
                name,
                (80.0, 55.0),
                0.0,
                &ShapeStyle {
                    fill: accent(0).into(),
                    outline: None,
                    effects: effects.clone(),
                    ..ShapeStyle::default()
                },
                &scene,
            );
        }
        for (i, effects) in effects.iter().enumerate() {
            let picture = Fill::Picture(PictureFill {
                crop: Insets::default(),
                mode: PictureMode::Stretch {
                    into: Insets::default(),
                },
                ..PictureId(1).into()
            });
            let name = ["rect", "heart", "ellipse"][i % 3];
            sheet.shape(
                name,
                (80.0, 55.0),
                20.0,
                &ShapeStyle {
                    fill: picture,
                    outline: None,
                    effects: effects.clone(),
                    ..ShapeStyle::default()
                },
                &scene,
            );
        }
        sheet.save(format!("{folder}/effects-{look}.png"));

        // Pictures.
        let mut sheet = Sheet::new(5, 4, (150.0, 110.0), dark);
        let plain = PictureLook::default();
        let white = Outline {
            join: Join::Miter(8.0),
            ..Outline::new(Color::WHITE, 88_900)
        };
        let black = |width: i64| Outline::new(Color::BLACK, width);
        let shadow = Effects {
            shadow: Some(Shadow::default()),
            ..Effects::default()
        };
        let form = |name: &str| PictureLook {
            form: Form::preset(name),
            ..plain.clone()
        };
        let colors = |colors: PictureColors| PictureLook {
            colors,
            ..plain.clone()
        };
        let recolor = |recolor: Recolor| {
            colors(PictureColors {
                recolor: Some(recolor),
                ..PictureColors::default()
            })
        };
        let toned = |brightness: f32, contrast: f32| {
            colors(PictureColors {
                brightness,
                contrast,
                recolor: None,
            })
        };
        let looks = [
            plain.clone(),
            PictureLook {
                outline: Some(white),
                effects: shadow.clone(),
                ..plain.clone()
            },
            PictureLook {
                outline: Some(black(76_200)),
                ..form("roundRect")
            },
            PictureLook {
                outline: Some(Outline {
                    compound: Compound::Double,
                    ..black(76_200)
                }),
                ..plain.clone()
            },
            PictureLook {
                outline: Some(Outline {
                    dash: Dash::Dash,
                    ..black(38_100)
                }),
                effects: shadow.clone(),
                ..form("ellipse")
            },
            PictureLook {
                outline: Some(Outline::new(accent(1), 38_100)),
                effects: shadow,
                ..form("star5")
            },
            PictureLook {
                effects: Effects {
                    reflection: Some(Reflection::default()),
                    ..Effects::default()
                },
                ..form("round2DiagRect")
            },
            PictureLook {
                effects: Effects {
                    soft_edge: Some(127_000),
                    ..Effects::default()
                },
                ..plain.clone()
            },
            PictureLook {
                effects: Effects {
                    glow: Some(Glow {
                        color: accent(5).with_alpha(Share::of(0.6)),
                        radius: 101_600,
                    }),
                    ..Effects::default()
                },
                ..plain.clone()
            },
            PictureLook {
                alpha: 0.4,
                fill: accent(3).into(),
                ..plain.clone()
            },
            toned(0.4, 0.0),
            toned(-0.4, 0.0),
            toned(0.0, 0.5),
            toned(0.0, -0.5),
            colors(PictureColors::WASHOUT),
            recolor(Recolor::Grayscale),
            recolor(Recolor::BlackAndWhite { threshold: 0.5 }),
            recolor(Recolor::Duotone {
                dark: Color::BLACK,
                light: accent(1).lit(0.4, 0.6),
            }),
            recolor(Recolor::Duotone {
                dark: accent(0).lit(0.5, 0.0),
                light: Color::WHITE,
            }),
            recolor(Recolor::Duotone {
                dark: accent(4),
                light: accent(3),
            }),
        ];
        for (i, dressed) in looks.iter().enumerate() {
            let (column, row) = ((i % 5) as f32, (i / 5) as f32);
            let place = (column * 150.0 + 30.0, row * 110.0 + 25.0);
            let crop = Insets::default();
            draw_picture(
                &mut sheet.canvas,
                (PictureId(1), crop),
                dressed,
                (90.0, 60.0),
                Affine::translate(place.0, place.1),
                &scene,
            );
        }
        sheet.save(format!("{folder}/pictures-{look}.png"));
    }
}
