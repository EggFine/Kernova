//! The presentation window, driven as a person drives it: opening a
//! presentation and paging through it, the slide pane, zooming and fitting
//! to the window, saving in each format, and opening presentations from
//! the other windows.

use super::PresentationWindow;
use gpui_kit::Focusable as _;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, MouseButton, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
};
use kernova_format::PresentationFormat;
use kernova_slides::{
    Alignment, Bullet, Color, Fill, Frame, Geometry, ImageData, ImageFormat, LineEndKind, Origin,
    Outline, Picture, Presentation, Shape, ShapeId, ShapeKind, SlideSize, Table, TextBody,
    TextParagraph, TextRun, VerticalAnchor,
};
use neo_look::{Look, Motion};
use std::path::{Path, PathBuf};

thread_local! {
    /// The presentation windows opened on this thread, newest last.
    pub(super) static OPENED: std::cell::RefCell<Vec<gpui_kit::WeakEntity<PresentationWindow>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn inches(x: f64, y: f64, width: f64, height: f64) -> Frame {
    let emu = |inches: f64| (inches * 914_400.0) as i64;
    Frame::new(emu(x), emu(y), emu(width), emu(height))
}

fn geometry(preset: &str, frame: Frame, fill: Option<Color>, text: &str) -> Shape {
    Shape::new(
        ShapeId(0),
        preset,
        frame,
        ShapeKind::Geometry(Geometry {
            preset: preset.into(),
            fill: fill.into(),
            text: TextBody {
                anchor: Some(VerticalAnchor::Middle),
                ..TextBody::from_text(text)
            },
            ..Geometry::default()
        }),
    )
}

fn paragraph(text: &str, level: u8) -> TextParagraph {
    TextParagraph {
        runs: vec![TextRun::new(text)],
        level,
        ..TextParagraph::default()
    }
}

/// A picture to put on a slide: 160 by 90 pixels, green at the bottom going
/// to blue at the top, as a BMP.
fn gradient() -> ImageData {
    let (width, height) = (160u32, 90u32);
    let row = (width * 3).div_ceil(4) * 4;
    let size = 54 + row * height;
    let mut bytes = Vec::with_capacity(size as usize);
    bytes.extend(b"BM");
    bytes.extend(size.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(54u32.to_le_bytes());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(24u16.to_le_bytes());
    bytes.extend([0; 24]);
    // BMP rows go from the bottom up, each pixel blue, green, red.
    for y in 0..height {
        let t = y as f32 / height as f32;
        for x in 0..width {
            let s = x as f32 / width as f32;
            let blue = (196. * t + 71. * (1. - t)) as u8;
            let green = (114. * t + 173. * (1. - t)) as u8;
            let red = (68. * t + 112. * (1. - t) + 40. * s) as u8;
            bytes.extend([blue, green, red]);
        }
        bytes.extend(std::iter::repeat_n(0, (row - width * 3) as usize));
    }
    ImageData {
        figure: None,
        editing: None,
        format: ImageFormat::Bmp,
        width,
        height,
        bytes: bytes.into(),
    }
}

/// The presentation the tests and the screenshots show: a title slide, a
/// slide of bullets, one of shapes with arrows, one with a table, one with
/// a picture, and a hidden one.
pub(crate) fn sample() -> Presentation {
    use kernova_slides::Layout;
    let mut presentation = Presentation::new();
    presentation
        .edit(Origin::User, |tx| {
            let placeholders = |tx: &kernova_slides::Tx<'_>, slide| -> Vec<ShapeId> {
                tx.presentation()
                    .slide(slide)
                    .map(|slide| slide.shapes.iter().map(|shape| shape.id).collect())
                    .unwrap_or_default()
            };
            let title = tx.add_slide(0, Layout::Title)?;
            let shapes = placeholders(tx, title);
            tx.set_text(shapes[0], "Kernova 2027 年度规划")?;
            tx.set_text(shapes[1], "产品组  2026 年 12 月")?;

            let done = tx.add_slide(1, Layout::TitleAndContent)?;
            let shapes = placeholders(tx, done);
            tx.set_text(shapes[0], "今年做了什么")?;
            tx.set_paragraphs(
                shapes[1],
                vec![
                    paragraph("文档：Word 常用的功能都能用", 0),
                    paragraph("页眉页脚、目录、批注和修订", 1),
                    paragraph("表格：九步做完，跟着 Excel 走", 0),
                    paragraph("排序筛选、公式提示、定义的名称", 1),
                    paragraph("演示文稿：从这一步开始", 0),
                ],
            )?;

            let lines = tx.add_slide(2, Layout::TitleOnly)?;
            let shapes = placeholders(tx, lines);
            tx.set_text(shapes[0], "三条产品线")?;
            // Colours picked from the theme's, as the colour menus pick
            // them, so they change with the theme.
            use kernova_slides::{ThemeColor, ThemeSlot};
            let blue = Color::theme(ThemeSlot::Accent1);
            let orange = Color::theme(ThemeSlot::Accent2);
            let green = Color::theme(ThemeSlot::Accent6);
            for (i, (name, color)) in [("文档", blue), ("表格", green), ("演示文稿", orange)]
                .into_iter()
                .enumerate()
            {
                let mut shape = geometry(
                    "roundRect",
                    inches(1.2 + i as f64 * 4.0, 2.6, 3.0, 1.6),
                    Some(color),
                    name,
                );
                if let Some(text) = shape.text_mut() {
                    let paragraph = &mut text.paragraphs[0];
                    paragraph.alignment = Some(Alignment::Center);
                    let format = &mut paragraph.runs[0].format;
                    format.size = Some(28.0);
                    format.color = Some(Color::theme(ThemeSlot::Background1));
                    format.bold = Some(true);
                }
                tx.add_shape(lines, shape)?;
                if i < 2 {
                    let mut arrow = geometry(
                        "straightConnector1",
                        inches(4.3 + i as f64 * 4.0, 3.4, 0.8, 0.0),
                        None,
                        "",
                    );
                    if let ShapeKind::Geometry(line) = &mut arrow.kind {
                        line.outline = Some(Outline {
                            tail: LineEndKind::Triangle.into(),
                            ..Outline::new(
                                Color::theme(ThemeColor::lighter(ThemeSlot::Text1, 0.35)),
                                28_575,
                            )
                        });
                    }
                    tx.add_shape(lines, arrow)?;
                }
            }
            let mut note = geometry(
                "ellipse",
                inches(5.4, 5.0, 2.6, 1.2),
                Some(Color::theme(ThemeColor::lighter(ThemeSlot::Accent4, 0.8))),
                "共用一个内核",
            );
            if let ShapeKind::Geometry(ellipse) = &mut note.kind {
                ellipse.outline = Some(Outline::new(
                    Color::theme(ThemeColor::darker(ThemeSlot::Accent4, 0.25)),
                    12_700,
                ));
                ellipse.text.paragraphs[0].alignment = Some(Alignment::Center);
            }
            tx.add_shape(lines, note)?;

            let numbers = tx.add_slide(3, Layout::TitleOnly)?;
            let shapes = placeholders(tx, numbers);
            tx.set_text(shapes[0], "季度数据")?;
            let rows = [
                ["季度", "下载量", "活跃用户", "反馈"],
                ["第一季度", "1,200", "860", "42"],
                ["第二季度", "1,850", "1,320", "57"],
                ["第三季度", "2,640", "1,910", "63"],
                ["第四季度", "3,480", "2,700", "71"],
            ];
            let mut table = Table::new(5, 4, 0, 0);
            for (r, row) in rows.iter().enumerate() {
                for (c, text) in row.iter().enumerate() {
                    table.rows[r].cells[c].text = TextBody::from_text(text);
                }
                table.rows[r].height = 457_200;
            }
            table.columns = vec![2_438_400; 4];
            table.style = Some(kernova_slides::DEFAULT_TABLE_STYLE.into());
            table.first_row = true;
            table.band_rows = true;
            tx.add_shape(
                numbers,
                Shape::new(
                    ShapeId(0),
                    "Table",
                    inches(1.3, 2.0, 10.67, 2.5),
                    ShapeKind::Table(table),
                ),
            )?;

            let shot = tx.add_slide(4, Layout::TitleAndContent)?;
            let shapes = placeholders(tx, shot);
            tx.set_text(shapes[0], "新的界面")?;
            tx.set_paragraphs(
                shapes[1],
                vec![
                    paragraph("左边是幻灯片窗格", 0),
                    paragraph("中间按窗口大小显示", 0),
                    paragraph("存成 .knp 或 .pptx", 0),
                ],
            )?;
            tx.update_shape(shapes[1], |shape| shape.frame = inches(0.9, 2.0, 5.0, 4.0))?;
            let image = tx.add_image(gradient())?;
            tx.add_shape(
                shot,
                Shape::new(
                    ShapeId(0),
                    "Picture",
                    inches(6.4, 2.0, 6.0, 3.375),
                    ShapeKind::Picture(Picture::from(image)),
                ),
            )?;

            let spare = tx.add_slide(5, Layout::TitleAndContent)?;
            let shapes = placeholders(tx, spare);
            tx.set_text(shapes[0], "备用：内部讨论")?;
            tx.set_paragraphs(
                shapes[1],
                vec![TextParagraph {
                    bullet: Some(Bullet::numbered()),
                    ..paragraph("这一张放映时跳过", 0)
                }],
            )?;
            tx.set_hidden(spare, true)?;
            Ok(())
        })
        .expect("make the sample");
    presentation
}

/// A folder of its own for a test's files, with a list of recent files of
/// its own, so that the user's is never touched.
fn folder(tag: &str, cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-slides-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = crate::state::StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| cx.set_global(store));
    dir
}

fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..6 {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
        cx.run_until_parked();
    }
}

fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(keys, cx))
        .expect("window is open");
    settle(window, cx);
}

fn click_id(window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find(id).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

fn click_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find_by_label(label).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

/// A button of the question the window asks.
fn answer(index: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger("question-answer".into(), index)
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
        crate::workbook::bind_keys(cx);
        super::bind_keys(cx);
    });
}

fn options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1100.), px(760.)),
        ))),
        ..Default::default()
    }
}

/// A presentation window, set up as the app sets one up.
async fn open_slides(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<PresentationWindow>) {
    init(cx);
    let (window, shown) = cx
        .update(|cx| {
            gpui_kit::open_window(options(), cx, |window, cx| {
                cx.new(|cx| PresentationWindow::new(window, cx))
            })
        })
        .await
        .expect("open test window");
    settle(window, cx);
    (window, shown)
}

/// Opens `path` into the window and waits for it.
fn load(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    path: PathBuf,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |shown, cx| shown.load(path, window, cx))
    })
    .expect("window is open");
    settle(window, cx);
}

fn write_sample(dir: &Path, name: &str, format: PresentationFormat) -> PathBuf {
    let path = dir.join(name);
    kernova_format::presentation::save(&path, format, &sample()).expect("save the sample");
    path
}

/// The slide shown, counted from one, and how many there are.
fn place(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> (usize, usize) {
    cx.update(|cx| {
        let this = shown.read(cx);
        (this.current + 1, this.slide_count())
    })
}

/// The slide the slide pane has chosen, counted from one.
fn chosen(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Option<usize> {
    cx.update(|cx| {
        let this = shown.read(cx);
        let active = this.thumbnails.read(cx).selection().1?;
        this.index_of(active).map(|index| index + 1)
    })
}

fn focus_slide(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        let focus = shown.read(cx).focus.clone();
        window.focus(&focus, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn a_new_window_has_one_title_slide(cx: &mut TestAppContext) {
    let (window, shown) = open_slides(cx).await;
    assert_eq!(place(&shown, cx), (1, 1));
    cx.update(|cx| {
        let this = shown.read(cx);
        assert_eq!(this.display_name(), "未命名演示文稿");
        assert!(!this.is_modified());
        assert_eq!(
            this.presentation.slides()[0].layout,
            kernova_slides::Layout::Title
        );
    });
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("slide").is_some());
        assert!(window.try_find("status-place").is_some());
        assert!(window.try_find_by_label("幻灯片 1").is_some());
    })
    .expect("window is open");
    cx.update(|cx| assert_eq!(shown.read(cx).place_text(), "幻灯片 第 1 张，共 1 张"));
}

#[gpui_kit::test]
async fn a_presentation_opens_and_pages_through_its_slides(cx: &mut TestAppContext) {
    let dir = folder("open", cx);
    let path = write_sample(&dir, "规划.pptx", PresentationFormat::Pptx);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    assert_eq!(place(&shown, cx), (1, 6));
    assert_eq!(chosen(&shown, cx), Some(1));
    cx.update(|cx| {
        let this = shown.read(cx);
        assert_eq!(this.display_name(), "规划.pptx");
        assert!(!this.is_modified());
        assert!(!this.history.can_undo());
        assert_eq!(
            crate::state::current(cx).recent.paths().first(),
            Some(&path)
        );
    });
    cx.update_window(window, |_, window, _| {
        // The slide pane says each slide's title; the hidden one is there too.
        assert!(window.try_find_by_label("幻灯片 2：今年做了什么").is_some());
        assert!(
            window
                .try_find_by_label("幻灯片 6：备用：内部讨论")
                .is_some()
        );
    })
    .expect("window is open");

    focus_slide(window, &shown, cx);
    press(window, "pagedown", cx);
    assert_eq!(place(&shown, cx), (2, 6));
    assert_eq!(chosen(&shown, cx), Some(2), "the pane follows");
    press(window, "down", cx);
    press(window, "right", cx);
    assert_eq!(place(&shown, cx), (4, 6));
    press(window, "pageup", cx);
    assert_eq!(place(&shown, cx), (3, 6));
    press(window, "end", cx);
    assert_eq!(place(&shown, cx), (6, 6));
    press(window, "pagedown", cx);
    assert_eq!(place(&shown, cx), (6, 6), "the last slide stays");
    press(window, "home", cx);
    assert_eq!(place(&shown, cx), (1, 6));
    cx.update(|cx| assert_eq!(shown.read(cx).place_text(), "幻灯片 第 1 张，共 6 张"));

    // The wheel over the fitted slide pages through, a slide a notch.
    let wheel = |lines: f32, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.scroll(
                "slide-area",
                gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., lines)),
                cx,
            )
        })
        .expect("window is open");
        settle(window, cx);
    };
    wheel(-1., cx);
    assert_eq!(place(&shown, cx), (2, 6));
    wheel(1., cx);
    assert_eq!(place(&shown, cx), (1, 6));

    // A thumbnail clicked shows its slide.
    click_label(window, "幻灯片 5：新的界面", cx);
    assert_eq!(place(&shown, cx), (5, 6));
    // The pane's own keys move through the slides too.
    press(window, "up", cx);
    assert_eq!(place(&shown, cx), (4, 6));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_slide_fits_the_window_until_zoomed(cx: &mut TestAppContext) {
    let (window, shown) = open_slides(cx).await;
    let fitted = cx.update(|cx| shown.read(cx).shown_zoom());
    assert!(fitted > 10. && fitted < 100., "{fitted}");
    // The slide fits in its area, with room around it.
    cx.update_window(window, |_, window, _| {
        let area = window.find("slide-area").bounds();
        let slide = window.find("slide").bounds();
        assert!(slide.size.width <= area.size.width - px(40.));
        assert!(slide.size.height <= area.size.height - px(40.));
        assert!((slide.center().x - area.center().x).abs() < px(2.));
    })
    .expect("window is open");
    // The zoom chosen stays, whatever the window's size.
    cx.update(|cx| shown.update(cx, |this, cx| this.set_zoom(150., cx)));
    settle(window, cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert!(!this.fit);
        assert_eq!(this.shown_zoom(), 150.);
    });
    cx.update_window(window, |_, window, _| {
        let area = window.find("slide-area").bounds();
        let slide = window.find("slide").bounds();
        assert!(slide.size.width > area.size.width, "larger than the window");
    })
    .expect("window is open");
    // 适应窗口大小 fits it again.
    click_id(window, "fit-slide", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert!(this.fit);
        assert!((this.shown_zoom() - fitted).abs() < 0.5);
    });
}

#[gpui_kit::test]
async fn saving_as_knp_and_pptx_reads_back_the_same(cx: &mut TestAppContext) {
    let dir = folder("save", cx);
    let path = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    // Recreating a file deleted elsewhere requires an explicit choice.
    std::fs::remove_file(&path).expect("remove the file");
    press(window, "ctrl-s", cx);
    assert!(!path.exists());
    click_label(window, "重新创建", cx);
    let (format, again) = kernova_format::presentation::open(&path).expect("read back");
    assert_eq!(format, PresentationFormat::Native);
    assert_eq!(again.presentation, sample());
    // F12 saves as, the format by the extension: .pptx.
    let pptx = dir.join("规划.pptx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(pptx.clone()));
    settle(window, cx);
    let (format, again) = kernova_format::presentation::open(&pptx).expect("read back");
    assert_eq!(format, PresentationFormat::Pptx);
    assert_eq!(again.presentation.slides().len(), 6);
    assert_eq!(
        again.presentation.slides()[1].title().as_deref(),
        Some("今年做了什么")
    );
    assert!(again.presentation.slides()[5].hidden);
    cx.update(|cx| assert_eq!(shown.read(cx).display_name(), "规划.pptx"));
    // A new presentation asks where to go, and is .knp unless told.
    let (window, shown) = open_slides(cx).await;
    let blank = dir.join("新演示文稿");
    press(window, "ctrl-s", cx);
    cx.simulate_new_path_selection(|_| Some(blank.clone()));
    settle(window, cx);
    let saved = dir.join("新演示文稿.knp");
    let (format, again) = kernova_format::presentation::open(&saved).expect("read back");
    assert_eq!(format, PresentationFormat::Native);
    assert_eq!(again.presentation.slides().len(), 1);
    cx.update(|cx| assert_eq!(shown.read(cx).display_name(), "新演示文稿.knp"));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn saving_over_a_file_with_lost_content_asks_first(cx: &mut TestAppContext) {
    let dir = folder("lost", cx);
    let path = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    cx.update(|cx| {
        shown.update(cx, |this, _| {
            if let Some(file) = this.file.as_mut() {
                file.dropped = vec!["动画".into()];
            }
        })
    });
    std::fs::remove_file(&path).expect("remove the file");
    press(window, "ctrl-s", cx);
    cx.update_window(window, |_, window, _| {
        assert!(
            window
                .try_find_by_label("覆盖“规划.knp”会丢失其中未能导入的内容")
                .is_some()
        );
    })
    .expect("window is open");
    // 取消 leaves the file alone.
    click_id(window, answer(2), cx);
    assert!(!path.exists());
    // Cancelling the later conflict must not silently waive import losses.
    press(window, "ctrl-s", cx);
    click_label(window, "仍然覆盖", cx);
    click_id(window, answer(2), cx);
    assert!(!path.exists());
    press(window, "ctrl-s", cx);
    click_label(window, "仍然覆盖", cx);
    click_label(window, "重新创建", cx);
    assert!(path.exists());
    cx.update(|cx| {
        assert!(
            shown
                .read(cx)
                .file
                .as_ref()
                .is_some_and(|file| file.dropped.is_empty())
        );
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// The sample as a PowerPoint file with something Kernova does not show: 溶解
/// as a transition, or macros.
fn write_with(dir: &Path, name: &str, macros: bool) -> PathBuf {
    let path = write_sample(dir, name, PresentationFormat::Pptx);
    let bytes = std::fs::read(&path).expect("read the sample");
    let mut editor = kernova_ooxml::edit::Editor::open(&bytes).expect("open the package");
    if macros {
        let content_type = "application/vnd.ms-office.vbaProject";
        let part = editor
            .add("ppt/vbaProject.bin", content_type, b"macros".to_vec())
            .expect("add it");
        let kind = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";
        editor
            .relate("ppt/presentation.xml", kind, &part, false)
            .expect("relate it");
    } else {
        let slide = "ppt/slides/slide1.xml";
        let markup = editor.read(slide).expect("read it").expect("a slide");
        let markup = String::from_utf8(markup).expect("text");
        let end = "</p:sld>";
        assert!(markup.ends_with(end));
        let markup = markup.replace(
            end,
            "<p:transition spd=\"slow\"><p:dissolve/></p:transition></p:sld>",
        );
        editor.put(slide, markup.into_bytes()).expect("write it");
    }
    let edited = editor.finish().expect("write the package");
    std::fs::write(&path, edited.bytes).expect("write the file");
    path
}

/// Hides the slide shown, or shows it again.
fn change(window: AnyWindowHandle, shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| {
            let slide = &this.presentation.slides()[this.current];
            let (slide, hidden) = (slide.id, slide.hidden);
            this.edit(super::EditKind::Other, window, cx, |tx| {
                tx.set_hidden(slide, !hidden)
            })
            .expect("a slide that is there");
        })
    })
    .expect("window is open");
    settle(window, cx);
}

fn press_save(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) {
    focus_slide(window, shown, cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(shown, cx), "saved");
}

fn modified(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| shown.read(cx).is_modified())
}

/// What a PowerPoint file holds besides stays in it: saving says nothing
/// and asks nothing.
#[gpui_kit::test]
async fn saving_a_powerpoint_file_keeps_what_does_not_show(cx: &mut TestAppContext) {
    let dir = folder("keep", cx);
    let path = write_with(&dir, "规划.pptx", false);
    let kept = |path: &Path| {
        let (_, imported) = kernova_format::presentation::open(path).expect("read");
        (imported.kept, imported.presentation.slides()[0].hidden)
    };
    let transition = vec!["切换效果（1 张幻灯片）".to_owned()];
    assert_eq!(kept(&path), (transition.clone(), false));
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    change(window, &shown, cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(&shown, cx), "saved without a question");
    assert_eq!(kept(&path), (transition.clone(), true));

    // By way of a .knp as well.
    let native = dir.join("规划.knp");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(native.clone()));
    settle(window, cx);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, native, cx);
    change(window, &shown, cx);
    let again = dir.join("又一份.pptx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(again.clone()));
    settle(window, cx);
    assert_eq!(kept(&again), (transition, false));
    let _ = std::fs::remove_dir_all(dir);
}

/// 溶解 is played as 淡入/淡出, but it is not that: choosing 淡入/淡出 makes
/// it so, and 应用到全部 gives it to all.
#[gpui_kit::test]
async fn an_effect_only_the_file_knows_is_its_own(cx: &mut TestAppContext) {
    use kernova_slides::{Effect, Transition};
    let dir = folder("dissolve", cx);
    let path = write_with(&dir, "规划.pptx", false);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    let slides = |path: &Path| {
        let markup = |slide: usize| {
            let bytes = std::fs::read(path).expect("read the file");
            let mut editor = kernova_ooxml::edit::Editor::open(&bytes).expect("open the package");
            let part = format!("ppt/slides/slide{slide}.xml");
            let markup = editor.read(&part).expect("read it").expect("a slide");
            String::from_utf8(markup).expect("text")
        };
        [markup(1), markup(2)]
    };
    click_id(window, "ribbon-tab-transitions", cx);
    click_id(window, "transition-apply-all", cx);
    press_save(window, &shown, cx);
    for slide in slides(&path) {
        assert!(slide.contains("<p:dissolve/>"), "{slide}");
    }
    click_id(window, "transition-gallery-2", cx);
    let fade = Transition::new(Effect::Fade {
        through_black: false,
    });
    cx.update(|cx| {
        let slides = shown.read(cx).presentation.slides();
        assert_eq!(slides[0].transition, Some(fade));
        assert!(slides[1].transition.is_some_and(|it| it.other.is_some()));
    });
    press_save(window, &shown, cx);
    let [first, second] = slides(&path);
    assert!(first.contains("<p:fade/>") && !first.contains("<p:dissolve/>"));
    assert!(second.contains("<p:dissolve/>"));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn macros_go_only_when_the_user_says_so(cx: &mut TestAppContext) {
    let dir = folder("macros", cx);
    let source = write_with(&dir, "规划.pptm", true);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, source.clone(), cx);
    change(window, &shown, cx);
    // The file's own kind takes them.
    press(window, "ctrl-s", cx);
    assert!(!modified(&shown, cx));
    let kept = |path: &Path| {
        kernova_format::presentation::open(path)
            .expect("read")
            .1
            .kept
    };
    assert_eq!(kept(&source), ["宏（不会运行）"]);
    // Another kind does not, and the question offers one that does.
    let plain = dir.join("规划.pptx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(plain.clone()));
    settle(window, cx);
    assert!(!plain.exists(), "not before the answer");
    click_id(window, answer(1), cx);
    assert!(plain.exists() && kept(&plain).is_empty());
    // Asked once for a file.
    change(window, &shown, cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(&shown, cx));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn changes_another_program_made_are_not_saved_over_unasked(cx: &mut TestAppContext) {
    let dir = folder("elsewhere", cx);
    let path = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path.clone(), cx);
    // Saving here is no change made elsewhere.
    for _ in 0..2 {
        change(window, &shown, cx);
        press(window, "ctrl-s", cx);
        assert!(!modified(&shown, cx));
    }
    std::fs::write(&path, b"from elsewhere").expect("write over it");
    change(window, &shown, cx);
    press(window, "ctrl-s", cx);
    assert!(modified(&shown, cx), "not saved yet");
    assert_eq!(std::fs::read(&path).unwrap(), b"from elsewhere");
    click_id(window, answer(1), cx);
    assert!(!modified(&shown, cx));
    kernova_format::presentation::open(&path).expect("a presentation again");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn presentations_open_in_their_own_window_from_the_others(cx: &mut TestAppContext) {
    let dir = folder("route", cx);
    let path = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    init(cx);
    assert!(super::is_presentation(&path));
    assert!(!super::is_presentation(&dir.join("报表.kns")));
    let before = OPENED.with(|opened| opened.borrow().len());
    cx.update(|cx| crate::workbook::open_file(path.clone(), cx));
    cx.run_until_parked();
    assert_eq!(OPENED.with(|opened| opened.borrow().len()), before + 1);
    let shown = OPENED
        .with(|opened| opened.borrow().last().cloned())
        .and_then(|weak| weak.upgrade())
        .expect("a window");
    for window in cx.windows() {
        settle(window, cx);
    }
    cx.update(|cx| {
        let this = shown.read(cx);
        assert_eq!(this.display_name(), "规划.knp");
        assert_eq!(this.slide_count(), 6);
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// Writes the sample presentation where `KERNOVA_SAMPLE` says, for
/// screenshots: `KERNOVA_SAMPLE=/tmp/规划.knp cargo test -p kernova
/// write_the_sample_presentation -- --ignored`. With `KERNOVA_SAMPLE_NOTES`
/// set, its slides have speaker notes too, the hidden one's included, for
/// printing notes pages.
#[test]
#[ignore]
fn write_the_sample_presentation() {
    let path = PathBuf::from(std::env::var_os("KERNOVA_SAMPLE").expect("KERNOVA_SAMPLE"));
    let format = PresentationFormat::from_path(&path).unwrap_or(PresentationFormat::Native);
    let mut presentation = sample();
    if std::env::var_os("KERNOVA_SAMPLE_NOTES").is_some() {
        let notes = [
            "开场：先说明今天要定的三件事，留五分钟提问。",
            "文档部分讲页眉页脚和修订，表格部分只挑排序筛选演示。",
            "三条产品线各用一句话介绍，不展开细节。",
            "数字以财务确认的为准，口头说明增长的原因。",
            "截图来自 0.2.0 版本，提醒大家界面还会调整。",
            "备用页：时间不够时跳过，问到再讲。",
        ];
        presentation
            .edit(Origin::User, |tx| {
                let ids: Vec<kernova_slides::SlideId> = tx
                    .presentation()
                    .slides()
                    .iter()
                    .map(|slide| slide.id)
                    .collect();
                for (id, text) in ids.into_iter().zip(notes) {
                    tx.set_notes(id, text)?;
                }
                Ok(())
            })
            .expect("notes");
    }
    kernova_format::presentation::save(&path, format, &presentation).expect("save");
}

// ----- 第 2 步: slides and notes --------------------------------------------

/// The slides' titles, in order: "" for one without.
fn titles(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .slides()
            .iter()
            .map(|slide| slide.title().unwrap_or_default())
            .collect()
    })
}

fn layouts(
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) -> Vec<kernova_slides::Layout> {
    cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .slides()
            .iter()
            .map(|slide| slide.layout)
            .collect()
    })
}

fn focus_pane(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        let focus = shown.read(cx).thumbnails.focus_handle(cx);
        window.focus(&focus, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

async fn sample_window(
    tag: &str,
    cx: &mut TestAppContext,
) -> (PathBuf, AnyWindowHandle, Entity<PresentationWindow>) {
    let dir = folder(tag, cx);
    let path = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path, cx);
    (dir, window, shown)
}

#[gpui_kit::test]
async fn new_slides_follow_powerpoints_layouts_and_undo(cx: &mut TestAppContext) {
    use kernova_slides::Layout;
    let (dir, window, shown) = sample_window("new", cx).await;
    // After the title slide, Ctrl+M adds a title and content slide.
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    assert_eq!(place(&shown, cx), (2, 7));
    assert_eq!(layouts(&shown, cx)[1], Layout::TitleAndContent);
    assert_eq!(chosen(&shown, cx), Some(2));
    cx.update(|cx| assert!(shown.read(cx).is_modified()));
    // After a title only slide, another title only slide.
    press(window, "end", cx);
    press(window, "up", cx);
    press(window, "up", cx);
    assert_eq!(place(&shown, cx), (5, 7));
    press(window, "ctrl-m", cx);
    assert_eq!(layouts(&shown, cx)[5], Layout::TitleOnly);
    // 新建幻灯片's menu: a layout of one's choice, here 空白.
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| {
            let after = Some(this.current);
            this.new_slide_after(after, Some(Layout::Blank), window, cx)
        })
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(layouts(&shown, cx)[6], Layout::Blank);
    assert_eq!(place(&shown, cx), (7, 9));
    // Each is a step back, and back to as it was saved.
    for _ in 0..3 {
        press(window, "ctrl-z", cx);
    }
    assert_eq!(place(&shown, cx).1, 6);
    cx.update(|cx| assert!(!shown.read(cx).is_modified(), "as saved"));
    press(window, "ctrl-y", cx);
    assert_eq!(place(&shown, cx), (2, 7), "redo shows the slide it adds");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn slides_are_copied_deleted_moved_and_hidden(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("ops", cx).await;
    let start = titles(&shown, cx);
    // Ctrl+D copies the chosen slide after it.
    click_label(window, "幻灯片 2：今年做了什么", cx);
    press(window, "ctrl-d", cx);
    let after = titles(&shown, cx);
    assert_eq!(after.len(), 7);
    assert_eq!(after[2], "今年做了什么");
    assert_eq!(place(&shown, cx), (3, 7));
    // Delete in the slide pane deletes it; the next one shows.
    focus_pane(window, &shown, cx);
    press(window, "delete", cx);
    assert_eq!(titles(&shown, cx), start);
    assert_eq!(place(&shown, cx), (3, 6));
    // A drag puts slides elsewhere: 季度数据 before 今年做了什么.
    let (moved, before) = cx.update(|cx| {
        let slides = shown.read(cx).presentation.slides();
        (slides[3].id.0, slides[1].id.0)
    });
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| {
            this.move_slides(&[moved], Some(before), window, cx)
        })
    })
    .expect("window is open");
    settle(window, cx);
    let order = titles(&shown, cx);
    assert_eq!(&order[1..4], ["季度数据", "今年做了什么", "三条产品线"]);
    assert_eq!(place(&shown, cx), (2, 6), "the moved slide stays shown");
    press(window, "ctrl-z", cx);
    assert_eq!(titles(&shown, cx), start);
    // 隐藏幻灯片 hides it from the show, and shows it again.
    click_label(window, "幻灯片 3：三条产品线", cx);
    click_id(window, "hide-slide", cx);
    cx.update(|cx| assert!(shown.read(cx).presentation.slides()[2].hidden));
    click_id(window, "hide-slide", cx);
    cx.update(|cx| assert!(!shown.read(cx).presentation.slides()[2].hidden));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_new_layout_and_reset_move_the_placeholders(cx: &mut TestAppContext) {
    use kernova_slides::Layout;
    let (dir, window, shown) = sample_window("layout", cx).await;
    click_label(window, "幻灯片 2：今年做了什么", cx);
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| {
            this.apply_layout(Layout::TwoContent, window, cx)
        })
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let slide = &shown.read(cx).presentation.slides()[1];
        assert_eq!(slide.layout, Layout::TwoContent);
        assert_eq!(slide.shapes.len(), 3, "a second column is added");
        assert!(slide.plain_text().contains("演示文稿：从这一步开始"));
    });
    // 重设 puts the moved content back on 新的界面.
    click_label(window, "幻灯片 5：新的界面", cx);
    click_id(window, "reset-slide", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        let slide = &this.presentation.slides()[4];
        let content = slide
            .shapes
            .iter()
            .find(|shape| {
                shape
                    .placeholder
                    .is_some_and(|p| p.kind == kernova_slides::PlaceholderKind::Object)
            })
            .expect("the content");
        let template = Layout::TitleAndContent.placeholders(this.presentation.slide_size())[1];
        assert_eq!(content.frame, template.frame);
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn slides_cut_and_copied_paste_into_another_window(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("paste", cx).await;
    // 新的界面 has the picture: it comes along.
    click_label(window, "幻灯片 5：新的界面", cx);
    press(window, "ctrl-c", cx);
    let (other, pasted) = open_slides(cx).await;
    focus_slide(other, &pasted, cx);
    press(other, "ctrl-v", cx);
    assert_eq!(titles(&pasted, cx), ["", "新的界面"]);
    assert_eq!(place(&pasted, cx), (2, 2));
    cx.update(|cx| {
        let this = pasted.read(cx);
        let picture = this.presentation.slides()[1]
            .shapes
            .iter()
            .find_map(|shape| match &shape.kind {
                ShapeKind::Picture(picture) => Some(picture.image),
                _ => None,
            })
            .expect("a picture");
        assert!(
            this.presentation.image(picture).is_some(),
            "its picture too"
        );
    });
    // Ctrl+X takes it out of the first.
    click_label(window, "幻灯片 2：今年做了什么", cx);
    press(window, "ctrl-x", cx);
    assert_eq!(place(&shown, cx).1, 5);
    focus_slide(other, &pasted, cx);
    press(other, "ctrl-v", cx);
    assert_eq!(titles(&pasted, cx), ["", "新的界面", "今年做了什么"]);
    // Text copied from elsewhere since pastes no slides.
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("别的".into())));
    press(other, "ctrl-v", cx);
    assert_eq!(place(&pasted, cx).1, 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_notes_pane_types_into_the_slide_shown(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("notes", cx).await;
    let input = cx.update(|cx| shown.read(cx).notes.input.clone());
    cx.update_window(window, |_, window, cx| {
        let focus = input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        window.input("开场先讲", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.input("目标", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert_eq!(this.presentation.slides()[0].notes, "开场先讲目标");
        assert!(this.is_modified());
    });
    // Another slide shows its own notes, empty.
    click_label(window, "幻灯片 2：今年做了什么", cx);
    cx.update(|cx| assert_eq!(input.read(cx).value().as_ref(), ""));
    click_label(window, "幻灯片 1：Kernova 2027 年度规划", cx);
    cx.update(|cx| assert_eq!(input.read(cx).value().as_ref(), "开场先讲目标"));
    // The burst of typing is one step to undo.
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert_eq!(this.presentation.slides()[0].notes, "");
        assert!(!this.is_modified());
        assert_eq!(input.read(cx).value().as_ref(), "");
    });
    // 备注 hides the pane and shows it again.
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("notes-pane").is_some())
    })
    .expect("window is open");
    click_id(window, "toggle-notes", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("notes-pane").is_none())
    })
    .expect("window is open");
    click_id(window, "toggle-notes", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("notes-pane").is_some())
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 3 步: selecting, moving and resizing shapes ----------------------

use super::objects::{Align, Turn};
use gpui_kit::{Modifiers, Pixels, Point, point};

/// The shapes on the slide shown, back to front, by their text.
fn shapes(
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) -> Vec<(ShapeId, String, Frame)> {
    cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .map(|shape| (shape.id, shape.plain_text(), shape.frame))
            .collect()
    })
}

fn shape(
    shown: &Entity<PresentationWindow>,
    text: &str,
    cx: &mut TestAppContext,
) -> (ShapeId, Frame) {
    let (id, _, frame) = shapes(shown, cx)
        .into_iter()
        .find(|(_, each, _)| each == text)
        .unwrap_or_else(|| panic!("a shape holding {text:?}"));
    (id, frame)
}

fn selected(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        let this = shown.read(cx);
        let ids = this.selected_shapes();
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .filter(|shape| ids.contains(&shape.id))
            .map(|shape| {
                let text = shape.plain_text();
                if text.is_empty() {
                    shape.name.clone()
                } else {
                    text
                }
            })
            .collect()
    })
}

/// How many pixels a point of the slide is drawn, and where a point of it
/// is in the window.
fn slide_scale(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> f32 {
    cx.update(|cx| {
        let this = shown.read(cx);
        let bounds = this.objects.bounds.get();
        f32::from(bounds.size.width)
            / kernova_editor::slide_view::slide_points(&this.presentation).0
    })
}

fn on_slide(
    shown: &Entity<PresentationWindow>,
    x: f32,
    y: f32,
    cx: &mut TestAppContext,
) -> Point<Pixels> {
    let scale = slide_scale(shown, cx);
    let origin = cx.update(|cx| shown.read(cx).objects.bounds.get().origin);
    origin + point(px(x * scale), px(y * scale))
}

fn pt(emu: i64) -> f32 {
    emu as f32 / 12_700.0
}

fn centre(
    shown: &Entity<PresentationWindow>,
    text: &str,
    cx: &mut TestAppContext,
) -> Point<Pixels> {
    let (_, frame) = shape(shown, text, cx);
    on_slide(
        shown,
        pt(frame.x + frame.width / 2),
        pt(frame.y + frame.height / 2),
        cx,
    )
}

fn hold(window: AnyWindowHandle, modifiers: Modifiers, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.change_modifiers(modifiers, cx)
    })
    .expect("window is open");
}

fn click_at(window: AnyWindowHandle, at: Point<Pixels>, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

/// Presses at `from`, goes through `through` and lets go at the last.
fn drag_through(
    window: AnyWindowHandle,
    from: Point<Pixels>,
    through: &[Point<Pixels>],
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(from, None, cx);
        window.pointer_down(from, MouseButton::Left, cx);
        for at in through {
            window.pointer_move(*at, Some(MouseButton::Left), cx);
        }
        let last = *through.last().unwrap_or(&from);
        window.pointer_up(last, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

/// Runs `f` on the window, then lets it draw.
fn act(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut PresentationWindow, &mut Window, &mut gpui_kit::Context<PresentationWindow>),
) {
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| f(this, window, cx))
    })
    .expect("window is open");
    settle(window, cx);
}

/// The sample, showing its slide of three boxes, two arrows and an
/// ellipse, with the slide focused.
async fn boxes_window(
    tag: &str,
    cx: &mut TestAppContext,
) -> (PathBuf, AnyWindowHandle, Entity<PresentationWindow>) {
    let (dir, window, shown) = sample_window(tag, cx).await;
    click_label(window, "幻灯片 3：三条产品线", cx);
    focus_slide(window, &shown, cx);
    (dir, window, shown)
}

#[gpui_kit::test]
async fn shapes_are_picked_by_clicks_the_marquee_and_tab(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("pick", cx).await;
    click_at(window, centre(&shown, "表格", cx), cx);
    assert_eq!(selected(&shown, cx), ["表格"]);
    // Shift adds one, and takes it away again.
    hold(window, Modifiers::shift(), cx);
    click_at(window, centre(&shown, "文档", cx), cx);
    assert_eq!(selected(&shown, cx), ["文档", "表格"]);
    click_at(window, centre(&shown, "表格", cx), cx);
    assert_eq!(selected(&shown, cx), ["文档"]);
    hold(window, Modifiers::default(), cx);
    // A click on the empty slide lets go of them.
    let empty = on_slide(&shown, 20.0, 520.0, cx);
    click_at(window, empty, cx);
    assert!(selected(&shown, cx).is_empty());
    // A marquee takes the shapes wholly inside it: 文档 and the arrow after
    // it, not 表格, which it only crosses.
    let from = on_slide(&shown, 60.0, 170.0, cx);
    let middle = on_slide(&shown, 200.0, 250.0, cx);
    let to = on_slide(&shown, 400.0, 330.0, cx);
    drag_through(window, from, &[middle, to], cx);
    let taken = selected(&shown, cx);
    assert_eq!(taken.len(), 2, "{taken:?}");
    assert_eq!(taken[0], "文档");
    // Tab goes on to the next shape in the slide's order, Shift+Tab back;
    // Esc lets go.
    press(window, "tab", cx);
    assert_eq!(selected(&shown, cx), ["表格"]);
    press(window, "shift-tab", cx);
    assert_eq!(selected(&shown, cx).len(), 1);
    assert_ne!(selected(&shown, cx), ["表格"]);
    press(window, "escape", cx);
    assert!(selected(&shown, cx).is_empty());
    // Ctrl+A takes them all.
    press(window, "ctrl-a", cx);
    assert_eq!(selected(&shown, cx).len(), shapes(&shown, cx).len());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_drag_moves_shapes_snapping_to_the_slide_in_one_step(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("move", cx).await;
    let (_, before) = shape(&shown, "表格", cx);
    let scale = slide_scale(&shown, cx);
    // Alt moves freely: by the pointer, in points.
    let from = centre(&shown, "表格", cx);
    hold(window, Modifiers::alt(), cx);
    let by = point(px(30.0), px(80.0));
    drag_through(
        window,
        from,
        &[from + point(px(10.0), px(20.0)), from + by],
        cx,
    );
    hold(window, Modifiers::default(), cx);
    let (_, after) = shape(&shown, "表格", cx);
    let close = |a: i64, b: f32| (pt(a) - b).abs() < 0.05;
    assert!(close(after.x, pt(before.x) + 30.0 / scale), "{after:?}");
    assert!(close(after.y, pt(before.y) + 80.0 / scale), "{after:?}");
    assert_eq!((after.width, after.height), (before.width, before.height));
    // One step to undo.
    press(window, "ctrl-z", cx);
    assert_eq!(shape(&shown, "表格", cx).1, before);

    // The ellipse's centre is 2.4 points right of the slide's: moved a
    // little left of it, it snaps onto it, and the guide shows meanwhile.
    let (_, ellipse) = shape(&shown, "共用一个内核", cx);
    let from = centre(&shown, "共用一个内核", cx);
    let near = from - point(px(3.4 * scale), px(0.0));
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(from, None, cx);
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(from - point(px(40.0), px(0.0)), Some(MouseButton::Left), cx);
        window.pointer_move(near, Some(MouseButton::Left), cx);
    })
    .expect("window is open");
    let guides = cx.update(|cx| shown.read(cx).objects.preview_guides());
    assert!(
        guides
            .iter()
            .any(|guide| (guide.from.x - 480.0).abs() < 1e-6 && (guide.to.x - 480.0).abs() < 1e-6),
        "{guides:?}"
    );
    cx.update_window(window, |_, window, cx| {
        window.pointer_up(near, MouseButton::Left, cx)
    })
    .expect("window is open");
    settle(window, cx);
    let (_, snapped) = shape(&shown, "共用一个内核", cx);
    assert!(
        (pt(snapped.x) + pt(snapped.width) / 2.0 - 480.0).abs() < 0.01,
        "{snapped:?}"
    );
    assert_eq!(snapped.y, ellipse.y);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn handles_resize_and_turn_shapes(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("resize", cx).await;
    click_at(window, centre(&shown, "演示文稿", cx), cx);
    let (_, before) = shape(&shown, "演示文稿", cx);
    // Shift on the bottom right corner keeps its proportions.
    let corner = on_slide(
        &shown,
        pt(before.x + before.width),
        pt(before.y + before.height),
        cx,
    );
    hold(window, Modifiers::shift(), cx);
    drag_through(
        window,
        corner,
        &[
            corner + point(px(10.0), px(10.0)),
            corner + point(px(30.0), px(60.0)),
        ],
        cx,
    );
    hold(window, Modifiers::default(), cx);
    let (_, grown) = shape(&shown, "演示文稿", cx);
    assert_eq!((grown.x, grown.y), (before.x, before.y));
    let ratio = |frame: &Frame| frame.width as f64 / frame.height as f64;
    assert!((ratio(&grown) - ratio(&before)).abs() < 0.01, "{grown:?}");
    assert!(grown.height > before.height);
    // The round handle above it turns it, by 15° with Shift: from above
    // the centre round to its right is a quarter turn.
    let middle = centre(&shown, "演示文稿", cx);
    let top = on_slide(&shown, pt(grown.x + grown.width / 2), pt(grown.y), cx);
    let handle = top - point(px(0.0), px(22.0));
    hold(window, Modifiers::shift(), cx);
    drag_through(
        window,
        handle,
        &[
            handle + point(px(20.0), px(5.0)),
            middle + point(px(80.0), px(3.0)),
        ],
        cx,
    );
    hold(window, Modifiers::default(), cx);
    let (_, turned) = shape(&shown, "演示文稿", cx);
    assert_eq!(turned.rotation, 90.0);
    assert_eq!((turned.width, turned.height), (grown.width, grown.height));
    // Each was a step of its own.
    press(window, "ctrl-z", cx);
    assert_eq!(shape(&shown, "演示文稿", cx).1, grown);
    press(window, "ctrl-z", cx);
    assert_eq!(shape(&shown, "演示文稿", cx).1, before);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn arrow_keys_nudge_shapes_and_page_without_them(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("nudge", cx).await;
    click_at(window, centre(&shown, "文档", cx), cx);
    let (_, before) = shape(&shown, "文档", cx);
    press(window, "right", cx);
    press(window, "down", cx);
    let (_, after) = shape(&shown, "文档", cx);
    assert_eq!(
        (after.x, after.y),
        (before.x + 6 * 12_700, before.y + 6 * 12_700)
    );
    press(window, "ctrl-left", cx);
    assert_eq!(shape(&shown, "文档", cx).1.x, before.x + 5 * 12_700);
    // The slide is still the third: the keys moved the shape.
    assert_eq!(place(&shown, cx).0, 3);
    // With nothing selected they page through the slides again.
    press(window, "escape", cx);
    press(window, "right", cx);
    assert_eq!(place(&shown, cx).0, 4);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn shapes_are_deleted_copied_pasted_and_duplicated(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("copy", cx).await;
    let count = shapes(&shown, cx).len();
    click_at(window, centre(&shown, "表格", cx), cx);
    let (original, frame) = shape(&shown, "表格", cx);
    press(window, "ctrl-c", cx);
    press(window, "ctrl-v", cx);
    let all = shapes(&shown, cx);
    assert_eq!(all.len(), count + 1);
    // Pasted onto the slide it came from, the copy goes a little off, in
    // front, and is selected.
    let (copy, text, pasted) = all.last().cloned().expect("a copy");
    assert_ne!(copy, original);
    assert_eq!(text, "表格");
    assert_eq!(
        (pasted.x, pasted.y),
        (frame.x + 18 * 12_700, frame.y + 18 * 12_700)
    );
    assert_eq!(cx.update(|cx| shown.read(cx).selected_shapes()), vec![copy]);
    // Ctrl+D duplicates the selection, a little further off again.
    press(window, "ctrl-d", cx);
    let all = shapes(&shown, cx);
    assert_eq!(all.len(), count + 2);
    assert_eq!(all.last().map(|s| s.2.x), Some(pasted.x + 18 * 12_700));
    // Delete takes the selected one away.
    press(window, "delete", cx);
    assert_eq!(shapes(&shown, cx).len(), count + 1);
    // Cut on one slide, pasted on another, it keeps its place.
    click_at(window, centre(&shown, "文档", cx), cx);
    let (_, document) = shape(&shown, "文档", cx);
    press(window, "ctrl-x", cx);
    assert!(shapes(&shown, cx).iter().all(|(_, text, _)| text != "文档"));
    click_label(window, "幻灯片 2：今年做了什么", cx);
    focus_slide(window, &shown, cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shape(&shown, "文档", cx).1, document);
    // Without shapes copied, Ctrl+V on the slide still pastes slides.
    focus_pane(window, &shown, cx);
    press(window, "ctrl-c", cx);
    focus_slide(window, &shown, cx);
    let slides = place(&shown, cx).1;
    press(window, "ctrl-v", cx);
    assert_eq!(place(&shown, cx).1, slides + 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_selection_is_ordered_aligned_distributed_and_turned(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("arrange", cx).await;
    let order = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| -> Vec<String> {
        shapes(shown, cx)
            .into_iter()
            .map(|(_, text, _)| text)
            .filter(|text| !text.is_empty())
            .collect()
    };
    assert_eq!(
        order(&shown, cx),
        ["三条产品线", "文档", "表格", "演示文稿", "共用一个内核"]
    );
    click_at(window, centre(&shown, "文档", cx), cx);
    press(window, "ctrl-shift-]", cx);
    assert_eq!(order(&shown, cx).last().map(String::as_str), Some("文档"));
    press(window, "ctrl-[", cx);
    assert_eq!(
        order(&shown, cx),
        ["三条产品线", "表格", "演示文稿", "文档", "共用一个内核"]
    );
    press(window, "ctrl-shift-[", cx);
    assert_eq!(order(&shown, cx)[0], "文档");
    // Three boxes: 表格 nudged down, then all three aligned by their tops.
    click_at(window, centre(&shown, "表格", cx), cx);
    press(window, "down", cx);
    hold(window, Modifiers::shift(), cx);
    click_at(window, centre(&shown, "文档", cx), cx);
    click_at(window, centre(&shown, "演示文稿", cx), cx);
    hold(window, Modifiers::default(), cx);
    assert_eq!(selected(&shown, cx).len(), 3);
    act(window, &shown, cx, |this, window, cx| {
        this.align(Align::Top, window, cx)
    });
    let tops: Vec<i64> = ["文档", "表格", "演示文稿"]
        .iter()
        .map(|t| shape(&shown, t, cx).1.y)
        .collect();
    assert!(tops.iter().all(|y| *y == tops[0]), "{tops:?}");
    // 表格 nudged right, then distributed: the gaps between are even again.
    hold(window, Modifiers::default(), cx);
    act(window, &shown, cx, |this, window, cx| {
        let ids: Vec<ShapeId> = this.selected_shapes();
        let middle = ids.iter().copied().find(|id| {
            this.presentation.slides()[this.current]
                .shape(*id)
                .is_some_and(|s| s.plain_text() == "表格")
        });
        this.select_shapes(middle.into_iter().collect(), cx);
        this.nudge_right_little(&super::objects::NudgeRightLittle, window, cx);
        this.select_shapes(ids, cx);
    });
    act(window, &shown, cx, |this, window, cx| {
        this.align(Align::Across, window, cx)
    });
    let frames: Vec<Frame> = ["文档", "表格", "演示文稿"]
        .iter()
        .map(|t| shape(&shown, t, cx).1)
        .collect();
    let gap = |a: &Frame, b: &Frame| b.x - (a.x + a.width);
    assert!(
        (gap(&frames[0], &frames[1]) - gap(&frames[1], &frames[2])).abs() <= 1,
        "{frames:?}"
    );
    // 向右旋转 90° turns each a quarter.
    act(window, &shown, cx, |this, window, cx| {
        this.turn(Turn::Right, window, cx)
    });
    assert!(
        ["文档", "表格", "演示文稿"]
            .iter()
            .all(|t| shape(&shown, t, cx).1.rotation == 90.0)
    );
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 4 步: editing text, and 开始's 字体 and 段落 ---------------------

use kernova_slides::PlaceholderKind;

/// The placeholder of `kind` on the slide shown.
fn placeholder(
    shown: &Entity<PresentationWindow>,
    kind: PlaceholderKind,
    cx: &mut TestAppContext,
) -> (ShapeId, Frame) {
    cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .find(|shape| shape.placeholder.is_some_and(|p| p.kind == kind))
            .map(|shape| (shape.id, shape.frame))
            .unwrap_or_else(|| panic!("a {kind:?} placeholder"))
    })
}

/// Where the middle of a placeholder is in the window.
fn middle_of(
    shown: &Entity<PresentationWindow>,
    kind: PlaceholderKind,
    cx: &mut TestAppContext,
) -> Point<Pixels> {
    let (_, frame) = placeholder(shown, kind, cx);
    on_slide(
        shown,
        pt(frame.x + frame.width / 2),
        pt(frame.y + frame.height / 2),
        cx,
    )
}

/// A placeholder's paragraphs: each one's text and level.
fn paragraphs_of(
    shown: &Entity<PresentationWindow>,
    kind: PlaceholderKind,
    cx: &mut TestAppContext,
) -> Vec<(String, u8)> {
    let (id, _) = placeholder(shown, kind, cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shape(id)
            .and_then(|shape| shape.text())
            .map(|text| {
                text.paragraphs
                    .iter()
                    .map(|paragraph| (paragraph.text(), paragraph.level))
                    .filter(|(text, _)| !text.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn type_in(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .expect("window is open");
    settle(window, cx);
}

fn editing(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| shown.read(cx).is_editing())
}

#[gpui_kit::test]
async fn typing_goes_into_empty_placeholders_and_undoes_in_one_step(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("typing", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    assert_eq!(place(&shown, cx), (2, 7));
    // A click on the empty title, without a drag, puts the caret in it.
    click_at(window, middle_of(&shown, PlaceholderKind::Title, cx), cx);
    assert!(editing(&shown, cx));
    type_in(window, "明年的", cx);
    type_in(window, "三件事", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Title, cx),
        vec![("明年的三件事".to_owned(), 0)]
    );
    // Both bursts of typing are one step back, and one forward.
    press(window, "ctrl-z", cx);
    assert!(paragraphs_of(&shown, PlaceholderKind::Title, cx).is_empty());
    press(window, "ctrl-y", cx);
    assert_eq!(paragraphs_of(&shown, PlaceholderKind::Title, cx).len(), 1);
    // In the body Enter starts a paragraph; Tab puts it a level down and
    // Shift+Tab back up.
    click_at(window, middle_of(&shown, PlaceholderKind::Object, cx), cx);
    assert!(editing(&shown, cx));
    type_in(window, "文档", cx);
    press(window, "enter", cx);
    press(window, "tab", cx);
    type_in(window, "先做显示", cx);
    press(window, "enter", cx);
    press(window, "shift-tab", cx);
    type_in(window, "表格", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx),
        vec![
            ("文档".to_owned(), 0),
            ("先做显示".to_owned(), 1),
            ("表格".to_owned(), 0)
        ]
    );
    // Backspace takes back a character, and at a paragraph's start joins
    // it to the one before.
    press(window, "backspace", cx);
    press(window, "backspace", cx);
    press(window, "backspace", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx),
        vec![("文档".to_owned(), 0), ("先做显示".to_owned(), 1)]
    );
    // Escape stops editing and leaves the body selected; Enter goes back
    // in with all its text selected, so typing replaces it.
    press(window, "escape", cx);
    assert!(!editing(&shown, cx));
    assert_eq!(selected(&shown, cx).len(), 1);
    press(window, "enter", cx);
    assert!(editing(&shown, cx));
    type_in(window, "全换了", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx),
        vec![("全换了".to_owned(), 0)]
    );
    // A click elsewhere stops editing.
    click_at(window, on_slide(&shown, 4.0, 4.0, cx), cx);
    assert!(!editing(&shown, cx));
    let _ = std::fs::remove_dir_all(dir);
}

/// Has an AI tool from outside make a change.
fn tool(
    window: AnyWindowHandle,
    shown: &Entity<PresentationWindow>,
    name: &str,
    args: serde_json::Value,
    cx: &mut TestAppContext,
) {
    use crate::file_window::{By, FileWindow};
    act(window, shown, cx, |this, window, cx| {
        let prepared = kernova_mcp::tools::prepare(name, &args, &FileWindow::open_file(this, cx));
        let Ok(kernova_mcp::tools::Prepared::Edit(edit)) = prepared else {
            panic!("{name} is refused");
        };
        this.make_edit(By::Agent("AI".into()), edit, window, cx)
            .expect("made");
    });
}

#[gpui_kit::test]
async fn the_caret_stays_in_its_words_when_a_tool_changes_the_slide(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("beside", cx).await;
    click_label(window, "幻灯片 2：今年做了什么", cx);
    focus_slide(window, &shown, cx);
    click_at(window, middle_of(&shown, PlaceholderKind::Object, cx), cx);
    press(window, "ctrl-end", cx);
    let (body, _) = placeholder(&shown, PlaceholderKind::Object, cx);
    let texts = |cx: &mut TestAppContext| -> Vec<String> {
        let paragraphs = paragraphs_of(&shown, PlaceholderKind::Object, cx);
        paragraphs.into_iter().map(|(text, _)| text).collect()
    };
    let was = texts(cx);
    // Two more above it: the caret goes along with its own.
    let mut more = vec!["新一".to_owned(), "新二".to_owned()];
    more.extend(was.clone());
    let args = serde_json::json!({ "shape": body.to_string(), "paragraphs": more });
    tool(window, &shown, "set_slide_text", args, cx);
    assert!(editing(&shown, cx));
    type_in(window, "尾", cx);
    let now = texts(cx);
    assert_eq!(now.len(), was.len() + 2);
    assert_eq!(*now.last().unwrap(), format!("{}尾", was.last().unwrap()));
    // Its words gone, what is typed goes nowhere.
    let args = serde_json::json!({ "shape": body.to_string(), "paragraphs": ["别的"] });
    tool(window, &shown, "set_slide_text", args, cx);
    assert!(!editing(&shown, cx));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn what_a_tool_changes_while_the_file_is_saved_to_close_is_saved_too(
    cx: &mut TestAppContext,
) {
    let (dir, window, shown) = sample_window("closing", cx).await;
    let path = dir.join("最后.knp");
    cx.update_window(window, |_, window, cx| {
        shown.update(cx, |this, cx| {
            let file = super::SlidesFile {
                path: path.clone(),
                format: PresentationFormat::Native,
                dropped: Vec::new(),
                stamp: None,
            };
            this.write_now(file, None, true, window, cx);
            let slide = this.presentation.slides()[0].id;
            std::rc::Rc::make_mut(&mut this.presentation)
                .edit(kernova_slides::Origin::Mcp, |tx| {
                    tx.set_notes(slide, "赶上了")
                })
                .map(|((), transaction)| this.history.record(transaction))
                .expect("made");
        });
    })
    .expect("window is open");
    cx.run_until_parked();
    let saved = kernova_format::presentation::open(&path).expect("saved").1;
    assert_eq!(saved.presentation.slides()[0].notes, "赶上了");
    assert!(cx.update_window(window, |_, _, _| ()).is_err(), "closed");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn an_input_method_selection_and_formatting_change_the_text(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler as _;
    let (dir, window, shown) = sample_window("format", cx).await;
    click_label(window, "幻灯片 2：今年做了什么", cx);
    focus_slide(window, &shown, cx);
    click_at(window, middle_of(&shown, PlaceholderKind::Object, cx), cx);
    assert!(editing(&shown, cx));
    press(window, "ctrl-home", cx);
    // An input method composes "xin" in place, then puts in 新.
    act(window, &shown, cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "xin", Some(3..3), window, cx);
    });
    act(window, &shown, cx, |this, window, cx| {
        assert_eq!(this.marked_text_range(window, cx), Some(0..3));
    });
    assert!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx)[0]
            .0
            .starts_with("xin文档")
    );
    act(window, &shown, cx, |this, window, cx| {
        this.replace_text_in_range(None, "新", window, cx);
    });
    let body = paragraphs_of(&shown, PlaceholderKind::Object, cx);
    assert_eq!(body[0].0, "新文档：Word 常用的功能都能用");
    // Home, then Shift+End selects the line; Ctrl+B makes it bold and
    // nothing else; 加粗 shows it.
    press(window, "home", cx);
    press(window, "shift-end", cx);
    press(window, "ctrl-c", cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("新文档：Word 常用的功能都能用".to_owned())
    );
    press(window, "ctrl-b", cx);
    let (id, _) = placeholder(&shown, PlaceholderKind::Object, cx);
    let bold = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| -> Vec<bool> {
        cx.update(|cx| {
            let this = shown.read(cx);
            let text = this.presentation.slides()[this.current]
                .shape(id)
                .and_then(|shape| shape.text())
                .cloned()
                .unwrap_or_default();
            text.paragraphs
                .iter()
                .map(|p| p.runs.iter().all(|run| run.format.bold == Some(true)))
                .collect()
        })
    };
    assert_eq!(bold(&shown, cx), vec![true, false, false, false, false]);
    cx.update(|cx| assert_eq!(shown.read(cx).current_format().0.bold, Some(true)));
    // Ctrl+X cuts the line, Ctrl+V puts it back.
    press(window, "ctrl-x", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx)[0].0,
        "页眉页脚、目录、批注和修订"
    );
    press(window, "ctrl-v", cx);
    assert_eq!(
        paragraphs_of(&shown, PlaceholderKind::Object, cx)[0].0,
        "新文档：Word 常用的功能都能用"
    );
    // With the body selected and no text edited, 居中 and 增大字号 change
    // all its text.
    press(window, "escape", cx);
    click_id(window, "align-centre", cx);
    click_id(window, "grow-font", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        let text = this.presentation.slides()[this.current]
            .shape(id)
            .and_then(|shape| shape.text())
            .cloned()
            .unwrap_or_default();
        assert!(
            text.paragraphs
                .iter()
                .all(|p| p.alignment == Some(kernova_slides::Alignment::Center))
        );
        assert!(
            text.runs().all(|run| run.format.size.is_some()),
            "增大字号 sizes every run"
        );
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn text_too_long_for_a_placeholder_shrinks_to_fit(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("shrink", cx).await;
    click_label(window, "幻灯片 2：今年做了什么", cx);
    focus_slide(window, &shown, cx);
    let (id, frame) = placeholder(&shown, PlaceholderKind::Object, cx);
    click_at(window, middle_of(&shown, PlaceholderKind::Object, cx), cx);
    press(window, "ctrl-end", cx);
    for line in 0..12 {
        press(window, "enter", cx);
        type_in(
            window,
            &format!("多出来的第 {line} 行，放不下的时候缩小"),
            cx,
        );
    }
    let height = cx
        .update_window(window, |_, window, cx| {
            let this = shown.read(cx);
            kernova_editor::slide_view::shape_text(
                &this.presentation,
                this.current,
                id,
                &this.fonts,
                1.0,
                window,
            )
            .map(|text| text.height())
        })
        .expect("window is open")
        .expect("the body's text");
    assert!(
        height <= pt(frame.height) + 0.5,
        "the text, {height} points tall, fits the body's {} points",
        pt(frame.height)
    );
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 5 步: 插入 ------------------------------------------------------------

use super::insert::{DateKind, Footers, Placing, SHAPES};

fn shape_kinds(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .map(|shape| match &shape.kind {
                kernova_slides::ShapeKind::Geometry(geometry) if geometry.text_box => {
                    "text box".to_owned()
                }
                kernova_slides::ShapeKind::Geometry(geometry) => geometry.preset.clone(),
                kernova_slides::ShapeKind::Picture(_) => "picture".to_owned(),
                kernova_slides::ShapeKind::Table(table) => {
                    format!("table {}x{}", table.rows.len(), table.columns.len())
                }
            })
            .collect()
    })
}

fn last_frame(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Frame {
    cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .last()
            .map(|shape| shape.frame)
            .expect("a shape")
    })
}

#[gpui_kit::test]
async fn shapes_and_text_boxes_are_drawn_with_the_pointer(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("draw", cx).await;
    let before = shape_kinds(&shown, cx).len();
    // 形状's 箭头：右, dragged out from (100, 400) to (300, 480).
    let arrow = SHAPES
        .iter()
        .flat_map(|(_, choices)| choices.iter())
        .find(|choice| choice.preset == "rightArrow")
        .copied()
        .expect("the right arrow");
    act(window, &shown, cx, |this, window, cx| {
        this.start_placing(Placing::Shape(arrow), window, cx)
    });
    let from = on_slide(&shown, 100.0, 400.0, cx);
    let to = on_slide(&shown, 300.0, 480.0, cx);
    let middle = on_slide(&shown, 200.0, 440.0, cx);
    drag_through(window, from, &[middle, to], cx);
    let kinds = shape_kinds(&shown, cx);
    assert_eq!(kinds.len(), before + 1);
    assert_eq!(kinds.last().map(String::as_str), Some("rightArrow"));
    let frame = last_frame(&shown, cx);
    assert!((pt(frame.x) - 100.0).abs() < 1.0 && (pt(frame.width) - 200.0).abs() < 1.0);
    assert!((pt(frame.height) - 80.0).abs() < 1.0);
    assert_eq!(selected(&shown, cx).len(), 1, "the new shape is selected");
    cx.update(|cx| assert!(shown.read(cx).placing().is_none(), "one shape a pick"));
    // Text typed in it is white on its blue, centred in its middle.
    press(window, "enter", cx);
    type_in(window, "下一步", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        let shape = this.presentation.slides()[this.current]
            .shapes
            .last()
            .expect("the arrow");
        let text = shape.text().expect("its text");
        assert_eq!(text.anchor, Some(kernova_slides::VerticalAnchor::Middle));
        let paragraph = &text.paragraphs[0];
        assert_eq!(paragraph.alignment, Some(kernova_slides::Alignment::Center));
        assert_eq!(paragraph.runs[0].text, "下一步");
        // The text keeps no colour, so it can be read on any fill.
        assert_eq!(paragraph.runs[0].format.color, None);
        let ink = shape.text_color(this.presentation.theme());
        assert_eq!(ink.map(Color::to_hex).as_deref(), Some("FFFFFF"));
    });
    press(window, "escape", cx);
    // 文本框, clicked: four inches wide, with the caret in it.
    act(window, &shown, cx, |this, window, cx| {
        this.start_placing(Placing::TextBox, window, cx)
    });
    click_at(window, on_slide(&shown, 500.0, 420.0, cx), cx);
    assert_eq!(
        shape_kinds(&shown, cx).last().map(String::as_str),
        Some("text box")
    );
    assert!((pt(last_frame(&shown, cx).width) - 288.0).abs() < 1.0);
    assert!(editing(&shown, cx));
    type_in(window, "新的文本框", cx);
    let text = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .last()
            .map(|shape| shape.plain_text())
    });
    assert_eq!(text.as_deref(), Some("新的文本框"));
    // Esc stops a pick before anything is drawn.
    press(window, "escape", cx);
    act(window, &shown, cx, |this, window, cx| {
        this.start_placing(Placing::TextBox, window, cx)
    });
    press(window, "escape", cx);
    cx.update(|cx| assert!(shown.read(cx).placing().is_none()));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_dark_theme_gives_new_tables_a_dark_style(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("dark-tables", cx).await;
    focus_slide(window, &shown, cx);
    let styles = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let this = shown.read(cx);
            this.presentation.slides()[this.current]
                .shapes
                .iter()
                .filter_map(|shape| match &shape.kind {
                    kernova_slides::ShapeKind::Table(table) => table.style.clone(),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(2, 2, window, cx)
    });
    let light = kernova_slides::DEFAULT_TABLE_STYLE.to_owned();
    assert_eq!(styles(&shown, cx), vec![light.clone()]);
    // 夜空: the table there keeps its style; a new one is dark, in the same
    // step as the table.
    let night = super::themes::gallery()
        .into_iter()
        .find(|(name, _)| *name == "夜空")
        .map(|(_, theme)| theme)
        .expect("夜空");
    act(window, &shown, cx, |this, window, cx| {
        this.apply_theme(night, window, cx)
    });
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(2, 2, window, cx)
    });
    let dark = kernova_slides::DARK_TABLE_STYLE.to_owned();
    assert_eq!(styles(&shown, cx), vec![light.clone(), dark]);
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert_eq!(styles(&shown, cx), vec![light]);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn tables_and_pictures_go_in_the_empty_placeholder_or_the_middle(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("insert", cx).await;
    focus_slide(window, &shown, cx);
    // A title and content slide, nothing selected: the table fills its
    // empty content placeholder, as in PowerPoint; a second, with no empty
    // placeholder left, goes in the slide's middle.
    press(window, "ctrl-m", cx);
    let (_, content) = placeholder(&shown, PlaceholderKind::Object, cx);
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(3, 4, window, cx)
    });
    let filled = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .any(|shape| {
                shape.placeholder.is_some()
                    && matches!(shape.kind, kernova_slides::ShapeKind::Table(_))
            })
    });
    assert!(filled, "the content placeholder is the table now");
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(3, 4, window, cx)
    });
    assert_eq!(
        shape_kinds(&shown, cx).last().map(String::as_str),
        Some("table 3x4")
    );
    let (width, height) = cx.update(|cx| slide_points_of(&shown, cx));
    let frame = last_frame(&shown, cx);
    assert_ne!(frame.x, content.x);
    assert!((pt(frame.x) + pt(frame.width) / 2.0 - width / 2.0).abs() < 1.0);
    assert!((pt(frame.y) + pt(frame.height) / 2.0 - height / 2.0).abs() < 1.0);
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    // With the empty content placeholder selected, the table takes its
    // place, as wide as it.
    let (id, content) = placeholder(&shown, PlaceholderKind::Object, cx);
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(vec![id], cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(2, 2, window, cx)
    });
    let kinds = shape_kinds(&shown, cx);
    assert!(kinds.contains(&"table 2x2".to_owned()));
    let frame = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .find(|shape| {
                shape
                    .placeholder
                    .is_some_and(|p| p.kind == PlaceholderKind::Object)
            })
            .map(|shape| {
                (
                    shape.frame,
                    matches!(shape.kind, kernova_slides::ShapeKind::Table(_)),
                )
            })
    });
    let (frame, is_table) = frame.expect("the placeholder");
    assert!(is_table, "the placeholder is the table now");
    assert_eq!((frame.x, frame.width), (content.x, content.width));
    // Undone in one step, the empty placeholder is back.
    press(window, "ctrl-z", cx);
    assert!(placeholder(&shown, PlaceholderKind::Object, cx).0 == id);
    // A picture goes into the placeholder selected, as large as fits it.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(vec![id], cx)
    });
    let bytes = gradient().bytes.to_vec();
    act(window, &shown, cx, |this, window, cx| {
        this.insert_picture_bytes(bytes.clone(), window, cx)
    });
    let picture = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .find(|shape| matches!(shape.kind, kernova_slides::ShapeKind::Picture(_)))
            .map(|shape| (shape.frame, shape.placeholder))
    });
    let (frame, holder) = picture.expect("a picture");
    assert!(holder.is_some(), "it is the placeholder now");
    assert!(frame.width <= content.width && frame.height <= content.height);
    assert!(frame.height == content.height || frame.width == content.width);
    // Without a placeholder it goes in the slide's middle; a file that is
    // no picture is told, and nothing changes.
    press(window, "ctrl-z", cx);
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    let count = shape_kinds(&shown, cx).len();
    act(window, &shown, cx, |this, window, cx| {
        this.insert_picture_bytes(b"not a picture".to_vec(), window, cx)
    });
    assert_eq!(shape_kinds(&shown, cx).len(), count);
    let _ = std::fs::remove_dir_all(dir);
}

fn slide_points_of(shown: &Entity<PresentationWindow>, cx: &mut gpui_kit::App) -> (f32, f32) {
    kernova_editor::slide_view::slide_points(&shown.read(cx).presentation)
}

#[gpui_kit::test]
async fn footers_go_on_every_slide_but_the_title_and_come_off_again(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("footers", cx).await;
    let footers = Footers {
        date: Some(DateKind::Fixed("2027 年 1 月".into())),
        number: true,
        footer: Some("产品组".into()),
        not_on_title: true,
    };
    act(window, &shown, cx, |this, window, cx| {
        this.apply_footers(&footers, true, window, cx)
    });
    let kinds = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            shown
                .read(cx)
                .presentation
                .slides()
                .iter()
                .map(|slide| {
                    slide
                        .shapes
                        .iter()
                        .filter_map(|shape| shape.placeholder)
                        .filter(|p| {
                            matches!(
                                p.kind,
                                PlaceholderKind::Date
                                    | PlaceholderKind::Footer
                                    | PlaceholderKind::SlideNumber
                            )
                        })
                        .count()
                })
                .collect::<Vec<_>>()
        })
    };
    let counts = kinds(&shown, cx);
    assert_eq!(counts[0], 0, "not on the title slide");
    assert!(counts[1..].iter().all(|count| *count == 3), "{counts:?}");
    // The number is a field, which shows each slide's own number.
    cx.update(|cx| {
        let slide = &shown.read(cx).presentation.slides()[1];
        let number = slide
            .shapes
            .iter()
            .find(|shape| {
                shape
                    .placeholder
                    .is_some_and(|p| p.kind == PlaceholderKind::SlideNumber)
            })
            .and_then(|shape| shape.text())
            .and_then(|text| text.runs().next().and_then(|run| run.field.clone()));
        assert_eq!(number.as_deref(), Some("slidenum"));
    });
    // PowerPoint's file keeps them: the date, footer and number
    // placeholders, the number still a field, and the shapes 插入 drew.
    let saved = dir.join("页脚.pptx");
    cx.update(|cx| {
        kernova_format::presentation::save(
            &saved,
            PresentationFormat::Pptx,
            &shown.read(cx).presentation,
        )
    })
    .expect("save as pptx");
    let (_, read) = kernova_format::presentation::open(&saved).expect("open the pptx");
    let slide = &read.presentation.slides()[1];
    let read_kinds: Vec<PlaceholderKind> = slide
        .shapes
        .iter()
        .filter_map(|shape| shape.placeholder.map(|p| p.kind))
        .collect();
    for kind in [
        PlaceholderKind::Date,
        PlaceholderKind::Footer,
        PlaceholderKind::SlideNumber,
    ] {
        assert!(read_kinds.contains(&kind), "{kind:?} in {read_kinds:?}");
    }
    let field = slide
        .shapes
        .iter()
        .find(|shape| {
            shape
                .placeholder
                .is_some_and(|p| p.kind == PlaceholderKind::SlideNumber)
        })
        .and_then(|shape| shape.text())
        .and_then(|text| text.runs().find_map(|run| run.field.clone()));
    assert_eq!(field.as_deref(), Some("slidenum"));
    // All of it is one step back.
    press(window, "ctrl-z", cx);
    assert!(kinds(&shown, cx).iter().all(|count| *count == 0));
    press(window, "ctrl-y", cx);
    // Turned off on this slide only, they go from it alone.
    click_label(window, "幻灯片 3：三条产品线", cx);
    let off = Footers {
        date: None,
        number: false,
        footer: None,
        not_on_title: true,
    };
    act(window, &shown, cx, |this, window, cx| {
        this.apply_footers(&off, false, window, cx)
    });
    let counts = kinds(&shown, cx);
    assert_eq!(counts[2], 0);
    assert_eq!(counts[1], 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_link_goes_on_the_text_selected(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("link", cx).await;
    click_label(window, "幻灯片 2：今年做了什么", cx);
    focus_slide(window, &shown, cx);
    click_at(window, middle_of(&shown, PlaceholderKind::Object, cx), cx);
    press(window, "ctrl-home", cx);
    for _ in 0..2 {
        press(window, "shift-right", cx);
    }
    act(window, &shown, cx, |this, window, cx| {
        assert_eq!(this.link_draft(), (Some("文档".to_owned()), None));
        this.set_text_link(None, Some("https://kernova.dev".into()), window, cx)
    });
    let links = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        let (id, _) = placeholder(shown, PlaceholderKind::Object, cx);
        cx.update(|cx| {
            let this = shown.read(cx);
            this.presentation.slides()[this.current]
                .shape(id)
                .and_then(|shape| shape.text())
                .map(|text| {
                    text.runs()
                        .filter(|run| run.format.link.is_some())
                        .map(|run| run.text.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    assert_eq!(links(&shown, cx), vec!["文档".to_owned()]);
    act(window, &shown, cx, |this, _, _| {
        assert_eq!(this.link_draft().1.as_deref(), Some("https://kernova.dev"));
    });
    // At the caret a link goes in as its text; and it comes off again.
    press(window, "end", cx);
    act(window, &shown, cx, |this, window, cx| {
        this.set_text_link(
            Some("官网".into()),
            Some("https://kernova.dev".into()),
            window,
            cx,
        )
    });
    assert_eq!(
        links(&shown, cx),
        vec!["文档".to_owned(), "官网".to_owned()]
    );
    press(window, "ctrl-home", cx);
    press(window, "shift-right", cx);
    press(window, "shift-right", cx);
    act(window, &shown, cx, |this, window, cx| {
        this.set_text_link(None, None, window, cx)
    });
    assert_eq!(links(&shown, cx), vec!["官网".to_owned()]);
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 文件: the backstage ------------------------------------------------------

/// How many windows show a `T`.
fn count_windows<T: 'static>(cx: &mut TestAppContext) -> usize {
    let roots: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<gpui_kit::base::Root>()?.root(cx).ok())
        .collect();
    cx.update(|cx| {
        roots
            .iter()
            .filter(|root| root.read(cx).view().clone().downcast::<T>().is_ok())
            .count()
    })
}

#[gpui_kit::test]
async fn the_file_tab_shows_new_and_open_and_escape_goes_back(cx: &mut TestAppContext) {
    let dir = folder("backstage", cx);
    let plan = write_sample(&dir, "规划.knp", PresentationFormat::Native);
    let gone = dir.join("不见了.kns");
    cx.update(|cx| {
        crate::state::update(cx, |state| {
            state.recent.add(&gone);
            state.recent.add(&plan);
        })
    });
    let (window, shown) = open_slides(cx).await;
    click_id(window, "ribbon-tab-file", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("backstage").is_some());
        for item in [
            "backstage-new",
            "backstage-open",
            "backstage-save",
            "backstage-save-as",
            "backstage-close",
        ] {
            assert!(window.try_find(item).is_some(), "no {item}");
        }
        // It covers the ribbon, the slides and the status bar.
        assert!(window.try_find("ribbon-group-clipboard").is_none());
        assert_eq!(window.find("backstage-open").selected(), Some(true));
    })
    .expect("window is open");
    // Escape goes back to the slides, with the focus there.
    press(window, "escape", cx);
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("backstage").is_none());
        assert!(window.try_find("ribbon-group-clipboard").is_some());
        assert!(shown.read(cx).focus.is_focused(window));
    })
    .expect("window is open");
    // Ctrl+O opens it at 打开: 浏览 and the files used lately.
    press(window, "ctrl-o", cx);
    let folder = dir.display().to_string();
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("backstage-open").selected(), Some(true));
        assert!(window.try_find("browse").is_some());
        let first = window
            .find_by_label(&format!("规划.knp，{folder}"))
            .bounds();
        let second = window
            .find_by_label(&format!("不见了.kns，{folder}，找不到文件"))
            .bounds();
        assert!(first.origin.y < second.origin.y);
    })
    .expect("window is open");
    // A file that is gone stays listed and opens nothing.
    let windows = cx.windows().len();
    click_label(window, &format!("不见了.kns，{folder}，找不到文件"), cx);
    assert_eq!(cx.windows().len(), windows);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("backstage").is_some())
    })
    .expect("window is open");
    // 新建 makes a blank presentation, document or workbook, each in a
    // window of its own.
    click_id(window, "backstage-new", cx);
    cx.update_window(window, |_, window, _| {
        for id in ["new-blank", "new-workbook", "new-presentation"] {
            assert!(window.try_find(id).is_some(), "no {id}");
        }
    })
    .expect("window is open");
    let books = count_windows::<crate::workbook::WorkbookWindow>(cx);
    click_id(window, "new-workbook", cx);
    for window in cx.windows() {
        settle(window, cx);
    }
    assert_eq!(
        count_windows::<crate::workbook::WorkbookWindow>(cx),
        books + 1
    );
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("backstage").is_none())
    })
    .expect("window is open");
    // Ctrl+F12 is 浏览, which asks for a file at once.
    assert!(!cx.did_prompt_for_paths());
    press(window, "ctrl-f12", cx);
    assert!(cx.did_prompt_for_paths());
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 6 步: 设计 ------------------------------------------------------------

/// Every shape of the presentation, slide by slide: its frame, and the
/// size of its first run, if it has text.
fn every_shape(
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) -> Vec<(String, Frame, Option<f32>)> {
    cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .slides()
            .iter()
            .flat_map(|slide| slide.shapes.iter())
            .map(|shape| {
                let size = shape
                    .text()
                    .and_then(|text| text.paragraphs.first())
                    .and_then(|paragraph| paragraph.runs.first())
                    .and_then(|run| run.format.size);
                (shape.plain_text(), shape.frame, size)
            })
            .collect()
    })
}

fn slide_size(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> SlideSize {
    cx.update(|cx| shown.read(cx).presentation.slide_size())
}

fn pick_slide_size(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    click_id(window, "slide-size", cx);
    click_label(window, label, cx);
}

#[gpui_kit::test]
async fn a_new_slide_size_scales_the_content_as_asked_in_one_step(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("slide-size", cx).await;
    click_id(window, "ribbon-tab-design", cx);
    let before = every_shape(&shown, cx);
    let (wide, standard) = (SlideSize::WIDESCREEN, SlideSize::STANDARD);
    let named = |shapes: &[(String, Frame, Option<f32>)], text: &str| {
        shapes
            .iter()
            .find(|(each, _, _)| each == text)
            .cloned()
            .unwrap_or_else(|| panic!("a shape holding {text:?}"))
    };
    // To 4:3, 确保适合: three quarters as large, in the middle top to
    // bottom; sizes of the master's (the title's 44) and the shape's own
    // (the box's 28) alike.
    pick_slide_size(window, "标准 (4:3), 25.4 × 19.05 厘米", cx);
    click_id(window, answer(0), cx);
    assert_eq!(slide_size(&shown, cx), standard);
    // The slide has the focus back, for its keys.
    cx.update_window(window, |_, window, cx| {
        assert!(shown.read(cx).focus.is_focused(window))
    })
    .expect("window is open");
    let after = every_shape(&shown, cx);
    let dy = (standard.height as f64 - wide.height as f64 * 0.75) / 2.0;
    for text in ["文档", "三条产品线"] {
        let (_, old, _) = named(&before, text);
        let (_, new, _) = named(&after, text);
        assert_eq!(new.x, (old.x as f64 * 0.75).round() as i64, "{text}");
        assert_eq!(new.y, (old.y as f64 * 0.75 + dy).round() as i64, "{text}");
        assert_eq!(
            new.width,
            (old.width as f64 * 0.75).round() as i64,
            "{text}"
        );
    }
    assert_eq!(named(&after, "文档").2, Some(21.0));
    assert_eq!(named(&after, "三条产品线").2, Some(33.0));
    let table = cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .slides()
            .iter()
            .flat_map(|slide| slide.shapes.iter())
            .find_map(|shape| match &shape.kind {
                ShapeKind::Table(table) => Some((shape.frame, table.clone())),
                _ => None,
            })
            .expect("the sample's table")
    });
    assert_eq!(table.1.columns, vec![1_828_800; 4]);
    assert_eq!(table.0.width, 4 * 1_828_800);
    // One step to undo.
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert_eq!(slide_size(&shown, cx), wide);
    assert_eq!(every_shape(&shown, cx), before);
    // 最大化 keeps the size and cuts as much off each side; 取消 changes
    // nothing.
    pick_slide_size(window, "标准 (4:3), 25.4 × 19.05 厘米", cx);
    click_id(window, answer(2), cx);
    assert_eq!(slide_size(&shown, cx), wide);
    pick_slide_size(window, "标准 (4:3), 25.4 × 19.05 厘米", cx);
    click_id(window, answer(1), cx);
    let after = every_shape(&shown, cx);
    let (_, old, old_size) = named(&before, "文档");
    let (_, new, new_size) = named(&after, "文档");
    let dx = (standard.width - wide.width) / 2;
    assert_eq!((new.x, new.y, new.width), (old.x + dx, old.y, old.width));
    assert_eq!(new_size, old_size);
    // Back to 16:9 the content fits as it is, so nothing is asked.
    pick_slide_size(window, "宽屏 (16:9), 33.87 × 19.05 厘米", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find(answer(0)).is_none(), "no question")
    })
    .expect("window is open");
    assert_eq!(slide_size(&shown, cx), wide);
    assert_eq!(named(&every_shape(&shown, cx), "文档").1, old);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_slide_size_of_ones_own_is_typed_or_turned(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("custom-size", cx).await;
    click_id(window, "ribbon-tab-design", cx);
    pick_slide_size(window, "自定义幻灯片大小…", cx);
    // 纵向 turns the widescreen slide on its side, its sides kept exact.
    click_label(window, "纵向", cx);
    click_id(window, "apply-slide-size", cx);
    click_id(window, answer(0), cx);
    assert_eq!(
        slide_size(&shown, cx),
        SlideSize {
            width: SlideSize::WIDESCREEN.height,
            height: SlideSize::WIDESCREEN.width,
        }
    );
    // A side too short is refused, and the dialog stays.
    let turned = slide_size(&shown, cx);
    pick_slide_size(window, "自定义幻灯片大小…", cx);
    click_label(window, "宽度（厘米）", cx);
    press(window, "ctrl-a", cx);
    type_in(window, "1", cx);
    click_id(window, "apply-slide-size", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("apply-slide-size").is_some());
    })
    .expect("window is open");
    assert_eq!(slide_size(&shown, cx), turned);
    // 20 by 40 centimetres is no preset; larger both ways, the content
    // fits as it is, so nothing is asked.
    click_label(window, "宽度（厘米）", cx);
    press(window, "ctrl-a", cx);
    type_in(window, "20", cx);
    click_label(window, "高度（厘米）", cx);
    press(window, "ctrl-a", cx);
    type_in(window, "40 厘米", cx);
    click_id(window, "apply-slide-size", cx);
    assert_eq!(
        slide_size(&shown, cx),
        SlideSize {
            width: 7_200_000,
            height: 14_400_000,
        }
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn backgrounds_go_on_the_chosen_slides_then_on_all_and_come_off(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("background", cx).await;
    let backgrounds = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            shown
                .read(cx)
                .presentation
                .slides()
                .iter()
                .map(|slide| slide.background.clone())
                .collect::<Vec<_>>()
        })
    };
    let count = backgrounds(&shown, cx).len();
    click_id(window, "ribbon-tab-design", cx);
    // 重置背景 has nothing to do yet.
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("background-reset").disabled(), Some(true));
    })
    .expect("window is open");
    // The light blue of the standard colours goes on the slide shown.
    click_id(window, "format-background", cx);
    let grid = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from("background-colour-menu"),
        "standard",
    ));
    click_id(
        window,
        gpui_kit::ElementId::from((grid, gpui_kit::SharedString::from("swatch-6"))),
        cx,
    );
    let blue = Some(Color::rgb(0x00, 0xB0, 0xF0).into());
    let mut expected = vec![None; count];
    expected[0] = blue.clone();
    assert_eq!(backgrounds(&shown, cx), expected);
    // 全部应用 gives every slide this one's; 重置背景 takes it off the
    // chosen slide; each one step to undo.
    press(window, "escape", cx);
    click_id(window, "background-apply-all", cx);
    assert_eq!(backgrounds(&shown, cx), vec![blue.clone(); count]);
    click_id(window, "background-reset", cx);
    expected = vec![blue.clone(); count];
    expected[0] = None;
    assert_eq!(backgrounds(&shown, cx), expected);
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert_eq!(backgrounds(&shown, cx), vec![blue.clone(); count]);
    press(window, "ctrl-z", cx);
    let mut first = vec![None; count];
    first[0] = blue;
    assert_eq!(backgrounds(&shown, cx), first);
    // A theme colour, the first accent 40 % lighter, goes on the slide
    // shown as the theme's, and changes with it.
    click_id(window, "format-background", cx);
    let grid =
        gpui_kit::ElementId::from((gpui_kit::ElementId::from("background-colour-menu"), "theme"));
    click_id(
        window,
        gpui_kit::ElementId::from((grid, gpui_kit::SharedString::from("swatch-34"))),
        cx,
    );
    press(window, "escape", cx);
    use kernova_slides::{ThemeColor, ThemeSlot};
    let lighter = Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.4));
    let solid = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        let current = cx.update(|cx| shown.read(cx).current);
        match &backgrounds(shown, cx)[current] {
            Some(kernova_slides::Fill::Solid(color)) => *color,
            other => panic!("not a colour: {other:?}"),
        }
    };
    assert_eq!(solid(&shown, cx), lighter);
    let looked = solid(&shown, cx).to_hex();
    click_id(window, "design-themes-1", cx);
    assert_eq!(solid(&shown, cx), lighter);
    assert_ne!(solid(&shown, cx).to_hex(), looked);
    // The standard orange does not, though it looks like a theme's accent.
    click_id(window, "format-background", cx);
    let grid = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from("background-colour-menu"),
        "standard",
    ));
    click_id(
        window,
        gpui_kit::ElementId::from((grid, gpui_kit::SharedString::from("swatch-2"))),
        cx,
    );
    press(window, "escape", cx);
    for theme in ["design-themes-0", "design-themes-1", "design-themes-2"] {
        click_id(window, theme, cx);
        assert_eq!(solid(&shown, cx), Color::rgb(0xFF, 0xC0, 0));
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 7 步: 放映 ------------------------------------------------------------

use super::show::{Blank, ENDED, Place, SlideShow};

/// The show's window, while it is open.
fn the_show(cx: &mut TestAppContext) -> Option<(AnyWindowHandle, Entity<SlideShow>)> {
    for window in cx.windows() {
        let Some(root) = window
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.root(cx).ok())
        else {
            continue;
        };
        let view = cx.update(|cx| root.read(cx).view().clone().downcast::<SlideShow>().ok());
        if let Some(view) = view {
            return Some((window, view));
        }
    }
    None
}

fn settle_all(cx: &mut TestAppContext) {
    for window in cx.windows() {
        settle(window, cx);
    }
}

/// Presses `keys` in the show, which may close it.
fn press_in_show(show: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(show, |_, window, cx| window.press(keys, cx))
        .expect("the show is open");
    settle_all(cx);
}

fn show_at(show: &Entity<SlideShow>, cx: &mut TestAppContext) -> (Place, Option<Blank>) {
    cx.update(|cx| {
        let show = show.read(cx);
        (show.run.at, show.blank)
    })
}

#[gpui_kit::test]
async fn the_show_pages_through_the_slides_shown_and_ends_where_it_was(cx: &mut TestAppContext) {
    // The sample's six slides, the last one hidden.
    let (dir, window, shown) = sample_window("show", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "f5", cx);
    settle_all(cx);
    let (show, view) = the_show(cx).expect("F5 opens the show");
    assert_eq!(show_at(&view, cx), (Place::Slide(0), None));
    // The pointer hides once still for a while, and shows when it moves.
    cx.executor()
        .advance_clock(super::show::HIDE_POINTER_AFTER + std::time::Duration::from_millis(50));
    settle_all(cx);
    assert!(
        cx.update(|cx| view.read(cx).pointer_hidden),
        "hidden after a while"
    );
    cx.update_window(show, |_, window, cx| {
        window.pointer_move(gpui_kit::point(px(40.), px(40.)), None, cx)
    })
    .expect("the show is open");
    settle(show, cx);
    assert!(
        !cx.update(|cx| view.read(cx).pointer_hidden),
        "shown when it moves"
    );
    for (keys, place) in [("space", 1), ("right", 2), ("enter", 3), ("pagedown", 4)] {
        press(show, keys, cx);
        assert_eq!(show_at(&view, cx).0, Place::Slide(place), "{keys}");
    }
    // The hidden sixth slide is left out: then comes the end.
    press(show, "down", cx);
    assert_eq!(show_at(&view, cx).0, Place::End);
    cx.update_window(show, |_, window, _| {
        assert!(window.try_find("show-ended").is_some(), "{ENDED}")
    })
    .expect("the show is open");
    press(show, "pageup", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(4));
    // B blacks the screen out, and a key brings the same slide back; W
    // whites it out, and W again brings it back.
    press(show, "b", cx);
    assert_eq!(show_at(&view, cx), (Place::Slide(4), Some(Blank::Black)));
    press(show, "space", cx);
    assert_eq!(show_at(&view, cx), (Place::Slide(4), None));
    press(show, "w", cx);
    assert_eq!(show_at(&view, cx).1, Some(Blank::White));
    press(show, "w", cx);
    assert_eq!(show_at(&view, cx).1, None);
    // A number and Enter go to that slide, the hidden one too.
    press(show, "2", cx);
    press(show, "enter", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(1));
    press(show, "6", cx);
    press(show, "enter", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(5));
    press(show, "home", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(0));
    press(show, "end", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(4));
    // Esc ends it; the window shows the slide the show was on.
    press(show, "left", cx);
    press_in_show(show, "escape", cx);
    assert!(the_show(cx).is_none(), "Esc ends the show");
    assert_eq!(place(&shown, cx), (4, 6));
    assert_eq!(chosen(&shown, cx), Some(4));
    // Shift+F5 starts on the slide shown; past the end, a key ends it,
    // and the window is on the last slide shown.
    press(window, "shift-f5", cx);
    settle_all(cx);
    let (show, view) = the_show(cx).expect("Shift+F5 opens the show");
    assert_eq!(show_at(&view, cx).0, Place::Slide(3));
    press(show, "n", cx);
    press(show, "n", cx);
    assert_eq!(show_at(&view, cx).0, Place::End);
    press_in_show(show, "space", cx);
    assert!(the_show(cx).is_none(), "past the end the show is over");
    assert_eq!(place(&shown, cx), (5, 6));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_click_goes_on_but_opens_linked_text(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("show-link", cx).await;
    // The title of the first slide links to Kernova's page.
    let title = cx.update(|cx| shown.read(cx).presentation.slides()[0].shapes[0].id);
    act(window, &shown, cx, |this, window, cx| {
        this.try_edit(window, cx, |tx| {
            tx.update_shape(title, |shape| {
                if let Some(text) = shape.text_mut() {
                    for run in &mut text.paragraphs[0].runs {
                        run.format.link = Some("https://github.com/EggFine/Kernova".into());
                    }
                }
            })
        });
    });
    press(window, "f5", cx);
    settle_all(cx);
    let (show, view) = the_show(cx).expect("the show opens");
    // Where the title's words are drawn on the screen.
    let at = cx
        .update_window(show, |_, window, cx| {
            let this = shown.read(cx);
            let text = kernova_editor::slide_view::shape_text(
                &this.presentation,
                0,
                title,
                &this.fonts,
                kernova_editor::layout::PX_PER_PT,
                window,
            )
            .expect("the title's text");
            let quad = text.highlight((0, 0), (0, 4))[0];
            let (x, y) = ((quad[0].0 + quad[2].0) / 2.0, (quad[0].1 + quad[2].1) / 2.0);
            let drawn = view.read(cx).drawn.get();
            let (width, _) = kernova_editor::slide_view::slide_points(&this.presentation);
            let per_point = f32::from(drawn.size.width) / width;
            gpui_kit::point(
                drawn.origin.x + px(x * per_point),
                drawn.origin.y + px(y * per_point),
            )
        })
        .expect("the show is open");
    click_at(show, at, cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/EggFine/Kernova")
    );
    assert_eq!(
        show_at(&view, cx).0,
        Place::Slide(0),
        "the link, not the next slide"
    );
    // Anywhere else a click goes on.
    let corner = cx.update(|cx| view.read(cx).drawn.get().origin) + gpui_kit::point(px(4.), px(4.));
    click_at(show, corner, cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(1));
    press_in_show(show, "-", cx);
    assert!(the_show(cx).is_none(), "the hyphen ends it too");
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 8 步: 打印 and 导出 ------------------------------------------------

/// The page the preview shows, and how many the choices print.
fn preview_place(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let this = shown.read(cx);
        let count = this.print_preview_pages(cx).map_or(0, |pages| pages.len());
        format!("第 {} 页，共 {count} 页", this.print.preview + 1)
    })
}

fn pdf_text(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("the PDF is written");
    kernova_format::import_pdf(&bytes)
        .expect("it reads back")
        .document
        .plain_text()
}

#[gpui_kit::test]
async fn ctrl_p_prints_the_slides_chosen_as_slides_notes_or_handouts(cx: &mut TestAppContext) {
    let (dir, window, shown) = sample_window("print", cx).await;
    let second = cx.update(|cx| shown.read(cx).presentation.slides()[1].id);
    act(window, &shown, cx, |this, window, cx| {
        this.try_edit(window, cx, |tx| tx.set_notes(second, "先讲文档，再讲表格"));
    });
    press(window, "ctrl-p", cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("backstage-print").selected(), Some(true));
        assert!(window.try_find("print-now").is_some());
    })
    .expect("window is open");
    // Full slides, one to a page, the hidden sixth left out until asked.
    assert_eq!(preview_place(&shown, cx), "第 1 页，共 5 页");
    click_id(window, "print-hidden", cx);
    assert_eq!(preview_place(&shown, cx), "第 1 页，共 6 页");
    click_id(window, "print-preview-next", cx);
    assert_eq!(preview_place(&shown, cx), "第 2 页，共 6 页");
    // Six to a handout: one page.
    click_id(window, "print-layout", cx);
    click_label(window, "讲义：每页 6 张幻灯片", cx);
    assert_eq!(preview_place(&shown, cx), "第 1 页，共 1 页");
    // A range of one's own, typed; a slide that isn't there says so.
    click_label(window, "自定义范围", cx);
    type_in(window, "9", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("print-error").is_some());
        assert_eq!(window.find("print-now").disabled(), Some(true));
    })
    .expect("window is open");
    act(window, &shown, cx, |this, window, cx| {
        let custom = this.print.custom.clone();
        custom.update(cx, |input, cx| input.set_value("2-3", window, cx));
    });
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("print-error").is_none());
    })
    .expect("window is open");
    // 备注页: the notes print under their slide.
    click_id(window, "print-layout", cx);
    click_label(window, "备注页", cx);
    assert_eq!(preview_place(&shown, cx), "第 1 页，共 2 页");
    let pdf = dir.join("规划（备注）.pdf");
    let written = pdf.clone();
    act(window, &shown, cx, move |this, window, cx| {
        this.write_pdf(written, false, window, cx)
    });
    settle(window, cx);
    let text = pdf_text(&pdf);
    assert!(
        text.contains("先讲文档，再讲表格") && text.contains("今年做了什么"),
        "{text}"
    );
    assert!(!text.contains("年度规划"), "slide 1 is outside 2-3: {text}");
    // Writing it goes back to the slides.
    cx.update(|cx| assert!(shown.read(cx).backstage.is_none()));
    // 导出 has the same settings, and an empty pick says why.
    click_id(window, "ribbon-tab-file", cx);
    click_id(window, "backstage-export", cx);
    click_label(window, "当前幻灯片", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("export-pdf").is_some());
        assert!(window.try_find("print-error").is_none());
        // In its own words, beside the same preview.
        assert!(window.try_find("print-preview").is_some());
        assert_eq!(window.find("print-hidden").label(), Some("包含隐藏幻灯片"));
        assert_eq!(window.find("print-layout").label(), Some("每页放什么"));
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 9 步: 视图 and 查找替换 -----------------------------------------------

fn mode(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> super::view::ViewMode {
    cx.update(|cx| shown.read(cx).view.mode)
}

fn chosen_places(shown: &Entity<PresentationWindow>, cx: &mut TestAppContext) -> Vec<usize> {
    cx.update(|cx| {
        let this = shown.read(cx);
        this.chosen_slides(cx)
            .into_iter()
            .filter_map(|id| this.presentation.slide_index(id))
            .collect()
    })
}

#[gpui_kit::test]
async fn the_sorter_picks_moves_and_deletes_slides_and_opens_one(cx: &mut TestAppContext) {
    use super::view::{SorterDrag, ViewMode};
    let (dir, window, shown) = sample_window("sorter", cx).await;
    click_id(window, "ribbon-tab-view", cx);
    click_id(window, "view-sorter", cx);
    assert_eq!(mode(&shown, cx), ViewMode::Sorter);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("slide-sorter").is_some());
        assert!(window.try_find("slide-pane").is_none(), "no pane beside it");
        assert!(window.try_find("notes-pane").is_none());
    })
    .expect("window is open");
    // A click picks one, Shift a run, the arrows move on.
    click_id(window, ("sorter-slide", 1usize), cx);
    hold(window, Modifiers::shift(), cx);
    click_id(window, ("sorter-slide", 3usize), cx);
    hold(window, Modifiers::default(), cx);
    assert_eq!(chosen_places(&shown, cx), vec![1, 2, 3]);
    press(window, "right", cx);
    assert_eq!(chosen_places(&shown, cx), vec![4]);
    press(window, "shift-left", cx);
    assert_eq!(chosen_places(&shown, cx), vec![3, 4]);
    // A drop: the fifth takes the second's place, in one step.
    let titles_before = titles(&shown, cx);
    let fifth = cx.update(|cx| shown.read(cx).presentation.slides()[4].id.0);
    act(window, &shown, cx, move |this, window, cx| {
        this.sorter_drop(&SorterDrag::Single(fifth), 1, window, cx)
    });
    let after = titles(&shown, cx);
    assert_eq!(after[1], titles_before[4]);
    assert_eq!(after[2], titles_before[1]);
    press(window, "ctrl-z", cx);
    assert_eq!(titles(&shown, cx), titles_before);
    // Non-adjacent selections stay in presentation order. A drop onto
    // the selection is inert, and a move is still a single undo step.
    act(window, &shown, cx, |this, window, cx| {
        let slides = this.presentation.slides();
        let (first, third) = (slides[0].id, slides[2].id);
        this.choose_slides(&[third, first], third, cx);
        assert_eq!(this.chosen_slides(cx), [first, third]);
        let drag = SorterDrag::Selection(vec![first.0, third.0].into());
        this.sorter_drop(&drag, 2, window, cx);
        assert_eq!(this.presentation.slides()[0].id, first);
        this.sorter_drop(&drag, 4, window, cx);
    });
    let moved = titles(&shown, cx);
    assert_eq!(moved[3], titles_before[0]);
    assert_eq!(moved[4], titles_before[2]);
    press(window, "ctrl-z", cx);
    assert_eq!(titles(&shown, cx), titles_before);
    press(window, "ctrl-a", cx);
    assert_eq!(chosen_places(&shown, cx), (0..6).collect::<Vec<_>>());
    // Delete deletes the chosen ones.
    click_id(window, ("sorter-slide", 2usize), cx);
    press(window, "delete", cx);
    assert_eq!(cx.update(|cx| shown.read(cx).slide_count()), 5);
    press(window, "ctrl-z", cx);
    assert_eq!(cx.update(|cx| shown.read(cx).slide_count()), 6);
    // Enter opens the one chosen in 普通.
    click_id(window, ("sorter-slide", 3usize), cx);
    press(window, "enter", cx);
    assert_eq!(mode(&shown, cx), ViewMode::Normal);
    assert_eq!(place(&shown, cx).0, 4, "the fourth, counted from one");
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("slide-pane").is_some());
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_notes_page_shows_the_notes_under_the_slide_and_pages(cx: &mut TestAppContext) {
    use super::view::ViewMode;
    let (dir, window, shown) = sample_window("notes-page", cx).await;
    let first = cx.update(|cx| shown.read(cx).presentation.slides()[0].id);
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| tx.set_notes(first, "开场先讲目标"));
        this.sync_notes(cx);
    });
    click_id(window, "ribbon-tab-view", cx);
    click_id(window, "view-notes-page", cx);
    assert_eq!(mode(&shown, cx), ViewMode::NotesPage);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("notes-page").is_some());
        assert!(window.try_find("notes-page-notes").is_some());
        assert!(
            window.try_find("notes-pane").is_none(),
            "the notes are on the page"
        );
    })
    .expect("window is open");
    let held = cx.update(|cx| shown.read(cx).notes.input.read(cx).value().to_string());
    assert_eq!(held, "开场先讲目标");
    // Page Down goes to the next slide's page, and its notes.
    click_id(window, "notes-page-area", cx);
    press(window, "pagedown", cx);
    assert_eq!(place(&shown, cx).0, 2, "the second, counted from one");
    // 100% and back to fitting the window.
    click_id(window, "view-zoom-100", cx);
    assert_eq!(cx.update(|cx| shown.read(cx).view.notes_zoom), Some(100.));
    click_id(window, "fit-notes-page", cx);
    assert_eq!(cx.update(|cx| shown.read(cx).view.notes_zoom), None);
    click_id(window, "status-normal", cx);
    assert_eq!(mode(&shown, cx), ViewMode::Normal);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn guides_show_move_and_take_the_shapes_dragged_to_them(cx: &mut TestAppContext) {
    let (dir, window, shown) = boxes_window("guides", cx).await;
    press(window, "shift-f9", cx);
    press(window, "alt-f9", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert!(this.view.gridlines && this.view.guides);
        let (width, height) = kernova_editor::slide_view::slide_points(&this.presentation);
        assert_eq!(
            this.guides_at(),
            (f64::from(width) / 2.0, f64::from(height) / 2.0)
        );
        assert_eq!(this.guide_items().len(), 2);
    });
    // A press on the upright guide and a drag move it, a tenth of a
    // centimetre at a time; the shapes stay as they were.
    let (x, y) = cx.update(|cx| shown.read(cx).guides_at());
    let on = on_slide(&shown, x as f32, y as f32 - 40.0, cx);
    let before = every_shape(&shown, cx);
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(on, MouseButton::Left, cx);
        window.pointer_move(on + point(px(30.), px(0.)), Some(MouseButton::Left), cx);
        window.pointer_up(on + point(px(30.), px(0.)), MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    let (moved, _) = cx.update(|cx| shown.read(cx).guides_at());
    assert!(moved > x + 1.0, "{moved} after {x}");
    let tenths = moved / (super::view::GRID_STEP / 10.0);
    assert!((tenths - tenths.round()).abs() < 1e-6);
    assert_eq!(every_shape(&shown, cx), before);
    // Off again.
    press(window, "alt-f9", cx);
    cx.update(|cx| assert!(shown.read(cx).guide_items().is_empty()));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn find_goes_through_shapes_tables_and_notes_and_replaces_them(cx: &mut TestAppContext) {
    use super::find::{Place, Query, find_all};
    let (dir, window, shown) = sample_window("find", cx).await;
    let second = cx.update(|cx| shown.read(cx).presentation.slides()[1].id);
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| tx.set_notes(second, "表格部分只演示排序"));
    });
    let query = |text: &str| Query {
        text: text.to_owned(),
        case_sensitive: false,
        whole_word: false,
    };
    let all = cx.update(|cx| find_all(&shown.read(cx).presentation, &query("表格")));
    assert!(
        all.iter()
            .any(|found| matches!(found.place, Place::Shape(_)))
    );
    assert!(all.iter().any(|found| found.place == Place::Notes));
    let count = all.len();
    // Ctrl+H, the words, Enter: the first one, selected in its shape.
    press(window, "ctrl-h", cx);
    act(window, &shown, cx, |this, window, cx| {
        let query = this.find.query.clone();
        query.update(cx, |input, cx| input.set_value("表格", window, cx));
        let replacement = this.find.replacement.clone();
        replacement.update(cx, |input, cx| input.set_value("工作簿", window, cx));
        query.update(cx, |input, cx| input.focus(window, cx));
    });
    press(window, "enter", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        let last = this.find.last.clone().expect("a match is shown");
        assert_eq!(last.place, all[0].place);
        assert_eq!(
            this.presentation.slide_index(last.slide),
            Some(place_of(&all[0], this))
        );
        assert!(this.text.is_some(), "its words are selected in the shape");
    });
    // 替换 changes that one and goes to the next.
    click_id(window, "replace-one", cx);
    let left = cx.update(|cx| find_all(&shown.read(cx).presentation, &query("表格")).len());
    assert_eq!(left, count - 1);
    // 全部替换: the rest, in one step to undo.
    click_id(window, "replace-all", cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        assert!(find_all(&this.presentation, &query("表格")).is_empty());
        assert_eq!(find_all(&this.presentation, &query("工作簿")).len(), count);
        assert_eq!(this.presentation.slides()[1].notes, "工作簿部分只演示排序");
    });
    press(window, "escape", cx);
    cx.update(|cx| assert!(shown.read(cx).find.mode.is_none()));
    press(window, "escape", cx);
    press(window, "ctrl-z", cx);
    let back = cx.update(|cx| find_all(&shown.read(cx).presentation, &query("表格")).len());
    assert_eq!(back, count - 1, "全部替换 undoes in one step");
    let _ = std::fs::remove_dir_all(dir);
}

fn place_of(found: &super::find::Found, this: &PresentationWindow) -> usize {
    this.presentation
        .slide_index(found.slide)
        .unwrap_or(usize::MAX)
}

// ----- 收尾: the nine steps in one go -------------------------------------------

/// What a reopened presentation holds, to hold against what was saved.
fn summary(presentation: &Presentation) -> Vec<String> {
    let mut lines = vec![format!(
        "size {}x{}",
        presentation.slide_size().width,
        presentation.slide_size().height
    )];
    for slide in presentation.slides() {
        let kinds: Vec<String> = slide
            .shapes
            .iter()
            .map(|shape| match &shape.kind {
                kernova_slides::ShapeKind::Table(table) => {
                    format!("table {}x{}", table.rows.len(), table.columns.len())
                }
                kernova_slides::ShapeKind::Picture(_) => "picture".to_owned(),
                kernova_slides::ShapeKind::Geometry(_) => shape
                    .text()
                    .map(|text| text.plain_text())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| "shape".to_owned()),
            })
            .collect();
        lines.push(format!(
            "{} | hidden {} | notes {:?} | background {:?} | {}",
            slide.title().unwrap_or_default(),
            slide.hidden,
            slide.notes,
            slide.background,
            kinds.join(", ")
        ));
    }
    lines
}

#[gpui_kit::test]
async fn a_new_deck_through_the_nine_steps_saves_and_reopens_as_knp_and_pptx(
    cx: &mut TestAppContext,
) {
    use super::insert::Footers;
    use super::view::{SorterDrag, ViewMode};
    let dir = folder("walk", cx);
    let (window, shown) = open_slides(cx).await;
    focus_slide(window, &shown, cx);
    // 1-2: the title slide, two more, words and notes.
    let ids = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let this = shown.read(cx);
            let slide = &this.presentation.slides()[this.current];
            (
                slide.id,
                slide.shapes.iter().map(|s| s.id).collect::<Vec<_>>(),
            )
        })
    };
    let (_, shapes) = ids(&shown, cx);
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| {
            tx.set_text(shapes[0], "Kernova 演示")?;
            tx.set_text(shapes[1], "2027 年计划")
        });
    });
    press(window, "ctrl-m", cx);
    let (goals, shapes) = ids(&shown, cx);
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| {
            tx.set_text(shapes[0], "目标")?;
            tx.set_paragraphs(
                shapes[1],
                vec![
                    paragraph("文档", 0),
                    paragraph("表格", 0),
                    paragraph("排序筛选", 1),
                ],
            )?;
            tx.set_notes(goals, "慢慢讲，留时间提问")
        });
    });
    press(window, "ctrl-m", cx);
    let (numbers, shapes) = ids(&shown, cx);
    // 5: a table into the empty placeholder, a box with words, numbers.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(3, 4, window, cx)
    });
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| {
            tx.set_text(shapes[0], "数字")?;
            tx.add_shape(
                numbers,
                geometry(
                    "rect",
                    inches(7.5, 4.5, 2.0, 1.0),
                    Some(Color::rgb(0x44, 0x72, 0xC4)),
                    "Memo",
                ),
            )
            .map(|_| ())
        });
    });
    let footers = Footers {
        date: None,
        number: true,
        footer: Some("产品组".into()),
        not_on_title: true,
    };
    act(window, &shown, cx, |this, window, cx| {
        this.apply_footers(&footers, true, window, cx)
    });
    // 6: 4:3 with the content fitted, and a background on every slide.
    act(window, &shown, cx, |this, window, cx| {
        this.choose_slide_size(SlideSize::STANDARD, window, cx)
    });
    click_id(window, answer(0), cx);
    let everyone: Vec<_> = cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .slides()
            .iter()
            .map(|s| s.id)
            .collect()
    });
    act(window, &shown, cx, move |this, window, cx| {
        this.set_backgrounds(
            everyone,
            Some(Color::rgb(0xDA, 0xE3, 0xF3).into()),
            window,
            cx,
        )
    });
    // 7: the goals slide hidden from the show.
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, |tx| tx.set_hidden(goals, true));
    });
    // 9: in 幻灯片浏览 the numbers go before the goals; 全部替换 Memo.
    click_id(window, "ribbon-tab-view", cx);
    click_id(window, "view-sorter", cx);
    act(window, &shown, cx, move |this, window, cx| {
        this.sorter_drop(&SorterDrag::Single(numbers.0), 1, window, cx)
    });
    press(window, "enter", cx);
    assert_eq!(mode(&shown, cx), ViewMode::Normal);
    press(window, "ctrl-h", cx);
    act(window, &shown, cx, |this, window, cx| {
        let query = this.find.query.clone();
        query.update(cx, |input, cx| input.set_value("Memo", window, cx));
        let replacement = this.find.replacement.clone();
        replacement.update(cx, |input, cx| input.set_value("Note", window, cx));
    });
    click_id(window, "replace-all", cx);
    press(window, "escape", cx);
    let made = cx.update(|cx| summary(&shown.read(cx).presentation));
    assert_eq!(made.len(), 4, "{made:#?}");
    assert!(made[0].starts_with("size 9144000x6858000"), "{made:#?}");
    assert!(made[2].starts_with("数字 | hidden false"), "{made:#?}");
    assert!(
        made[2].contains("table 3x4") && made[2].contains("Note"),
        "{made:#?}"
    );
    assert!(made[3].starts_with("目标 | hidden true"), "{made:#?}");
    // Saved as .knp and as .pptx, both open again the same.
    let knp = dir.join("演示.knp");
    press(window, "ctrl-s", cx);
    cx.simulate_new_path_selection(|_| Some(knp.clone()));
    settle(window, cx);
    let pptx = dir.join("演示.pptx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(pptx.clone()));
    settle(window, cx);
    for path in [&knp, &pptx] {
        let (again_window, again) = open_slides(cx).await;
        load(again_window, &again, path.clone(), cx);
        let reopened = cx.update(|cx| summary(&again.read(cx).presentation));
        assert_eq!(reopened, made, "{}", path.display());
    }
    if let Some(keep) = std::env::var_os("KERNOVA_WALK_DIR") {
        let keep = PathBuf::from(keep);
        let _ = std::fs::create_dir_all(&keep);
        for path in [&knp, &pptx] {
            let _ = std::fs::copy(path, keep.join(path.file_name().expect("a name")));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The text of each cell of the table `id`, row by row.
fn cells_of(
    shown: &Entity<PresentationWindow>,
    id: ShapeId,
    cx: &mut TestAppContext,
) -> Vec<Vec<String>> {
    cx.update(|cx| {
        let this = shown.read(cx);
        let Some(shape) = this.presentation.shape(id) else {
            return Vec::new();
        };
        let ShapeKind::Table(table) = &shape.kind else {
            return Vec::new();
        };
        table
            .rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| cell.text.plain_text())
                    .collect()
            })
            .collect()
    })
}

fn edited_cell(
    shown: &Entity<PresentationWindow>,
    cx: &mut TestAppContext,
) -> Option<(usize, usize)> {
    cx.update(|cx| {
        shown
            .read(cx)
            .editing_cell()
            .map(|(_, row, column)| (row, column))
    })
}

#[gpui_kit::test]
async fn table_cells_take_typing_tab_arrows_formatting_and_find(cx: &mut TestAppContext) {
    use super::find::{Query, find_all};
    let (dir, window, shown) = sample_window("cells", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(3, 3, window, cx)
    });
    let (id, frame) = cx.update(|cx| {
        let this = shown.read(cx);
        let shape = this.presentation.slides()[this.current]
            .shapes
            .iter()
            .find(|shape| matches!(shape.kind, ShapeKind::Table(_)))
            .expect("the table is on the slide");
        (shape.id, shape.frame)
    });
    // A click in a cell, without a drag, puts the caret in it.
    let cell_centre = |row: f32, column: f32| {
        (
            pt(frame.x) + pt(frame.width) * (column + 0.5) / 3.0,
            pt(frame.y) + pt(frame.height) * (row + 0.5) / 3.0,
        )
    };
    let (x, y) = cell_centre(1.0, 1.0);
    let at = on_slide(&shown, x, y, cx);
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    click_at(window, at, cx);
    assert_eq!(edited_cell(&shown, cx), Some((1, 1)));
    type_in(window, "苹果", cx);
    // Tab goes to the next cell, Shift+Tab back with its text selected,
    // which typing replaces.
    press(window, "tab", cx);
    assert_eq!(edited_cell(&shown, cx), Some((1, 2)));
    type_in(window, "12", cx);
    press(window, "shift-tab", cx);
    assert_eq!(edited_cell(&shown, cx), Some((1, 1)));
    type_in(window, "香蕉", cx);
    assert_eq!(cells_of(&shown, id, cx)[1], ["", "香蕉", "12"]);
    // At the end of a cell's text, Right goes on into the next; Up and
    // Down go to the cells above and below.
    press(window, "right", cx);
    assert_eq!(edited_cell(&shown, cx), Some((1, 2)));
    type_in(window, "x", cx);
    press(window, "up", cx);
    assert_eq!(edited_cell(&shown, cx), Some((0, 2)));
    type_in(window, "价格", cx);
    press(window, "down", cx);
    press(window, "down", cx);
    assert_eq!(edited_cell(&shown, cx), Some((2, 2)));
    press(window, "left", cx);
    assert_eq!(
        edited_cell(&shown, cx),
        Some((2, 1)),
        "Left at the start goes back"
    );
    type_in(window, "z", cx);
    assert_eq!(
        cells_of(&shown, id, cx),
        [["", "", "价格"], ["", "香蕉", "x12"], ["", "z", ""]]
    );
    // Tab in the last cell adds a row, and the table grows by it.
    press(window, "tab", cx);
    press(window, "tab", cx);
    assert_eq!(edited_cell(&shown, cx), Some((3, 0)));
    assert_eq!(cells_of(&shown, id, cx).len(), 4);
    let grown = cx.update(|cx| shown.read(cx).presentation.shape(id).map(|s| s.frame));
    assert!(grown.expect("the table").height > frame.height);
    // A second paragraph in a cell makes its row, and the table, taller.
    let before = grown.expect("the table").height;
    type_in(window, "第一行", cx);
    press(window, "enter", cx);
    type_in(window, "第二行", cx);
    let taller = cx.update(|cx| {
        shown
            .read(cx)
            .presentation
            .shape(id)
            .map(|s| s.frame.height)
    });
    assert!(taller.expect("the table") > before);
    // Formatting goes to the text selected in the cell.
    act(window, &shown, cx, move |this, _, cx| {
        this.start_editing_cell(id, (1, 1), (0, 0), (0, 6), cx)
    });
    press(window, "ctrl-b", cx);
    let bold = cx.update(|cx| {
        let shape = shown.read(cx).presentation.shape(id).cloned();
        let Some(ShapeKind::Table(table)) = shape.map(|s| s.kind) else {
            return false;
        };
        table.rows[1].cells[1]
            .text
            .runs()
            .all(|run| run.format.bold == Some(true))
    });
    assert!(bold, "Ctrl+B makes the cell's text bold");
    cx.update(|cx| {
        let this = shown.read(cx);
        assert!(this.can_format());
        assert_eq!(this.current_format().0.bold, Some(true));
    });
    // Typing undoes a cell's burst at a time.
    press(window, "escape", cx);
    assert!(!editing(&shown, cx));
    // With the table selected, typing goes into its first cell.
    type_in(window, "名称", cx);
    assert_eq!(edited_cell(&shown, cx), Some((0, 0)));
    assert_eq!(cells_of(&shown, id, cx)[0][0], "名称");
    press(window, "escape", cx);
    press(window, "ctrl-z", cx);
    assert_eq!(
        cells_of(&shown, id, cx)[0][0],
        "",
        "one step undoes the burst"
    );
    // Find shows a match in a cell with its words selected there.
    let query = Query {
        text: "香蕉".into(),
        case_sensitive: false,
        whole_word: false,
    };
    let found = cx.update(|cx| find_all(&shown.read(cx).presentation, &query));
    assert_eq!(found.len(), 1);
    act(window, &shown, cx, move |this, window, cx| {
        this.show_found(found[0].clone(), window, cx)
    });
    assert_eq!(edited_cell(&shown, cx), Some((1, 1)));
    cx.update(|cx| {
        assert_eq!(shown.read(cx).selected_text().as_deref(), Some("香蕉"));
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn an_unsaved_presentation_is_copied_and_offered_back_after_a_crash(cx: &mut TestAppContext) {
    use crate::recovery::{Autosave, RecoveryDir};
    let (dir, window, shown) = sample_window("recover", cx).await;
    let recovery = dir.join("recovery");
    let kept = recovery.clone();
    act(window, &shown, cx, move |this, _, _| {
        this.autosave = Autosave::start(Some(RecoveryDir::at(kept)));
    });
    // Nothing changed yet: nothing is copied.
    act(window, &shown, cx, |this, _, cx| this.autosave(cx));
    assert!(RecoveryDir::at(recovery.clone()).orphans().is_empty());
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    act(window, &shown, cx, |this, _, cx| this.autosave(cx));
    let (count, path) = cx.update(|cx| {
        let this = shown.read(cx);
        (
            this.presentation.slides().len(),
            this.file.as_ref().map(|file| file.path.clone()),
        )
    });
    // Kernova ends without closing the window.
    act(window, &shown, cx, |this, _, _| {
        if let Some(autosave) = this.autosave.take() {
            autosave.abandon();
        }
    });
    // The next presentation window offers the copy back, and takes it.
    let (second, other) = open_slides(cx).await;
    let kept = recovery.clone();
    act(second, &other, cx, move |this, window, cx| {
        this.autosave = Autosave::start(Some(RecoveryDir::at(kept)));
        this.offer_recovery(window, cx);
    });
    click_label(second, "恢复", cx);
    cx.update(|cx| {
        let this = other.read(cx);
        assert_eq!(this.presentation.slides().len(), count);
        assert!(this.is_modified(), "a recovered presentation is unsaved");
        assert_eq!(this.file.as_ref().map(|file| file.path.clone()), path);
        assert_eq!(this.display_name(), "规划.knp");
    });
    // Save the draft under a new name, then retire the crash copy.
    let recovered = dir.join("规划（已恢复）.knp");
    press(second, "ctrl-s", cx);
    cx.simulate_new_path_selection(|_| Some(recovered.clone()));
    settle(second, cx);
    assert_eq!(
        kernova_format::presentation::open(&recovered)
            .unwrap()
            .1
            .presentation
            .slides()
            .len(),
        count
    );
    cx.update(|cx| assert!(!other.read(cx).is_modified()));
    act(second, &other, cx, |this, _, cx| this.autosave(cx));
    act(second, &other, cx, |this, _, _| {
        if let Some(autosave) = this.autosave.take() {
            autosave.abandon();
        }
    });
    assert!(RecoveryDir::at(recovery).orphans().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The geometry of the shape `id`: its fill and its line.
fn look_of(
    shown: &Entity<PresentationWindow>,
    id: ShapeId,
    cx: &mut TestAppContext,
) -> (Option<Color>, Option<Outline>) {
    cx.update(
        |cx| match shown.read(cx).presentation.shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Geometry(geometry)) => {
                (geometry.fill.color(), geometry.outline.clone())
            }
            _ => (None, None),
        },
    )
}

#[gpui_kit::test]
async fn shape_format_fills_and_outlines_shapes_lines_and_table_cells(cx: &mut TestAppContext) {
    use super::shape_format::SHAPE_FORMAT;
    use kernova_slides::Dash;
    let (dir, window, shown) = sample_window("shape-format", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    let (rect, line) = cx
        .update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                let slide = this.presentation.slides()[this.current].id;
                let made = this.try_edit(window, cx, |tx| {
                    let rect = tx.add_geometry(slide, "rect", inches(1.0, 1.0, 2.0, 1.0))?;
                    let line = tx.add_geometry(slide, "line", inches(4.0, 1.0, 2.0, 1.0))?;
                    Ok((rect, line))
                });
                made.expect("the shapes are added")
            })
        })
        .expect("window is open");
    // Nothing selected: no 形状格式.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    cx.update(|cx| assert!(!shown.read(cx).shape_format_shown()));
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![rect], cx)
    });
    click_label(window, "形状格式", cx);
    cx.update(|cx| assert_eq!(shown.read(cx).home.tab, SHAPE_FORMAT));
    // 形状填充 → 无填充, then a colour.
    click_id(window, "shape-fill", cx);
    click_label(window, "无填充", cx);
    assert_eq!(look_of(&shown, rect, cx).0, None);
    let red = Color::rgb(0xC0, 0x00, 0x00);
    act(window, &shown, cx, move |this, window, cx| {
        this.fill_shapes(Fill::Solid(red), window, cx)
    });
    assert_eq!(look_of(&shown, rect, cx).0, Some(red));
    // 粗细 and 虚线 change the line; 箭头 is for lines only.
    click_id(window, "shape-weight", cx);
    click_label(window, "3 磅", cx);
    click_id(window, "shape-dash", cx);
    click_label(window, "短划线", cx);
    let outline = look_of(&shown, rect, cx).1.expect("a line");
    assert_eq!((outline.width, outline.dash), (38_100, Dash::Dash));
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("shape-arrows").disabled(), Some(true));
    })
    .expect("window is open");
    // 形状轮廓 → 无轮廓 takes the line away; 粗细 brings one back.
    click_id(window, "shape-outline", cx);
    click_label(window, "无轮廓", cx);
    assert_eq!(look_of(&shown, rect, cx).1, None);
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![line], cx)
    });
    cx.update_window(window, |_, window, _| {
        assert_eq!(
            window.find("shape-fill").disabled(),
            Some(true),
            "a line takes no fill"
        );
    })
    .expect("window is open");
    click_id(window, "shape-arrows", cx);
    click_label(window, "末端箭头", cx);
    let outline = look_of(&shown, line, cx).1.expect("a line");
    assert_eq!(
        (outline.head.kind, outline.tail.kind),
        (LineEndKind::None, LineEndKind::Triangle)
    );
    // In a table, the cell edited, or with none edited, every cell.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    act(window, &shown, cx, |this, window, cx| {
        this.insert_table(2, 2, window, cx)
    });
    let table = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current]
            .shapes
            .iter()
            .find(|shape| matches!(shape.kind, ShapeKind::Table(_)))
            .map(|shape| shape.id)
            .expect("the table")
    });
    let fills = |cx: &mut TestAppContext| -> Vec<Option<Color>> {
        cx.update(
            |cx| match shown.read(cx).presentation.shape(table).map(|s| &s.kind) {
                Some(ShapeKind::Table(table)) => table
                    .rows
                    .iter()
                    .flat_map(|row| &row.cells)
                    .map(|cell| cell.fill.as_ref().and_then(Fill::color))
                    .collect(),
                _ => Vec::new(),
            },
        )
    };
    act(window, &shown, cx, move |this, _, cx| {
        this.start_editing_cell(table, (1, 1), (0, 0), (0, 0), cx)
    });
    let green = Color::rgb(0x00, 0xB0, 0x50);
    act(window, &shown, cx, move |this, window, cx| {
        this.fill_shapes(Fill::Solid(green), window, cx)
    });
    assert_eq!(fills(cx), [None, None, None, Some(green)]);
    act(window, &shown, cx, |this, _, cx| this.stop_editing(cx));
    act(window, &shown, cx, move |this, window, cx| {
        this.fill_shapes(Fill::Solid(red), window, cx)
    });
    assert_eq!(fills(cx), [Some(red); 4]);
    // Its tab goes when the shapes do.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    cx.update(|cx| assert_ne!(shown.read(cx).home.tab, SHAPE_FORMAT));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn shape_format_galleries_give_gradients_patterns_lines_and_effects(cx: &mut TestAppContext) {
    use kernova_slides::{Compound, Effects, Glow, Join, Pattern, Shadow, ThemeSlot};
    let (dir, window, shown) = sample_window("shape-galleries", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    let rect = cx
        .update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                let slide = this.presentation.slides()[this.current].id;
                let made = this.try_edit(window, cx, |tx| {
                    tx.add_geometry(slide, "rect", inches(1.0, 1.0, 2.0, 1.0))
                });
                made.expect("the shape is added")
            })
        })
        .expect("window is open");
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![rect], cx)
    });
    click_label(window, "形状格式", cx);
    let geometry = |cx: &mut TestAppContext| {
        cx.update(
            |cx| match shown.read(cx).presentation.shape(rect).map(|s| &s.kind) {
                Some(ShapeKind::Geometry(geometry)) => geometry.clone(),
                _ => panic!("not a geometry"),
            },
        )
    };
    // 形状填充 → 渐变: 浅色变体 of its accent, which stays the theme's.
    click_id(window, "shape-fill", cx);
    click_label(window, "渐变", cx);
    click_id(window, ("shape-fill-light-variation", 1usize), cx);
    let Fill::Gradient(gradient) = geometry(cx).fill else {
        panic!("no gradient: {:?}", geometry(cx).fill);
    };
    assert_eq!(gradient.angle(), Some(90.0));
    assert!(
        gradient
            .stops
            .iter()
            .all(|stop| { stop.color.theme_color().map(|c| c.slot) == Some(ThemeSlot::Accent1) })
    );
    // 图案: the first of PowerPoint's 48, then its 背景 colour.
    click_label(window, "图案", cx);
    click_id(window, ("shape-fill-pattern", 0usize), cx);
    let Fill::Pattern(pattern) = geometry(cx).fill else {
        panic!("no pattern");
    };
    assert_eq!(pattern.pattern, Pattern::Percent5);

    // 形状轮廓: 由粗到细 and 斜接.
    press(window, "escape", cx);
    click_id(window, "shape-outline", cx);
    click_id(window, ("shape-outline-compound", 2usize), cx);
    click_label(window, "斜接", cx);
    let line = geometry(cx).outline.expect("a line");
    assert_eq!(line.compound, Compound::ThickThin);
    assert!(matches!(line.join, Join::Miter(_)));
    // 渐变线 makes the line's ink a gradient.
    click_label(window, "渐变线", cx);
    click_id(window, ("shape-outline-dark", 0usize), cx);
    assert!(matches!(
        geometry(cx).outline.unwrap().ink,
        Fill::Gradient(_)
    ));

    // 形状效果: 偏移：右下, then 内部 in its place; 发光 beside it.
    press(window, "escape", cx);
    click_id(window, "shape-effects", cx);
    click_id(window, ("shape-shadow", 1usize), cx);
    assert_eq!(geometry(cx).effects.shadow, Some(Shadow::default()));
    click_id(window, "shape-effects", cx);
    click_id(window, ("shape-shadow", 10usize), cx);
    let effects = geometry(cx).effects;
    assert!(effects.shadow.is_none() && effects.inner_shadow.is_some());
    click_id(window, "shape-effects", cx);
    click_label(window, "发光", cx);
    click_id(window, ("shape-glow", 1usize), cx);
    let glow: Option<Glow> = geometry(cx).effects.glow;
    assert_eq!(glow.map(|glow| glow.radius), Some(5 * 12_700));
    assert!(geometry(cx).effects.inner_shadow.is_some());
    // One step undoes each.
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert!(geometry(cx).effects.glow.is_none());
    // 柔化边缘 and 无柔化边缘.
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![rect], cx)
    });
    click_id(window, "shape-effects", cx);
    click_label(window, "柔化边缘", cx);
    click_id(window, ("shape-soft-edge", 3usize), cx);
    assert_eq!(geometry(cx).effects.soft_edge, Some(5 * 12_700));
    click_id(window, "shape-effects", cx);
    click_id(window, ("shape-soft-edge", 0usize), cx);
    assert_eq!(geometry(cx).effects.soft_edge, None);
    assert_ne!(geometry(cx).effects, Effects::default());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn themes_recolour_every_slide_and_backgrounds_take_gradients_and_pictures(
    cx: &mut TestAppContext,
) {
    use kernova_slides::PictureMode;
    let (dir, window, shown) = sample_window("themes", cx).await;
    click_id(window, "ribbon-tab-design", cx);
    let theme = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| shown.read(cx).presentation.theme().clone())
    };
    // The shapes' fills as the theme shows them.
    let fills = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let presentation = &shown.read(cx).presentation;
            let palette = presentation.theme().palette();
            presentation
                .shapes()
                .filter_map(|(_, shape)| match &shape.kind {
                    ShapeKind::Geometry(geometry) => geometry.fill.color(),
                    _ => None,
                })
                .map(|color| color.resolved(&palette).fixed())
                .collect::<Vec<_>>()
        })
    };
    let before = theme(&shown, cx);
    let accent = before.accent1();
    assert!(fills(&shown, cx).contains(&accent));
    // 海洋, the second theme: its accent takes the old one's place.
    click_id(window, "design-themes-1", cx);
    let ocean = theme(&shown, cx);
    assert!(ocean.name.ends_with("海洋"), "{}", ocean.name);
    assert!(!fills(&shown, cx).contains(&accent));
    assert!(fills(&shown, cx).contains(&ocean.accent1()));
    // One step undoes it all.
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert_eq!(theme(&shown, cx), before);
    assert!(fills(&shown, cx).contains(&accent));

    // 设置背景格式's 渐变: a ready-made gradient, then turned to run left to
    // right, on the slide shown.
    let background = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let this = shown.read(cx);
            this.presentation.slides()[this.current].background.clone()
        })
    };
    click_id(window, "format-background", cx);
    click_label(window, "渐变", cx);
    click_id(window, ("background-gradient-preset", 0usize), cx);
    let Some(Fill::Gradient(preset)) = background(&shown, cx) else {
        panic!("no gradient: {:?}", background(&shown, cx));
    };
    assert_eq!(preset.stops.len(), 2);
    // Two near tints of the first accent, which dark text reads on, and
    // which change with the theme.
    use kernova_slides::{ThemeColor, ThemeSlot};
    let lighter = Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.55));
    assert_eq!(preset.stops[1].color, lighter);
    let looks = |theme: &kernova_slides::Theme| lighter.resolved(&theme.palette()).to_hex();
    assert_eq!(preset.stops[1].color.to_hex(), looks(&before));
    click_id(window, "design-themes-1", cx);
    let Some(Fill::Gradient(followed)) = background(&shown, cx) else {
        panic!("no gradient");
    };
    assert_eq!(followed.stops[1].color.to_hex(), looks(&theme(&shown, cx)));
    assert_ne!(looks(&theme(&shown, cx)), looks(&before));
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    click_id(window, "format-background", cx);
    click_label(window, "渐变", cx);
    click_id(window, "background-direction-0", cx);
    let Some(Fill::Gradient(turned)) = background(&shown, cx) else {
        panic!("no gradient");
    };
    assert_eq!(turned.angle(), Some(0.0));
    assert_eq!(turned.stops, preset.stops);

    // 图片: a picture stretched over the slide, then tiled; 设置背景格式
    // opens again on 图片.
    press(window, "escape", cx);
    let bytes = gradient().bytes.to_vec();
    act(window, &shown, cx, |this, window, cx| {
        this.set_background_picture(Ok(bytes), window, cx)
    });
    let Some(Fill::Picture(picture)) = background(&shown, cx) else {
        panic!("no picture");
    };
    assert_eq!(picture.mode, PictureMode::default());
    click_id(window, "format-background", cx);
    click_label(window, "平铺", cx);
    let Some(Fill::Picture(tiled)) = background(&shown, cx) else {
        panic!("no picture");
    };
    assert_eq!(tiled.mode, PictureMode::tiled());
    assert_eq!(tiled.picture, picture.picture);
    // The picture and the gradient's slide are saved, and come back.
    press(window, "escape", cx);
    focus_slide(window, &shown, cx);
    press(window, "ctrl-s", cx);
    let (_, again) = kernova_format::presentation::open(&dir.join("规划.knp")).expect("read back");
    let _ = std::fs::remove_dir_all(dir);
    let slide = again
        .presentation
        .slides()
        .iter()
        .find(|slide| slide.background.is_some())
        .expect("the slide with its background");
    assert_eq!(slide.background, Some(Fill::Picture(tiled.clone())));
    let image = kernova_slides::ImageId(tiled.picture.0);
    assert!(again.presentation.image(image).is_some());
}

#[gpui_kit::test]
async fn transitions_go_on_the_chosen_slides_and_the_show_plays_them_and_goes_on(
    cx: &mut TestAppContext,
) {
    use kernova_slides::{Advance, Effect, Side, Transition};
    let (dir, window, shown) = sample_window("transitions", cx).await;
    let transitions = |shown: &Entity<PresentationWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            shown
                .read(cx)
                .presentation
                .slides()
                .iter()
                .map(|slide| (slide.transition, slide.advance))
                .collect::<Vec<_>>()
        })
    };
    let count = transitions(&shown, cx).len();
    click_id(window, "ribbon-tab-transitions", cx);
    // 推入 on the first slide, taking PowerPoint's second, from the bottom.
    click_id(window, "transition-gallery-3", cx);
    let pushed = Transition::new(Effect::Push { from: Side::Bottom });
    assert_eq!(pushed.seconds, 1.0);
    assert_eq!(transitions(&shown, cx)[0].0, Some(pushed));
    assert!(
        transitions(&shown, cx)[1..]
            .iter()
            .all(|(t, _)| t.is_none())
    );
    // 效果选项: 自左侧.
    click_id(window, "transition-options", cx);
    click_label(window, "自左侧", cx);
    assert_eq!(
        transitions(&shown, cx)[0].0.map(|t| t.effect),
        Some(Effect::Push { from: Side::Left })
    );
    // 设置自动换片时间, then 应用到全部.
    click_id(window, "transition-after", cx);
    assert_eq!(transitions(&shown, cx)[0].1.after, Some(0.0));
    act(window, &shown, cx, |this, window, cx| {
        this.change_advances(window, cx, |advance| advance.after = Some(2.0))
    });
    click_id(window, "transition-apply-all", cx);
    let all = transitions(&shown, cx);
    let wanted = (
        Some(Transition {
            effect: Effect::Push { from: Side::Left },
            seconds: 1.0,
            other: None,
        }),
        Advance {
            on_click: true,
            after: Some(2.0),
        },
    );
    assert_eq!(all, vec![wanted; count]);
    // 无 takes the first slide's off; each change one step to undo.
    click_id(window, "transition-gallery-0", cx);
    assert_eq!(transitions(&shown, cx)[0].0, None);
    focus_slide(window, &shown, cx);
    press(window, "ctrl-z", cx);
    assert_eq!(transitions(&shown, cx), vec![wanted; count]);

    // The show: the first slide comes on out of black with its push, and
    // goes on by itself once the push and the two seconds are over.
    press(window, "f5", cx);
    settle_all(cx);
    let (show, view) = the_show(cx).expect("F5 opens the show");
    let playing = cx.update(|cx| view.read(cx).playing);
    let playing = playing.expect("the first slide's push plays");
    assert_eq!(playing.from, None);
    assert_eq!(playing.effect, Effect::Push { from: Side::Left });
    cx.update_window(show, |_, window, _| {
        assert!(window.try_find("show-transition").is_some());
    })
    .expect("the show is open");
    // The slide shown and the next are drawn ahead as pictures, for the
    // next transition to move as whole pages.
    let drawn = |cx: &mut TestAppContext| {
        let mut drawn = cx.update(|cx| {
            view.read(cx)
                .pages
                .drawn
                .keys()
                .copied()
                .collect::<Vec<_>>()
        });
        drawn.sort();
        drawn
    };
    cx.executor()
        .advance_clock(std::time::Duration::from_secs_f32(1.1));
    settle_all(cx);
    assert_eq!(drawn(cx), vec![0, 1]);
    let page = cx.update(|cx| view.read(cx).pages.drawn[&1].bitmap.clone());
    let place = cx.update(|cx| view.read(cx).drawn.get());
    let scale = cx
        .update_window(show, |_, window, _| window.scale_factor())
        .unwrap();
    assert_eq!(
        (page.width(), page.height()),
        (
            (f32::from(place.size.width) * scale).round() as u32,
            (f32::from(place.size.height) * scale).round() as u32
        )
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_secs_f32(2.0));
    settle_all(cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(1));
    let playing = cx.update(|cx| view.read(cx).playing);
    assert_eq!(playing.map(|playing| playing.from), Some(Some(0)));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs_f32(1.1));
    settle_all(cx);
    let drawn = drawn(cx);
    assert!(drawn.contains(&1) && drawn.contains(&2), "{drawn:?}");
    // Going back shows the slide at once.
    press(show, "left", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(0));
    assert!(cx.update(|cx| view.read(cx).playing).is_none());
    press_in_show(show, "escape", cx);

    // A slide not to go on with a click waits for the keyboard.
    act(window, &shown, cx, |this, window, cx| {
        this.change_advances(window, cx, |advance| {
            *advance = Advance {
                on_click: false,
                after: None,
            }
        })
    });
    focus_slide(window, &shown, cx);
    press(window, "f5", cx);
    settle_all(cx);
    let (show, view) = the_show(cx).expect("F5 opens the show");
    cx.update_window(show, |_, window, cx| {
        let at = gpui_kit::point(px(300.), px(300.));
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("the show is open");
    settle_all(cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(0));
    press(show, "space", cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(1));
    press_in_show(show, "escape", cx);
    let _ = std::fs::remove_dir_all(dir);
}

/// 演示者视图's window, while it is open.
fn the_presenter(
    cx: &mut TestAppContext,
) -> Option<(AnyWindowHandle, Entity<super::presenter::PresenterView>)> {
    for window in cx.windows() {
        let Some(root) = window
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.root(cx).ok())
        else {
            continue;
        };
        let view = cx.update(|cx| {
            root.read(cx)
                .view()
                .clone()
                .downcast::<super::presenter::PresenterView>()
                .ok()
        });
        if let Some(view) = view {
            return Some((window, view));
        }
    }
    None
}

#[gpui_kit::test]
async fn the_presenter_view_pages_the_show_shows_the_notes_and_ends_with_it(
    cx: &mut TestAppContext,
) {
    let (dir, window, shown) = sample_window("presenter", cx).await;
    // One screen: F5 opens the show alone.
    focus_slide(window, &shown, cx);
    press(window, "f5", cx);
    settle_all(cx);
    assert!(the_show(cx).is_some());
    assert!(the_presenter(cx).is_none(), "one screen, no presenter view");
    let (show, _) = the_show(cx).expect("the show is open");
    press_in_show(show, "escape", cx);
    // The second slide's notes, for the presenter to read.
    let second = cx.update(|cx| shown.read(cx).presentation.slides()[1].id);
    act(window, &shown, cx, move |this, window, cx| {
        this.try_edit(window, cx, move |tx| tx.set_notes(second, "先讲结论。"));
    });
    // Alt+F5 opens it with 演示者视图, from the beginning.
    focus_slide(window, &shown, cx);
    press(window, "alt-f5", cx);
    settle_all(cx);
    let (_, view) = the_show(cx).expect("Alt+F5 opens the show");
    let (presenter, panel) = the_presenter(cx).expect("and 演示者视图");
    assert_eq!(show_at(&view, cx).0, Place::Slide(0));
    let notes = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let show = view.read(cx);
            match show.run.at {
                Place::Slide(index) => show.presentation.slides()[index].notes.clone(),
                Place::End => String::new(),
            }
        })
    };
    let first_notes = notes(cx);
    cx.update_window(presenter, |_, window, _| {
        assert!(window.try_find("presenter-notes").is_some());
        assert!(window.try_find("presenter-next-slide").is_some());
    })
    .expect("the presenter view is open");
    // Its keys and buttons page the show.
    press(presenter, "space", cx);
    settle_all(cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(1));
    assert_ne!(notes(cx), first_notes);
    assert_eq!(notes(cx), "先讲结论。");
    click_id(presenter, "presenter-previous", cx);
    settle_all(cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(0));
    click_id(presenter, "presenter-black", cx);
    settle_all(cx);
    assert_eq!(show_at(&view, cx).1, Some(super::show::Blank::Black));
    press(presenter, "b", cx);
    settle_all(cx);
    assert_eq!(show_at(&view, cx).1, None);
    // A number and Enter, typed in the presenter view.
    press(presenter, "3", cx);
    press(presenter, "enter", cx);
    settle_all(cx);
    assert_eq!(show_at(&view, cx).0, Place::Slide(2));
    // The timer pauses and goes on.
    click_id(presenter, "presenter-pause", cx);
    assert!(cx.update(|cx| panel.read(cx).timer.is_paused()));
    click_id(presenter, "presenter-pause", cx);
    assert!(!cx.update(|cx| panel.read(cx).timer.is_paused()));
    // 放大文字 makes the notes larger, and the next show keeps the size.
    let size = cx.update(|cx| panel.read(cx).note_size);
    click_id(presenter, "presenter-notes-larger", cx);
    assert_eq!(cx.update(|cx| panel.read(cx).note_size), size + 1);
    let kept = cx.update(|cx| crate::state::current(cx).slides.presenter_notes);
    assert!(kept.is_some_and(|kept| kept > 20.0), "{kept:?}");
    // 结束放映 closes both, and the window shows the slide shown last.
    cx.update_window(presenter, |_, window: &mut Window, cx| {
        let at = window.find("presenter-end").bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("the presenter view is open");
    settle_all(cx);
    assert!(the_show(cx).is_none());
    assert!(the_presenter(cx).is_none());
    assert_eq!(cx.update(|cx| shown.read(cx).current), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// Whether the window shows something called `label`.
fn shows(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window: &mut Window, _| {
        window.try_find_by_label(label).is_some()
    })
    .expect("window is open")
}

/// The field of the number box `id`, to click and type in.
fn field(id: &'static str) -> gpui_kit::ElementId {
    (gpui_kit::ElementId::Name(id.into()), "number-field").into()
}

/// Whether the window shows the element `id`.
fn has(window: AnyWindowHandle, id: &'static str, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window: &mut Window, _| {
        window.try_find(id).is_some()
    })
    .expect("window is open")
}

#[gpui_kit::test]
async fn the_format_pane_sets_fills_lines_effects_and_sizes(cx: &mut TestAppContext) {
    use crate::looks::{Change, Setting};
    use kernova_slides::Shadow;
    let (_dir, window, shown) = sample_window("format-pane", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    let rect = cx
        .update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                let slide = this.presentation.slides()[this.current].id;
                let made = this.try_edit(window, cx, |tx| {
                    tx.add_geometry(slide, "rect", inches(1.0, 1.0, 2.0, 1.0))
                });
                made.expect("the shape is added")
            })
        })
        .expect("window is open");
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![rect], cx)
    });
    let geometry = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            match shown
                .read(cx)
                .presentation
                .shape(rect)
                .map(|s| (&s.kind, s.frame))
            {
                Some((ShapeKind::Geometry(geometry), frame)) => (geometry.clone(), frame),
                _ => panic!("not a geometry"),
            }
        })
    };
    // 形状填充's 其他填充选项… opens the pane, which is the shape's.
    click_label(window, "形状格式", cx);
    click_id(window, "shape-fill", cx);
    click_label(window, "其他填充选项…", cx);
    assert!(has(window, "pane-fill-section-header", cx));
    // 渐变 there gives the shape a gradient, and 实线 a line.
    click_label(window, "渐变", cx);
    assert!(matches!(geometry(cx).0.fill, Fill::Gradient(_)));
    click_label(window, "实线", cx);
    assert!(geometry(cx).0.outline.is_some());

    // A slider dragged is one step to undo however far it goes, and the
    // next drag is a step of its own.
    let first_alpha = |cx: &mut TestAppContext| match geometry(cx).0.fill {
        Fill::Gradient(gradient) => gradient.stops[0].color.alpha().fraction(),
        fill => panic!("not a gradient: {fill:?}"),
    };
    let alpha = |percent: f32, drag: u64| {
        move |this: &mut PresentationWindow,
              window: &mut Window,
              cx: &mut gpui_kit::Context<PresentationWindow>| {
            let change = Change {
                edit: std::rc::Rc::new(move |fill: &mut Fill| {
                    if let Fill::Gradient(gradient) = fill {
                        let first = &mut gradient.stops[0].color;
                        let opacity = f64::from(1.0 - percent / 100.0);
                        *first = first.with_alpha(kernova_slides::Share::of(opacity));
                    }
                }),
                done: false,
                setting: Some(Setting {
                    name: "gradient-stop-alpha",
                    drag,
                }),
            };
            this.change_fills(change, window, cx);
        }
    };
    let opaque = first_alpha(cx);
    act(window, &shown, cx, alpha(20.0, 7));
    act(window, &shown, cx, alpha(40.0, 7));
    act(window, &shown, cx, alpha(60.0, 7));
    act(window, &shown, cx, alpha(10.0, 8));
    let undo = |this: &mut PresentationWindow,
                window: &mut Window,
                cx: &mut gpui_kit::Context<PresentationWindow>| {
        this.undo(&super::UndoEdit, window, cx)
    };
    act(window, &shown, cx, undo);
    assert!((first_alpha(cx) - 0.4).abs() < 0.01);
    act(window, &shown, cx, undo);
    assert!((first_alpha(cx) - opaque).abs() < 0.01);

    // 效果: a shadow from its presets, then its distance typed.
    click_label(window, "效果", cx);
    click_id(window, "pane-effects-shadow-header", cx);
    click_id(window, "pane-effects-presets-0", cx);
    click_id(
        window,
        ("pane-effects-presets-0-gallery-shadow", 1usize),
        cx,
    );
    assert_eq!(geometry(cx).0.effects.shadow, Some(Shadow::default()));
    click_id(window, field("pane-effects-shadow-distance-field"), cx);
    press(window, "ctrl-a", cx);
    type_in(window, "10 磅", cx);
    press(window, "enter", cx);
    assert_eq!(
        geometry(cx).0.effects.shadow.map(|shadow| shadow.distance),
        Some(10 * 12_700)
    );
    // What it cannot be is not taken, and it says what it can be.
    click_id(window, field("pane-effects-shadow-distance-field"), cx);
    press(window, "ctrl-a", cx);
    type_in(window, "三百", cx);
    press(window, "enter", cx);
    assert!(shows(window, "请填 0 磅 到 200 磅 之间的数", cx));
    assert_eq!(
        geometry(cx).0.effects.shadow.map(|shadow| shadow.distance),
        Some(10 * 12_700)
    );
    press(window, "escape", cx);
    // The arrows step it, and so do the up and down keys.
    click_id(window, "pane-effects-shadow-distance-field-up", cx);
    assert_eq!(
        geometry(cx).0.effects.shadow.map(|shadow| shadow.distance),
        Some(11 * 12_700)
    );
    press(window, "down", cx);
    press(window, "down", cx);
    assert_eq!(
        geometry(cx).0.effects.shadow.map(|shadow| shadow.distance),
        Some(9 * 12_700)
    );

    // 大小与属性: a width typed keeps the height until 锁定纵横比 is ticked.
    click_label(window, "大小与属性", cx);
    let before = geometry(cx).1;
    click_id(window, field("pane-width"), cx);
    press(window, "ctrl-a", cx);
    type_in(window, "10.16", cx);
    press(window, "enter", cx);
    let after = geometry(cx).1;
    assert_eq!(after.width, 3_657_600);
    assert_eq!(after.height, before.height);
    click_id(window, "pane-lock-ratio", cx);
    click_id(window, field("pane-width"), cx);
    press(window, "ctrl-a", cx);
    type_in(window, "5.08", cx);
    press(window, "enter", cx);
    let locked = geometry(cx).1;
    assert_eq!(locked.width, 1_828_800);
    assert_eq!(locked.height, before.height / 2);

    // With nothing selected it is the slide's background.
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    assert!(has(window, "pane-background-fill-header", cx));
    click_label(window, "渐变", cx);
    let background = cx.update(|cx| {
        let this = shown.read(cx);
        this.presentation.slides()[this.current].background.clone()
    });
    assert!(
        matches!(background, Some(Fill::Gradient(_))),
        "{background:?}"
    );
    // 关闭 closes it.
    click_id(window, "slides-format-pane-close", cx);
    assert!(!has(window, "slides-format-pane", cx));
}

#[gpui_kit::test]
async fn a_picture_is_cropped_in_the_pane_and_keeps_its_size(cx: &mut TestAppContext) {
    let (_dir, window, shown) = sample_window("format-pane-picture", cx).await;
    focus_slide(window, &shown, cx);
    let picture = cx
        .update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                let slide = this.presentation.slides()[this.current].id;
                this.try_edit(window, cx, move |tx| {
                    let image = tx.add_image(gradient())?;
                    tx.add_shape(
                        slide,
                        Shape::new(
                            ShapeId(0),
                            "Picture",
                            inches(1.0, 1.0, 4.0, 2.0),
                            ShapeKind::Picture(Picture::from(image)),
                        ),
                    )
                })
                .expect("the picture is added")
            })
        })
        .expect("window is open");
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![picture], cx);
        this.open_format_pane("图片", cx);
    });
    assert!(has(window, "pane-crop-header", cx));
    click_id(window, field("pane-crop-left"), cx);
    press(window, "ctrl-a", cx);
    type_in(window, "25%", cx);
    press(window, "enter", cx);
    let (frame, crop) = cx.update(|cx| match shown.read(cx).presentation.shape(picture) {
        Some(shape) => match &shape.kind {
            ShapeKind::Picture(picture) => (shape.frame, picture.crop),
            _ => panic!("not a picture"),
        },
        None => panic!("no picture"),
    });
    assert_eq!(crop.left, 0.25);
    assert_eq!(frame.width, inches(0.0, 0.0, 3.0, 0.0).width);
    assert_eq!(frame.x, inches(2.0, 0.0, 0.0, 0.0).x);
}

#[gpui_kit::test]
async fn in_a_narrow_window_the_later_pane_covers_the_earlier(cx: &mut TestAppContext) {
    use crate::assistant::ToggleAssistant;
    let (_dir, window, shown) = sample_window("narrow-panes", cx).await;
    focus_slide(window, &shown, cx);
    let assistant = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                this.assistant_button(&ToggleAssistant, window, cx)
            });
        })
        .expect("window is open");
        settle(window, cx);
    };
    let format = |cx: &mut TestAppContext| {
        shown.update(cx, |this, cx| this.open_format_pane("", cx));
        settle(window, cx);
    };
    let sizes = |width: f32, cx: &mut TestAppContext| {
        cx.simulate_window_resize(window, size(px(width), px(820.)));
        settle(window, cx);
    };

    // Wide enough, both show side by side.
    sizes(1700., cx);
    format(cx);
    assistant(cx);
    assert!(has(window, "slides-format-pane", cx));
    assert!(has(window, "assistant", cx));

    // Narrow, the assistant, brought up later, covers the pane.
    sizes(1240., cx);
    assert!(!has(window, "slides-format-pane", cx));
    assert!(has(window, "assistant", cx));
    // The pane brought up again covers the assistant, and the assistant's
    // button brings it back over the pane rather than closing it.
    format(cx);
    assert!(has(window, "slides-format-pane", cx));
    assert!(!has(window, "assistant", cx));
    assistant(cx);
    assert!(!has(window, "slides-format-pane", cx));
    assert!(has(window, "assistant", cx));
    format(cx);
    // Closed, the pane shows the assistant under it.
    click_id(window, "slides-format-pane-close", cx);
    assert!(has(window, "assistant", cx));
    // And once the assistant is closed too, the slide has all the room.
    assistant(cx);
    assert!(!has(window, "assistant", cx));
    assert!(!has(window, "slides-format-pane", cx));
}

#[gpui_kit::test]
async fn a_table_opened_is_as_large_as_its_columns_and_rows(cx: &mut TestAppContext) {
    use kernova_slides::{Origin, ShapeKind};
    // A file whose table says it is larger than its columns and rows.
    let mut presentation = sample();
    let table = presentation
        .slides()
        .iter()
        .flat_map(|slide| &slide.shapes)
        .find(|shape| matches!(shape.kind, ShapeKind::Table(_)))
        .map(|shape| shape.id)
        .expect("the sample has a table");
    presentation
        .edit(Origin::User, |tx| {
            tx.update_shape(table, |shape| {
                shape.frame.width += 1_828_800;
                shape.frame.height += 914_400;
            })
        })
        .expect("make it larger");
    let dir = folder("unfitted-table", cx);
    let path = dir.join("表格.knp");
    kernova_format::presentation::save(&path, PresentationFormat::Native, &presentation)
        .expect("save it");
    let (window, shown) = open_slides(cx).await;
    load(window, &shown, path, cx);
    cx.update(|cx| {
        let this = shown.read(cx);
        let shape = this
            .presentation
            .slides()
            .iter()
            .flat_map(|slide| &slide.shapes)
            .find(|shape| shape.id == table)
            .expect("the table is there");
        let ShapeKind::Table(grid) = &shape.kind else {
            panic!("a table");
        };
        assert_eq!(shape.frame.width, grid.columns.iter().sum::<i64>());
        let rows: i64 = grid.rows.iter().map(|row| row.height).sum();
        assert!(
            (shape.frame.height - rows).abs() <= 6_350,
            "{} against {rows}",
            shape.frame.height
        );
        // Opening it is no change to save or undo.
        assert!(!this.is_modified());
    });
}

#[gpui_kit::test]
async fn picture_format_dresses_the_pictures_selected_and_resets_them(cx: &mut TestAppContext) {
    use super::picture_format::PICTURE_FORMAT;
    use kernova_drawing::{Bitmap, raster};
    use kernova_slides::{PictureLook, Recolor, Shadow};
    let (dir, window, shown) = sample_window("picture-format", cx).await;
    focus_slide(window, &shown, cx);
    press(window, "ctrl-m", cx);
    let grey = Bitmap::new(40, 30, [90, 120, 200, 255].repeat(1200)).expect("dots");
    let file = raster::png(&grey).expect("a picture file");
    let (one, two) = cx
        .update_window(window, |_, window, cx| {
            shown.update(cx, |this, cx| {
                let slide = this.presentation.slides()[this.current].id;
                let made = this.try_edit(window, cx, |tx| {
                    let one = tx.insert_picture(slide, file.clone(), None)?;
                    let two = tx.insert_picture(slide, file, None)?;
                    Ok((one, two))
                });
                made.expect("the pictures are added")
            })
        })
        .expect("window is open");
    let look = |id, cx: &mut TestAppContext| -> PictureLook {
        cx.update(
            |cx| match &shown.read(cx).presentation.shape(id).expect("there").kind {
                ShapeKind::Picture(picture) => picture.look.clone(),
                other => panic!("{other:?}"),
            },
        )
    };
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![one], cx)
    });
    // 形状格式 is not for pictures.
    cx.update(|cx| assert!(!shown.read(cx).shape_format_shown()));
    click_label(window, "图片格式", cx);
    cx.update(|cx| assert_eq!(shown.read(cx).home.tab, PICTURE_FORMAT));
    click_id(window, "picture-corrections", cx);
    click_label(window, "亮度 +20%，对比度 -20%", cx);
    let colors = look(one, cx).colors;
    assert_eq!((colors.brightness, colors.contrast), (0.2, -0.2));
    click_id(window, "picture-colour", cx);
    click_label(window, "灰度", cx);
    click_id(window, "picture-transparency", cx);
    click_label(window, "透明度：50%", cx);
    let changed = look(one, cx);
    assert_eq!(changed.colors.recolor, Some(Recolor::Grayscale));
    assert_eq!((changed.colors.brightness, changed.alpha), (0.2, 0.5));

    // Both at once from here.
    act(window, &shown, cx, move |this, _, cx| {
        this.select_shapes(vec![one, two], cx)
    });
    click_id(window, "picture-weight", cx);
    click_label(window, "3 磅", cx);
    click_id(window, "picture-effects", cx);
    click_label(window, "偏移：右下", cx);
    for id in [one, two] {
        let own = look(id, cx);
        assert_eq!(own.outline.map(|line| line.width), Some(38_100));
        assert_eq!(own.effects.shadow, Some(Shadow::default()));
    }
    // One step for both, and 重设图片 takes all of it away.
    press(window, "ctrl-z", cx);
    assert!(look(two, cx).effects.is_none());
    assert!(look(two, cx).outline.is_some());
    click_id(window, "picture-reset", cx);
    assert!(look(one, cx).is_plain() && look(two, cx).is_plain());
    act(window, &shown, cx, |this, _, cx| {
        this.select_shapes(Vec::new(), cx)
    });
    cx.update(|cx| assert_ne!(shown.read(cx).home.tab, PICTURE_FORMAT));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn recovered_copy_never_overwrites_a_changed_source(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("external.knp");
    let orphan = crate::recovery::abandoned_copy(&path, crate::recovery::CopyKind::Presentation);
    write_sample(
        dir.path(),
        path.file_name().unwrap().to_str().unwrap(),
        PresentationFormat::Native,
    );
    let before = std::fs::read(&path).unwrap();
    let (win, v) = open_slides(cx).await;
    act(win, &v, cx, move |s, w, cx| s.recover_one(orphan, w, cx));
    press(win, "ctrl-s", cx);
    cx.simulate_new_path_selection(|_| None);
    settle(win, cx);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    press(win, "ctrl-s", cx);
    let recovered = path.with_file_name(format!(
        "copy.{}",
        path.extension().unwrap().to_str().unwrap()
    ));
    cx.simulate_new_path_selection(|_| Some(recovered.clone()));
    settle(win, cx);
    assert!(recovered.is_file());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[gpui_kit::test]
async fn completed_output_names_require_overwrite_consent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (w, v) = open_slides(cx).await;
    let dest = dir.path().join("budget.v2.knp");
    let noext = dir.path().join("budget.v2");
    std::fs::write(&dest, b"existing-data").unwrap();
    let existing = dir.path().join("budget.knp");
    std::fs::write(&existing, b"existing-data").unwrap();
    press(w, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(noext.clone()));
    settle(w, cx);
    assert_eq!(std::fs::read(&existing).unwrap(), b"existing-data");
    assert_eq!(std::fs::read(&dest).unwrap(), b"existing-data");
    assert!(!noext.exists());
    press(w, "escape", cx);
    let pdf = dir.path().join("other.pdf");
    std::fs::write(&pdf, b"existing-pdf").unwrap();
    act(w, &v, cx, |s, w, cx| s.export_pdf(w, cx));
    cx.simulate_new_path_selection(|_| Some(dir.path().join("other")));
    settle(w, cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
    press(w, "escape", cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
}
