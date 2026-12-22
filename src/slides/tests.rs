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
    Alignment, Bullet, Color, Crop, Frame, Geometry, ImageData, ImageFormat, LineEnd, Origin,
    Outline, Picture, Presentation, Shape, ShapeId, ShapeKind, Table, TextBody, TextParagraph,
    TextRun, VerticalAnchor,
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
            fill,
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
            let blue = Color::rgb(0x44, 0x72, 0xC4);
            let orange = Color::rgb(0xED, 0x7D, 0x31);
            let green = Color::rgb(0x70, 0xAD, 0x47);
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
                    format.color = Some(Color::rgb(0xFF, 0xFF, 0xFF));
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
                            tail: LineEnd::Triangle,
                            ..Outline::new(Color::rgb(0x59, 0x59, 0x59), 28_575)
                        });
                    }
                    tx.add_shape(lines, arrow)?;
                }
            }
            let mut note = geometry(
                "ellipse",
                inches(5.4, 5.0, 2.6, 1.2),
                Some(Color::rgb(0xFF, 0xF2, 0xCC)),
                "共用一个内核",
            );
            if let ShapeKind::Geometry(ellipse) = &mut note.kind {
                ellipse.outline = Some(Outline::new(Color::rgb(0xBF, 0x90, 0x00), 12_700));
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
                    ShapeKind::Picture(Picture {
                        image,
                        crop: Crop::default(),
                    }),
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
    // Ctrl+S saves to its own file, in its own format.
    std::fs::remove_file(&path).expect("remove the file");
    press(window, "ctrl-s", cx);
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
    // 仍然覆盖 writes it, and does not ask again.
    press(window, "ctrl-s", cx);
    click_id(window, answer(1), cx);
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
/// write_the_sample_presentation -- --ignored`.
#[test]
#[ignore]
fn write_the_sample_presentation() {
    let path = PathBuf::from(std::env::var_os("KERNOVA_SAMPLE").expect("KERNOVA_SAMPLE"));
    let format = PresentationFormat::from_path(&path).unwrap_or(PresentationFormat::Native);
    kernova_format::presentation::save(&path, format, &sample()).expect("save");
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
