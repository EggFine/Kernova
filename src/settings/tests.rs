//! 设置, driven as a person drives it: the one window, 外观's choices on
//! every window and kept, and 关于 with what 检查更新 found. No test goes on
//! the network: what a check finds is handed to the window.

use super::update::{CheckError, Found, Release};
use super::{SavedLook, SettingsPage, SettingsWindow, UpdatePrefs, Version};
use crate::state::{AppState, StateStore};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, SharedString, TestAppContext};
use neo_look::{Accent, Hex, Look, Mode, Motion, Roundness, Scale, Tone};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn init(cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kernova-settings-{}-{}",
        std::process::id(),
        own_tag()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| {
        cx.set_global(store);
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
        crate::workbook::bind_keys(cx);
        crate::slides::bind_keys(cx);
        crate::start::bind_keys(cx);
        super::init(cx);
    });
    dir
}

/// A tag of the test's own for its folder.
fn own_tag() -> u64 {
    // Counted, since tests that start together can read the same time.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn settle(cx: &mut TestAppContext) {
    for _ in 0..6 {
        for window in cx.windows() {
            let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
        }
        cx.run_until_parked();
    }
}

fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(keys, cx))
        .expect("window is open");
    settle(cx);
}

fn click(window: AnyWindowHandle, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .expect("window is open");
    settle(cx);
}

/// A choice of one of 外观's rows of choices.
fn segment(group: &'static str, place: &'static str) -> ElementId {
    ElementId::from((ElementId::from(group), SharedString::from(place)))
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

fn settings(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<SettingsWindow>) {
    let mut open = windows_of::<SettingsWindow>(cx);
    assert_eq!(open.len(), 1, "one settings window");
    open.pop().expect("a settings window")
}

/// The settings window, tall enough for all of 外观 to be clicked.
fn open_settings(page: Option<SettingsPage>, cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(|cx| super::open_settings(page, cx));
    settle(cx);
    let window = settings(cx).0;
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(2400.)),
    );
    settle(cx);
    window
}

fn state(cx: &mut TestAppContext) -> AppState {
    cx.update(|cx| crate::state::current(cx))
}

#[::core::prelude::v1::test]
fn a_look_is_kept_by_its_choices_names_and_read_back() {
    let look = Look::default()
        .with_mode(Mode::Dark)
        .with_accent(Accent::Violet)
        .with_custom_tone(Hex::new(0x12, 0x34, 0x56))
        .with_roundness(Roundness::Round)
        .with_scale(Scale::Large)
        .with_motion(Motion::Reduced);
    let saved = SavedLook::from_look(&look, false);
    assert_eq!(saved.mode, "dark");
    assert_eq!(saved.accent, "violet");
    assert_eq!(saved.tone, "custom");
    assert!(!saved.follow_system);
    let json = serde_json::to_string(&saved).expect("write");
    let again: SavedLook = serde_json::from_str(&json).expect("read");
    assert_eq!(again, saved);
    let back = again.look();
    assert_eq!(back.mode(), Mode::Dark);
    assert_eq!(back.accent(), Accent::Violet);
    assert_eq!(back.tone(), Tone::Custom);
    assert_eq!(back.custom_tone(), Hex::new(0x12, 0x34, 0x56));
    assert_eq!(back.roundness(), Roundness::Round);
    assert_eq!(back.scale(), Scale::Large);
    assert_eq!(back.motion(), Motion::Reduced);
    // A choice not known any more is left as it is by default.
    let odd: SavedLook =
        serde_json::from_str(r#"{"mode":"sepia","accent":"teal","scale":"large"}"#).expect("read");
    assert!(odd.follow_system, "follows the system unless told");
    assert_eq!(odd.look().mode(), Look::default().mode());
    assert_eq!(odd.look().accent(), Look::default().accent());
    assert_eq!(odd.look().scale(), Scale::Large);
    // A state.json from before 设置 reads as it was, following the system
    // and checking for updates once a day.
    let old: AppState =
        serde_json::from_str(r#"{"recent":["/tmp/报告.knd"],"window":null}"#).expect("read");
    assert_eq!(old.recent.paths().len(), 1);
    assert_eq!(old.look, None);
    assert_eq!(old.updates, UpdatePrefs::default());
    assert!(old.updates.check_daily);
}

#[gpui_kit::test]
async fn ctrl_comma_opens_one_settings_window_from_anywhere(cx: &mut TestAppContext) {
    let dir = init(cx);
    let (start, _) = cx
        .update(crate::start::open_start_window)
        .await
        .expect("open the start page");
    settle(cx);
    // The start page's 设置 opens it.
    click(start, "start-settings", cx);
    let (window, view) = settings(cx);
    cx.update(|cx| assert_eq!(view.read(cx).page, SettingsPage::Appearance));
    // Ctrl+, from a presentation, and again in the settings themselves,
    // comes back to the same window.
    let (slides, _) = cx
        .update(crate::slides::open_window)
        .await
        .expect("open a presentation");
    settle(cx);
    press(slides, "ctrl-,", cx);
    press(window, "ctrl-,", cx);
    assert_eq!(settings(cx).0, window);
    // 文件's 设置 does too.
    press(slides, "ctrl-o", cx);
    click(slides, "backstage-settings", cx);
    assert_eq!(settings(cx).0, window);
    cx.update_window(slides, |_, window, _| {
        assert!(window.try_find("backstage").is_none(), "back at the slides");
    })
    .expect("window is open");
    // Opened at a page, it shows that page; the sidebar goes from page to
    // page.
    open_settings(Some(SettingsPage::About), cx);
    cx.update(|cx| assert_eq!(view.read(cx).page, SettingsPage::About));
    click(window, "neo-settings-nav-appearance", cx);
    cx.update(|cx| assert_eq!(view.read(cx).page, SettingsPage::Appearance));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn choices_on_appearance_go_on_every_window_and_are_kept(cx: &mut TestAppContext) {
    let dir = init(cx);
    let window = open_settings(None, cx);
    // Light, dark and the rest: put on at once, and kept.
    click(window, segment("neo-look-mode", "1"), cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).mode()), Mode::Dark);
    click(window, segment("neo-look-accent", "4"), cx);
    assert_eq!(
        cx.update(|cx| neo_look::chosen(cx).accent()),
        Accent::Violet
    );
    click(window, segment("neo-look-scale", "3"), cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).scale()), Scale::Large);
    let kept = state(cx).look.expect("a look kept");
    assert_eq!(kept.mode, "dark");
    assert_eq!(kept.accent, "violet");
    assert_eq!(kept.scale, "large");
    assert!(kept.follow_system, "picking dark by hand keeps 跟随系统 on");
    // The file holds it for the next run.
    let read = StateStore::at(Some(dir.join("state.json")));
    assert_eq!(read.state().look.as_ref(), Some(&kept));
    // Picked by hand, dark holds while the system stays light: a window
    // opening tells the system's look too, which is no change. The test
    // windows are light.
    assert_eq!(kept.system, "light");
    let system_says = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            super::system_appearance_changed(window, cx)
        })
        .expect("window is open");
    };
    system_says(window, cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).mode()), Mode::Dark);
    // So does it after a restart, the system as it was.
    assert_eq!(cx.update(|cx| super::starting_look(cx)).mode(), Mode::Dark);
    // When the system does change, following it, the look comes along; with
    // 跟随系统 off, it does not.
    cx.update(|cx| cx.set_global(super::SystemSeen(Mode::Dark)));
    system_says(window, cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).mode()), Mode::Light);
    click(window, segment("neo-look-mode", "1"), cx);
    click(window, "neo-follow-system", cx);
    assert!(!state(cx).look.expect("kept").follow_system);
    cx.update(|cx| cx.set_global(super::SystemSeen(Mode::Dark)));
    system_says(window, cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).mode()), Mode::Dark);
    // Turned on again, it takes the system's look at once.
    click(window, "neo-follow-system", cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).mode()), Mode::Light);
    // The look Kernova starts with is the one kept.
    let look = cx.update(|cx| super::starting_look(cx));
    assert_eq!(look.accent(), Accent::Violet);
    assert_eq!(look.scale(), Scale::Large);
    // Kernova's words are Chinese only, so no choice of language.
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find(segment("neo-look-language", "1")).is_none());
        assert!(window.try_find(segment("neo-look-mode", "0")).is_some());
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn tab_reaches_the_custom_accent_and_returns_to_the_last_preset(cx: &mut TestAppContext) {
    let dir = init(cx);
    let window = open_settings(Some(SettingsPage::Appearance), cx);
    click(window, segment("neo-look-accent", "6"), cx);
    press(window, "tab", cx);
    assert_eq!(cx.update(|cx| neo_look::chosen(cx).accent()), Accent::Rose);
    press(window, "space", cx);
    assert_eq!(state(cx).look.expect("saved look").accent, "custom");
    press(window, "shift-tab", cx);
    press(window, "enter", cx);
    assert_eq!(state(cx).look.expect("saved look").accent, "rose");
    let _ = std::fs::remove_dir_all(dir);
}

fn said(window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
    cx.update_window(window, |_, window, _| {
        window
            .find("updates-said")
            .label()
            .map(|label| label.to_string())
            .unwrap_or_default()
    })
    .expect("window is open")
}

#[gpui_kit::test]
async fn about_shows_what_a_check_for_updates_found(cx: &mut TestAppContext) {
    let dir = init(cx);
    let window = open_settings(Some(SettingsPage::About), cx);
    let (_, view) = settings(cx);
    cx.update_window(window, |_, window, _| {
        for id in ["check-updates", "check-daily", "neo-about-send-feedback"] {
            assert!(window.try_find(id).is_some(), "no {id}");
        }
        assert!(window.try_find("open-download").is_none());
    })
    .expect("window is open");
    assert_eq!(said(window, cx), "");
    // A newer release: its version, its notes and the button to its page.
    let newer = Release {
        version: Version::parse("9.0.0").expect("a version"),
        notes: "表格和演示文稿都有了界面。".into(),
        page: "https://github.com/EggFine/Kernova/releases/tag/v9.0.0".into(),
    };
    cx.update(|cx| view.update(cx, |this, cx| this.checked(Ok(Found::Newer(newer)), cx)));
    settle(cx);
    assert_eq!(said(window, cx), "Kernova 9.0.0 可以下载了。");
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("open-download").is_some());
        assert!(window.try_find("release-notes").is_some());
    })
    .expect("window is open");
    // Kept, for the badge beside 设置 until it is installed.
    assert_eq!(state(cx).updates.newer.as_deref(), Some("9.0.0"));
    assert!(state(cx).updates.checked_at.is_some());
    assert_eq!(
        cx.update(|cx| super::update_waiting(cx)),
        Version::parse("9.0.0")
    );
    assert_eq!(
        cx.update(|cx| super::entry_label(cx)).as_ref(),
        "设置（有新版本）"
    );
    // Up to date, and why a check found nothing.
    cx.update(|cx| view.update(cx, |this, cx| this.checked(Ok(Found::UpToDate), cx)));
    settle(cx);
    assert_eq!(
        said(window, cx),
        format!("已经是最新版（{}）。", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(state(cx).updates.newer, None);
    assert_eq!(cx.update(|cx| super::entry_label(cx)).as_ref(), "设置");
    for error in [
        CheckError::Offline,
        CheckError::Limited,
        CheckError::NoRelease,
    ] {
        let text = error.said();
        cx.update(|cx| view.update(cx, |this, cx| this.checked(Err(error), cx)));
        settle(cx);
        assert_eq!(said(window, cx), text);
    }
    // 每天自动检查一次 is on until turned off, and kept.
    assert!(state(cx).updates.check_daily);
    click(window, "check-daily", cx);
    assert!(!state(cx).updates.check_daily);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_name_comments_are_signed_with_is_kept(cx: &mut TestAppContext) {
    let dir = init(cx);
    let window = open_settings(Some(SettingsPage::General), cx);
    let account = crate::author::account_name();
    let me = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let comment = crate::author::new_comment(cx);
            (comment.by.author.name().to_owned(), comment.initials)
        })
    };
    assert_eq!(me(cx).0, account, "the account's until one is given");
    let form = settings(cx).1;
    let form = cx
        .update(|cx| form.read(cx).general.clone())
        .expect("its page shows");
    let write = |initials: bool, said: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            let field = form.read(cx).field(initials);
            field.update(cx, |field, cx| field.focus(window, cx));
            window.press("ctrl-a", cx);
            match said {
                "" => window.press("backspace", cx),
                said => window.input(said, cx),
            }
        })
        .expect("window is open");
        settle(cx);
    };
    write(false, " 王小雨 ", cx);
    assert_eq!(me(cx), ("王小雨".to_owned(), "小雨".to_owned()));
    write(true, "WXY", cx);
    assert_eq!(me(cx), ("王小雨".to_owned(), "WXY".to_owned()));
    let kept = std::fs::read_to_string(dir.join("state.json")).expect("written");
    assert!(kept.contains("王小雨"), "{kept}");
    // Empty again, it is the account's.
    write(false, "", cx);
    assert_eq!(me(cx).0, account);
    let _ = std::fs::remove_dir_all(&dir);
}
