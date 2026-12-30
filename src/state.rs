//! What Kernova remembers from one run to the next: the documents used
//! lately, for the 打开 page of the backstage, where the window was, the
//! look chosen in 设置, what 检查更新 last found and which AI service was
//! chosen. The keys to those are in the system's credential store, not here.
//!
//! It is one JSON file in the user's application data, beside the recovery
//! copies. A file that is missing or cannot be read is a fresh start; one
//! that cannot be written is left as it was, since neither is worth an
//! error to the person.

use gpui_kit::{App, Bounds, Global, Pixels, Size, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// How many documents the list keeps, as many as Word's
/// `RecentFiles.Maximum` on this machine.
pub const MAX_RECENT: usize = 50;

/// The least size a window is restored at: the window's own least size.
const LEAST_WIDTH: f32 = 480.;
const LEAST_HEIGHT: f32 = 320.;

/// The user's application data directory for Kernova, if the system says
/// where that goes.
pub fn data_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if cfg!(windows) {
        Some(PathBuf::from(var("LOCALAPPDATA")?).join("Kernova"))
    } else if cfg!(target_os = "macos") {
        Some(PathBuf::from(var("HOME")?).join("Library/Application Support/Kernova"))
    } else {
        Some(
            var("XDG_STATE_HOME")
                .map(PathBuf::from)
                .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/state")))?
                .join("kernova"),
        )
    }
}

/// The documents used lately, the latest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecentFiles(Vec<PathBuf>);

impl RecentFiles {
    pub fn paths(&self) -> &[PathBuf] {
        &self.0
    }

    /// Puts a document first, taking it out of where it was, and drops the
    /// oldest past [`MAX_RECENT`].
    pub fn add(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.0.retain(|kept| !same_path(kept, &path));
        if kernova_text::sensitive(&path) {
            return;
        }
        self.0.insert(0, path);
        self.0.truncate(MAX_RECENT);
    }

    /// Takes a document out of the list.
    pub fn remove(&mut self, path: &Path) {
        self.0.retain(|kept| !same_path(kept, path));
    }
}

/// Whether two paths name the same file: on Windows, whatever the case of
/// their letters or the way their separators lean.
fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let key = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
        key(a) == key(b)
    } else {
        a == b
    }
}

/// Both platform displays and GPUI's viewport use logical pixels. Applying
/// the scale factor again would make the window too small at 150–200% DPI.
pub fn centered(preferred: Size<Pixels>, cx: &App) -> WindowBounds {
    let Some(display) = cx.active_display().or_else(|| cx.primary_display()) else {
        return WindowBounds::centered(None, preferred, cx);
    };
    let usable = display.bounds().size;
    let fit = size(
        preferred
            .width
            .min((usable.width - px(32.)).max(px(LEAST_WIDTH))),
        preferred
            .height
            .min((usable.height - px(64.)).max(px(LEAST_HEIGHT))),
    );
    WindowBounds::centered(Some(display.id()), fit, cx)
}

/// Keep the user's choices independent on narrow and regular windows.
#[derive(Debug, Clone, Copy)]
pub struct RibbonVisibility {
    pub wide: bool,
    narrow: bool,
}
impl Default for RibbonVisibility {
    fn default() -> Self {
        Self {
            wide: false,
            narrow: true,
        }
    }
}
impl RibbonVisibility {
    fn compact(size: Size<Pixels>) -> bool {
        size.width < px(680.) || size.height < px(460.)
    }
    pub fn folded(&self, window: &Window) -> bool {
        if Self::compact(window.viewport_size()) {
            self.narrow
        } else {
            self.wide
        }
    }
    pub fn set(&mut self, folded: bool, window: &Window) {
        if Self::compact(window.viewport_size()) {
            self.narrow = folded;
        } else {
            self.wide = folded;
        }
    }
    pub fn toggle(&mut self, window: &Window) {
        self.set(!self.folded(window), window);
    }
}

/// Where the window was and how large, in the screen's logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindow {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl SavedWindow {
    pub fn of(bounds: WindowBounds) -> Self {
        let (restore, maximized) = match bounds {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
        };
        SavedWindow {
            x: restore.origin.x.into(),
            y: restore.origin.y.into(),
            width: restore.size.width.into(),
            height: restore.size.height.into(),
            maximized,
        }
    }

    /// The bounds to open the window with, if they are on one of the
    /// `displays`: its title bar at least partly on one, and at least the
    /// window's least size.
    pub fn restore(&self, displays: &[Bounds<Pixels>]) -> Option<WindowBounds> {
        let width = self.width.max(LEAST_WIDTH);
        let height = self.height.max(LEAST_HEIGHT);
        if !(self.x.is_finite() && self.y.is_finite() && width.is_finite() && height.is_finite()) {
            return None;
        }
        // The top strip of the window, where it is dragged from.
        let grip = Bounds::new(point(px(self.x), px(self.y)), size(px(width), px(32.)));
        // Prefer the display holding most of the title bar. After a DPI
        // change or docking transition the old extent may no longer fit.
        let screen = displays
            .iter()
            .filter_map(|display| {
                let overlap = display.intersect(&grip);
                (overlap.size.width >= px(64.) && overlap.size.height > px(0.))
                    .then_some((display, overlap.size.width))
            })
            .max_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)))?
            .0;
        let width = px(width).min(screen.size.width.max(px(LEAST_WIDTH)));
        let height = px(height).min(screen.size.height.max(px(LEAST_HEIGHT)));
        let x = px(self.x).min(screen.right() - width).max(screen.left());
        let y = px(self.y).min(screen.bottom() - height).max(screen.top());
        let bounds = Bounds::new(point(x, y), size(width, height));
        Some(if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        })
    }
}

/// Everything remembered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    pub recent: RecentFiles,
    pub pinned: RecentFiles,
    pub shortcuts: [String; 3],
    pub extensions: Vec<crate::extensions::Extension>,
    pub window: Option<SavedWindow>,
    /// The look chosen in 设置; none until one is.
    pub look: Option<crate::settings::SavedLook>,
    /// 检查更新.
    pub updates: crate::settings::UpdatePrefs,
    /// The AI assistant's service and model. Its keys are not here.
    pub ai: crate::assistant::AiPrefs,
    /// Whether AI tools outside Kernova may work on the open files.
    pub agents: crate::agents::AgentPrefs,
    /// 演示文稿's choices kept from one show to the next.
    pub slides: crate::slides::SlidePrefs,
    /// Whose name comments and changes made here have.
    pub author: crate::author::AuthorPrefs,
    /// What typing in sheets does beside the cells typed into.
    pub typing: crate::workbook::TypingPrefs,
    /// How the pane of a document's styles shows them.
    pub styles: crate::workspace::StylePaneLook,
    pub markdown_mode: Option<String>,
    pub text_session: Vec<PathBuf>,
    pub raw_session: Vec<PathBuf>,
    pub wiki_libraries: Vec<PathBuf>,
    pub markdown_split: Option<u16>,
    pub markdown_outline: Option<bool>,
}

impl AppState {
    pub fn is_pinned(&self, path: &Path) -> bool {
        self.pinned.paths().iter().any(|p| same_path(p, path))
    }
    pub fn toggle_pin(&mut self, path: &Path) {
        if self.is_pinned(path) {
            self.pinned.remove(path);
            if !self.recent.paths().iter().any(|p| same_path(p, path)) {
                self.recent.add(path);
            }
        } else {
            self.pinned.add(path);
        }
    }
    pub fn forget(&mut self, path: &Path) {
        self.pinned.remove(path);
        self.recent.remove(path);
    }
    pub fn listed(&self) -> impl Iterator<Item = &PathBuf> {
        self.pinned.paths().iter().chain(
            self.recent
                .paths()
                .iter()
                .filter(|path| !self.is_pinned(path)),
        )
    }
}
pub fn pinned(path: &Path, cx: &App) -> bool {
    cx.try_global::<StateStore>()
        .is_some_and(|store| store.state().is_pinned(path))
}

/// The file the state is kept in, and the state as last read or changed.
pub struct StateStore {
    file: Option<PathBuf>,
    state: AppState,
}

impl Global for StateStore {}

impl StateStore {
    /// The user's own, in their application data.
    pub fn for_user() -> Self {
        Self::at(data_dir().map(|dir| dir.join("state.json")))
    }

    /// Kept in `file`, or, with none, only for this run.
    pub fn at(file: Option<PathBuf>) -> Self {
        let state = file.as_deref().and_then(read).unwrap_or_default();
        StateStore { file, state }
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Takes in what another Kernova wrote since. Whether that changed
    /// anything.
    pub fn read_again(&mut self) -> bool {
        let written = self.file.as_deref().and_then(read);
        let Some(written) = written.filter(|written| *written != self.state) else {
            return false;
        };
        self.state = written;
        true
    }

    /// Changes the state and writes it out, with what another Kernova has
    /// changed in it left as that is.
    pub fn update(&mut self, change: impl FnOnce(&mut AppState)) {
        self.read_again();
        let before = self.state.clone();
        change(&mut self.state);
        if self.state != before
            && let Some(file) = &self.file
        {
            write(file, &self.state);
        }
    }
}

fn read(file: &Path) -> Option<AppState> {
    let bytes = fs::read(file).ok()?;
    let mut state: AppState = serde_json::from_slice(&bytes).ok()?;
    state.recent.0.retain(|p| !kernova_text::sensitive(p));
    state.pinned.0.retain(|p| !kernova_text::sensitive(p));
    state.text_session.retain(|p| !kernova_text::sensitive(p));
    state.raw_session.retain(|p| state.text_session.contains(p));
    Some(state)
}

/// Writes beside the file first, then puts it in place, so a crash midway
/// leaves the old state whole.
fn write(file: &Path, state: &AppState) {
    let Ok(json) = serde_json::to_vec_pretty(state) else {
        return;
    };
    let written = file
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| {
            let temp = file.with_extension("json.tmp");
            fs::write(&temp, json)?;
            fs::rename(&temp, file)
        });
    if let Err(error) = written {
        log::warn!(
            "could not keep Kernova's state in {}: {error}",
            file.display()
        );
    }
}

/// Changes the remembered state, if there is a store.
pub fn update(cx: &mut App, change: impl FnOnce(&mut AppState)) {
    if cx.has_global::<StateStore>() {
        cx.global_mut::<StateStore>().update(change);
    }
}

/// The remembered state, or a fresh one with no store.
pub fn current(cx: &App) -> AppState {
    cx.try_global::<StateStore>()
        .map(|store| store.state().clone())
        .unwrap_or_default()
}

pub(crate) fn private_notice() -> neo_ui::Toast {
    neo_ui::Toast::warning("此文件不记录到最近使用，不生成自动恢复副本和共享预览。请及时手动保存。")
        .title("敏感文件")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kernova-state-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("state.json")
    }

    #[test]
    fn sensitive_files_never_enter_recents_or_survive_session_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut state = AppState::default();
        for ext in ["md", "kns", "knp", "docx", "yaml"] {
            let file = dir.path().join(format!("secret-data.{ext}"));
            state.recent.add(&file);
            assert!(state.recent.paths().is_empty());
            state.pinned.0.push(file.clone());
            state.text_session.push(file.clone());
            state.raw_session.push(file);
        }
        write(&path, &state);
        let state = read(&path).unwrap();
        assert!(
            state.pinned.paths().is_empty()
                && state.text_session.is_empty()
                && state.raw_session.is_empty()
        );
    }

    #[test]
    fn pins_survive_eviction_and_unpin_restores_recent() {
        let path = at("方案.doc");
        let mut state: AppState = serde_json::from_str(r#"{"recent":[]}"#).unwrap();
        state.recent.add(&path);
        state.toggle_pin(&path);
        assert_eq!(state.listed().count(), 1);
        for n in 0..MAX_RECENT + 2 {
            state.recent.add(&at(&format!("项目{n}.knd")));
        }
        let mut copy: AppState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(copy.listed().next(), Some(&path));
        copy.toggle_pin(&path);
        assert_eq!(copy.recent.paths()[0], path);
        copy.toggle_pin(&path);
        copy.forget(&path);
        assert!(!copy.listed().any(|p| p == &path));
    }
    fn paths(recent: &RecentFiles) -> Vec<String> {
        recent
            .paths()
            .iter()
            .map(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    fn at(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    #[test]
    fn the_latest_document_comes_first_and_only_once() {
        let mut recent = RecentFiles::default();
        recent.add(&at("一.knd"));
        recent.add(&at("二.docx"));
        recent.add(&at("三.md"));
        assert_eq!(paths(&recent), ["三.md", "二.docx", "一.knd"]);
        // Opened again, it moves to the top and is not listed twice.
        recent.add(&at("一.knd"));
        assert_eq!(paths(&recent), ["一.knd", "三.md", "二.docx"]);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_case_and_separators_of_a_path_do_not_make_it_another() {
        let mut recent = RecentFiles::default();
        recent.add(Path::new(r"C:\Docs\Report.docx"));
        recent.add(Path::new("c:/docs/REPORT.DOCX"));
        assert_eq!(recent.paths().len(), 1);
        recent.remove(Path::new(r"C:\DOCS\report.docx"));
        assert!(recent.paths().is_empty());
    }

    #[test]
    fn the_list_keeps_as_many_as_word_and_drops_the_oldest() {
        let mut recent = RecentFiles::default();
        for index in 0..MAX_RECENT + 5 {
            recent.add(&at(&format!("文档{index}.knd")));
        }
        assert_eq!(recent.paths().len(), MAX_RECENT);
        let names = paths(&recent);
        assert_eq!(names[0], format!("文档{}.knd", MAX_RECENT + 4));
        assert!(!names.contains(&"文档0.knd".to_owned()));
        assert!(names.contains(&"文档5.knd".to_owned()));
    }

    #[test]
    fn a_document_taken_out_is_gone_and_the_rest_keep_their_order() {
        let mut recent = RecentFiles::default();
        for name in ["一.knd", "二.knd", "三.knd"] {
            recent.add(&at(name));
        }
        recent.remove(&at("二.knd"));
        assert_eq!(paths(&recent), ["三.knd", "一.knd"]);
        recent.remove(&at("没有的.knd"));
        assert_eq!(paths(&recent), ["三.knd", "一.knd"]);
    }

    #[test]
    fn a_relative_path_is_kept_whole() {
        let mut recent = RecentFiles::default();
        recent.add(Path::new("相对.knd"));
        assert!(recent.paths()[0].is_absolute());
    }

    #[test]
    fn the_state_comes_back_from_its_file() {
        let file = temp_file("round-trip");
        let mut store = StateStore::at(Some(file.clone()));
        store.update(|state| {
            state.recent.add(&at("报告.docx"));
            state.window = Some(SavedWindow {
                x: 100.,
                y: 80.,
                width: 1200.,
                height: 900.,
                maximized: false,
            });
        });
        let again = StateStore::at(Some(file.clone()));
        assert_eq!(again.state(), store.state());
        let _ = fs::remove_dir_all(file.parent().expect("a directory"));
    }

    #[test]
    fn two_that_run_at_once_keep_what_the_other_changed() {
        let file = temp_file("two");
        let mut one = StateStore::at(Some(file.clone()));
        let mut two = StateStore::at(Some(file.clone()));
        one.update(|state| state.recent.add(&at("一.knd")));
        two.update(|state| state.recent.add(&at("二.knd")));
        assert_eq!(paths(&two.state().recent), ["二.knd", "一.knd"]);
        assert!(one.read_again());
        assert_eq!(one.state(), two.state());
        assert!(!one.read_again());
        let _ = fs::remove_dir_all(file.parent().expect("a directory"));
    }

    #[test]
    fn a_damaged_or_missing_file_is_a_fresh_start() {
        let file = temp_file("damaged");
        assert_eq!(
            StateStore::at(Some(file.clone())).state(),
            &AppState::default()
        );
        fs::create_dir_all(file.parent().expect("a directory")).expect("make the directory");
        fs::write(&file, b"{ not json").expect("write");
        assert_eq!(
            StateStore::at(Some(file.clone())).state(),
            &AppState::default()
        );
        // An older file without the window, or with fields to come, reads.
        fs::write(&file, br#"{"recent":["C:\\a.knd"],"later":1}"#).expect("write");
        let state = StateStore::at(Some(file.clone())).state().clone();
        assert_eq!(state.recent.paths().len(), 1);
        assert_eq!(state.window, None);
        let _ = fs::remove_dir_all(file.parent().expect("a directory"));
    }

    #[test]
    fn logical_window_size_after_monitor_or_dpi_change() {
        let screens = [
            Bounds::new(point(px(-960.), px(0.)), size(px(960.), px(600.))),
            Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))),
        ];
        let window = SavedWindow {
            x: -930.,
            y: 90.,
            width: 1300.,
            height: 820.,
            maximized: false,
        };
        assert_eq!(
            window.restore(&screens),
            Some(WindowBounds::Windowed(screens[0]))
        );
        assert!(RibbonVisibility::compact(size(px(520.), px(600.))));
        assert!(RibbonVisibility::compact(size(px(1260.), px(432.))));
        assert!(!RibbonVisibility::compact(size(px(800.), px(640.))));
    }

    #[test]
    fn a_window_comes_back_where_it_was_if_that_is_on_a_screen() {
        let screen = [Bounds::new(
            point(px(0.), px(0.)),
            size(px(1920.), px(1080.)),
        )];
        let saved = SavedWindow {
            x: 200.,
            y: 100.,
            width: 1300.,
            height: 860.,
            maximized: false,
        };
        let Some(WindowBounds::Windowed(bounds)) = saved.restore(&screen) else {
            panic!("restored windowed");
        };
        assert_eq!(bounds.origin, point(px(200.), px(100.)));
        assert_eq!(bounds.size, size(px(1300.), px(860.)));
        // Maximized, it opens maximized, and unmaximizes to where it was.
        let maximized = SavedWindow {
            maximized: true,
            ..saved
        };
        assert!(matches!(
            maximized.restore(&screen),
            Some(WindowBounds::Maximized(bounds)) if bounds.size.width == px(1300.)
        ));
        // On a screen no longer there, it is not restored.
        let gone = SavedWindow { x: 4000., ..saved };
        assert_eq!(gone.restore(&screen), None);
        // Too small, it opens at the least size.
        let tiny = SavedWindow {
            width: 10.,
            height: 10.,
            ..saved
        };
        assert!(matches!(
            tiny.restore(&screen),
            Some(WindowBounds::Windowed(bounds))
                if bounds.size == size(px(LEAST_WIDTH), px(LEAST_HEIGHT))
        ));
    }

    #[test]
    fn a_window_is_saved_with_where_it_unmaximizes_to() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(800.), px(600.)));
        assert_eq!(
            SavedWindow::of(WindowBounds::Maximized(bounds)),
            SavedWindow {
                x: 10.,
                y: 20.,
                width: 800.,
                height: 600.,
                maximized: true
            }
        );
    }
}
