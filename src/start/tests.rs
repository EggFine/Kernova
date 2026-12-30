//! The start page, driven as a person drives it: its blank files, the
//! files used lately, and that it closes once the window chosen is open.

use super::{StartPage, open_start_window};
use crate::slides::PresentationWindow;
use crate::state::StateStore;
use crate::workbook::WorkbookWindow;
use crate::workspace::Workspace;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, MouseButton, TestAppContext, Window, px, size,
};
use kernova_format::PresentationFormat;
use neo_look::{Look, Motion};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
        crate::workbook::bind_keys(cx);
        crate::slides::bind_keys(cx);
        super::bind_keys(cx);
    });
}

/// A folder of its own for a test's files, with a list of files used
/// lately of its own, these first, so that the user's is never touched.
fn folder(tag: &str, recent: &[&Path], cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-start-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let mut store = StateStore::at(Some(dir.join("state.json")));
    store.update(|state| {
        for path in recent.iter().rev() {
            state.recent.add(&dir.join(path));
        }
    });
    cx.update(|cx| cx.set_global(store));
    dir
}

/// Draws every window open and runs what waits.
fn settle(cx: &mut TestAppContext) {
    for _ in 0..6 {
        for window in cx.windows() {
            let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
        }
        cx.run_until_parked();
    }
}

/// Lets the start page see the window it opened, and close.
fn wait(cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(60));
        settle(cx);
    }
}

fn is_open(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
    cx.windows().contains(&window)
}

/// The windows open whose content is a `T`.
fn windows_of<T: 'static>(cx: &mut TestAppContext) -> Vec<(AnyWindowHandle, Entity<T>)> {
    cx.windows()
        .into_iter()
        .filter_map(|window| {
            let root = window.downcast::<gpui_kit::base::Root>()?.root(cx).ok()?;
            let view = cx.update(|cx| root.read(cx).view().clone());
            Some((window, view.downcast::<T>().ok()?))
        })
        .collect()
}

async fn open_start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<StartPage>) {
    init(cx);
    let (window, page) = cx
        .update(open_start_window)
        .await
        .expect("open the start page");
    settle(cx);
    (window, page)
}

fn click_id(window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find(id).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(cx);
}

fn click_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find_by_label(label).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(cx);
}

fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(keys, cx))
        .expect("window is open");
    settle(cx);
}

#[gpui_kit::test]
async fn new_files_and_recent_rows_share_the_width_when_resized(cx: &mut TestAppContext) {
    let name = format!("{}.doc", "会议纪要".repeat(14));
    let dir = folder("resize", &[Path::new(&name)], cx);
    let (window, page) = open_start(cx).await;
    let row = cx.update(|cx| page.read(cx).recent[0].id("row"));
    let mut last_width = px(0.);
    for (width, height) in [
        (560., 420.),
        (740., 600.),
        (750., 620.),
        (980., 680.),
        (1600., 900.),
        (2015., 1248.),
    ] {
        cx.simulate_window_resize(window, size(px(width), px(height)));
        settle(cx);
        cx.update_window(window, |_, window, _| {
            let tiles = [
                "new-blank",
                "new-workbook",
                "new-presentation",
                "new-markdown",
                "new-text",
            ]
            .map(|id| window.find(id).bounds());
            let recent = window.find(row.clone()).bounds();
            let near = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| {
                assert!((a - b).abs() < px(2.), "{a:?} vs {b:?} at {width}");
            };
            near(recent.center().x, window.viewport_size().width / 2.);
            near(tiles[0].left(), recent.left());
            near(tiles[4].right(), recent.right());
            for pair in tiles.windows(2) {
                near(pair[0].size.width, pair[1].size.width);
                near(pair[0].top(), pair[1].top());
                assert!(pair[0].right() < pair[1].left());
            }
            assert!(recent.left() > px(0.));
            assert!(recent.size.width >= last_width);
            last_width = recent.size.width;
            assert!(recent.top() > tiles[0].bottom());
            assert!(recent.bottom() <= window.viewport_size().height);
            assert!(window.find("open-other").bounds().right() <= recent.right() + px(1.));
        })
        .unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_start_page_shows_new_and_the_files_used_lately_newest_first(cx: &mut TestAppContext) {
    let dir = folder(
        "shows",
        &[
            Path::new("规划.knp"),
            Path::new("报表.kns"),
            Path::new("不见了.knd"),
        ],
        cx,
    );
    let plan = dir.join("规划.knp");
    kernova_format::presentation::save(
        &plan,
        PresentationFormat::Native,
        &kernova_format::presentation::blank(),
    )
    .expect("save");
    std::fs::write(dir.join("报表.kns"), b"").expect("write");
    let (window, page) = open_start(cx).await;
    let folder = dir.display().to_string();
    cx.update_window(window, |_, window, _| {
        for id in [
            "new-blank",
            "new-workbook",
            "new-presentation",
            "new-markdown",
            "new-text",
            "open-other",
        ] {
            assert!(window.try_find(id).is_some(), "no {id}");
        }
        assert!(window.try_find("start-recent-empty").is_none());
        let first = window
            .find_by_label(&format!("规划.knp，{folder}"))
            .bounds();
        let second = window
            .find_by_label(&format!("报表.kns，{folder}"))
            .bounds();
        assert!(first.origin.y < second.origin.y, "newest first");
        // A file that is gone says so, before it is opened.
        assert!(
            window
                .try_find_by_label(&format!("不见了.knd，{folder}，找不到文件"))
                .is_some()
        );
    })
    .expect("window is open");
    cx.update(|cx| assert_eq!(page.read(cx).recent.len(), 3));
    // Opening a file that is gone leaves the start page as it is, and the
    // file stays listed until taken out of the list.
    click_label(window, &format!("不见了.knd，{folder}，找不到文件"), cx);
    wait(cx);
    assert!(is_open(window, cx));
    cx.update(|cx| assert_eq!(page.read(cx).recent.len(), 3));
    let remove = cx.update(|cx| page.read(cx).recent[2].id("remove"));
    click_id(window, remove, cx);
    cx.update(|cx| {
        assert_eq!(page.read(cx).recent.len(), 2);
        let listed = crate::state::current(cx).recent.paths().to_vec();
        assert!(!listed.contains(&dir.join("不见了.knd")), "out of the list");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn new_markdown_opens_in_writing_mode_and_saves_without_an_extension(
    cx: &mut TestAppContext,
) {
    let dir = folder("markdown", &[], cx);
    let (window, _) = open_start(cx).await;
    click_id(window, "new-markdown", cx);
    wait(cx);
    assert!(!is_open(window, cx));
    let (window, _) = windows_of::<Workspace>(cx).pop().unwrap();
    cx.update_window(window, |_, w, cx| {
        assert!(w.try_find("markdown-source-pane").is_none());
        assert!(w.try_find("markdown-preview-pane").is_some());
        w.input("# 新建笔记\n\n- [ ] 待办", cx);
    })
    .unwrap();
    settle(cx);
    press(window, "ctrl-s", cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(dir.join("笔记")));
    wait(cx);
    assert_eq!(
        std::fs::read_to_string(dir.join("笔记.md")).unwrap(),
        "# 新建笔记\n\n- [ ] 待办"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_blank_file_opens_in_its_own_window_and_the_start_page_closes(cx: &mut TestAppContext) {
    let dir = folder("blank", &[], cx);
    let (window, _) = open_start(cx).await;
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("start-recent-empty").is_some(),
            "nothing yet"
        );
    })
    .expect("window is open");
    click_id(window, "new-presentation", cx);
    wait(cx);
    assert!(!is_open(window, cx), "the start page closed");
    let shown = windows_of::<PresentationWindow>(cx);
    assert_eq!(shown.len(), 1);
    cx.update(|cx| {
        let this = shown[0].1.read(cx);
        assert_eq!(this.display_name(), "未命名演示文稿");
        assert_eq!(this.slide_count(), 1);
    });
    // 空白工作簿 likewise.
    let (window, _) = open_start(cx).await;
    click_id(window, "new-workbook", cx);
    wait(cx);
    assert!(!is_open(window, cx));
    assert_eq!(windows_of::<WorkbookWindow>(cx).len(), 1);
    // As in Word, Escape is a blank document, and so is Ctrl+N.
    for keys in ["escape", "ctrl-n"] {
        let (window, _) = open_start(cx).await;
        press(window, keys, cx);
        wait(cx);
        assert!(!is_open(window, cx), "{keys} closed the start page");
    }
    assert_eq!(windows_of::<Workspace>(cx).len(), 2);
    assert_eq!(windows_of::<StartPage>(cx).len(), 0);
    // Ctrl+O asks for a file.
    let (window, _) = open_start(cx).await;
    assert!(!cx.did_prompt_for_paths());
    press(window, "ctrl-o", cx);
    assert!(cx.did_prompt_for_paths());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn empty_files_open_blank_from_the_list_and_save_back(cx: &mut TestAppContext) {
    let dir = folder("empty", &[Path::new("空.knp"), Path::new("空.kns")], cx);
    let (slides, sheet) = (dir.join("空.knp"), dir.join("空.kns"));
    for path in [&slides, &sheet] {
        std::fs::write(path, b"").expect("write an empty file");
    }
    let folder = dir.display().to_string();
    let (window, _) = open_start(cx).await;
    click_label(window, &format!("空.knp，{folder}"), cx);
    wait(cx);
    assert!(!is_open(window, cx));
    let (shown_window, shown) = windows_of::<PresentationWindow>(cx)
        .pop()
        .expect("a presentation window");
    cx.update(|cx| {
        // Opened as itself, not as a broken file.
        let this = shown.read(cx);
        assert_eq!(this.display_name(), "空.knp");
        assert_eq!(this.slide_count(), 1);
    });
    press(shown_window, "ctrl-s", cx);
    let (format, again) = kernova_format::presentation::open(&slides).expect("read back");
    assert_eq!(format, PresentationFormat::Native);
    assert_eq!(again.presentation.slides().len(), 1);
    // The workbook too.
    let (window, _) = open_start(cx).await;
    click_label(window, &format!("空.kns，{folder}"), cx);
    wait(cx);
    assert!(!is_open(window, cx));
    let (book_window, book) = windows_of::<WorkbookWindow>(cx)
        .pop()
        .expect("a workbook window");
    cx.update(|cx| assert_eq!(book.read(cx).display_name(), "空.kns"));
    press(book_window, "ctrl-s", cx);
    let (_, read) = kernova_format::workbook::open(&sheet).expect("read back");
    assert_eq!(read.workbook.sheets().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn files_dropped_on_the_start_page_open_and_it_closes(cx: &mut TestAppContext) {
    let dir = folder("drop", &[], cx);
    let plan = dir.join("规划.knp");
    kernova_format::presentation::save(
        &plan,
        PresentationFormat::Native,
        &kernova_format::presentation::blank(),
    )
    .expect("save");
    let (window, page) = open_start(cx).await;
    // A folder or a file that is not there opens nothing.
    cx.update_window(window, |_, window, cx| {
        page.update(cx, |page, cx| {
            page.open_paths(vec![dir.clone(), dir.join("没有.knp")], window, cx)
        })
    })
    .expect("window is open");
    wait(cx);
    assert!(is_open(window, cx));
    cx.update_window(window, |_, window, cx| {
        page.update(cx, |page, cx| {
            page.open_paths(vec![plan.clone()], window, cx)
        })
    })
    .expect("window is open");
    wait(cx);
    assert!(!is_open(window, cx));
    let shown = windows_of::<PresentationWindow>(cx);
    assert_eq!(shown.len(), 1);
    cx.update(|cx| assert_eq!(shown[0].1.read(cx).display_name(), "规划.knp"));
    let _ = std::fs::remove_dir_all(dir);
}

/// What has the focus, by what a screen reader calls it.
fn focused(window: AnyWindowHandle, cx: &mut TestAppContext) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        // The control itself, not the parts of the page it is in.
        window
            .elements()
            .into_iter()
            .filter(|element| element.focused() == Some(true))
            .filter_map(|element| element.label().map(|label| label.to_string()))
            .next_back()
    })
    .expect("window is open")
}

#[gpui_kit::test]
async fn tab_and_the_arrow_keys_go_through_the_start_page(cx: &mut TestAppContext) {
    let dir = folder(
        "keys",
        &[
            Path::new("规划.knp"),
            Path::new("报表.kns"),
            Path::new("旧的.kns"),
        ],
        cx,
    );
    let plan = dir.join("规划.knp");
    kernova_format::presentation::save(
        &plan,
        PresentationFormat::Native,
        &kernova_format::presentation::blank(),
    )
    .expect("save");
    std::fs::write(dir.join("报表.kns"), b"").expect("write");
    let row = |name: &str| format!("{name}，{}", dir.display());
    let gone = format!("{}，找不到文件", row("旧的.kns"));
    let (window, page) = open_start(cx).await;
    assert_eq!(focused(window, cx), None);
    // Tab goes through the page first, from the first 新建 button on.
    press(window, "tab", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("空白文档"));
    press(window, "tab", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("空白工作簿"));
    press(window, "shift-tab", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("空白文档"));
    // The arrows go as Tab does, round from either end, past the title bar.
    for (keys, to) in [
        ("right", "空白工作簿".to_owned()),
        ("right", "空白演示文稿".to_owned()),
        ("right", "Markdown".to_owned()),
        ("right", "新建文本".to_owned()),
        ("down", "打开其他文件".to_owned()),
        ("down", row("规划.knp")),
        ("right", "固定到顶部".to_owned()),
        ("right", "从列表中删除".to_owned()),
        ("down", row("报表.kns")),
        ("home", "空白文档".to_owned()),
        // 设置 comes last, after the files.
        ("up", "设置".to_owned()),
        ("left", "模板中心".to_owned()),
        ("left", "从列表中删除".to_owned()),
        ("left", "固定到顶部".to_owned()),
        ("left", gone.clone()),
        ("end", "设置".to_owned()),
        ("left", "模板中心".to_owned()),
        ("left", "从列表中删除".to_owned()),
    ] {
        press(window, keys, cx);
        assert_eq!(focused(window, cx), Some(to), "after {keys}");
    }
    // Delete takes the file chosen out of the list; the focus stays in it,
    // on the file before.
    press(window, "delete", cx);
    cx.update(|cx| {
        assert_eq!(page.read(cx).recent.len(), 2);
        assert!(
            !crate::state::current(cx)
                .recent
                .paths()
                .contains(&dir.join("旧的.kns"))
        );
    });
    cx.update_window(window, |_, window, cx| {
        assert_eq!(
            page.read(cx).focused_row(window, cx),
            Some(dir.join("报表.kns"))
        );
    })
    .expect("window is open");
    // Step back through remove and pin. Enter on the pin toggles only
    // that file and leaves focus on the same button.
    press(window, "up", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("从列表中删除"));
    press(window, "left", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("固定到顶部"));
    press(window, "enter", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("取消固定"));
    cx.update(|cx| assert!(crate::state::pinned(&plan, cx)));
    press(window, "enter", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("固定到顶部"));
    cx.update(|cx| assert!(!crate::state::pinned(&plan, cx)));
    // Enter opens the file chosen, and the start page closes.
    press(window, "left", cx);
    assert_eq!(focused(window, cx), Some(row("规划.knp")));
    press(window, "enter", cx);
    wait(cx);
    assert!(!is_open(window, cx), "Enter opened the file");
    let shown = windows_of::<PresentationWindow>(cx);
    assert_eq!(shown.len(), 1);
    cx.update(|cx| assert_eq!(shown[0].1.read(cx).display_name(), "规划.knp"));
    // Enter on a 新建 button makes that kind.
    let (window, _) = open_start(cx).await;
    press(window, "tab", cx);
    press(window, "right", cx);
    assert_eq!(focused(window, cx).as_deref(), Some("空白工作簿"));
    press(window, "enter", cx);
    wait(cx);
    assert!(!is_open(window, cx));
    assert_eq!(windows_of::<WorkbookWindow>(cx).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}
