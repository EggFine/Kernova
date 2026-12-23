//! 设置: one window for the whole of Kernova, made of neo-ui's own settings
//! pages. 外观 is neo-ui's Appearance page (theme, light or dark, 跟随系统,
//! accent, surface tone, size, motion), put on every window at once and kept
//! for the next run. 关于 is neo-ui's About page: the version, the licence,
//! feedback, the data folder, and 检查更新. 常规 has the name comments are
//! signed with. AI 助手 is the assistant's own
//! form, and 外接工具 the servers it may use tools of. It opens from the start page, from
//! 文件 in each window, and by Ctrl+, anywhere; open already, it comes to the
//! front.

mod general;
#[cfg(test)]
mod tests;
mod update;

pub(crate) use update::Version;

use crate::agents::AgentSettings;
use crate::assistant::{OutsideSettings, ServiceForm};
use crate::state;
use general::GeneralForm;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_look::{Accent, CAPTION, Hex, Look, Mode, Motion, Roundness, Scale, Tone};
use neo_ui::chrome::Titlebar;
use neo_ui::settings::{
    About, AboutIcon, AboutLink, Appearance, Header, NavItem, Picked, SIDEBAR_WIDTH, SettingRow,
    Sidebar,
};
use neo_ui::{Button, SmoothScroll, Switch};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use update::{CheckError, Found};

actions!(kernova_settings, [OpenSettings]);

/// Kernova's page on GitHub.
const REPOSITORY: &str = "https://github.com/EggFine/Kernova";
/// Where to tell of a problem or an idea.
const ISSUES: &str = "https://github.com/EggFine/Kernova/issues";

/// How long after one check the next one waits, when checking by itself.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) fn init(cx: &mut App) {
    let key = if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    };
    // From anywhere, as in Word and most apps.
    cx.bind_keys([KeyBinding::new(key, OpenSettings, None)]);
    cx.on_action(|_: &OpenSettings, cx| open_settings(None, cx));
    let seen = crate::workspace::system_mode(cx.window_appearance());
    cx.set_global(SystemSeen(seen));
}

// ----- The look, kept ---------------------------------------------------------------

/// The look as kept in `state.json`: each choice by the name neo-look stores
/// it under, and whether light and dark follow the system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedLook {
    pub follow_system: bool,
    /// The system's light or dark when the look was kept: while it follows
    /// the system, light or dark picked by hand holds until the system goes
    /// the other way, after a restart too. Empty in files kept before.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system: String,
    pub mode: String,
    pub accent: String,
    pub custom_accent: String,
    pub tone: String,
    pub custom_tone: String,
    pub roundness: String,
    pub scale: String,
    pub motion: String,
}

impl Default for SavedLook {
    fn default() -> Self {
        Self::from_look(&Look::default(), true)
    }
}

impl SavedLook {
    pub fn from_look(look: &Look, follow_system: bool) -> Self {
        SavedLook {
            follow_system,
            system: String::new(),
            mode: look.mode().id().to_owned(),
            accent: look.accent().id().to_owned(),
            custom_accent: look.custom_accent().text(),
            tone: look.tone().id().to_owned(),
            custom_tone: look.custom_tone().text(),
            roundness: look.roundness().id().to_owned(),
            scale: look.scale().id().to_owned(),
            motion: look.motion().id().to_owned(),
        }
    }

    /// The look kept; a choice no longer known is left as it is by default.
    pub fn look(&self) -> Look {
        let mut look = Look::default();
        if let Some(mode) = Mode::named(&self.mode) {
            look = look.with_mode(mode);
        }
        match Accent::named(&self.accent) {
            Some(Accent::Custom) => {
                if let Some(colour) = Hex::written(&self.custom_accent) {
                    look = look.with_custom_accent(colour);
                }
            }
            Some(accent) => look = look.with_accent(accent),
            None => {}
        }
        match Tone::named(&self.tone) {
            Some(Tone::Custom) => {
                if let Some(colour) = Hex::written(&self.custom_tone) {
                    look = look.with_custom_tone(colour);
                }
            }
            Some(tone) => look = look.with_tone(tone),
            None => {}
        }
        if let Some(roundness) = Roundness::named(&self.roundness) {
            look = look.with_roundness(roundness);
        }
        if let Some(scale) = Scale::named(&self.scale) {
            look = look.with_scale(scale);
        }
        if let Some(motion) = Motion::named(&self.motion) {
            look = look.with_motion(motion);
        }
        look
    }
}

/// Whether light and dark follow the system: until the person picks one.
pub(crate) fn follows_system(cx: &App) -> bool {
    state::current(cx)
        .look
        .is_none_or(|look| look.follow_system)
}

/// The look Kernova starts with: the one kept; while it follows the system,
/// light or dark as the system is, unless it was picked by hand and the
/// system has not changed since.
pub(crate) fn starting_look(cx: &App) -> Look {
    let saved = state::current(cx).look.unwrap_or_default();
    let look = saved.look();
    let system = crate::workspace::system_mode(cx.window_appearance());
    if saved.follow_system && saved.system != system.id() {
        look.with_mode(system)
    } else {
        look
    }
}

/// The system's light or dark as last seen. A window that opens tells its
/// appearance as well, which is not the system changing: light or dark
/// picked by hand stays until the system really goes the other way.
struct SystemSeen(neo_look::Mode);

impl Global for SystemSeen {}

/// What each window does when the system goes from light to dark or back:
/// the look follows, unless the person turned 跟随系统 off.
pub(crate) fn system_appearance_changed(window: &Window, cx: &mut App) {
    let mode = crate::workspace::system_mode(window.appearance());
    let seen = cx.try_global::<SystemSeen>().map(|seen| seen.0);
    cx.set_global(SystemSeen(mode));
    if seen.is_none_or(|seen| seen == mode) || !follows_system(cx) {
        return;
    }
    if neo_look::chosen(cx).mode() != mode {
        neo_look::choose(neo_look::chosen(cx).with_mode(mode), cx);
        cx.refresh_windows();
    }
}

/// Puts `look` on every window, and keeps it.
fn put_on(look: Look, follow_system: bool, cx: &mut App) {
    neo_look::choose(look.clone(), cx);
    let system = cx.try_global::<SystemSeen>().map_or_else(
        || crate::workspace::system_mode(cx.window_appearance()),
        |seen| seen.0,
    );
    state::update(cx, |state| {
        state.look = Some(SavedLook {
            system: system.id().to_owned(),
            ..SavedLook::from_look(&look, follow_system)
        });
    });
    cx.refresh_windows();
}

// ----- Updates, kept ----------------------------------------------------------------

/// 检查更新 as kept: whether Kernova checks by itself once a day, when it
/// last did, and the newer version it found, if any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdatePrefs {
    pub check_daily: bool,
    /// Seconds since 1970, in UTC.
    pub checked_at: Option<u64>,
    pub newer: Option<String>,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        UpdatePrefs {
            check_daily: true,
            checked_at: None,
            newer: None,
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The newer version found and not yet installed, for the badge beside 设置.
pub(crate) fn update_waiting(cx: &App) -> Option<Version> {
    let newer = Version::parse(state::current(cx).updates.newer.as_deref()?)?;
    (newer > Version::current()).then_some(newer)
}

/// What 文件's 设置 is called: with 有新版本 while a newer version waits.
pub(crate) fn entry_label(cx: &App) -> SharedString {
    if update_waiting(cx).is_some() {
        "设置（有新版本）".into()
    } else {
        "设置".into()
    }
}

/// Keeps what a check found.
fn keep_result(result: &Result<Found, CheckError>, cx: &mut App) {
    state::update(cx, |state| {
        state.updates.checked_at = Some(now_secs());
        match result {
            Ok(Found::Newer(release)) => state.updates.newer = Some(release.version.to_string()),
            Ok(Found::UpToDate) => state.updates.newer = None,
            // A failed check says nothing new.
            Err(_) => {}
        }
    });
}

/// At start: checks in the background once a day, unless turned off. Waits
/// for nothing, and shows what it finds only as the badge beside 设置.
pub(crate) fn check_daily(cx: &mut App) {
    let prefs = state::current(cx).updates;
    let due = prefs
        .checked_at
        .is_none_or(|at| now_secs().saturating_sub(at) >= CHECK_EVERY.as_secs());
    if !prefs.check_daily || !due {
        return;
    }
    let check = cx.background_spawn(async { update::check() });
    cx.spawn(async move |cx| {
        let result = check.await;
        cx.update(|cx| {
            keep_result(&result, cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

// ----- The window -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    General,
    Appearance,
    Assistant,
    /// The servers whose tools the assistant may use.
    Outside,
    About,
}

impl SettingsPage {
    const ALL: [SettingsPage; 5] = [
        Self::General,
        Self::Appearance,
        Self::Assistant,
        Self::Outside,
        Self::About,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Appearance => "appearance",
            Self::Assistant => "assistant",
            Self::Outside => "outside",
            Self::About => "about",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "常规",
            Self::Appearance => "外观",
            Self::Assistant => "AI 助手",
            Self::Outside => "外接工具",
            Self::About => "关于",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::General => IconName::SlidersHorizontal,
            Self::Appearance => IconName::Palette,
            Self::Assistant => IconName::Sparkles,
            Self::Outside => IconName::Plug,
            Self::About => IconName::Info,
        }
    }
}

/// The settings window open, to come back to rather than open another.
struct OpenWindow {
    window: AnyWindowHandle,
    view: WeakEntity<SettingsWindow>,
}

impl Global for OpenWindow {}

/// Opens the settings at `page`, or at the page it was on; open already, it
/// comes to the front.
pub(crate) fn open_settings(page: Option<SettingsPage>, cx: &mut App) {
    let open = cx
        .try_global::<OpenWindow>()
        .map(|open| (open.window, open.view.clone()));
    if let Some((window, view)) = open
        && let Some(view) = view.upgrade()
        && cx.windows().contains(&window)
    {
        if let Some(page) = page {
            view.update(cx, |this, cx| this.show(page, cx));
        }
        // From the settings window itself, it is in front already.
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(960.), px(700.)), cx)),
        titlebar: Some(crate::workspace::titlebar_options()),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(640.), px(480.))),
        app_id: Some("kernova".into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let view =
            cx.new(|cx| SettingsWindow::new(page.unwrap_or(SettingsPage::Appearance), window, cx));
        cx.set_global(OpenWindow {
            window: window.window_handle(),
            view: view.downgrade(),
        });
        view
    })
    .detach_and_log_err(cx);
}

/// Where 检查更新 is.
#[derive(Clone, Debug, PartialEq)]
enum Checking {
    Not,
    Busy,
    Done(Result<Found, CheckError>),
}

pub(crate) struct SettingsWindow {
    page: SettingsPage,
    focus: FocusHandle,
    nav: SmoothScroll,
    /// 常规's form, made when the page is first shown.
    general: Option<Entity<GeneralForm>>,
    /// AI 助手's form, made when the page is first shown.
    assistant: Option<Entity<ServiceForm>>,
    agents: Option<Entity<AgentSettings>>,
    outside: Option<Entity<OutsideSettings>>,
    checking: Checking,
    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    fn new(page: SettingsPage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window.set_window_title("设置 - Kernova");
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            system_appearance_changed(window, cx)
        });
        SettingsWindow {
            page,
            focus,
            nav: SmoothScroll::new(),
            general: None,
            assistant: None,
            agents: None,
            outside: None,
            checking: Checking::Not,
            _subscriptions: vec![appearance],
        }
    }

    #[cfg(test)]
    pub(crate) fn assistant(&self) -> Option<Entity<ServiceForm>> {
        self.assistant.clone()
    }

    #[cfg(test)]
    pub(crate) fn outside(&self) -> Option<Entity<OutsideSettings>> {
        self.outside.clone()
    }

    fn show(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// 检查更新, in the background.
    fn check_now(&mut self, cx: &mut Context<Self>) {
        if self.checking == Checking::Busy {
            return;
        }
        self.checking = Checking::Busy;
        cx.notify();
        let check = cx.background_spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let result = check.await;
            let _ = this.update(cx, |this, cx| this.checked(result, cx));
        })
        .detach();
    }

    /// What a check found, shown and kept.
    fn checked(&mut self, result: Result<Found, CheckError>, cx: &mut Context<Self>) {
        keep_result(&result, cx);
        self.checking = Checking::Done(result);
        cx.notify();
        cx.refresh_windows();
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let mark = Icon::new(IconName::Settings)
            .size_5()
            .text_color(cx.theme().primary);
        let title = div()
            .id("settings-title")
            .text_sm()
            .text_color(cx.theme().foreground)
            .child("设置");
        let titlebar = Titlebar::new("Kernova", mark)
            .navigation(false)
            .mode_toggle(false)
            .center(title);
        if !cfg!(target_os = "linux") {
            return titlebar;
        }
        titlebar
            .on_minimize(|window, _| window.minimize_window())
            .on_maximize(|window, _| window.zoom_window())
            .on_close(|window, _| window.remove_window())
    }

    /// 外观: neo-ui's page, each choice put on every window at once and
    /// kept. 跟随系统 off, light and dark stay as picked.
    fn appearance_page(&self, width: Pixels, cx: &App) -> AnyElement {
        let look = neo_look::chosen(cx);
        let follow = follows_system(cx);
        Appearance::new(look.clone())
            .active_theme_id(neo_look::active_theme_preset_id(&look))
            .locale(neo_i18n::current_locale())
            .follow_system(follow)
            .os_capabilities(false, false)
            .supports_picture_backdrop(false)
            .content_width(width)
            .on_select_theme(|picked: &Picked<SharedString>, _, cx| {
                if picked.value.as_ref() == neo_look::THEME_PRESET_CUSTOM {
                    return;
                }
                if let Some(preset) = neo_look::find_theme_preset(&picked.value) {
                    put_on(
                        preset.apply_to(neo_look::chosen(cx)),
                        follows_system(cx),
                        cx,
                    );
                }
            })
            // As the page's own note says: picked by hand while it follows
            // the system, light or dark changes with the system next time.
            .on_select_mode(|picked: &Picked<Mode>, _, cx| {
                put_on(
                    neo_look::chosen(cx).with_mode(picked.value),
                    follows_system(cx),
                    cx,
                )
            })
            .on_toggle_follow_system(|follow: &bool, window, cx| {
                let look = neo_look::chosen(cx);
                let look = if *follow {
                    look.with_mode(crate::workspace::system_mode(window.appearance()))
                } else {
                    look
                };
                put_on(look, *follow, cx)
            })
            .on_select_accent(|picked: &Picked<Accent>, _, cx| {
                put_on(
                    neo_look::chosen(cx).with_accent(picked.value),
                    follows_system(cx),
                    cx,
                )
            })
            .on_select_tone(|picked: &Picked<Tone>, _, cx| {
                put_on(
                    neo_look::chosen(cx).with_tone(picked.value),
                    follows_system(cx),
                    cx,
                )
            })
            .on_select_scale(|scale: &Scale, _, cx| {
                put_on(
                    neo_look::chosen(cx).with_scale(*scale),
                    follows_system(cx),
                    cx,
                )
            })
            .on_select_motion(|motion: &Motion, _, cx| {
                put_on(
                    neo_look::chosen(cx).with_motion(*motion),
                    follows_system(cx),
                    cx,
                )
            })
            // Kernova's own words are Chinese only for now, so the page says
            // so in place of neo-ui's choice of language.
            .wrap_section(|section, content, cx| {
                if section != "language" {
                    return content;
                }
                div().w_full().child(
                    SettingRow::new("界面语言")
                        .note("Kernova 的界面暂时只有中文。")
                        .control(
                            div()
                                .text_size(neo_look::BODY)
                                .text_color(cx.theme().muted_foreground)
                                .child("简体中文"),
                        )
                        .wide(true),
                )
            })
            .into_any_element()
    }

    /// 关于: neo-ui's page, with Kernova's version, licence and 检查更新.
    fn about_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let icon = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.primary.opacity(0.12))
            .child(
                Icon::new(IconName::FilePlus)
                    .size_7()
                    .text_color(theme.primary),
            );
        let data = state::data_dir();
        let mut about = About::new(AboutIcon::from_element(icon), "Kernova", version_label())
            .website_url(REPOSITORY)
            .website_label("github.com/EggFine/Kernova")
            .feedback_desc("遇到问题，或者有想法，可以在 GitHub 上开一个 issue。")
            .feedback_url(ISSUES)
            .legal(
                vec![
                    "Kernova 采用双重授权：GPL-3.0-only，或者向 EggFine 购买商业授权。".into(),
                    "只在内部使用、不对外发布时，不用公开源码，也不用付费。".into(),
                    "版权所有 © 2026 EggFine".into(),
                ],
                vec![
                    AboutLink::new(
                        "license",
                        "许可证",
                        format!("{REPOSITORY}/blob/main/LICENSE"),
                    ),
                    AboutLink::new(
                        "commercial",
                        "商业授权",
                        format!("{REPOSITORY}/blob/main/COMMERCIAL.md"),
                    ),
                ],
                vec!["Kernova 用到的 neo-ui 和第三方库按各自的许可证授权。".into()],
            )
            .updates_slot(self.updates(cx));
        if test_build().is_some() {
            about = about.channel_badge("测试版");
        }
        if let Some(dir) = data {
            about = about
                .data_dir_display(dir.display().to_string())
                .on_open_data_dir(move |_, cx| {
                    let _ = std::fs::create_dir_all(&dir);
                    cx.open_with_system(&dir)
                });
        }
        about.into_any_element()
    }

    /// 检查更新 and what it found; 每天自动检查一次.
    fn updates(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let busy = self.checking == Checking::Busy;
        let said = match &self.checking {
            Checking::Not => update_waiting(cx).map_or(String::new(), |newer| {
                format!("上次检查时发现了新版本 {newer}。")
            }),
            Checking::Busy => "正在检查…".to_owned(),
            Checking::Done(Ok(Found::UpToDate)) => {
                format!("已经是最新版（{}）。", Version::current())
            }
            Checking::Done(Ok(Found::Newer(release))) => {
                format!("Kernova {} 可以下载了。", release.version)
            }
            Checking::Done(Err(error)) => error.said().to_owned(),
        };
        let newer = match &self.checking {
            Checking::Done(Ok(Found::Newer(release))) => Some(release.clone()),
            _ => None,
        };
        let daily = state::current(cx).updates.check_daily;
        v_flex()
            .id("updates")
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("check-updates")
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label("检查更新")
                            .loading(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.check_now(cx))),
                    )
                    .child(
                        div()
                            .id("updates-said")
                            .text_size(CAPTION)
                            .text_color(muted)
                            .child(said.clone())
                            .aria_label(said)
                            .test_support(),
                    ),
            )
            .when_some(newer, |updates, release| {
                let page = release.page.clone();
                updates.child(
                    v_flex()
                        .gap_2()
                        .p_3()
                        .rounded(neo_look::radius_lg(cx))
                        .border_1()
                        .border_color(border)
                        .when(!release.notes.is_empty(), |notes| {
                            notes.child(
                                div()
                                    .id("release-notes")
                                    .test_support()
                                    .max_h(rems(12.))
                                    .overflow_y_scroll()
                                    .text_size(CAPTION)
                                    .whitespace_normal()
                                    .child(release.notes.clone()),
                            )
                        })
                        .child(
                            h_flex().child(
                                Button::new("open-download")
                                    .primary()
                                    .icon(IconName::ExternalLink)
                                    .label("打开下载页")
                                    .tooltip("在浏览器里打开这个版本的下载页")
                                    .on_click(move |_, _, cx| cx.open_url(&page)),
                            ),
                        ),
                )
            })
            .child(
                Switch::new("check-daily")
                    .checked(daily)
                    .label("每天自动检查一次")
                    .on_click(|on: &bool, _, cx| {
                        let on = *on;
                        state::update(cx, |state| state.updates.check_daily = on);
                        cx.refresh_windows();
                    }),
            )
            .child(
                div()
                    .text_size(CAPTION)
                    .text_color(muted)
                    .child("检查时只告诉 GitHub 现在的版本号。Kernova 不会自己下载或替换程序，新版本请在下载页下载。"),
            )
            .into_any_element()
    }
}

/// The commit a test build was made from, which CI sets; none for a
/// release or a build of one's own.
fn test_build() -> Option<&'static str> {
    option_env!("KERNOVA_COMMIT")
        .filter(|commit| commit.len() >= 7)
        .map(|commit| &commit[..7])
}

/// The version as 关于 shows it: with the commit for a test build.
fn version_label() -> String {
    match test_build() {
        Some(commit) => format!("{}（{commit}）", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_owned(),
    }
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        let page = self.page;
        let items = SettingsPage::ALL
            .map(|each| NavItem::new(each.id(), each.icon(), each.label()).active(each == page))
            .to_vec();
        let shown = cx.entity().downgrade();
        let sidebar =
            Sidebar::new(&self.nav)
                .items(items)
                .on_select(move |id: &SharedString, _, cx| {
                    if let Some(page) = SettingsPage::ALL
                        .into_iter()
                        .find(|page| page.id() == id.as_ref())
                    {
                        let _ = shown.update(cx, |this, cx| this.show(page, cx));
                    }
                });
        // The page sits in the header's column, 48rem at most with 1.5rem
        // each side, so that the title and the page start in one line.
        let rem = window.rem_size();
        let column = (window.viewport_size().width - rem * SIDEBAR_WIDTH.0).min(rem * 48.);
        let width = column - rem * 3.;
        let content = match page {
            SettingsPage::General => self
                .general
                .get_or_insert_with(|| cx.new(|cx| GeneralForm::new(window, cx)))
                .clone()
                .into_any_element(),
            SettingsPage::Appearance => self.appearance_page(width, cx),
            SettingsPage::Assistant => {
                let form = self
                    .assistant
                    .get_or_insert_with(|| cx.new(|cx| ServiceForm::new(window, cx)));
                let agents = self
                    .agents
                    .get_or_insert_with(|| cx.new(AgentSettings::new));
                v_flex()
                    .gap_6()
                    .child(form.clone())
                    .child(agents.clone())
                    .into_any_element()
            }
            SettingsPage::Outside => self
                .outside
                .get_or_insert_with(|| cx.new(OutsideSettings::new))
                .clone()
                .into_any_element(),
            SettingsPage::About => self.about_page(cx),
        };
        v_flex()
            .id("settings")
            .key_context("Settings")
            .track_focus(&self.focus)
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(self.title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(sidebar.h_full())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(Header::new(page.label()).background(background))
                            .child(
                                div()
                                    .id(("settings-page", page as usize))
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .child(
                                        div()
                                            .mx_auto()
                                            .w_full()
                                            .max_w(rems(48.))
                                            .px_6()
                                            .pt_6()
                                            .pb_8()
                                            .child(content),
                                    )
                                    .test_support(),
                            ),
                    ),
            )
    }
}
